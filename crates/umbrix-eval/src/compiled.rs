//! What the programs made by `umbrix build` use to run. Their actions are Rust functions
//! instead of `ir`, but values, natives and errors are the ones of the interpreter, so both
//! ways of running a program mean the same.
//!
//! The translation is in `crates/umbrix-cli/src/native`. It only gives a variable a type of
//! its own when nothing else can reach it, so `Typed::of` never meets another type.

pub use crate::exec::{Fail, Res};
pub use crate::ir::Compiled;
pub use crate::text::{Text, Writer};
pub use crate::value::{compare_int_float, CellRef, Closure, ShapeInstance, Value};
pub use crate::value_map::ValueMap;
pub use std::cell::RefCell;
pub use std::rc::Rc;
pub use std::sync::Arc;
pub use umbrix_ast::{BinaryOp as Op, Span};

use crate::builtins::Numbers;
use crate::exec::{self, fail, fail_with, float_op, free_unreachable, int_failure, int_op};
use crate::ir::{Parts, Proto, VariantInfo};
use crate::modules::Project;
use crate::native::Native;
use crate::resolve::{self, CompiledNames};
use crate::value::{ShapeDef, VariantValue};
use crate::{stdlib, Global, Interpreter};
use std::sync::OnceLock;
use umbrix_ast::visit::prune_unused_acts;

pub type Rt = Interpreter;
pub type List = Rc<RefCell<Vec<Value>>>;
pub type Map = Rc<RefCell<ValueMap>>;
pub type Shape = Rc<ShapeInstance>;
pub type Outer = Rc<[CellRef]>;

/// A whole compiled program.
pub struct Program {
    pub files: &'static [(&'static str, &'static str)],
    pub modules: &'static [u32],
    pub imports: &'static [(u32, &'static str, u32)],
    /// The code of each action, by its number. The first one is the program itself.
    pub code: &'static [Compiled],
    /// The texts written in it.
    pub texts: &'static [&'static str],
    /// How many actions, shapes and options it had when it was translated.
    pub parts: [usize; 3],
}

/// A global of the runtime.
pub enum NativeGlobal {
    Function(Native),
    Module(String),
}

/// The globals of the runtime, which always have the first numbers.
pub fn native_globals() -> Vec<NativeGlobal> {
    let global = |(name, value): (&str, Value)| match value {
        Value::Builtin(native) => NativeGlobal::Function(native),
        _ => NativeGlobal::Module(name.to_string()),
    };
    stdlib::natives().into_iter().map(global).collect()
}

/// A program as compiled code sees it: every variable in a slot of its own.
pub fn resolve_to_compile(program: &umbrix_ast::Program) -> (Arc<Proto>, Parts) {
    let mut rt = Interpreter::new();
    rt.names.compiled = Some(CompiledNames::default());
    let main = resolve::resolve(program, &mut rt.names);
    (main, rt.names.compiled.take().expect("set above").parts)
}

/// The things that compiled code names with a number.
#[derive(Debug)]
pub struct Constants {
    pub(crate) parts: Parts,
    pub(crate) texts: Vec<Text>,
}

static CONSTANTS: OnceLock<Constants> = OnceLock::new();

/// Runs a compiled program until its end and returns its exit code.
pub fn start(program: &'static Program) -> i32 {
    crate::with_large_stack(|| {
        stdlib::set_program_args(std::env::args().skip(1).collect());
        let project = Project::unpack(program.files, program.modules, program.imports);
        let mut rt = Interpreter::new();
        rt.sources = project.sources.clone();
        rt.is_linked = true;
        rt.names.compiled = Some(CompiledNames {
            parts: Parts::default(),
            code: program.code,
        });
        let flat = prune_unused_acts(&project.flatten());
        let main = resolve::resolve(&flat, &mut rt.names);
        let parts = rt.names.compiled.take().expect("set above").parts;
        let sizes = [parts.protos.len(), parts.shapes.len(), parts.variants.len()];
        assert_eq!(sizes, program.parts, "el programa no es el que se compiló");
        let texts = program.texts.iter().map(|t| rt.names.text(t)).collect();
        let constants = CONSTANTS.get_or_init(|| Constants { parts, texts });
        rt.constants = Some(constants);
        rt.stack_base = exec::stack_position();
        rt.sync_globals();
        let code = main.compiled.expect("every action has its code");
        let result = code(&mut rt, 0, None, &Span::default());
        rt.finish_tasks();
        let failed = result.inspect_err(|e| eprint!("{}", rt.format_error(e)));
        rt.finish();
        i32::from(failed.is_err())
    })
}

/// A type with a representation of its own.
pub trait Typed: Sized {
    fn of(v: &Value) -> Self;
    fn take(v: Value) -> Self {
        Self::of(&v)
    }
    fn value(self) -> Value;
}

#[cold]
#[inline(never)]
fn wrong_type(v: &Value) -> ! {
    panic!("error interno de 'umbrix build': llegó un '{}'", v.type_name())
}

macro_rules! typed {
    ($($rust:ty = $variant:ident ($v:ident => $read:expr);)*) => { $(
        impl Typed for $rust {
            #[inline(always)]
            fn of(v: &Value) -> Self {
                match v {
                    Value::$variant($v) => $read,
                    other => wrong_type(other),
                }
            }
            #[inline(always)]
            fn take(v: Value) -> Self {
                match v {
                    Value::$variant(v) => v,
                    other => wrong_type(&other),
                }
            }
            #[inline(always)]
            fn value(self) -> Value {
                Value::$variant(self)
            }
        }
    )* };
}

typed! {
    i64 = Int(v => *v);
    f64 = Float(v => *v);
    bool = Bool(v => *v);
    Text = Text(v => v.clone());
    List = List(v => Rc::clone(v));
    Map = Map(v => Rc::clone(v));
    Shape = Shape(v => Rc::clone(v));
}

impl Typed for Value {
    #[inline(always)]
    fn of(v: &Value) -> Self {
        v.clone()
    }
    #[inline(always)]
    fn take(v: Value) -> Self {
        v
    }
    #[inline(always)]
    fn value(self) -> Value {
        self
    }
}

impl Typed for () {
    #[inline(always)]
    fn of(_: &Value) -> Self {}
    #[inline(always)]
    fn value(self) -> Value {
        Value::Void
    }
}

// ---------- Errors ----------

/// Notes that an error leaves an action called at `at`.
#[cold]
#[inline(never)]
pub fn left(rt: &Rt, mut e: Fail, action: usize, at: &Span) -> Fail {
    e.leave(&rt.proto(action).name, *at);
    e
}

#[cold]
#[inline(never)]
pub fn int_error(op: Op, a: i64, b: i64, at: &Span) -> Fail {
    int_failure(op, a, b, *at).expect_err("only asked about operations that fail")
}

#[cold]
#[inline(never)]
pub fn error(message: &str, at: &Span) -> Fail {
    fail(message, *at)
}

/// A part of the program that nothing can reach.
#[cold]
#[inline(never)]
pub fn never() -> ! {
    panic!("error interno de 'umbrix build': se llegó a un lugar imposible")
}

/// A call starts: fails if there is no room for it.
#[inline(always)]
pub fn enter(rt: &Rt, at: &Span) -> Res<()> {
    if rt.stack_base.abs_diff(exec::stack_position()) > rt.stack_budget {
        return Err(exec::too_deep(*at));
    }
    Ok(())
}

// ---------- Numbers ----------

macro_rules! int_operation {
    ($($name:ident $checked:ident $op:ident;)*) => { $(
        #[inline(always)]
        pub fn $name(a: i64, b: i64, at: &Span) -> Res<i64> {
            match a.$checked(b) {
                Some(v) => Ok(v),
                None => Err(int_error(Op::$op, a, b, at)),
            }
        }
    )* };
}

int_operation! {
    int_add checked_add Add;
    int_sub checked_sub Sub;
    int_mul checked_mul Mul;
    int_div checked_div Div;
}

#[inline(always)]
pub fn int_mod(a: i64, b: i64, at: &Span) -> Res<i64> {
    match b {
        0 => Err(int_error(Op::Mod, a, b, at)),
        -1 => Ok(0),
        _ => Ok(a % b),
    }
}

#[inline(always)]
pub fn int_neg(a: i64, at: &Span) -> Res<i64> {
    match a.checked_neg() {
        Some(v) => Ok(v),
        None => Err(exec::too_big(format!("-({})", a), *at)),
    }
}

#[inline(always)]
pub fn float_div(a: f64, b: f64, at: &Span) -> Res<f64> {
    if b == 0.0 {
        return Err(error("División por cero", at));
    }
    Ok(a / b)
}

#[inline(always)]
pub fn float_mod(a: f64, b: f64, at: &Span) -> Res<f64> {
    if b == 0.0 {
        return Err(error("Módulo por cero", at));
    }
    Ok(a % b)
}

#[inline]
pub fn float_to_int(v: f64, at: &Span) -> Res<i64> {
    crate::basics::float_to_int(v).map_err(|e| fail(e, *at))
}

/// Numbers of `a..b paso c`, when the step is not written as a number.
#[inline]
pub fn numbers(a: i64, b: i64, step: i64, with_end: bool, at: &Span) -> Res<Numbers> {
    Numbers::of(a, b, step, with_end).map_err(|e| fail(e, *at))
}

#[cold]
pub fn numbers_of(args: &[Value], at: &Span) -> Res<Numbers> {
    Numbers::new(args).map_err(|e| fail(e, *at))
}

// ---------- Texts ----------

#[inline]
pub fn concat(a: &Text, b: &Text) -> Text {
    Text::joined(a, b)
}

pub fn write_float(out: &mut Writer, v: f64) {
    use std::fmt::Write;
    // Writing in memory cannot fail.
    let _ = write!(out, "{}", v);
}

pub fn text_of_int(v: i64) -> Text {
    let mut out = Writer::new();
    out.push_int(v);
    out.finish()
}

#[inline]
pub fn char_at(s: &Text, i: i64, at: &Span) -> Res<Text> {
    let found = usize::try_from(i).ok().and_then(|i| s.char_at(i));
    found.ok_or_else(|| exec::out_of_range(i, s.char_count(), *at))
}

#[inline]
pub fn char_code(s: &Text, at: &Span) -> Res<i64> {
    let first = s.chars().next().map(|c| c as i64);
    first.ok_or_else(|| error("codigo() necesita un texto con al menos una letra", at))
}

pub fn from_code(n: i64, at: &Span) -> Res<Text> {
    let c = u32::try_from(n).ok().and_then(char::from_u32);
    c.map(Text::from)
        .ok_or_else(|| fail(format!("{} no es el código de una letra", n), *at))
}

/// `cortar(texto, inicio, fin)`
#[inline]
pub fn slice_text(s: &Text, start: i64, end: Option<i64>) -> Text {
    let len = s.char_count();
    let from = crate::collections::boundary(start, len);
    let to = end.map_or(len, |e| crate::collections::boundary(e, len));
    s.slice(from, to.max(from))
}

#[inline]
pub fn chars(s: &Text) -> std::vec::IntoIter<Text> {
    s.chars().map(Text::from).collect::<Vec<_>>().into_iter()
}

// ---------- Lists and maps ----------

#[inline(always)]
pub fn new_list(items: Vec<Value>) -> List {
    Rc::new(RefCell::new(items))
}

#[inline(always)]
pub fn new_map(map: ValueMap) -> Map {
    Rc::new(RefCell::new(map))
}

#[inline(always)]
pub fn list_at<T: Typed>(list: &List, i: i64, at: &Span) -> Res<T> {
    let items = list.borrow();
    match items.get(i as usize) {
        Some(v) if i >= 0 => Ok(T::of(v)),
        _ => Err(exec::out_of_range(i, items.len(), *at)),
    }
}

#[inline(always)]
pub fn list_set(list: &List, i: i64, v: Value, at: &Span) -> Res<()> {
    let mut items = list.borrow_mut();
    let len = items.len();
    match items.get_mut(i as usize) {
        Some(slot) if i >= 0 => {
            let old = std::mem::replace(slot, v);
            // What it held may be the last use of something big.
            drop(items);
            drop(old);
            Ok(())
        }
        _ => Err(exec::out_of_range(i, len, *at)),
    }
}

#[inline]
pub fn map_at<T: Typed>(map: &Map, key: &Text, at: &Span) -> Res<T> {
    match map.borrow().get_name(key) {
        Some(v) => Ok(T::of(v)),
        None => Err(no_key(key, at)),
    }
}

#[cold]
#[inline(never)]
fn no_key(key: &Text, at: &Span) -> Fail {
    fail(format!("Clave '{}' no encontrada en el mapa", key), *at)
}

#[inline]
pub fn map_set(map: &Map, key: &Text, v: Value) {
    let old = map.borrow_mut().replace(key, v);
    drop(old);
}

/// What a map has for a key, unless it has nothing or `nulo`.
#[inline]
pub fn map_find(map: &Map, key: &Text) -> Option<Value> {
    match map.borrow().get_name(key) {
        None | Some(Value::Void) => None,
        Some(v) => Some(v.clone()),
    }
}

/// `x[i] ?? respaldo`: the value, if there is one.
pub fn index_or_none(this: &Value, index: &Value) -> Option<Value> {
    exec::index_or_none(this, index)
}

#[inline]
pub fn index(this: &Value, index: &Value, index_at: &Span, at: &Span) -> Res<Value> {
    if let (Value::List(l), Value::Int(i)) = (this, index) {
        return list_at(l, *i, at);
    }
    exec::get_index(this, index, *index_at, *at)
}

#[inline]
pub fn set_index(this: &Value, index: &Value, v: Value, index_at: &Span, at: &Span) -> Res<()> {
    exec::set_index(this, index, v, *index_at, *at)
}

/// Whether the action of `filter` accepted a value.
pub fn is_in_filter(given: &Value, at: &Span) -> Res<bool> {
    match given {
        Value::Bool(b) => Ok(*b),
        other => Err(crate::builtins::not_a_filter(other, *at)),
    }
}

/// Adds what `...x` contributes to a list.
pub fn spread(out: &mut Vec<Value>, v: &Value, at: &Span) -> Res<()> {
    exec::spread_into(out, v, *at)
}

/// Adds what `...x` contributes to a map.
pub fn spread_map(out: &mut ValueMap, v: &Value, at: &Span) -> Res<()> {
    exec::spread_into_map(out, v, *at)
}

// ---------- Any value ----------

/// Any operation. The usual ones on two numbers of the same type are solved here.
#[inline(always)]
pub fn operate(rt: &mut Rt, op: Op, a: &Value, b: &Value, at: &Span) -> Res<Value> {
    let quick = match (a, b) {
        (Value::Int(x), Value::Int(y)) => int_op(op, *x, *y),
        (Value::Float(x), Value::Float(y)) => float_op(op, *x, *y),
        _ => None,
    };
    match quick {
        Some(v) => Ok(v),
        None => operate_slow(rt, op, a, b, at),
    }
}

#[inline(never)]
fn operate_slow(rt: &mut Rt, op: Op, a: &Value, b: &Value, at: &Span) -> Res<Value> {
    rt.binary(op, a.clone(), b.clone(), *at)
}

/// `x += e` for any value.
#[inline]
pub fn add_to(rt: &mut Rt, x: &mut Value, more: &Value, at: &Span) -> Res<()> {
    if !exec::add_in_place(x, more) {
        *x = rt.binary(Op::Add, x.clone(), more.clone(), *at)?;
    }
    Ok(())
}

pub fn negate(rt: &mut Rt, v: Value, at: &Span) -> Res<Value> {
    rt.negate(v, *at)
}

pub fn not(v: &Value, at: &Span) -> Res<bool> {
    match v {
        Value::Bool(b) => Ok(!b),
        other => Err(exec::bad_unary(other, *at)),
    }
}

/// The value of a condition of `si`, `bucle mientras` or `segun`.
#[inline(always)]
pub fn truth(v: &Value, place: &str, at: &Span) -> Res<bool> {
    match v {
        Value::Bool(b) => Ok(*b),
        other => Err(exec::not_a_condition(other, place, *at)),
    }
}

/// A side of `&&` or `||`.
#[inline(always)]
pub fn logical(v: &Value, op: &str, at: &Span) -> Res<bool> {
    match v {
        Value::Bool(b) => Ok(*b),
        _ => Err(exec::not_logical(op, *at)),
    }
}

pub fn times(v: &Value, at: &Span) -> Res<i64> {
    match v {
        Value::Int(n) => Ok(*n),
        other => Err(exec::not_a_count(other, *at)),
    }
}

/// The equality of `==`, also of shapes with their own.
#[inline]
pub fn same(rt: &mut Rt, a: &Value, b: &Value, at: &Span) -> Res<bool> {
    rt.same(a, b, *at)
}

/// Whether a number is in a range of `segun`.
pub fn within(v: &Value, from: &Value, to: &Value, with_end: bool) -> bool {
    exec::within(v, from, to, with_end)
}

/// Adds the text of a value to another one.
#[inline]
pub fn write_value(rt: &mut Rt, out: &mut Writer, v: &Value, at: &Span) -> Res<()> {
    rt.write_value(out, v, *at)
}

pub fn text_of(rt: &mut Rt, v: &Value, at: &Span) -> Res<Text> {
    match v {
        Value::Text(s) => Ok(s.clone()),
        _ => rt.show(v, *at).map(Text::from),
    }
}

pub fn say(rt: &mut Rt, v: &Value, at: &Span) -> Res<()> {
    match v {
        Value::Text(s) => rt.emit_line(s),
        _ => {
            let text = rt.show(v, *at)?;
            rt.emit_line(&text);
        }
    }
    Ok(())
}

pub fn say_int(rt: &mut Rt, v: i64) {
    rt.emit_line(&text_of_int(v));
}

#[cold]
pub fn no_case(v: &Value, at: &Span) -> Fail {
    exec::no_case(v, *at)
}

// ---------- Shapes and options ----------

/// A field by its place, of a shape that always has its declared fields.
#[inline(always)]
pub fn field_at<T: Typed>(shape: &Shape, i: usize) -> T {
    shape.with_value(i, T::of)
}

#[inline(always)]
pub fn set_field_at(shape: &Shape, i: usize, v: Value) {
    drop(shape.replace_value(i, v));
}

#[inline]
pub fn set_field(this: &Value, name: &Text, v: Value, at: &Span) -> Res<()> {
    exec::set_field(this, name, v, *at)
}

/// `x?.campo`
pub fn optional_field(rt: &mut Rt, this: &Value, name: &Text, at: &Span) -> Res<Value> {
    rt.optional_field(this, name, *at)
}

/// Which declaration a shape comes from.
#[inline(always)]
pub fn shape_id(shape: &Shape) -> u32 {
    shape.def.code.as_ref().map_or(u32::MAX, |c| c.id)
}

/// Whether a value is a certain option, with any data.
#[inline(always)]
pub fn is_variant(rt: &Rt, v: &Value, variant: usize) -> bool {
    matches!(v, Value::Variant(x) if x.is(rt.variant(variant)))
}

/// A piece of the data of an option.
#[inline(always)]
pub fn data_of<T: Typed>(v: &Value, i: usize) -> T {
    match v {
        Value::Variant(x) => T::of(&x.values[i]),
        other => wrong_type(other),
    }
}

/// The options that a pattern refers to with a value found while running.
pub fn variant_in_pattern(v: &Value, args: usize, at: &Span) -> Res<Arc<VariantInfo>> {
    exec::variant_in_pattern(v, args, *at)
}

pub fn matches_variant(v: &Value, info: &VariantInfo) -> bool {
    matches!(v, Value::Variant(x) if x.is(info))
}

/// Whether a value is the one of a case, where `Figura.Circulo` alone takes any circle.
pub fn fits(rt: &mut Rt, v: &Value, expected: &Value, at: &Span) -> Res<bool> {
    match (expected, v) {
        (Value::Constructor(info), Value::Variant(v)) => Ok(v.is(info)),
        _ => rt.same(v, expected, *at),
    }
}

/// The items of a list with the length that a pattern asks for.
pub fn items_for(v: &Value, needed: usize, open: bool) -> Option<Vec<Value>> {
    let items = exec::listed(v)?;
    let is_right = if open {
        items.len() >= needed
    } else {
        items.len() == needed
    };
    is_right.then_some(items)
}

/// The value that a pattern `{ clave: ... }` looks at.
pub fn entry(v: &Value, key: &Text) -> Option<Value> {
    match v {
        Value::Map(m) => m.borrow().get_name(key).cloned(),
        Value::Shape(s) => s.get(key),
        _ => None,
    }
}

pub fn has_entries(v: &Value) -> bool {
    matches!(v, Value::Map(_) | Value::Shape(_))
}

// ---------- Variables shared with inner actions ----------

/// The variables of an action that others inside it use.
pub struct Cells<const N: usize>([Option<CellRef>; N]);

impl<const N: usize> Cells<N> {
    #[inline]
    pub fn new() -> Self {
        Self([const { None }; N])
    }

    /// A block starts: its variables are new.
    #[inline]
    pub fn renew(&mut self, from: usize, to: usize) {
        free_unreachable(&self.0[from..to]);
        for cell in &mut self.0[from..to] {
            *cell = Some(Rc::default());
        }
    }

    #[inline(always)]
    pub fn at(&self, i: usize) -> &CellRef {
        self.0[i].as_ref().expect("blocks renew their cells when they start")
    }
}

impl<const N: usize> Default for Cells<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Drop for Cells<N> {
    fn drop(&mut self) {
        free_unreachable(&self.0);
    }
}

#[inline(always)]
pub fn read_cell<T: Typed>(cell: &CellRef, at: &Span) -> Res<T> {
    match &*cell.borrow() {
        Some(v) => Ok(T::of(v)),
        None => Err(exec::not_yet(*at)),
    }
}

/// The value of a variable, if it already has one.
pub fn maybe_cell<T: Typed>(cell: &CellRef) -> Option<T> {
    cell.borrow().as_ref().map(T::of)
}

#[inline(always)]
pub fn set_cell(cell: &CellRef, v: Value) {
    let old = cell.borrow_mut().replace(v);
    drop(old);
}

// ---------- Calls ----------

/// What `objeto.nombre(...)` calls, found before working out its arguments.
pub enum Member {
    Method(Arc<Proto>),
    /// A function of the module `tensor`, for `x.suma()`.
    Tensor(Native),
    Value(Value),
}

/// The only action that a value can be, to call it directly.
#[inline(always)]
pub fn closure(v: &Value) -> &Rc<Closure> {
    match v {
        Value::Action(c) => c,
        other => wrong_type(other),
    }
}

/// Leaves the arguments on the stack for a call with `invoke`.
#[inline(always)]
fn call_with<const N: usize>(rt: &mut Rt, f: &Value, args: [Value; N], at: &Span) -> Res<Value> {
    rt.stack.extend(args);
    rt.invoke(f, N, at)
}

#[inline]
pub fn call<const N: usize>(rt: &mut Rt, f: &Value, args: [Value; N], at: &Span) -> Res<Value> {
    call_with(rt, f, args, at)
}

pub fn call_many(rt: &mut Rt, f: &Value, args: Vec<Value>, at: &Span) -> Res<Value> {
    rt.invoke_value(f, args, *at)
}

pub fn native<const N: usize>(rt: &mut Rt, id: usize, args: [Value; N], at: &Span) -> Res<Value> {
    call_with(rt, &Value::Builtin(Native::at(id)), args, at)
}

pub fn member(rt: &mut Rt, this: &Value, name: &Text, at: &Span) -> Res<Member> {
    if let Value::Shape(s) = this {
        if let Some(i) = s.method_place(name) {
            return Ok(Member::Method(Arc::clone(&s.def.methods[i].1)));
        }
    }
    if let (Value::Tensor(_), Some(native)) = (this, Native::of_tensors(name)) {
        return Ok(Member::Tensor(native));
    }
    rt.field(this, name, *at).map(Member::Value)
}

pub fn call_member<const N: usize>(
    rt: &mut Rt,
    member: Member,
    this: Value,
    args: [Value; N],
    at: &Span,
) -> Res<Value> {
    match member {
        Member::Value(f) => call_with(rt, &f, args, at),
        Member::Tensor(native) => {
            rt.stack.push(this);
            rt.stack.extend(args);
            rt.call_native(native, N + 1, at)
        }
        Member::Method(method) => {
            rt.stack.push(this);
            rt.stack.extend(args);
            rt.call_proto(&method, N + 1, None, at)
        }
    }
}

/// A call with `...lista` or `nombre: valor` among its arguments.
pub use crate::exec::MixedCall;

/// The arguments that a compiled action takes from the stack.
pub struct Args<'a> {
    base: usize,
    count: usize,
    given: Option<&'a [bool]>,
}

impl<'a> Args<'a> {
    #[inline(always)]
    pub fn new(rt: &Rt, count: usize, given: Option<&'a [bool]>) -> Self {
        Self {
            base: rt.stack.len() - count,
            count,
            given,
        }
    }

    #[inline(always)]
    pub fn take(&self, rt: &mut Rt, i: usize) -> Value {
        std::mem::replace(&mut rt.stack[self.base + i], Value::Void)
    }

    /// Nothing if the call leaves it to its default value.
    #[inline(always)]
    pub fn maybe(&self, rt: &mut Rt, i: usize) -> Option<Value> {
        let is_there = self.given.map_or(i < self.count, |g| g[i]);
        is_there.then(|| self.take(rt, i))
    }
}

impl Interpreter {
    fn constants(&self) -> &'static Constants {
        self.constants.expect("only compiled programs use this")
    }

    fn proto(&self, id: usize) -> &'static Arc<Proto> {
        let proto = self.constants().parts.protos[id].as_ref();
        proto.expect("every action was kept")
    }

    /// A text written in the program.
    #[inline(always)]
    pub fn t(&self, i: usize) -> &'static Text {
        &self.constants().texts[i]
    }

    #[inline(always)]
    fn variant(&self, i: usize) -> &'static Arc<VariantInfo> {
        &self.constants().parts.variants[i]
    }

    /// An option without data, or the action that makes one with them.
    pub fn option(&self, i: usize) -> Value {
        let info = self.variant(i);
        if !info.fields.is_empty() {
            return Value::Constructor(Arc::clone(info));
        }
        Value::Variant(Rc::new(VariantValue {
            info: Arc::clone(info),
            values: Vec::new(),
        }))
    }

    /// An option with all its data.
    pub fn option_with(&self, i: usize, values: Vec<Value>) -> Value {
        Value::Variant(Rc::new(VariantValue {
            info: Arc::clone(self.variant(i)),
            values,
        }))
    }

    /// The outer variables of the action that is running.
    #[inline(always)]
    pub fn outer(&self) -> Outer {
        Rc::clone(&self.upvalues)
    }

    pub fn close(&self, proto: usize, cells: Outer) -> Value {
        Value::Action(Rc::new(Closure {
            proto: Arc::clone(self.proto(proto)),
            upvalues: cells,
            this: None,
        }))
    }

    #[inline(always)]
    pub fn global<T: Typed>(&self, i: usize, at: &Span) -> Res<T> {
        match &self.globals[i].value {
            Some(v) => Ok(T::of(v)),
            None => Err(exec::undefined(&self.globals[i].name, *at)),
        }
    }

    pub fn set_global(&mut self, i: usize, value: Value, mutable: bool) {
        let global: &mut Global = &mut self.globals[i];
        global.mutable = mutable;
        let old = global.value.replace(value);
        drop(old);
    }

    /// Fails unless the global exists and can change.
    #[inline(always)]
    pub fn can_change(&self, i: usize, at: &Span) -> Res<()> {
        self.check_global(i as u32, *at)
    }

    /// `x += e` on a global already checked.
    pub fn add_to_global(&mut self, i: usize, more: &Value, at: &Span) -> Res<()> {
        self.add_global(i, more, *at)
    }

    /// Declares the shape number `i` with what its contracts give it.
    pub fn shape_starts(&mut self, i: usize, at: &Span) -> Res<()> {
        self.declare_shape(&self.constants().parts.shapes[i], *at)
    }

    pub fn contract_starts(&mut self, i: usize) {
        let (id, methods) = &self.constants().parts.contracts[i];
        self.declare_contract(*id, methods);
    }

    /// A map with the options of a declaration, from the variant `from` to before `to`.
    pub fn options_map(&self, from: usize, to: usize) -> Map {
        let members = (from..to).map(|i| (&self.variant(i).name, self.option(i)));
        new_map(members.collect())
    }

    /// A shape with all its declared fields, in order.
    #[inline(always)]
    pub fn new_regular(&self, id: usize, values: Vec<Value>) -> Shape {
        match self.shapes.get(id) {
            Some(Some(def)) => Rc::new(ShapeInstance::new(Arc::clone(def), values)),
            _ => unreachable!("its declaration comes first"),
        }
    }

    /// A shape with any fields.
    pub fn new_irregular(&self, id: usize, fields: Vec<(Text, Value)>) -> Shape {
        let def = self.shape_def(id);
        Rc::new(ShapeInstance::with_fields(def, fields))
    }

    pub(crate) fn shape_def(&self, id: usize) -> Arc<ShapeDef> {
        match self.shapes.get(id).and_then(Clone::clone) {
            Some(def) => def,
            // Not declared: it still works as a named map.
            None => {
                let name = self.names.shapes.names()[id].clone();
                Arc::new(ShapeDef::new(name, None, Vec::new()))
            }
        }
    }

    pub fn read_field(&mut self, this: &Value, name: &Text, at: &Span) -> Res<Value> {
        if let Value::Map(m) = this {
            if let Some(v) = m.borrow().get_name(name) {
                return Ok(v.clone());
            }
        }
        self.field(this, name, *at)
    }

    /// Error of a call with too many or too few arguments.
    #[cold]
    pub fn wrong_count(&self, proto: usize, given: usize, at: &Span) -> Fail {
        exec::wrong_count(self.proto(proto), given, *at)
    }

    pub fn spawn(&mut self, code: Value, at: &Span) -> Res<()> {
        self.start_task(code, *at, true).map(drop)
    }

    pub fn spawn_value(&mut self, code: Value, at: &Span) -> Res<Value> {
        self.start_task(code, *at, false).map(Value::Task)
    }

    pub fn bridge(&mut self, lang: &str, code: &Value, code_at: &Span, at: &Span) -> Res<Value> {
        exec::run_bridge(lang, code, *code_at, *at)
    }

    /// What `bucle x en` goes through, except numbers and channels.
    pub fn walk(&mut self, source: &Value, at: &Span) -> Res<exec::Walk> {
        self.start_walk(source, *at)
    }

    pub fn walk_pairs(&mut self, source: &Value, at: &Span) -> Res<Vec<(Value, Value)>> {
        exec::pairs(source, *at)
    }
}

/// The rest of `fijo { a, ...otros } = x`, and the values it names.
pub fn open_map(v: &Value, at: &Span) -> Res<ValueMap> {
    exec::fields_to_open(v, *at)
}

pub fn rest_of(fields: &ValueMap, names: &[&Text]) -> Map {
    let others = fields.iter().filter(|(k, _)| !names.contains(k));
    new_map(others.map(|(k, v)| (k, v.clone())).collect())
}

/// The elements of `fijo [a, b] = lista`, which must have at least `needed`.
pub fn open_list(v: &Value, needed: usize, at: &Span) -> Res<List> {
    exec::list_to_open(v, needed, *at)
}

pub fn list_get<T: Typed>(list: &List, i: usize) -> T {
    T::of(&list.borrow()[i])
}

pub fn list_from(list: &List, start: usize) -> List {
    new_list(list.borrow().iter().skip(start).cloned().collect())
}

#[cold]
pub fn hinted(message: &str, hint: &str, at: &Span) -> Fail {
    fail_with(message, hint, *at)
}
