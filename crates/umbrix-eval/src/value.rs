use crate::channel::Channel;
use crate::free::{freeing, Holder};
use crate::ir::{Proto, VariantInfo};
use crate::native::Native;
use crate::remote::Remote;
use crate::task::Task;
use crate::tensor::Tensor;
use crate::text::Text;
use crate::value_map::ValueMap;
use std::cell::{Ref, RefCell};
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

impl Holder for Closure {
    fn empty_into(&mut self, out: &mut Vec<Value>) {
        for cell in Rc::get_mut(&mut self.upvalues).into_iter().flatten() {
            out.extend(Rc::get_mut(cell).and_then(|c| c.get_mut().take()));
        }
        out.extend(self.this.take());
    }
}

impl Drop for Closure {
    fn drop(&mut self) {
        freeing(self);
    }
}

/// A declared shape, with its own methods and the ones from its contracts.
#[derive(Debug)]
pub struct ShapeDef {
    pub name: Text,
    pub code: Option<Arc<crate::ir::ShapeCode>>,
    pub methods: Vec<(Text, Arc<Proto>)>,
    /// Its declared fields, in order.
    pub names: Vec<Text>,
}

impl ShapeDef {
    pub fn new(
        name: Text,
        code: Option<Arc<crate::ir::ShapeCode>>,
        methods: Vec<(Text, Arc<Proto>)>,
    ) -> Self {
        let fields = code.iter().flat_map(|c| &c.fields);
        Self {
            names: fields.map(|f| f.name.clone()).collect(),
            name,
            code,
            methods,
        }
    }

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
    fields: RefCell<Fields>,
}

/// The values go in the order of their names, which nearly always are the declared ones.
#[derive(Debug, Default)]
struct Fields {
    values: Vec<Value>,
    /// Every name, when they are not exactly the ones of the declaration.
    // Almost no shape has them, and this way they take a single word in each one.
    #[allow(clippy::box_collection)]
    own_names: Option<Box<Vec<Text>>>,
}

impl ShapeInstance {
    /// `values` has one for each declared field.
    #[inline]
    pub fn new(def: Arc<ShapeDef>, values: Vec<Value>) -> Self {
        debug_assert_eq!(def.names.len(), values.len());
        let own_names = None;
        Self {
            def,
            fields: RefCell::new(Fields { values, own_names }),
        }
    }

    /// With any fields. Two with the same name are not allowed.
    pub fn with_fields(def: Arc<ShapeDef>, fields: Vec<(Text, Value)>) -> Self {
        let shape = Self {
            def,
            fields: RefCell::default(),
        };
        shape.replace(fields);
        shape
    }

    /// Changes all its fields.
    pub(crate) fn replace(&self, fields: Vec<(Text, Value)>) {
        let (names, values): (Vec<Text>, Vec<Value>) = fields.into_iter().unzip();
        *self.fields.borrow_mut() = Fields {
            values,
            own_names: (names != self.def.names).then(|| Box::new(names)),
        };
    }

    #[inline]
    pub fn get(&self, name: &Text) -> Option<Value> {
        let fields = self.fields.borrow();
        let at = position(fields.own_names.as_deref().unwrap_or(&self.def.names), name)?;
        fields.values.get(at).cloned()
    }

    /// The position of the method that `objeto.nombre()` calls, unless a field hides it.
    #[inline]
    pub fn method_place(&self, name: &Text) -> Option<usize> {
        let place = |same: &dyn Fn(&Text) -> bool| {
            self.def.methods.iter().position(|(n, _)| same(n))
        };
        // The names of a program are shared: one that is this same text is the method, and a
        // declared field with its name would be this same text too.
        if self.fields.borrow().own_names.is_none() {
            let hidden = || self.def.names.iter().any(|n| n.same(name));
            if let Some(i) = place(&|n| n.same(name)) {
                return (!hidden()).then_some(i);
            }
        }
        if self.get(name).is_some() {
            return None;
        }
        place(&|n| n == name)
    }

    /// Changes a field, or adds it.
    pub fn set(&self, name: &Text, value: Value) {
        let mut fields = self.fields.borrow_mut();
        let names = fields.own_names.as_deref().unwrap_or(&self.def.names);
        let old = match position(names, name) {
            Some(at) => std::mem::replace(&mut fields.values[at], value),
            None => {
                let mut names = names.clone();
                names.push(name.clone());
                fields.own_names = Some(Box::new(names));
                fields.values.push(value);
                return;
            }
        };
        // What it held may run code of its own when it goes away.
        drop(fields);
        drop(old);
    }

    /// Looks at the field at a position.
    #[inline(always)]
    pub(crate) fn with_value<T>(&self, i: usize, look: impl FnOnce(&Value) -> T) -> T {
        look(&self.fields.borrow().values[i])
    }

    /// Changes the field at a position and returns what it had.
    #[inline(always)]
    pub(crate) fn replace_value(&self, i: usize, v: Value) -> Value {
        std::mem::replace(&mut self.fields.borrow_mut().values[i], v)
    }

    /// To look at all of its fields.
    pub fn view(&self) -> FieldsView<'_> {
        FieldsView {
            fields: self.fields.borrow(),
            declared: &self.def.names,
        }
    }
}

impl Holder for ShapeInstance {
    fn empty_into(&mut self, out: &mut Vec<Value>) {
        out.append(&mut self.fields.get_mut().values);
    }
}

impl Drop for ShapeInstance {
    #[inline]
    fn drop(&mut self) {
        freeing(self);
    }
}

/// Two uses of one name in a program share the same text, so that is tried first.
#[inline]
fn position(names: &[Text], name: &Text) -> Option<usize> {
    names
        .iter()
        .position(|n| n.same(name))
        .or_else(|| names.iter().position(|n| n == name))
}

pub struct FieldsView<'s> {
    fields: Ref<'s, Fields>,
    declared: &'s [Text],
}

impl FieldsView<'_> {
    pub fn iter(&self) -> impl Iterator<Item = (&Text, &Value)> {
        let own = self.fields.own_names.as_deref();
        let names = own.map_or(self.declared, Vec::as_slice);
        names.iter().zip(&self.fields.values)
    }

    pub fn len(&self) -> usize {
        self.fields.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fields.values.is_empty()
    }

    pub fn values(&self) -> &[Value] {
        &self.fields.values
    }
}

/// Its kind takes a whole word: with the data always in the second one, moving a value is
/// moving two registers, whatever it holds.
#[derive(Debug)]
#[repr(u64)]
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
    /// Something of another language: an object of Python, a pointer of C.
    Remote(Arc<Remote>),
    /// Many numbers in a grid. It never changes, so tasks may share it.
    Tensor(Arc<Tensor>),
    /// `nulo`, also the result of actions that give nothing.
    Void,
}

/// Numbers are most of what programs copy and forget, so they are solved in place; the rest
/// goes through a function.
impl Clone for Value {
    #[inline(always)]
    fn clone(&self) -> Self {
        match self {
            Value::Int(v) => Value::Int(*v),
            Value::Float(v) => Value::Float(*v),
            Value::Bool(v) => Value::Bool(*v),
            Value::Void => Value::Void,
            shared => shared.share(),
        }
    }
}

impl Value {
    #[inline(never)]
    fn share(&self) -> Self {
        match self {
            Value::Int(v) => Value::Int(*v),
            Value::Float(v) => Value::Float(*v),
            Value::Bool(v) => Value::Bool(*v),
            Value::Text(v) => Value::Text(v.clone()),
            Value::List(v) => Value::List(Rc::clone(v)),
            Value::Bytes(v) => Value::Bytes(Rc::clone(v)),
            Value::Map(v) => Value::Map(Rc::clone(v)),
            Value::Shape(v) => Value::Shape(Rc::clone(v)),
            Value::Action(v) => Value::Action(Rc::clone(v)),
            Value::Builtin(v) => Value::Builtin(*v),
            Value::Variant(v) => Value::Variant(Rc::clone(v)),
            Value::Constructor(v) => Value::Constructor(Arc::clone(v)),
            Value::Task(v) => Value::Task(Arc::clone(v)),
            Value::Channel(v) => Value::Channel(Arc::clone(v)),
            Value::Remote(v) => Value::Remote(Arc::clone(v)),
            Value::Tensor(v) => Value::Tensor(Arc::clone(v)),
            Value::Void => Value::Void,
        }
    }

    /// Like `drop`, faster for numbers.
    #[inline(always)]
    pub(crate) fn forget(self) {
        match self {
            Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Void => {}
            shared => drop(shared),
        }
    }
}

#[derive(Debug)]
pub struct VariantValue {
    pub info: Arc<VariantInfo>,
    pub values: Vec<Value>,
}

impl Holder for VariantValue {
    fn empty_into(&mut self, out: &mut Vec<Value>) {
        out.append(&mut self.values);
    }
}

impl Drop for VariantValue {
    #[inline]
    fn drop(&mut self) {
        freeing(self);
    }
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
            Value::Remote(_) => "externo".into(),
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
                (Value::Map(a), Value::Map(b)) => {
                    let (a, b) = (a.borrow(), b.borrow());
                    a.len() == b.len()
                        && a.iter().all(|(k, v)| b.get_name(k).is_some_and(|ov| same(v, ov)))
                }
                (Value::Shape(a), Value::Shape(b)) => {
                    a.def.is(&b.def) && {
                        let (a, b) = (a.view(), b.view());
                        let find = |k| b.iter().find(|(n, _)| *n == k);
                        a.len() == b.len()
                            && a.iter().all(|(k, v)| find(k).is_some_and(|(_, ov)| same(v, ov)))
                    }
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
            (Value::Remote(a), Value::Remote(b)) => a.same(b),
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
                    render_fields(s.view().iter(), out, parents);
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
            Value::Remote(r) => write!(out, "{}", r),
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
