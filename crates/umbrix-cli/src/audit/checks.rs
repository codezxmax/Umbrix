//! What can be seen in the code without following any data: secrets, cookies, who may call
//! the server, and forms.

use super::rules::{self, Level, Rule};
use umbrix_ast::visit::{walk_expr, walk_stmts};
use umbrix_ast::{Expr, ExprKind, Program, Span, Stmt, StmtKind, TemplatePart};
use umbrix_eval::modules::plain_name;

pub struct Seen {
    pub rule: Rule,
    pub level: Level,
    pub at: Span,
    pub detail: String,
}

/// Looks at the files of the person in a whole program.
pub fn look(program: &Program, is_own: &dyn Fn(u32) -> bool) -> Vec<Seen> {
    let own: Vec<&Stmt> = program.stmts.iter().filter(|s| is_own(s.span.file)).collect();
    let mut exprs: Vec<&Expr> = Vec::new();
    let mut named: Vec<(&str, &Expr)> = Vec::new();
    for s in &own {
        walk_stmts(
            std::slice::from_ref(*s),
            &mut |s| {
                if let StmtKind::Binding { name, value, .. } = &s.kind {
                    named.push((name, value));
                }
            },
            &mut |e| exprs.push(e),
        );
    }
    for e in &exprs {
        if let ExprKind::Map(entries) | ExprKind::ShapeInit { fields: entries, .. } = &e.kind {
            named.extend(entries.iter().map(|(name, value)| (name.as_str(), value)));
        }
    }
    let calls: Vec<Call> = exprs.iter().filter_map(|e| Call::read(e)).collect();
    let mut out = Vec::new();
    secrets(&named, &exprs, &mut out);
    cookies(&calls, &mut out);
    servers(&calls, &named, &mut out);
    forms(&exprs, &calls, &mut out);
    out
}

struct Call<'a> {
    /// `con_cookie` or `web.serve`.
    name: String,
    args: &'a [Expr],
    at: Span,
}

impl<'a> Call<'a> {
    fn read(e: &'a Expr) -> Option<Self> {
        let ExprKind::Call { callee, args } = &e.kind else {
            return None;
        };
        let name = match &callee.kind {
            ExprKind::Ident(name) => plain_name(name),
            ExprKind::FieldAccess { object, field } => match &object.kind {
                ExprKind::Ident(m) => format!("{}.{}", m, field),
                _ => return None,
            },
            _ => return None,
        };
        Some(Self { name, args, at: e.span })
    }

    fn named(&self, name: &str) -> Option<&'a Expr> {
        self.args.iter().find_map(|a| match &a.kind {
            ExprKind::Named { name: n, value } if n == name => Some(&**value),
            _ => None,
        })
    }
}

fn text_of(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Text(t) => Some(t),
        _ => None,
    }
}

// ---------- Secrets ----------

/// How the keys of well-known services start.
const KNOWN_KEYS: [&str; 13] = [
    "sk-", "sk_live_", "rk_live_", "ghp_", "gho_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "AKIA", "AIza", "SG.",
    "-----BEGIN ",
];

fn is_known_key(text: &str) -> bool {
    KNOWN_KEYS.iter().any(|k| {
        let Some(rest) = text.trim_start().strip_prefix(k) else {
            return false;
        };
        match *k {
            "-----BEGIN " => rest.contains("PRIVATE KEY"),
            _ => rest.len() >= 16 && !rest.contains([' ', '<', '{', '*']) && has_mixture(rest),
        }
    })
}

/// Random keys mix letters and numbers; the words of an example do not.
fn has_mixture(text: &str) -> bool {
    let digits = text.chars().filter(char::is_ascii_digit).count();
    let letters = text.chars().filter(char::is_ascii_alphabetic).count();
    let mut different: Vec<char> = text.chars().collect();
    different.sort_unstable();
    different.dedup();
    digits >= 2 && letters >= 2 && different.len() >= 8
}

fn names_a_secret(name: &str) -> bool {
    let name = plain_name(name).to_lowercase();
    let words: Vec<&str> = name.split('_').collect();
    let has = |w: &str| words.contains(&w);
    has("secreto") || has("secret") || has("token") || has("password") || has("contraseña") || has("contrasena")
        || (has("clave") && (has("api") || has("maestra") || has("secreta") || words.len() == 1))
        || (has("key") && (has("api") || has("secret") || has("private")))
        || name == "apikey"
}

fn is_example(text: &str) -> bool {
    let text = text.to_lowercase();
    let words = ["ejemplo", "example", "prueba", "test", "demo", "xxx", "cambia", "changeme", "tu-", "tu_", "your", "...", "1234", "abcd", "aqui", "aquí"];
    words.iter().any(|w| text.contains(w))
}

fn secrets(named: &[(&str, &Expr)], exprs: &[&Expr], out: &mut Vec<Seen>) {
    let mut add = |at: Span, detail: String| {
        if !out.iter().any(|s: &Seen| s.at == at) {
            out.push(Seen { rule: rules::SECRET, level: Level::Serious, at, detail });
        }
    };
    for (name, value) in named {
        // `os.env("CLAVE") ?? "la-de-verdad"` also publishes it.
        let value = match &value.kind {
            ExprKind::Rescue { fallback, .. } => fallback,
            _ => *value,
        };
        let Some(text) = text_of(value) else {
            continue;
        };
        let is_key = text.len() >= 12 && !text.contains([' ', '/', '\n']) && has_mixture(text);
        if names_a_secret(name) && is_key && !is_example(text) {
            add(value.span, format!("'{}' tiene un valor que parece de verdad", plain_name(name)));
        }
    }
    for e in exprs {
        if text_of(e).is_some_and(is_known_key) {
            add(e.span, "Este texto tiene la forma de una clave de un servicio conocido".into());
        }
    }
}

// ---------- Cookies and servers ----------

fn cookies(calls: &[Call], out: &mut Vec<Seen>) {
    for call in calls.iter().filter(|c| c.name == "con_cookie" || c.name.ends_with(".con_cookie")) {
        let is_forgotten = call.args.get(2).and_then(text_of) == Some("");
        let given = call.named("segura").or_else(|| {
            let fifth = call.args.get(4)?;
            (!matches!(fifth.kind, ExprKind::Named { .. })).then_some(fifth)
        });
        let is_missing = given.is_none_or(|g| g.kind == ExprKind::Bool(false));
        if is_missing && !is_forgotten {
            let name = call.args.get(1).and_then(text_of).unwrap_or("la cookie");
            let detail = format!("'{}' no lleva 'segura'", name);
            out.push(Seen { rule: rules::COOKIE, level: Level::Notice, at: call.at, detail });
        }
    }
}

fn is_for_this_computer(address: &str) -> bool {
    address == "::1" || address == "localhost" || address.starts_with("127.")
}

fn servers(calls: &[Call], named: &[(&str, &Expr)], out: &mut Vec<Seen>) {
    let uses = |names: &[&str]| calls.iter().any(|c| names.contains(&c.name.as_str()));
    let has_sessions = uses(&["con_cookie", "session_crear", "session_leer"]);
    for call in calls.iter().filter(|c| matches!(c.name.as_str(), "web.serve" | "http.serve" | "router_iniciar")) {
        let options = call.named("opciones").or_else(|| call.args.get(2));
        // `{ ... }` there, or in the variable that is there.
        let options = match options.map(|o| (&o.kind, o)) {
            Some((ExprKind::Ident(name), o)) => named.iter().find(|(n, _)| n == name).map_or(o, |(_, v)| v),
            Some((_, o)) => o,
            None => continue,
        };
        let ExprKind::Map(entries) = &options.kind else {
            continue;
        };
        let option = |name: &str| entries.iter().find(|(k, _)| k == name).map(|(_, v)| v);
        let is_any = |e: &Expr| match &e.kind {
            ExprKind::List(items) => items.iter().any(|i| text_of(i) == Some("*")),
            _ => text_of(e) == Some("*"),
        };
        if let Some(cors) = option("cors").filter(|c| is_any(c)) {
            // With a session, the ones that visit have something to lose.
            let level = if has_sessions { Level::Serious } else { Level::Notice };
            let detail = if has_sessions { "Y este programa tiene sesiones" } else { "" };
            out.push(Seen { rule: rules::CORS, level, at: cors.span, detail: detail.into() });
        }
        let is_behind = option("proxy").is_some_and(|p| p.kind != ExprKind::Bool(false));
        if let Some(address) = option("direccion").filter(|_| !is_behind) {
            if let Some(text) = text_of(address).filter(|t| !is_for_this_computer(t)) {
                let detail = format!("'direccion' es {}", text);
                out.push(Seen { rule: rules::OPEN, level: Level::Notice, at: address.span, detail });
            }
        }
    }
}

// ---------- Forms ----------

/// The whole text of a template or a tag, and the values inside it.
fn pieces(e: &Expr) -> Option<(String, Vec<&Expr>)> {
    if let Some(tagged) = e.as_tagged_text() {
        let text = tagged.parts.iter().filter_map(text_of).collect::<Vec<_>>().join("\u{1}");
        return Some((text, tagged.values.iter().collect()));
    }
    match &e.kind {
        ExprKind::Text(t) => Some((t.clone(), Vec::new())),
        ExprKind::Template(parts) => {
            let mut text = String::new();
            let mut values = Vec::new();
            for part in parts {
                match part {
                    TemplatePart::Literal(t) => text.push_str(t),
                    TemplatePart::Expr(e) => {
                        text.push('\u{1}');
                        values.push(e);
                    }
                }
            }
            Some((text, values))
        }
        _ => None,
    }
}

/// The forms that send with POST in a page, as they are written.
fn posting_forms(html: &str) -> Vec<&str> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(start) = lower[from..].find("<form").map(|i| from + i) {
        let end = lower[start..].find("</form").map_or(html.len(), |i| start + i);
        let head = &lower[start..lower[start..].find('>').map_or(end, |i| start + i)];
        if head.replace(['"', '\'', ' '], "").contains("method=post") {
            out.push(&html[start..end]);
        }
        from = end.max(start + 5);
    }
    out
}

fn forms(exprs: &[&Expr], calls: &[Call], out: &mut Vec<Seen>) {
    let uses = |names: &[&str]| calls.iter().any(|c| names.iter().any(|n| c.name.ends_with(n)));
    // Without a session there is nobody to impersonate.
    if !uses(&["session_crear", "session_leer", "con_cookie"]) {
        return;
    }
    let checks = uses(&["csrf_valido"]);
    // The fixed pieces of a tagged text are not pages by themselves.
    let tagged: Vec<Span> = exprs.iter().filter(|e| e.as_tagged_text().is_some()).filter_map(|e| match &e.kind {
        ExprKind::Call { args, .. } => args.first().map(|a| a.span),
        _ => None,
    }).collect();
    for e in exprs {
        if matches!(e.kind, ExprKind::Text(_)) && tagged.contains(&e.span) {
            continue;
        }
        let Some((text, values)) = pieces(e) else {
            continue;
        };
        let mut has_code = text.contains("_csrf");
        for v in values {
            walk_expr(v, &mut |_| {}, &mut |e| {
                if let ExprKind::Ident(name) = &e.kind {
                    has_code |= plain_name(name).contains("csrf");
                }
            });
        }
        for form in posting_forms(&text) {
            // Whoever is entering has no session yet.
            let is_entering = form.to_ascii_lowercase().replace(['"', '\''], "").contains("type=password");
            if is_entering || (has_code && checks) {
                continue;
            }
            let detail = match has_code {
                true => "Lo lleva, pero nadie llama a csrf_valido() al recibirlo",
                false => "",
            };
            out.push(Seen { rule: rules::FORGED, level: Level::Notice, at: e.span, detail: detail.into() });
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_looks_like_one() {
        for yes in ["sk-proj-a8Kd92LmQ0zX71bVnT3e", "ghp_16C7e42F292c6912E7710c838347Ae178B4a", "-----BEGIN RSA PRIVATE KEY-----\nMII", "AKIAIOSF5DNN7ABCDEFG"] {
            assert!(is_known_key(yes), "{yes}");
        }
        for no in ["sk-", "sk-tu-clave-de-openai-aqui", "ghp_xxxxxxxxxxxxxxxxxxxxxxxx", "skate park", "AIza", "-----BEGIN CERTIFICATE-----"] {
            assert!(!is_known_key(no), "{no}");
        }
        for name in ["API_KEY", "clave_api", "token", "SECRETO", "db_password", "clave"] {
            assert!(names_a_secret(name), "{name}");
        }
        for name in ["claves", "campo_clave", "tecla", "tokens", "key", "clave_foranea"] {
            assert!(!names_a_secret(name), "{name}");
        }
    }

    #[test]
    fn only_forms_that_post_count() {
        let html = "<form><input></form><FORM Method='POST' action=\"/a\">x</FORM><form method=post>y";
        assert_eq!(posting_forms(html), ["<FORM Method='POST' action=\"/a\">x", "<form method=post>y"]);
        assert!(posting_forms("<form method=\"get\"></form>").is_empty());
    }
}
