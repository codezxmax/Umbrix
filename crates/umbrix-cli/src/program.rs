//! Loading a program from its file, which almost every command starts with.

use crate::isolation;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use umbrix_ast::{Diagnostic, Program};
use umbrix_eval::modules::{LoadError, Project, Sources};
use umbrix_eval::{foreign, Interpreter};
use umbrix_typecheck::TypeChecker;

pub fn read_source(path: &str) -> String {
    match fs::read_to_string(path) {
        Ok(content) => content,
        Err(e) => {
            eprintln!("No se pudo leer '{}': {}", path, e);
            process::exit(1);
        }
    }
}

pub fn base_dir_of(path: &str) -> &Path {
    match Path::new(path).parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

/// Shows errors as a person reads them, with advice for the habits of other languages.
pub fn print_errors(sources: &Sources, errors: &[Diagnostic]) {
    let mut errors = errors.to_vec();
    foreign::advise(&mut errors, sources);
    for d in &errors {
        eprint!("{}", sources.format(d));
    }
}

/// Loads a program with its modules and checks the types of all of them.
pub fn load(name: &str, text: &str, folder: &Path, strict: bool) -> Result<Project, LoadError> {
    let explained = |mut e: LoadError| {
        foreign::advise(&mut e.errors, &e.sources);
        e
    };
    let project = Project::load(name, text, folder).map_err(explained)?;
    let modules: Vec<(&Program, bool)> = project
        .modules
        .iter()
        .map(|m| (&m.program, !m.is_std))
        .collect();
    match TypeChecker::check_project(&project.main, &modules, strict) {
        Ok(_) => Ok(project),
        Err(errors) => Err(explained(LoadError {
            errors,
            sources: project.sources,
        })),
    }
}

/// The same for a file, showing its errors.
pub fn load_and_check(path: &str, strict: bool) -> Result<Project, i32> {
    let source = read_source(path);
    load(path, &source, base_dir_of(path), strict).map_err(|e| {
        print_errors(&e.sources, &e.errors);
        1
    })
}

/// Runs a loaded program after `prepare`, showing its error if it fails. Returns the exit
/// code.
pub fn run(path: &str, project: &Project, prepare: impl FnOnce(&mut Interpreter)) -> i32 {
    run_with(path, project, prepare, |found, sources| {
        print_errors(sources, std::slice::from_ref(found));
    })
}

/// The same, giving the error to `on_error`.
pub fn run_with(
    path: &str,
    project: &Project,
    prepare: impl FnOnce(&mut Interpreter),
    on_error: impl FnOnce(&Diagnostic, &Sources),
) -> i32 {
    if let Err(e) = isolation::enter(path) {
        eprintln!("{}", e);
        return 1;
    }
    let mut interp = Interpreter::new();
    interp.set_base_dir(base_dir_of(path));
    prepare(&mut interp);
    let failed = interp.run_project(project);
    if let Err(err) = &failed {
        on_error(err, interp.sources());
    }
    interp.finish();
    i32::from(failed.is_err())
}

/// A path as the person knows it: from the current folder when it is inside.
pub fn shown_path(path: &str) -> String {
    let path = Path::new(path);
    let inside = std::env::current_dir()
        .and_then(|d| d.canonicalize())
        .ok()
        .and_then(|d| {
            let full = path.canonicalize().ok()?;
            full.strip_prefix(d).ok().map(Path::to_path_buf)
        });
    let shown = match inside {
        Some(inside) => inside,
        // The modules that come with Umbrix.
        None => path.strip_prefix("<umbrix>").unwrap_or(path).to_path_buf(),
    };
    shown.to_string_lossy().replace('\\', "/")
}

/// Every `.urx` under a folder, except in the ones of tools and packages.
pub fn find_programs(folder: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if path.is_dir() {
            if !name.starts_with('.') && name != "target" && name != "node_modules" {
                find_programs(&path, out);
            }
        } else if name.ends_with(".urx") {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbrix_lexer::Lexer;
    use umbrix_parser::Parser;

    fn run_and_capture(src: &str) -> Result<Vec<String>, Vec<Diagnostic>> {
        let tokens = Lexer::tokenize(src)?;
        let program = Parser::parse(tokens)?;
        TypeChecker::check_program(&program)?;
        let mut interp = Interpreter::with_captured_output();
        interp.eval_program(&program).map_err(|e| vec![e])?;
        Ok(interp.take_output())
    }

    #[test]
    fn runs_interpolation_lambdas_pipelines_and_placeholder() {
        let src = r#"
            act restar(a: int, b: int) -> int => a - b
            def usuario = "Umbrix"
            say "Hola {usuario}, 2+3={2 + 3}"
            [1, 2, 3, 4] |> map(\x => x * 10) |> filter(\x => x > 15) |> sum |> say
            10 |> restar(100, _) |> say
        "#;
        let out = run_and_capture(src).expect("should execute cleanly");
        assert_eq!(out, vec!["Hola Umbrix, 2+3=5", "90", "90"]);
    }

    #[test]
    fn runs_shapes_match_and_rescue() {
        let src = r#"
            shape Jugador { nombre: text, puntos: int }
            var j = Jugador { nombre: "Ana", puntos: 100 }
            def safe_num = int("no_numero") or 42
            def safe_div = (10 / 0) or -1
            say "{j.nombre}: {safe_num}, {safe_div}"
            match j.puntos {
                0 => say "Cero"
                100 => say "Máximo!"
                _ => say "Otro"
            }
        "#;
        let out = run_and_capture(src).expect("should execute cleanly");
        assert_eq!(out, vec!["Ana: 42, -1", "Máximo!"]);
    }

    #[test]
    fn runs_maps_and_stdlib_math_json() {
        let src = r#"
            var cfg = { nombre: "Umbrix", version: 1 }
            cfg["activo"] = true
            say "{cfg.nombre} v{cfg.version} ({len(cfg)})"
            say "{math.sqrt(16)}"
            def raw = json.stringify(cfg)
            def parsed = json.parse(raw)
            say "{parsed.nombre}"
        "#;
        let out = run_and_capture(src).expect("should execute cleanly");
        assert_eq!(out, vec!["Umbrix v1 (3)", "4", "Umbrix"]);
    }


    #[test]
    fn enforces_def_immutability() {
        let src = r#"
            def fijo = 10
            fijo = 20
        "#;
        let errs = run_and_capture(src).expect_err("should fail");
        assert!(errs[0].message.contains("fijo"));
    }

    #[test]
    fn runs_v03_fs_path_web_and_text_builtins() {
        let src = r#"
            def p = path.join("examples", "showcase.urx")
            say "{path.name(p)}|{path.ext(p)}"
            def parts = "a,b,c" |> split(",") |> join("-")
            def t = trim("  hola  ")
            def has_b = contains(parts, "b")
            say "{t}|{parts}|{has_b}"
            def resp = web.json({ ok: true, count: 3 })
            say "{resp.status}|{resp.body}"
        "#;
        let out = run_and_capture(src).expect("v0.3 builtins should pass");
        assert_eq!(
            out,
            vec![
                "showcase.urx|urx",
                "hola|a-b-c|true",
                "200|{\"ok\":true,\"count\":3}"
            ]
        );
    }
}
