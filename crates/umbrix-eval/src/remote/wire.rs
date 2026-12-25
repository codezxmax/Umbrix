//! How values travel to other languages: JSON where everything that is not plain data goes
//! in an object with a single entry that says what it is, like `{"d": {...}}` for a map or
//! `{"o": 7}` for an object of the other side. Data can never pass for something else.

use super::process::{Connection, Lang};
use super::Remote;
use crate::native_crypto;
use crate::tensor;
use crate::text::Text;
use crate::value::Value;
use crate::value_map::ValueMap;
use crate::Interpreter;
use std::rc::Rc;
use std::sync::Arc;

/// Python reads nested data with recursion, and has a limit.
const MAX_DEPTH: usize = 200;
/// Integers up to here are exact in JavaScript.
const JS_EXACT: i64 = (1 << 53) - 1;

pub fn write_text(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            other => out.push(other),
        }
    }
    out.push('"');
}

impl Interpreter {
    /// Writes a value for the other side of `to`.
    pub(super) fn encode(&mut self, v: &Value, to: &Arc<Connection>, out: &mut String) -> Result<(), String> {
        self.encode_inside(v, to, out, &mut Vec::new())
    }

    fn encode_inside(
        &mut self,
        v: &Value,
        to: &Arc<Connection>,
        out: &mut String,
        parents: &mut Vec<*const ()>,
    ) -> Result<(), String> {
        if let Some(place) = v.address() {
            if parents.contains(&place) {
                return Err(format!(
                    "No se puede pasar a {} un valor que se contiene a sí mismo",
                    to.lang.title()
                ));
            }
            if parents.len() >= MAX_DEPTH {
                return Err(format!("El valor está demasiado anidado para {}", to.lang.title()));
            }
            parents.push(place);
        }
        match v {
            Value::Void => out.push_str("null"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Int(n) => {
                if to.lang == Lang::Js && !(-JS_EXACT..=JS_EXACT).contains(n) {
                    return Err(format!(
                        "{} no cabe exacto en un número de JavaScript. Pásalo como texto: text(n)",
                        n
                    ));
                }
                out.push_str(&n.to_string());
            }
            Value::Float(n) if n.is_nan() => out.push_str("{\"f\":\"nan\"}"),
            Value::Float(n) if n.is_infinite() => {
                out.push_str(if *n > 0.0 { "{\"f\":\"inf\"}" } else { "{\"f\":\"-inf\"}" })
            }
            // `{:?}` always leaves a sign that it is not an integer: 1.0, 1e100.
            Value::Float(n) => out.push_str(&format!("{:?}", n)),
            Value::Text(s) => write_text(s, out),
            Value::Bytes(bytes) => {
                out.push_str("{\"bytes\":\"");
                out.push_str(&native_crypto::base64_encode(&bytes.borrow()));
                out.push_str("\"}");
            }
            // Numpy and the like take lists of lists.
            Value::Tensor(t) => self.encode_inside(&tensor::to_list(t), to, out, parents)?,
            Value::List(items) => {
                let items = items.borrow().clone();
                self.encode_items(&items, to, out, parents)?;
            }
            Value::Map(m) => {
                let m = m.borrow().clone();
                self.encode_fields(m.iter(), to, out, parents)?;
            }
            Value::Shape(s) => {
                let fields = s.view();
                self.encode_fields(fields.iter(), to, out, parents)?;
            }
            // As in JSON.
            Value::Variant(x) if x.values.is_empty() => write_text(&x.info.name, out),
            Value::Variant(x) => {
                let kind = (Text::from("tipo"), Value::Text(x.info.name.clone()));
                let names = x.info.fields.iter().map(|f| f.name.clone());
                let fields: Vec<(Text, Value)> = std::iter::once(kind)
                    .chain(names.zip(x.values.iter().cloned()))
                    .collect();
                self.encode_fields(fields.iter().map(|(k, v)| (k, v)), to, out, parents)?;
            }
            Value::Action(_) | Value::Builtin(_) | Value::Constructor(_) => {
                let number = self.lend_action(v);
                out.push_str(&format!("{{\"a\":{}}}", number));
            }
            Value::Remote(r) => match &**r {
                Remote::Object { connection, id, .. } if Arc::ptr_eq(connection, to) => {
                    out.push_str(&format!("{{\"o\":{}}}", id));
                }
                Remote::Object { connection, .. } if connection.lang == to.lang => {
                    return Err(format!(
                        "Este objeto ya no existe: el proceso de {} terminó",
                        to.lang.title()
                    ))
                }
                Remote::Object { connection, .. } => {
                    return Err(format!(
                        "Un objeto de {} no se puede pasar a {}. Cópialo antes con externo.valor(x)",
                        connection.lang.title(),
                        to.lang.title()
                    ))
                }
                Remote::Typed { kind, value } => {
                    out.push_str(&format!("{{\"{}\":", kind));
                    self.encode_inside(&value.value(), to, out, parents)?;
                    out.push('}');
                }
                Remote::Pointer { .. } => {
                    return Err("Un puntero de C no se puede pasar a otro lenguaje".into())
                }
            },
            Value::Task(_) | Value::Channel(_) => {
                return Err(format!(
                    "Un valor '{}' no se puede pasar a {}",
                    v.type_name(),
                    to.lang.title()
                ))
            }
        }
        if v.address().is_some() {
            parents.pop();
        }
        Ok(())
    }

    fn encode_items(
        &mut self,
        items: &[Value],
        to: &Arc<Connection>,
        out: &mut String,
        parents: &mut Vec<*const ()>,
    ) -> Result<(), String> {
        out.push('[');
        for (i, x) in items.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            self.encode_inside(x, to, out, parents)?;
        }
        out.push(']');
        Ok(())
    }

    fn encode_fields<'v>(
        &mut self,
        fields: impl Iterator<Item = (&'v Text, &'v Value)>,
        to: &Arc<Connection>,
        out: &mut String,
        parents: &mut Vec<*const ()>,
    ) -> Result<(), String> {
        out.push_str("{\"d\":{");
        for (i, (name, x)) in fields.enumerate() {
            if i > 0 {
                out.push(',');
            }
            write_text(name, out);
            out.push(':');
            self.encode_inside(x, to, out, parents)?;
        }
        out.push_str("}}");
        Ok(())
    }

    /// Several values separated by commas, as they go inside a list.
    pub(super) fn encode_all(&mut self, values: &[Value], to: &Arc<Connection>) -> Result<String, String> {
        let mut out = String::new();
        self.encode_items(values, to, &mut out, &mut Vec::new())?;
        Ok(out)
    }
}

/// Reads a message of the other side.
pub struct Decoder<'m> {
    bytes: &'m [u8],
    at: usize,
    from: &'m Arc<Connection>,
}

type Read<T> = Result<T, String>;

impl<'m> Decoder<'m> {
    pub fn new(bytes: &'m [u8], from: &'m Arc<Connection>) -> Self {
        Self { bytes, at: 0, from }
    }

    fn broken<T>(&self) -> Read<T> {
        Err(format!("{} respondió algo que no se entiende", self.from.lang.title()))
    }

    fn peek(&self) -> u8 {
        self.bytes.get(self.at).copied().unwrap_or(0)
    }

    pub fn expect(&mut self, what: &str) -> Read<()> {
        let rest = self.bytes.get(self.at..).unwrap_or_default();
        if rest.starts_with(what.as_bytes()) {
            self.at += what.len();
            return Ok(());
        }
        self.broken()
    }

    /// Whether another element follows in the list or object that ends with `close`.
    pub fn more(&mut self, close: u8) -> Read<bool> {
        match self.peek() {
            b',' => {
                self.at += 1;
                Ok(true)
            }
            c if c == close => {
                self.at += 1;
                Ok(false)
            }
            _ => self.broken(),
        }
    }

    pub fn value(&mut self) -> Read<Value> {
        match self.peek() {
            b'n' => self.expect("null").map(|_| Value::Void),
            b't' => self.expect("true").map(|_| Value::Bool(true)),
            b'f' => self.expect("false").map(|_| Value::Bool(false)),
            b'"' => self.text().map(Value::text),
            b'[' => self.items().map(Value::list),
            b'{' => self.tagged(),
            _ => self.number(),
        }
    }

    /// A list of values.
    pub fn items(&mut self) -> Read<Vec<Value>> {
        self.expect("[")?;
        let mut out = Vec::new();
        if self.peek() == b']' {
            self.at += 1;
            return Ok(out);
        }
        loop {
            out.push(self.value()?);
            if !self.more(b']')? {
                return Ok(out);
            }
        }
    }

    /// Names with their values.
    pub fn fields(&mut self) -> Read<ValueMap> {
        self.expect("{")?;
        let mut out = ValueMap::new();
        if self.peek() == b'}' {
            self.at += 1;
            return Ok(out);
        }
        loop {
            let name = self.text()?;
            self.expect(":")?;
            let v = self.value()?;
            out.insert(name, v);
            if !self.more(b'}')? {
                return Ok(out);
            }
        }
    }

    fn tagged(&mut self) -> Read<Value> {
        self.expect("{")?;
        let tag = self.text()?;
        self.expect(":")?;
        let v = match tag.as_str() {
            "d" => Value::map(self.fields()?),
            "o" => {
                self.expect("[")?;
                let id = self.integer()?;
                self.expect(",")?;
                let class = self.text()?;
                self.expect("]")?;
                Value::Remote(Arc::new(Remote::Object {
                    connection: Arc::clone(self.from),
                    id: id as u64,
                    class: class.into(),
                }))
            }
            "b" => {
                crate::bytes::new(native_crypto::base64_bytes(&self.text()?)?)
            }
            "i" => match self.text()?.parse() {
                Ok(n) => Value::Int(n),
                Err(_) => return self.broken(),
            },
            // "nan", "inf" and digits, all of which Rust understands.
            "f" => match self.text()?.parse() {
                Ok(n) => Value::Float(n),
                Err(_) => return self.broken(),
            },
            _ => return self.broken(),
        };
        self.expect("}")?;
        Ok(v)
    }

    pub fn integer(&mut self) -> Read<i64> {
        match self.number()? {
            Value::Int(n) => Ok(n),
            _ => self.broken(),
        }
    }

    fn number(&mut self) -> Read<Value> {
        let start = self.at;
        while matches!(self.peek(), b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
            self.at += 1;
        }
        let digits = std::str::from_utf8(&self.bytes[start..self.at]).unwrap_or_default();
        if let Ok(n) = digits.parse() {
            return Ok(Value::Int(n));
        }
        match digits.parse() {
            Ok(n) if !digits.is_empty() => Ok(Value::Float(n)),
            _ => self.broken(),
        }
    }

    /// A text or `null`, as an empty one.
    pub fn maybe_text(&mut self) -> Read<String> {
        if self.peek() == b'n' {
            return self.expect("null").map(|_| String::new());
        }
        self.text()
    }

    pub fn text(&mut self) -> Read<String> {
        self.expect("\"")?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let rest = self.bytes.get(self.at..).unwrap_or_default();
            let Some(plain) = rest.iter().position(|b| matches!(b, b'"' | b'\\')) else {
                return self.broken();
            };
            out.extend_from_slice(&rest[..plain]);
            self.at += plain + 1;
            if rest[plain] == b'"' {
                break;
            }
            let escape = self.peek();
            self.at += 1;
            out.push(match escape {
                b'"' | b'\\' | b'/' => escape,
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                b'b' => 8,
                b'f' => 12,
                b'u' => {
                    let c = self.unicode()?;
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                    continue;
                }
                _ => return self.broken(),
            });
        }
        String::from_utf8(out).or_else(|_| self.broken())
    }

    fn unicode(&mut self) -> Read<char> {
        let first = self.hex4()?;
        if !(0xD800..0xDC00).contains(&first) {
            return Ok(char::from_u32(first).unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        // The two halves of characters such as emoji.
        self.expect("\\u")?;
        let second = self.hex4()?;
        let low = second.wrapping_sub(0xDC00) & 0x3FF;
        let code = 0x10000 + ((first - 0xD800) << 10) + low;
        Ok(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER))
    }

    fn hex4(&mut self) -> Read<u32> {
        let digits = self.bytes.get(self.at..self.at + 4);
        let digits = digits.and_then(|d| std::str::from_utf8(d).ok());
        self.at += 4;
        match digits.and_then(|d| u32::from_str_radix(d, 16).ok()) {
            Some(code) => Ok(code),
            None => self.broken(),
        }
    }
}

/// Whether two values are the same action.
pub fn same_action(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Action(a), Value::Action(b)) => Rc::ptr_eq(a, b),
        (Value::Builtin(a), Value::Builtin(b)) => a == b,
        (Value::Constructor(a), Value::Constructor(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}
