//! A stable code for every kind of error, so people and tools can look it up with
//! `umbrix explicar U0301`. The table is a text file because the compiler written in
//! Umbrix reads the same one.

use crate::span::{Diagnostic, DiagnosticKind};
use std::sync::OnceLock;

/// The table as written, also a resource of the runtime.
pub const TABLE: &str = include_str!("codigos.txt");

/// What `fallar` gives: an error that the program itself asks for.
pub const ASKED: u16 = 801;
pub const SQLITE: u16 = 822;

struct Rule {
    code: &'static str,
    kinds: &'static str,
    pattern: &'static str,
}

fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        TABLE
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .map(|l| {
                let mut parts = l.splitn(3, '|').map(str::trim);
                let mut next = || parts.next().expect("a line of codigos.txt has three parts");
                Rule {
                    code: next(),
                    kinds: next(),
                    pattern: next(),
                }
            })
            .collect()
    })
}

/// Whether a text is like a pattern, where `…` stands for anything.
pub fn matches(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('…');
    let Some(mut rest) = text.strip_prefix(parts.next().unwrap_or_default()) else {
        return false;
    };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

/// The code of an error by its message.
pub fn find(kind: &DiagnosticKind, message: &str) -> &'static str {
    let letter = match kind {
        DiagnosticKind::LexError => 'l',
        DiagnosticKind::ParseError => 's',
        DiagnosticKind::TypeError => 't',
        DiagnosticKind::RuntimeError => 'e',
    };
    rules()
        .iter()
        .find(|r| r.kinds.contains(letter) && matches(r.pattern, message))
        .map_or("U0000", |r| r.code)
}

/// Every code of the table, without repetitions.
pub fn all() -> Vec<String> {
    let mut out: Vec<String> = rules().iter().map(|r| r.code.to_string()).collect();
    out.push(written(ASKED));
    out.sort_unstable();
    out.dedup();
    out
}

/// `U0301`
fn written(code: u16) -> String {
    format!("U{:04}", code)
}

impl Diagnostic {
    /// `U0301`: what `umbrix explicar` knows this error by.
    pub fn code(&self) -> String {
        match self.known_code {
            0 => find(&self.kind, &self.message).to_string(),
            known => written(known),
        }
    }

    pub fn with_code(mut self, code: u16) -> Self {
        self.known_code = code;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first text of every call that makes an error, with its gaps filled.
    fn messages(source: &str) -> Vec<String> {
        let mut out = Vec::new();
        for call in ["Diagnostic::new(", ".error(", "fail(", "fail_with(", "runtime_error("] {
            for (at, _) in source.match_indices(call) {
                let mut rest = source[at + call.len()..].trim_start();
                for skipped in ["DiagnosticKind::", "e,", "format!(", "&format!("] {
                    if let Some(after) = rest.strip_prefix(skipped) {
                        rest = after;
                        if skipped == "DiagnosticKind::" {
                            rest = rest.split_once(',').map_or("", |(_, r)| r);
                        }
                        rest = rest.trim_start();
                    }
                }
                let Some(text) = rest.strip_prefix('"') else {
                    continue;
                };
                let text = text.replace("\\\"", "“");
                let text = text.split('"').next().unwrap_or_default().replace('“', "\"");
                // The beginning is in a variable.
                if text.starts_with("{}, ") || text.starts_with("{} debe ser") {
                    continue;
                }
                let text = text.replace("a {} de", "a una lista de");
                let mut parts = text.split('{');
                let mut filled = parts.next().unwrap_or_default().to_string();
                for part in parts {
                    filled.push('x');
                    filled.push_str(part.split_once('}').map_or("", |(_, r)| r));
                }
                out.push(filled);
            }
        }
        out
    }

    #[test]
    fn every_error_of_the_language_has_a_code() {
        use DiagnosticKind::*;
        let (mut count, mut missing) = (0, Vec::new());
        for (file, kind) in [
            ("umbrix-lexer/src/lib.rs", LexError),
            ("umbrix-parser/src/lib.rs", ParseError),
            ("umbrix-parser/src/pattern.rs", ParseError),
            ("umbrix-typecheck/src/calls.rs", TypeError),
            ("umbrix-typecheck/src/exprs.rs", TypeError),
            ("umbrix-typecheck/src/lib.rs", TypeError),
            ("umbrix-typecheck/src/patterns.rs", TypeError),
            ("umbrix-typecheck/src/stmts.rs", TypeError),
            ("umbrix-eval/src/link.rs", TypeError),
        ] {
            let path = format!("{}/../{}", env!("CARGO_MANIFEST_DIR"), file);
            let source = std::fs::read_to_string(path).unwrap();
            let code = source.split("#[cfg(test)]").next().unwrap();
            for message in messages(code) {
                count += 1;
                if find(&kind, &message) == "U0000" {
                    missing.push(message);
                }
            }
        }
        assert!(count > 100, "{count}");
        assert!(missing.is_empty(), "agrégalos a codigos.txt: {missing:#?}");
    }

    #[test]
    fn patterns_accept_anything_in_their_gaps() {
        for (pattern, text, expected) in [
            ("División por cero", "División por cero", true),
            ("División por cero", "División por cero.", false),
            ("Se esperaba …", "Se esperaba ','", true),
            ("… está repetido", "El campo 'x' está repetido", true),
            ("… está repetido", "El campo 'x' está repetido en 'P'", false),
            ("'…' es una …, no", "'P' es una estructura, no", true),
            ("a…b…b", "ab", false),
            ("…", "", true),
        ] {
            assert_eq!(matches(pattern, text), expected, "{pattern} / {text}");
        }
    }

    #[test]
    fn the_table_is_well_formed() {
        for rule in rules() {
            assert!(rule.code.len() == 5 && rule.code.starts_with('U'), "{}", rule.code);
            assert!(rule.kinds.chars().all(|c| "lste".contains(c)), "{}", rule.pattern);
        }
        // A general rule never hides one that comes after it.
        for rule in rules() {
            let example = rule.pattern.replace('…', "x");
            for letter in rule.kinds.chars() {
                let first = rules()
                    .iter()
                    .position(|r| r.kinds.contains(letter) && matches(r.pattern, &example));
                let first = &rules()[first.unwrap()];
                assert!(
                    first.code == rule.code,
                    "'{}' ({}) queda tapado por '{}' ({})",
                    rule.pattern, rule.code, first.pattern, first.code
                );
            }
        }
    }
}
