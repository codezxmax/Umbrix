//! Recognizes in the line of an error what people and assistants write out of habit from
//! other languages, and says how it is written in Umbrix. The rules are in `ajeno.txt`.

use crate::modules::Sources;
use crate::native_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use umbrix_ast::{codes, Diagnostic, DiagnosticKind, Fix};
use umbrix_lexer::{Lexer, TemplatePiece, TokenKind};

const TABLE: &str = include_str!("ajeno.txt");
/// Longer lines were not written by a person.
const MAX_LINE: usize = 2000;
/// Nobody reads more than these.
const MAX_ADVICE: usize = 400;
/// Stands for what texts and comments say.
const HIDDEN: char = '·';

#[derive(Default)]
struct Rule {
    code: u16,
    /// What the message of an error in a line that could be read must be like.
    message: Option<&'static str>,
    /// What the parser did not expect.
    found: Option<&'static str>,
    line: Option<Regex>,
    /// What the line must not have.
    without: Option<Regex>,
    /// `True=verdadero`
    names: Vec<(&'static str, &'static str)>,
    says: &'static str,
    hint: &'static str,
    change: Option<String>,
}

fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let mut rules: Vec<Rule> = Vec::new();
        for text in TABLE.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
            let Some((key, value)) = text.split_once(": ").or(text.strip_suffix(':').map(|k| (k, "")))
            else {
                rules.push(Rule {
                    code: text.trim().trim_start_matches('U').parse().expect("ajeno.txt: un código"),
                    ..Rule::default()
                });
                continue;
            };
            let rule = rules.last_mut().expect("a rule starts with its code");
            match key {
                "si" => rule.message = Some(value),
                "ante" => rule.found = Some(value),
                "línea" | "sin" => {
                    let regex = Regex::new(value).unwrap_or_else(|e| panic!("ajeno.txt: {e}"));
                    let place = if key == "sin" { &mut rule.without } else { &mut rule.line };
                    *place = Some(regex);
                }
                "nombres" => {
                    rule.names = value.split(' ').filter_map(|n| n.split_once('=')).collect()
                }
                "aviso" => rule.says = value,
                "ayuda" => rule.hint = value,
                "cambio" => rule.change = Some(value.replace('␣', " ")),
                other => panic!("ajeno.txt: '{other}' no es una clave"),
            }
        }
        rules
    })
}

/// Whether a syntax error is about finding `word` where it could not go.
fn is_about(message: &str, word: &str) -> bool {
    let quoted = format!("'{word}'");
    message.ends_with(&format!("encontró {quoted}"))
        || ["Sobra ", "Expresión inesperada ", "Token inesperado "]
            .iter()
            .any(|start| message.strip_prefix(start).is_some_and(|m| m.starts_with(&quoted)))
}

/// The codes that these rules give, for whoever documents them.
pub fn codes() -> Vec<String> {
    let mut out: Vec<String> = rules().iter().map(|r| format!("U{:04}", r.code)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// `$1` and the like in a text of the table.
fn fill(text: &str, groups: &[String]) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek().and_then(|d| d.to_digit(10)) {
            Some(n) if c == '$' => {
                chars.next();
                out.push_str(groups.get(n as usize).map_or("", String::as_str));
            }
            _ => out.push(c),
        }
    }
    out
}

/// The program with its texts and comments hidden, letter by letter. The code inside
/// `"{...}"` stays.
fn hide_texts(source: &str) -> String {
    let mut hidden = vec![false; source.len()];
    let mut hide = |from: usize, to: usize, value: bool| {
        if let Some(part) = hidden.get_mut(from..to) {
            part.fill(value);
        }
    };
    let mut end = 0;
    for token in Lexer::tokenize_anyway(source).0 {
        let (start, stop) = (token.span.start, token.span.end);
        // Between the tokens there are only spaces, comments and what cannot be read.
        if let Some(at) = source.get(end..start).and_then(|gap| gap.find('#')) {
            hide(end + at, start, true);
        }
        match &token.kind {
            TokenKind::Text(_) if stop > start + 1 => hide(start + 1, stop - 1, true),
            TokenKind::TemplateText(pieces) => {
                hide(start + 1, stop - 1, true);
                for piece in pieces {
                    if let TemplatePiece::Expr { code, at: Some(at), .. } = piece {
                        hide(at.start, at.start + code.len(), false);
                    }
                }
            }
            _ => {}
        }
        end = stop;
    }
    source
        .char_indices()
        .map(|(i, c)| if hidden[i] && c != '\n' { HIDDEN } else { c })
        .collect()
}

/// A file with errors, read once for all of them.
struct Page {
    lines: Vec<Vec<char>>,
    shown: Vec<Vec<char>>,
    starts: Vec<usize>,
}

impl Page {
    fn new(source: &str) -> Self {
        let split = |text: &str| -> Vec<Vec<char>> {
            text.split('\n').map(|l| l.trim_end_matches('\r').chars().collect()).collect()
        };
        let mut starts = vec![0];
        starts.extend(source.match_indices('\n').map(|(i, _)| i + 1));
        Self {
            lines: split(source),
            shown: split(&hide_texts(source)),
            starts,
        }
    }

    /// Where a letter of a line is in the file.
    fn offset(&self, line: usize, column: usize) -> usize {
        let before = self.lines[line].iter().take(column);
        self.starts[line] + before.map(|c| c.len_utf8()).sum::<usize>()
    }

    fn advise(&self, d: &mut Diagnostic) -> Option<()> {
        let number = d.span.line.checked_sub(1)?;
        let (line, shown) = (self.lines.get(number)?, self.shown.get(number)?);
        if line.len() > MAX_LINE {
            return None;
        }
        let column = d.span.col.saturating_sub(1);
        let width = d.span.end.saturating_sub(d.span.start).max(1);
        // The checker already knows what was meant.
        let has_advice = d.hint.as_ref().is_some_and(|h| h.starts_with("¿Quisiste decir"));
        for rule in rules() {
            // In a line that could be read, words like `para` or `no` are names of the person.
            let is_unreadable = matches!(d.kind, DiagnosticKind::LexError | DiagnosticKind::ParseError);
            let applies = match rule.message {
                Some(pattern) => !is_unreadable && codes::matches(pattern, &d.message),
                None => is_unreadable && rule.found.is_none_or(|f| is_about(&d.message, f)),
            };
            let is_other = rule.without.as_ref().is_some_and(|r| r.find_at(shown, 0).is_ok_and(|f| f.is_some()));
            if !applies || is_other || (has_advice && rule.names.is_empty()) {
                continue;
            }
            let (groups, from, to) = if let Some(regex) = &rule.line {
                let Ok(Some(found)) = regex.find_at(shown, 0) else {
                    continue;
                };
                let (from, to) = found[0]?;
                // The error is always on what is foreign or right after it.
                if from > column + width || column > to + 1 {
                    continue;
                }
                let group = |g: &Option<(usize, usize)>| {
                    g.map_or(String::new(), |(a, b)| line[a..b].iter().collect())
                };
                (found.iter().map(group).collect::<Vec<String>>(), from, to)
            } else {
                let name = d.message.split('\'').nth(1)?;
                let Some((_, ours)) = rule.names.iter().find(|(theirs, _)| *theirs == name) else {
                    continue;
                };
                let to = column + name.chars().count();
                if line.get(column..to)?.iter().collect::<String>() != name {
                    return None;
                }
                let groups = vec![name.to_string(), name.to_string(), ours.to_string()];
                (groups, column, to)
            };
            d.message = fill(rule.says, &groups);
            d.hint = Some(fill(rule.hint, &groups));
            d.known_code = rule.code;
            d.fix = rule.change.as_ref().map(|change| {
                let text = fill(change, &groups);
                Box::new(Fix {
                    title: match text.trim() {
                        "" => format!("Quitar '{}'", groups[0].trim()),
                        text => format!("Cambiar por '{}'", text),
                    },
                    file: d.span.file,
                    start: self.offset(number, from),
                    end: self.offset(number, to),
                    text,
                })
            });
            return Some(());
        }
        None
    }
}

/// Explains the errors that come from the habits of other languages.
pub fn advise(errors: &mut Vec<Diagnostic>, sources: &Sources) {
    let mut pages: HashMap<u32, Option<Page>> = HashMap::new();
    for d in errors.iter_mut().take(MAX_ADVICE) {
        // What the program itself says, or something already explained.
        if d.known_code != 0 || d.span.line == 0 {
            continue;
        }
        let page = pages
            .entry(d.span.file)
            .or_insert_with(|| sources.get(d.span.file).map(|(_, text)| Page::new(text)));
        if let Some(page) = page {
            page.advise(d);
        }
    }
    // A line written in another language often is several errors for the same reason.
    let mut seen: HashSet<(u32, usize, u16)> = HashSet::new();
    errors.retain(|d| {
        d.known_code == 0 || seen.insert((d.span.file, d.span.line, d.known_code))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::parse_file;

    fn first(source: &str) -> Diagnostic {
        let mut errors = parse_file(source, 0).expect_err(source);
        advise(&mut errors, &Sources::new("x.urx", source));
        errors.remove(0)
    }

    fn fixed(source: &str) -> String {
        let d = first(source);
        let fix = d.fix.unwrap_or_else(|| panic!("sin arreglo: {source}\n{}", d.message));
        let mut out = source.to_string();
        out.replace_range(fix.start..fix.end, &fix.text);
        out
    }

    #[test]
    fn habits_of_other_languages_are_corrected() {
        for (theirs, ours) in [
            ("def suma(a, b):", "accion suma(a, b):"),
            ("si a === b { }", "si a == b { }"),
            ("accion f() { return 1 }", "accion f() { dar 1 }"),
            ("for i in range(10):", "bucle i en 0..10"),
            ("for (let i = 0; i < n; i++) {", "bucle i en 0..n {"),
            ("for (const x of f(xs)) {", "bucle x en f(xs) {"),
            ("fijo x = a > 1 ? \"ñu\" : \"no\"", "fijo x = si a > 1 { \"ñu\" } sino { \"no\" }"),
            ("fijo x = 1 if a else 2", "fijo x = si a { 1 } sino { 2 }"),
            ("fijo p = [x * 2 for x in xs]", "fijo p = map(xs, \\x => x * 2)"),
            ("decir xs[0:2]", "decir cortar(xs, 0, 2)"),
            ("i++", "i += 1"),
            ("fijo f = (a, b) => a + b", "fijo f = \\a, b => a + b"),
            ("map(xs, x => x + 1)", "map(xs, \\x => x + 1)"),
            ("const años = 3", "fijo años = 3"),
            ("  // nota", "  # nota"),
            ("si a { } elif b { }", "si a { } sino si b { }"),
            ("si not a { }", "si !a { }"),
            ("raise ValueError(\"mal\")", "fallar(\"mal\")"),
            ("while a { }", "bucle mientras a { }"),
            ("print \"hola\"", "decir \"hola\""),
            ("a, b = 1, 2", "fijo [a, b] = [1, 2]"),
        ] {
            assert_eq!(fixed(theirs), ours, "{theirs}");
        }
    }

    #[test]
    fn what_is_inside_texts_and_comments_does_not_count() {
        for source in [
            "decir \"return // for x in\" + ) # return",
            "fijo x = '''\nfunction f() {}\n''' )",
            "### return\n### fijo x = )",
        ] {
            assert!(first(source).known_code == 0, "{source}");
        }
        // But the code between braces does.
        let source = "decir \"año {xs[1:2]}\"";
        assert_eq!(fixed(source), "decir \"año {cortar(xs, 1, 2)}\"");
    }

    #[test]
    fn names_of_the_person_are_not_mistaken_for_habits() {
        for source in ["fijo y = )", "para = )", "fijo es = 3 )", "hacer(1) )", "fijo o = si"] {
            assert!(first(source).known_code == 0, "{source}: {}", first(source).message);
        }
        let mut errors = vec![Diagnostic::new(
            DiagnosticKind::TypeError,
            "[strict] Variable no utilizada 'y'",
            umbrix_ast::Span::new(0, 10, 1, 1),
        )];
        advise(&mut errors, &Sources::new("x.urx", "fijo y = 1"));
        assert!(errors[0].known_code == 0);
    }

    #[test]
    fn hiding_keeps_every_letter_in_its_place() {
        for source in ["", "ñ \"añ {f(\"é\")} 🚀\" # é\nx", "\"sin cerrar", "'''\nñ\r\n''' + `x`"] {
            let hidden = hide_texts(source);
            assert_eq!(hidden.chars().count(), source.chars().count());
            assert_eq!(hidden.split('\n').count(), source.split('\n').count());
        }
        assert_eq!(hide_texts("f(\"a{b}\") # c"), "f(\"··b·\") ···");
    }
}
