//! The parameters of the action being called.

use super::analysis::{Analysis, SourceFile};
use super::navigation::markdown;
use super::{docs, folder_of, json, Answer, Server, Spot};
use std::ops::Range;
use umbrix_eval::modules::plain_name;
use umbrix_eval::Value;
use umbrix_lexer::{Token, TokenKind};
use umbrix_typecheck::Kind;

/// An unfinished call around the cursor.
struct Call<'t> {
    /// `(` that opens the arguments.
    open: usize,
    name: &'t str,
    /// Where the name ends.
    end: usize,
    /// `math` in `math.sqrt(`.
    owner: Option<&'t str>,
    /// Commas before the cursor.
    position: usize,
    /// `noches` in `reserva(noches: `.
    named: Option<&'t str>,
}

fn find_call(file: &SourceFile, offset: usize) -> Option<Call<'_>> {
    let tokens = file.tokens();
    let before = tokens.partition_point(|t| t.span.end <= offset && t.kind != TokenKind::Eof);
    let mut depth = 0usize;
    let mut position = 0;
    let mut named = None;
    for i in (0..before).rev() {
        match &tokens[i].kind {
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth += 1,
            TokenKind::LParen if depth == 0 => {
                let callee = i.checked_sub(1).map(|i| &tokens[i])?;
                // `accion nombre(` declares, it does not call.
                let previous = i.checked_sub(2).map(|i| &tokens[i]);
                if previous.is_some_and(|t| t.kind == TokenKind::Act) {
                    return None;
                }
                let is_member = previous.is_some_and(|t| t.kind == TokenKind::Dot);
                let owner = i.checked_sub(3).map(|i| &tokens[i]).filter(|_| is_member);
                let name_of = |t: &'_ Token| match &t.kind {
                    TokenKind::Ident(_) => file.source.as_str().get(t.span.start..t.span.end),
                    _ => None,
                };
                // What `|>` brings takes the first place.
                let mut start = i - 1;
                while start >= 2 && tokens[start - 1].kind == TokenKind::Dot {
                    start -= 2;
                }
                let piped = start > 0 && tokens[start - 1].kind == TokenKind::Pipe;
                let mut inside = tokens[i..].iter().take_while(|t| t.span.line == callee.span.line);
                let placed = inside.any(|t| t.kind == TokenKind::Underscore);
                return Some(Call {
                    open: tokens[i].span.start,
                    name: name_of(callee)?,
                    end: callee.span.end,
                    owner: owner.and_then(name_of),
                    position: position + usize::from(piped && !placed),
                    named,
                });
            }
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace if depth == 0 => {
                // A lambda or a map among the arguments: the call is further out.
                position = 0;
                named = None;
            }
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth -= 1,
            TokenKind::Comma if depth == 0 => position += 1,
            TokenKind::Colon if depth == 0 && position == 0 && named.is_none() => {
                if let Some(TokenKind::Ident(name)) = i.checked_sub(1).map(|i| &tokens[i].kind) {
                    named = Some(name.as_str());
                }
            }
            _ => {}
        }
    }
    None
}

/// Text ranges of the parameters in `accion f(a: int, g: accion(int, int) -> int) -> int`.
pub fn parameters(label: &str) -> Vec<Range<usize>> {
    let Some(open) = label.find('(') else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = open + 1;
    for (i, c) in label.char_indices().skip_while(|(i, _)| *i <= open) {
        match c {
            '(' | '[' | '<' | '{' => depth += 1,
            ')' if depth == 0 => {
                if !label[start..i].trim().is_empty() {
                    out.push(start..i);
                }
                return out;
            }
            ')' | ']' | '}' => depth -= 1,
            '>' if !label[..i].ends_with('-') => depth -= 1,
            ',' if depth == 0 => {
                out.push(start..i);
                start = i + 2;
            }
            _ => {}
        }
    }
    out
}

impl Server {
    pub fn signature_help(&mut self, spot: &Spot) -> Answer {
        let file = spot.analysis.main();
        let Some(call) = find_call(file, spot.offset) else {
            return Ok(Value::Void);
        };
        let Some((label, comment)) = self.signature_of(spot, &call) else {
            return Ok(Value::Void);
        };
        let ranges = parameters(&label);
        let units = |bytes: usize| label[..bytes].encode_utf16().count();
        let mut active = call.position;
        if let Some(name) = call.named {
            let named = ranges.iter().position(|r| {
                let text = label[r.clone()].trim();
                text.strip_prefix(name).is_some_and(|rest| {
                    rest.is_empty() || rest.starts_with([':', ' '])
                })
            });
            active = named.unwrap_or(active);
        }
        if ranges.first().is_some_and(|r| label[r.clone()].starts_with("...")) {
            active = 0;
        }
        let shown = ranges.iter().map(|r| {
            let place = if self.label_offsets {
                json::list([json::int(units(r.start)), json::int(units(r.end))])
            } else {
                json::text(&label[r.clone()])
            };
            json::object([("label", place)])
        });
        let signature = json::object([
            ("label", json::text(&label)),
            ("parameters", json::list(shown)),
        ]);
        if let Some(comment) = comment {
            json::set(&signature, "documentation", markdown(comment));
        }
        Ok(json::object([
            ("signatures", json::list([signature])),
            ("activeSignature", json::int(0)),
            ("activeParameter", json::int(active)),
        ]))
    }

    fn signature_of(&self, spot: &Spot, call: &Call) -> Option<(String, Option<String>)> {
        let analysis = &spot.analysis;
        let module = call.owner.unwrap_or("");
        let shadowed = |name: &str| analysis.meaning(0, name).is_some();
        if !shadowed(if module.is_empty() { call.name } else { module }) {
            if let Some(n) = docs::native(module, call.name) {
                let label = docs::label(n, call.name);
                return Some((label, docs::meaning(n).map(String::from)));
            }
        }
        if let Some(found) = describe_call(analysis, call.end) {
            return Some(found);
        }
        // An unfinished call is not in the tree: read the program without its arguments.
        let main = analysis.main();
        let text = main.source.as_str();
        let line_end = {
            let line = main.source.line_of(spot.offset);
            main.source.line_start(line) + main.source.line(line).len()
        };
        let patched = format!("{}{}", &text[..call.open], &text[line_end.max(call.open)..]);
        let again = Analysis::new(&main.path, &patched, folder_of(&main.path), &|p| {
            self.unsaved(p)
        });
        describe_call(&again, call.end)
    }
}

/// `accion f(a: int)` and its comment, for the name that ends at `end`.
fn describe_call(analysis: &Analysis, end: usize) -> Option<(String, Option<String>)> {
    let found = analysis.use_at(end)?;
    let declared = found.target.and_then(|t| analysis.declaration_at(t));
    let label = match declared {
        Some(d) if matches!(d.kind, Kind::Action | Kind::Method) => plain_name(&d.description),
        _ => found.description.clone(),
    };
    if !label.contains('(') || label.starts_with("fijo") || label.starts_with("dato") {
        return None;
    }
    let comment = found.target.and_then(|t| analysis.comment_of(t));
    Some((label, comment))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameters_are_separated_by_their_own_commas() {
        let label = "accion f<T, U>(a: T, g: act(int, text) -> [int], c = ...) -> int";
        let found: Vec<&str> = parameters(label).into_iter().map(|r| &label[r]).collect();
        assert_eq!(found, ["a: T", "g: act(int, text) -> [int]", "c = ..."]);
        assert!(parameters("accion f() -> int").is_empty());
    }
}
