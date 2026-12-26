//! `umbrix build --web` and `--node`: turns a program into one self-contained HTML page or
//! JavaScript file.
//!
//! `generator` writes the program itself, and the small runtime in `runtime.js` reproduces
//! the interpreter's rules (64-bit integers, rescues, shapes...).

use crate::generator::{generate, js_str};
use umbrix_ast::visit::walk_stmts;
use umbrix_ast::{ExprKind, Program};
use umbrix_eval::modules::{resource, resources};
use umbrix_eval::stdlib::escape_html;

const BROWSER: &str = include_str!("browser.js");
const PAGE: &str = include_str!("page.html");

pub struct Page {
    pub html: String,
    /// Native functions the program mentions that a browser cannot provide.
    pub unavailable: Vec<String>,
}

/// A program for Node.
pub struct Script {
    pub js: String,
    /// Native functions the program mentions that Node does not have here.
    pub unavailable: Vec<String>,
}

pub fn build_script(program: &Program) -> Script {
    let used = mentioned_natives(program);
    // `umbrix.recurso` needs its files next to the program.
    let files = if used.iter().any(|(module, _)| module == "umbrix") {
        let files: Vec<String> = resources()
            .map(|(name, text)| format!("  [{}, {}],\n", js_str(name), js_str(text)))
            .collect();
        format!(", [\n{}]", files.concat())
    } else {
        String::new()
    };
    Script {
        js: script(program, js_file("js/node.js"), &files),
        unavailable: missing_in(Host::Node, used),
    }
}

fn js_file(name: &str) -> &'static str {
    resource(name).expect("embedded by umbrix-eval")
}

/// The runtime for `host` followed by the program.
fn script(program: &Program, host: &str, files: &str) -> String {
    format!(
        "{}\n\n{}\n__run(async function () {{\n{}}}{});\n",
        host.trim_end(),
        js_file("js/runtime.js").trim_end(),
        generate(&program.stmts),
        files
    )
}

pub fn build_page(program: &Program, title: &str) -> Page {
    let script = script(program, BROWSER, "");
    // Each placeholder is replaced once, so program text containing one stays intact.
    let mut html = String::new();
    let mut rest = PAGE;
    for (mark, value) in [
        ("@@TITLE@@", escape_html(title)),
        // Inside <script> only these sequences could end or alter the element.
        (
            "@@SCRIPT@@",
            script.replace("</", "<\\/").replace("<!--", "<\\!--"),
        ),
    ] {
        let (before, after) = rest.split_once(mark).expect("placeholder in page.html");
        html.push_str(before);
        html.push_str(&value);
        rest = after;
    }
    html.push_str(rest);
    Page {
        html,
        unavailable: missing_in(Host::Browser, mentioned_natives(program)),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Host {
    Browser,
    Node,
}

/// Every `modulo.funcion` in the program, and `("puente", lenguaje)`, without repetitions.
fn mentioned_natives(program: &Program) -> Vec<(String, String)> {
    let mut found = Vec::new();
    walk_stmts(&program.stmts, &mut |_| {}, &mut |e| {
        let name = match &e.kind {
            ExprKind::Bridge { lang, .. } => ("puente".to_string(), lang.clone()),
            ExprKind::FieldAccess { object, field } => match &object.kind {
                ExprKind::Ident(module) => (module.clone(), field.clone()),
                _ => return,
            },
            // Without a module: what is taken from other languages.
            ExprKind::Call { callee, args } => {
                let text = |i: usize| match args.get(i).map(|a| &a.kind) {
                    Some(ExprKind::Text(s)) => s.as_str(),
                    _ => "",
                };
                match &callee.kind {
                    ExprKind::Ident(f) if f == "__externo" => {
                        (String::new(), format!("usar {} \"{}\"", text(0), text(1)))
                    }
                    ExprKind::Ident(f) if f == "__externo_c" => {
                        (String::new(), format!("externo \"{}\"", text(0)))
                    }
                    _ => return,
                }
            }
            _ => return,
        };
        if !found.contains(&name) {
            found.push(name);
        }
    });
    found
}

/// The functions that fail when they are called, as shown to the person who builds.
fn missing_in(host: Host, used: Vec<(String, String)>) -> Vec<String> {
    let missing = |module: &str, name: &str| match (module, name) {
        ("canal", "turno") => false,
        ("" | "puente" | "externo" | "sqlite" | "canal" | "tensor", _)
        | ("os", "notify" | "launch_window")
        | ("web" | "http", "serve")
        | ("http", "stream")
        | ("umbrix", "firma")
        | ("web", "file" | "send" | "close")
        | ("crypto", "hash_password" | "verify_password") => true,
        ("http" | "lienzo", _) => host == Host::Node,
        ("fs" | "umbrix", _)
        | ("os", "env" | "exit" | "cwd" | "run")
        | ("time", "sleep")
        | ("crypto", "sha256_file") => host == Host::Browser,
        _ => false,
    };
    used.into_iter()
        .filter(|(module, name)| missing(module, name))
        .map(|(module, name)| match module.as_str() {
            "puente" => format!("puente {}", name),
            "" => name,
            _ => format!("{}.{}", module, name),
        })
        .collect()
}
