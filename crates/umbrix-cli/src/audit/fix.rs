//! How a line would look once fixed, when it is simple enough to say it exactly.

use super::rules::Danger;
use umbrix_ast::natives::module_names;
use umbrix_ast::visit::walk_stmts;
use umbrix_ast::{Expr, ExprKind, Program, Span, TemplatePart};
use umbrix_eval::modules::plain_name;

/// Longest replacement worth showing in one line.
const MAX_SHOWN: usize = 160;

/// The new code for the call at a place, with the module that it needs.
pub fn exact(program: &Program, source: &str, danger: Danger, at: Span) -> Option<(String, &'static str)> {
    let mut found = None;
    walk_stmts(&program.stmts, &mut |_| {}, &mut |e| {
        if e.span == at && matches!(e.kind, ExprKind::Call { .. }) && found.is_none() {
            found = Some(e);
        }
    });
    let ExprKind::Call { callee, args } = &found?.kind else {
        return None;
    };
    let name = match &callee.kind {
        ExprKind::Ident(name) => plain_name(name),
        ExprKind::FieldAccess { object, field } => match &object.kind {
            ExprKind::Ident(m) if module_names().contains(&m.as_str()) => format!("{}.{}", m, field),
            _ => format!(".{}", field),
        },
        _ => return None,
    };
    let code = |e: &Expr| source.get(e.span.start..e.span.end).filter(|c| !c.contains('\n'));
    let (text, module) = match (danger, name.as_str(), args.as_slice()) {
        (Danger::Sql, "sqlite.query" | "sqlite.exec", [db, query]) => {
            let action = if name == "sqlite.query" { "consultar" } else { "ejecutar" };
            (format!("sql{}.{}({})", sql(query, code(query)?)?, action, code(db)?), "std/sql")
        }
        (Danger::Sql, "sql_query" | "sql_exec", [db, query]) => {
            (format!("{}({}, sql{})", name, code(db)?, sql(query, code(query)?)?), "std/sql")
        }
        (Danger::Sql, ".consultar" | ".ejecutar", [query]) => {
            let object = source.get(at.start..query.span.start).filter(|c| !c.contains('\n'))?;
            (format!("{}sql{})", object, sql(query, code(query)?)?), "std/sql")
        }
        (Danger::Html, "web.html", [page]) => (format!("web.html(html{})", html(page, code(page)?)?), "std/html"),
        (Danger::Shell, "shell_run", [order]) => {
            (format!("comando{}.ejecutar()", command(order, code(order)?)?), "std/comando")
        }
        (Danger::Redirect, "redirigir", [to]) => (format!("redirigir(destino_local({}))", code(to)?), "std/web"),
        _ => return None,
    };
    (text.chars().count() <= MAX_SHOWN).then_some((text, module))
}

/// The fixed parts of a text in one line whose values are all plain data: a text made from
/// others would change its meaning inside a tag.
fn fixed_parts(e: &Expr) -> Option<Vec<&str>> {
    let ExprKind::Template(parts) = &e.kind else {
        return None;
    };
    let mut out = Vec::new();
    for part in parts {
        match part {
            TemplatePart::Literal(t) => out.push(t.as_str()),
            TemplatePart::Expr(e) if is_data(e) => {}
            TemplatePart::Expr(_) => return None,
        }
    }
    Some(out)
}

fn is_data(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Ident(_) => true,
        ExprKind::FieldAccess { object, .. } => is_data(object),
        ExprKind::Index { object, index } => is_data(object) && matches!(index.kind, ExprKind::Text(_) | ExprKind::Int(_)),
        ExprKind::Rescue { expr, fallback } => is_data(expr) && matches!(fallback.kind, ExprKind::Text(_)),
        ExprKind::Call { callee, args } => is_escape(callee) && args.iter().all(is_data),
        _ => false,
    }
}

fn is_escape(callee: &Expr) -> bool {
    matches!(&callee.kind, ExprKind::FieldAccess { object, field }
        if field == "escape" && matches!(&object.kind, ExprKind::Ident(m) if m == "web"))
}

/// Without the quotes around each value, that the tag does not need.
fn sql(e: &Expr, code: &str) -> Option<String> {
    let parts = fixed_parts(e)?;
    // `LIKE '%{x}%'` or the name of a table are not just a value.
    let fine = parts.windows(2).all(|w| {
        let before = w[0].trim_end();
        let is_quoted = before.ends_with('\'') && w[1].starts_with('\'');
        let after_sign = before.ends_with(['=', '<', '>', '(', ',']);
        is_quoted || (after_sign && !w[1].starts_with('\''))
    });
    let last = parts.last().is_some_and(|p| code.trim_end_matches('"').ends_with(&p.replace('"', "\\\"")));
    let ends_in_value = !last && parts.last().is_some_and(|p| p.trim_end().ends_with(['=', '<', '>', '(', ',']));
    (fine && (last || ends_in_value) && !code.contains("\\\"")).then(|| code.replace("'{", "{").replace("}'", "}"))
}

fn html(e: &Expr, code: &str) -> Option<String> {
    let parts = fixed_parts(e)?;
    let lower = parts.join(" ").to_lowercase();
    if lower.contains("<script") || lower.contains("<style") {
        return None;
    }
    Some(without_escapes(code))
}

/// `{web.escape(x)}` is `{x}` inside `html"..."`.
fn without_escapes(code: &str) -> String {
    let mut out = String::new();
    let mut rest = code;
    while let Some(at) = rest.find("{web.escape(") {
        let inside = &rest[at + "{web.escape(".len()..];
        let Some(end) = inside.find(")}") else {
            break;
        };
        out.push_str(&rest[..at]);
        out.push_str(&format!("{{{}}}", &inside[..end]));
        rest = &inside[end + 2..];
    }
    out + rest
}

fn command(e: &Expr, code: &str) -> Option<String> {
    let parts = fixed_parts(e)?;
    let uses_terminal = parts.iter().any(|p| p.contains(['|', '>', '<', ';', '&', '$', '*', '`', '"', '~']));
    let starts_fixed = parts.first().is_some_and(|p| p.trim_start().contains(' ')) && !code.starts_with("\"{");
    (!uses_terminal && starts_fixed).then(|| code.replace("'{", "{").replace("}'", "}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbrix_eval::modules::parse_file;

    fn fixed(danger: Danger, code: &str) -> Option<String> {
        let program = parse_file(code, 0).unwrap();
        let mut at = Span::default();
        walk_stmts(&program.stmts, &mut |_| {}, &mut |e| {
            if at == Span::default() && matches!(e.kind, ExprKind::Call { .. }) {
                at = e.span;
            }
        });
        exact(&program, code, danger, at).map(|(text, _)| text)
    }

    #[test]
    fn simple_lines_are_rewritten() {
        for (danger, code, expected) in [
            (Danger::Sql, r#"sqlite.query(DB, "SELECT * FROM t WHERE a = '{x}' AND b > {r.y}")"#, r#"sql"SELECT * FROM t WHERE a = {x} AND b > {r.y}".consultar(DB)"#),
            (Danger::Sql, r#"sqlite.exec(DB, "DELETE FROM t WHERE a = {x}")"#, r#"sql"DELETE FROM t WHERE a = {x}".ejecutar(DB)"#),
            (Danger::Sql, r#"bd.consultar("SELECT 1 WHERE a = '{x}'")"#, r#"bd.consultar(sql"SELECT 1 WHERE a = {x}")"#),
            (Danger::Html, r#"web.html("<b>{web.escape(x)}</b>{y}")"#, r#"web.html(html"<b>{x}</b>{y}")"#),
            (Danger::Shell, r#"shell_run("convert '{a}' x.png")"#, r#"comando"convert {a} x.png".ejecutar()"#),
            (Danger::Redirect, "redirigir(f.volver)", "redirigir(destino_local(f.volver))"),
        ] {
            assert_eq!(fixed(danger, code).as_deref(), Some(expected), "{code}");
        }
    }

    #[test]
    fn what_would_change_its_meaning_is_not() {
        for (danger, code) in [
            (Danger::Sql, r#"sqlite.query(DB, "SELECT * FROM {tabla}")"#),
            (Danger::Sql, r#"sqlite.query(DB, "SELECT * FROM t WHERE a LIKE '%{x}%'")"#),
            (Danger::Sql, r#"sqlite.query(DB, "SELECT * FROM t ORDER BY {x}")"#),
            (Danger::Sql, r#"sqlite.query(DB, "SELECT * FROM t WHERE {filtro(x)}")"#),
            (Danger::Html, r#"web.html("<ul>{join(filas, "")}</ul>")"#),
            (Danger::Html, r#"web.html("<script>var a = '{x}'</script>")"#),
            (Danger::Shell, r#"shell_run("ls {x} | wc")"#),
            (Danger::Shell, r#"shell_run("{x} -l")"#),
        ] {
            assert_eq!(fixed(danger, code), None, "{code}");
        }
    }
}
