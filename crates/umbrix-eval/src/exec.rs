//! Runs resolved code.

use crate::ir::*;
use crate::link::declared;
use crate::modules;
use crate::native::{Hot, Native};
use crate::text::Text;
use crate::value::{
    compare_int_float, CellRef, Closure, ShapeDef, ShapeInstance, Value, VariantValue,
};
use crate::value_map::ValueMap;
use crate::{builtins, collections, permissions, resolve, tensor, Interpreter};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;
use std::sync::Arc;
use umbrix_ast::{BinaryOp, Diagnostic, DiagnosticKind, Span};

pub type Fail = Box<Diagnostic>;
pub type Res<T> = Result<T, Fail>;

#[cold]
pub fn fail(message: impl Into<String>, span: Span) -> Fail {
    Box::new(Diagnostic::new(DiagnosticKind::RuntimeError, message, span))
}

#[cold]
pub fn fail_with(message: impl Into<String>, hint: &str, span: Span) -> Fail {
    Box::new(Diagnostic::new(DiagnosticKind::RuntimeError, message, span).with_hint(hint))
}

enum Flow {
    Next,
    Give(Value),
    Stop,
    Skip,
}

/// Stops the loop or leaves the action when the body asked for it.
macro_rules! after_turn {
    ($flow:expr) => {
        match $flow {
            Flow::Next | Flow::Skip => {}
            Flow::Stop => break,
            give => return Ok(give),
        }
    };
}

/// Address close to the top of the native stack.
#[inline(always)]
pub fn stack_position() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

impl Interpreter {
    // ---------- Variables ----------

    #[inline]
    pub(crate) fn read(&self, place: Place, span: Span) -> Res<Value> {
        match place {
            Place::Slot(i) => Ok(self.stack[self.base + i as usize].clone()),
            Place::Global(i) => match &self.globals[i as usize].value {
                Some(v) => Ok(v.clone()),
                None => Err(fail(
                    format!("Variable no definida '{}'", self.globals[i as usize].name),
                    span,
                )),
            },
            Place::Cell(i) => Self::open(self.cell(i), span),
            Place::Upvalue(i) => Self::open(&self.upvalues[i as usize], span),
        }
    }

    fn cell(&self, i: u32) -> &CellRef {
        self.cells[self.cell_base + i as usize]
            .as_ref()
            .expect("blocks renew their cells when they start")
    }

    fn open(cell: &CellRef, span: Span) -> Res<Value> {
        cell.borrow()
            .clone()
            .ok_or_else(|| fail("Esta variable se usa antes de su declaración", span))
    }

    #[inline(always)]
    fn set(&mut self, place: Place, value: Value, mutable: bool) {
        if let Place::Slot(i) = place {
            self.stack[self.base + i as usize] = value;
            return;
        }
        self.set_shared(place, value, mutable);
    }

    fn set_shared(&mut self, place: Place, value: Value, mutable: bool) {
        match place {
            Place::Slot(i) => self.stack[self.base + i as usize] = value,
            Place::Cell(i) => *self.cell(i).borrow_mut() = Some(value),
            Place::Upvalue(i) => *self.upvalues[i as usize].borrow_mut() = Some(value),
            Place::Global(i) => {
                let global = &mut self.globals[i as usize];
                global.value = Some(value);
                global.mutable = mutable;
            }
        }
    }

    fn check_global(&self, i: u32, span: Span) -> Res<()> {
        let global = &self.globals[i as usize];
        if global.value.is_none() {
            return Err(fail(
                format!("Variable no definida '{}'", global.name),
                span,
            ));
        }
        if !global.mutable {
            return Err(fail(
                format!(
                    "No se puede modificar '{}' (definida con 'fijo')",
                    global.name
                ),
                span,
            ));
        }
        Ok(())
    }

    // ---------- Calls ----------

    /// Runs a whole file. The flag tells whether it ended with a `give`.
    pub(crate) fn run_main(&mut self, proto: &Proto) -> Res<(Value, bool)> {
        self.sync_globals();
        let frame = self.enter_frame(proto, self.stack.len());
        let result = self.main_steps(&proto.body);
        self.leave_frame(frame);
        result
    }

    fn main_steps(&mut self, body: &Block) -> Res<(Value, bool)> {
        let mut last = Value::Void;
        for step in &body.steps {
            if let StepKind::Eval(node) = &step.kind {
                self.observe(step.span);
                last = self.eval(node)?;
                continue;
            }
            last = Value::Void;
            match self.step(step)? {
                Flow::Next => {}
                Flow::Give(v) => return Ok((v, true)),
                Flow::Stop => return Err(fail("'parar' fuera de un 'bucle'", step.span)),
                Flow::Skip => return Err(fail("'seguir' fuera de un 'bucle'", step.span)),
            }
        }
        Ok((last, false))
    }

    /// Reserves the variables of `proto`, whose arguments already are at `base`.
    #[inline(always)]
    fn enter_frame(&mut self, proto: &Proto, base: usize) -> SavedFrame {
        let saved = SavedFrame {
            base: self.base,
            cell_base: self.cell_base,
            stack_len: base,
            cells_len: self.cells.len(),
        };
        self.base = base;
        self.cell_base = self.cells.len();
        // Most actions have few variables besides their parameters.
        for _ in self.stack.len()..base + proto.slots {
            self.stack.push(Value::Void);
        }
        if proto.cells > 0 {
            self.cells.resize(self.cell_base + proto.cells, None);
        }
        saved
    }

    #[inline(always)]
    fn leave_frame(&mut self, saved: SavedFrame) {
        while self.stack.len() > saved.stack_len {
            // Numbers need no cleaning up.
            match self.stack.pop() {
                Some(Value::Int(_) | Value::Void) | None => {}
                Some(other) => drop(other),
            }
        }
        if self.cells.len() > saved.cells_len {
            free_unreachable(&self.cells[saved.cells_len..]);
            self.cells.truncate(saved.cells_len);
        }
        self.base = saved.base;
        self.cell_base = saved.cell_base;
    }

    /// Calls any value with the arguments on top of the stack, which it removes.
    #[inline]
    pub(crate) fn invoke(&mut self, f: &Value, count: usize, span: Span) -> Res<Value> {
        match f {
            Value::Action(c) if c.upvalues.is_empty() && c.this.is_none() => {
                self.call_proto(&c.proto, count, None, span)
            }
            Value::Action(c) => self.call_closure(c, count, None, span),
            Value::Builtin(native) => self.call_native(*native, count, span),
            Value::Constructor(info) => self.construct(info, count, None, span),
            other => {
                self.stack.truncate(self.stack.len() - count);
                Err(fail(
                    format!("No se puede invocar un valor de tipo '{}'", other.type_name()),
                    span,
                ))
            }
        }
    }

    pub(crate) fn invoke_value(&mut self, f: &Value, args: Vec<Value>, span: Span) -> Res<Value> {
        let count = args.len();
        self.stack.extend(args);
        self.invoke(f, count, span)
    }

    fn call_closure(
        &mut self,
        closure: &Rc<Closure>,
        mut count: usize,
        given: Option<&[bool]>,
        span: Span,
    ) -> Res<Value> {
        if let Some(this) = &closure.this {
            let at = self.stack.len() - count;
            self.stack.insert(at, this.clone());
            count += 1;
        }
        if closure.upvalues.is_empty() {
            return self.call_proto(&closure.proto, count, given, span);
        }
        let outer = std::mem::replace(&mut self.upvalues, Rc::clone(&closure.upvalues));
        let result = self.call_proto(&closure.proto, count, given, span);
        self.upvalues = outer;
        result
    }

    /// Runs an action whose first `count` parameters are on top of the stack. With named
    /// arguments all of them are, and `given` tells the ones that were left out.
    fn call_proto(
        &mut self,
        proto: &Proto,
        count: usize,
        given: Option<&[bool]>,
        span: Span,
    ) -> Res<Value> {
        let base = self.stack.len() - count;
        let hidden = proto.is_method as usize;
        if given.is_none() && !(proto.required + hidden..=proto.params.len()).contains(&count) {
            self.stack.truncate(base);
            return Err(wrong_count(proto, count - hidden, span));
        }
        if self.stack_base.abs_diff(stack_position()) > self.stack_budget {
            self.stack.truncate(base);
            return Err(fail_with(
                "Recursión demasiado profunda",
                "Revisa que la acción recursiva tenga un caso que la detenga",
                span,
            ));
        }
        let frame = self.enter_frame(proto, base);
        let started = self.is_traced.then(|| self.trace_call(proto, span));
        let result = self.run_action(proto, count, given);
        if let Some(started) = started {
            self.running.pop();
            self.profile_leave(proto, started);
        }
        self.leave_frame(frame);
        match result {
            Ok(Flow::Give(v)) => Ok(v),
            Ok(Flow::Next) => Ok(Value::Void),
            Ok(Flow::Stop | Flow::Skip) => Err(fail("'parar'/'seguir' fuera de un 'bucle'", span)),
            Err(mut e) => {
                e.leave(&proto.name, span);
                Err(e)
            }
        }
    }

    #[inline(always)]
    fn run_action(&mut self, proto: &Proto, count: usize, given: Option<&[bool]>) -> Res<Flow> {
        let body = &proto.body;
        self.renew(&body.fresh);
        if count < proto.params.len() || proto.cells > 0 || given.is_some() {
            for (i, param) in proto.params.iter().enumerate() {
                if given.map_or(i < count, |g| g[i]) {
                    if let Place::Cell(c) = param.place {
                        let v = std::mem::replace(&mut self.stack[self.base + i], Value::Void);
                        *self.cell(c).borrow_mut() = Some(v);
                    }
                } else if let Some(default) = &param.default {
                    // A default may use the parameters before it.
                    let v = self.eval(default)?;
                    self.set(param.place, v, false);
                }
            }
        }
        self.steps(&body.steps)
    }

    /// `Figura.Circulo(2.0)`
    fn construct(
        &mut self,
        info: &Arc<VariantInfo>,
        count: usize,
        given: Option<&[bool]>,
        span: Span,
    ) -> Res<Value> {
        let at = self.stack.len() - count;
        let mut values: Vec<Value> = self.stack.drain(at..).collect();
        if given.is_none() {
            let required = info.fields.iter().filter(|f| f.default.is_none()).count();
            if !(required..=info.fields.len()).contains(&count) {
                return Err(fail(
                    format!(
                        "La opción '{}.{}' lleva {} dato(s), pero recibió {}",
                        info.set,
                        info.name,
                        count_text(required, info.fields.len()),
                        count
                    ),
                    span,
                ));
            }
        }
        for (i, field) in info.fields.iter().enumerate() {
            if given.map_or(i < count, |g| g[i]) {
                continue;
            }
            let v = match &field.default {
                Some(code) => self.call_proto(code, 0, None, span)?,
                None => Value::Void,
            };
            match values.get_mut(i) {
                Some(slot) => *slot = v,
                None => values.push(v),
            }
        }
        Ok(Value::Variant(Rc::new(VariantValue {
            info: Arc::clone(info),
            values,
        })))
    }

    /// Evaluates the arguments onto the stack. On error it leaves the stack as it was.
    #[inline]
    fn push_args(&mut self, args: &[Node]) -> Res<()> {
        let mark = self.stack.len();
        for a in args {
            match self.eval(a) {
                Ok(v) => self.stack.push(v),
                Err(e) => {
                    self.stack.truncate(mark);
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    fn call_mixed(
        &mut self,
        callee: &Node,
        args: &[Item],
        named: &[(Text, Node)],
        span: Span,
    ) -> Res<Value> {
        let f = self.eval(callee)?;
        let mut given = self.items(args)?;
        if named.is_empty() {
            return self.invoke_value(&f, given, span);
        }
        let names: Vec<Text> = match &f {
            Value::Action(c) => c.proto.params[c.proto.is_method as usize..]
                .iter()
                .map(|p| p.name.clone())
                .collect(),
            Value::Constructor(info) => info.fields.iter().map(|f| f.name.clone()).collect(),
            other => {
                return Err(fail(
                    match other {
                        Value::Builtin(n) => format!(
                            "'{}' no admite argumentos por nombre; escríbelos en orden",
                            n.full_name()
                        ),
                        _ => format!(
                            "No se puede invocar un valor de tipo '{}'",
                            other.type_name()
                        ),
                    },
                    span,
                ))
            }
        };
        let label = match &f {
            Value::Action(c) => format!("La acción '{}'", c.proto.name),
            Value::Constructor(info) => format!("La opción '{}.{}'", info.set, info.name),
            _ => unreachable!("checked above"),
        };
        if given.len() > names.len() {
            return Err(fail(
                format!("{} recibe {} argumento(s)", label, names.len()),
                span,
            ));
        }
        let mut present = vec![true; given.len()];
        present.resize(names.len(), false);
        given.resize(names.len(), Value::Void);
        for (name, node) in named {
            let Some(i) = names.iter().position(|n| n == name) else {
                return Err(fail_with(
                    format!("{} no tiene un parámetro '{}'", label, name),
                    &format!("Sus parámetros son: {}", join_names(&names)),
                    node.span,
                ));
            };
            if present[i] {
                return Err(fail(
                    format!("{} recibe '{}' dos veces", label, name),
                    node.span,
                ));
            }
            present[i] = true;
            given[i] = self.eval(node)?;
        }
        let optional = |i: usize| match &f {
            Value::Action(c) => c.proto.params[i + c.proto.is_method as usize]
                .default
                .is_some(),
            Value::Constructor(info) => info.fields[i].default.is_some(),
            _ => false,
        };
        if let Some(i) = (0..names.len()).find(|&i| !present[i] && !optional(i)) {
            return Err(fail(
                format!("{} necesita el argumento '{}'", label, names[i]),
                span,
            ));
        }
        let count = given.len();
        self.stack.extend(given);
        match &f {
            Value::Action(c) => {
                if c.proto.is_method {
                    present.insert(0, true);
                }
                self.call_closure(c, count, Some(&present), span)
            }
            Value::Constructor(info) => self.construct(info, count, Some(&present), span),
            _ => unreachable!("checked above"),
        }
    }

    /// Runs a method of a shape with its arguments already on the stack.
    fn call_method(
        &mut self,
        this: Value,
        method: &Arc<Proto>,
        count: usize,
        span: Span,
    ) -> Res<Value> {
        let at = self.stack.len() - count;
        self.stack.insert(at, this);
        self.call_proto(method, count + 1, None, span)
    }

    fn call_field(
        &mut self,
        object: &Node,
        name: &Text,
        args: &[Node],
        span: Span,
    ) -> Res<Value> {
        let this = self.eval(object)?;
        if let Value::Shape(s) = &this {
            let field = s.fields.borrow().get_name(name).cloned();
            if field.is_none() {
                if let Some(method) = s.def.method(name).cloned() {
                    self.push_args(args)?;
                    return self.call_method(this, &method, args.len(), span);
                }
            }
        }
        // `x.suma()` is `tensor.suma(x)`.
        if let Value::Tensor(_) = &this {
            let Some(native) = Native::of_tensors(name) else {
                return self.field(&this, name, span);
            };
            self.stack.push(this);
            if let Err(e) = self.push_args(args) {
                self.stack.pop();
                return Err(e);
            }
            return self.call_native(native, args.len() + 1, span);
        }
        let f = self.field(&this, name, span)?;
        self.push_args(args)?;
        self.invoke(&f, args.len(), span)
    }

    // ---------- Statements ----------

    #[inline(always)]
    fn renew(&mut self, fresh: &std::ops::Range<u32>) {
        if fresh.start != fresh.end {
            self.renew_cells(fresh);
        }
    }

    fn renew_cells(&mut self, fresh: &std::ops::Range<u32>) {
        let first = self.cell_base + fresh.start as usize;
        free_unreachable(&self.cells[first..first + fresh.len()]);
        for i in fresh.clone() {
            let at = self.cell_base + i as usize;
            self.cells[at] = Some(Rc::default());
        }
    }

    #[inline(always)]
    fn block(&mut self, block: &Block) -> Res<Flow> {
        self.renew(&block.fresh);
        self.steps(&block.steps)
    }

    #[inline(always)]
    fn steps(&mut self, steps: &[Step]) -> Res<Flow> {
        for step in steps {
            match self.step(step)? {
                Flow::Next => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Next)
    }

    #[cold]
    fn trace_call(&mut self, proto: &Proto, call: Span) -> std::time::Instant {
        self.running.push((proto.name.clone(), call));
        self.profile_start(proto);
        self.profile_enter()
    }

    #[inline(always)]
    fn observe(&mut self, span: Span) {
        if self.is_watched {
            self.watch(span);
        }
    }

    #[cold]
    fn watch(&mut self, span: Span) {
        self.cover(span);
        self.stop_at(span);
    }

    fn cover(&mut self, span: Span) {
        let (Some(seen), Some((file, _))) = (&self.coverage, self.sources.get(span.file)) else {
            return;
        };
        let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
        if !seen.contains_key(file) {
            seen.insert(file.to_string(), Default::default());
        }
        if let Some(times) = seen.get_mut(file) {
            *times.entry(span.start).or_default() += 1;
        }
    }

    fn step(&mut self, step: &Step) -> Res<Flow> {
        self.observe(step.span);
        match &step.kind {
            StepKind::Eval(node) => {
                self.eval(node)?;
            }
            StepKind::Set {
                place,
                value,
                mutable,
            } => {
                let v = self.eval(value)?;
                self.set(*place, v, *mutable);
            }
            StepKind::AddToSlot { slot, value } => {
                let at = self.base + *slot as usize;
                if let (Some(more), Value::Int(old)) = (self.known_int(value), &self.stack[at]) {
                    if let Some(sum) = old.checked_add(more) {
                        self.stack[at] = Value::Int(sum);
                        return Ok(Flow::Next);
                    }
                }
                let more = self.eval(value)?;
                if !add_in_place(&mut self.stack[at], &more) {
                    let old = self.stack[at].clone();
                    self.stack[at] = self.binary(BinaryOp::Add, old, more, step.span)?;
                }
            }
            StepKind::SetIndex {
                object,
                index,
                value,
            } => {
                let v = self.eval(value)?;
                if let (Some(Value::List(l)), Some(i)) = (self.peek(object), self.known_int(index))
                {
                    let mut items = l.borrow_mut();
                    if let Some(slot) = usize::try_from(i).ok().and_then(|i| items.get_mut(i)) {
                        let old = std::mem::replace(slot, v);
                        drop(items);
                        drop(old);
                        return Ok(Flow::Next);
                    }
                }
                let target = self.eval(object)?;
                let at = self.eval(index)?;
                set_index(&target, &at, v, index.span, step.span)?;
            }
            StepKind::Give(None) => return Ok(Flow::Give(Value::Void)),
            StepKind::Give(Some(node)) => {
                return match self.eval(node) {
                    Ok(v) => Ok(Flow::Give(v)),
                    Err(e) => Err(e),
                }
            }
            StepKind::When {
                condition,
                then,
                other,
            } => {
                if self.condition(condition, "si")? {
                    return self.block(then);
                }
                if let Some(other) = other {
                    return self.block(other);
                }
            }
            _ => return self.step_rare(step),
        }
        Ok(Flow::Next)
    }

    /// Apart from `step`, so the usual statements use less of the native stack.
    #[inline(never)]
    fn step_rare(&mut self, step: &Step) -> Res<Flow> {
        match &step.kind {
            StepKind::AssignGlobal { global, value } => {
                let v = self.eval(value)?;
                self.check_global(*global, step.span)?;
                self.globals[*global as usize].value = Some(v);
            }
            StepKind::AddToGlobal { global, value } => {
                self.check_global(*global, step.span)?;
                let more = self.eval(value)?;
                let at = *global as usize;
                let old = self.globals[at].value.as_mut().expect("just checked");
                if !add_in_place(old, &more) {
                    let old = old.clone();
                    let sum = self.binary(BinaryOp::Add, old, more, step.span)?;
                    self.globals[at].value = Some(sum);
                }
            }
            StepKind::SetField {
                object,
                field,
                value,
            } => {
                let v = self.eval(value)?;
                match self.eval(object)? {
                    Value::Shape(s) => {
                        s.fields.borrow_mut().insert(field, v);
                    }
                    Value::Map(m) => {
                        m.borrow_mut().insert(field, v);
                    }
                    other => {
                        return Err(fail(
                            format!(
                                "No se puede asignar el campo '{}' en '{}'",
                                field,
                                other.type_name()
                            ),
                            object.span,
                        ))
                    }
                }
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
            StepKind::Shape(code) => self.declare_shape(code, step.span)?,
            StepKind::Contract { id, methods } => {
                let id = *id as usize;
                if self.contracts.len() <= id {
                    self.contracts.resize(id + 1, None);
                }
                self.contracts[id] = Some(methods.clone());
            }
            StepKind::Enum { place, variants } => {
                let members: ValueMap = variants
                    .iter()
                    .map(|info| {
                        let value = if info.fields.is_empty() {
                            Value::Variant(Rc::new(VariantValue {
                                info: Arc::clone(info),
                                values: Vec::new(),
                            }))
                        } else {
                            Value::Constructor(Arc::clone(info))
                        };
                        (&info.name, value)
                    })
                    .collect();
                self.set(*place, Value::map(members), false);
            }
            StepKind::Use { path, alias } => {
                let names = self.load_module(path, step.span)?;
                if let Some(alias) = alias {
                    let members: ValueMap = names
                        .iter()
                        .filter_map(|name| {
                            let id = self.names.globals.id(name) as usize;
                            let value = self.globals.get(id)?.value.clone()?;
                            Some((name, value))
                        })
                        .collect();
                    self.set(*alias, Value::map(members), false);
                }
            }
            StepKind::Spawn(proto) => {
                let code = self.close_over(proto);
                self.start_task(code, step.span, true)?;
            }
            StepKind::Say(node) => {
                let v = self.eval(node)?;
                let text = self.show(&v, node.span)?;
                self.emit_line(&text);
            }
            StepKind::Match { subject, arms } => {
                let v = self.eval(subject)?;
                for arm in arms {
                    if self.arm_applies(arm, &v)? {
                        return self.block(&arm.body);
                    }
                }
            }
            StepKind::Times { count, body } => {
                let n = match self.eval(count)? {
                    Value::Int(n) => n,
                    other => {
                        return Err(fail(
                            format!("'bucle N' requiere un 'int', no '{}'", other.type_name()),
                            count.span,
                        ))
                    }
                };
                for _ in 0..n {
                    after_turn!(self.block(body)?);
                }
            }
            StepKind::While { condition, body } => {
                while self.condition(condition, "bucle mientras")? {
                    after_turn!(self.block(body)?);
                }
            }
            StepKind::Each {
                var,
                iterable,
                body,
            } => return self.each(*var, iterable, body),
            StepKind::Pairs {
                key,
                value,
                iterable,
                body,
            } => {
                let source = self.eval(iterable)?;
                let pairs: Vec<(Value, Value)> = match &source {
                    Value::List(l) => (0..).map(Value::Int).zip(l.borrow().clone()).collect(),
                    Value::Text(s) => (0..)
                        .map(Value::Int)
                        .zip(s.chars().map(Value::text))
                        .collect(),
                    Value::Bytes(_) => {
                        (0..).map(Value::Int).zip(listed(&source).unwrap_or_default()).collect()
                    }
                    Value::Tensor(t) if t.axes() > 0 => (0..t.shape()[0])
                        .map(|i| Ok((Value::Int(i as i64), tensor::at(t, i)?)))
                        .collect::<Result<_, String>>()
                        .map_err(|e| fail(e, iterable.span))?,
                    Value::Map(_) | Value::Shape(_) => collections::keys_and_values(&source)
                        .map_err(|e| fail(e, iterable.span))?
                        .into_iter()
                        .map(|(k, v)| (Value::Text(k), v))
                        .collect(),
                    other => {
                        return Err(fail(
                            format!(
                                "'bucle clave, valor en' recorre mapas, listas y textos, no '{}'",
                                other.type_name()
                            ),
                            iterable.span,
                        ))
                    }
                };
                for (k, v) in pairs {
                    self.renew(&body.fresh);
                    self.set(*key, k, false);
                    self.set(*value, v, false);
                    after_turn!(self.steps(&body.steps)?);
                }
            }
            StepKind::Try {
                body,
                error,
                handler,
            } => match self.block(body) {
                Ok(flow) => return Ok(flow),
                Err(e) => {
                    self.renew(&handler.fresh);
                    if let Some(place) = error {
                        self.set(*place, Value::text(e.message), false);
                    }
                    return self.steps(&handler.steps);
                }
            },
            StepKind::Stop => return Ok(Flow::Stop),
            StepKind::Skip => return Ok(Flow::Skip),
            StepKind::Fail(e) => return Err(e.clone()),
            _ => unreachable!("handled by step"),
        }
        Ok(Flow::Next)
    }

    /// `loop var in ...`. Numbers are produced one by one, so long loops need no memory.
    fn each(&mut self, var: Place, iterable: &Node, body: &Block) -> Res<Flow> {
        if let Some(numbers) = self.numbers(iterable)? {
            for n in numbers {
                self.renew(&body.fresh);
                self.set(var, Value::Int(n), false);
                after_turn!(self.steps(&body.steps)?);
            }
            return Ok(Flow::Next);
        }
        let source = self.eval(iterable)?;
        let items: Box<dyn Iterator<Item = Value>> = match &source {
            Value::List(l) => Box::new(l.borrow().clone().into_iter()),
            Value::Text(s) => {
                Box::new(s.chars().map(Value::text).collect::<Vec<_>>().into_iter())
            }
            Value::Bytes(b) => {
                let data = b.borrow().clone();
                Box::new(data.into_iter().map(|b| Value::Int(i64::from(b))))
            }
            // The keys, in the order they were added.
            Value::Map(m) => {
                let keys: Vec<Value> = m.borrow().keys().cloned().map(Value::Text).collect();
                Box::new(keys.into_iter())
            }
            Value::Channel(c) => {
                while let crate::channel::Received::Value(v) = c.receive(None) {
                    self.renew(&body.fresh);
                    self.set(var, v.value(), false);
                    after_turn!(self.steps(&body.steps)?);
                }
                return Ok(Flow::Next);
            }
            Value::Tensor(t) if t.axes() > 0 => {
                for i in 0..t.shape()[0] {
                    let item = tensor::at(t, i).map_err(|e| fail(e, iterable.span))?;
                    self.renew(&body.fresh);
                    self.set(var, item, false);
                    after_turn!(self.steps(&body.steps)?);
                }
                return Ok(Flow::Next);
            }
            // A shape that knows its next element gives them until it gives nothing.
            Value::Shape(s) if s.def.method_named(["siguiente", "next"]).is_some() => {
                let next = s.def.method_named(["siguiente", "next"]).cloned();
                let next = next.expect("just checked");
                loop {
                    let v = self.call_method(source.clone(), &next, 0, iterable.span)?;
                    if matches!(v, Value::Void) {
                        return Ok(Flow::Next);
                    }
                    self.renew(&body.fresh);
                    self.set(var, v, false);
                    after_turn!(self.steps(&body.steps)?);
                }
                return Ok(Flow::Next);
            }
            other => {
                return Err(fail(
                    format!("No se puede iterar sobre '{}'", other.type_name()),
                    iterable.span,
                ))
            }
        };
        for item in items {
            self.renew(&body.fresh);
            self.set(var, item, false);
            after_turn!(self.steps(&body.steps)?);
        }
        Ok(Flow::Next)
    }

    /// The numbers of `a..b` or `a..b paso c` written directly in a loop.
    fn numbers(&mut self, iterable: &Node) -> Res<Option<builtins::Numbers>> {
        let args = match &iterable.op {
            Op::Binary {
                op: BinaryOp::Range,
                sides,
            } => {
                let a = self.eval(&sides[0])?;
                let b = self.eval(&sides[1])?;
                vec![a, b]
            }
            Op::CallNative { native, args } if native.full_name() == "range" => {
                self.push_args(args)?;
                let at = self.stack.len() - args.len();
                self.stack.drain(at..).collect()
            }
            _ => return Ok(None),
        };
        builtins::Numbers::new(&args)
            .map(Some)
            .map_err(|e| fail(e, iterable.span))
    }


    fn open_map(
        &mut self,
        names: &[(Text, Place)],
        rest: Option<Place>,
        mutable: bool,
        value: &Node,
        span: Span,
    ) -> Res<()> {
        let source = self.eval(value)?;
        let fields = match &source {
            Value::Map(m) => m.borrow().clone(),
            Value::Shape(s) => s.fields.borrow().clone(),
            other => {
                return Err(fail(
                    format!(
                        "No se puede desestructurar como mapa un valor de tipo '{}'",
                        other.type_name()
                    ),
                    span,
                ))
            }
        };
        for (name, place) in names {
            let v = fields.get_name(name).cloned().unwrap_or(Value::Void);
            self.set(*place, v, mutable);
        }
        if let Some(rest) = rest {
            let others: ValueMap = fields
                .iter()
                .filter(|(k, _)| !names.iter().any(|(n, _)| n == *k))
                .map(|(k, v)| (k, v.clone()))
                .collect();
            self.set(rest, Value::map(others), mutable);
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
        let source = self.eval(value)?;
        let source = as_list(source);
        let Value::List(list) = &source else {
            return Err(fail(
                format!(
                    "No se puede desestructurar como lista un valor de tipo '{}'",
                    source.type_name()
                ),
                span,
            ));
        };
        let len = list.borrow().len();
        if len < names.len() {
            return Err(fail_with(
                format!(
                    "La lista tiene {} elemento(s) y se necesitan {}",
                    len,
                    names.len()
                ),
                "Usa '...resto' para recibir los que haya",
                span,
            ));
        }
        for (i, place) in names.iter().enumerate() {
            let v = list.borrow()[i].clone();
            self.set(*place, v, mutable);
        }
        if let Some(rest) = rest {
            let others = list.borrow().iter().skip(names.len()).cloned().collect();
            self.set(rest, Value::list(others), mutable);
        }
        Ok(())
    }

    fn declare_shape(&mut self, code: &Arc<ShapeCode>, span: Span) -> Res<()> {
        let mut methods = code.methods.clone();
        for (id, name) in &code.contracts {
            let Some(provided) = self.contracts.get(*id as usize).and_then(Option::as_ref) else {
                return Err(fail_with(
                    format!("El contrato '{}' no está declarado", name),
                    "Declara el contrato antes de la estructura que lo cumple",
                    span,
                ));
            };
            for (name, proto) in provided {
                if !methods.iter().any(|(n, _)| n == name) {
                    methods.push((name.clone(), Arc::clone(proto)));
                }
            }
        }
        let id = code.id as usize;
        if self.shapes.len() <= id {
            self.shapes.resize(id + 1, None);
        }
        self.shapes[id] = Some(Arc::new(ShapeDef {
            name: code.name.clone(),
            code: Some(Arc::clone(code)),
            methods,
        }));
        Ok(())
    }

    // ---------- Patterns ----------

    fn arm_applies<T>(&mut self, arm: &Arm<T>, value: &Value) -> Res<bool> {
        self.renew(&arm.fresh);
        if !self.fits(&arm.pattern, value)? {
            return Ok(false);
        }
        match &arm.guard {
            Some(guard) => self.condition(guard, "segun"),
            None => Ok(true),
        }
    }

    fn fits(&mut self, pattern: &Pattern, value: &Value) -> Res<bool> {
        Ok(match pattern {
            Pattern::Anything => true,
            Pattern::Bind(place) => {
                self.set(*place, value.clone(), false);
                true
            }
            Pattern::Equal(node) => {
                let expected = self.eval(node)?;
                match (&expected, value) {
                    // `Figura.Circulo` alone takes any circle.
                    (Value::Constructor(info), Value::Variant(v)) => v.is(info),
                    _ => self.same(value, &expected, node.span)?,
                }
            }
            Pattern::Within(from, to, with_end) => {
                let from = self.eval(from)?;
                let to = self.eval(to)?;
                let order = |a: &Value, b: &Value| compare(a, b);
                matches!(value, Value::Int(_) | Value::Float(_))
                    && order(&from, value).is_some_and(Ordering::is_le)
                    && order(value, &to).is_some_and(|o| o.is_lt() || (*with_end && o.is_eq()))
            }
            Pattern::Variant { path, args, span } => {
                let info = match self.eval(path)? {
                    Value::Constructor(info) => info,
                    Value::Variant(v) => Arc::clone(&v.info),
                    other => {
                        return Err(fail(
                            format!("Esto es '{}', no una opción", other.type_name()),
                            *span,
                        ))
                    }
                };
                if args.len() != info.fields.len() {
                    return Err(fail(
                        format!(
                            "La opción '{}.{}' lleva {} dato(s), no {}",
                            info.set,
                            info.name,
                            info.fields.len(),
                            args.len()
                        ),
                        *span,
                    ));
                }
                let Value::Variant(v) = value else {
                    return Ok(false);
                };
                if !v.is(&info) {
                    return Ok(false);
                }
                for (p, x) in args.iter().zip(&v.values) {
                    if !self.fits(p, x)? {
                        return Ok(false);
                    }
                }
                true
            }
            Pattern::List { items, rest } => {
                let Some(list) = listed(value) else {
                    return Ok(false);
                };
                if list.len() < items.len() || (rest.is_none() && list.len() > items.len()) {
                    return Ok(false);
                }
                for (p, x) in items.iter().zip(&list) {
                    if !self.fits(p, x)? {
                        return Ok(false);
                    }
                }
                if let Some(Some(place)) = rest {
                    self.set(*place, Value::list(list[items.len()..].to_vec()), false);
                }
                true
            }
            Pattern::Map(fields) => {
                for (key, p) in fields {
                    let x = match value {
                        Value::Map(m) => m.borrow().get_name(key).cloned(),
                        Value::Shape(s) => s.fields.borrow().get_name(key).cloned(),
                        _ => None,
                    };
                    match x {
                        Some(x) if self.fits(p, &x)? => {}
                        _ => return Ok(false),
                    }
                }
                matches!(value, Value::Map(_) | Value::Shape(_))
            }
            Pattern::Any(options) => {
                for p in options {
                    if self.fits(p, value)? {
                        return Ok(true);
                    }
                }
                false
            }
        })
    }

    // ---------- Expressions ----------

    /// A variable of this frame, without copying it.
    #[inline(always)]
    fn peek(&self, node: &Node) -> Option<&Value> {
        match &node.op {
            Op::Read(Place::Slot(i)) => Some(&self.stack[self.base + *i as usize]),
            _ => None,
        }
    }

    /// A field or an element read directly from a variable. Anything else, errors
    /// included, goes through the general path.
    #[inline]
    fn quick_field(&self, object: &Node, name: &Text) -> Option<Value> {
        match self.peek(object)? {
            Value::Shape(s) => s.fields.borrow().get_name(name).cloned(),
            Value::Map(m) => m.borrow().get_name(name).cloned(),
            _ => None,
        }
    }

    #[inline]
    fn quick_index(&self, object: &Node, index: &Node) -> Option<Value> {
        match self.peek(object)? {
            Value::List(l) => {
                let i = usize::try_from(self.known_int(index)?).ok()?;
                l.borrow().get(i).cloned()
            }
            Value::Text(s) => {
                let i = usize::try_from(self.known_int(index)?).ok()?;
                s.char_at(i).map(Value::Text)
            }
            Value::Bytes(b) => {
                let i = usize::try_from(self.known_int(index)?).ok()?;
                b.borrow().get(i).map(|b| Value::Int(i64::from(*b)))
            }
            _ => None,
        }
    }

    /// An integer that needs no work to be known.
    #[inline]
    fn known_int(&self, node: &Node) -> Option<i64> {
        match &node.op {
            Op::Int(v) => Some(*v),
            Op::Read(Place::Slot(i)) => match &self.stack[self.base + *i as usize] {
                Value::Int(v) => Some(*v),
                _ => None,
            },
            _ => None,
        }
    }

    fn condition(&mut self, node: &Node, place: &str) -> Res<bool> {
        if let Op::Binary { op, sides } = &node.op {
            if let (Some(a), Some(b)) = (self.known_int(&sides[0]), self.known_int(&sides[1])) {
                match op {
                    BinaryOp::Lt => return Ok(a < b),
                    BinaryOp::Lte => return Ok(a <= b),
                    BinaryOp::Gt => return Ok(a > b),
                    BinaryOp::Gte => return Ok(a >= b),
                    BinaryOp::Eq => return Ok(a == b),
                    BinaryOp::Neq => return Ok(a != b),
                    _ => {}
                }
            }
        }
        match self.eval(node)? {
            Value::Bool(b) => Ok(b),
            other => Err(fail(
                format!(
                    "La condición de '{}' debe ser 'bool', se obtuvo '{}'",
                    place,
                    other.type_name()
                ),
                node.span,
            )),
        }
    }

    fn logical(&mut self, node: &Node, op: &str) -> Res<bool> {
        match self.eval(node)? {
            Value::Bool(b) => Ok(b),
            _ => Err(fail(
                format!("El operador '{}' requiere booleanos", op),
                node.span,
            )),
        }
    }

    pub(crate) fn close_over(&mut self, proto: &Arc<Proto>) -> Value {
        let upvalues = proto
            .captures
            .iter()
            .map(|c| match c {
                Capture::Cell(i) => Rc::clone(self.cell(*i)),
                Capture::Upvalue(i) => Rc::clone(&self.upvalues[*i as usize]),
            })
            .collect();
        Value::Action(Rc::new(Closure {
            proto: Arc::clone(proto),
            upvalues,
            this: None,
        }))
    }

    fn items(&mut self, items: &[Item]) -> Res<Vec<Value>> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let v = self.eval(&item.node)?;
            if !item.spread {
                out.push(v);
                continue;
            }
            match &v {
                Value::List(l) => out.extend(l.borrow().iter().cloned()),
                Value::Text(s) => out.extend(s.chars().map(Value::text)),
                Value::Bytes(_) => out.extend(listed(&v).unwrap_or_default()),
                other => {
                    return Err(fail(
                        format!("'...' aquí espera una lista, no '{}'", other.type_name()),
                        item.node.span,
                    ))
                }
            }
        }
        Ok(out)
    }

    fn eval(&mut self, node: &Node) -> Res<Value> {
        match &node.op {
            Op::Int(v) => Ok(Value::Int(*v)),
            Op::Float(v) => Ok(Value::Float(*v)),
            Op::Bool(v) => Ok(Value::Bool(*v)),
            Op::Text(s) => Ok(Value::Text(s.clone())),
            Op::Void => Ok(Value::Void),
            Op::Read(place) => self.read(*place, node.span),
            Op::ReadLate(late, earlier) => self
                .read(*late, node.span)
                .or_else(|_| self.read(*earlier, node.span)),
            Op::Binary { op, sides } => {
                if let (Some(a), Some(b)) = (self.known_int(&sides[0]), self.known_int(&sides[1]))
                {
                    if let Some(v) = int_op(*op, a, b) {
                        return Ok(v);
                    }
                }
                let a = self.eval(&sides[0])?;
                let b = self.eval(&sides[1])?;
                self.binary(*op, a, b, node.span)
            }
            Op::CallGlobal { global, args } => {
                let Some(f) = self.globals[*global as usize].value.clone() else {
                    return self.read(Place::Global(*global), node.span);
                };
                self.push_args(args)?;
                self.invoke(&f, args.len(), node.span)
            }
            Op::Call { callee, args } => {
                let f = self.eval(callee)?;
                self.push_args(args)?;
                self.invoke(&f, args.len(), node.span)
            }
            Op::CallNative { native, args } => {
                self.push_args(args)?;
                self.call_native(*native, args.len(), node.span)
            }
            Op::CallField { object, name, args } => {
                self.call_field(object, name, args, node.span)
            }
            Op::Field { object, name } => {
                if let Some(v) = self.quick_field(object, name) {
                    return Ok(v);
                }
                let this = self.eval(object)?;
                self.field(&this, name, node.span)
            }
            Op::Index { object, index } => {
                if let Some(v) = self.quick_index(object, index) {
                    return Ok(v);
                }
                let this = self.eval(object)?;
                let at = self.eval(index)?;
                get_index(&this, &at, index.span, node.span)
            }
            _ => self.eval_rare(node),
        }
    }

    /// Apart from `eval`, so the usual expressions use less of the native stack.
    fn eval_rare(&mut self, node: &Node) -> Res<Value> {
        match &node.op {
            Op::And(sides) => Ok(Value::Bool(
                self.logical(&sides[0], "&&")? && self.logical(&sides[1], "&&")?,
            )),
            Op::Or(sides) => Ok(Value::Bool(
                self.logical(&sides[0], "||")? || self.logical(&sides[1], "||")?,
            )),
            Op::Not(inner) => match self.eval(inner)? {
                Value::Bool(b) => Ok(Value::Bool(!b)),
                other => Err(bad_unary(&other, node.span)),
            },
            Op::Neg(inner) => match self.eval(inner)? {
                Value::Int(v) => v
                    .checked_neg()
                    .map(Value::Int)
                    .ok_or_else(|| too_big(format!("-({})", v), node.span)),
                Value::Float(v) => Ok(Value::Float(-v)),
                Value::Tensor(t) => {
                    let minus = Value::Int(-1);
                    self.binary(BinaryOp::Mul, Value::Tensor(t), minus, node.span)
                }
                Value::Shape(s) if s.def.method_named(["negar", "negate"]).is_some() => {
                    let method = s.def.method_named(["negar", "negate"]).cloned();
                    let method = method.expect("just checked");
                    self.call_method(Value::Shape(s), &method, 0, node.span)
                }
                other => Err(bad_unary(&other, node.span)),
            },
            Op::Template(pieces) => {
                let mut out = String::new();
                for piece in pieces {
                    match piece {
                        Piece::Literal(s) => out.push_str(s),
                        Piece::Value(e) => {
                            let v = self.eval(e)?;
                            match &v {
                                Value::Text(s) => out.push_str(s),
                                _ => out.push_str(&self.show(&v, e.span)?),
                            }
                        }
                    }
                }
                Ok(Value::text(out))
            }
            Op::List(items) => self.items(items).map(Value::list),
            Op::Map(entries) => {
                let mut map = ValueMap::with_capacity(entries.len());
                for (k, item) in entries {
                    let v = self.eval(&item.node)?;
                    if !item.spread {
                        map.insert(k, v);
                        continue;
                    }
                    match &v {
                        Value::Map(m) => {
                            m.borrow().iter().for_each(|(k, v)| map.insert(k, v.clone()))
                        }
                        Value::Shape(s) => s
                            .fields
                            .borrow()
                            .iter()
                            .for_each(|(k, v)| map.insert(k, v.clone())),
                        other => {
                            return Err(fail(
                                format!("'...' aquí espera un mapa, no '{}'", other.type_name()),
                                item.node.span,
                            ))
                        }
                    }
                }
                Ok(Value::map(map))
            }
            Op::Lambda(proto) => Ok(self.close_over(proto)),
            Op::Shape { id, fields } => self.new_shape(*id, fields, node.span),
            Op::OptionalField { object, name } => match self.eval(object)? {
                Value::Void => Ok(Value::Void),
                Value::Map(m) => Ok(m.borrow().get_name(name).cloned().unwrap_or(Value::Void)),
                this => self.field(&this, name, node.span),
            },
            Op::Rescue { value, fallback } => match self.eval(value) {
                Ok(Value::Void) | Err(_) => self.eval(fallback),
                Ok(v) => Ok(v),
            },
            Op::Bridge { lang, code } => match self.eval(code)? {
                Value::Text(script) => {
                    crate::exec_bridge(lang, &script, node.span).map_err(Box::new)
                }
                _ => Err(fail("El código para 'puente' debe ser 'text'", code.span)),
            },
            Op::If(parts) => {
                let [condition, then, other] = &**parts;
                if self.condition(condition, "si")? {
                    self.eval(then)
                } else {
                    self.eval(other)
                }
            }
            Op::Match { subject, arms } => {
                let v = self.eval(subject)?;
                for arm in arms {
                    if self.arm_applies(arm, &v)? {
                        return self.eval(&arm.body);
                    }
                }
                Err(fail_with(
                    format!("Ningún caso de 'segun' coincide con '{}'", v),
                    "Agrega un caso '_' para el resto de los valores",
                    node.span,
                ))
            }
            Op::Spawn(proto) => {
                let code = self.close_over(proto);
                self.start_task(code, node.span, false).map(Value::Task)
            }
            Op::CallMixed {
                callee,
                args,
                named,
            } => self.call_mixed(callee, args, named, node.span),
            Op::Fail(e) => Err(e.clone()),
            _ => unreachable!("handled by eval"),
        }
    }

    fn new_shape(&mut self, id: u32, fields: &[(Text, Node)], span: Span) -> Res<Value> {
        let def = match self.shapes.get(id as usize).and_then(Clone::clone) {
            Some(def) => def,
            // Not declared: it still works as a named map.
            None => Arc::new(ShapeDef {
                name: self.names.shapes.names()[id as usize].clone(),
                code: None,
                methods: Vec::new(),
            }),
        };
        let mut map = ValueMap::with_capacity(fields.len());
        let declared = def.code.as_ref().map_or(&[][..], |c| &c.fields);
        let in_order = declared.len() == fields.len()
            && declared.iter().zip(fields).all(|(d, (k, _))| d.name == *k);
        if in_order {
            for (k, node) in fields {
                let v = self.eval(node)?;
                map.insert(k, v);
            }
        } else {
            // Declared fields first and in their order, whatever the order given here.
            let mut given = ValueMap::with_capacity(fields.len());
            for (k, node) in fields {
                let v = self.eval(node)?;
                given.insert(k, v);
            }
            for d in declared {
                if let Some(v) = given.remove(&d.name) {
                    map.insert(&d.name, v);
                } else if let Some(default) = &d.default {
                    let v = self.call_proto(default, 0, None, span)?;
                    map.insert(&d.name, v);
                }
            }
            for (k, v) in given.iter() {
                map.insert(k, v.clone());
            }
        }
        Ok(Value::Shape(Rc::new(ShapeInstance {
            def,
            fields: RefCell::new(map),
        })))
    }

    fn field(&mut self, this: &Value, name: &Text, span: Span) -> Res<Value> {
        match this {
            Value::Shape(s) => {
                if let Some(v) = s.fields.borrow().get_name(name) {
                    return Ok(v.clone());
                }
                match s.def.method(name) {
                    Some(proto) => Ok(Value::Action(Rc::new(Closure {
                        proto: Arc::clone(proto),
                        upvalues: Rc::from([]),
                        this: Some(this.clone()),
                    }))),
                    None => Err(fail(
                        format!(
                            "La estructura '{}' no tiene el campo ni método '{}'",
                            s.def.name, name
                        ),
                        span,
                    )),
                }
            }
            Value::Map(m) => m.borrow().get_name(name).cloned().ok_or_else(|| {
                fail(format!("El mapa no contiene la clave '{}'", name), span)
            }),
            Value::Variant(v) => v.get(name).cloned().ok_or_else(|| {
                fail(
                    format!("La opción '{}' no lleva el dato '{}'", v.info.name, name),
                    span,
                )
            }),
            Value::Tensor(_) => Err(match Native::of_tensors(name) {
                Some(_) => fail_with(
                    format!("'{}' es una función de los tensores, no un campo", name),
                    &format!("Llámala con paréntesis: x.{}()", name),
                    span,
                ),
                None => fail_with(
                    format!("Los tensores no tienen la función '{}'", name),
                    "Mira las que hay con: claves(tensor)",
                    span,
                ),
            }),
            Value::Void => Err(fail_with(
                format!("No se puede leer el campo '{}' de 'nulo'", name),
                &format!("Usa '?.{}' si el valor puede faltar", name),
                span,
            )),
            other => Err(fail(
                format!(
                    "No se puede leer el campo '{}' en '{}'",
                    name,
                    other.type_name()
                ),
                span,
            )),
        }
    }

    // ---------- Operators ----------

    /// The text of a value for people. Shapes may decide theirs with `a_texto`.
    pub(crate) fn show(&mut self, v: &Value, span: Span) -> Res<String> {
        if let Value::Shape(s) = v {
            if let Some(method) = s.def.method_named(["a_texto", "to_text"]).cloned() {
                let text = self.call_method(v.clone(), &method, 0, span)?;
                return Ok(text.to_string());
            }
        }
        if v.address().is_none() || !self.has_own_text(v, 0) {
            return Ok(v.to_string());
        }
        let mut out = String::new();
        self.show_inside(v, &mut out, &mut Vec::new(), span)?;
        Ok(out)
    }

    /// Whether some shape inside a value decides its own text.
    fn has_own_text(&self, v: &Value, depth: usize) -> bool {
        // Deeper than this, or in a cycle, the plain text is good enough.
        if depth > 50 {
            return false;
        }
        let inside = |x: &Value| self.has_own_text(x, depth + 1);
        match v {
            Value::Shape(s) => {
                s.def.method_named(["a_texto", "to_text"]).is_some()
                    || s.fields.borrow().values().any(inside)
            }
            Value::List(l) => l.borrow().iter().any(inside),
            Value::Map(m) => m.borrow().values().any(inside),
            Value::Variant(x) => x.values.iter().any(inside),
            _ => false,
        }
    }

    /// Like `Value::render`, asking each shape for its text.
    fn show_inside(
        &mut self,
        v: &Value,
        out: &mut String,
        parents: &mut Vec<*const ()>,
        span: Span,
    ) -> Res<()> {
        let Some(place) = v.address() else {
            out.push_str(&v.to_string());
            return Ok(());
        };
        if let Value::Shape(s) = v {
            if s.def.method_named(["a_texto", "to_text"]).is_some() {
                out.push_str(&self.show(v, span)?);
                return Ok(());
            }
        }
        if parents.contains(&place) || parents.len() >= crate::value::MAX_VALUE_DEPTH {
            out.push_str("...");
            return Ok(());
        }
        parents.push(place);
        let named = |m: &ValueMap| -> Vec<(Option<Text>, Value)> {
            m.iter().map(|(k, x)| (Some(k.clone()), x.clone())).collect()
        };
        let (open, items, close) = match v {
            Value::List(l) => {
                let items = l.borrow().iter().map(|x| (None, x.clone())).collect();
                ("[".to_string(), items, "]")
            }
            Value::Map(m) => ("{ ".to_string(), named(&m.borrow()), " }"),
            Value::Shape(s) => (
                format!("{} {{ ", s.def.name),
                named(&s.fields.borrow()),
                " }",
            ),
            Value::Variant(x) => {
                let names = x.info.fields.iter().map(|f| Some(f.name.clone()));
                let items = names.zip(x.values.iter().cloned()).collect();
                (format!("{}(", x.info.name), items, ")")
            }
            _ => unreachable!("only containers have an address"),
        };
        out.push_str(&open);
        for (i, (name, x)) in items.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            if let Some(name) = name {
                out.push_str(name);
                out.push_str(": ");
            }
            self.show_inside(x, out, parents, span)?;
        }
        out.push_str(close);
        parents.pop();
        Ok(())
    }

    /// `==`. Shapes may decide it with `igual`.
    fn same(&mut self, a: &Value, b: &Value, span: Span) -> Res<bool> {
        a.equals_with(b, &mut |a, b| {
            let Value::Shape(s) = a else {
                return Ok(None);
            };
            let Some(method) = s.def.method_named(["igual", "equals"]).cloned() else {
                return Ok(None);
            };
            self.stack.push(b.clone());
            match self.call_method(a.clone(), &method, 1, span)? {
                Value::Bool(b) => Ok(Some(b)),
                other => Err(fail(
                    format!("'igual' debe dar 'bool', no '{}'", other.type_name()),
                    span,
                )),
            }
        })
    }

    /// The first element equal to a value, when some may have their own equality.
    pub(crate) fn find_same(
        &mut self,
        list: &Rc<RefCell<Vec<Value>>>,
        target: &Value,
        span: Span,
    ) -> Res<Option<usize>> {
        let mut i = 0;
        loop {
            // The comparison may run code that changes the list.
            let Some(x) = list.borrow().get(i).cloned() else {
                return Ok(None);
            };
            if self.same(&x, target, span)? {
                return Ok(Some(i));
            }
            i += 1;
        }
    }

    /// Order of two values, also of shapes with `comparar`.
    pub(crate) fn order(&mut self, a: &Value, b: &Value, span: Span) -> Res<Option<Ordering>> {
        if let Value::Shape(s) = a {
            if let Some(method) = s.def.method_named(["comparar", "compare"]).cloned() {
                self.stack.push(b.clone());
                return match self.call_method(a.clone(), &method, 1, span)? {
                    Value::Int(n) => Ok(Some(n.cmp(&0))),
                    other => Err(fail(
                        format!("'comparar' debe dar 'int', no '{}'", other.type_name()),
                        span,
                    )),
                };
            }
        }
        Ok(compare(a, b))
    }

    pub(crate) fn binary(&mut self, op: BinaryOp, a: Value, b: Value, span: Span) -> Res<Value> {
        match (&a, &b) {
            (Value::Int(x), Value::Int(y)) => {
                return int_op(op, *x, *y).map_or_else(|| int_failure(op, *x, *y, span), Ok);
            }
            (Value::Float(x), Value::Float(y)) => {
                if let Some(v) = float_op(op, *x, *y) {
                    return Ok(v);
                }
            }
            _ => {}
        }
        match op {
            BinaryOp::Eq => return self.same(&a, &b, span).map(Value::Bool),
            BinaryOp::Neq => return self.same(&a, &b, span).map(|r| Value::Bool(!r)),
            BinaryOp::Lt | BinaryOp::Lte | BinaryOp::Gt | BinaryOp::Gte => {
                let comparable = matches!(
                    (&a, &b),
                    (
                        Value::Int(_) | Value::Float(_),
                        Value::Int(_) | Value::Float(_)
                    ) | (Value::Text(_), Value::Text(_))
                        | (Value::Shape(_), _)
                );
                let order = match comparable {
                    true => self.order(&a, &b, span)?,
                    false => None,
                };
                // Comparing with NaN is always false; other values cannot be compared.
                let is_number = |v: &Value| matches!(v, Value::Int(_) | Value::Float(_));
                if order.is_none() && !(is_number(&a) && is_number(&b)) {
                    if matches!(a, Value::Tensor(_)) || matches!(b, Value::Tensor(_)) {
                        return Err(fail_with(
                            "Un tensor tiene muchos números y no se puede comparar entero",
                            "Para comparar número por número usa tensor.mayor(a, b) o tensor.menor(a, b)",
                            span,
                        ));
                    }
                    return Err(fail(
                        format!(
                            "No se pueden comparar '{}' y '{}'",
                            a.type_name(),
                            b.type_name()
                        ),
                        span,
                    ));
                }
                return Ok(Value::Bool(order.is_some_and(|o| match op {
                    BinaryOp::Lt => o.is_lt(),
                    BinaryOp::Lte => o.is_le(),
                    BinaryOp::Gt => o.is_gt(),
                    _ => o.is_ge(),
                })));
            }
            BinaryOp::Range => {
                return builtins::Numbers::new(&[a, b])
                    .and_then(|n| n.collect_list())
                    .map_err(|e| {
                        fail_with(e, "Recorre los números directamente con 'bucle i en a..b'", span)
                    })
            }
            _ => {}
        }
        if let (Value::Text(x), Value::Text(y), BinaryOp::Add) = (&a, &b, op) {
            let mut out = x.clone();
            out.push_str(y);
            return Ok(Value::Text(out));
        }
        if let (Value::Bytes(x), Value::Bytes(y), BinaryOp::Add) = (&a, &b, op) {
            let mut out = x.borrow().clone();
            out.extend_from_slice(&y.borrow());
            return Ok(crate::bytes::new(out));
        }
        let number = |v: &Value| match v {
            Value::Int(n) => Some(*n as f64),
            Value::Float(n) => Some(*n),
            _ => None,
        };
        if let (Some(x), Some(y)) = (number(&a), number(&b)) {
            return Ok(Value::Float(match op {
                BinaryOp::Add => x + y,
                BinaryOp::Sub => x - y,
                BinaryOp::Mul => x * y,
                BinaryOp::Div if y == 0.0 => return Err(fail("División por cero", span)),
                BinaryOp::Div => x / y,
                BinaryOp::Mod if y == 0.0 => return Err(fail("Módulo por cero", span)),
                _ => x % y,
            }));
        }
        let is_grid = |v: &Value| matches!(v, Value::Tensor(_));
        if (is_grid(&a) && (is_grid(&b) || number(&b).is_some()))
            || (is_grid(&b) && number(&a).is_some())
        {
            if let Some(result) = tensor::operate(op, a, b) {
                return result.map_err(|e| fail(e, span));
            }
            unreachable!("the other operators were handled before");
        }
        let (names, verb) = match op {
            BinaryOp::Add => (["mas", "plus"], "sumar"),
            BinaryOp::Sub => (["menos", "minus"], "restar"),
            BinaryOp::Mul => (["por", "times"], "multiplicar"),
            BinaryOp::Div => (["entre", "over"], "dividir"),
            _ => (["resto", "rem"], "calcular el resto de"),
        };
        if let Value::Shape(s) = &a {
            if let Some(method) = s.def.method_named(names).cloned() {
                self.stack.push(b);
                return self.call_method(a, &method, 1, span);
            }
        }
        // `2 * vector` is `vector * 2`; the other operations depend on the order.
        if let (Value::Shape(s), BinaryOp::Add | BinaryOp::Mul) = (&b, op) {
            if let Some(method) = s.def.method_named(names).cloned() {
                self.stack.push(a);
                return self.call_method(b, &method, 1, span);
            }
        }
        let message = format!(
            "No se puede {} '{}' y '{}'",
            verb,
            a.type_name(),
            b.type_name()
        );
        Err(match (&a, &b, op) {
            (Value::Tensor(_), Value::List(_), _) | (Value::List(_), Value::Tensor(_), _) => {
                fail_with(message, "Convierte antes la lista: tensor.crear(lista)", span)
            }
            (Value::Text(_), _, BinaryOp::Add) | (_, Value::Text(_), BinaryOp::Add) => fail_with(
                message,
                "Para unir textos y otros valores usa la interpolación: \"Total: {total}\"",
                span,
            ),
            _ => fail(message, span),
        })
    }

    // ---------- Frequent natives ----------

    /// Runs the simplest natives straight from the stack. Anything unusual, including
    /// wrong arguments, goes through the general path.
    pub(crate) fn call_native(
        &mut self,
        native: crate::native::Native,
        count: usize,
        span: Span,
    ) -> Res<Value> {
        let at = self.stack.len() - count;
        let args = &self.stack[at..];
        let quick = match (native.hot(), args) {
            (Hot::Len, [Value::Text(s)]) => Some(Value::Int(s.char_count() as i64)),
            (Hot::Len, [Value::List(l)]) => Some(Value::Int(l.borrow().len() as i64)),
            (Hot::Len, [Value::Bytes(b)]) => Some(Value::Int(b.borrow().len() as i64)),
            (Hot::Push, [Value::List(l), v]) => {
                l.borrow_mut().push(v.clone());
                Some(Value::Void)
            }
            (Hot::Text, [Value::Text(s)]) => Some(Value::Text(s.clone())),
            (Hot::Int, [Value::Int(v)]) => Some(Value::Int(*v)),
            (Hot::Float, [Value::Int(v)]) => Some(Value::Float(*v as f64)),
            (Hot::Float, [Value::Float(v)]) => Some(Value::Float(*v)),
            (Hot::CharCode, [Value::Text(s)]) => {
                s.chars().next().map(|c| Value::Int(c as i64))
            }
            (Hot::FromCode, [Value::Int(n)]) => u32::try_from(*n)
                .ok()
                .and_then(char::from_u32)
                .map(Value::text),
            (Hot::Slice, [Value::Text(s), Value::Int(a), Value::Int(b)])
                if 0 <= *a && a <= b && *b <= s.char_count() as i64 =>
            {
                Some(Value::Text(s.slice(*a as usize, *b as usize)))
            }
            (Hot::Contains, [Value::Text(s), Value::Text(x)]) => {
                Some(Value::Bool(s.contains(x.as_str())))
            }
            (Hot::Contains, [Value::Map(m), Value::Text(k)]) => {
                Some(Value::Bool(m.borrow().contains_key(k)))
            }
            (Hot::StartsWith, [Value::Text(s), Value::Text(x)]) => {
                Some(Value::Bool(s.starts_with(x.as_str())))
            }
            (Hot::Sqrt, [Value::Float(v)]) => Some(Value::Float(v.sqrt())),
            (Hot::Abs, [Value::Float(v)]) => Some(Value::Float(v.abs())),
            (Hot::Floor, [Value::Int(v)]) => Some(Value::Int(*v)),
            _ => None,
        };
        if let Some(v) = quick {
            self.stack.truncate(at);
            return Ok(v);
        }
        if native.hot() == Hot::Tensor {
            // The same look at the permissions that `call_builtin` does.
            let args = &self.stack[at..];
            let result = match permissions::check(native.full_name(), args, span) {
                Ok(_turn) => tensor::call(native.name(), args).map_err(|e| fail(e, span)),
                Err(refusal) => Err(Box::new(refusal)),
            };
            self.stack.truncate(at);
            return result;
        }
        let args: Vec<Value> = self.stack.drain(at..).collect();
        self.call_builtin(native.full_name(), args, span)
    }

    /// Runs a module the first time it is imported. Returns the names it declares.
    pub(crate) fn load_module(&mut self, path: &str, span: Span) -> Res<Vec<Text>> {
        // Programs from files come with their modules in place, see `run_project`.
        if self.is_linked {
            return Ok(Vec::new());
        }
        let target = modules::resolve_module(path, &self.base_dir)
            .ok_or_else(|| fail(modules::not_found_message(path), span))?;
        let id = target.id();
        if let Some(names) = self.loaded_modules.get(&id) {
            return Ok(names.clone());
        }
        let source = target.read().map_err(|e| {
            fail(format!("No se pudo cargar el módulo '{}': {}", path, e), span)
        })?;
        let file = self.sources.add(id.display().to_string(), &source);
        let program = modules::parse_file(&source, file).map_err(|errs| {
            let first = errs.into_iter().next();
            Box::new(first.unwrap_or_else(|| {
                Diagnostic::new(
                    DiagnosticKind::ParseError,
                    format!("Error en el módulo '{}'", path),
                    span,
                )
            }))
        })?;
        let names: Vec<Text> = declared(&program.stmts).iter().map(Text::from).collect();
        // Before running it: two modules may import each other.
        self.loaded_modules.insert(id.clone(), names.clone());
        let proto = resolve::resolve(&program, &mut self.names);
        let dir = id.parent().unwrap_or(&self.base_dir).to_path_buf();
        let outer = std::mem::replace(&mut self.base_dir, dir);
        let result = self.run_main(&proto);
        self.base_dir = outer;
        if result.is_err() {
            // The person can fix it and try again without leaving the console.
            self.loaded_modules.remove(&id);
        }
        result.map(|_| names)
    }
}

/// Frees the actions declared in a block that ends, when only they refer to each other. A
/// recursive action holds the variable that holds it, so counting references never would.
fn free_unreachable(cells: &[Option<CellRef>]) {
    let action = |cell: &CellRef| match &*cell.borrow() {
        Some(Value::Action(c)) if Rc::strong_count(c) == 1 => Some(Rc::clone(c)),
        _ => None,
    };
    // The clone made here counts too, so it is dropped before counting again.
    let mut group: Vec<(&CellRef, Rc<Closure>)> = cells
        .iter()
        .flatten()
        .filter_map(|cell| Some((cell, action(cell)?)))
        .filter(|(_, c)| !c.upvalues.is_empty())
        .collect();
    loop {
        let before = group.len();
        let inside: Vec<bool> = group
            .iter()
            .map(|(cell, _)| {
                let from_group = group
                    .iter()
                    .flat_map(|(_, c)| c.upvalues.iter())
                    .filter(|up| Rc::ptr_eq(up, cell))
                    .count();
                // One more for the frame itself.
                Rc::strong_count(cell) == from_group + 1
            })
            .collect();
        let mut keep = inside.into_iter();
        group.retain(|_| keep.next() == Some(true));
        if group.len() == before {
            break;
        }
    }
    for (cell, _) in &group {
        cell.borrow_mut().take();
    }
}

struct SavedFrame {
    base: usize,
    cell_base: usize,
    stack_len: usize,
    cells_len: usize,
}

fn join_names(names: &[Text]) -> String {
    let names: Vec<&str> = names.iter().map(Text::as_str).collect();
    names.join(", ")
}

fn count_text(required: usize, all: usize) -> String {
    if required == all {
        all.to_string()
    } else {
        format!("entre {} y {}", required, all)
    }
}

#[cold]
fn wrong_count(proto: &Proto, given: usize, span: Span) -> Fail {
    let all = proto.params.len() - proto.is_method as usize;
    fail(
        format!(
            "La acción '{}' esperaba {} argumento(s), pero recibió {}",
            proto.name,
            count_text(proto.required, all),
            given
        ),
        span,
    )
}

#[cold]
fn bad_unary(v: &Value, span: Span) -> Fail {
    fail(
        format!("Operador unario inválido para '{}'", v.type_name()),
        span,
    )
}

#[cold]
pub(crate) fn too_big(operation: String, span: Span) -> Fail {
    fail_with(
        format!("El resultado de {} no cabe en un 'int'", operation),
        "Un 'int' llega hasta 9223372036854775807. Para números más grandes usa 'float' o std/decimal",
        span,
    )
}

/// `None` when the result does not fit or does not exist.
#[inline]
fn int_op(op: BinaryOp, a: i64, b: i64) -> Option<Value> {
    Some(match op {
        BinaryOp::Add => Value::Int(a.checked_add(b)?),
        BinaryOp::Sub => Value::Int(a.checked_sub(b)?),
        BinaryOp::Mul => Value::Int(a.checked_mul(b)?),
        BinaryOp::Div => Value::Int(a.checked_div(b)?),
        BinaryOp::Mod if b == -1 => Value::Int(0),
        BinaryOp::Mod => Value::Int(a.checked_rem(b)?),
        BinaryOp::Eq => Value::Bool(a == b),
        BinaryOp::Neq => Value::Bool(a != b),
        BinaryOp::Lt => Value::Bool(a < b),
        BinaryOp::Lte => Value::Bool(a <= b),
        BinaryOp::Gt => Value::Bool(a > b),
        BinaryOp::Gte => Value::Bool(a >= b),
        BinaryOp::And | BinaryOp::Or | BinaryOp::Range | BinaryOp::UpTo => return None,
    })
}

/// `None` for what floats do like other numbers do, or cannot do.
#[inline]
fn float_op(op: BinaryOp, a: f64, b: f64) -> Option<Value> {
    Some(match op {
        BinaryOp::Add => Value::Float(a + b),
        BinaryOp::Sub => Value::Float(a - b),
        BinaryOp::Mul => Value::Float(a * b),
        BinaryOp::Div if b != 0.0 => Value::Float(a / b),
        BinaryOp::Eq => Value::Bool(a == b),
        BinaryOp::Neq => Value::Bool(a != b),
        BinaryOp::Lt => Value::Bool(a < b),
        BinaryOp::Lte => Value::Bool(a <= b),
        BinaryOp::Gt => Value::Bool(a > b),
        BinaryOp::Gte => Value::Bool(a >= b),
        _ => return None,
    })
}

#[cold]
fn int_failure(op: BinaryOp, a: i64, b: i64, span: Span) -> Res<Value> {
    let sign = match op {
        BinaryOp::Range => {
            return builtins::Numbers::new(&[Value::Int(a), Value::Int(b)])
                .and_then(|n| n.collect_list())
                .map_err(|e| {
                    fail_with(e, "Recorre los números directamente con 'bucle i en a..b'", span)
                })
        }
        BinaryOp::Div if b == 0 => return Err(fail("División por cero", span)),
        BinaryOp::Mod if b == 0 => return Err(fail("Módulo por cero", span)),
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        _ => "/",
    };
    Err(too_big(format!("{} {} {}", a, sign, b), span))
}

/// Adds without building a new value. Returns false when it has to be done the long way.
#[inline]
fn add_in_place(old: &mut Value, more: &Value) -> bool {
    match (old, more) {
        (Value::Int(a), Value::Int(b)) => match a.checked_add(*b) {
            Some(sum) => *a = sum,
            None => return false,
        },
        (Value::Float(a), Value::Float(b)) => *a += b,
        (Value::Text(a), Value::Text(b)) => a.push_str(b),
        // Only if nobody else sees it: `+` gives a new value.
        (Value::Bytes(a), Value::Bytes(b)) => match Rc::get_mut(a) {
            Some(a) => a.get_mut().extend_from_slice(&b.borrow()),
            None => return false,
        },
        (Value::Tensor(a), Value::Tensor(b)) => return tensor::add_in_place(a, b),
        _ => return false,
    }
    true
}

/// Order of numbers or of texts. Nothing for other pairs and for NaN.
fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    match (a, b) {
        (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
        (Value::Float(a), Value::Float(b)) => a.partial_cmp(b),
        (Value::Int(a), Value::Float(b)) => compare_int_float(*a, *b),
        (Value::Float(a), Value::Int(b)) => compare_int_float(*b, *a).map(Ordering::reverse),
        (Value::Text(a), Value::Text(b)) => Some(a.cmp(b)),
        _ => None,
    }
}

/// The elements of a list, or the numbers of a value of bytes.
fn listed(v: &Value) -> Option<Vec<Value>> {
    match v {
        Value::List(l) => Some(l.borrow().clone()),
        Value::Bytes(b) => Some(b.borrow().iter().map(|b| Value::Int(i64::from(*b))).collect()),
        _ => None,
    }
}

/// A value of bytes turned into a list; the others stay as they are.
fn as_list(v: Value) -> Value {
    match &v {
        Value::Bytes(_) => Value::list(listed(&v).unwrap_or_default()),
        _ => v,
    }
}

fn int_index(index: &Value, span: Span) -> Res<i64> {
    match index {
        Value::Int(i) => Ok(*i),
        other => Err(fail(
            format!("El índice debe ser 'int', no '{}'", other.type_name()),
            span,
        )),
    }
}

fn text_key(index: &Value, span: Span) -> Res<&Text> {
    match index {
        Value::Text(k) => Ok(k),
        other => Err(fail(
            format!("La clave del mapa debe ser 'text', no '{}'", other.type_name()),
            span,
        )),
    }
}

#[cold]
fn out_of_range(i: i64, len: usize, span: Span) -> Fail {
    fail(
        format!("Índice {} fuera de rango (longitud {})", i, len),
        span,
    )
}

fn get_index(this: &Value, index: &Value, index_span: Span, span: Span) -> Res<Value> {
    match this {
        Value::List(l) => {
            let i = int_index(index, index_span)?;
            let l = l.borrow();
            usize::try_from(i)
                .ok()
                .and_then(|i| l.get(i).cloned())
                .ok_or_else(|| out_of_range(i, l.len(), span))
        }
        Value::Bytes(b) => {
            let i = int_index(index, index_span)?;
            let b = b.borrow();
            usize::try_from(i)
                .ok()
                .and_then(|i| b.get(i))
                .map(|b| Value::Int(i64::from(*b)))
                .ok_or_else(|| out_of_range(i, b.len(), span))
        }
        Value::Map(m) => {
            let key = text_key(index, index_span)?;
            m.borrow()
                .get_name(key)
                .cloned()
                .ok_or_else(|| fail(format!("Clave '{}' no encontrada en el mapa", key), span))
        }
        Value::Shape(s) => {
            let key = text_key(index, index_span)?;
            s.fields.borrow().get_name(key).cloned().ok_or_else(|| {
                fail(
                    format!("La estructura '{}' no tiene el campo '{}'", s.def.name, key),
                    span,
                )
            })
        }
        Value::Text(s) => {
            let i = int_index(index, index_span)?;
            usize::try_from(i)
                .ok()
                .and_then(|i| s.char_at(i))
                .map(Value::Text)
                .ok_or_else(|| out_of_range(i, s.char_count(), span))
        }
        Value::Tensor(t) if t.axes() > 0 => {
            let i = int_index(index, index_span)?;
            let size = t.shape()[0];
            match usize::try_from(i).ok().filter(|i| *i < size) {
                Some(i) => tensor::at(t, i).map_err(|e| fail(e, span)),
                None => Err(out_of_range(i, size, span)),
            }
        }
        other => Err(fail(
            format!("No se puede indexar '{}'", other.type_name()),
            span,
        )),
    }
}

fn set_index(this: &Value, index: &Value, v: Value, index_span: Span, span: Span) -> Res<()> {
    match this {
        Value::List(l) => {
            let i = int_index(index, index_span)?;
            let mut l = l.borrow_mut();
            let len = l.len();
            match usize::try_from(i).ok().and_then(|i| l.get_mut(i)) {
                Some(slot) => {
                    let old = std::mem::replace(slot, v);
                    drop(l);
                    drop(old);
                    Ok(())
                }
                None => Err(out_of_range(i, len, span)),
            }
        }
        Value::Bytes(b) => {
            let i = int_index(index, index_span)?;
            let v = crate::bytes::checked_byte(&v).map_err(|e| fail(e, span))?;
            let mut b = b.borrow_mut();
            let len = b.len();
            match usize::try_from(i).ok().and_then(|i| b.get_mut(i)) {
                Some(slot) => {
                    *slot = v;
                    Ok(())
                }
                None => Err(out_of_range(i, len, span)),
            }
        }
        Value::Map(m) => {
            let key = text_key(index, index_span)?;
            m.borrow_mut().insert(key, v);
            Ok(())
        }
        Value::Shape(s) => {
            let key = text_key(index, index_span)?;
            s.fields.borrow_mut().insert(key, v);
            Ok(())
        }
        Value::Tensor(_) => Err(fail_with(
            "Los números de un tensor no se pueden cambiar uno por uno",
            "Haz otro tensor con una operación, o usa una lista y conviértela al final con tensor.crear(lista)",
            span,
        )),
        other => Err(fail(
            format!("No se puede asignar por índice a '{}'", other.type_name()),
            span,
        )),
    }
}
