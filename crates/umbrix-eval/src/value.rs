use crate::channel::Channel;
use crate::ir::{Proto, VariantInfo};
use crate::native::Native;
use crate::task::Task;
use crate::tensor::Tensor;
use crate::text::Text;
use crate::value_map::ValueMap;
use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

/// A variable shared between actions. Empty until its declaration runs.
pub type CellRef = Rc<RefCell<Option<Value>>>;

/// An action together with the outer variables it uses.
#[derive(Debug)]
pub struct Closure {
    pub proto: Arc<Proto>,
    pub upvalues: Rc<[CellRef]>,
    /// The `self` of a method taken as a value: `fijo f = cuenta.depositar`.
    pub this: Option<Value>,
}

/// A declared shape, with its own methods and the ones from its contracts.
#[derive(Debug)]
pub struct ShapeDef {
    pub name: Text,
    pub code: Option<Arc<crate::ir::ShapeCode>>,
    pub methods: Vec<(Text, Arc<Proto>)>,
}

impl ShapeDef {
    /// Whether both come from the same declaration. Undeclared ones only have a name.
    fn is(&self, other: &Self) -> bool {
        match (&self.code, &other.code) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => self.name == other.name,
            _ => false,
        }
    }

    pub fn method(&self, name: &Text) -> Option<&Arc<Proto>> {
        self.methods
            .iter()
            .find(|(n, _)| n.same(name))
            .or_else(|| self.methods.iter().find(|(n, _)| n == name))
            .map(|(_, p)| p)
    }

    /// Finds a method by either of its names, in Spanish or in the short form.
    pub fn method_named(&self, names: [&str; 2]) -> Option<&Arc<Proto>> {
        self.methods
            .iter()
            .find(|(n, _)| names.contains(&n.as_str()))
            .map(|(_, p)| p)
    }
}

#[derive(Debug)]
pub struct ShapeInstance {
    pub def: Arc<ShapeDef>,
    pub fields: RefCell<ValueMap>,
}

#[derive(Debug, Clone)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(Text),
    /// Binary data, shared like a list.
    Bytes(Rc<RefCell<Vec<u8>>>),
    List(Rc<RefCell<Vec<Value>>>),
    Map(Rc<RefCell<ValueMap>>),
    Shape(Rc<ShapeInstance>),
    Action(Rc<Closure>),
    Builtin(Native),
    /// One of the values of `opciones Estado { ... }`.
    Variant(Rc<VariantValue>),
    /// `Figura.Circulo` before giving it its data.
    Constructor(Arc<VariantInfo>),
    /// Background work started by `paralelo { ... }` used as a value.
    Task(Arc<Task>),
    /// Carries values between tasks.
    Channel(Arc<Channel>),
    /// Many numbers in a grid. It never changes, so tasks may share it.
    Tensor(Arc<Tensor>),
    /// `nulo`, also the result of actions that give nothing.
    Void,
}

#[derive(Debug)]
pub struct VariantValue {
    pub info: Arc<VariantInfo>,
    pub values: Vec<Value>,
}

impl VariantValue {
    /// Compares the declaration and not the name, which another file may also use.
    pub fn is(&self, info: &VariantInfo) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.info), info)
    }

    pub fn get(&self, field: &str) -> Option<&Value> {
        let i = self.info.fields.iter().position(|f| &*f.name == field)?;
        self.values.get(i)
    }
}

impl Value {
    pub fn text(s: impl Into<Text>) -> Self {
        Self::Text(s.into())
    }

    pub fn list(items: Vec<Value>) -> Self {
        Self::List(Rc::new(RefCell::new(items)))
    }

    pub fn map(map: ValueMap) -> Self {
        Self::Map(Rc::new(RefCell::new(map)))
    }

    pub fn type_name(&self) -> String {
        match self {
            Value::Int(_) => "int".into(),
            Value::Float(_) => "float".into(),
            Value::Bool(_) => "bool".into(),
            Value::Text(_) => "text".into(),
            Value::Bytes(_) => "bytes".into(),
            Value::List(_) => "list".into(),
            Value::Map(_) => "map".into(),
            Value::Shape(s) => s.def.name.to_string(),
            Value::Action(_) | Value::Builtin(_) | Value::Constructor(_) => "act".into(),
            Value::Variant(v) => v.info.set.to_string(),
            Value::Task(_) => "tarea".into(),
            Value::Channel(_) => "canal".into(),
            Value::Tensor(_) => "tensor".into(),
            Value::Void => "void".into(),
        }
    }

    /// Plain equality, without asking the shapes that have their own.
    pub fn equals(&self, other: &Value) -> bool {
        let plain = &mut |_: &Value, _: &Value| Ok::<_, std::convert::Infallible>(None);
        match self.equals_with(other, plain) {
            Ok(same) => same,
            Err(never) => match never {},
        }
    }

    /// Equality of two values, however deep they are. `own` is asked about every shape, and
    /// answers when the shape decides by itself.
    pub(crate) fn equals_with<E>(
        &self,
        other: &Value,
        own: &mut OwnEquality<'_, E>,
    ) -> Result<bool, E> {
        if let Some(same) = self.simple_equals(other) {
            return Ok(same);
        }
        let mut pending = vec![(self.clone(), other.clone())];
        // Values may contain themselves: a pair already under way adds nothing new.
        let mut seen: HashSet<(*const (), *const ())> = HashSet::new();
        while let Some((a, b)) = pending.pop() {
            if matches!(a, Value::Shape(_)) {
                match own(&a, &b)? {
                    Some(true) => continue,
                    Some(false) => return Ok(false),
                    None => {}
                }
            }
            let (Some(at), Some(other_at)) = (a.address(), b.address()) else {
                if a.simple_equals(&b) == Some(true) {
                    continue;
                }
                return Ok(false);
            };
            if at == other_at || !seen.insert((at, other_at)) {
                continue;
            }
            // The first difference ends the comparison, so simple values go first.
            let mut same = |x: &Value, y: &Value| match x.simple_equals(y) {
                Some(same) => same,
                None => {
                    pending.push((x.clone(), y.clone()));
                    true
                }
            };
            let equal = match (&a, &b) {
                (Value::List(a), Value::List(b)) => {
                    let (a, b) = (a.borrow(), b.borrow());
                    a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| same(x, y))
                }
                (Value::Map(a), Value::Map(b)) => same_fields(&a.borrow(), &b.borrow(), same),
                (Value::Shape(a), Value::Shape(b)) => {
                    a.def.is(&b.def) && same_fields(&a.fields.borrow(), &b.fields.borrow(), same)
                }
                (Value::Variant(a), Value::Variant(b)) => {
                    a.is(&b.info) && a.values.iter().zip(&b.values).all(|(x, y)| same(x, y))
                }
                _ => false,
            };
            if !equal {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Equality of values with nothing inside, or nothing if it takes more than a look.
    fn simple_equals(&self, other: &Value) -> Option<bool> {
        Some(match (self, other) {
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Int(a), Value::Float(b)) | (Value::Float(b), Value::Int(a)) => {
                compare_int_float(*a, *b) == Some(std::cmp::Ordering::Equal)
            }
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Text(a), Value::Text(b)) => a == b,
            (Value::Bytes(a), Value::Bytes(b)) => Rc::ptr_eq(a, b) || *a.borrow() == *b.borrow(),
            (Value::Void, Value::Void) => true,
            (Value::Constructor(a), Value::Constructor(b)) => Arc::ptr_eq(a, b),
            (Value::Builtin(a), Value::Builtin(b)) => a == b,
            (Value::Action(a), Value::Action(b)) => Rc::ptr_eq(a, b),
            (Value::Task(a), Value::Task(b)) => Arc::ptr_eq(a, b),
            (Value::Channel(a), Value::Channel(b)) => Arc::ptr_eq(a, b),
            (Value::Tensor(a), Value::Tensor(b)) => a.equals(b),
            // Options without data have nothing else to compare.
            (Value::Variant(a), Value::Variant(b)) if a.values.is_empty() => a.is(&b.info),
            // A shape may be equal to anything, if it says so.
            (Value::Shape(_), _) => return None,
            (a, b) if a.address().is_some() && b.address().is_some() => return None,
            _ => false,
        })
    }
}

/// Asks a shape whether it is equal to a value. Nothing if it has no opinion.
pub(crate) type OwnEquality<'a, E> =
    dyn FnMut(&Value, &Value) -> Result<Option<bool>, E> + 'a;

fn same_fields(a: &ValueMap, b: &ValueMap, mut same: impl FnMut(&Value, &Value) -> bool) -> bool {
    a.len() == b.len() && a.iter().all(|(k, v)| b.get_name(k).is_some_and(|ov| same(v, ov)))
}

/// Exact, unlike converting to float: 2^53 and 2^53 + 1 are different numbers.
pub fn compare_int_float(a: i64, b: f64) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    if b.is_nan() {
        return None;
    }
    // The first float that no longer fits is 2^63.
    if b >= 9_223_372_036_854_775_808.0 {
        return Some(Ordering::Less);
    }
    if b < -9_223_372_036_854_775_808.0 {
        return Some(Ordering::Greater);
    }
    let whole = b.trunc();
    Some(a.cmp(&(whole as i64)).then_with(|| {
        if b > whole {
            Ordering::Less
        } else if b < whole {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    }))
}

/// Deepest nesting followed when printing, comparing or serializing a value.
pub const MAX_VALUE_DEPTH: usize = 500;

impl Value {
    /// Identity of a container, used to detect values that contain themselves.
    pub(crate) fn address(&self) -> Option<*const ()> {
        match self {
            Value::List(l) => Some(Rc::as_ptr(l).cast()),
            Value::Map(m) => Some(Rc::as_ptr(m).cast()),
            Value::Shape(s) => Some(Rc::as_ptr(s).cast()),
            Value::Variant(v) if !v.values.is_empty() => Some(Rc::as_ptr(v).cast()),
            _ => None,
        }
    }

    fn render(&self, out: &mut String, parents: &mut Vec<*const ()>) {
        use std::fmt::Write;
        if let Some(ptr) = self.address() {
            if parents.contains(&ptr) || parents.len() >= MAX_VALUE_DEPTH {
                out.push_str("...");
                return;
            }
            parents.push(ptr);
            match self {
                Value::List(items) => {
                    out.push('[');
                    for (i, v) in items.borrow().iter().enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        v.render(out, parents);
                    }
                    out.push(']');
                }
                Value::Map(map) => render_fields(map.borrow().iter(), out, parents),
                Value::Shape(s) => {
                    out.push_str(&s.def.name);
                    out.push(' ');
                    render_fields(s.fields.borrow().iter(), out, parents);
                }
                Value::Variant(v) => {
                    out.push_str(&v.info.name);
                    out.push('(');
                    for (i, (f, x)) in v.info.fields.iter().zip(&v.values).enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        out.push_str(&f.name);
                        out.push_str(": ");
                        x.render(out, parents);
                    }
                    out.push(')');
                }
                _ => unreachable!("only containers have an address"),
            }
            parents.pop();
            return;
        }
        // Writing to a String cannot fail.
        let _ = match self {
            Value::Int(v) => write!(out, "{}", v),
            Value::Float(v) => write!(out, "{}", v),
            Value::Bool(v) => write!(out, "{}", v),
            Value::Text(s) => out.write_str(s),
            Value::Bytes(b) => out.write_str(&crate::bytes::preview(&b.borrow())),
            Value::Action(a) => write!(out, "<act {}>", a.proto.name),
            Value::Builtin(n) => write!(out, "<builtin {}>", n.full_name()),
            Value::Variant(v) => out.write_str(&v.info.name),
            Value::Constructor(v) => write!(out, "<act {}.{}>", v.set, v.name),
            Value::Task(_) => out.write_str("<tarea>"),
            Value::Channel(_) => out.write_str("<canal>"),
            Value::Tensor(t) => write!(out, "{}", t),
            _ => out.write_str("nulo"),
        };
    }
}

fn render_fields<'a>(
    fields: impl Iterator<Item = (&'a Text, &'a Value)>,
    out: &mut String,
    parents: &mut Vec<*const ()>,
) {
    out.push_str("{ ");
    for (i, (k, v)) in fields.enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(k);
        out.push_str(": ");
        v.render(out, parents);
    }
    out.push_str(" }");
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Value::Text(s) = self {
            return f.write_str(s);
        }
        let mut out = String::new();
        self.render(&mut out, &mut Vec::new());
        f.write_str(&out)
    }
}
