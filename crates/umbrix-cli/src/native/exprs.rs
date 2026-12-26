//! The expressions of a program, as Rust.

use super::emit::{Emitter, Res};
use super::infer::{is_open, Fixed, Ty};
use super::repr::{Repr, Val};
use umbrix_ast::{BinaryOp, Span};
use umbrix_eval::ir::*;

impl Emitter<'_> {
    /// Works out an expression now.
    pub fn expr(&mut self, node: &Node) -> Res<Val> {
        if let Some(value) = self.facts.native_constant(node) {
            return Ok(Val::fresh(float(value), Repr::Float));
        }
        let repr = Repr::of(&self.facts.of_node(node));
        Ok(match &node.op {
            Op::Int(v) if *v < 0 => Val::fresh(format!("({v}i64)"), Repr::Int),
            Op::Int(v) => Val::fresh(format!("{v}i64"), Repr::Int),
            Op::Float(v) => Val::fresh(float(*v), Repr::Float),
            Op::Bool(v) => Val::fresh(v.to_string(), Repr::Bool),
            Op::Text(s) => self.text(s),
            Op::Void => Val::fresh("Value::Void", Repr::Any),
            Op::Read(place) => self.read(*place, node.span),
            Op::ReadLate(late, earlier) => self.read_late(*late, *earlier, node.span, repr)?,
            Op::Template(pieces) => self.template(pieces)?,
            Op::List(items) => {
                let list = self.items(items)?;
                self.temp(format!("new_list({list})"), Repr::List)
            }
            Op::Map(entries) => self.map(entries)?,
            Op::Lambda(proto) => self.lambda(proto),
            Op::Shape { id, fields } => self.shape(*id, fields, node.span)?,
            Op::Field { object, name } => self.field(node, object, name, repr)?,
            Op::OptionalField { object, name } => {
                let ty = self.facts.of_node(object);
                let this = self.expr(object)?;
                match self.field_place(&ty, name) {
                    Some(i) if this.repr == Repr::Shape => self.field_at(&this, i, repr),
                    _ => {
                        let at = self.at(node.span);
                        let name = self.text(name);
                        let this = this.by_ref(Repr::Any);
                        let code = format!("optional_field(rt, {this}, {}, {at})", name.raw());
                        self.try_temp(code, Repr::Any)
                    }
                }
            }
            Op::Index { object, index } => self.index(object, index, node.span, repr)?,
            Op::Rescue { value, fallback } => self.rescue(value, fallback, repr)?,
            Op::Bridge { lang, code } => {
                let script = self.expr(code)?;
                let (code_at, at) = (self.at(code.span), self.at(node.span));
                let script = script.by_ref(Repr::Any);
                let code = format!("rt.bridge({lang:?}, {script}, {code_at}, {at})");
                self.try_temp(code, Repr::Any)
            }
            Op::If(parts) => {
                let [condition, then, other] = &**parts;
                let condition = self.condition(condition, "si")?;
                let then = self.branch(then, repr)?;
                let other = self.branch(other, repr)?;
                self.temp(format!("if {condition} {then} else {other}"), repr)
            }
            Op::Match { subject, arms } => self.choice(subject, arms, node.span, repr)?,
            Op::Spawn(proto) => {
                let code = self.lambda(proto);
                let at = self.at(node.span);
                let code = format!("rt.spawn_value({}, {at})", code.owned(Repr::Any));
                self.try_temp(code, Repr::Any)
            }
            Op::Neg(inner) => {
                let v = self.expr(inner)?;
                let at = self.at(node.span);
                match v.repr {
                    Repr::Int => self.try_temp(format!("int_neg({}, {at})", v.raw()), Repr::Int),
                    Repr::Float => self.temp(format!("-{}", v.raw()), Repr::Float),
                    _ => {
                        let code = format!("negate(rt, {}, {at})", v.owned(Repr::Any));
                        self.try_temp(code, Repr::Any)
                    }
                }
            }
            Op::Not(inner) => {
                let v = self.expr(inner)?;
                if v.repr == Repr::Bool {
                    self.temp(format!("!{}", v.raw()), Repr::Bool)
                } else {
                    let at = self.at(node.span);
                    self.try_temp(format!("not({}, {at})", v.by_ref(Repr::Any)), Repr::Bool)
                }
            }
            Op::And(sides) => self.logical(sides, "&&")?,
            Op::Or(sides) => self.logical(sides, "||")?,
            Op::Binary { op, sides } => {
                let a = self.expr(&sides[0])?;
                let b = self.expr(&sides[1])?;
                self.binary(*op, &a, &b, node.span)
            }
            Op::Call { callee, args } => {
                let ty = self.facts.of_node(callee);
                let f = self.expr(callee)?.shared();
                let args = self.all(args)?;
                self.apply(&f, &ty, &args, node.span)
            }
            Op::CallGlobal { global, args } => match self.fixed(*global) {
                Some(Fixed::Action(proto)) => {
                    let args = self.all(args)?;
                    self.call_action(proto, None, &args, node.span)
                }
                _ => {
                    let place = Place::Global(*global);
                    let ty = match (*global as usize) < self.facts.natives.len() {
                        // It may still be the one of the runtime.
                        true => Ty::default(),
                        false => self.facts.of_place(0, place),
                    };
                    let f = self.read(place, node.span).shared();
                    let args = self.all(args)?;
                    self.apply(&f, &ty, &args, node.span)
                }
            },
            Op::CallNative { native, args } => self.call_native(*native, args, node.span, repr)?,
            Op::CallField { object, name, args } => {
                self.call_field(object, name, args, node.span)?
            }
            Op::CallMixed {
                callee,
                args,
                named,
            } => self.call_mixed(callee, args, named, node.span)?,
            Op::Fail(e) => self.failure(e),
        })
    }

    pub fn all(&mut self, nodes: &[Node]) -> Res<Vec<Val>> {
        nodes.iter().map(|n| self.expr(n)).collect()
    }

    /// A block that ends with the value of an expression.
    fn branch(&mut self, node: &Node, repr: Repr) -> Res<String> {
        let (code, v) = self.apart(|e| e.expr(node))?;
        Ok(format!("{{\n{code}{}\n}}", v.owned(repr)))
    }

    /// The later variable, if it already has a value, or else the earlier one.
    fn read_late(&mut self, late: Place, earlier: Place, span: Span, repr: Repr) -> Res<Val> {
        let cell = match late {
            Place::Upvalue(i) => format!("&up[{i}]"),
            Place::Cell(i) => format!("c.at({i})"),
            _ => return Err("una variable que oculta a otra".into()),
        };
        let (code, v) = self.apart(|e| Ok(e.read(earlier, span)))?;
        let ty = repr.rust();
        let earlier = v.owned(repr);
        let code = format!(
            "match maybe_cell::<{ty}>({cell}) {{ Some(v) => v, None => {{\n{code}{earlier} }} }}"
        );
        Ok(self.temp(code, repr))
    }

    fn template(&mut self, pieces: &[Piece]) -> Res<Val> {
        let out = self.name();
        self.put(format!("let mut {out} = Writer::new();"));
        for piece in pieces {
            match piece {
                Piece::Literal(s) => self.put(format!("{out}.push_str({:?});", s.as_str())),
                Piece::Value(node) => {
                    let v = self.expr(node)?;
                    let code = match v.repr {
                        Repr::Int => format!("{out}.push_int({})", v.raw()),
                        Repr::Float => format!("write_float(&mut {out}, {})", v.raw()),
                        Repr::Text => format!("{out}.push_str({})", v.by_ref(Repr::Text)),
                        _ => {
                            let at = self.at(node.span);
                            let v = v.by_ref(Repr::Any);
                            self.check(format!("write_value(rt, &mut {out}, {v}, {at})"))
                        }
                    };
                    self.put(format!("{code};"));
                }
            }
        }
        Ok(self.temp(format!("{out}.finish()"), Repr::Text))
    }

    /// An expression with the `Vec` of some elements.
    fn items(&mut self, items: &[Item]) -> Res<String> {
        if items.iter().all(|i| !i.spread) {
            let mut all = Vec::with_capacity(items.len());
            for item in items {
                all.push(self.expr(&item.node)?.owned(Repr::Any));
            }
            return Ok(format!("vec![{}]", all.join(", ")));
        }
        let out = self.name();
        self.put(format!("let mut {out}: Vec<Value> = Vec::new();"));
        for item in items {
            let v = self.expr(&item.node)?;
            if !item.spread {
                self.put(format!("{out}.push({});", v.owned(Repr::Any)));
            } else if v.repr == Repr::List {
                self.put(format!("{out}.extend_from_slice(&{}.borrow());", v.raw()));
            } else {
                let at = self.at(item.node.span);
                let code = format!("spread(&mut {out}, {}, {at})", v.by_ref(Repr::Any));
                let code = self.check(code);
                self.put(format!("{code};"));
            }
        }
        Ok(out)
    }

    fn map(&mut self, entries: &[(umbrix_eval::Text, Item)]) -> Res<Val> {
        let out = self.name();
        self.put(format!("let mut {out} = ValueMap::with_capacity({});", entries.len()));
        for (key, item) in entries {
            let v = self.expr(&item.node)?;
            if item.spread {
                let at = self.at(item.node.span);
                let code = format!("spread_map(&mut {out}, {}, {at})", v.by_ref(Repr::Any));
                let code = self.check(code);
                self.put(format!("{code};"));
            } else {
                let key = self.text(key);
                self.put(format!("{out}.insert({}, {});", key.raw(), v.owned(Repr::Any)));
            }
        }
        Ok(self.temp(format!("new_map({out})"), Repr::Map))
    }

    fn shape(&mut self, id: u32, fields: &[(umbrix_eval::Text, Node)], span: Span) -> Res<Val> {
        let mut given: Vec<(String, Val)> = Vec::new();
        for (name, node) in fields {
            if given.iter().any(|(n, _)| name.as_str() == n) {
                return Err("un campo repetido".into());
            }
            let v = self.expr(node)?;
            given.push((name.to_string(), v));
        }
        let shapes = self.facts.parts.shapes.iter();
        let codes: Vec<_> = shapes.filter(|s| s.id == id).cloned().collect();
        let mut all: Vec<(String, Val)> = Vec::new();
        match &codes[..] {
            // Not declared: it is like a map with a name.
            [] => {}
            [code] => {
                for field in &code.fields {
                    let name = field.name.as_str();
                    if let Some(i) = given.iter().position(|(n, _)| n == name) {
                        all.push(given.remove(i));
                    } else if let Some(default) = &field.default {
                        let v = self.call_action(default.id, None, &[], span);
                        all.push((name.to_string(), v));
                    }
                }
            }
            _ => return Err("dos estructuras con el mismo nombre".into()),
        }
        all.extend(given);
        let is_regular = self.facts.shapes.get(&id).is_some_and(|s| s.is_regular);
        if is_regular {
            let values: Vec<String> = all.iter().map(|(_, v)| v.owned(Repr::Any)).collect();
            let code = format!("rt.new_regular({id}, vec![{}])", values.join(", "));
            return Ok(self.temp(code, Repr::Shape));
        }
        let mut entries = Vec::new();
        for (name, v) in &all {
            let name = self.text(name);
            entries.push(format!("({}, {})", name.owned(Repr::Text), v.owned(Repr::Any)));
        }
        let code = format!("rt.new_irregular({id}, vec![{}])", entries.join(", "));
        Ok(self.temp(code, Repr::Shape))
    }

    // ---------- Parts of a value ----------

    fn field_at(&mut self, this: &Val, i: usize, repr: Repr) -> Val {
        let this = this.by_ref(Repr::Shape);
        self.temp(format!("field_at::<{}>({this}, {i})", repr.rust()), repr)
    }

    fn field(&mut self, node: &Node, object: &Node, name: &str, repr: Repr) -> Res<Val> {
        if let Some(i) = self.facts.variant_named(node) {
            return Ok(self.temp(format!("rt.option({i})"), Repr::Any));
        }
        let ty = self.facts.of_node(object);
        let this = self.expr(object)?;
        if this.repr == Repr::Shape {
            if let Some(i) = self.field_place(&ty, name) {
                return Ok(self.field_at(&this, i, repr));
            }
        }
        let at = self.at(node.span);
        let name = self.text(name);
        let this = this.by_ref(Repr::Any);
        Ok(self.try_temp(format!("rt.read_field({this}, {}, {at})", name.raw()), Repr::Any))
    }

    fn index(&mut self, object: &Node, index: &Node, span: Span, repr: Repr) -> Res<Val> {
        let this = self.expr(object)?;
        let i = self.expr(index)?;
        let at = self.at(span);
        let ty = repr.rust();
        Ok(match (this.repr, i.repr) {
            (Repr::List, Repr::Int) => {
                let list = this.by_ref(Repr::List);
                self.try_temp(format!("list_at::<{ty}>({list}, {}, {at})", i.raw()), repr)
            }
            (Repr::Text, Repr::Int) => {
                let text = this.by_ref(Repr::Text);
                self.try_temp(format!("char_at({text}, {}, {at})", i.raw()), Repr::Text)
            }
            (Repr::Map, Repr::Text) => {
                let (map, key) = (this.by_ref(Repr::Map), i.by_ref(Repr::Text));
                self.try_temp(format!("map_at::<{ty}>({map}, {key}, {at})"), repr)
            }
            _ => {
                let index_at = self.at(index.span);
                let (this, i) = (this.by_ref(Repr::Any), i.by_ref(Repr::Any));
                self.try_temp(format!("index({this}, {i}, {index_at}, {at})"), Repr::Any)
            }
        })
    }

    /// `a ?? b`. Missing keys are usual here, so they do not make an error to discard it.
    fn rescue(&mut self, value: &Node, fallback: &Node, repr: Repr) -> Res<Val> {
        if let Op::Index { object, index } = &value.op {
            return self.with_fallback(
                repr,
                |e, found| {
                    let this = e.expr(object)?;
                    let i = e.expr(index)?;
                    let code = match (this.repr, i.repr) {
                        (Repr::Map, Repr::Text) => {
                            format!("map_find({}, {})", this.by_ref(this.repr), i.by_ref(i.repr))
                        }
                        _ => {
                            let (this, i) = (this.by_ref(Repr::Any), i.by_ref(Repr::Any));
                            format!("index_or_none({this}, {i})")
                        }
                    };
                    let v = Val::fresh("v", Repr::Any).owned(repr);
                    e.put(format!("if let Some(v) = {code} {{ break {found} {v}; }}"));
                    Ok(())
                },
                fallback,
            );
        }
        self.with_fallback(
            repr,
            |e, found| {
                let v = e.expr(value)?;
                if v.repr == Repr::Any {
                    let kept = e.temp(v.owned(Repr::Any), Repr::Any);
                    let (name, owned) = (kept.raw(), kept.owned(repr));
                    e.put(format!("if !matches!({name}, Value::Void) {{ break {found} {owned}; }}"));
                } else if v.repr != Repr::Nothing {
                    e.put(format!("break {found} {};", v.owned(repr)));
                }
                // What only gives `nulo` goes on to the other value.
                Ok(())
            },
            fallback,
        )
    }

    fn choice(&mut self, subject: &Node, arms: &[Arm<Node>], span: Span, repr: Repr) -> Res<Val> {
        let ty = self.facts.of_node(subject);
        let v = self.expr(subject)?.shared();
        let end = self.label('m');
        let is_covered = self.facts.covers(&ty, arms);
        let (code, _) = self.apart(|e| {
            for arm in arms {
                e.arm(arm, &v, &ty, |e| {
                    let given = e.expr(&arm.body)?;
                    e.put(format!("break {end} {};", given.owned(repr)));
                    Ok(())
                })?;
                if arm.guard.is_none() && is_open(&arm.pattern) {
                    break;
                }
            }
            if is_covered {
                e.put("never()");
            } else {
                let at = e.at(span);
                let code = e.throw(format!("no_case({}, {at})", v.by_ref(Repr::Any)));
                e.put(code);
            }
            Ok(())
        })?;
        Ok(self.temp(format!("{end}: {{\n{code}}}"), repr))
    }

    // ---------- Operators ----------

    fn logical(&mut self, sides: &[Node; 2], op: &str) -> Res<Val> {
        let side = |e: &mut Self, node: &Node| -> Res<String> {
            let (code, v) = e.apart(|e| {
                let v = e.expr(node)?;
                if v.repr == Repr::Bool {
                    return Ok(v.raw().to_string());
                }
                let at = e.at(node.span);
                Ok(e.check(format!("logical({}, {op:?}, {at})", v.by_ref(Repr::Any))))
            })?;
            Ok(if code.is_empty() { v } else { format!("{{\n{code}{v}\n}}") })
        };
        let a = side(self, &sides[0])?;
        let b = side(self, &sides[1])?;
        Ok(self.temp(format!("({a}) {op} ({b})"), Repr::Bool))
    }

    pub fn binary(&mut self, op: BinaryOp, a: &Val, b: &Val, span: Span) -> Val {
        let at = self.at(span);
        let (x, y) = (a.raw().to_string(), b.raw().to_string());
        let sign = match op {
            BinaryOp::Eq => "==",
            BinaryOp::Neq => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Lte => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Gte => ">=",
            _ => "",
        };
        let is_number = |r| matches!(r, Repr::Int | Repr::Float);
        match (a.repr, b.repr) {
            (Repr::Int, Repr::Int) | (Repr::Float, Repr::Float) if !sign.is_empty() => {
                return self.temp(format!("{x} {sign} {y}"), Repr::Bool);
            }
            (Repr::Bool, Repr::Bool) if matches!(op, BinaryOp::Eq | BinaryOp::Neq) => {
                return self.temp(format!("{x} {sign} {y}"), Repr::Bool);
            }
            (Repr::Text, Repr::Text) if !sign.is_empty() => {
                let (x, y) = (a.by_ref(Repr::Text), b.by_ref(Repr::Text));
                return self.temp(format!("*{x} {sign} *{y}"), Repr::Bool);
            }
            (Repr::Text, Repr::Text) if op == BinaryOp::Add => {
                let (x, y) = (a.by_ref(Repr::Text), b.by_ref(Repr::Text));
                return self.temp(format!("concat({x}, {y})"), Repr::Text);
            }
            (Repr::Int, Repr::Int) => {
                let name = match op {
                    BinaryOp::Add => "int_add",
                    BinaryOp::Sub => "int_sub",
                    BinaryOp::Mul => "int_mul",
                    BinaryOp::Div => "int_div",
                    BinaryOp::Mod => "int_mod",
                    _ => "",
                };
                if !name.is_empty() {
                    return self.try_temp(format!("{name}({x}, {y}, {at})"), Repr::Int);
                }
            }
            (p, q) if is_number(p) && is_number(q) && sign.is_empty() => {
                let float = |code: String, repr| match repr {
                    Repr::Int => format!("({code} as f64)"),
                    _ => code,
                };
                let (x, y) = (float(x, p), float(y, q));
                let code = match op {
                    BinaryOp::Add => format!("{x} + {y}"),
                    BinaryOp::Sub => format!("{x} - {y}"),
                    BinaryOp::Mul => format!("{x} * {y}"),
                    BinaryOp::Div => self.check(format!("float_div({x}, {y}, {at})")),
                    BinaryOp::Mod => self.check(format!("float_mod({x}, {y}, {at})")),
                    _ => String::new(),
                };
                if !code.is_empty() {
                    return self.temp(code, Repr::Float);
                }
            }
            _ => {}
        }
        let (x, y) = (a.by_ref(Repr::Any), b.by_ref(Repr::Any));
        self.try_temp(format!("operate(rt, Op::{op:?}, {x}, {y}, {at})"), Repr::Any)
    }

    // ---------- Calls ----------

    /// Calls an action known beforehand. `up` is the value that has its outer variables.
    pub fn call_action(&mut self, id: u32, up: Option<&str>, args: &[Val], span: Span) -> Val {
        let at = self.at(span);
        let parts = self.facts.parts;
        let proto = parts.protos[id as usize].as_ref().expect("every action was kept");
        let hidden = proto.is_method as usize;
        if !(proto.required + hidden..=proto.params.len()).contains(&args.len()) {
            let given = args.len() - hidden;
            let code = self.throw(format!("rt.wrong_count({id}, {given}, {at})"));
            return self.temp(format!("{{ {code} }}"), Repr::Any);
        }
        let mut code = format!("f{id}(rt, {at}");
        if let Some(up) = up {
            code.push_str(&format!(", &closure({up}).upvalues"));
        }
        for (i, param) in proto.params.iter().enumerate() {
            let repr = self.param_repr(proto, i);
            let arg = args.get(i).map(|v| v.lent(repr));
            code.push_str(", ");
            code.push_str(&match (arg, &param.default) {
                (Some(arg), None) => arg,
                (Some(arg), Some(_)) => format!("Some({arg})"),
                (None, _) => "None".into(),
            });
        }
        code.push(')');
        let result = self.result_repr(id);
        self.try_temp(code, result)
    }

    /// Calls a value.
    pub fn apply(&mut self, f: &Val, ty: &Ty, args: &[Val], span: Span) -> Val {
        let f = f.by_ref(Repr::Any);
        if let Some(id) = self.facts.only_action(ty) {
            let proto = self.facts.parts.protos[id as usize].as_ref();
            let has_outer = proto.is_some_and(|p| !p.captures.is_empty());
            return self.call_action(id, has_outer.then_some(f.as_str()), args, span);
        }
        let at = self.at(span);
        let args: Vec<String> = args.iter().map(|v| v.owned(Repr::Any)).collect();
        self.try_temp(format!("call(rt, {f}, [{}], {at})", args.join(", ")), Repr::Any)
    }

    fn call_field(&mut self, object: &Node, name: &str, args: &[Node], span: Span) -> Res<Val> {
        if let Some(i) = self.facts.fixed_option(object, name) {
            let args: Vec<String> =
                self.all(args)?.iter().map(|v| v.owned(Repr::Any)).collect();
            if self.facts.parts.variants[i as usize].fields.len() == args.len() {
                let code = format!("rt.option_with({i}, vec![{}])", args.join(", "));
                return Ok(self.temp(code, Repr::Any));
            }
            // Some data by default, or the wrong number of them.
            let at = self.at(span);
            let f = self.temp(format!("rt.option({i})"), Repr::Any);
            let code = format!("call(rt, &{}, [{}], {at})", f.raw(), args.join(", "));
            return Ok(self.try_temp(code, Repr::Any));
        }
        let ty = self.facts.of_node(object);
        let this = self.expr(object)?.shared();
        if this.repr == Repr::Shape {
            if let Some(methods) = self.methods(&ty, name) {
                let mut all = vec![this.clone()];
                all.extend(self.all(args)?);
                return self.call_methods(&this, &methods, &all, span);
            }
        }
        let at = self.at(span);
        let name = self.text(name);
        let member = self.name();
        let code = format!("member(rt, {}, {}, {at})", this.by_ref(Repr::Any), name.raw());
        let code = self.check(code);
        self.put(format!("let {member} = {code};"));
        let args: Vec<String> = self.all(args)?.iter().map(|v| v.owned(Repr::Any)).collect();
        let code = format!(
            "call_member(rt, {member}, {}, [{}], {at})",
            this.owned(Repr::Any),
            args.join(", ")
        );
        Ok(self.try_temp(code, Repr::Any))
    }

    /// The method of each shape that the object can be, when all of them have it.
    fn methods(&self, ty: &Ty, name: &str) -> Option<Vec<(u32, u32)>> {
        let shapes = self.facts.regular_shapes(ty)?;
        if shapes.len() > 8 {
            return None;
        }
        shapes
            .iter()
            .map(|(id, s)| match &self.facts.method(*id, name)[..] {
                [one] if !s.fields.iter().any(|f| f == name) => Some((*id, *one)),
                _ => None,
            })
            .collect()
    }

    fn call_methods(
        &mut self,
        this: &Val,
        methods: &[(u32, u32)],
        args: &[Val],
        span: Span,
    ) -> Res<Val> {
        let first = methods[0].1;
        if methods.iter().all(|(_, m)| *m == first) {
            return Ok(self.call_action(first, None, args, span));
        }
        let results: Vec<Repr> = methods.iter().map(|(_, m)| self.result_repr(*m)).collect();
        let repr = match results[0] {
            Repr::Nothing => Repr::Any,
            repr if results.iter().all(|r| *r == repr) => repr,
            _ => Repr::Any,
        };
        let mut arms = String::new();
        for (id, method) in methods {
            let (code, v) = self.apart(|e| Ok(e.call_action(*method, None, args, span)))?;
            arms.push_str(&format!("{id} => {{\n{code}{}\n}}\n", v.owned(repr)));
        }
        let shape = this.by_ref(Repr::Shape);
        Ok(self.temp(format!("match shape_id({shape}) {{\n{arms}_ => never(),\n}}"), repr))
    }

    /// A call with `...lista` or `nombre: valor` among its arguments.
    fn call_mixed(
        &mut self,
        callee: &Node,
        args: &[Item],
        named: &[(umbrix_eval::Text, Node)],
        span: Span,
    ) -> Res<Val> {
        let f = self.expr(callee)?;
        let items = self.items(args)?;
        let given = self.name();
        self.put(format!("let {given}: Vec<Value> = {items};"));
        let at = self.at(span);
        if named.is_empty() {
            let f = f.by_ref(Repr::Any);
            return Ok(self.try_temp(format!("call_many(rt, {f}, {given}, {at})"), Repr::Any));
        }
        let call = self.name();
        let code = self.check(format!("MixedCall::new({}, {given}, *{at})", f.owned(Repr::Any)));
        self.put(format!("let mut {call} = {code};"));
        for (name, node) in named {
            let name = self.text(name);
            let name_at = self.at(node.span);
            let i = self.name();
            let code = self.check(format!("{call}.place({}, *{name_at})", name.raw()));
            self.put(format!("let {i} = {code};"));
            let v = self.expr(node)?;
            self.put(format!("{call}.set({i}, {});", v.owned(Repr::Any)));
        }
        Ok(self.try_temp(format!("{call}.run(rt, *{at})"), Repr::Any))
    }

    // ---------- Natives ----------

    fn call_native(
        &mut self,
        native: umbrix_eval::native::Native,
        nodes: &[Node],
        span: Span,
        repr: Repr,
    ) -> Res<Val> {
        let name = native.full_name();
        if name.starts_with("lienzo.") {
            return Err("los dibujos ('lienzo')".into());
        }
        // Their objects need the engine to ask the other language at each step.
        if name.starts_with("externo.") || name.starts_with("__externo") {
            return Err("las bibliotecas de otros lenguajes".into());
        }
        let args = self.all(nodes)?;
        if let Some(v) = self.quick_native(name, nodes, &args, span, repr)? {
            return Ok(v);
        }
        let at = self.at(span);
        let args: Vec<String> = args.iter().map(|v| v.owned(Repr::Any)).collect();
        let id = native.index();
        Ok(self.try_temp(format!("native(rt, {id}, [{}], {at})", args.join(", ")), Repr::Any))
    }

    /// The natives that Rust can do on its own when the types are certain.
    fn quick_native(
        &mut self,
        name: &str,
        nodes: &[Node],
        args: &[Val],
        span: Span,
        repr: Repr,
    ) -> Res<Option<Val>> {
        use Repr::*;
        let kinds: Vec<Repr> = args.iter().map(|a| a.repr).collect();
        let at = self.at(span);
        let raw = |i: usize| args[i].raw().to_string();
        let lent = |i: usize| args[i].by_ref(args[i].repr);
        let float = |i: usize| match args[i].repr {
            Int => format!("({} as f64)", args[i].raw()),
            _ => args[i].raw().to_string(),
        };
        let is_number = |r: &Repr| matches!(r, Int | Float);
        let (code, given) = match (name, &kinds[..]) {
            ("len", [Text]) => (format!("{}.char_count() as i64", raw(0)), Int),
            ("len", [List | Map]) => (format!("{}.borrow().len() as i64", raw(0)), Int),
            ("push", [List, _]) => {
                let v = self.temp(args[1].owned(Any), Any);
                self.put(format!("{}.borrow_mut().push({});", raw(0), v.raw()));
                return Ok(Some(Val::fresh("Value::Void", Any)));
            }
            ("text", [Text]) => return Ok(Some(args[0].clone())),
            ("text", [Int]) => (format!("text_of_int({})", raw(0)), Text),
            ("text", [_]) => {
                let v = args[0].by_ref(Any);
                (self.check(format!("text_of(rt, {v}, {at})")), Text)
            }
            ("int", [Int]) | ("float", [Float]) => return Ok(Some(args[0].clone())),
            ("float", [Int]) => (format!("{} as f64", raw(0)), Float),
            ("int" | "math.trunc", [Float]) => {
                (self.check(format!("float_to_int({}, {at})", raw(0))), Int)
            }
            ("math.floor", [Float]) => {
                (self.check(format!("float_to_int({}.floor(), {at})", raw(0))), Int)
            }
            ("math.ceil", [Float]) => {
                (self.check(format!("float_to_int({}.ceil(), {at})", raw(0))), Int)
            }
            ("math.round", [Float]) => {
                (self.check(format!("float_to_int({}.round(), {at})", raw(0))), Int)
            }
            ("math.floor" | "math.ceil" | "math.trunc" | "math.round", [Int]) => {
                return Ok(Some(args[0].clone()))
            }
            ("math.sqrt", [n]) if is_number(n) => (format!("{}.sqrt()", float(0)), Float),
            ("math.sin", [n]) if is_number(n) => (format!("{}.sin()", float(0)), Float),
            ("math.cos", [n]) if is_number(n) => (format!("{}.cos()", float(0)), Float),
            ("math.tan", [n]) if is_number(n) => (format!("{}.tan()", float(0)), Float),
            ("math.asin", [n]) if is_number(n) => (format!("{}.asin()", float(0)), Float),
            ("math.acos", [n]) if is_number(n) => (format!("{}.acos()", float(0)), Float),
            ("math.atan", [n]) if is_number(n) => (format!("{}.atan()", float(0)), Float),
            ("math.sinh", [n]) if is_number(n) => (format!("{}.sinh()", float(0)), Float),
            ("math.cosh", [n]) if is_number(n) => (format!("{}.cosh()", float(0)), Float),
            ("math.tanh", [n]) if is_number(n) => (format!("{}.tanh()", float(0)), Float),
            ("math.atan2", [a, b]) if is_number(a) && is_number(b) => {
                (format!("{}.atan2({})", float(0), float(1)), Float)
            }
            ("math.exp", [n]) if is_number(n) => (format!("{}.exp()", float(0)), Float),
            ("math.pow", [a, b]) if is_number(a) && is_number(b) => {
                (format!("{}.powf({})", float(0), float(1)), Float)
            }
            ("math.abs", [Float]) => (format!("{}.abs()", raw(0)), Float),
            ("math.min", [Int, Int]) => (format!("{}.min({})", raw(0), raw(1)), Int),
            ("math.max", [Int, Int]) => (format!("{}.max({})", raw(0), raw(1)), Int),
            ("math.min", [a, b]) if is_number(a) && is_number(b) => {
                (format!("{}.min({})", float(0), float(1)), Float)
            }
            ("math.max", [a, b]) if is_number(a) && is_number(b) => {
                (format!("{}.max({})", float(0), float(1)), Float)
            }
            ("bits.y", [Int, Int]) => (format!("{} & {}", raw(0), raw(1)), Int),
            ("bits.o", [Int, Int]) => (format!("{} | {}", raw(0), raw(1)), Int),
            ("bits.xor", [Int, Int]) => (format!("{} ^ {}", raw(0), raw(1)), Int),
            ("bits.no", [Int]) => (format!("!{}", raw(0)), Int),
            ("char_code", [Text]) => (self.check(format!("char_code({}, {at})", lent(0))), Int),
            ("from_code", [Int]) => (self.check(format!("from_code({}, {at})", raw(0))), Text),
            ("contains", [Text, Text]) => {
                (format!("{}.contains({}.as_str())", raw(0), raw(1)), Bool)
            }
            ("contains", [Map, Text]) => {
                (format!("{}.borrow().contains_key({})", raw(0), lent(1)), Bool)
            }
            ("starts_with", [Text, Text]) => {
                (format!("{}.starts_with({}.as_str())", raw(0), raw(1)), Bool)
            }
            ("ends_with", [Text, Text]) => {
                (format!("{}.ends_with({}.as_str())", raw(0), raw(1)), Bool)
            }
            ("slice", [Text, Int]) => (format!("slice_text({}, {}, None)", lent(0), raw(1)), Text),
            ("slice", [Text, Int, Int]) => {
                (format!("slice_text({}, {}, Some({}))", lent(0), raw(1), raw(2)), Text)
            }
            ("map" | "filter", [List, Any]) => {
                let ty = self.facts.of_node(&nodes[1]);
                if self.facts.only_action(&ty).is_none() {
                    return Ok(None);
                }
                let out = self.name();
                self.put(format!("let mut {out}: Vec<Value> = Vec::new();"));
                let f = self.temp(args[1].owned(Any), Any).shared();
                let (code, _) = self.apart(|e| {
                    let item = Val::variable("v", Any);
                    let given = e.apply(&f, &ty, &[item], span);
                    if name == "map" {
                        e.put(format!("{out}.push({});", given.owned(Any)));
                        return Ok(());
                    }
                    let is_in = match given.repr {
                        Bool => given.raw().to_string(),
                        _ => e.check(format!("is_in_filter({}, {at})", given.by_ref(Any))),
                    };
                    e.put(format!("if {is_in} {{ {out}.push(v); }}"));
                    Ok(())
                })?;
                self.over_items(&raw(0), &code);
                (format!("new_list({out})"), List)
            }
            ("reduce", [List, _, Any]) => {
                let ty = self.facts.of_node(&nodes[2]);
                if self.facts.only_action(&ty).is_none() {
                    return Ok(None);
                }
                let total = self.name();
                self.put(format!("let mut {total}: {} = {};", repr.rust(), args[1].owned(repr)));
                let f = self.temp(args[2].owned(Any), Any).shared();
                let (code, _) = self.apart(|e| {
                    let so_far = Val::variable(&total, repr);
                    let given = e.apply(&f, &ty, &[so_far, Val::variable("v", Any)], span);
                    e.put(format!("{total} = {};", given.owned(repr)));
                    Ok(())
                })?;
                self.over_items(&raw(0), &code);
                return Ok(Some(Val::fresh(total, repr)));
            }
            _ => return Ok(None),
        };
        Ok(Some(self.temp(code, given)))
    }

    /// Runs `code` with each `v` of the elements that a list has now.
    fn over_items(&mut self, list: &str, code: &str) {
        let items = self.name();
        self.put(format!("let {items} = {list}.borrow().clone();"));
        self.put(format!("for v in {items} {{\n{code}}}"));
    }
}

/// A Rust number with exactly this value.
fn float(v: f64) -> String {
    match v.is_finite() {
        true => format!("({v:?}f64)"),
        false => format!("f64::from_bits({}u64)", v.to_bits()),
    }
}
