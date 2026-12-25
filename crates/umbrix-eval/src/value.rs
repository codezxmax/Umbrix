use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use umbrix_ast::{Param, Stmt};

#[derive(Debug, Clone)]
pub struct UserAction {
    pub name: String,
    pub params: Vec<Param>,
    pub body: Vec<Stmt>,
    pub closure: Rc<RefCell<Env>>,
}

#[derive(Debug, Clone)]
pub struct ShapeInstance {
    pub name: String,
    pub fields: Rc<RefCell<HashMap<String, Value>>>,
}

#[derive(Debug, Clone)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(String),
    List(Rc<RefCell<Vec<Value>>>),
    Map(Rc<RefCell<HashMap<String, Value>>>),
    Shape(ShapeInstance),
    Action(Rc<UserAction>),
    Builtin(String),
    Void,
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
            Value::Void => "void".into(),
        }
    }

    pub fn equals(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Int(a), Value::Float(b)) => (*a as f64) == *b,
            (Value::Float(a), Value::Int(b)) => *a == (*b as f64),
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Text(a), Value::Text(b)) => a == b,
            (Value::Void, Value::Void) => true,
            (Value::List(a), Value::List(b)) => {
                let a = a.borrow();
                let b = b.borrow();
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.equals(y))
            }
            (Value::Map(a), Value::Map(b)) => {
                let a = a.borrow();
                let b = b.borrow();
                a.len() == b.len()
                    && a.iter().all(|(k, v)| b.get(k).is_some_and(|ov| v.equals(ov)))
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
                        .all(|(k, v)| fb.get(k).is_some_and(|ov| v.equals(ov)))
            }
            _ => false,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(v) => write!(f, "{}", v),
            Value::Float(v) => write!(f, "{}", v),
            Value::Bool(v) => write!(f, "{}", v),
            Value::Text(s) => write!(f, "{}", s),
            Value::List(items) => {
                let items = items.borrow();
                let parts: Vec<String> = items.iter().map(|v| v.to_string()).collect();
                write!(f, "[{}]", parts.join(", "))
            }
            Value::Map(map) => {
                let map = map.borrow();
                let mut pairs: Vec<String> =
                    map.iter().map(|(k, v)| format!("{}: {}", k, v)).collect();
                pairs.sort();
                write!(f, "{{ {} }}", pairs.join(", "))
            }
            Value::Shape(s) => {
                let fields = s.fields.borrow();
                let mut pairs: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k, v))
                    .collect();
                pairs.sort();
                write!(f, "{} {{ {} }}", s.name, pairs.join(", "))
            }
            Value::Action(a) => write!(f, "<act {}>", a.name),
            Value::Builtin(name) => write!(f, "<builtin {}>", name),
            Value::Void => write!(f, "void"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Env {
    values: HashMap<String, (Value, bool)>,
    parent: Option<Rc<RefCell<Env>>>,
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
