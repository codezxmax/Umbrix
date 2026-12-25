//! The standard library, for whoever has not imported a module yet.

use super::analysis::{comment_above, header_of};
use super::text::Source;
use std::path::PathBuf;
use umbrix_ast::{Param, StmtKind, Type};
use umbrix_eval::modules::{embedded_modules, home_dir, is_private, parse_file};

pub struct Module {
    /// `std/math`
    pub path: String,
    /// The comment at the top of the file.
    pub summary: String,
    pub actions: Vec<Action>,
}

pub struct Action {
    pub name: String,
    pub label: String,
    pub comment: Option<String>,
}

pub fn read() -> Vec<Module> {
    embedded_modules()
        .iter()
        .map(|(file, text)| {
            let source = Source::new(text.to_string());
            let program = parse_file(text, 0).unwrap_or(umbrix_ast::Program { stmts: Vec::new() });
            let actions = program.stmts.iter().filter_map(|s| match &s.kind {
                StmtKind::ActDecl {
                    name,
                    params,
                    return_type,
                    ..
                } if !is_private(name) => Some(Action {
                    name: name.clone(),
                    label: label(name, params, return_type),
                    comment: comment_above(&source, s.span.start),
                }),
                _ => None,
            });
            Module {
                path: file.trim_end_matches(".urx").to_string(),
                summary: header_of(text).unwrap_or_default(),
                actions: actions.collect(),
            }
        })
        .collect()
}

fn label(name: &str, params: &[Param], ret: &Option<Type>) -> String {
    let params: Vec<String> = params
        .iter()
        .map(|p| {
            let ty = p.ty.as_ref().map(|t| format!(": {}", t)).unwrap_or_default();
            let optional = if p.default.is_some() { " = ..." } else { "" };
            format!("{}{}{}", p.name, ty, optional)
        })
        .collect();
    let ret = ret.as_ref().map(|t| format!(" -> {}", t)).unwrap_or_default();
    format!("accion {}({}){}", name, params.join(", "), ret)
}

/// Where the copies of the modules that travel inside this program are.
pub fn copies_folder() -> PathBuf {
    home_dir()
        .map(|h| h.join(".umbrix"))
        .unwrap_or_else(|| std::env::temp_dir().join("umbrix"))
        .join("fuentes")
        .join(env!("CARGO_PKG_VERSION"))
}

/// Writes a module of this program to a file, so the editor can show it.
pub fn copy_to_disk(name: &str, text: &str) -> Option<PathBuf> {
    let path = copies_folder().join(name);
    if std::fs::read_to_string(&path).is_ok_and(|now| now == text) {
        return Some(path);
    }
    std::fs::create_dir_all(path.parent()?).ok()?;
    std::fs::write(&path, text).ok()?;
    Some(path)
}
