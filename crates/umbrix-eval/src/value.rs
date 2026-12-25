use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use crate::task::Task;
use crate::value_map::ValueMap;
use umbrix_ast::{Param, Stmt};

#[derive(Debug, Clone)]
pub struct UserAction {
    pub name: String,
    pub params: Vec<Param>,
    pub body: Arc<Vec<Stmt>>,
    pub closure: Rc<RefCell<Env>>,
}

#[derive(Debug, Clone)]
pub struct ShapeInstance {
    pub name: String,
    pub fields: Rc<RefCell<ValueMap>>,
}

#[derive(Debug, Clone)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(String),
    List(Rc<RefCell<Vec<Value>>>),
    Map(Rc<RefCell<ValueMap>>),
    Shape(ShapeInstance),
    Action(Rc<UserAction>),
    Builtin(String),
    /// One of the values of `opciones Estado { ... }`.
    Variant(Rc<VariantValue>),
    /// Background work started by `paralelo { ... }` used as a value.
    Task(Arc<Task>),
    Void,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VariantValue {
    pub set: String,
    pub name: String,
}

impl Value {
    pub fn type_name(&self) -> String {
        match self {
            Value::Int(_) => "int".into(),
            Value::Float(_) => "float".into(),
            Value::Bool(_) => "bool".into(),
            Value::Text(_) => "text".into(),
            Value::List(_) => "list".into(),
            Value::Map(_) => "map".into(),
            Value::Shape(s) => s.name.clone(),
            Value::Action(_) | Value::Builtin(_) => "act".into(),
            Value::Variant(v) => v.set.clone(),
            Value::Task(_) => "tarea".into(),
            Value::Void => "void".into(),
        }
    }

    pub fn equals(&self, other: &Value) -> bool {
        self.equals_at(other, 0)
    }

    fn equals_at(&self, other: &Value, depth: usize) -> bool {
        if depth > MAX_VALUE_DEPTH {
            return false;
        }
        match (self, other) {
            (Value::List(a), Value::List(b)) if Rc::ptr_eq(a, b) => true,
            (Value::Map(a), Value::Map(b)) if Rc::ptr_eq(a, b) => true,
            (Value::Shape(a), Value::Shape(b)) if Rc::ptr_eq(&a.fields, &b.fields) => true,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Int(a), Value::Float(b)) => (*a as f64) == *b,
            (Value::Float(a), Value::Int(b)) => *a == (*b as f64),
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Text(a), Value::Text(b)) => a == b,
            (Value::Void, Value::Void) => true,
            (Value::Variant(a), Value::Variant(b)) => a == b,
            (Value::List(a), Value::List(b)) => {
                let a = a.borrow();
                let b = b.borrow();
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.equals_at(y, depth + 1))
            }
            (Value::Map(a), Value::Map(b)) => {
                let a = a.borrow();
                let b = b.borrow();
                a.len() == b.len()
                    && a.iter().all(|(k, v)| b.get(k).is_some_and(|ov| v.equals_at(ov, depth + 1)))
            }
            (Value::Shape(a), Value::Shape(b)) => {
                if a.name != b.name {
                    return false;
                }
                let fa = a.fields.borrow();
                let fb = b.fields.borrow();
                fa.len() == fb.len()
                    && fa
                        .iter()
                        .all(|(k, v)| fb.get(k).is_some_and(|ov| v.equals_at(ov, depth + 1)))
            }
            _ => false,
        }
    }
}

/// Deepest nesting followed when printing, comparing or serializing a value.
pub const MAX_VALUE_DEPTH: usize = 500;

impl Value {
    /// Identity of a container, used to detect values that contain themselves.
    pub(crate) fn address(&self) -> Option<*const ()> {
        match self {
            Value::List(l) => Some(Rc::as_ptr(l).cast()),
            Value::Map(m) => Some(Rc::as_ptr(m).cast()),
            Value::Shape(s) => Some(Rc::as_ptr(&s.fields).cast()),
            _ => None,
        }
    }

    fn render(&self, parents: &mut Vec<*const ()>) -> String {
        if let Some(ptr) = self.address() {
            if parents.contains(&ptr) || parents.len() >= MAX_VALUE_DEPTH {
                return "...".into();
            }
            parents.push(ptr);
            let out = match self {
                Value::List(items) => {
                    let parts: Vec<String> =
                        items.borrow().iter().map(|v| v.render(parents)).collect();
                    format!("[{}]", parts.join(", "))
                }
                Value::Map(map) => format!("{{ {} }}", render_fields(&map.borrow(), parents)),
                Value::Shape(s) => format!(
                    "{} {{ {} }}",
                    s.name,
                    render_fields(&s.fields.borrow(), parents)
                ),
                _ => unreachable!("only containers have an address"),
            };
            parents.pop();
            return out;
        }
        match self {
            Value::Int(v) => v.to_string(),
            Value::Float(v) => v.to_string(),
            Value::Bool(v) => v.to_string(),
            Value::Text(s) => s.clone(),
            Value::Action(a) => format!("<act {}>", a.name),
            Value::Builtin(name) => format!("<builtin {}>", name),
            Value::Variant(v) => v.name.clone(),
            Value::Task(_) => "<tarea>".into(),
            _ => "void".into(),
        }
    }
}

fn render_fields(fields: &ValueMap, parents: &mut Vec<*const ()>) -> String {
    let mut pairs: Vec<String> = fields
        .iter()
        .map(|(k, v)| format!("{}: {}", k, v.render(parents)))
        .collect();
    pairs.sort();
    pairs.join(", ")
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Text(s) => f.write_str(s),
            other => f.write_str(&other.render(&mut Vec::new())),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Env {
    pub(crate) values: HashMap<String, (Value, bool)>,
    pub(crate) parent: Option<Rc<RefCell<Env>>>,
}

impl Env {
    pub fn new() -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            values: HashMap::new(),
            parent: None,
        }))
    }

    pub fn extend(parent: Rc<RefCell<Self>>) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            values: HashMap::new(),
            parent: Some(parent),
        }))
    }

    pub fn define(&mut self, name: String, value: Value, mutable: bool) {
        self.values.insert(name, (value, mutable));
    }

    pub fn get(&self, name: &str) -> Option<Value> {
        if let Some((val, _)) = self.values.get(name) {
            return Some(val.clone());
        }
        if let Some(parent) = &self.parent {
            return parent.borrow().get(name);
        }
        None
    }

    pub fn assign(&mut self, name: &str, value: Value) -> Result<(), AssignError> {
        if let Some((slot, mutable)) = self.values.get_mut(name) {
            if !*mutable {
                return Err(AssignError::Immutable);
            }
            *slot = value;
            return Ok(());
        }
        if let Some(parent) = &self.parent {
            return parent.borrow_mut().assign(name, value);
        }
        Err(AssignError::Undefined)
    }
}

pub enum AssignError {
    Undefined,
    Immutable,
}
