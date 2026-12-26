//! Runs resolved code.

use crate::ir::*;
use crate::link::declared;
use crate::modules;
use crate::native::{Hot, Native};
use crate::remote::object;
use crate::text::{Text, Writer};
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
                None => Err(undefined(&self.globals[i as usize].name, span)),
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
        cell.borrow().clone().ok_or_else(|| not_yet(span))
    }

    #[inline(always)]
    fn set(&mut self, place: Place, value: Value, mutable: bool) {
        if let Place::Slot(i) = place {
            std::mem::replace(&mut self.stack[self.base + i as usize], value).forget();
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

    pub(crate) fn check_global(&self, i: u32, span: Span) -> Res<()> {
        let global = &self.globals[i as usize];
        if global.value.is_none() {
            return Err(undefined(&global.name, span));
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
        self.clear_stack(saved.stack_len);
        if self.cells.len() > saved.cells_len {
            free_unreachable(&self.cells[saved.cells_len..]);
            self.cells.truncate(saved.cells_len);
        }
        self.base = saved.base;
        self.cell_base = saved.cell_base;
    }

    /// Calls any value with the arguments on top of the stack, which it removes.
    #[inline]
    pub(crate) fn invoke(&mut self, f: &Value, count: usize, span: &Span) -> Res<Value> {
        match f {
            Value::Action(c) if c.upvalues.is_empty() && c.this.is_none() => {
                self.call_proto(&c.proto, count, None, span)
            }
            Value::Action(c) => self.call_closure(c, count, None, span),
            Value::Builtin(native) => self.call_native(*native, count, span),
            Value::Constructor(info) => self.construct(info, count, None, *span),
            Value::Remote(_) if is_remote(f) => {
                let at = self.stack.len() - count;
                let args: Vec<Value> = self.stack.drain(at..).collect();
                self.remote_call(f, None, &args, &[], false, *span)
            }
            other => {
                self.stack.truncate(self.stack.len() - count);
                Err(not_callable(other, *span))
            }
        }
    }

    pub(crate) fn invoke_value(&mut self, f: &Value, args: Vec<Value>, span: Span) -> Res<Value> {
        let count = args.len();
        self.stack.extend(args);
        self.invoke(f, count, &span)
    }

    fn call_closure(
        &mut self,
        closure: &Rc<Closure>,
        mut count: usize,
        given: Option<&[bool]>,
        span: &Span,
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
    pub(crate) fn call_proto(
        &mut self,
        proto: &Proto,
        count: usize,
        given: Option<&[bool]>,
        span: &Span,
    ) -> Res<Value> {
        let base = self.stack.len() - count;
        if proto.is_simple && count == proto.params.len() && given.is_none() && !self.is_traced {
            return self.call_simple(proto, base, span);
        }
        let hidden = proto.is_method as usize;
        if given.is_none() && !(proto.required + hidden..=proto.params.len()).contains(&count) {
            self.stack.truncate(base);
            return Err(wrong_count(proto, count - hidden, *span));
        }
        if let Some(code) = proto.compiled {
            let result = code(self, count, given, span);
            self.stack.truncate(base);
            return result;
        }
        if self.stack_base.abs_diff(stack_position()) > self.stack_budget {
            self.stack.truncate(base);
            return Err(too_deep(*span));
        }
        let frame = self.enter_frame(proto, base);
        let started = self.is_traced.then(|| self.trace_call(proto, *span));
        let result = self.run_action(proto, count, given);
        if let Some(started) = started {
            self.running.pop();
            self.profile_leave(proto, started);
        }
        self.leave_frame(frame);
        Self::result_of(result, proto, span)
    }

    /// The usual call: every argument is there, from `base` on, and no action inside this one
    /// uses its variables.
    fn call_simple(&mut self, proto: &Proto, base: usize, span: &Span) -> Res<Value> {
        if self.stack_base.abs_diff(stack_position()) > self.stack_budget {
            self.stack.truncate(base);
            return Err(too_deep(*span));
        }
        let outer = std::mem::replace(&mut self.base, base);
        for _ in proto.params.len()..proto.slots {
            self.stack.push(Value::Void);
        }
        let result = self.steps(&proto.body.steps);
        self.clear_stack(base);
        self.base = outer;
        Self::result_of(result, proto, span)
    }

    #[inline(always)]
    fn result_of(result: Res<Flow>, proto: &Proto, span: &Span) -> Res<Value> {
        match result {
            Ok(Flow::Give(v)) => Ok(v),
            Ok(Flow::Next) => Ok(Value::Void),
            Ok(Flow::Stop | Flow::Skip) => Err(fail("'parar'/'seguir' fuera de un 'bucle'", *span)),
            Err(mut e) => {
                e.leave(&proto.name, *span);
                Err(e)
            }
        }
    }

    #[inline(always)]
    fn clear_stack(&mut self, len: usize) {
        while self.stack.len() > len {
            if let Some(v) = self.stack.pop() {
                v.forget();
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
                Some(code) => self.call_proto(code, 0, None, &span)?,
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
        kept: bool,
        span: Span,
    ) -> Res<Value> {
        let f = match &callee.op {
            // A method of an object of another language.
            Op::Field { object, name } if self.bridges.used() => {
                let this = self.eval_kept(object)?;
                if is_remote(&this) {
                    let given = self.items(args)?;
                    let named = self.named_values(named)?;
                    return self.remote_call(&this, Some(name), &given, &named, kept, span);
                }
                self.field(&this, name, callee.span)?
            }
            _ => self.eval(callee)?,
        };
        let given = self.items(args)?;
        if is_remote(&f) {
            let named = self.named_values(named)?;
            return self.remote_call(&f, None, &given, &named, kept, span);
        }
        if named.is_empty() {
            return self.invoke_value(&f, given, span);
        }
        let mut call = MixedCall::new(f, given, span)?;
        for (name, node) in named {
            let i = call.place(name, node.span)?;
            let v = self.eval(node)?;
            call.set(i, v);
        }
        call.run(self, span)
    }

    fn named_values(&mut self, named: &[(Text, Node)]) -> Res<Vec<(Text, Value, Span)>> {
        named
            .iter()
            .map(|(name, node)| Ok((name.clone(), self.eval(node)?, node.span)))
            .collect()
    }

    /// Calls a value giving some of its arguments by name.
    pub(crate) fn call_named(
        &mut self,
        f: &Value,
        given: Vec<Value>,
        named: Vec<(Text, Value, Span)>,
        span: Span,
    ) -> Res<Value> {
        if named.is_empty() {
            return self.invoke_value(f, given, span);
        }
        if is_remote(f) {
            return self.remote_call(f, None, &given, &named, false, span);
        }
        let mut call = MixedCall::new(f.clone(), given, span)?;
        for (name, v, at) in named {
            let i = call.place(&name, at)?;
            call.set(i, v);
        }
        call.run(self, span)
    }

    /// Runs a method of a shape with its arguments already on the stack.
    pub(crate) fn call_method(
        &mut self,
        this: Value,
        method: &Arc<Proto>,
        count: usize,
        span: Span,
    ) -> Res<Value> {
        let at = self.stack.len() - count;
        self.stack.insert(at, this);
        self.call_proto(method, count + 1, None, &span)
    }

    #[inline(never)]
    fn call_field(
        &mut self,
        object: &Node,
        name: &Text,
        args: &[Node],
        span: &Span,
    ) -> Res<Value> {
        let this = self.eval_object(object)?;
        self.call_member(this, name, args, span)
    }

    fn call_member(&mut self, this: Value, name: &Text, args: &[Node], span: &Span) -> Res<Value> {
        if let Value::Shape(s) = &this {
            if let Some(i) = s.method_place(name) {
                let s = Rc::clone(s);
                self.stack.push(this);
                if let Err(e) = self.push_args(args) {
                    self.stack.pop();
                    return Err(e);
                }
                return self.call_proto(&s.def.methods[i].1, args.len() + 1, None, span);
            }
        }
        if is_remote(&this) {
            let args = self.values(args)?;
            return self.remote_call(&this, Some(name), &args, &[], false, *span);
        }
        // `x.suma()` is `tensor.suma(x)`.
        if let Value::Tensor(_) = &this {
            let Some(native) = Native::of_tensors(name) else {
                return self.field(&this, name, *span);
            };
            self.stack.push(this);
            if let Err(e) = self.push_args(args) {
                self.stack.pop();
                return Err(e);
            }
            return self.call_native(native, args.len() + 1, span);
        }
        let f = self.field(&this, name, *span)?;
        self.push_args(args)?;
        self.invoke(&f, args.len(), span)
    }

    fn values(&mut self, nodes: &[Node]) -> Res<Vec<Value>> {
        nodes.iter().map(|n| self.eval(n)).collect()
    }

    /// What goes before a `.` or a `[`. In a chain like `f.read().decode()` on an object of
    /// another language, what the steps in the middle give stays there.
    #[inline(always)]
    fn eval_object(&mut self, node: &Node) -> Res<Value> {
        if self.bridges.used() {
            self.eval_kept(node)
        } else {
            self.eval(node)
        }
    }

    #[inline(never)]
    fn eval_kept(&mut self, node: &Node) -> Res<Value> {
        match &node.op {
            Op::Field { object, name } => {
                let this = self.eval_kept(object)?;
                if is_remote(&this) {
                    return self.remote_get(&this, name, false, true, node.span);
                }
                self.field(&this, name, node.span)
            }
            Op::Index { object, index } => {
                let this = self.eval_kept(object)?;
                let at = self.index_for(&this, index)?;
                if is_remote(&this) {
                    return self.remote_index(&this, &at, true, node.span);
                }
                get_index(&this, &at, index.span, node.span)
            }
            Op::CallField { object, name, args } => {
                let this = self.eval_kept(object)?;
                if !is_remote(&this) {
                    return self.call_member(this, name, args, &node.span);
                }
                let args = self.values(args)?;
                self.remote_call(&this, Some(name), &args, &[], true, node.span)
            }
            Op::Call { callee, args } => {
                let f = self.eval(callee)?;
                if !is_remote(&f) {
                    return self.call_with(&f, args, &node.span);
                }
                let args = self.values(args)?;
                self.remote_call(&f, None, &args, &[], true, node.span)
            }
            Op::CallMixed {
                callee,
                args,
                named,
            } => self.call_mixed(callee, args, named, true, node.span),
            _ => self.eval(node),
        }
    }

    /// An index. For an object of another language, `a..b` is a slice of it.
    fn index_for(&mut self, this: &Value, index: &Node) -> Res<Value> {
        match &index.op {
            Op::Binary {
                op: BinaryOp::Range,
                sides,
            } if is_remote(this) => {
                let limits = [self.eval(&sides[0])?, self.eval(&sides[1])?];
                self.call_builtin("externo.corte", &limits, index.span)
            }
            _ => self.eval(index),
        }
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
                        old.forget();
                        return Ok(Flow::Next);
                    }
                }
                let target = self.eval_object(object)?;
                let at = self.index_for(&target, index)?;
                if is_remote(&target) {
                    self.remote_put(&target, &at, &v, step.span)?;
                } else {
                    set_index(&target, &at, v, index.span, step.span)?;
                }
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
                self.add_global(*global as usize, &more, step.span)?;
            }
            StepKind::SetField {
                object,
                field,
                value,
            } => {
                let v = self.eval(value)?;
                let this = self.eval_object(object)?;
                if is_remote(&this) {
                    self.remote_set(&this, field, &v, step.span)?;
                } else {
                    set_field(&this, field, v, object.span)?;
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
            StepKind::Contract { id, methods } => self.declare_contract(*id, methods),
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
                    other => return Err(not_a_count(&other, count.span)),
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
                if is_remote(&source) {
                    let pairs = self.remote_iter(&source, true, iterable.span)?;
                    while let Some(pair) = self.remote_next(&pairs, iterable.span)? {
                        let Value::List(pair) = &pair else { continue };
                        let [k, v] = &pair.borrow()[..] else { continue };
                        self.renew(&body.fresh);
                        self.set(*key, k.clone(), false);
                        self.set(*value, v.clone(), false);
                        after_turn!(self.steps(&body.steps)?);
                    }
                    return Ok(Flow::Next);
                }
                for (k, v) in pairs(&source, iterable.span)? {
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
        let mut walk = self.start_walk(&source, iterable.span)?;
        while let Some(v) = walk.next(self, iterable.span)? {
            self.renew(&body.fresh);
            self.set(var, v, false);
            after_turn!(self.steps(&body.steps)?);
        }
        Ok(Flow::Next)
    }

    /// What `bucle x en` goes through, except the ranges of numbers.
    pub(crate) fn start_walk(&mut self, source: &Value, span: Span) -> Res<Walk> {
        Ok(match source {
            // The loop goes through the elements that there were when it started.
            Value::List(l) => Walk::Items(l.borrow().clone().into_iter()),
            Value::Text(s) => {
                Walk::Items(s.chars().map(Value::text).collect::<Vec<_>>().into_iter())
            }
            Value::Bytes(b) => {
                Walk::Items(numbers_of(b).into_iter())
            }
            // The keys, in the order they were added.
            Value::Map(m) => {
                let keys: Vec<Value> = m.borrow().keys().cloned().map(Value::Text).collect();
                Walk::Items(keys.into_iter())
            }
            Value::Channel(c) => Walk::Channel(Arc::clone(c)),
            this if is_remote(this) => Walk::Remote(self.remote_iter(this, false, span)?),
            Value::Tensor(t) if t.axes() > 0 => Walk::Tensor(Arc::clone(t), 0),
            Value::Shape(s) => {
                let boxed = s.def.method_named(["proximo", "try_next"]);
                match boxed.or_else(|| s.def.method_named(["siguiente", "next"])) {
                    Some(next) => Walk::Shape(source.clone(), Arc::clone(next), boxed.is_some()),
                    None => return Err(not_iterable(source, span)),
                }
            }
            other => return Err(not_iterable(other, span)),
        })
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
        let fields = fields_to_open(&source, span)?;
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
        let list = list_to_open(&source, names.len(), span)?;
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

    pub(crate) fn declare_contract(&mut self, id: u32, methods: &[(Text, Arc<Proto>)]) {
        let id = id as usize;
        if self.contracts.len() <= id {
            self.contracts.resize(id + 1, None);
        }
        self.contracts[id] = Some(methods.to_vec());
    }

    /// `x += e` on a global already checked.
    pub(crate) fn add_global(&mut self, i: usize, more: &Value, span: Span) -> Res<()> {
        let old = self.globals[i].value.as_mut().expect("already checked");
        if !add_in_place(old, more) {
            let old = old.clone();
            let sum = self.binary(BinaryOp::Add, old, more.clone(), span)?;
            self.globals[i].value = Some(sum);
        }
        Ok(())
    }

    pub(crate) fn declare_shape(&mut self, code: &Arc<ShapeCode>, span: Span) -> Res<()> {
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
        let def = ShapeDef::new(code.name.clone(), Some(Arc::clone(code)), methods);
        self.shapes[id] = Some(Arc::new(def));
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
                within(value, &from, &to, *with_end)
            }
            Pattern::Variant { path, args, span } => {
                let path = self.eval(path)?;
                let info = variant_in_pattern(&path, args.len(), *span)?;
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
                        Value::Shape(s) => s.get(key),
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
            Value::Shape(s) => s.get(name),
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
    #[inline(always)]
    fn known_int(&self, node: &Node) -> Option<i64> {
        match &node.op {
            Op::Int(v) => Some(*v),
            Op::Read(Place::Slot(i)) => match &self.stack[self.base + *i as usize] {
                Value::Int(v) => Some(*v),
                _ => None,
            },
            Op::Read(place) => self.known_shared_int(*place),
            _ => None,
        }
    }

    #[inline(never)]
    fn known_shared_int(&self, place: Place) -> Option<i64> {
        let int = |v: &Option<Value>| match v {
            Some(Value::Int(v)) => Some(*v),
            _ => None,
        };
        match place {
            Place::Upvalue(i) => int(&self.upvalues[i as usize].borrow()),
            Place::Global(i) => int(&self.globals[i as usize].value),
            Place::Cell(i) => int(&self.cell(i).borrow()),
            Place::Slot(_) => None,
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
            other => Err(not_a_condition(&other, place, node.span)),
        }
    }

    fn logical(&mut self, node: &Node, op: &str) -> Res<bool> {
        match self.eval(node)? {
            Value::Bool(b) => Ok(b),
            _ => Err(not_logical(op, node.span)),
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
            spread_into(&mut out, &v, item.node.span)?;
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
            Op::Read(Place::Slot(i)) => Ok(self.stack[self.base + *i as usize].clone()),
            Op::Read(place) => self.read(*place, node.span),
            Op::ReadLate(late, earlier) => self
                .read(*late, node.span)
                .or_else(|_| self.read(*earlier, node.span)),
            // Each of these has its own function: together they would need a big piece of the
            // native stack, prepared even to read a variable.
            Op::Binary { op, sides } => self.eval_binary(*op, sides, &node.span),
            Op::CallGlobal { global, args } => self.call_global(*global, args, &node.span),
            Op::Call { callee, args } => self.eval_call(callee, args, &node.span),
            Op::CallNative { native, args } => self.eval_native(*native, args, &node.span),
            Op::CallField { object, name, args } => {
                self.call_field(object, name, args, &node.span)
            }
            Op::Field { object, name } => self.eval_field(object, name, &node.span),
            Op::Index { object, index } => self.eval_index(object, index, &node.span),
            _ => self.eval_rare(node),
        }
    }

    #[inline(never)]
    fn eval_binary(&mut self, op: BinaryOp, sides: &[Node; 2], span: &Span) -> Res<Value> {
        if let (Some(a), Some(b)) = (self.known_int(&sides[0]), self.known_int(&sides[1])) {
            if let Some(v) = int_op(op, a, b) {
                return Ok(v);
            }
        }
        let a = self.eval(&sides[0])?;
        let b = self.eval(&sides[1])?;
        let quick = match (&a, &b) {
            (Value::Int(x), Value::Int(y)) => int_op(op, *x, *y),
            (Value::Float(x), Value::Float(y)) => float_op(op, *x, *y),
            _ => None,
        };
        match quick {
            Some(v) => Ok(v),
            None => self.binary(op, a, b, *span),
        }
    }

    #[inline(never)]
    fn call_global(&mut self, global: u32, args: &[Node], span: &Span) -> Res<Value> {
        // Its own copy, because the global may change while the action runs.
        match &self.globals[global as usize].value {
            Some(Value::Action(c)) if c.upvalues.is_empty() && c.this.is_none() => {
                let c = Rc::clone(c);
                self.push_args(args)?;
                self.call_proto(&c.proto, args.len(), None, span)
            }
            Some(f) => {
                let f = f.clone();
                self.call_with(&f, args, span)
            }
            None => self.read(Place::Global(global), *span),
        }
    }

    #[inline(never)]
    fn eval_call(&mut self, callee: &Node, args: &[Node], span: &Span) -> Res<Value> {
        let f = self.eval(callee)?;
        self.call_with(&f, args, span)
    }

    #[inline(never)]
    fn eval_native(&mut self, native: Native, args: &[Node], span: &Span) -> Res<Value> {
        self.push_args(args)?;
        self.call_native(native, args.len(), span)
    }

    fn call_with(&mut self, f: &Value, args: &[Node], span: &Span) -> Res<Value> {
        self.push_args(args)?;
        self.invoke(f, args.len(), span)
    }

    #[inline(never)]
    fn eval_field(&mut self, object: &Node, name: &Text, span: &Span) -> Res<Value> {
        if let Some(v) = self.quick_field(object, name) {
            return Ok(v);
        }
        let this = self.eval_object(object)?;
        self.field(&this, name, *span)
    }

    #[inline(never)]
    fn eval_index(&mut self, object: &Node, index: &Node, span: &Span) -> Res<Value> {
        if let Some(v) = self.quick_index(object, index) {
            return Ok(v);
        }
        let this = self.eval_object(object)?;
        let at = self.index_for(&this, index)?;
        if is_remote(&this) {
            return self.remote_index(&this, &at, false, *span);
        }
        get_index(&this, &at, index.span, *span)
    }

    /// Apart from `eval`, so the usual expressions use less of the native stack.
    #[inline(never)]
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
            Op::Neg(inner) => {
                let v = self.eval(inner)?;
                self.negate(v, node.span)
            }
            Op::Template(pieces) => {
                let mut out = Writer::new();
                for piece in pieces {
                    match piece {
                        Piece::Literal(s) => out.push_str(s),
                        Piece::Value(e) => {
                            let v = self.eval(e)?;
                            self.write_value(&mut out, &v, e.span)?;
                        }
                    }
                }
                Ok(Value::Text(out.finish()))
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
                    spread_into_map(&mut map, &v, item.node.span)?;
                }
                Ok(Value::map(map))
            }
            Op::Lambda(proto) => Ok(self.close_over(proto)),
            Op::Shape { id, fields } => self.new_shape(*id, fields, node.span),
            Op::OptionalField { object, name } => {
                let this = self.eval(object)?;
                self.optional_field(&this, name, node.span)
            }
            Op::Rescue { value, fallback } => match self.eval_or_none(value) {
                Some(v) => Ok(v),
                None => self.eval(fallback),
            },
            Op::Bridge { lang, code } => {
                let script = self.eval(code)?;
                run_bridge(lang, &script, code.span, node.span)
            }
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
                Err(no_case(&v, node.span))
            }
            Op::Spawn(proto) => {
                let code = self.close_over(proto);
                self.start_task(code, node.span, false).map(Value::Task)
            }
            Op::CallMixed {
                callee,
                args,
                named,
            } => self.call_mixed(callee, args, named, false, node.span),
            Op::Fail(e) => Err(e.clone()),
            _ => unreachable!("handled by eval"),
        }
    }

    /// The value of an expression, if it gives one.
    fn eval_or_none(&mut self, node: &Node) -> Option<Value> {
        let v = match &node.op {
            Op::Index { object, index } => {
                let this = self.eval_object(object).ok()?;
                let at = self.index_for(&this, index).ok()?;
                if !is_remote(&this) {
                    return index_or_none(&this, &at);
                }
                self.remote_index(&this, &at, false, node.span).ok()?
            }
            _ => self.eval(node).ok()?,
        };
        (!matches!(v, Value::Void)).then_some(v)
    }

    fn new_shape(&mut self, id: u32, fields: &[(Text, Node)], span: Span) -> Res<Value> {
        let def = self.shape_def(id as usize);
        let declared = def.code.as_ref().map_or(&[][..], |c| &c.fields);
        let in_order = declared.len() == fields.len()
            && declared.iter().zip(fields).all(|(d, (k, _))| d.name.same(k) || d.name == *k);
        if in_order {
            let mut values = Vec::with_capacity(fields.len());
            for (_, node) in fields {
                values.push(self.eval(node)?);
            }
            return Ok(Value::Shape(Rc::new(ShapeInstance::new(def, values))));
        }
        // Declared fields first and in their order, whatever the order given here.
        let mut given = ValueMap::with_capacity(fields.len());
        for (k, node) in fields {
            let v = self.eval(node)?;
            given.insert(k, v);
        }
        let mut all = Vec::with_capacity(declared.len());
        for d in declared {
            if let Some(v) = given.remove(&d.name) {
                all.push((d.name.clone(), v));
            } else if let Some(default) = &d.default {
                all.push((d.name.clone(), self.call_proto(default, 0, None, &span)?));
            }
        }
        all.extend(given.iter().map(|(k, v)| (k.clone(), v.clone())));
        Ok(Value::Shape(Rc::new(ShapeInstance::with_fields(def, all))))
    }

    pub(crate) fn optional_field(&mut self, this: &Value, name: &Text, span: Span) -> Res<Value> {
        match this {
            Value::Void => Ok(Value::Void),
            Value::Map(m) => Ok(m.borrow().get_name(name).cloned().unwrap_or(Value::Void)),
            this if is_remote(this) => self.remote_get(this, name, true, false, span),
            this => self.field(this, name, span),
        }
    }

    pub(crate) fn field(&mut self, this: &Value, name: &Text, span: Span) -> Res<Value> {
        match this {
            Value::Shape(s) => {
                if let Some(v) = s.get(name) {
                    return Ok(v);
                }
                match s.def.method(name) {
                    Some(proto) => Ok(bound(proto, this)),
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
            this if is_remote(this) => self.remote_get(this, name, false, false, span),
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

    /// Adds the text of a value to another one.
    #[inline]
    pub(crate) fn write_value(&mut self, out: &mut Writer, v: &Value, span: Span) -> Res<()> {
        match v {
            Value::Text(s) => out.push_str(s),
            Value::Int(n) => out.push_int(*n),
            _ => out.push_str(&self.show(v, span)?),
        }
        Ok(())
    }

    /// The text of a value for people. Shapes may decide theirs with `a_texto`.
    pub(crate) fn show(&mut self, v: &Value, span: Span) -> Res<String> {
        if let Value::Shape(s) = v {
            if let Some(method) = s.def.method_named(["a_texto", "to_text"]).cloned() {
                let text = self.call_method(v.clone(), &method, 0, span)?;
                return Ok(text.to_string());
            }
        }
        if is_remote(v) {
            return self.remote_text(v, span);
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
                    || s.view().values().iter().any(inside)
            }
            Value::List(l) => l.borrow().iter().any(inside),
            Value::Map(m) => m.borrow().values().any(inside),
            Value::Variant(x) => x.values.iter().any(inside),
            other => is_remote(other),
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
            let text = if is_remote(v) { self.remote_text(v, span)? } else { v.to_string() };
            out.push_str(&text);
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
        let named = |(k, x): (&Text, &Value)| (Some(k.clone()), x.clone());
        let (open, items, close): (_, Vec<(Option<Text>, Value)>, _) = match v {
            Value::List(l) => {
                let items = l.borrow().iter().map(|x| (None, x.clone())).collect();
                ("[".to_string(), items, "]")
            }
            Value::Map(m) => ("{ ".to_string(), m.borrow().iter().map(named).collect(), " }"),
            Value::Shape(s) => (
                format!("{} {{ ", s.def.name),
                s.view().iter().map(named).collect(),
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

    pub(crate) fn negate(&mut self, v: Value, span: Span) -> Res<Value> {
        match v {
            Value::Int(v) => v
                .checked_neg()
                .map(Value::Int)
                .ok_or_else(|| too_big(format!("-({})", v), span)),
            Value::Float(v) => Ok(Value::Float(-v)),
            this if is_remote(&this) => self.remote_negate(&this, span),
            Value::Tensor(_) => self.binary(BinaryOp::Mul, v, Value::Int(-1), span),
            Value::Shape(s) if s.def.method_named(["negar", "negate"]).is_some() => {
                let method = s.def.method_named(["negar", "negate"]).cloned();
                let method = method.expect("just checked");
                self.call_method(Value::Shape(s), &method, 0, span)
            }
            other => Err(bad_unary(&other, span)),
        }
    }

    /// `==`. Shapes may decide it with `igual`.
    pub(crate) fn same(&mut self, a: &Value, b: &Value, span: Span) -> Res<bool> {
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
            // To ask for nothing is not a matter of the other language.
            (_, Value::Void) | (Value::Void, _) if matches!(op, BinaryOp::Eq | BinaryOp::Neq) => {}
            _ if is_remote(&a) || is_remote(&b) => return self.remote_binary(op, &a, &b, span),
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
            return Ok(Value::Text(Text::joined(x, y)));
        }
        if let (Value::Bytes(x), Value::Bytes(y), BinaryOp::Add) = (&a, &b, op) {
            let mut out = x.borrow().clone();
            out.extend_from_slice(&y.borrow());
            return Ok(crate::bytes::new(out));
        }
        if let (Value::List(x), Value::List(y), BinaryOp::Add) = (&a, &b, op) {
            let both = x.borrow().iter().chain(y.borrow().iter()).cloned().collect();
            return Ok(Value::list(both));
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
        native: Native,
        count: usize,
        span: &Span,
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
            let result = match permissions::check(native.full_name(), args, *span) {
                Ok(_turn) => tensor::call(native.name(), args).map_err(|e| fail(e, *span)),
                Err(refusal) => Err(Box::new(refusal)),
            };
            self.stack.truncate(at);
            return result;
        }
        // Out of the stack, because a native may call actions that use it. Nearly all of them
        // have few arguments, which need no memory of their own.
        let name = native.full_name();
        let mut take = || self.stack.pop().unwrap_or(Value::Void);
        match count {
            0 => self.call_builtin(name, &[], *span),
            1 => {
                let args = [take()];
                self.call_builtin(name, &args, *span)
            }
            2 => {
                let (b, a) = (take(), take());
                self.call_builtin(name, &[a, b], *span)
            }
            3 => {
                let (c, b, a) = (take(), take(), take());
                self.call_builtin(name, &[a, b, c], *span)
            }
            _ => {
                let args: Vec<Value> = self.stack.drain(at..).collect();
                self.call_builtin(name, &args, *span)
            }
        }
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
pub(crate) fn free_unreachable(cells: &[Option<CellRef>]) {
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

/// What a loop goes through, already found.
pub enum Walk {
    Items(std::vec::IntoIter<Value>),
    Channel(Arc<crate::channel::Channel>),
    /// Along its first axis, from the position it is at.
    Tensor(Arc<tensor::Tensor>, usize),
    /// A shape that knows its next element gives them until it gives nothing.
    Shape(Value, Arc<Proto>, bool),
    /// An iterator of another language.
    Remote(Value),
}

impl Walk {
    #[inline]
    pub fn next(&mut self, program: &mut Interpreter, span: Span) -> Res<Option<Value>> {
        match self {
            Walk::Items(items) => Ok(items.next()),
            Walk::Channel(c) => Ok(match c.receive(None) {
                crate::channel::Received::Value(v) => Some(v.value()),
                _ => None,
            }),
            Walk::Tensor(t, i) => {
                if *i == t.shape()[0] {
                    return Ok(None);
                }
                *i += 1;
                tensor::at(t, *i - 1).map(Some).map_err(|e| fail(e, span))
            }
            Walk::Remote(items) => program.remote_next(items, span),
            Walk::Shape(this, next, boxed) => {
                let given = program.call_method(this.clone(), next, 0, span)?;
                match given {
                    Value::List(l) if *boxed => Ok(l.borrow().first().cloned()),
                    other if *boxed => Err(fail_with(
                        format!("proximo() dio '{}' y no una lista", other.type_name()),
                        "Da [valor], o [] cuando ya no queda nada",
                        span,
                    )),
                    Value::Void => Ok(None),
                    v => Ok(Some(v)),
                }
            }
        }
    }
}

/// A call with arguments by name, while they are being worked out.
pub struct MixedCall {
    f: Value,
    names: Vec<Text>,
    label: String,
    given: Vec<Value>,
    present: Vec<bool>,
}

impl MixedCall {
    pub fn new(f: Value, mut given: Vec<Value>, span: Span) -> Res<Self> {
        let names: Vec<Text> = match &f {
            Value::Action(c) => c.proto.params[c.proto.is_method as usize..]
                .iter()
                .map(|p| p.name.clone())
                .collect(),
            Value::Constructor(info) => info.fields.iter().map(|f| f.name.clone()).collect(),
            Value::Builtin(n) => {
                return Err(fail(
                    format!(
                        "'{}' no admite argumentos por nombre; escríbelos en orden",
                        n.full_name()
                    ),
                    span,
                ))
            }
            other => return Err(not_callable(other, span)),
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
        Ok(Self {
            f,
            names,
            label,
            given,
            present,
        })
    }

    /// The position of the parameter called `name`, which nobody has given yet.
    pub fn place(&mut self, name: &Text, span: Span) -> Res<usize> {
        let Some(i) = self.names.iter().position(|n| n == name) else {
            return Err(fail_with(
                format!("{} no tiene un parámetro '{}'", self.label, name),
                &format!("Sus parámetros son: {}", join_names(&self.names)),
                span,
            ));
        };
        if self.present[i] {
            return Err(fail(
                format!("{} recibe '{}' dos veces", self.label, name),
                span,
            ));
        }
        self.present[i] = true;
        Ok(i)
    }

    pub fn set(&mut self, i: usize, v: Value) {
        self.given[i] = v;
    }

    pub fn run(mut self, program: &mut Interpreter, span: Span) -> Res<Value> {
        let is_optional = |i: usize| match &self.f {
            Value::Action(c) => c.proto.params[i + c.proto.is_method as usize]
                .default
                .is_some(),
            Value::Constructor(info) => info.fields[i].default.is_some(),
            _ => false,
        };
        let missing = (0..self.names.len()).find(|&i| !self.present[i] && !is_optional(i));
        if let Some(i) = missing {
            return Err(fail(
                format!("{} necesita el argumento '{}'", self.label, self.names[i]),
                span,
            ));
        }
        let count = self.given.len();
        program.stack.extend(self.given);
        match &self.f {
            Value::Action(c) => {
                if c.proto.is_method {
                    self.present.insert(0, true);
                }
                program.call_closure(c, count, Some(&self.present), &span)
            }
            Value::Constructor(info) => {
                program.construct(info, count, Some(&self.present), span)
            }
            _ => unreachable!("checked above"),
        }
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
pub(crate) fn wrong_count(proto: &Proto, given: usize, span: Span) -> Fail {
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

#[inline]
fn is_remote(v: &Value) -> bool {
    object(v).is_some()
}

#[cold]
pub(crate) fn bad_unary(v: &Value, span: Span) -> Fail {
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
pub(crate) fn int_op(op: BinaryOp, a: i64, b: i64) -> Option<Value> {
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
pub(crate) fn float_op(op: BinaryOp, a: f64, b: f64) -> Option<Value> {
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
pub(crate) fn int_failure(op: BinaryOp, a: i64, b: i64, span: Span) -> Res<Value> {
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
pub(crate) fn add_in_place(old: &mut Value, more: &Value) -> bool {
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

fn numbers_of(b: &RefCell<Vec<u8>>) -> Vec<Value> {
    b.borrow().iter().map(|b| Value::Int(i64::from(*b))).collect()
}

/// The elements of a list, or the numbers of a value of bytes.
pub(crate) fn listed(v: &Value) -> Option<Vec<Value>> {
    match v {
        Value::List(l) => Some(l.borrow().clone()),
        Value::Bytes(b) => Some(numbers_of(b)),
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
pub(crate) fn out_of_range(i: i64, len: usize, span: Span) -> Fail {
    fail(
        format!("Índice {} fuera de rango (longitud {})", i, len),
        span,
    )
}

/// A method taken as a value: it carries its `self`.
fn bound(proto: &Arc<Proto>, this: &Value) -> Value {
    Value::Action(Rc::new(Closure {
        proto: Arc::clone(proto),
        upvalues: Rc::from([]),
        this: Some(this.clone()),
    }))
}

pub(crate) fn get_index(this: &Value, index: &Value, index_span: Span, span: Span) -> Res<Value> {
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
            // Its methods too: `caja["abrir"]()` is `caja.abrir()`.
            let method = || s.def.method(key).map(|proto| bound(proto, this));
            s.get(key).or_else(method).ok_or_else(|| {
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

/// `x[i]`, if there is something. A missing key is usual in `mapa[clave] ?? 0`, so it does
/// not make an error just to discard it.
pub(crate) fn index_or_none(this: &Value, index: &Value) -> Option<Value> {
    let v = match (this, index) {
        (Value::Map(m), Value::Text(k)) => m.borrow().get_name(k)?.clone(),
        (Value::List(l), Value::Int(i)) => {
            l.borrow().get(usize::try_from(*i).ok()?)?.clone()
        }
        _ => get_index(this, index, Span::default(), Span::default()).ok()?,
    };
    (!matches!(v, Value::Void)).then_some(v)
}

pub(crate) fn set_index(this: &Value, index: &Value, v: Value, index_span: Span, span: Span) -> Res<()> {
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
            s.set(key, v);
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

pub(crate) fn set_field(this: &Value, name: &Text, v: Value, span: Span) -> Res<()> {
    match this {
        Value::Shape(s) => s.set(name, v),
        Value::Map(m) => {
            let old = m.borrow_mut().replace(name, v);
            drop(old);
        }
        other => {
            return Err(fail(
                format!(
                    "No se puede asignar el campo '{}' en '{}'",
                    name,
                    other.type_name()
                ),
                span,
            ))
        }
    }
    Ok(())
}

/// Adds to a list what `...v` contributes.
pub(crate) fn spread_into(out: &mut Vec<Value>, v: &Value, span: Span) -> Res<()> {
    match v {
        Value::List(l) => out.extend(l.borrow().iter().cloned()),
        Value::Text(s) => out.extend(s.chars().map(Value::text)),
        Value::Bytes(b) => out.extend(numbers_of(b)),
        other => {
            return Err(fail(
                format!("'...' aquí espera una lista, no '{}'", other.type_name()),
                span,
            ))
        }
    }
    Ok(())
}

/// Adds to a map what `...v` contributes.
pub(crate) fn spread_into_map(out: &mut ValueMap, v: &Value, span: Span) -> Res<()> {
    match v {
        Value::Map(m) => m.borrow().iter().for_each(|(k, v)| out.insert(k, v.clone())),
        Value::Shape(s) => s.view().iter().for_each(|(k, v)| out.insert(k, v.clone())),
        other => {
            return Err(fail(
                format!("'...' aquí espera un mapa, no '{}'", other.type_name()),
                span,
            ))
        }
    }
    Ok(())
}

/// The keys and values of `bucle clave, valor en`.
pub(crate) fn pairs(source: &Value, span: Span) -> Res<Vec<(Value, Value)>> {
    Ok(match source {
        Value::List(l) => (0..).map(Value::Int).zip(l.borrow().clone()).collect(),
        Value::Text(s) => (0..)
            .map(Value::Int)
            .zip(s.chars().map(Value::text))
            .collect(),
        Value::Bytes(b) => (0..).map(Value::Int).zip(numbers_of(b)).collect(),
        Value::Tensor(t) if t.axes() > 0 => (0..t.shape()[0])
            .map(|i| Ok((Value::Int(i as i64), tensor::at(t, i)?)))
            .collect::<Result<_, String>>()
            .map_err(|e| fail(e, span))?,
        Value::Map(_) | Value::Shape(_) => collections::keys_and_values(source)
            .map_err(|e| fail(e, span))?
            .into_iter()
            .map(|(k, v)| (Value::Text(k), v))
            .collect(),
        other => {
            return Err(fail(
                format!(
                    "'bucle clave, valor en' recorre mapas, listas y textos, no '{}'",
                    other.type_name()
                ),
                span,
            ))
        }
    })
}

/// What `fijo { a, b } = v` can name.
pub(crate) fn fields_to_open(v: &Value, span: Span) -> Res<ValueMap> {
    match v {
        Value::Map(m) => Ok(m.borrow().clone()),
        Value::Shape(s) => Ok(s.view().iter().map(|(k, v)| (k, v.clone())).collect()),
        other => Err(fail(
            format!(
                "No se puede desestructurar como mapa un valor de tipo '{}'",
                other.type_name()
            ),
            span,
        )),
    }
}

/// The list of `fijo [a, b] = v`, which needs an element for each name.
pub(crate) fn list_to_open(
    v: &Value,
    needed: usize,
    span: Span,
) -> Res<Rc<RefCell<Vec<Value>>>> {
    let v = &as_list(v.clone());
    let Value::List(list) = v else {
        return Err(fail(
            format!(
                "No se puede desestructurar como lista un valor de tipo '{}'",
                v.type_name()
            ),
            span,
        ));
    };
    let len = list.borrow().len();
    if len < needed {
        return Err(fail_with(
            format!("La lista tiene {} elemento(s) y se necesitan {}", len, needed),
            "Usa '...resto' para recibir los que haya",
            span,
        ));
    }
    Ok(Rc::clone(list))
}

/// Whether a number is in the range of a case.
pub(crate) fn within(v: &Value, from: &Value, to: &Value, with_end: bool) -> bool {
    matches!(v, Value::Int(_) | Value::Float(_))
        && compare(from, v).is_some_and(Ordering::is_le)
        && compare(v, to).is_some_and(|o| o.is_lt() || (with_end && o.is_eq()))
}

/// The option that a pattern names, which carries as many values as the pattern says.
pub(crate) fn variant_in_pattern(path: &Value, args: usize, span: Span) -> Res<Arc<VariantInfo>> {
    let info = match path {
        Value::Constructor(info) => Arc::clone(info),
        Value::Variant(v) => Arc::clone(&v.info),
        other => {
            return Err(fail(
                format!("Esto es '{}', no una opción", other.type_name()),
                span,
            ))
        }
    };
    if args != info.fields.len() {
        return Err(fail(
            format!(
                "La opción '{}.{}' lleva {} dato(s), no {}",
                info.set,
                info.name,
                info.fields.len(),
                args
            ),
            span,
        ));
    }
    Ok(info)
}

pub(crate) fn run_bridge(lang: &str, code: &Value, code_span: Span, span: Span) -> Res<Value> {
    match code {
        Value::Text(script) => crate::exec_bridge(lang, script, span).map_err(Box::new),
        _ => Err(fail("El código para 'puente' debe ser 'text'", code_span)),
    }
}

#[cold]
pub(crate) fn undefined(name: &str, span: Span) -> Fail {
    fail(format!("Variable no definida '{}'", name), span)
}

#[cold]
pub(crate) fn not_yet(span: Span) -> Fail {
    fail("Esta variable se usa antes de su declaración", span)
}

#[cold]
pub(crate) fn too_deep(span: Span) -> Fail {
    fail_with(
        "Recursión demasiado profunda",
        "Revisa que la acción recursiva tenga un caso que la detenga",
        span,
    )
}

#[cold]
fn not_callable(v: &Value, span: Span) -> Fail {
    fail(
        format!("No se puede invocar un valor de tipo '{}'", v.type_name()),
        span,
    )
}

#[cold]
fn not_iterable(v: &Value, span: Span) -> Fail {
    fail(format!("No se puede iterar sobre '{}'", v.type_name()), span)
}

#[cold]
pub(crate) fn not_a_condition(v: &Value, place: &str, span: Span) -> Fail {
    fail(
        format!(
            "La condición de '{}' debe ser 'bool', se obtuvo '{}'",
            place,
            v.type_name()
        ),
        span,
    )
}

#[cold]
pub(crate) fn not_logical(op: &str, span: Span) -> Fail {
    fail(format!("El operador '{}' requiere booleanos", op), span)
}

#[cold]
pub(crate) fn not_a_count(v: &Value, span: Span) -> Fail {
    fail(
        format!("'bucle N' requiere un 'int', no '{}'", v.type_name()),
        span,
    )
}

#[cold]
pub(crate) fn no_case(v: &Value, span: Span) -> Fail {
    fail_with(
        format!("Ningún caso de 'segun' coincide con '{}'", v),
        "Agrega un caso '_' para el resto de los valores",
        span,
    )
}
