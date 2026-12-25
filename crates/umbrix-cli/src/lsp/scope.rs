//! Which names can be used at some point of a file.

use umbrix_ast::visit::walk_stmts;
use umbrix_ast::{Expr, ExprKind, MatchPattern, Param, Span, Stmt, StmtKind};

/// Whether `offset` is in the code, and not in a comment or a text.
pub fn is_code(text: &str, offset: usize) -> bool {
    enum In {
        /// With the braces open in it. Inside a text, it ends with one more `}`.
        Code(usize),
        Text { many_lines: bool },
        Raw,
        Comment,
    }
    let mut stack = vec![In::Code(0)];
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if i >= offset {
            break;
        }
        let rest = &text[i..];
        let inside_text = stack.len() > 1;
        let Some(top) = stack.last_mut() else {
            return true;
        };
        let mut skip = 0;
        match top {
            In::Code(braces) => match c {
                '#' if rest.starts_with("###") => {
                    skip = 2;
                    stack.push(In::Comment);
                }
                '#' => {
                    let end = rest.find('\n').map_or(text.len(), |n| i + n);
                    if offset <= end {
                        return false;
                    }
                    skip = rest[1..end - i].chars().count();
                }
                '"' if rest.starts_with("\"\"\"") => {
                    skip = 2;
                    stack.push(In::Text { many_lines: true });
                }
                '"' => stack.push(In::Text { many_lines: false }),
                '\'' if rest.starts_with("'''") => {
                    skip = 2;
                    stack.push(In::Raw);
                }
                '{' => *braces += 1,
                '}' if *braces == 0 && inside_text => {
                    stack.pop();
                }
                '}' => *braces = braces.saturating_sub(1),
                _ => {}
            },
            In::Text { many_lines } => match c {
                '\\' => skip = 1,
                '{' => stack.push(In::Code(0)),
                '"' if !*many_lines => {
                    stack.pop();
                }
                '"' if rest.starts_with("\"\"\"") => {
                    skip = 2;
                    stack.pop();
                }
                // Someone is still writing it: the next line is code again.
                '\n' if !*many_lines => {
                    stack.pop();
                }
                _ => {}
            },
            In::Raw if rest.starts_with("'''") => {
                skip = 2;
                stack.pop();
            }
            In::Comment if rest.starts_with("###") => {
                skip = 2;
                stack.pop();
            }
            _ => {}
        }
        for _ in 0..skip {
            chars.next();
        }
    }
    matches!(stack.last(), Some(In::Code(_)))
}

fn contains(span: Span, offset: usize) -> bool {
    (span.start..=span.end).contains(&offset)
}

/// Names declared inside the blocks around `offset`, the closest ones last, with the
/// place where the checker says that they are declared.
pub fn locals_at(stmts: &[Stmt], offset: usize) -> Vec<(String, Span)> {
    let mut out = Vec::new();
    for s in stmts.iter().filter(|s| contains(s.span, offset)) {
        enter(s, offset, &mut out);
        let mut inner: Vec<&Expr> = Vec::new();
        walk_stmts(std::slice::from_ref(s), &mut |_| {}, &mut |e| {
            if contains(e.span, offset) {
                inner.push(e);
            }
        });
        for e in inner {
            match &e.kind {
                ExprKind::Lambda { params, body } => {
                    out.extend(params.iter().map(|p| (p.clone(), e.span)));
                    block(body, offset, &mut out);
                }
                ExprKind::Spawn { body } => block(body, offset, &mut out),
                ExprKind::Match { arms, .. } => {
                    for arm in arms.iter().filter(|a| contains(a.value.span, offset)) {
                        bindings(&arm.pattern, &mut out);
                    }
                }
                _ => {}
            }
        }
    }
    out
}

fn block(stmts: &[Stmt], offset: usize, out: &mut Vec<(String, Span)>) {
    for s in stmts {
        // Actions and types can be used from the first line of the block.
        let always = matches!(
            s.kind,
            StmtKind::ActDecl { .. } | StmtKind::EnumDecl { .. } | StmtKind::ShapeDecl { .. }
        );
        if always || s.span.end < offset {
            match &s.kind {
                StmtKind::Binding { name, .. }
                | StmtKind::ActDecl { name, .. }
                | StmtKind::EnumDecl { name, .. }
                | StmtKind::ShapeDecl { name, .. } => out.push((name.clone(), s.span)),
                StmtKind::DestructureMap { names, rest, .. }
                | StmtKind::DestructureList { names, rest, .. } => {
                    out.extend(names.iter().chain(rest).map(|n| (n.clone(), s.span)))
                }
                _ => {}
            }
        }
        if contains(s.span, offset) {
            enter(s, offset, out);
        }
    }
}

fn enter(s: &Stmt, offset: usize, out: &mut Vec<(String, Span)>) {
    let params = |params: &[Param], out: &mut Vec<(String, Span)>| {
        out.extend(params.iter().map(|p| (p.name.clone(), p.span)))
    };
    // Of several blocks, the last one that starts before the cursor.
    let chosen = |blocks: &[&[Stmt]]| {
        let started = |b: &&[Stmt]| b.first().is_some_and(|s| s.span.start <= offset);
        blocks.iter().rposition(started)
    };
    match &s.kind {
        StmtKind::ActDecl {
            params: given,
            body,
            ..
        } => {
            params(given, out);
            block(body, offset, out);
        }
        StmtKind::ShapeDecl { methods, .. } => {
            for m in methods.iter().filter(|m| contains(m.span, offset)) {
                out.push(("self".into(), Span::default()));
                let given: Vec<Param> = without_self(&m.params);
                params(&given, out);
                block(&m.body, offset, out);
            }
        }
        StmtKind::ContractDecl { methods, .. } => {
            for m in methods.iter().filter(|m| contains(m.span, offset)) {
                out.push(("self".into(), Span::default()));
                params(&without_self(&m.params), out);
                block(m.body.as_deref().unwrap_or_default(), offset, out);
            }
        }
        StmtKind::When {
            then_branch,
            else_branch,
            ..
        } => {
            let other = else_branch.as_deref().unwrap_or_default();
            match chosen(&[then_branch, other]) {
                Some(0) => block(then_branch, offset, out),
                Some(_) => block(other, offset, out),
                None => {}
            }
        }
        StmtKind::Match { arms, .. } => {
            for arm in arms.iter().filter(|a| contains(a.span, offset)) {
                bindings(&arm.pattern, out);
                block(&arm.body, offset, out);
            }
        }
        StmtKind::LoopIn {
            var,
            value_var,
            body,
            ..
        } => {
            out.extend(value_var.iter().chain([var]).map(|n| (n.clone(), s.span)));
            block(body, offset, out);
        }
        StmtKind::LoopTimes { body, .. }
        | StmtKind::LoopWhile { body, .. }
        | StmtKind::Spawn { body } => block(body, offset, out),
        StmtKind::Try {
            body,
            error,
            handler,
        } => match chosen(&[body, handler]) {
            Some(1) => {
                out.extend(error.iter().map(|n| {
                    let mut at = s.span;
                    at.start = body.last().map_or(at.start, |s| s.span.end);
                    (n.clone(), at)
                }));
                block(handler, offset, out);
            }
            _ => block(body, offset, out),
        },
        _ => {}
    }
}

fn without_self(params: &[Param]) -> Vec<Param> {
    params.iter().filter(|p| p.name != "self").cloned().collect()
}

fn bindings(pattern: &MatchPattern, out: &mut Vec<(String, Span)>) {
    match pattern {
        MatchPattern::Bind { name, span } => out.push((name.clone(), *span)),
        MatchPattern::Variant { args, .. } => args.iter().for_each(|p| bindings(p, out)),
        MatchPattern::List { items, rest, span } => {
            items.iter().for_each(|p| bindings(p, out));
            out.extend(rest.iter().flatten().map(|n| (n.clone(), *span)));
        }
        MatchPattern::Map { fields, .. } => fields.iter().for_each(|(_, p)| bindings(p, out)),
        MatchPattern::Any(options) => options.iter().take(1).for_each(|p| bindings(p, out)),
        MatchPattern::Wildcard | MatchPattern::Expr(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text around `|`, which marks the place.
    fn mark(src: &str) -> (String, usize) {
        let at = src.find('§').unwrap();
        (src.replace('§', ""), at)
    }

    #[test]
    fn code_is_told_from_texts_and_comments() {
        for (src, expected) in [
            ("fijo x = §", true),
            ("decir \"hola §", false),
            ("decir \"hola {x§} y\"", true),
            ("decir \"hola {x} §y\"", false),
            ("decir \"{f(\"a§\")}\"", false),
            ("decir \"{f({a: 1}) + §}\"", true),
            ("decir \"abierto\n§", true),
            ("# ñandú §", false),
            ("# ñ\n§", true),
            ("###\nx §\n###", false),
            ("### x ###§", true),
            ("'''\n{ § }'''", false),
            ("\"\"\"\n \" {§}\"\"\"", true),
            ("\"\\\"§\"", false),
        ] {
            let (text, at) = mark(src);
            assert_eq!(is_code(&text, at), expected, "{src}");
        }
    }

    #[test]
    fn only_the_names_of_the_blocks_around_are_visible() {
        let (text, at) = mark(
            "accion f(a, b) {\n fijo x = 1\n si a { fijo no = 1\n } sino {\n  fijo si_ = 2\n  \
             map(b, \\e {\n   dato z = 3\n   decir §z\n  })\n }\n fijo tarde = 1\n \
             accion g(c) => c\n}",
        );
        let program = umbrix_eval::modules::parse_file(&text, 0).unwrap();
        let mut names: Vec<String> = locals_at(&program.stmts, at)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        names.sort();
        names.dedup();
        assert_eq!(names, ["a", "b", "e", "g", "si_", "x", "z"]);
    }
}
