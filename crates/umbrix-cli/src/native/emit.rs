//! Writes a program as Rust, from the `ir` that the interpreter runs: each function here is
//! the translation of its namesake in `crates/umbrix-eval/src/exec.rs`, in the same order and
//! with the same errors.
//!
//! Every value is worked out in a statement of its own (`let t7 = ...;`), so the order is
//! the one of the program whatever Rust does with the arguments of its functions.

use super::infer::{all_steps, Facts, Fixed, Ty};
use super::repr::{Repr, Val};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use umbrix_ast::{Diagnostic, Span};
use umbrix_eval::ir::*;

/// Why a program cannot be translated.
pub type Res<T> = Result<T, String>;

/// Where an error goes.
#[derive(Clone)]
enum Exit {
    /// Out of the action.
    Leave,
    /// To the block with this label, which takes the error.
    Handler(String),
    /// To the block with this label, which only wants to know.
    Fallback(String),
}

pub struct Emitter<'p> {
    pub facts: Facts<'p>,
    spans: Vec<Span>,
    span_ids: HashMap<(u32, usize, usize), usize>,
    texts: Vec<String>,
    text_ids: HashMap<String, usize>,
    /// Globals that only the program itself uses, which can be plain variables.
    main_only: HashSet<u32>,

    // The action being written.
    proto: u32,
    out: String,
    next: usize,
    exit: Exit,
    loops: Vec<String>,
}

pub fn emit(facts: Facts, main: &Proto) -> Res<String> {
    let main_only = main_only(&facts, main);
    let mut e = Emitter {
        facts,
        spans: Vec::new(),
        span_ids: HashMap::new(),
        texts: Vec::new(),
        text_ids: HashMap::new(),
        main_only,
        proto: 0,
        out: String::new(),
        next: 0,
        exit: Exit::Leave,
        loops: Vec::new(),
    };
    let parts = e.facts.parts;
    let mut code = String::new();
    for proto in parts.protos.iter().flatten() {
        code.push_str(&e.action(proto)?);
    }
    let mut out = String::from(
        "// Hecho por 'umbrix build'.\n#![allow(warnings)]\nuse umbrix_eval::compiled::*;\n\
         macro_rules! handle { ($l:lifetime, $e:expr) => { match $e { Ok(v) => v, Err(e) => break $l e } } }\n\
         macro_rules! rescue { ($l:lifetime, $e:expr) => { match $e { Ok(v) => v, Err(_) => break $l } } }\n\
         const fn s(start: usize, end: usize, line: usize, col: usize, file: u32) -> Span { Span { start, end, line, col, file } }\n",
    );
    let spans: String = e
        .spans
        .iter()
        .map(|s| format!("s({},{},{},{},{}),", s.start, s.end, s.line, s.col, s.file))
        .collect();
    let _ = writeln!(out, "static S: [Span; {}] = [{}];", e.spans.len(), spans);
    let _ = writeln!(out, "static T: [&str; {}] = {:?};", e.texts.len(), e.texts);
    let codes: Vec<String> = (0..parts.protos.len()).map(|i| format!("d{i}")).collect();
    let _ = writeln!(out, "static CODE: [Compiled; {}] = [{}];", codes.len(), codes.join(","));
    out.push_str(&code);
    Ok(out)
}

/// The globals that no action uses and that have a value before anything reads them.
fn main_only(facts: &Facts, main: &Proto) -> HashSet<u32> {
    let mut first: HashMap<u32, bool> = HashMap::new();
    let mut fixed_value: HashSet<u32> = HashSet::new();
    let mut changed: HashSet<u32> = HashSet::new();
    let mut times: HashMap<u32, usize> = HashMap::new();
    for step in &main.body.steps {
        let mut used = Vec::new();
        let declared = match &step.kind {
            StepKind::Set { place, value, .. } => {
                globals_in_node(value, &mut used);
                vec![*place]
            }
            StepKind::OpenMap { names, rest, value, .. } => {
                globals_in_node(value, &mut used);
                names.iter().map(|(_, p)| *p).chain(*rest).collect()
            }
            StepKind::OpenList { names, rest, value, .. } => {
                globals_in_node(value, &mut used);
                names.iter().copied().chain(*rest).collect()
            }
            _ => {
                globals_in_step(step, &mut used);
                Vec::new()
            }
        };
        for g in used {
            first.entry(g).or_insert(false);
        }
        for place in declared {
            if let Place::Global(g) = place {
                first.entry(g).or_insert(true);
                *times.entry(g).or_default() += 1;
                if !matches!(step.kind, StepKind::Set { mutable: true, .. }) {
                    fixed_value.insert(g);
                }
            }
        }
    }
    let mut steps = Vec::new();
    all_steps(&main.body, &mut steps);
    for step in steps {
        if let StepKind::AssignGlobal { global, .. } | StepKind::AddToGlobal { global, .. } =
            &step.kind
        {
            changed.insert(*global);
        }
    }
    let mut elsewhere = Vec::new();
    for proto in facts.parts.protos.iter().flatten().filter(|p| p.id > 0) {
        for param in &proto.params {
            param.default.iter().for_each(|d| globals_in_node(d, &mut elsewhere));
        }
        proto.body.steps.iter().for_each(|s| globals_in_step(s, &mut elsewhere));
    }
    let elsewhere: HashSet<u32> = elsewhere.into_iter().collect();
    first
        .into_iter()
        .filter(|(g, starts)| {
            *starts
                && times.get(g) == Some(&1)
                && !elsewhere.contains(g)
                && !facts.fixed.contains_key(g)
                && *g as usize >= facts.natives.len()
                && !(fixed_value.contains(g) && changed.contains(g))
        })
        .map(|(g, _)| g)
        .collect()
}

fn globals_in_block(block: &Block, out: &mut Vec<u32>) {
    block.steps.iter().for_each(|s| globals_in_step(s, out));
}

fn globals_in_step(step: &Step, out: &mut Vec<u32>) {
    let place = |p: &Place, out: &mut Vec<u32>| {
        if let Place::Global(g) = p {
            out.push(*g);
        }
    };
    match &step.kind {
        StepKind::Eval(n) | StepKind::Say(n) | StepKind::Give(Some(n)) => globals_in_node(n, out),
        StepKind::Set { place: p, value, .. } => {
            place(p, out);
            globals_in_node(value, out);
        }
        StepKind::AssignGlobal { global, value } | StepKind::AddToGlobal { global, value } => {
            out.push(*global);
            globals_in_node(value, out);
        }
        StepKind::AddToSlot { value, .. } => globals_in_node(value, out),
        StepKind::SetIndex {
            object,
            index,
            value,
        } => [object, index, value].iter().for_each(|n| globals_in_node(n, out)),
        StepKind::SetField { object, value, .. } => {
            globals_in_node(object, out);
            globals_in_node(value, out);
        }
        StepKind::OpenMap {
            names, rest, value, ..
        } => {
            names.iter().map(|(_, p)| p).chain(rest).for_each(|p| place(p, out));
            globals_in_node(value, out);
        }
        StepKind::OpenList {
            names, rest, value, ..
        } => {
            names.iter().chain(rest).for_each(|p| place(p, out));
            globals_in_node(value, out);
        }
        StepKind::Enum { place: p, .. } => place(p, out),
        StepKind::When {
            condition,
            then,
            other,
        } => {
            globals_in_node(condition, out);
            globals_in_block(then, out);
            other.iter().for_each(|b| globals_in_block(b, out));
        }
        StepKind::Match { subject, arms } => {
            globals_in_node(subject, out);
            for arm in arms {
                globals_in_pattern(&arm.pattern, out);
                arm.guard.iter().for_each(|g| globals_in_node(g, out));
                globals_in_block(&arm.body, out);
            }
        }
        StepKind::Times { count: n, body }
        | StepKind::While { condition: n, body }
        | StepKind::Each {
            iterable: n, body, ..
        }
        | StepKind::Pairs {
            iterable: n, body, ..
        } => {
            globals_in_node(n, out);
            globals_in_block(body, out);
        }
        StepKind::Try { body, handler, .. } => {
            globals_in_block(body, out);
            globals_in_block(handler, out);
        }
        StepKind::Give(None)
        | StepKind::Shape(_)
        | StepKind::Contract { .. }
        | StepKind::Use { .. }
        | StepKind::Spawn(_)
        | StepKind::Stop
        | StepKind::Skip
        | StepKind::Fail(_) => {}
    }
}

fn globals_in_pattern(pattern: &Pattern, out: &mut Vec<u32>) {
    match pattern {
        Pattern::Anything | Pattern::Bind(_) => {}
        Pattern::Equal(n) => globals_in_node(n, out),
        Pattern::Within(a, b, _) => {
            globals_in_node(a, out);
            globals_in_node(b, out);
        }
        Pattern::Variant { path, args, .. } => {
            globals_in_node(path, out);
            args.iter().for_each(|p| globals_in_pattern(p, out));
        }
        Pattern::List { items, .. } => items.iter().for_each(|p| globals_in_pattern(p, out)),
        Pattern::Map(fields) => fields.iter().for_each(|(_, p)| globals_in_pattern(p, out)),
        Pattern::Any(options) => options.iter().for_each(|p| globals_in_pattern(p, out)),
    }
}

fn globals_in_node(node: &Node, out: &mut Vec<u32>) {
    let items = |items: &[Item], out: &mut Vec<u32>| {
        items.iter().for_each(|i| globals_in_node(&i.node, out))
    };
    match &node.op {
        Op::Int(_) | Op::Float(_) | Op::Bool(_) | Op::Text(_) | Op::Void => {}
        Op::Read(place) => {
            if let Place::Global(g) = place {
                out.push(*g);
            }
        }
        Op::ReadLate(a, b) => {
            for place in [a, b] {
                if let Place::Global(g) = place {
                    out.push(*g);
                }
            }
        }
        Op::Template(pieces) => {
            for piece in pieces {
                if let Piece::Value(n) = piece {
                    globals_in_node(n, out);
                }
            }
        }
        Op::List(list) => items(list, out),
        Op::Map(entries) => entries.iter().for_each(|(_, i)| globals_in_node(&i.node, out)),
        Op::Shape { fields, .. } => fields.iter().for_each(|(_, n)| globals_in_node(n, out)),
        Op::Field { object, .. } | Op::OptionalField { object, .. } => {
            globals_in_node(object, out)
        }
        Op::Index { object, index } => {
            globals_in_node(object, out);
            globals_in_node(index, out);
        }
        Op::Rescue { value, fallback } => {
            globals_in_node(value, out);
            globals_in_node(fallback, out);
        }
        Op::Bridge { code: n, .. } | Op::Neg(n) | Op::Not(n) => globals_in_node(n, out),
        Op::If(parts) => parts.iter().for_each(|n| globals_in_node(n, out)),
        Op::And(sides) | Op::Or(sides) | Op::Binary { sides, .. } => {
            sides.iter().for_each(|n| globals_in_node(n, out))
        }
        Op::Match { subject, arms } => {
            globals_in_node(subject, out);
            for arm in arms {
                globals_in_pattern(&arm.pattern, out);
                arm.guard.iter().for_each(|g| globals_in_node(g, out));
                globals_in_node(&arm.body, out);
            }
        }
        // What they use is in actions of their own.
        Op::Lambda(_) | Op::Spawn(_) | Op::Fail(_) => {}
        Op::Call { callee, args } => {
            globals_in_node(callee, out);
            args.iter().for_each(|n| globals_in_node(n, out));
        }
        Op::CallGlobal { global, args } => {
            out.push(*global);
            args.iter().for_each(|n| globals_in_node(n, out));
        }
        Op::CallNative { args, .. } => args.iter().for_each(|n| globals_in_node(n, out)),
        Op::CallField { object, args, .. } => {
            globals_in_node(object, out);
            args.iter().for_each(|n| globals_in_node(n, out));
        }
        Op::CallMixed {
            callee,
            args,
            named,
        } => {
            globals_in_node(callee, out);
            items(args, out);
            named.iter().for_each(|(_, n)| globals_in_node(n, out));
        }
    }
}

impl<'p> Emitter<'p> {
    // ---------- Pieces of text ----------

    pub fn put(&mut self, line: impl AsRef<str>) {
        self.out.push_str(line.as_ref());
        self.out.push('\n');
    }

    /// A reference to a place in the program.
    pub fn at(&mut self, span: Span) -> String {
        let key = (span.file, span.start, span.end);
        let next = self.spans.len();
        let id = *self.span_ids.entry(key).or_insert(next);
        if id == next {
            self.spans.push(span);
        }
        format!("&S[{id}]")
    }

    fn text_id(&mut self, text: &str) -> usize {
        if let Some(id) = self.text_ids.get(text) {
            return *id;
        }
        let id = self.texts.len();
        self.texts.push(text.to_string());
        self.text_ids.insert(text.to_string(), id);
        id
    }

    /// A text written in the program.
    pub fn text(&mut self, text: &str) -> Val {
        let id = self.text_id(text);
        let name = self.name();
        self.put(format!("let {name} = rt.t({id});"));
        Val::borrowed(name, Repr::Text)
    }

    pub fn name(&mut self) -> String {
        self.next += 1;
        format!("t{}", self.next)
    }

    pub fn label(&mut self, letter: char) -> String {
        self.next += 1;
        format!("'{letter}{}", self.next)
    }

    /// Works something out now.
    pub fn temp(&mut self, code: impl AsRef<str>, repr: Repr) -> Val {
        let name = self.name();
        self.put(format!("let {name}: {} = {};", repr.rust(), code.as_ref()));
        Val::fresh(name, repr)
    }

    /// Something that may fail: its value, or out.
    pub fn check(&self, code: impl AsRef<str>) -> String {
        let code = code.as_ref();
        match &self.exit {
            Exit::Leave => format!("{code}?"),
            Exit::Handler(label) => format!("handle!({label}, {code})"),
            Exit::Fallback(label) => format!("rescue!({label}, {code})"),
        }
    }

    pub fn try_temp(&mut self, code: impl AsRef<str>, repr: Repr) -> Val {
        let code = self.check(code);
        self.temp(code, repr)
    }

    /// Always fails with an error.
    pub fn throw(&mut self, error: impl AsRef<str>) -> String {
        let error = error.as_ref();
        match &self.exit {
            Exit::Leave => format!("return Err({error})"),
            Exit::Handler(label) => format!("break {label} {error}"),
            Exit::Fallback(label) => format!("break {label}"),
        }
    }

    fn diagnostic(&mut self, e: &Diagnostic) -> String {
        let at = self.at(e.span);
        match &e.hint {
            Some(hint) => format!("hinted({:?}, {:?}, {at})", e.message, hint),
            None => format!("error({:?}, {at})", e.message),
        }
    }

    /// What `inside` writes, apart.
    pub fn apart<T>(&mut self, inside: impl FnOnce(&mut Self) -> Res<T>) -> Res<(String, T)> {
        let before = std::mem::take(&mut self.out);
        let result = inside(self);
        let written = std::mem::replace(&mut self.out, before);
        Ok((written, result?))
    }

    // ---------- Variables ----------

    fn repr_of(&self, place: Place) -> Repr {
        Repr::of(&self.facts.of_place(self.proto, place))
    }

    fn is_param(&self, slot: u32) -> bool {
        let proto = self.facts.parts.protos[self.proto as usize].as_ref();
        proto.is_some_and(|p| (slot as usize) < p.params.len())
    }

    fn cell(&self, place: Place) -> String {
        match place {
            Place::Cell(i) => format!("c.at({i})"),
            Place::Upvalue(i) => format!("&up[{i}]"),
            _ => unreachable!("only shared variables have a cell"),
        }
    }

    pub fn read(&mut self, place: Place, span: Span) -> Val {
        let repr = self.repr_of(place);
        match place {
            Place::Slot(i) if self.is_param(i) => Val::borrowed(format!("s{i}"), repr),
            Place::Slot(i) => Val::variable(format!("s{i}"), repr),
            Place::Global(g) if self.main_only.contains(&g) => {
                Val::variable(format!("g{g}"), repr)
            }
            Place::Global(g) => {
                // The ones of the runtime may have any value until they get another.
                let repr = match (g as usize) < self.facts.natives.len() {
                    true => Repr::Any,
                    false => repr,
                };
                let at = self.at(span);
                self.try_temp(format!("rt.global::<{}>({g}, {at})", repr.rust()), repr)
            }
            Place::Cell(_) | Place::Upvalue(_) => {
                let (at, cell) = (self.at(span), self.cell(place));
                self.try_temp(format!("read_cell::<{}>({cell}, {at})", repr.rust()), repr)
            }
        }
    }

    pub fn set(&mut self, place: Place, value: &Val, mutable: bool) {
        let repr = self.repr_of(place);
        match place {
            Place::Slot(i) => self.put(format!("s{i} = {};", value.owned(repr))),
            Place::Global(g) if self.main_only.contains(&g) => {
                self.put(format!("g{g} = {};", value.owned(repr)))
            }
            Place::Global(g) => {
                let v = self.temp(value.owned(Repr::Any), Repr::Any);
                self.put(format!("rt.set_global({g}, {}, {mutable});", v.raw()));
            }
            Place::Cell(_) | Place::Upvalue(_) => {
                let cell = self.cell(place);
                self.put(format!("set_cell({cell}, {});", value.owned(Repr::Any)));
            }
        }
    }

    // ---------- Actions ----------

    pub fn param_repr(&self, proto: &Proto, i: usize) -> Repr {
        Repr::of(&self.facts.of_place(proto.id, proto.params[i].place))
    }

    pub fn result_repr(&self, proto: u32) -> Repr {
        Repr::of_result(&self.facts.of_result(proto))
    }

    /// The function of an action (`f7`), its body (`b7`) and the one that takes its arguments
    /// from the stack (`d7`), for whoever calls it without knowing which one it is.
    fn action(&mut self, proto: &Proto) -> Res<String> {
        let id = proto.id;
        self.proto = id;
        self.next = 0;
        self.exit = Exit::Leave;
        self.loops.clear();
        let result = if id == 0 { Repr::Any } else { self.result_repr(id) };
        let mut params = String::new();
        let mut names = String::new();
        for (i, param) in proto.params.iter().enumerate() {
            let repr = self.param_repr(proto, i).param();
            let ty = match param.default {
                Some(_) => format!("Option<{repr}>"),
                None => repr,
            };
            let _ = write!(params, ", p{i}: {ty}");
            let _ = write!(names, ", p{i}");
        }
        if !proto.captures.is_empty() {
            params.insert_str(0, ", up: &Outer");
            names.insert_str(0, ", up");
        }
        let (body, _) = self.apart(|e| e.body(proto, result))?;
        let mut out = String::new();
        let ty = result.rust();
        let _ = writeln!(out, "// {}", proto.name.as_str().replace('\n', " "));
        let _ = write!(out, "#[inline]\nfn b{id}(rt: &mut Rt{params}) -> Res<{ty}> {{\n{body}}}\n");
        if id == 0 {
            let _ = writeln!(out, "fn d0(rt: &mut Rt, _: usize, _: Option<&[bool]>, _: &Span) -> Res<Value> {{ b0(rt) }}");
            return Ok(out);
        }
        let _ = writeln!(
            out,
            "fn f{id}(rt: &mut Rt, at: &Span{params}) -> Res<{ty}> {{\nenter(rt, at)?;\n\
             match b{id}(rt{names}) {{ Ok(v) => Ok(v), Err(e) => Err(left(rt, e, {id}, at)) }}\n}}"
        );
        let mut take = String::new();
        let mut given = String::new();
        if !proto.captures.is_empty() {
            take.push_str("let up = &rt.outer();\n");
            given.push_str(", up");
        }
        for (i, param) in proto.params.iter().enumerate() {
            let repr = self.param_repr(proto, i);
            let by = if repr.is_plain() { "" } else { "&" };
            let ty = repr.rust();
            if param.default.is_some() {
                let _ = writeln!(take, "let p{i} = a.maybe(rt, {i}).map(<{ty}>::take);");
                given.push_str(&match repr.is_plain() {
                    true => format!(", p{i}"),
                    false => format!(", p{i}.as_ref()"),
                });
            } else {
                let _ = writeln!(take, "let p{i} = <{ty}>::take(a.take(rt, {i}));");
                let _ = write!(given, ", {by}p{i}");
            }
        }
        let _ = writeln!(
            out,
            "fn d{id}(rt: &mut Rt, count: usize, given: Option<&[bool]>, at: &Span) -> Res<Value> {{\n\
             let a = Args::new(rt, count, given);\n{take}match f{id}(rt, at{given}) {{ Ok(v) => Ok(v.value()), Err(e) => Err(e) }}\n}}"
        );
        Ok(out)
    }

    fn body(&mut self, proto: &Proto, result: Repr) -> Res<()> {
        if proto.cells > 0 {
            self.put(format!("let mut c = Cells::<{}>::new();", proto.cells));
        }
        let mut steps = Vec::new();
        all_steps(&proto.body, &mut steps);
        for slot in proto.params.len()..proto.slots {
            let repr = self.repr_of(Place::Slot(slot as u32));
            self.put(format!("let mut s{slot}: {};", repr.rust()));
        }
        if proto.id == 0 {
            let mut globals: Vec<u32> = self.main_only.iter().copied().collect();
            globals.sort_unstable();
            for g in globals {
                let repr = self.repr_of(Place::Global(g));
                self.put(format!("let mut g{g}: {};", repr.rust()));
            }
        }
        self.renew(&proto.body.fresh);
        for (i, param) in proto.params.iter().enumerate() {
            let repr = self.param_repr(proto, i);
            let mut name = format!("p{i}");
            if let Some(default) = &param.default {
                let (code, v) = self.apart(|e| e.expr(default))?;
                let made = v.owned(repr);
                let (keep, lent) = match repr.is_plain() {
                    true => (String::new(), made),
                    false => (format!("let k{i};\n"), format!("{{ k{i} = {made}; &k{i} }}")),
                };
                self.put(format!(
                    "{keep}let p{i} = match p{i} {{ Some(v) => v, None => {{\n{code}{lent} }} }};"
                ));
                name = format!("p{i}");
            }
            match param.place {
                Place::Slot(s) => self.put(format!("let s{s} = {name};")),
                place => {
                    let v = Val::borrowed(name, repr);
                    self.set(place, &v, false);
                }
            }
        }
        self.steps(&proto.body.steps)?;
        // Whoever gives a value by all its paths never gets to the end.
        self.put(match result {
            _ if !self.facts.falls[proto.id as usize] => "never()",
            Repr::Nothing => "Ok(())",
            Repr::Any => "Ok(Value::Void)",
            _ => "never()",
        });
        Ok(())
    }

    fn renew(&mut self, fresh: &std::ops::Range<u32>) {
        if !fresh.is_empty() {
            self.put(format!("c.renew({}, {});", fresh.start, fresh.end));
        }
    }

    // ---------- Statements ----------

    fn steps(&mut self, steps: &[Step]) -> Res<()> {
        steps.iter().try_for_each(|s| self.step(s))
    }

    fn block(&mut self, block: &Block) -> Res<()> {
        self.renew(&block.fresh);
        self.steps(&block.steps)
    }

    /// The code of a block, to put it inside something else.
    fn block_code(&mut self, block: &Block) -> Res<String> {
        Ok(self.apart(|e| e.block(block))?.0)
    }

    fn step(&mut self, step: &Step) -> Res<()> {
        match &step.kind {
            StepKind::Eval(node) => {
                self.expr(node)?;
            }
            StepKind::Set {
                place,
                value,
                mutable,
            } => {
                let v = self.expr(value)?;
                self.set(*place, &v, *mutable);
            }
            StepKind::AssignGlobal { global, value } => {
                let v = self.expr(value)?;
                if !self.main_only.contains(global) {
                    let at = self.at(step.span);
                    // Kept here: the check may leave before the value is used.
                    let v = self.temp(v.owned(Repr::Any), Repr::Any);
                    let check = self.check(format!("rt.can_change({global}, {at})"));
                    self.put(format!("{check};\nrt.set_global({global}, {}, true);", v.raw()));
                } else {
                    self.set(Place::Global(*global), &v, true);
                }
            }
            StepKind::AddToSlot { slot, value } => {
                self.add_to(Place::Slot(*slot), format!("s{slot}"), value, step.span)?;
            }
            StepKind::AddToGlobal { global, value } => {
                if self.main_only.contains(global) {
                    let name = format!("g{global}");
                    return self.add_to(Place::Global(*global), name, value, step.span);
                }
                let at = self.at(step.span);
                let check = self.check(format!("rt.can_change({global}, {at})"));
                self.put(format!("{check};"));
                let more = self.expr(value)?;
                let more = self.temp(more.owned(Repr::Any), Repr::Any);
                let code = self.check(format!("rt.add_to_global({global}, &{}, {at})", more.raw()));
                self.put(format!("{code};"));
            }
            StepKind::SetIndex {
                object,
                index,
                value,
            } => {
                let v = self.expr(value)?;
                let target = self.expr(object)?;
                let i = self.expr(index)?;
                let at = self.at(step.span);
                let v = v.owned(Repr::Any);
                let code = match (target.repr, i.repr) {
                    (Repr::List, Repr::Int) => {
                        let list = target.by_ref(Repr::List);
                        self.check(format!("list_set({list}, {}, {v}, {at})", i.raw()))
                    }
                    (Repr::Map, Repr::Text) => {
                        let map = target.by_ref(Repr::Map);
                        format!("map_set({map}, {}, {v})", i.by_ref(Repr::Text))
                    }
                    _ => {
                        let index_at = self.at(index.span);
                        let (target, i) = (target.by_ref(Repr::Any), i.by_ref(Repr::Any));
                        self.check(format!("set_index({target}, {i}, {v}, {index_at}, {at})"))
                    }
                };
                self.put(format!("{code};"));
            }
            StepKind::SetField {
                object,
                field,
                value,
            } => {
                let v = self.expr(value)?;
                let ty = self.facts.of_node(object);
                let target = self.expr(object)?;
                let code = match self.field_place(&ty, field) {
                    Some(i) if target.repr == Repr::Shape => {
                        let shape = target.by_ref(Repr::Shape);
                        format!("set_field_at({shape}, {i}, {})", v.owned(Repr::Any))
                    }
                    _ => {
                        let at = self.at(object.span);
                        let name = self.text(field);
                        let (target, v) = (target.by_ref(Repr::Any), v.owned(Repr::Any));
                        self.check(format!("set_field({target}, {}, {v}, {at})", name.raw()))
                    }
                };
                self.put(format!("{code};"));
            }
            StepKind::OpenMap {
                names,
                rest,
                mutable,
                value,
            } => self.open_map(names, *rest, *mutable, value, step.span)?,
            StepKind::OpenList {
                names,
                rest,
                mutable,
                value,
            } => self.open_list(names, *rest, *mutable, value, step.span)?,
            StepKind::Shape(code) => {
                let i = self.facts.parts.shapes.iter().position(|s| std::sync::Arc::ptr_eq(s, code));
                let i = i.expect("every shape was kept");
                let at = self.at(step.span);
                let code = self.check(format!("rt.shape_starts({i}, {at})"));
                self.put(format!("{code};"));
            }
            StepKind::Contract { id, .. } => {
                // The declarations with one number are in order, and the last one stays.
                let all = self.facts.parts.contracts.iter().enumerate();
                let same: Vec<usize> = all.filter(|(_, (c, _))| c == id).map(|(i, _)| i).collect();
                let [i] = same[..] else {
                    return Err("dos contratos con el mismo nombre".into());
                };
                self.put(format!("rt.contract_starts({i});"));
            }
            StepKind::Enum { place, variants } => {
                let (first, last) = match variants.first() {
                    Some(v) => {
                        let first = self.facts.variant_id(v) as usize;
                        (first, first + variants.len())
                    }
                    None => (0, 0),
                };
                let map = self.temp(format!("rt.options_map({first}, {last})"), Repr::Map);
                self.set(*place, &map, false);
            }
            // The modules are already in place.
            StepKind::Use { .. } => {}
            StepKind::Spawn(proto) => {
                let code = self.lambda(proto);
                let at = self.at(step.span);
                let code = self.check(format!("rt.spawn({}, {at})", code.raw()));
                self.put(format!("{code};"));
            }
            StepKind::Give(value) => {
                let result = match self.proto {
                    0 => Repr::Any,
                    id => self.result_repr(id),
                };
                let v = match value {
                    Some(node) => self.expr(node)?,
                    None => Val::fresh("Value::Void", Repr::Any),
                };
                self.put(format!("return Ok({});", v.owned(result)));
            }
            StepKind::Say(node) => {
                let v = self.expr(node)?;
                let at = self.at(node.span);
                let code = match v.repr {
                    Repr::Int => format!("say_int(rt, {})", v.raw()),
                    _ => self.check(format!("say(rt, {}, {at})", v.by_ref(Repr::Any))),
                };
                self.put(format!("{code};"));
            }
            StepKind::When {
                condition,
                then,
                other,
            } => {
                let condition = self.condition(condition, "si")?;
                let then = self.block_code(then)?;
                match other {
                    None => self.put(format!("if {condition} {{\n{then}}}")),
                    Some(other) => {
                        let other = self.block_code(other)?;
                        self.put(format!("if {condition} {{\n{then}}} else {{\n{other}}}"));
                    }
                }
            }
            StepKind::Match { subject, arms } => {
                let ty = self.facts.of_node(subject);
                let v = self.expr(subject)?.shared();
                let end = self.label('m');
                let is_covered = self.facts.covers(&ty, arms);
                let (code, _) = self.apart(|e| {
                    for arm in arms {
                        let is_sure = arm.guard.is_none() && super::infer::is_open(&arm.pattern);
                        e.arm(arm, &v, &ty, |e| {
                            e.block(&arm.body)?;
                            e.put(format!("break {end};"));
                            Ok(())
                        })?;
                        if is_sure {
                            break;
                        }
                    }
                    if is_covered {
                        e.put("never()");
                    }
                    Ok(())
                })?;
                self.put(format!("{end}: {{\n{code}}}"));
            }
            StepKind::Times { count, body } => {
                let n = self.expr(count)?;
                let n = match n.repr {
                    Repr::Int => n,
                    _ => {
                        let at = self.at(count.span);
                        self.try_temp(format!("times({}, {at})", n.by_ref(Repr::Any)), Repr::Int)
                    }
                };
                let body = self.turn(body, |_| Ok(()))?;
                self.put(format!("{}for _ in 0..{} {{\n{}}}", body.0, n.raw(), body.1));
            }
            StepKind::While { condition, body } => {
                let label = self.label('l');
                self.loops.push(label.clone());
                let (code, _) = self.apart(|e| {
                    let condition = e.condition(condition, "bucle mientras")?;
                    e.put(format!("if !{condition} {{ break {label}; }}"));
                    e.block(body)
                })?;
                self.loops.pop();
                self.put(format!("{label}: loop {{\n{code}}}"));
            }
            StepKind::Each {
                var,
                iterable,
                body,
            } => self.each(*var, iterable, body)?,
            StepKind::Pairs {
                key,
                value,
                iterable,
                body,
            } => {
                let source = self.expr(iterable)?;
                let at = self.at(iterable.span);
                let pairs = self.check(format!("rt.walk_pairs({}, {at})", source.by_ref(Repr::Any)));
                let (label, body) = self.turn(body, |e| {
                    e.set(*key, &Val::fresh("k", Repr::Any), false);
                    e.set(*value, &Val::fresh("v", Repr::Any), false);
                    Ok(())
                })?;
                self.put(format!("{label}for (k, v) in {pairs} {{\n{body}}}"));
            }
            StepKind::Try {
                body,
                error,
                handler,
            } => {
                let done = self.label('d');
                let caught = self.label('e');
                let outer = std::mem::replace(&mut self.exit, Exit::Handler(caught.clone()));
                let body = self.block_code(body);
                self.exit = outer;
                let body = body?;
                let (handler, _) = self.apart(|e| {
                    e.renew(&handler.fresh);
                    if let Some(place) = error {
                        let text = e.temp("Text::from(error.message)", Repr::Text);
                        e.set(*place, &text, false);
                    }
                    e.steps(&handler.steps)
                })?;
                self.put(format!(
                    "{done}: {{\nlet error: Fail = {caught}: {{\n{body}break {done};\n}};\n{handler}}}"
                ));
            }
            StepKind::Stop | StepKind::Skip => {
                let Some(label) = self.loops.last() else {
                    return Err("'parar' o 'seguir' fuera de un 'bucle'".into());
                };
                let word = match step.kind {
                    StepKind::Stop => "break",
                    _ => "continue",
                };
                self.put(format!("{word} {label};"));
            }
            StepKind::Fail(e) => {
                let error = self.diagnostic(e);
                let code = self.throw(error);
                self.put(format!("{code};"));
            }
        }
        Ok(())
    }

    /// The label and the code of the body of a loop, after `first` gives it its variables.
    fn turn(
        &mut self,
        body: &Block,
        first: impl FnOnce(&mut Self) -> Res<()>,
    ) -> Res<(String, String)> {
        let label = self.label('l');
        self.loops.push(label.clone());
        let code = self.apart(|e| {
            e.renew(&body.fresh);
            first(e)?;
            e.steps(&body.steps)
        });
        self.loops.pop();
        Ok((format!("{label}: "), code?.0))
    }

    /// `x += e` on a variable of the action.
    fn add_to(&mut self, place: Place, name: String, value: &Node, span: Span) -> Res<()> {
        let mut more = self.expr(value)?;
        if more.raw() == name && !more.repr.is_plain() {
            // `x += x`: Rust does not lend a variable while it changes.
            more = self.temp(more.owned(more.repr), more.repr);
        }
        let at = self.at(span);
        let code = match (self.repr_of(place), more.repr) {
            (Repr::Int, Repr::Int) => {
                let sum = self.check(format!("int_add({name}, {}, {at})", more.raw()));
                format!("{name} = {sum}")
            }
            (Repr::Float, Repr::Float) => format!("{name} += {}", more.raw()),
            (Repr::Float, Repr::Int) => format!("{name} += {} as f64", more.raw()),
            (Repr::Text, Repr::Text) => format!("{name}.push_str({})", more.by_ref(Repr::Text)),
            (Repr::Any, _) => {
                let more = more.by_ref(Repr::Any);
                self.check(format!("add_to(rt, &mut {name}, {more}, {at})"))
            }
            (repr, _) => {
                // Only an operator of a shape, or an error, can get here.
                let old = Val::variable(&name, repr).by_ref(Repr::Any);
                let more = more.by_ref(Repr::Any);
                let sum = self.try_temp(format!("operate(rt, Op::Add, {old}, {more}, {at})"), Repr::Any);
                format!("{name} = {}", sum.owned(repr))
            }
        };
        self.put(format!("{code};"));
        Ok(())
    }

    fn each(&mut self, var: Place, iterable: &Node, body: &Block) -> Res<()> {
        if let Some(numbers) = self.numbers(iterable)? {
            let (label, body) = self.turn(body, |e| {
                e.set(var, &Val::fresh("n", Repr::Int), false);
                Ok(())
            })?;
            self.put(format!("{label}for n in {numbers} {{\n{body}}}"));
            return Ok(());
        }
        let ty = self.facts.of_node(iterable);
        let source = self.expr(iterable)?;
        let (items, repr) = match source.repr {
            // The loop goes through the elements that there were when it started.
            Repr::List => (format!("{}.borrow().clone()", source.raw()), Repr::Any),
            Repr::Text => (format!("chars({})", source.by_ref(Repr::Text)), Repr::Text),
            _ => {
                let _ = ty;
                let at = self.at(iterable.span);
                let walk = self.check(format!("rt.walk({}, {at})", source.by_ref(Repr::Any)));
                let name = self.name();
                self.put(format!("let mut {name} = {walk};"));
                let next = self.check(format!("{name}.next(rt, *{at})"));
                let (label, body) = self.turn(body, |e| {
                    e.set(var, &Val::fresh("v", Repr::Any), false);
                    Ok(())
                })?;
                self.put(format!("{label}while let Some(v) = {next} {{\n{body}}}"));
                return Ok(());
            }
        };
        let (label, body) = self.turn(body, |e| {
            e.set(var, &Val::fresh("v", repr), false);
            Ok(())
        })?;
        let name = self.name();
        self.put(format!("let {name} = {items};\n{label}for v in {name} {{\n{body}}}"));
        Ok(())
    }

    /// The numbers of a range written in a loop.
    fn numbers(&mut self, iterable: &Node) -> Res<Option<String>> {
        let args = match &iterable.op {
            Op::Binary {
                op: umbrix_ast::BinaryOp::Range,
                sides,
            } => &sides[..],
            Op::CallNative { native, args } if native.full_name() == "range" => &args[..],
            _ => return Ok(None),
        };
        let values: Vec<Val> = args.iter().map(|a| self.expr(a)).collect::<Res<_>>()?;
        let at = self.at(iterable.span);
        let ints = values.iter().take(3).all(|v| v.repr == Repr::Int);
        let with_end = match args.get(3).map(|a| &a.op) {
            None => Some(false),
            Some(Op::Bool(b)) => Some(*b),
            Some(_) => None,
        };
        if let (true, Some(with_end), 2..=4) = (ints, with_end, args.len()) {
            let (from, to) = (values[0].raw(), values[1].raw());
            let step = values.get(2).map_or("1i64", |v| v.raw());
            return Ok(Some(match (step, with_end) {
                ("1i64", false) => format!("{from}..{to}"),
                ("1i64", true) => format!("{from}..={to}"),
                _ => self.check(format!("numbers({from}, {to}, {step}, {with_end}, {at})")),
            }));
        }
        let values: Vec<String> = values.iter().map(|v| v.owned(Repr::Any)).collect();
        Ok(Some(self.check(format!("numbers_of(&[{}], {at})", values.join(", ")))))
    }

    fn open_map(
        &mut self,
        names: &[(umbrix_eval::Text, Place)],
        rest: Option<Place>,
        mutable: bool,
        value: &Node,
        span: Span,
    ) -> Res<()> {
        let source = self.expr(value)?;
        let at = self.at(span);
        let fields = self.name();
        let code = self.check(format!("open_map({}, {at})", source.by_ref(Repr::Any)));
        self.put(format!("let {fields} = {code};"));
        let mut keys = Vec::new();
        for (name, place) in names {
            let key = self.text(name);
            let v = self.temp(
                format!("{fields}.get_name({}).cloned().unwrap_or(Value::Void)", key.raw()),
                Repr::Any,
            );
            self.set(*place, &v, mutable);
            keys.push(key.raw().to_string());
        }
        if let Some(rest) = rest {
            let map = self.temp(format!("rest_of(&{fields}, &[{}])", keys.join(", ")), Repr::Map);
            self.set(rest, &map, mutable);
        }
        Ok(())
    }

    fn open_list(
        &mut self,
        names: &[Place],
        rest: Option<Place>,
        mutable: bool,
        value: &Node,
        span: Span,
    ) -> Res<()> {
        let source = self.expr(value)?;
        let at = self.at(span);
        let needed = names.len();
        let code = format!("open_list({}, {needed}, {at})", source.by_ref(Repr::Any));
        let list = self.try_temp(code, Repr::List);
        for (i, place) in names.iter().enumerate() {
            let v = self.temp(format!("list_get(&{}, {i})", list.raw()), Repr::Any);
            self.set(*place, &v, mutable);
        }
        if let Some(rest) = rest {
            let others = self.temp(format!("list_from(&{}, {needed})", list.raw()), Repr::List);
            self.set(rest, &others, mutable);
        }
        Ok(())
    }

    // ---------- Patterns ----------

    /// A case: `inside` is what to do when the value fits, and never goes on.
    pub fn arm<T>(
        &mut self,
        arm: &Arm<T>,
        value: &Val,
        ty: &Ty,
        inside: impl FnOnce(&mut Self) -> Res<()>,
    ) -> Res<()> {
        let no = self.label('a');
        let (code, _) = self.apart(|e| {
            e.renew(&arm.fresh);
            e.pattern(&arm.pattern, value, ty, &no)?;
            if let Some(guard) = &arm.guard {
                let fits = e.condition(guard, "segun")?;
                e.put(format!("if !{fits} {{ break {no}; }}"));
            }
            inside(e)
        })?;
        self.put(format!("{no}: {{\n{code}}}"));
        Ok(())
    }

    /// Goes to `no` if the value does not fit.
    fn pattern(&mut self, pattern: &Pattern, value: &Val, ty: &Ty, no: &str) -> Res<()> {
        match pattern {
            Pattern::Anything => {}
            Pattern::Bind(place) => self.set(*place, value, false),
            Pattern::Equal(node) => {
                let named = self.facts.variant_named(node);
                if let Some(i) = named.filter(|_| !ty.may(super::infer::kind::SHAPE)) {
                    let v = value.by_ref(Repr::Any);
                    self.put(format!("if !is_variant(rt, {v}, {i}) {{ break {no}; }}"));
                    return Ok(());
                }
                let expected = self.expr(node)?;
                let is_same = match (value.repr, expected.repr) {
                    (a, b) if a == b && a.is_plain() => {
                        format!("{} == {}", value.raw(), expected.raw())
                    }
                    (Repr::Text, Repr::Text) => {
                        format!("*{} == *{}", value.by_ref(Repr::Text), expected.by_ref(Repr::Text))
                    }
                    _ => {
                        let at = self.at(node.span);
                        let (v, x) = (value.by_ref(Repr::Any), expected.by_ref(Repr::Any));
                        self.check(format!("fits(rt, {v}, {x}, {at})"))
                    }
                };
                self.put(format!("if !({is_same}) {{ break {no}; }}"));
            }
            Pattern::Within(from, to, with_end) => {
                let from = self.expr(from)?;
                let to = self.expr(to)?;
                let sides = [value.repr, from.repr, to.repr];
                let fits = if sides == [Repr::Int; 3] || sides == [Repr::Float; 3] {
                    let (v, a, b) = (value.raw(), from.raw(), to.raw());
                    format!("{a} <= {v} && {v} <{} {b}", if *with_end { "=" } else { "" })
                } else {
                    let [v, a, b] = [value, &from, &to].map(|x| x.by_ref(Repr::Any));
                    format!("within({v}, {a}, {b}, {with_end})")
                };
                self.put(format!("if !({fits}) {{ break {no}; }}"));
            }
            Pattern::Variant { path, args, span } => {
                let named = self.facts.variant_named(path).filter(|i| {
                    self.facts.parts.variants[*i as usize].fields.len() == args.len()
                });
                let v = match value.repr {
                    Repr::Any => value.shared(),
                    _ => self.temp(value.owned(Repr::Any), Repr::Any).shared(),
                };
                let v = v.by_ref(Repr::Any);
                match named {
                    Some(i) => self.put(format!("if !is_variant(rt, {v}, {i}) {{ break {no}; }}")),
                    None => {
                        let path = self.expr(path)?;
                        let at = self.at(*span);
                        let info = self.name();
                        let code = format!(
                            "variant_in_pattern({}, {}, {at})",
                            path.by_ref(Repr::Any),
                            args.len()
                        );
                        let code = self.check(code);
                        self.put(format!(
                            "let {info} = {code};\nif !matches_variant({v}, &{info}) {{ break {no}; }}"
                        ));
                    }
                }
                for (i, p) in args.iter().enumerate() {
                    if matches!(p, Pattern::Anything) {
                        continue;
                    }
                    // Without a name, any of the options could be there.
                    let ty = match named {
                        Some(n) => self.facts.of_data(n, i as u32),
                        None => Ty::unknown(),
                    };
                    let repr = Repr::of(&ty);
                    let x = self.temp(format!("data_of::<{}>({v}, {i})", repr.rust()), repr);
                    self.pattern(p, &x.shared(), &ty, no)?;
                }
            }
            Pattern::List { items, rest } => {
                let found = self.name();
                let (needed, open) = (items.len(), rest.is_some());
                let v = value.by_ref(Repr::Any);
                self.put(format!(
                    "let Some({found}) = items_for({v}, {needed}, {open}) else {{ break {no} }};"
                ));
                let ty = self.facts.of_items(ty);
                let repr = Repr::of(&ty);
                for (i, p) in items.iter().enumerate() {
                    if matches!(p, Pattern::Anything) {
                        continue;
                    }
                    let x = self.temp(format!("<{}>::of(&{found}[{i}])", repr.rust()), repr);
                    self.pattern(p, &x.shared(), &ty, no)?;
                }
                if let Some(Some(place)) = rest {
                    let list = format!("new_list({found}[{needed}..].to_vec())");
                    let list = self.temp(list, Repr::List);
                    self.set(*place, &list, false);
                }
            }
            Pattern::Map(fields) => {
                let v = match value.repr {
                    Repr::Any => value.shared(),
                    _ => self.temp(value.owned(Repr::Any), Repr::Any).shared(),
                };
                let v = v.by_ref(Repr::Any);
                if fields.is_empty() {
                    self.put(format!("if !has_entries({v}) {{ break {no}; }}"));
                }
                let any = Ty::unknown();
                for (key, p) in fields {
                    let key = self.text(key);
                    let x = self.name();
                    self.put(format!(
                        "let Some({x}) = entry({v}, {}) else {{ break {no} }};",
                        key.raw()
                    ));
                    self.pattern(p, &Val::variable(x, Repr::Any), &any, no)?;
                }
            }
            Pattern::Any(options) => {
                let yes = self.label('y');
                let (code, _) = self.apart(|e| {
                    for p in options {
                        let next = e.label('n');
                        let (code, _) = e.apart(|e| {
                            e.pattern(p, value, ty, &next)?;
                            e.put(format!("break {yes};"));
                            Ok(())
                        })?;
                        e.put(format!("{next}: {{\n{code}}}"));
                    }
                    Ok(())
                })?;
                self.put(format!("{yes}: {{\n{code}break {no};\n}}"));
            }
        }
        Ok(())
    }

    /// A condition as a Rust `bool`.
    pub fn condition(&mut self, node: &Node, place: &str) -> Res<String> {
        let v = self.expr(node)?;
        if v.repr == Repr::Bool {
            return Ok(v.raw().to_string());
        }
        let at = self.at(node.span);
        let v = self.try_temp(format!("truth({}, {place:?}, {at})", v.by_ref(Repr::Any)), Repr::Bool);
        Ok(v.raw().to_string())
    }

    /// Writes `value ?? fallback`. The first part leaves its value with `break` and the label
    /// it receives, or ends without one.
    pub fn with_fallback(
        &mut self,
        repr: Repr,
        value: impl FnOnce(&mut Self, &str) -> Res<()>,
        fallback: &Node,
    ) -> Res<Val> {
        let found = self.label('v');
        let missing = self.label('x');
        let outer = std::mem::replace(&mut self.exit, Exit::Fallback(missing.clone()));
        let first = self.apart(|e| value(e, &found));
        self.exit = outer;
        let (first, _) = first?;
        let (second, v) = self.apart(|e| e.expr(fallback))?;
        Ok(self.temp(
            format!("{found}: {{\n{missing}: {{\n{first}}}\n{second}{}\n}}", v.owned(repr)),
            repr,
        ))
    }

    /// The outer variables that an action takes with it.
    pub fn captures(&mut self, proto: &Proto) -> String {
        let cells: Vec<String> = proto
            .captures
            .iter()
            .map(|c| match c {
                Capture::Cell(i) => format!("Rc::clone(c.at({i}))"),
                Capture::Upvalue(i) => format!("Rc::clone(&up[{i}])"),
            })
            .collect();
        format!("Rc::from([{}])", cells.join(", "))
    }

    pub fn lambda(&mut self, proto: &Proto) -> Val {
        let cells = self.captures(proto);
        self.temp(format!("rt.close({}, {cells})", proto.id), Repr::Any)
    }

    /// The position of a field, the same in every shape that the object can be.
    pub fn field_place(&self, ty: &Ty, name: &str) -> Option<usize> {
        let shapes = self.facts.regular_shapes(ty)?;
        let mut places = shapes
            .iter()
            .map(|(_, s)| s.fields.iter().position(|f| f == name));
        let first = places.next()??;
        places.all(|p| p == Some(first)).then_some(first)
    }

    pub fn fixed(&self, global: u32) -> Option<Fixed> {
        self.facts.fixed.get(&global).copied()
    }

    /// The error of a value of the program that always fails.
    pub fn failure(&mut self, e: &Diagnostic) -> Val {
        let error = self.diagnostic(e);
        let code = self.throw(error);
        self.temp(format!("{{ {code} }}"), Repr::Any)
    }
}
