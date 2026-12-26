//! The errors shown while typing: the ones of `umbrix check`, and what is not used.

use super::analysis::Analysis;
use super::json;
use super::text::Source;
use super::{guarded, Server};
use std::collections::HashSet;
use std::ops::Range;
use umbrix_ast::visit::uses_in;
use umbrix_ast::Diagnostic;
use umbrix_eval::modules::plain_name;
use umbrix_eval::Value;

const STRICT: &str = "[strict] ";
const ERROR: usize = 1;
const HINT: usize = 4;
/// Editors show it faded.
const UNNECESSARY: usize = 1;

impl Server {
    /// The errors of every document that changed.
    pub fn show_errors(&mut self) -> Vec<Value> {
        let mut pending: Vec<String> = Vec::new();
        for document in self.documents.values_mut().filter(|d| d.pending) {
            document.pending = false;
            pending.push(document.uri.clone());
        }
        pending.sort();
        let mut out = Vec::new();
        for uri in pending {
            let found = guarded(|| {
                let analysis = self.analysis(&uri);
                Ok(analysis.map_or(Vec::new(), |a| self.errors_of(&a)))
            });
            if let (Ok(errors), Some(document)) = (found, self.documents.get(&uri)) {
                out.push(message(&uri, document.version.clone(), errors));
            }
        }
        out
    }

    fn errors_of(&self, analysis: &Analysis) -> Vec<Value> {
        let source = &analysis.main().source;
        // Another file may use the variables that are outside every block.
        let is_global = |d: &Diagnostic| {
            let mut stmts = analysis.project.main.stmts.iter();
            stmts.any(|s| s.span.start == d.span.start)
        };
        let mut out = Vec::new();
        for d in &analysis.errors {
            let strict = d.message.strip_prefix(STRICT);
            if d.span.file != 0 {
                if strict.is_none() {
                    out.push(self.error_elsewhere(analysis, d));
                }
                continue;
            }
            // Asking for the type of every parameter is for 'umbrix lint'.
            if strict.is_some_and(|m| m.contains("anotación") || is_global(d)) {
                continue;
            }
            let severity = if strict.is_some() { HINT } else { ERROR };
            let item = entry(range(source, d), severity, d, describe(d));
            if strict.is_some_and(|m| m.contains("no utilizada") || m.contains("nunca se ejecuta"))
            {
                json::set(&item, "tags", json::list([json::int(UNNECESSARY)]));
            }
            out.push(item);
        }
        out
    }

    /// An error in an imported file, shown where the import is.
    fn error_elsewhere(&self, analysis: &Analysis, d: &Diagnostic) -> Value {
        let source = &analysis.main().source;
        let import = uses_in(&analysis.project.main.stmts)
            .into_iter()
            .find(|(path, _)| {
                let first = analysis.project.imported(0, path);
                first.is_some_and(|f| reaches(analysis, f, d.span.file, &mut HashSet::new()))
            });
        let at = import.map_or(0..0, |(_, span)| span.start..span.end);
        let place = source.write_range(at.start, at.end);
        let Some(file) = analysis.file(d.span.file) else {
            return entry(place, ERROR, d, describe(d));
        };
        let (line, _) = file.source.position(d.span.start);
        let name = file.path.file_name().unwrap_or_default().to_string_lossy();
        let text = format!("En {}, línea {}: {}", name, line + 1, describe(d));
        let location = json::object([
            ("uri", json::text(self.uri_of(&file.path))),
            ("range", range(&file.source, d)),
        ]);
        let related = json::object([
            ("location", location),
            ("message", json::text(plain_name(&d.message))),
        ]);
        let item = entry(place, ERROR, d, text);
        json::set(&item, "relatedInformation", json::list([related]));
        item
    }
}

/// Whether file `from` imports file `to`, directly or not.
fn reaches(analysis: &Analysis, from: u32, to: u32, seen: &mut HashSet<u32>) -> bool {
    if from == to {
        return true;
    }
    if !seen.insert(from) {
        return false;
    }
    let module = analysis.project.modules.iter().find(|m| m.file == from);
    let uses = module.map(|m| uses_in(&m.program.stmts)).unwrap_or_default();
    uses.iter().any(|(path, _)| {
        let next = analysis.project.imported(from, path);
        next.is_some_and(|f| reaches(analysis, f, to, seen))
    })
}

fn entry(range: Value, severity: usize, d: &Diagnostic, message: String) -> Value {
    json::object([
        ("range", range),
        ("severity", json::int(severity)),
        ("source", json::text("umbrix")),
        ("code", json::text(d.code())),
        ("message", json::text(message)),
    ])
}

pub fn message(uri: &str, version: Value, errors: Vec<Value>) -> Value {
    let params = json::object([
        ("uri", json::text(uri)),
        ("diagnostics", json::list(errors)),
    ]);
    if !matches!(version, Value::Void) {
        json::set(&params, "version", version);
    }
    json::object([
        ("jsonrpc", json::text("2.0")),
        ("method", json::text("textDocument/publishDiagnostics")),
        ("params", params),
    ])
}

/// The error as a person reads it, with its advice.
fn describe(d: &Diagnostic) -> String {
    let message = d.message.strip_prefix(STRICT).unwrap_or(&d.message);
    plain_name(&match &d.hint {
        Some(hint) => format!("{}\n{}", message, hint),
        None => message.to_string(),
    })
}

/// Where to underline an error: only its first line, and never nothing.
pub fn marked(source: &Source, d: &Diagnostic) -> Range<usize> {
    let text = source.as_str();
    let mut start = d.span.start.min(text.len());
    let number = source.line_of(start);
    let line_end = source.line_start(number) + source.line(number).len();
    let mut end = d.span.end.min(line_end);
    if end <= start {
        end = source.word_at(start).end;
    }
    if end <= start {
        // Something is missing here: the last thing written before it.
        let before = text[..start].trim_end();
        let last = before.chars().next_back().map_or(0, char::len_utf8);
        (start, end) = (before.len() - last, before.len());
    }
    start..end
}

pub fn range(source: &Source, d: &Diagnostic) -> Value {
    let at = marked(source, d);
    source.write_range(at.start, at.end)
}
