//! Small helpers to read and build JSON messages with the runtime's own values.

use umbrix_ast::Span;
use umbrix_eval::{stdlib, Value, ValueMap};

pub fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::map(ValueMap::from(fields))
}

pub fn list(items: impl IntoIterator<Item = Value>) -> Value {
    Value::list(items.into_iter().collect())
}

pub fn text(s: impl AsRef<str>) -> Value {
    Value::text(s.as_ref())
}

pub fn int(n: usize) -> Value {
    Value::Int(n as i64)
}

/// Adds or replaces a field of an object.
pub fn set(target: &Value, key: &str, value: Value) {
    if let Value::Map(m) = target {
        m.borrow_mut().insert(key, value);
    }
}

pub fn parse(source: &str) -> Option<Value> {
    stdlib::parse_json(source, Span::default()).ok()
}

pub fn write(value: &Value) -> String {
    stdlib::to_json(value, Span::default()).unwrap_or_else(|_| "null".into())
}

/// Reading a field that is not there gives `nulo`, so a wrong message is never a crash.
pub trait Json {
    fn at(&self, key: &str) -> Value;
    fn as_text(&self) -> Option<String>;
    fn as_index(&self) -> Option<usize>;
    fn is_true(&self) -> bool;
    fn items(&self) -> Vec<Value>;

    fn text_at(&self, key: &str) -> Option<String> {
        self.at(key).as_text()
    }

    /// Follows several keys: `capabilities.textDocument`.
    fn path(&self, keys: &str) -> Value
    where
        Self: Sized + Clone + Into<Value>,
    {
        keys.split('.')
            .fold(self.clone().into(), |v: Value, key| v.at(key))
    }
}

impl Json for Value {
    fn at(&self, key: &str) -> Value {
        match self {
            Value::Map(m) => m.borrow().get(key).cloned().unwrap_or(Value::Void),
            _ => Value::Void,
        }
    }

    fn as_text(&self) -> Option<String> {
        match self {
            Value::Text(t) => Some(t.to_string()),
            _ => None,
        }
    }

    fn as_index(&self) -> Option<usize> {
        match self {
            Value::Int(n) => usize::try_from(*n).ok(),
            Value::Float(f) if *f >= 0.0 && f.fract() == 0.0 => Some(*f as usize),
            _ => None,
        }
    }

    fn is_true(&self) -> bool {
        matches!(self, Value::Bool(true))
    }

    fn items(&self) -> Vec<Value> {
        match self {
            Value::List(l) => l.borrow().clone(),
            _ => Vec::new(),
        }
    }
}
