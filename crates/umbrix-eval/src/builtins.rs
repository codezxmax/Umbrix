//! Natives that need the interpreter: they call actions back, print or wait for tasks.

use crate::channel::{Channel, Received, Turn};
use crate::exec::{fail, too_big, Fail, Res};
use crate::remote::object;
use crate::snapshot::Snapshot;
use crate::text::Text;
use crate::value::Value;
use crate::value_map::ValueMap;
use crate::{basics, bytes, collections, image, permissions, stdlib, xml, Interpreter};
use std::cmp::Ordering;
use std::io::{self, Write};
use std::sync::Arc;
use std::time::Duration;
use umbrix_ast::{codes, Span};

/// Numbers of a range, produced one by one.
pub struct Numbers {
    next: i64,
    end: i64,
    step: i64,
    /// `end` is one of the numbers.
    with_end: bool,
    done: bool,
}

/// Longest range that can be turned into a list.
const MAX_LIST: u64 = 50_000_000;

impl Numbers {
    /// `inicio, fin [, paso [, incluye el fin]]`
    pub fn new(args: &[Value]) -> Result<Self, String> {
        let mut ints = [0, 0, 1];
        for (slot, v) in ints.iter_mut().zip(args) {
            match v {
                Value::Int(n) => *slot = *n,
                other => {
                    return Err(format!(
                        "Un rango lleva números enteros, no '{}'",
                        other.type_name()
                    ))
                }
            }
        }
        let [next, end, step] = ints;
        Self::of(next, end, step, matches!(args.get(3), Some(Value::Bool(true))))
    }

    pub fn of(next: i64, end: i64, step: i64, with_end: bool) -> Result<Self, String> {
        if step == 0 {
            return Err("El paso de un rango no puede ser 0".into());
        }
        Ok(Self {
            next,
            end,
            step,
            with_end,
            done: false,
        })
    }

    pub fn collect_list(self) -> Result<Value, String> {
        let distance = if self.step > 0 {
            self.end.saturating_sub(self.next)
        } else {
            self.next.saturating_sub(self.end)
        };
        if distance > 0 && distance as u64 / self.step.unsigned_abs() > MAX_LIST {
            return Err(format!(
                "El rango {}..{} es demasiado grande para guardarlo en una lista",
                self.next, self.end
            ));
        }
        Ok(Value::list(self.map(Value::Int).collect()))
    }
}

impl Iterator for Numbers {
    type Item = i64;

    #[inline]
    fn next(&mut self) -> Option<i64> {
        let n = self.next;
        let before = if self.step > 0 { n < self.end } else { n > self.end };
        let inside = before || (self.with_end && n == self.end);
        if self.done || !inside {
            return None;
        }
        match n.checked_add(self.step) {
            Some(next) => self.next = next,
            None => self.done = true,
        }
        Some(n)
    }
}

#[cold]
pub(crate) fn not_a_filter(given: &Value, span: Span) -> Fail {
    fail(
        format!(
            "La acción de filter() debe dar 'bool', no '{}'",
            given.type_name()
        ),
        span,
    )
}

/// Natives that read a value of bytes as the list of its numbers.
const ON_LISTS: [&str; 7] = ["map", "filter", "reduce", "sum", "sort", "sort_by", "join"];

fn bytes_as_list(args: &[Value]) -> Vec<Value> {
    let mut args = args.to_vec();
    if let Some(Value::Bytes(b)) = args.first() {
        let list = b.borrow().iter().map(|b| Value::Int(i64::from(*b))).collect();
        args[0] = Value::list(list);
    }
    args
}

impl Interpreter {
    pub(crate) fn emit_line(&mut self, text: &str) {
        if let Some(buf) = &mut self.captured_output {
            buf.push(text.to_string());
        } else {
            // Unlike println!, a closed pipe (`umbrix run x.urx | head`) is not a crash.
            let _ = writeln!(io::stdout(), "{}", text);
        }
    }

    pub(crate) fn call_builtin(&mut self, name: &str, args: &[Value], span: Span) -> Res<Value> {
        let _turn = permissions::check(name, args, span).map_err(Box::new)?;
        let listed;
        let args = match args.first() {
            Some(Value::Bytes(_)) if ON_LISTS.contains(&name) => {
                listed = bytes_as_list(args);
                &listed[..]
            }
            _ => args,
        };
        if let Some(result) = self.call_own(name, args, span) {
            return result;
        }
        // Before the usual ones, which do not know what to do with objects of others.
        if let Some(result) = self.call_remote(name, args, span) {
            return result;
        }
        if let Some(result) = basics::call(name, args) {
            return result.map_err(|e| fail(e, span));
        }
        let of_modules = bytes::call(name, args)
            .or_else(|| xml::call(name, args))
            .or_else(|| image::call(name, args));
        if let Some(result) = of_modules {
            return result.map_err(|e| fail(e, span));
        }
        if let Some(result) = stdlib::call_stdlib(name, args, span) {
            return result.map_err(Box::new);
        }
        let message = basics::misfit(name, args)
            .unwrap_or_else(|| format!("Argumentos inválidos para {}()", name));
        let mut e = fail(message, span);
        if args.iter().any(|v| object(v).is_some()) {
            e.hint = Some("Hay un objeto de otro lenguaje: cópialo a Umbrix con externo.valor(x)".into());
        }
        Err(e)
    }

    fn call_own(&mut self, name: &str, args: &[Value], span: Span) -> Option<Res<Value>> {
        let no = |message: String| -> Fail { fail(message, span) };
        Some(match (name, args) {
            ("http.serve" | "web.serve", _) => self.serve_http(args, span),
            ("os.exit", _) => self.exit(args, span),
            ("http.stream", _) => self.http_stream(args, span),
            ("umbrix.firma", [Value::Action(action)]) => Ok(describe_action(&action.proto)),
            ("umbrix.llamar", [f, Value::List(given), rest @ ..]) => {
                let named = match rest {
                    [Value::Map(m)] => m.borrow().iter().map(|(k, v)| (k.clone(), v.clone(), span)).collect(),
                    [] => Vec::new(),
                    _ => return Some(Err(no("umbrix.llamar(accion, valores, con_nombre): los que llevan nombre van en un mapa".into()))),
                };
                self.call_named(f, given.borrow().clone(), named, span)
            }
            ("umbrix.identidad", [value]) => Ok(Value::Int(identity(value))),
            ("umbrix.firma", _) => Err(no("umbrix.firma() requiere una acción escrita en Umbrix".into())),
            ("lienzo.abrir", _) => self.open_canvas(args, span),
            _ if name.starts_with("lienzo.") => Err(no(format!(
                "{}() dibuja en una página: abre antes el lienzo con lienzo.abrir(ancho, alto)",
                name
            ))),
            ("say", _) => self.joined(args, span).map(|text| {
                self.emit_line(&text);
                Value::Void
            }),
            ("print", _) => self.joined(args, span).map(|text| {
                if let Some(buf) = &mut self.captured_output {
                    buf.push(text);
                } else {
                    print!("{}", text);
                    let _ = io::stdout().flush();
                }
                Value::Void
            }),
            ("input", _) => {
                if let Some(prompt) = args.first() {
                    print!("{}", prompt);
                    let _ = io::stdout().flush();
                }
                let mut line = String::new();
                match io::stdin().read_line(&mut line) {
                    Ok(_) => Ok(Value::text(line.trim_end_matches(&['\r', '\n'][..]))),
                    Err(e) => Err(no(format!("Error leyendo entrada: {}", e))),
                }
            }
            ("text", [v]) => self.show(v, span).map(Value::text),
            ("web.escape", [v]) => self
                .show(v, span)
                .map(|t| Value::text(stdlib::escape_html(&t))),
            // The `Html` of std/html, or any other shape that knows how to be a text.
            ("web.html", [v @ Value::Shape(s)])
                if s.def.method_named(["a_texto", "to_text"]).is_some() =>
            {
                self.show(v, span).and_then(|t| {
                    let page = [Value::text(t)];
                    stdlib::call_stdlib(name, &page, span)
                        .expect("it is in the catalogue")
                        .map_err(Box::new)
                })
            }
            // Shapes may decide what they are equal to.
            ("contains" | "index_of", [Value::List(l), target])
                if target.address().is_some()
                    || l.borrow().iter().any(|v| matches!(v, Value::Shape(_))) =>
            {
                self.find_same(l, target, span).map(|found| match name {
                    "contains" => Value::Bool(found.is_some()),
                    _ => Value::Int(found.map_or(-1, |i| i as i64)),
                })
            }
            ("join", [Value::List(l), Value::Text(sep)])
                if l.borrow().iter().any(|v| !matches!(v, Value::Text(_))) =>
            {
                let items = l.borrow().clone();
                items
                    .iter()
                    .map(|v| self.show(v, span))
                    .collect::<Res<Vec<_>>>()
                    .map(|texts| Value::text(texts.join(sep)))
            }
            ("format", [v, Value::Text(spec)]) => self.format_value(v, spec, span),
            ("wait", [task]) => self.wait_for(task, span),
            ("fail", [message]) => Err(match self.show(message, span) {
                Ok(m) => {
                    let mut asked = no(m);
                    asked.known_code = codes::ASKED;
                    asked
                }
                Err(e) => e,
            }),
            ("attempt", [action]) => {
                let (ok, value, error) = match self.invoke_value(action, Vec::new(), span) {
                    Ok(v) => (true, v, String::new()),
                    Err(e) => (false, Value::Void, e.message),
                };
                // Same fields as ok() and err() in std/result.
                Ok(Value::map(ValueMap::from([
                    ("ok", Value::Bool(ok)),
                    ("valor", value),
                    ("error", Value::text(error)),
                ])))
            }
            ("map", [Value::List(l), action]) => {
                let items = l.borrow().clone();
                items
                    .into_iter()
                    .map(|v| self.apply(action, v, span))
                    .collect::<Res<Vec<_>>>()
                    .map(Value::list)
            }
            ("filter", [Value::List(l), action]) => {
                let items = l.borrow().clone();
                let mut out = Vec::new();
                for item in items {
                    match self.apply(action, item.clone(), span) {
                        Ok(Value::Bool(true)) => out.push(item),
                        Ok(Value::Bool(false)) => {}
                        Ok(other) => return Some(Err(not_a_filter(&other, span))),
                        Err(e) => return Some(Err(e)),
                    }
                }
                Ok(Value::list(out))
            }
            ("reduce", [Value::List(l), first, action]) => {
                let items = l.borrow().clone();
                items.into_iter().try_fold(first.clone(), |acc, v| {
                    self.invoke_value(action, vec![acc, v], span)
                })
            }
            ("sum", [Value::List(l)]) => self.sum(&l.borrow().clone(), span),
            ("sort", [Value::List(l)]) => {
                let items = l.borrow().iter().map(|v| (v.clone(), v.clone())).collect();
                self.sort(items, span)
            }
            ("sort_by", [Value::List(l), action]) => {
                let items = l.borrow().clone();
                items
                    .into_iter()
                    .map(|v| Ok((self.apply(action, v.clone(), span)?, v)))
                    .collect::<Res<Vec<_>>>()
                    .and_then(|keyed| self.sort(keyed, span))
            }
            ("sqlite.transaction", [Value::Text(path), action]) => crate::sqlite::transaction(
                path,
                || self.invoke_value(action, Vec::new(), span),
                no,
            ),
            ("canal.crear", []) => Ok(Value::Channel(Arc::new(Channel::new(None)))),
            ("canal.crear", [Value::Int(n)]) => Ok(Value::Channel(Arc::new(Channel::new(Some(
                usize::try_from(*n).unwrap_or(1),
            ))))),
            ("canal.enviar", [Value::Channel(c), v]) => {
                if c.send(Snapshot::of(v)) {
                    Ok(Value::Void)
                } else {
                    Err(no("El canal está cerrado".into()))
                }
            }
            ("canal.recibir", [Value::Channel(c), rest @ ..]) => {
                let limit = match rest {
                    [] => None,
                    [Value::Int(ms)] => Some(Duration::from_millis((*ms).max(0) as u64)),
                    _ => {
                        return Some(Err(no(
                            "La espera de canal.recibir() son milisegundos enteros".into(),
                        )))
                    }
                };
                match c.receive(limit) {
                    Received::Value(v) => Ok(v.value()),
                    Received::Closed => Ok(Value::Void),
                    Received::TimedOut => Err(no("No llegó nada al canal a tiempo".into())),
                }
            }
            ("canal.cerrar", [Value::Channel(c)]) => {
                c.close();
                Ok(Value::Void)
            }
            ("canal.turno", [Value::Text(name), action]) => {
                let _turn = Turn::take(name);
                self.invoke_value(action, Vec::new(), span)
            }
            _ => return None,
        })
    }

    /// `http.stream(metodo, url, opciones, al_recibir)`
    fn http_stream(&mut self, args: &[Value], span: Span) -> Res<Value> {
        let (method, url, options, action) = match args {
            [Value::Text(m), Value::Text(u), Value::Map(o), rest @ ..] => (m, u, o, rest.first()),
            _ => return Err(fail("http.stream() requiere un método, una dirección y un mapa de opciones", span)),
        };
        let option = |key: &str| options.borrow().get(key).cloned();
        let timeout = match option("timeout") {
            Some(Value::Int(n)) => Some(n as f64),
            Some(Value::Float(n)) => Some(n),
            _ => None,
        };
        let action = action.filter(|a| !matches!(a, Value::Void)).cloned();
        let mut on_line = |line: String| -> Res<bool> {
            let action = action.as_ref().expect("only used with an action");
            let answer = self.apply(action, Value::text(line), span)?;
            Ok(!matches!(answer, Value::Bool(false)))
        };
        let on_line: Option<&mut dyn FnMut(String) -> Res<bool>> =
            if action.is_some() { Some(&mut on_line) } else { None };
        let reply = crate::http::stream(
            method,
            url,
            option("body").as_ref(),
            option("headers").as_ref(),
            timeout,
            on_line,
        );
        match reply {
            Ok(reply) => reply.map(crate::http::Reply::into_value),
            Err(e) => Err(fail(format!("http.stream('{}') falló: {}", url, e), span)),
        }
    }

    /// Calls an action with one argument.
    fn apply(&mut self, action: &Value, v: Value, span: Span) -> Res<Value> {
        self.stack.push(v);
        self.invoke(action, 1, &span)
    }

    fn joined(&mut self, args: &[Value], span: Span) -> Res<String> {
        let mut out = String::new();
        for (i, v) in args.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            out.push_str(&self.show(v, span)?);
        }
        Ok(out)
    }

    fn format_value(&mut self, v: &Value, spec: &Text, span: Span) -> Res<Value> {
        let format = umbrix_ast::format::parse(spec).ok_or_else(|| {
            let mut e = fail(format!("Formato desconocido '{}'", spec), span);
            e.hint = Some(umbrix_ast::format::HELP.into());
            e
        })?;
        Ok(Value::text(match v {
            Value::Int(n) => format.number(*n as f64, Some(*n)),
            Value::Float(n) => format.number(*n, None),
            // A shape may know how to follow a format, like the ones of std/decimal.
            Value::Shape(s) if s.def.method_named(["con_formato", "to_format"]).is_some() => {
                let name = Text::from(
                    if s.def.method(&Text::from("con_formato")).is_some() {
                        "con_formato"
                    } else {
                        "to_format"
                    },
                );
                let action = s.def.method(&name).cloned().expect("just checked");
                let bound = Value::Action(std::rc::Rc::new(crate::value::Closure {
                    proto: action,
                    upvalues: std::rc::Rc::from([]),
                    this: Some(v.clone()),
                }));
                let args = vec![Value::Text(spec.clone())];
                let text = self.invoke_value(&bound, args, span)?;
                self.show(&text, span)?
            }
            other => format.text(&self.show(other, span)?),
        }))
    }

    fn sum(&mut self, items: &[Value], span: Span) -> Res<Value> {
        let mut total = Value::Int(0);
        for (i, v) in items.iter().enumerate() {
            total = match (&total, v) {
                (Value::Int(a), Value::Int(b)) => Value::Int(
                    a.checked_add(*b)
                        .ok_or_else(|| too_big(format!("{} + {}", a, b), span))?,
                ),
                (_, Value::Shape(_)) if i == 0 => v.clone(),
                (_, Value::Int(_) | Value::Float(_) | Value::Shape(_)) => {
                    let total = std::mem::replace(&mut total, Value::Void);
                    self.binary(umbrix_ast::BinaryOp::Add, total, v.clone(), span)?
                }
                _ => {
                    return Err(fail(
                        format!("sum() no puede sumar '{}'", v.type_name()),
                        span,
                    ))
                }
            };
        }
        Ok(total)
    }

    /// Sorts by key, keeping the original order of equal ones.
    fn sort(&mut self, items: Vec<(Value, Value)>, span: Span) -> Res<Value> {
        let has_order = |v: &Value| match v {
            Value::Shape(s) => s.def.method_named(["comparar", "compare"]).is_some(),
            _ => false,
        };
        if !items.iter().any(|(k, _)| has_order(k)) {
            return collections::sort_by_keys(items)
                .map(Value::list)
                .map_err(|e| fail(e, span));
        }
        // The order runs code that may fail, so it cannot be handed to `sort_by`.
        let mut sorted = items;
        let mut width = 1;
        while width < sorted.len() {
            let mut merged = Vec::with_capacity(sorted.len());
            for pair in sorted.chunks(width * 2) {
                let (left, right) = pair.split_at(width.min(pair.len()));
                let (mut i, mut j) = (0, 0);
                while i < left.len() && j < right.len() {
                    let order = self.order(&right[j].0, &left[i].0, span)?.ok_or_else(|| {
                        fail(
                            format!(
                                "No se pueden ordenar juntos '{}' y '{}'",
                                left[i].0.type_name(),
                                right[j].0.type_name()
                            ),
                            span,
                        )
                    })?;
                    if order == Ordering::Less {
                        merged.push(right[j].clone());
                        j += 1;
                    } else {
                        merged.push(left[i].clone());
                        i += 1;
                    }
                }
                merged.extend_from_slice(&left[i..]);
                merged.extend_from_slice(&right[j..]);
            }
            sorted = merged;
            width *= 2;
        }
        Ok(Value::list(sorted.into_iter().map(|(_, v)| v).collect()))
    }
}

/// A number that only this list, map, structure or action has while it exists. 0 for the values
/// that are compared by what they say, like a number or a text.
fn identity(value: &Value) -> i64 {
    fn place<T: ?Sized>(kept: &std::rc::Rc<T>) -> i64 {
        std::rc::Rc::as_ptr(kept) as *const () as i64
    }
    match value {
        Value::Bytes(v) => place(v),
        Value::List(v) => place(v),
        Value::Map(v) => place(v),
        Value::Shape(v) => place(v),
        Value::Action(v) => place(v),
        _ => 0,
    }
}

/// What `umbrix.firma` tells of an action.
fn describe_action(proto: &crate::ir::Proto) -> Value {
    let params = proto.params.iter().skip(usize::from(proto.is_method)).map(|p| {
        let ty = p.ty.as_ref().map_or("any".to_string(), |t| crate::link::plain_name(&t.to_string()));
        Value::map(crate::value_map::ValueMap::from([
            ("nombre", Value::Text(p.name.clone())),
            ("tipo", Value::text(ty)),
            ("opcional", Value::Bool(p.default.is_some())),
        ]))
    });
    Value::map(crate::value_map::ValueMap::from([
        ("nombre", Value::Text(proto.name.clone())),
        ("parametros", Value::list(params.collect())),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_stop_where_they_should() {
        let range = |args: &[Value]| Numbers::new(args).unwrap().collect::<Vec<i64>>();
        let int = Value::Int;
        let yes = || Value::Bool(true);
        assert_eq!(range(&[int(0), int(3)]), [0, 1, 2]);
        assert_eq!(range(&[int(3), int(0)]), [] as [i64; 0]);
        assert_eq!(range(&[int(0), int(10), int(4)]), [0, 4, 8]);
        assert_eq!(range(&[int(0), int(8), int(4), yes()]), [0, 4, 8]);
        assert_eq!(range(&[int(3), int(1), int(-1), yes()]), [3, 2, 1]);
        assert_eq!(range(&[int(5), int(5), int(1), yes()]), [5]);
        assert_eq!(
            range(&[int(i64::MAX - 1), int(i64::MAX)]),
            [i64::MAX - 1]
        );
        assert_eq!(
            range(&[int(i64::MAX - 3), int(i64::MAX), int(2)]),
            [i64::MAX - 3, i64::MAX - 1]
        );
        assert!(Numbers::new(&[int(0), int(1), int(0)]).is_err());
        assert!(Numbers::new(&[int(0), int(i64::MAX)])
            .unwrap()
            .collect_list()
            .is_err());
    }
}
