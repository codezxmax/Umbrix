//! The VS Code extension: its catalogue, its colours and its conversation with the server.

use std::fs;
use umbrix_ast::{natives, Param, StmtKind};

mod sandbox;
use sandbox::*;

fn folder() -> std::path::PathBuf {
    repo().join("editors/vscode-umbrix")
}

/// Catalogue used by the extension to complete names, taken from the real sources.
fn completions() -> String {
    let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let entry = |name: &str, detail: &str| format!("[{}, {}]", quote(name), quote(detail));
    let section = |title: &str, items: Vec<String>| {
        format!("  {}: [\n    {}\n  ]", quote(title), items.join(",\n    "))
    };

    let mut globals = Vec::new();
    for n in natives::NATIVES.iter().filter(|n| n.module.is_empty()) {
        for name in n.aliases.iter().chain([&n.name]) {
            globals.push(entry(name, n.signature()));
        }
    }
    let mut out = vec![section("", globals)];
    for module in natives::module_names() {
        let members = natives::NATIVES
            .iter()
            .filter(|n| n.module == module)
            .map(|n| entry(n.name, n.signature()))
            .collect();
        out.push(section(module, members));
    }

    let mut files: Vec<std::path::PathBuf> = fs::read_dir(repo().join("std"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        let program = umbrix_parser::Parser::parse(umbrix_lexer::Lexer::tokenize(&text).unwrap());
        let mut acts = Vec::new();
        for stmt in program.unwrap().stmts {
            if let StmtKind::ActDecl {
                name,
                params,
                return_type,
                ..
            } = stmt.kind
            {
                if name.starts_with('_') {
                    continue;
                }
                let show = |p: &Param| {
                    let ty = p.ty.as_ref().map(|t| format!(": {t}")).unwrap_or_default();
                    let optional = if p.default.is_some() { "?" } else { "" };
                    format!("{}{optional}{ty}", p.name)
                };
                let params: Vec<String> = params.iter().map(show).collect();
                let ret = return_type.map(|t| format!(" -> {t}")).unwrap_or_default();
                acts.push(entry(&name, &format!("({}){ret}", params.join(", "))));
            }
        }
        let module = file.file_stem().unwrap().to_str().unwrap();
        out.push(section(&format!("std/{module}"), acts));
    }
    format!("{{\n{}\n}}\n", out.join(",\n"))
}

#[test]
fn vscode_completions_are_up_to_date() {
    let path = folder().join("completions.json");
    let expected = completions();
    if std::env::var_os("UMBRIX_ACTUALIZAR").is_some() {
        fs::write(&path, &expected).unwrap();
    }
    let actual = lines(&fs::read(&path).unwrap_or_default());
    assert!(
        actual == expected,
        "completions.json está desactualizado. Regenéralo con:\n  UMBRIX_ACTUALIZAR=1 cargo test -p umbrix-cli vscode"
    );
}

/// The versions of the package and of the file that the installers pick must agree.
#[test]
fn vscode_package_is_the_one_of_the_sources() {
    let text = fs::read_to_string(folder().join("package.json")).unwrap();
    let version = text.split("\"version\": \"").nth(1).unwrap();
    let version = version.split('"').next().unwrap();
    let mut packages: Vec<String> = fs::read_dir(repo().join("editors"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".vsix"))
        .collect();
    packages.sort();
    let expected = format!("umbrix-lang-{version}.vsix");
    assert!(packages.contains(&expected), "falta {expected}");
    // Like the scripts do: the greatest version.
    let number = |n: &String| -> Vec<u32> {
        let n = n.trim_start_matches("umbrix-lang-").trim_end_matches(".vsix");
        n.split('.').map(|p| p.parse().unwrap()).collect()
    };
    assert_eq!(packages.iter().max_by_key(|n| number(n)), Some(&expected));
}

#[test]
fn vscode_colours_know_every_native_function() {
    let grammar = fs::read_to_string(folder().join("syntaxes/umbrix.tmLanguage.json")).unwrap();
    for n in natives::NATIVES {
        let names = std::iter::once(&n.name).chain(n.aliases);
        for name in names.filter(|_| n.module.is_empty()) {
            let known = ["(", "|"].iter().any(|before| {
                ["|", ")"]
                    .iter()
                    .any(|after| grammar.contains(&format!("{before}{name}{after}")))
            });
            assert!(known || name.starts_with("__"), "falta '{name}' en la gramática");
        }
    }
    for module in natives::module_names() {
        assert!(grammar.contains(module), "falta el módulo '{module}'");
    }
}

#[test]
fn vscode_extension_talks_to_the_server() {
    if !has("node") {
        return;
    }
    let sb = Sandbox::new();
    let out = sb
        .command("node")
        .arg(folder().join("pruebas.js"))
        .arg(env!("CARGO_BIN_EXE_umbrix"))
        .output()
        .unwrap();
    assert_eq!(ok(out), "extensión: correcto\n");
}
