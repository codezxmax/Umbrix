//! `umbrix fmt`: one way to write the spaces of a program. It keeps the lines as the author
//! split them, so it never changes what the program means, and formatting twice is the same
//! as formatting once.

use std::fs;
use std::path::{Path, PathBuf};
use crate::answers;
use crate::lsp::json::{self, Json};
use crate::program::shown_path;
use umbrix_ast::Diagnostic;
use umbrix_eval::modules::Sources;
use umbrix_eval::Value;
use umbrix_lexer::{Lexer, Token, TokenKind};

/// `umbrix fmt [rutas...] [--revisar [--json]]`. Returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let only_check = args.iter().any(|a| a == "--revisar" || a == "--check");
    let paths: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|a| !a.starts_with("--"))
        .collect();
    let mut files = Vec::new();
    for path in if paths.is_empty() { vec!["."] } else { paths } {
        if Path::new(path).is_dir() {
            find_programs(Path::new(path), &mut files);
        } else {
            files.push(PathBuf::from(path));
        }
    }
    if only_check && args.iter().any(|a| a == "--json") {
        return review(&files);
    }
    let mut changed = 0;
    let mut failed = false;
    for file in &files {
        let shown = file.strip_prefix("./").unwrap_or(file).display();
        let result = fs::read_to_string(file)
            .map_err(|e| format!("No se pudo leer '{}': {}", shown, e))
            .and_then(|source| {
                let formatted = format_source(&source).map_err(|errs| {
                    errs.iter()
                        .map(|e| e.format_with_source(&shown.to_string(), &source))
                        .collect::<String>()
                })?;
                if formatted == source {
                    return Ok(false);
                }
                if !only_check {
                    fs::write(file, formatted)
                        .map_err(|e| format!("No se pudo formatear '{}': {}", shown, e))?;
                }
                Ok(true)
            });
        match result {
            Ok(false) => {}
            Ok(true) => {
                changed += 1;
                let what = if only_check { "Por formatear" } else { "Formateado" };
                println!("{}: '{}'", what, shown);
            }
            Err(message) => {
                failed = true;
                eprintln!("{}", message.trim_end());
            }
        }
    }
    println!(
        "{} archivo(s), {} {}",
        files.len(),
        changed,
        if only_check { "por formatear" } else { "con cambios" }
    );
    i32::from(failed || (only_check && changed > 0))
}

/// `umbrix fmt --revisar --json`: which files need formatting, as data.
fn review(files: &[PathBuf]) -> i32 {
    let mut pending = Vec::new();
    let mut errors = Vec::new();
    for file in files {
        let name = file.to_string_lossy();
        let source = match fs::read_to_string(file) {
            Ok(source) => source,
            Err(e) => {
                errors.push(answers::plain_error(&format!("No se pudo leer '{}': {}", name, e)));
                continue;
            }
        };
        match format_source(&source) {
            Ok(formatted) if formatted == source => {}
            Ok(formatted) => {
                let same = source.lines().zip(formatted.lines()).take_while(|(a, b)| a == b);
                pending.push(json::object([
                    ("archivo", json::text(shown_path(&name))),
                    ("primera_linea", json::int(same.count() + 1)),
                ]));
            }
            Err(mut found) => {
                let sources = Sources::new(&name, &source);
                umbrix_eval::foreign::advise(&mut found, &sources);
                errors.extend(answers::errors(&found, &sources).items());
            }
        }
    }
    let ok = pending.is_empty() && errors.is_empty();
    let answer = answers::answer("fmt", json::list(errors));
    json::set(&answer, "ok", Value::Bool(ok));
    json::set(&answer, "por_formatear", json::list(pending));
    println!("{}", json::write(&answer));
    i32::from(!ok)
}

fn find_programs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            if !name.starts_with('.') && name != "target" && name != "node_modules" {
                find_programs(&path, out);
            }
        } else if name.ends_with(".urx") {
            out.push(path);
        }
    }
}

/// A token or a comment, with its place in the source.
struct Item {
    kind: Kind,
    text: String,
    /// Lines where it starts and ends, from 0.
    line: usize,
    last_line: usize,
    /// Whether there was a space before it.
    spaced: bool,
}

enum Kind {
    Token(TokenKind),
    Comment,
}

impl Item {
    fn token(&self) -> Option<&TokenKind> {
        match &self.kind {
            Kind::Token(kind) => Some(kind),
            Kind::Comment => None,
        }
    }
}

/// Formats source code. Code that cannot be read is left alone and its errors returned.
pub fn format_source(source: &str) -> Result<String, Vec<Diagnostic>> {
    let source = source.replace("\r\n", "\n");
    let items = read_items(&source, &Lexer::tokenize(&source)?);
    let generics = generic_brackets(&items);
    let mut lines: Vec<Line> = Vec::new();
    // Level of the line where each bracket was opened: what is inside goes one further,
    // however many brackets that line opens.
    let mut open: Vec<usize> = Vec::new();
    let mut at = 0;
    while at < items.len() {
        let line = items[at].line;
        let mut end = at + 1;
        while end < items.len() && items[end].line <= items[end - 1].last_line {
            end += 1;
        }
        let row = &items[at..end];
        let blank_before = at > 0 && line > items[at - 1].last_line + 1;

        let closers = row.iter().take_while(|i| closes(i)).count();
        let previous = items[..at].iter().rev().find_map(Item::token);
        let continues = previous.is_some_and(continues_after)
            || row[0].token().is_some_and(|t| continues_before(t, &items, at));
        let level = if closers > 0 {
            // Back to where the last one was opened.
            let opener = open.len().checked_sub(closers).and_then(|i| open.get(i));
            opener.copied().unwrap_or(0)
        } else {
            open.last().map_or(0, |level| level + 1) + usize::from(continues)
        };

        let mut text = String::new();
        let mut comment = None;
        for i in at..end {
            if i > at {
                if matches!(items[i].kind, Kind::Comment) && i + 1 == end && !items[i].text.contains('\n') {
                    comment = Some(items[i].text.clone());
                    break;
                }
                if space_between(&items, i, &generics) {
                    text.push(' ');
                }
            }
            match items[i].kind {
                Kind::Comment if i == at => {
                    text = reindent_comment(&items[i].text, &source, line, level)
                }
                _ => text.push_str(&items[i].text),
            }
        }
        for i in row {
            if opens(i) {
                open.push(level);
            } else if closes(i) {
                open.pop();
            }
        }
        lines.push(Line {
            level,
            text,
            comment,
            blank_before,
        });
        at = end;
    }
    Ok(join(lines))
}

struct Line {
    level: usize,
    text: String,
    /// Comment at the end of the line.
    comment: Option<String>,
    blank_before: bool,
}

impl Line {
    fn width(&self) -> usize {
        let last = self.text.lines().last().unwrap_or_default();
        self.level * 4 + last.chars().count()
    }
}

fn join(lines: Vec<Line>) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < lines.len() {
        // Comments at the end of neighbouring lines go in one column.
        let mut end = at;
        while end < lines.len()
            && lines[end].comment.is_some()
            && (end == at || !lines[end].blank_before)
        {
            end += 1;
        }
        let end = end.max(at + 1);
        let column = lines[at..end].iter().map(Line::width).max().unwrap_or(0) + 2;
        for (i, line) in lines[at..end].iter().enumerate() {
            let first = at + i;
            // No blank lines at the start and the end of a block.
            let after_open = first > 0 && lines[first - 1].text.ends_with(['{', '(', '[']);
            let closing = line.text.starts_with(['}', ')', ']']);
            if line.blank_before && !after_open && !closing {
                out.push('\n');
            }
            out.push_str(&"    ".repeat(line.level));
            out.push_str(&line.text);
            if let Some(comment) = &line.comment {
                out.push_str(&" ".repeat(column - line.width()));
                out.push_str(comment);
            }
            out.push('\n');
        }
        at = end;
    }
    out
}

/// Tokens as written, with the comments between them.
fn read_items(source: &str, tokens: &[Token]) -> Vec<Item> {
    let mut items = Vec::new();
    let mut line = 0;
    let mut from = 0;
    for tok in tokens {
        // The space before a token only holds blanks and comments.
        let mut gap = &source[from..tok.span.start];
        let mut spaced = false;
        while let Some(c) = gap.chars().next() {
            if c != '#' {
                spaced = true;
                line += usize::from(c == '\n');
                gap = &gap[c.len_utf8()..];
                continue;
            }
            let len = match gap.strip_prefix("###") {
                Some(rest) => 6 + rest.find("###").unwrap_or(rest.len().saturating_sub(3)),
                None => gap.find('\n').unwrap_or(gap.len()),
            };
            let text = gap[..len].trim_end();
            let last_line = line + text.matches('\n').count();
            items.push(Item {
                kind: Kind::Comment,
                text: text.to_string(),
                line,
                last_line,
                spaced: true,
            });
            line = last_line;
            gap = &gap[len..];
            spaced = false;
        }
        if tok.kind == TokenKind::Eof {
            break;
        }
        let text = &source[tok.span.start..tok.span.end];
        let last_line = line + text.matches('\n').count();
        items.push(Item {
            kind: Kind::Token(tok.kind.clone()),
            text: text.to_string(),
            line,
            last_line,
            spaced,
        });
        line = last_line;
        from = tok.span.end;
    }
    items
}

fn opens(item: &Item) -> bool {
    matches!(
        item.token(),
        Some(TokenKind::LBrace | TokenKind::LParen | TokenKind::LBracket)
    )
}

fn closes(item: &Item) -> bool {
    matches!(
        item.token(),
        Some(TokenKind::RBrace | TokenKind::RParen | TokenKind::RBracket)
    )
}

/// The lines of a `###` comment keep their shape; only their common margin moves.
fn reindent_comment(text: &str, source: &str, line: usize, level: usize) -> String {
    let first = source.lines().nth(line).unwrap_or_default();
    let before = first.len() - first.trim_start().len();
    let margin = "    ".repeat(level);
    let mut out = String::new();
    for (i, l) in text.lines().enumerate() {
        if i == 0 {
            out.push_str(l.trim_end());
            continue;
        }
        out.push('\n');
        let own = l.len() - l.trim_start().len();
        let l = &l[own.min(before)..];
        if !l.trim().is_empty() {
            out.push_str(&margin);
            out.push_str(l.trim_end());
        }
    }
    out
}

/// A line that ends like this goes on in the next one.
fn continues_after(t: &TokenKind) -> bool {
    use TokenKind::*;
    matches!(
        t,
        Eq | PlusEq
            | MinusEq
            | StarEq
            | SlashEq
            | PercentEq
            | FatArrow
            | Arrow
            | Plus
            | Minus
            | Star
            | Slash
            | Percent
            | AndAnd
            | OrOr
            | EqEq
            | BangEq
            | Lt
            | LtEq
            | GtEq
            | Pipe
            | QuestionQuestion
            | Dot
    )
}

/// A line that starts like this belongs to the previous one.
fn continues_before(t: &TokenKind, items: &[Item], at: usize) -> bool {
    use TokenKind::*;
    let is = |offset: usize, kind: TokenKind| {
        items.get(at + offset).and_then(Item::token) == Some(&kind)
    };
    match t {
        // `si_falla { ... }` and `si_falla e { ... }` go with `intentar`.
        Or if is(1, LBrace) || is(2, LBrace) => false,
        Pipe | QuestionQuestion | Or | AndAnd | OrOr | EqEq | BangEq | Plus | Star | Slash
        | Percent | Dot | QuestionDot => at > 0,
        // `-1 => ...` starts an arm; `- 1` continues a calculation.
        Minus => items.get(at + 1).is_some_and(|next| next.spaced),
        _ => false,
    }
}

/// Positions of the `<` and `>` of `accion primero<T>` or `Result<T, E>`.
fn generic_brackets(items: &[Item]) -> Vec<usize> {
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if item.token() != Some(&TokenKind::Lt) || i == 0 {
            continue;
        }
        let Some(TokenKind::Ident(name)) = items[i - 1].token() else {
            continue;
        };
        let declared = i > 1
            && matches!(
                items[i - 2].token(),
                Some(TokenKind::Act | TokenKind::Shape)
            )
            || (i > 1 && matches!(items[i - 2].text.as_str(), "opciones" | "enum"));
        let is_type = !item.spaced && (name.starts_with(char::is_uppercase) || name == "map");
        if !declared && !is_type {
            continue;
        }
        let mut depth = 0usize;
        let mut found = Vec::new();
        for (j, inner) in items.iter().enumerate().skip(i) {
            match inner.token() {
                Some(TokenKind::Lt) => {
                    depth += 1;
                    found.push(j);
                }
                Some(TokenKind::Gt) => {
                    depth -= 1;
                    found.push(j);
                    if depth == 0 {
                        out.append(&mut found);
                        break;
                    }
                }
                Some(
                    TokenKind::Ident(_)
                    | TokenKind::Comma
                    | TokenKind::LBracket
                    | TokenKind::RBracket
                    | TokenKind::Question
                    | TokenKind::Dot,
                ) => {}
                _ => break,
            }
        }
    }
    out
}

/// Whether something can end an expression, so that a `-`, `(` or `[` after it continues it.
fn ends_value(t: &TokenKind) -> bool {
    use TokenKind::*;
    matches!(
        t,
        Int(_)
            | Float(_)
            | Text(_)
            | TemplateText(_)
            | Ident(_)
            | True
            | False
            | Null
            | Underscore
            | RParen
            | RBracket
            | RBrace
    )
}

/// Whether the token at `i`, which is not the first of its line, has a space before it.
fn space_between(items: &[Item], i: usize, generics: &[usize]) -> bool {
    use TokenKind::*;
    let (before, after) = (&items[i - 1], &items[i]);
    let (Some(a), Some(b)) = (before.token(), after.token()) else {
        return true;
    };
    // The `paso` of `10..0 paso -2` comes after a value; a variable never does.
    let is_step = |at: usize| {
        matches!(items[at].text.as_str(), "paso" | "step")
            && at > 0
            && items[at - 1].last_line == items[at].line
            && items[at - 1].token().is_some_and(ends_value)
    };
    // The sign of a number: `-1`, `[-1]`, `dar -x`.
    let is_sign = |at: usize| {
        if items[at].token() != Some(&Minus) {
            return false;
        }
        let Some(before) = at.checked_sub(1) else {
            return true;
        };
        if items[before].last_line < items[at].line {
            return items.get(at + 1).is_some_and(|next| !next.spaced);
        }
        is_step(before) || !items[before].token().is_some_and(ends_value)
    };
    match (a, b) {
        // `html"..."` is a text with a tag; with a space it would not be.
        (Ident(_), Text(_) | TemplateText(_)) => {
            after.spaced || i.checked_sub(2).is_some_and(|at| items[at].token() == Some(&Bridge))
        }
        (LBrace, RBrace) => false,
        (LBrace, _) | (_, RBrace) => true,
        (LParen | LBracket, _) | (_, RParen | RBracket | Comma | Semicolon | Colon) => false,
        (Dot | QuestionDot | DotDotDot | Bang, _) | (_, Dot | QuestionDot | Question) => false,
        (DotDot | DotDotEq, _) | (_, DotDot | DotDotEq) => false,
        (Lt, _) if generics.contains(&(i - 1)) => false,
        (_, Lt | Gt) if generics.contains(&i) => false,
        (Gt, LParen | LBracket) if generics.contains(&(i - 1)) => false,
        (Backslash, LBrace) => true,
        (Backslash, _) => false,
        (Minus, _) if is_sign(i - 1) => false,
        // `accion(int) -> bool` as a type, and `si (a + b) > c`.
        (Act, LParen) => false,
        // `decir(x)` reads like a call and `decir (x)` like a statement: both are fine.
        (Say, LParen) => after.spaced,
        (_, LParen) => !ends_value(a) || is_step(i - 1),
        (_, LBracket) => !ends_value(a),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::format_source;

    fn check(messy: &str, clean: &str) {
        assert_eq!(format_source(messy).unwrap(), clean);
        assert_eq!(format_source(clean).unwrap(), clean, "no es estable");
    }

    #[test]
    fn spaces_are_uniform() {
        check(
            "accion  f( a:int,b : text=\"x\" )->int{\ndar a+1\n}\nfijo m={a:1,b:\\n=>n*2 , c:{ }}\nsi m.a==1{decir \"a\"}sino{decir -1}\n",
            "accion f(a: int, b: text = \"x\") -> int {\n    dar a + 1\n}\nfijo m = { a: 1, b: \\n => n * 2, c: {} }\nsi m.a == 1 { decir \"a\" } sino { decir -1 }\n",
        );
        check(
            "bucle i en 0 .. n paso - 2{ xs [ i ]=-xs[ i-1 ] * ( - 3 ) }\ndecir a ?. b ?? ! c\nf( ... xs , y : 2 )",
            "bucle i en 0..n paso -2 { xs[i] = -xs[i - 1] * (-3) }\ndecir a?.b ?? !c\nf(...xs, y: 2)\n",
        );
    }

    #[test]
    fn generics_and_comparisons_are_told_apart() {
        check(
            "accion primero< T >( xs:[ T ], f:accion( T )->bool )->T ?=>xs[0]\nfijo r:Result< int,text > =x\nsi a<b&&c>(d){ }",
            "accion primero<T>(xs: [T], f: accion(T) -> bool) -> T? => xs[0]\nfijo r: Result<int, text> = x\nsi a < b && c > (d) {}\n",
        );
    }

    #[test]
    fn indentation_follows_the_brackets() {
        check(
            "f({\na: 1,\nb: [\n1,\n2\n]\n})\nxs\n|> map(\\x => x)\n|> decir\nfijo t =\n1 +\n2\n",
            "f({\n    a: 1,\n    b: [\n        1,\n        2\n    ]\n})\nxs\n    |> map(\\x => x)\n    |> decir\nfijo t =\n    1 +\n    2\n",
        );
        check(
            "segun x {\n-1 => 2\n- 3\n\n\n\n_ => 0\n\n}\n",
            "segun x {\n    -1 => 2\n        - 3\n\n    _ => 0\n}\n",
        );
        let else_branch = "si x {\n    decir 1\n} sino {\n    decir 2\n}\ndecir 3\n";
        check(else_branch, else_branch);
    }

    #[test]
    fn comments_and_long_texts_are_kept() {
        check(
            "fijo a = 1 # uno\nfijo largo = 2      # dos\n\nfijo c = 3 # tres\naccion f() {\n# dentro\n  ###\n    doc\n      más\n  ###\ndar '''\n  a {\n\n\n      b\n  '''\n}\n",
            "fijo a = 1      # uno\nfijo largo = 2  # dos\n\nfijo c = 3  # tres\naccion f() {\n    # dentro\n    ###\n      doc\n        más\n    ###\n    dar '''\n  a {\n\n\n      b\n  '''\n}\n",
        );
        check(
            "accion f() {\ndecir \"\\{ {g(\"}\")} \\\"\\{\" # }\ndecir 2\n}\n",
            "accion f() {\n    decir \"\\{ {g(\"}\")} \\\"\\{\"  # }\n    decir 2\n}\n",
        );
    }

    #[test]
    fn blocks_inside_continued_lines() {
        check(
            "fijo a = xs\n|> map(\\x {\nfijo y = x\ndar y\n})\n|> filter(\\x => x)\nintentar {\ndecir 1\n}\nsi_falla e {\ndecir e\n}\nfijo b = f()\nsi_falla 0\n",
            "fijo a = xs\n    |> map(\\x {\n        fijo y = x\n        dar y\n    })\n    |> filter(\\x => x)\nintentar {\n    decir 1\n}\nsi_falla e {\n    decir e\n}\nfijo b = f()\n    si_falla 0\n",
        );
        let text = "accion f() {\n    ### nota ### fijo x = \'\'\'\n  a  \n     b \n    \'\'\'\n}\n";
        check(text, text);
    }

    #[test]
    fn code_with_errors_is_refused() {
        assert!(format_source("decir \"abierto\ndecir 2\n").is_err());
    }
}
