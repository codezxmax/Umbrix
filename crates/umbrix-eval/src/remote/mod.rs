//! Libraries of other languages as if they were modules: `usar python "numpy" como np`.
//!
//! One process per language stays open while the program runs. Plain data is copied both
//! ways; everything else stays on its side, and the program holds a reference to it. A
//! message asks for one thing (`get`, `call`, `index`...) and waits for its answer. In the
//! middle, the other side may ask to run an action of the program, which may use the
//! library again: the messages are always nested, never mixed.
//!
//! In a chain like `f.read().decode()` the steps in the middle stay on the other side, so
//! what each one gives keeps the methods it has there.

mod process;
mod wire;

use crate::clib;
use crate::exec::{fail, Fail, Res};
use crate::snapshot::Snapshot;
use crate::text::Text;
use crate::value::Value;
use crate::value_map::ValueMap;
use crate::Interpreter;
use process::{Call, Connection, Heard};
use std::fmt;
use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use umbrix_ast::{BinaryOp, Span};
use wire::{write_text, Decoder};

pub use process::{library_program, Bridges, Lang};

/// Failures of actions called by libraries that are remembered, to show the original one.
const REMEMBERED: usize = 16;

/// Something that belongs to another language.
pub enum Remote {
    Object {
        connection: Arc<Connection>,
        id: u64,
        /// Its class on the other side.
        class: Text,
    },
    /// Data that the other side receives with another type: `externo.tupla([1, 2])`.
    Typed {
        kind: &'static str,
        value: Snapshot,
    },
    /// An address given by a C function.
    Pointer { address: usize },
}

impl Drop for Remote {
    fn drop(&mut self) {
        if let Self::Object { connection, id, .. } = self {
            connection.forget(*id);
        }
    }
}

impl Remote {
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Object { connection: a, id: x, .. }, Self::Object { connection: b, id: y, .. }) => {
                Arc::ptr_eq(a, b) && x == y
            }
            (Self::Pointer { address: a }, Self::Pointer { address: b }) => a == b,
            _ => std::ptr::eq(self, other),
        }
    }

    /// Why it cannot be written as JSON.
    pub fn not_data(&self) -> String {
        match self {
            Self::Object { connection, .. } => format!(
                "Un objeto de {} no se puede convertir a JSON. Cópialo antes con externo.valor(x)",
                connection.lang.title()
            ),
            _ => format!("'{}' no se puede convertir a JSON", self),
        }
    }
}

impl fmt::Display for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Object { connection, class, .. } => write!(f, "<{}: {}>", connection.lang.title(), class),
            Self::Typed { kind, .. } => write!(f, "<{}>", kind),
            Self::Pointer { .. } => f.write_str("<puntero>"),
        }
    }
}

impl fmt::Debug for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self)
    }
}

/// An action that a library received and may call.
pub struct LentAction {
    number: u64,
    action: Value,
    /// Times it was handed over and not released.
    times: usize,
}

/// What the interpreter of each task keeps about other languages.
#[derive(Default)]
pub struct Lent {
    actions: Vec<LentAction>,
    failures: Vec<(u64, Fail)>,
    /// What a library printed without ending the line, while output is being captured.
    line: String,
}

/// The object of the other side in a value.
pub(crate) fn object(v: &Value) -> Option<(&Arc<Connection>, u64)> {
    match v {
        Value::Remote(r) => match &**r {
            Remote::Object { connection, id, .. } => Some((connection, *id)),
            _ => None,
        },
        _ => None,
    }
}

fn next_number() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

impl Interpreter {
    // ---------- Conversation ----------

    /// Asks for something and waits for the answer. Nothing when an iterator ends.
    fn ask(&mut self, to: &Arc<Connection>, op: &str, args: &str, span: Span) -> Res<Option<Value>> {
        let call = to.enter();
        call.send(op, args).map_err(|e| fail(e, span))?;
        loop {
            let message = match call.receive().map_err(|e| fail(e, span))? {
                Heard::Message(m) => m,
                Heard::Noise(bytes) => {
                    self.library_says(&String::from_utf8_lossy(&bytes));
                    continue;
                }
                Heard::End => unreachable!("the end is an error"),
            };
            if let Some(answer) = self.attend(&call, &message, span)? {
                self.end_library_line();
                return answer.map(Some).or_else(|end| end.map_or(Ok(None), Err));
            }
        }
    }

    /// Attends a message. The answer to the question, if it is that: a value, an error or
    /// the end of an iterator.
    fn attend(
        &mut self,
        call: &Call,
        message: &[u8],
        span: Span,
    ) -> Res<Option<Result<Value, Option<Fail>>>> {
        let broken = |e: String| fail(e, span);
        let from = &call.connection;
        let mut read = Decoder::new(message, from);
        read.expect("[").map_err(broken)?;
        let kind = read.text().map_err(broken)?;
        let next = |read: &mut Decoder| read.expect(",").map_err(broken);
        match kind.as_str() {
            "ok" => {
                next(&mut read)?;
                return read.value().map(|v| Some(Ok(v))).map_err(broken);
            }
            "end" => return Ok(Some(Err(None))),
            "out" => {
                next(&mut read)?;
                let text = read.text().map_err(broken)?;
                self.library_says(&text);
            }
            "free" => {
                next(&mut read)?;
                for number in read.items().map_err(broken)? {
                    if let Value::Int(n) = number {
                        self.take_back(n as u64);
                    }
                }
            }
            "call" => {
                next(&mut read)?;
                let number = read.integer().map_err(broken)? as u64;
                next(&mut read)?;
                let args = read.items().map_err(broken)?;
                next(&mut read)?;
                let named = read.fields().map_err(broken)?;
                self.library_calls(call, number, args, named, span)?;
            }
            "err" => {
                next(&mut read)?;
                return self.read_error(read, from.lang, &from.program, span).map(|e| Some(Err(Some(e)))).map_err(broken);
            }
            _ => return Err(broken(format!("{} respondió algo que no se entiende", from.lang.title()))),
        }
        Ok(None)
    }

    fn read_error(&mut self, mut read: Decoder, lang: Lang, program: &str, span: Span) -> Result<Fail, String> {
        let message = read.maybe_text()?;
        read.expect(",")?;
        let file = read.maybe_text()?;
        read.expect(",")?;
        let line = match read.value()? {
            Value::Int(n) => n,
            _ => 0,
        };
        read.expect(",")?;
        let number = read.integer()? as u64;
        read.expect(",")?;
        let missing = read.maybe_text()?;
        read.expect(",")?;
        let own = matches!(read.value()?, Value::Bool(true));
        // The failure of an action of the program that went through the library.
        if let Some(at) = self.lent.failures.iter().position(|(n, _)| *n == number) {
            return Ok(self.lent.failures.swap_remove(at).1);
        }
        if own {
            return Ok(fail(message, span));
        }
        if !missing.is_empty() {
            return Ok(fail(missing_library(lang, &missing, program), span));
        }
        let place = match file.is_empty() {
            true => String::new(),
            false => format!(" ({}, línea {})", short_path(&file), line),
        };
        Ok(fail(format!("{}: {}{}", lang.title(), message, place), span))
    }

    /// Runs an action of the program for a library, and sends its result.
    fn library_calls(
        &mut self,
        call: &Call,
        number: u64,
        mut args: Vec<Value>,
        named: ValueMap,
        span: Span,
    ) -> Res<()> {
        let to = &call.connection;
        let found = self.lent.actions.iter().find(|l| l.number == number);
        let action = found.map(|l| l.action.clone());
        call.pause();
        let result = match action {
            None => Err(fail("La acción que llamó la biblioteca es de otra tarea en paralelo", span)),
            Some(action) => {
                // JavaScript gives more than what is asked, as in `lista.map(accion)`.
                if to.lang == Lang::Js {
                    args.truncate(accepted(&action));
                }
                let named: Vec<(Text, Value, Span)> =
                    named.iter().map(|(k, v)| (k.clone(), v.clone(), span)).collect();
                self.call_named(&action, args, named, span)
            }
        };
        call.resume();
        let mut out = String::new();
        let result = result.and_then(|v| self.encode(&v, to, &mut out).map_err(|e| fail(e, span)));
        let sent = match result {
            Ok(()) => call.send("ret", &out),
            Err(e) => {
                let number = next_number();
                let mut out = String::new();
                write_text(&e.message, &mut out);
                out.push_str(&format!(",{}", number));
                if self.lent.failures.len() >= REMEMBERED {
                    self.lent.failures.remove(0);
                }
                self.lent.failures.push((number, e));
                call.send("raise", &out)
            }
        };
        sent.map_err(|e| fail(e, span))
    }

    /// Gives a number to an action, so the other side can call it.
    fn lend_action(&mut self, action: &Value) -> u64 {
        let known = self.lent.actions.iter_mut().find(|l| wire::same_action(&l.action, action));
        if let Some(known) = known {
            known.times += 1;
            return known.number;
        }
        let number = next_number();
        self.lent.actions.push(LentAction {
            number,
            action: action.clone(),
            times: 1,
        });
        number
    }

    fn take_back(&mut self, number: u64) {
        if let Some(at) = self.lent.actions.iter().position(|l| l.number == number) {
            self.lent.actions[at].times -= 1;
            if self.lent.actions[at].times == 0 {
                self.lent.actions.swap_remove(at);
            }
        }
    }

    // ---------- What libraries print ----------

    fn library_says(&mut self, text: &str) {
        if self.captured_output.is_none() {
            print!("{}", text);
            let _ = io::stdout().flush();
            return;
        }
        for piece in text.split_inclusive('\n') {
            self.lent.line.push_str(piece);
            if piece.ends_with('\n') {
                self.lent.line.pop();
                self.end_library_line();
            }
        }
    }

    fn end_library_line(&mut self) {
        if !self.lent.line.is_empty() {
            let line = std::mem::take(&mut self.lent.line);
            self.emit_line(&line);
        }
    }

    /// Ends the processes of other languages, showing what they still had to say.
    pub(crate) fn close_bridges(&mut self, lang: Option<Lang>) -> Result<(), String> {
        let bridges = Arc::clone(&self.bridges);
        let closed = bridges.close(lang, |heard| match heard {
            Heard::Noise(bytes) => self.library_says(&String::from_utf8_lossy(&bytes)),
            // Only what it prints matters now: ["out","..."]
            Heard::Message(m) => {
                let text = std::str::from_utf8(&m).unwrap_or_default();
                if let Some(rest) = text.strip_prefix("[\"out\",") {
                    let rest = rest.strip_suffix(']').unwrap_or(rest);
                    if let Ok(Value::Text(said)) = crate::stdlib::parse_json(rest, Span::default()) {
                        self.library_says(&said);
                    }
                }
            }
            Heard::End => {}
        });
        self.end_library_line();
        closed
    }

    // ---------- What a program does with an object ----------

    fn ask_with(
        &mut self,
        to: &Arc<Connection>,
        op: &str,
        values: &[&Value],
        more: &str,
        span: Span,
    ) -> Res<Option<Value>> {
        let mut args = String::new();
        for (i, v) in values.iter().enumerate() {
            if i > 0 {
                args.push(',');
            }
            self.encode(v, to, &mut args).map_err(|e| fail(e, span))?;
        }
        args.push_str(more);
        self.ask(to, op, &args, span)
    }

    fn about(&mut self, this: &Value, op: &str, span: Span) -> Res<Value> {
        let to = Arc::clone(object(this).expect("only for objects").0);
        self.ask_with(&to, op, &[this], "", span).map(|v| v.unwrap_or(Value::Void))
    }

    /// A field. With `kept` it stays on the other side even if it is plain data.
    pub(crate) fn remote_get(&mut self, this: &Value, name: &str, optional: bool, kept: bool, span: Span) -> Res<Value> {
        let to = Arc::clone(object(this).expect("only for objects").0);
        let mut more = String::from(",");
        write_text(name, &mut more);
        more.push_str(&format!(",{},{}", optional, kept));
        self.ask_with(&to, "get", &[this], &more, span).map(|v| v.unwrap_or(Value::Void))
    }

    /// Calls an object, or one of its methods.
    pub(crate) fn remote_call(
        &mut self,
        this: &Value,
        method: Option<&str>,
        args: &[Value],
        named: &[(Text, Value, Span)],
        kept: bool,
        span: Span,
    ) -> Res<Value> {
        let to = Arc::clone(object(this).expect("only for objects").0);
        let mut more = String::from(",");
        match method {
            Some(name) => write_text(name, &mut more),
            None => more.push_str("null"),
        }
        more.push(',');
        more.push_str(&self.encode_all(args, &to).map_err(|e| fail(e, span))?);
        more.push_str(",{");
        for (i, (name, v, _)) in named.iter().enumerate() {
            if i > 0 {
                more.push(',');
            }
            write_text(name, &mut more);
            more.push(':');
            self.encode(v, &to, &mut more).map_err(|e| fail(e, span))?;
        }
        more.push_str(&format!("}},{}", kept));
        self.ask_with(&to, "call", &[this], &more, span).map(|v| v.unwrap_or(Value::Void))
    }

    pub(crate) fn remote_index(&mut self, this: &Value, at: &Value, kept: bool, span: Span) -> Res<Value> {
        let to = Arc::clone(object(this).expect("only for objects").0);
        let more = format!(",{}", kept);
        self.ask_with(&to, "index", &[this, at], &more, span).map(|v| v.unwrap_or(Value::Void))
    }

    pub(crate) fn remote_put(&mut self, this: &Value, at: &Value, v: &Value, span: Span) -> Res<()> {
        let to = Arc::clone(object(this).expect("only for objects").0);
        self.ask_with(&to, "put", &[this, at, v], "", span).map(|_| ())
    }

    pub(crate) fn remote_set(&mut self, this: &Value, name: &str, v: &Value, span: Span) -> Res<()> {
        let to = Arc::clone(object(this).expect("only for objects").0);
        self.ask_with(&to, "set", &[this, &Value::text(name), v], "", span).map(|_| ())
    }

    /// `a + b` when one of them is an object of another language.
    pub(crate) fn remote_binary(&mut self, op: BinaryOp, a: &Value, b: &Value, span: Span) -> Res<Value> {
        let (to, _) = object(a).or_else(|| object(b)).expect("one of them is an object");
        let to = Arc::clone(to);
        let symbol = match op {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Mod => "%",
            BinaryOp::Eq => "==",
            BinaryOp::Neq => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Lte => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Gte => ">=",
            _ => return Err(fail("Este operador no sirve con objetos de otro lenguaje", span)),
        };
        self.ask_with(&to, "op", &[&Value::text(symbol), a, b], "", span)
            .map(|v| v.unwrap_or(Value::Void))
    }

    pub(crate) fn remote_negate(&mut self, this: &Value, span: Span) -> Res<Value> {
        self.about(this, "neg", span)
    }

    pub(crate) fn remote_text(&mut self, this: &Value, span: Span) -> Res<String> {
        self.about(this, "text", span).map(|v| v.to_string())
    }

    /// An iterator of the other side, over the elements or over `[clave, valor]`.
    pub(crate) fn remote_iter(&mut self, this: &Value, pairs: bool, span: Span) -> Res<Value> {
        self.about(this, if pairs { "pairs" } else { "iter" }, span)
    }

    pub(crate) fn remote_next(&mut self, iterator: &Value, span: Span) -> Res<Option<Value>> {
        let to = Arc::clone(object(iterator).expect("only for objects").0);
        self.ask_with(&to, "next", &[iterator], "", span)
    }

    // ---------- Natives ----------

    /// Natives that accept objects of other languages, and the ones of `externo`.
    pub(crate) fn call_remote(&mut self, name: &str, args: &[Value], span: Span) -> Option<Res<Value>> {
        let typed = |kind, value: &Value| {
            Ok(Value::Remote(Arc::new(Remote::Typed {
                kind,
                value: Snapshot::of(value),
            })))
        };
        let no = |message: &str| Some(Err(fail(message, span)));
        Some(match (name, args) {
            ("len" | "int" | "float", [x]) if object(x).is_some() => self.about(x, name, span),
            ("contains", [x, v]) if object(x).is_some() => {
                let to = Arc::clone(object(x).expect("just checked").0);
                self.ask_with(&to, "in", &[x, v], "", span).map(|v| v.unwrap_or(Value::Void))
            }
            ("__externo" | "externo.modulo", [Value::Text(lang), Value::Text(name)]) => {
                self.import_library(lang, name, span)
            }
            ("externo.codigo", [Value::Text(lang), Value::Text(code)]) => {
                let mut arg = String::new();
                write_text(code, &mut arg);
                self.open_bridge(lang, span)
                    .and_then(|to| self.ask(&to, "code", &arg, span))
                    .map(|v| v.unwrap_or(Value::Void))
            }
            ("externo.valor", [Value::Remote(r)]) => match &**r {
                Remote::Object { .. } => self.about(&args[0], "copy", span),
                Remote::Typed { value, .. } => Ok(value.value()),
                Remote::Pointer { .. } => return no("Un puntero de C no tiene un valor que copiar"),
            },
            ("externo.valor", [other]) => Ok(other.clone()),
            ("externo.tupla", [Value::List(_)]) => typed("tupla", &args[0]),
            ("externo.conjunto", [Value::List(_)]) => typed("conjunto", &args[0]),
            ("externo.fecha", [Value::Text(_) | Value::Int(_)]) => typed("fecha", &args[0]),
            ("externo.corte", [from, rest @ ..]) if rest.len() <= 2 => {
                let mut limits = vec![from.clone()];
                limits.extend(rest.iter().cloned());
                limits.resize(3, Value::Void);
                typed("corte", &Value::list(limits))
            }
            ("__externo_c", [Value::Text(library), Value::Text(symbol), Value::Text(signature), Value::List(args)]) => {
                let args = args.borrow().clone();
                clib::run(library, symbol, signature, &args, &self.base_dir).map_err(|e| fail(e, span))
            }
            ("externo.texto", [Value::List(bytes)]) => {
                clib::text_of(&bytes.borrow()).map_err(|e| fail(e, span))
            }
            ("externo.texto", [Value::Bytes(bytes)]) => {
                clib::text_until_zero(&bytes.borrow()).map_err(|e| fail(e, span))
            }
            ("externo.cerrar", [Value::Text(lang)]) => match Lang::named(lang) {
                Some(lang) => self
                    .close_bridges(Some(lang))
                    .map(|_| Value::Void)
                    .map_err(|e| fail(e, span)),
                None => return Some(Err(unknown_language(lang, span))),
            },
            _ => return None,
        })
    }

    fn open_bridge(&mut self, lang: &str, span: Span) -> Res<Arc<Connection>> {
        let lang = Lang::named(lang).ok_or_else(|| unknown_language(lang, span))?;
        self.bridges.get(lang, &self.base_dir).map_err(|e| fail(e, span))
    }

    fn import_library(&mut self, lang: &str, name: &str, span: Span) -> Res<Value> {
        let known = Lang::named(lang).ok_or_else(|| unknown_language(lang, span))?;
        if !is_library_name(known, name) {
            return Err(fail(
                format!(
                    "'{}' no es el nombre de una biblioteca de {}. Para usar un archivo tuyo escribe su ruta: \"./{}\"",
                    name,
                    known.title(),
                    if known == Lang::Python { "util.py" } else { "util.js" }
                ),
                span,
            ));
        }
        let to = self.open_bridge(lang, span)?;
        let mut arg = String::new();
        write_text(name, &mut arg);
        self.ask(&to, "import", &arg, span).map(|v| v.unwrap_or(Value::Void))
    }
}

fn unknown_language(lang: &str, span: Span) -> Fail {
    fail(
        format!("Umbrix no sabe usar bibliotecas de '{}'. Puede con \"python\" y \"js\"", lang),
        span,
    )
}

/// Names of modules, or the path of a file that starts with `./` or `../`.
fn is_library_name(lang: Lang, name: &str) -> bool {
    if name.starts_with("./") || name.starts_with("../") {
        return !name.contains('\0');
    }
    let word = |s: &str| {
        s.starts_with(|c: char| c.is_alphabetic() || c == '_') && s.chars().all(|c| c.is_alphanumeric() || c == '_')
    };
    match lang {
        Lang::Python => name.split('.').all(word),
        Lang::Js => {
            let part = |s: &str| {
                !s.is_empty()
                    && !s.starts_with('.')
                    && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            };
            let plain = name.strip_prefix("node:").or(name.strip_prefix('@')).unwrap_or(name);
            plain.split('/').all(part)
        }
    }
}

/// How many arguments an action takes.
fn accepted(action: &Value) -> usize {
    match action {
        Value::Action(c) => c.proto.params.len() - usize::from(c.this.is_some() && c.proto.is_method),
        Value::Constructor(info) => info.fields.len(),
        Value::Builtin(native) => native.accepted(),
        _ => usize::MAX,
    }
}

/// The packages whose name is not the one of the module they bring.
const PACKAGES: &[(&str, &str)] = &[
    ("Crypto", "pycryptodome"),
    ("MySQLdb", "mysqlclient"),
    ("OpenSSL", "pyOpenSSL"),
    ("PIL", "Pillow"),
    ("attr", "attrs"),
    ("bs4", "beautifulsoup4"),
    ("cv2", "opencv-python"),
    ("dateutil", "python-dateutil"),
    ("discord", "discord.py"),
    ("docx", "python-docx"),
    ("dotenv", "python-dotenv"),
    ("fitz", "PyMuPDF"),
    ("git", "GitPython"),
    ("jwt", "PyJWT"),
    ("magic", "python-magic"),
    ("pptx", "python-pptx"),
    ("psycopg2", "psycopg2-binary"),
    ("serial", "pyserial"),
    ("skimage", "scikit-image"),
    ("sklearn", "scikit-learn"),
    ("telegram", "python-telegram-bot"),
    ("usb", "pyusb"),
    ("win32api", "pywin32"),
    ("wx", "wxPython"),
    ("yaml", "PyYAML"),
    ("zmq", "pyzmq"),
];

fn missing_library(lang: Lang, module: &str, program: &str) -> String {
    let first = module.split('.').next().unwrap_or(module);
    let package = match lang {
        Lang::Python => PACKAGES.iter().find(|(m, _)| *m == first).map_or(first, |(_, p)| p),
        Lang::Js => module,
    };
    let direct = match lang {
        Lang::Python => format!("{} -m pip install {}", program, package),
        Lang::Js => format!("npm install {}", package),
    };
    format!(
        "Falta la biblioteca '{}' de {}. Instálala en tu proyecto con: umbrix add {}:{} (o con: {})",
        first_or_scope(lang, module, first),
        lang.title(),
        lang.source(),
        package,
        direct
    )
}

fn first_or_scope<'a>(lang: Lang, module: &'a str, first: &'a str) -> &'a str {
    match lang {
        Lang::Python => first,
        Lang::Js => module,
    }
}

/// A file of a library, from the folder where libraries are.
fn short_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    ["site-packages/", "dist-packages/", "node_modules/"]
        .iter()
        .find_map(|mark| path.rsplit_once(mark).map(|(_, inside)| inside.to_string()))
        .unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_of_libraries_are_imported() {
        for good in ["numpy", "os.path", "_ctypes", "año", "./util.py", "../a b/util.py"] {
            assert!(is_library_name(Lang::Python, good), "{good}");
        }
        for bad in ["", ".", "os.", "a b", "a;b", "/etc/x.py", "a/b", "1a", "-m", "os..path"] {
            assert!(!is_library_name(Lang::Python, bad), "{bad}");
        }
        for good in ["lodash", "@babel/core", "node:fs", "lodash/fp", "date-fns", "globalThis", "./a.js"] {
            assert!(is_library_name(Lang::Js, good), "{good}");
        }
        for bad in ["", "/etc/x", "a/../b", "@/x", "a b", "file:///x", "a//b", "..", ".x"] {
            assert!(!is_library_name(Lang::Js, bad), "{bad}");
        }
    }

    #[test]
    fn the_package_may_have_another_name() {
        let said = missing_library(Lang::Python, "cv2.data", "python3");
        assert!(said.contains("'cv2'") && said.contains("python3 -m pip install opencv-python"), "{said}");
        let said = missing_library(Lang::Js, "@a/b", "node");
        assert!(said.contains("umbrix add node:@a/b") && said.contains("npm install @a/b"), "{said}");
    }

    #[test]
    fn places_in_libraries_are_short() {
        assert_eq!(short_path("/usr/lib/python3/site-packages/numpy/x.py"), "numpy/x.py");
        assert_eq!(short_path(r"C:\p\node_modules\lodash\i.js"), "lodash/i.js");
        assert_eq!(short_path("/casa/util.py"), "/casa/util.py");
    }
}
