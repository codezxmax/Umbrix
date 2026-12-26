//! `umbrix doc`: a page with what each module offers, taken from its code and comments.

use std::fs;
use std::path::Path;
use umbrix_ast::{FieldDef, Param, Program, Stmt, StmtKind, Type};
use umbrix_eval::stdlib::escape_html;
use umbrix_lexer::Lexer;
use umbrix_parser::Parser;

const PAGE: &str = include_str!("doc.html");

/// Writes the page for the modules of a folder. Returns how many there are.
pub fn generate(dir: &Path, output: &Path) -> Result<usize, String> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("No se pudo leer la carpeta '{}': {}", dir.display(), e))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "urx"))
        .collect();
    files.sort();

    let folder = dir.file_name().unwrap_or_default().to_string_lossy();
    let mut index = String::new();
    let mut body = String::new();
    for file in &files {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let source = fs::read_to_string(file)
            .map_err(|e| format!("No se pudo leer '{}': {}", file.display(), e))?
            .replace("\r\n", "\n");
        let program = Lexer::tokenize(&source)
            .and_then(Parser::parse)
            .map_err(|errs| {
                errs.iter()
                    .map(|e| e.format_with_source(&file.display().to_string(), &source))
                    .collect::<String>()
            })?;
        let name = escape_html(&name);
        index.push_str(&format!("<li><a href=\"#{name}\">{name}</a></li>\n"));
        body.push_str(&format!(
            "<section id=\"{name}\">\n<h2>{name}</h2>\n<pre class=\"usar\"><code>usar \"{}/{name}\"</code></pre>\n{}{}</section>\n",
            escape_html(&folder),
            paragraphs(&header(&source)),
            members(&program, &source)
        ));
    }
    let html = PAGE
        .replace("@@INDICE@@", &index)
        .replace("@@MODULOS@@", &body);
    if let Some(parent) = output.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(output, html)
        .map_err(|e| format!("No se pudo escribir '{}': {}", output.display(), e))?;
    Ok(files.len())
}

/// What each part of an explanation is: a paragraph, a list, or an example, which has more
/// margin than the rest.
#[derive(PartialEq, Clone, Copy)]
enum Part {
    Text,
    List,
    Example,
}

fn paragraphs(text: &str) -> String {
    let mut parts: Vec<(Part, Vec<&str>)> = Vec::new();
    // Whether the last line was empty, and the kind of the part that is open.
    let (mut apart, mut open) = (true, None);
    for line in text.lines() {
        if line.trim().is_empty() {
            apart = true;
            continue;
        }
        let kind = match open {
            // The second line of an item has margin too.
            Some(Part::List) if !apart && line.starts_with("  ") => Part::List,
            _ if line.starts_with("- ") => Part::List,
            _ if line.starts_with("  ") => Part::Example,
            _ => Part::Text,
        };
        match parts.last_mut() {
            Some((last, lines)) if *last == kind && (!apart || kind == Part::Example) => {
                if apart {
                    lines.push("");
                }
                lines.push(line);
            }
            _ => parts.push((kind, vec![line])),
        }
        (apart, open) = (false, Some(kind));
    }
    parts.iter().map(|(kind, lines)| part(*kind, lines)).collect()
}

fn part(kind: Part, lines: &[&str]) -> String {
    match kind {
        Part::Text => format!("<p>{}</p>\n", inline_code(&lines.join("\n"))),
        Part::List => {
            let text = lines.join("\n");
            let items = text.strip_prefix("- ").unwrap_or(&text).split("\n- ");
            let items: String = items.map(|i| format!("<li>{}</li>\n", inline_code(i))).collect();
            format!("<ul>\n{}</ul>\n", items)
        }
        Part::Example => {
            format!("<pre class=\"ejemplo\"><code>{}</code></pre>\n", escape_html(&without_margin(lines)))
        }
    }
}

/// The lines without the margin that all of them have.
fn without_margin(lines: &[&str]) -> String {
    let margin = |l: &&str| l.len() - l.trim_start_matches(' ').len();
    let common = lines.iter().filter(|l| !l.trim().is_empty()).map(margin).min().unwrap_or(0);
    let shown: Vec<&str> = lines.iter().map(|l| l.get(common..).unwrap_or("").trim_end()).collect();
    shown.join("\n")
}

/// `nombre` between backquotes is shown as code.
fn inline_code(text: &str) -> String {
    text.split('`')
        .enumerate()
        .map(|(i, part)| {
            if i % 2 == 1 {
                format!("<code>{}</code>", escape_html(part))
            } else {
                escape_html(part)
            }
        })
        .collect()
}

/// The `###` comment at the top of the file, without the line that repeats its name. The
/// examples keep their margin.
pub fn header(source: &str) -> String {
    let Some(rest) = source.trim_start().strip_prefix("###") else {
        return String::new();
    };
    let text = rest.split("###").next().unwrap_or_default();
    let joined = without_margin(&text.lines().skip_while(|l| l.trim().is_empty()).collect::<Vec<_>>());
    let joined = joined.trim();
    match joined.split_once('—') {
        Some((name, about)) if name.contains(".urx") && !name.contains('\n') => {
            about.trim().to_string()
        }
        _ => joined.to_string(),
    }
}

/// The `#` comments right above a line.
pub fn comment_above(source: &str, line: usize) -> String {
    let before: Vec<&str> = source.lines().take(line.saturating_sub(1)).collect();
    let mut found: Vec<&str> = before
        .iter()
        .rev()
        .map(|l| l.trim())
        .take_while(|l| l.starts_with('#') && !l.starts_with("###"))
        .map(|l| l.trim_start_matches('#').trim())
        .collect();
    found.reverse();
    // `# ---------- Título ----------` separates parts of the file.
    found.retain(|l| !l.starts_with("---") && !l.starts_with("==="));
    found.join(" ").trim().to_string()
}

fn ty(t: &Option<Type>) -> String {
    t.as_ref().map(|t| format!(": {}", t)).unwrap_or_default()
}

fn params(params: &[Param]) -> String {
    let shown: Vec<String> = params
        .iter()
        .filter(|p| p.name != "self")
        .map(|p| {
            let default = if p.default.is_some() { " = …" } else { "" };
            format!("{}{}{}", p.name, ty(&p.ty), default)
        })
        .collect();
    shown.join(", ")
}

fn fields(fields: &[FieldDef]) -> String {
    let shown: Vec<String> = fields
        .iter()
        .map(|f| format!("{}{}", f.name, ty(&f.ty)))
        .collect();
    shown.join(", ")
}

fn returns(t: &Option<Type>) -> String {
    t.as_ref().map(|t| format!(" -> {}", t)).unwrap_or_default()
}

/// Everything public that the module declares, in the order of the file.
fn members(program: &Program, source: &str) -> String {
    let items: String = program
        .stmts
        .iter()
        .filter_map(|s| signature(s).map(|sig| (s, sig)))
        .map(|(s, sig)| {
            let about = comment_above(source, s.span.line);
            let about = if about.is_empty() {
                String::new()
            } else {
                format!("<dd>{}</dd>", inline_code(&about))
            };
            format!("<dt><code>{}</code></dt>{}\n", escape_html(&sig), about)
        })
        .collect();
    if items.is_empty() {
        String::new()
    } else {
        format!("<dl>\n{}</dl>\n", items)
    }
}

fn generics(names: &[String]) -> String {
    if names.is_empty() {
        String::new()
    } else {
        format!("<{}>", names.join(", "))
    }
}

/// How a public declaration is written, without its body.
pub fn signature(stmt: &Stmt) -> Option<String> {
    let public = |name: &String| !name.starts_with('_');
    Some(match &stmt.kind {
        StmtKind::ActDecl {
            name,
            type_params,
            params: ps,
            return_type,
            ..
        } if public(name) => {
            format!("{}{}({}){}", name, generics(type_params), params(ps), returns(return_type))
        }
        StmtKind::ShapeDecl {
            name,
            type_params,
            fields: fs,
            methods,
            ..
        } if public(name) => {
            let mut out = format!("estructura {}{} {{ {} }}", name, generics(type_params), fields(fs));
            for m in methods.iter().filter(|m| public(&m.name)) {
                out.push_str(&format!(
                    "\n    .{}({}){}",
                    m.name,
                    params(&m.params),
                    returns(&m.return_type)
                ));
            }
            out
        }
        StmtKind::EnumDecl {
            name,
            type_params,
            variants,
        } if public(name) => {
            let shown: Vec<String> = variants
                .iter()
                .map(|v| {
                    if v.fields.is_empty() {
                        v.name.clone()
                    } else {
                        format!("{}({})", v.name, fields(&v.fields))
                    }
                })
                .collect();
            format!("opciones {}{} {{ {} }}", name, generics(type_params), shown.join(", "))
        }
        StmtKind::ContractDecl { name, methods } if public(name) => {
            let mut out = format!("contrato {}", name);
            for m in methods {
                out.push_str(&format!(
                    "\n    .{}({}){}",
                    m.name,
                    params(&m.params),
                    returns(&m.return_type)
                ));
            }
            out
        }
        StmtKind::Binding {
            name,
            mutable: false,
            ty: t,
            ..
        } if public(name) => format!("fijo {}{}", name, ty(t)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explanation_has_paragraphs_lists_and_examples() {
        let text = "Uno\ndos.\n\n  fijo a = \"<b>\"\n\n    decir a\n\nTres:\n- `x`\n  sigue\n- y";
        let html = "<p>Uno\ndos.</p>\n<pre class=\"ejemplo\"><code>fijo a = &quot;&lt;b&gt;&quot;\n\n  decir a</code></pre>\n\
                    <p>Tres:</p>\n<ul>\n<li><code>x</code>\n  sigue</li>\n<li>y</li>\n</ul>\n";
        assert_eq!(paragraphs(text), html);
    }

    #[test]
    fn describes_what_a_module_offers() {
        let source = "###\n  std/x.urx — Cosas `útiles`.\n\n  Más.\n###\n# Suma <dos>\n# números\naccion sumar<T>(a: T, b: int = 1) -> T => a\naccion _oculta() => 1\nopciones E { A, B(n: int) }\nestructura P { x: int\n  accion doble(self) -> int => self.x }\n";
        assert_eq!(header(source), "Cosas `útiles`.\n\nMás.");
        let program = Parser::parse(Lexer::tokenize(source).unwrap()).unwrap();
        let html = members(&program, source);
        assert!(html.contains("sumar&lt;T&gt;(a: T, b: int = …) -&gt; T"), "{html}");
        assert!(html.contains("<dd>Suma &lt;dos&gt; números</dd>"));
        assert!(html.contains("opciones E { A, B(n: int) }"));
        assert!(html.contains("\n    .doble() -&gt; int"));
        assert!(!html.contains("_oculta"));
    }
}
