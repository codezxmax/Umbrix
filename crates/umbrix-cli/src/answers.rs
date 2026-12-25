//! What `--json` prints: the errors of a command as data, for editors, scripts and
//! assistants. The format is described in `umbrix guia-ia` and does not lose fields: new
//! versions may only add them, or change `esquema`.

use crate::lsp::json::{self, Json};
use crate::lsp::{self, text::Source};
use crate::program::{self, base_dir_of, shown_path};
use std::ops::Range;
use umbrix_ast::Diagnostic;
use umbrix_eval::modules::{plain_name, Sources};
use umbrix_eval::Value;

/// Version of the format.
const SCHEMA: usize = 1;
const STRICT: &str = "[strict] ";
/// More errors than these are the same one many times.
const MAX_ERRORS: usize = 200;
const MAX_SHOWN: usize = 40;

/// A change that corrects an error: a title and what to write in which places of a file.
pub struct Remedy {
    pub title: String,
    pub file: String,
    pub edits: Vec<(Range<usize>, String)>,
    /// The text where those places are.
    pub source: Source,
}

/// Line and column of a byte, from 1. The columns count letters.
fn place(source: &Source, offset: usize) -> (usize, usize) {
    let text = source.as_str();
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let line = source.line_of(offset);
    let before = &text[source.line_start(line)..offset];
    (line + 1, before.chars().count() + 1)
}

fn range(source: &Source, at: Range<usize>) -> [(&'static str, Value); 4] {
    let (line, column) = place(source, at.start);
    let (last_line, last_column) = place(source, at.end.max(at.start));
    [
        ("linea", json::int(line)),
        ("columna", json::int(column)),
        ("fin_linea", json::int(last_line)),
        ("fin_columna", json::int(last_column)),
    ]
}

/// The errors of a program as data, with the changes that correct them.
pub fn errors(found: &[Diagnostic], sources: &Sources) -> Value {
    let found = &found[..found.len().min(MAX_ERRORS)];
    let remedies = lsp::remedies(found, sources);
    json::list(found.iter().zip(remedies).map(|(d, remedies)| error(d, sources, remedies)))
}

fn error(d: &Diagnostic, sources: &Sources, remedies: Vec<Remedy>) -> Value {
    let (name, text) = sources.get(d.span.file).unwrap_or(("", ""));
    let source = Source::new(text.to_string());
    let strict = d.message.strip_prefix(STRICT);
    let out = json::object([
        ("codigo", json::text(d.code())),
        ("gravedad", json::text(if strict.is_some() { "aviso" } else { "error" })),
        ("clase", json::text(d.kind.to_string())),
        ("mensaje", json::text(plain_name(strict.unwrap_or(&d.message)))),
        (
            "ayuda",
            d.hint.as_ref().map_or(Value::Void, |h| json::text(plain_name(h))),
        ),
    ]);
    // Some errors are not in a place of the code, like the ones of a stopped program.
    if d.span.line > 0 {
        json::set(&out, "archivo", json::text(shown_path(name)));
        for (key, value) in range(&source, lsp::marked(&source, d)) {
            json::set(&out, key, value);
        }
    }
    let remedies = remedies.into_iter().map(|r| {
        let changes = r.edits.iter().map(|(at, text)| {
            let change = json::object(range(&r.source, at.clone()));
            json::set(&change, "texto", json::text(text));
            change
        });
        json::object([
            ("titulo", json::text(&r.title)),
            ("archivo", json::text(shown_path(&r.file))),
            ("cambios", json::list(changes)),
        ])
    });
    json::set(&out, "arreglos", json::list(remedies));
    if let Some(trace) = &d.trace {
        let calls = trace.frames.iter().map(|f| {
            let (file, _) = sources.get(f.call.file).unwrap_or(("", ""));
            json::object([
                ("accion", json::text(plain_name(&f.action))),
                ("archivo", json::text(shown_path(file))),
                ("linea", json::int(f.call.line)),
            ])
        });
        json::set(&out, "llamadas", json::list(calls));
    }
    out
}

/// The whole answer of a command.
pub fn answer(command: &str, errors: Value) -> Value {
    json::object([
        ("esquema", json::int(SCHEMA)),
        ("orden", json::text(command)),
        ("ok", Value::Bool(errors.items().is_empty())),
        ("errores", errors),
    ])
}

fn unreadable(path: &str, e: &std::io::Error) -> Value {
    plain_error(&format!("No se pudo leer '{}': {}", path, e))
}

/// An error that is not in the code of a program.
pub fn plain_error(message: &str) -> Value {
    json::object([
        ("codigo", json::text("U0000")),
        ("gravedad", json::text("error")),
        ("clase", json::text("Error")),
        ("mensaje", json::text(message.trim_end())),
        ("ayuda", Value::Void),
        ("arreglos", json::list([])),
    ])
}

/// `umbrix check --json` and `umbrix lint --json`. Returns the exit code.
pub fn check(command: &str, path: &str, strict: bool) -> i32 {
    let mut count = 0;
    let errors = match std::fs::read_to_string(path) {
        Ok(text) => match program::load(path, &text, base_dir_of(path), strict) {
            Ok(_) => json::list([]),
            Err(e) => {
                count = e.errors.len();
                self::errors(&e.errors, &e.sources)
            }
        },
        Err(e) => json::list([unreadable(path, &e)]),
    };
    let answer = answer(command, errors);
    if count > MAX_ERRORS {
        json::set(&answer, "omitidos", json::int(count - MAX_ERRORS));
    }
    println!("{}", json::write(&answer));
    i32::from(!answer.at("ok").is_true())
}

/// The same errors, as a person reads them and with their corrections.
pub fn errors_as_text(found: &[Diagnostic], sources: &Sources) -> String {
    let mut out = String::new();
    let shown = &found[..found.len().min(MAX_SHOWN)];
    for (d, remedies) in shown.iter().zip(lsp::remedies(shown, sources)) {
        out.push_str(&sources.format(d));
        for remedy in remedies {
            for (at, text) in &remedy.edits {
                let (line, column) = place(&remedy.source, at.start);
                let old = remedy.source.as_str().get(at.clone()).unwrap_or_default();
                out.push_str(&format!(
                    "  arreglo: {} (línea {}, columna {}: `{}` -> `{}`)\n",
                    remedy.title,
                    line,
                    column,
                    old,
                    text.trim_end()
                ));
            }
        }
        out.push('\n');
    }
    if found.len() > shown.len() {
        out.push_str(&format!("... y {} errores más", found.len() - shown.len()));
    }
    out.trim_end().to_string()
}

/// `umbrix run --json`: what the program shows goes to the standard output as always, and
/// the answer is the last line of the standard error. Returns the exit code.
pub fn run(path: &str) -> i32 {
    let finish = |errors: Value| {
        eprintln!("{}", json::write(&answer("run", errors)));
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => {
            finish(json::list([unreadable(path, &e)]));
            return 1;
        }
    };
    let project = match program::load(path, &text, base_dir_of(path), false) {
        Ok(project) => project,
        Err(e) => {
            finish(errors(&e.errors, &e.sources));
            return 1;
        }
    };
    let mut found = None;
    let code = program::run_with(path, &project, |_| {}, |d, sources| {
        let mut list = vec![d.clone()];
        umbrix_eval::foreign::advise(&mut list, sources);
        found = Some(errors(&list, sources));
    });
    finish(found.unwrap_or_else(|| json::list([])));
    code
}
