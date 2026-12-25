mod bundle;
mod codegen;
mod fmt;
mod scaffold;
mod tools;
mod updater;

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process;
use umbrix_ast::visit::prune_unused_acts;
use umbrix_ast::{Diagnostic, Program};
use umbrix_eval::modules::{Project, Sources};
use umbrix_eval::{stdlib, Interpreter, Value};
use umbrix_lexer::Lexer;
use umbrix_parser::Parser;
use umbrix_typecheck::TypeChecker;
use umbrix_vm::{BytecodeCompiler, Vm};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    umbrix_eval::with_large_stack(run_cli);
}

fn run_cli() {
    if let Some(code) = bundle::try_run_embedded_bundle() {
        process::exit(code);
    }

    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        updater::maybe_notify_update(VERSION);
        run_repl();
        return;
    }

    if !matches!(args[0].as_str(), "update" | "--version" | "-v" | "version") {
        updater::maybe_notify_update(VERSION);
    }

    match args[0].as_str() {
        "run" => {
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix run <archivo.urx>");
                process::exit(1);
            };
            stdlib::set_program_args(args[2..].to_vec());
            if let Err(code) = run_file(path) {
                process::exit(code);
            }
        }
        "test" => {
            let target = args.get(1).map_or(".", String::as_str);
            process::exit(tools::run_tests(Path::new(target)));
        }
        "vm" => {
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix vm <archivo.urx>");
                process::exit(1);
            };
            if let Err(code) = run_vm_file(path) {
                process::exit(code);
            }
        }
        "disasm" => {
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix disasm <archivo.urx>");
                process::exit(1);
            };
            if let Err(code) = disasm_file(path) {
                process::exit(code);
            }
        }
        "build" => {
            if args.get(1).map(|s| s.as_str()) == Some("--web") {
                let Some(path) = args.get(2) else {
                    eprintln!("Uso: umbrix build --web <archivo.urx> [-o salida.html]");
                    process::exit(1);
                };
                let out_html = if args.get(3).map(|s| s.as_str()) == Some("-o") {
                    args.get(4).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("dist/index.html"))
                } else {
                    let mut p = PathBuf::from(path);
                    p.set_extension("html");
                    p
                };
                if let Err(code) = build_web_file(path, &out_html) {
                    process::exit(code);
                }
                return;
            }
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix build <archivo.urx> [-o salida.exe]");
                process::exit(1);
            };
            let out_path = if args.get(2).map(|s| s.as_str()) == Some("-o") {
                args.get(3).map(PathBuf::from).unwrap_or_else(|| default_exe_path(path))
            } else {
                default_exe_path(path)
            };
            if let Err(code) = build_file(path, &out_path) {
                process::exit(code);
            }
        }
        "add" => {
            let Some(pkg) = args.get(1) else {
                eprintln!("Uso: umbrix add github:usuario/repositorio");
                process::exit(1);
            };
            match tools::add_package(pkg) {
                Ok(name) => println!(
                    "Dependencia '{}' agregada a umbrix.toml. Impórtala con: usar \"{}\"",
                    pkg, name
                ),
                Err(e) => {
                    eprintln!("{}", e);
                    process::exit(1);
                }
            }
        }
        "install" => match tools::install_packages() {
            Ok(n) => println!("Paquetes instalados: {}", n),
            Err(e) => {
                eprintln!("{}", e);
                process::exit(1);
            }
        },
        "new" => {
            let Some(name) = args.get(1) else {
                eprintln!("Uso: umbrix new <nombre_proyecto>");
                process::exit(1);
            };
            match scaffold::create_project(name) {
                Ok(()) => println!("Proyecto Umbrix '{}' creado (con umbrix.toml y src/main.urx).", name),
                Err(e) => {
                    eprintln!("{}", e);
                    process::exit(1);
                }
            }
        }
        "fmt" => {
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix fmt <archivo.urx>");
                process::exit(1);
            };
            let source = read_source(path);
            let formatted = match fmt::format_source(&source) {
                Ok(f) => f,
                Err(errs) => {
                    print_diagnostics(path, &source, &errs);
                    process::exit(1);
                }
            };
            if let Err(e) = fs::write(path, formatted) {
                eprintln!("No se pudo formatear '{}': {}", path, e);
                process::exit(1);
            }
            println!("Formateado: '{}'", path);
        }
        "check" => {
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix check <archivo.urx> [--strict]");
                process::exit(1);
            };
            let strict = args.iter().any(|a| a == "--strict");
            if let Err(code) = load_and_check(path, strict) {
                process::exit(code);
            }
            if strict {
                println!("OK [STRICT]: '{}' cumple todas las reglas estrictas estilo Rust.", path);
            } else {
                println!("OK: '{}' pasó el análisis léxico, sintáctico y de tipos.", path);
            }
        }
        "lint" => {
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix lint <archivo.urx>");
                process::exit(1);
            };
            if let Err(code) = load_and_check(path, true) {
                process::exit(code);
            }
            println!("OK [LINT]: '{}' sin variables sin usar ni mutabilidad innecesaria.", path);
        }
        "doc" => {
            let dir = args.get(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("std"));
            let out = if args.get(2).map(|s| s.as_str()) == Some("-o") {
                args.get(3).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("docs/api.html"))
            } else {
                PathBuf::from("docs/api.html")
            };
            match tools::generate_docs(&dir, &out) {
                Ok(n) => println!("Documentación generada: '{}' ({} módulos .urx)", out.display(), n),
                Err(e) => {
                    eprintln!("{}", e);
                    process::exit(1);
                }
            }
        }
        "bench" => {
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix bench <archivo.urx>");
                process::exit(1);
            };
            match load_and_check(path, false) {
                Ok(project) => tools::run_benchmark(path, &project),
                Err(code) => process::exit(code),
            }
        }
        "dev" => {
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix dev <archivo.urx>");
                process::exit(1);
            };
            tools::run_dev_watcher(path);
        }
        "bundle" => {
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix bundle <archivo.urx> [-o salida] [--asset ruta]...");
                process::exit(1);
            };
            let mut out_path = default_exe_path(path);
            let mut assets: Vec<String> = Vec::new();
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "-o" => {
                        if let Some(val) = args.get(i + 1) {
                            out_path = PathBuf::from(val);
                            i += 2;
                            continue;
                        }
                    }
                    "--asset" => {
                        if let Some(val) = args.get(i + 1) {
                            assets.push(val.clone());
                            i += 2;
                            continue;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            match bundle::create_bundle(path, &out_path, &assets) {
                Ok(n) => println!(
                    "App empaquetada independientemente: '{}' ({} archivos incrustados)",
                    out_path.display(),
                    n
                ),
                Err(e) => {
                    eprintln!("{}", e);
                    process::exit(1);
                }
            }
        }
        "update" => {
            let check_only = args.iter().any(|a| a == "--check");
            if let Err(e) = updater::run_update(VERSION, check_only) {
                eprintln!("{}", e);
                process::exit(1);
            }
        }
        "tokens" => {
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix tokens <archivo.urx>");
                process::exit(1);
            };
            let source = read_source(path);
            match Lexer::tokenize(&source) {
                Ok(tokens) => {
                    for tok in tokens {
                        println!("{}:{}\t{:?}", tok.span.line, tok.span.col, tok.kind);
                    }
                }
                Err(errs) => {
                    print_diagnostics(path, &source, &errs);
                    process::exit(1);
                }
            }
        }
        "ast" => {
            let Some(path) = args.get(1) else {
                eprintln!("Uso: umbrix ast <archivo.urx>");
                process::exit(1);
            };
            let source = read_source(path);
            match Lexer::tokenize(&source).and_then(Parser::parse) {
                Ok(program) => println!("{:#?}", program),
                Err(errs) => {
                    print_diagnostics(path, &source, &errs);
                    process::exit(1);
                }
            }
        }
        "repl" => run_repl(),
        "-h" | "--help" | "help" => print_help(),
        "-v" | "--version" | "version" => println!("Umbrix {}", VERSION),
        path if path.ends_with(".urx") => {
            stdlib::set_program_args(args[1..].to_vec());
            if let Err(code) = run_file(path) {
                process::exit(code);
            }
        }
        other => {
            eprintln!("Comando desconocido: '{}'", other);
            print_help();
            process::exit(1);
        }
    }
}

fn default_exe_path(src: &str) -> PathBuf {
    let mut p = PathBuf::from(src);
    if cfg!(windows) {
        p.set_extension("exe");
    } else {
        p.set_extension("");
    }
    p
}

fn print_help() {
    println!("Umbrix {} — Lenguaje de programación moderno (.urx)", VERSION);
    println!();
    println!("USO:");
    println!("  umbrix                              Inicia la consola interactiva (REPL)");
    println!("  umbrix <archivo.urx>                Ejecuta un archivo Umbrix");
    println!("  umbrix run <archivo.urx>            Ejecuta con el intérprete completo");
    println!("  umbrix test [carpeta o archivo]     Ejecuta las pruebas del proyecto");
    println!("  umbrix vm <archivo.urx>             Ejecuta en la Máquina Virtual de Bytecode");
    println!("  umbrix disasm <archivo.urx>         Muestra el bytecode desensamblado");
    println!("  umbrix build <archivo.urx> [-o out] Compila a ejecutable nativo (.exe)");
    println!("  umbrix build --web <archivo.urx>    Compila a bundle web HTML+JS autónomo");
    println!("  umbrix bundle <app.urx> [-o out.exe] Empaqueta app/setup en un .exe único");
    println!("  umbrix update [--check]             Actualiza Umbrix desde GitHub Releases");
    println!("  umbrix add github:usuario/repo      Descarga un paquete y lo agrega a umbrix.toml");
    println!("  umbrix install                      Descarga los paquetes de umbrix.toml");
    println!("  umbrix new <proyecto>               Crea un proyecto nuevo con umbrix.toml");
    println!("  umbrix fmt <archivo.urx>            Formatea un archivo Umbrix (.urx)");
    println!("  umbrix check <archivo.urx> [--strict] Verifica sintaxis y tipos");
    println!("  umbrix lint <archivo.urx>           Auditoría estricta estilo Rust");
    println!("  umbrix doc [carpeta] [-o api.html]  Genera documentación web HTML de .urx");
    println!("  umbrix bench <archivo.urx>          Compara Intérprete vs VM vs Nativo .exe");
    println!("  umbrix dev <archivo.urx>            Hot-Reload automático al guardar");
    println!("  umbrix tokens <archivo.urx>         Muestra los tokens");
    println!("  umbrix ast <archivo.urx>            Muestra el árbol AST");
    println!("  umbrix repl                         Inicia el REPL interactivo");
    println!("  umbrix --version                    Muestra la versión");
}

fn read_source(path: &str) -> String {
    match fs::read_to_string(path) {
        Ok(content) => content,
        Err(e) => {
            eprintln!("No se pudo leer '{}': {}", path, e);
            process::exit(1);
        }
    }
}

fn base_dir_of(path: &str) -> &Path {
    match Path::new(path).parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

fn print_errors(sources: &Sources, errors: &[Diagnostic]) {
    for d in errors {
        eprint!("{}", sources.format(d));
    }
}

/// Loads a program with its modules and checks the types of all of them.
fn load_and_check(path: &str, strict: bool) -> Result<Project, i32> {
    let source = read_source(path);
    let project = Project::load(path, &source, base_dir_of(path)).map_err(|e| {
        print_errors(&e.sources, &e.errors);
        1
    })?;
    let modules: Vec<(&Program, bool)> = project
        .modules
        .iter()
        .map(|m| (&m.program, !m.is_std))
        .collect();
    TypeChecker::check_project(&project.main, &modules, strict).map_err(|errs| {
        print_errors(&project.sources, &errs);
        1
    })?;
    Ok(project)
}

/// The program and the parts of its modules that it uses, as a single unit.
fn flatten(project: &Project) -> Result<Program, i32> {
    match project.flatten() {
        Ok(p) => Ok(prune_unused_acts(&p)),
        Err(e) => {
            print_errors(&project.sources, &[e]);
            Err(1)
        }
    }
}

fn run_file(path: &str) -> Result<(), i32> {
    let project = load_and_check(path, false)?;
    let mut interp = Interpreter::new();
    interp.set_base_dir(base_dir_of(path));
    interp.set_main_source(path, &read_source(path));
    interp.eval_program(&project.main).map_err(|err| {
        eprint!("{}", interp.format_error(&err));
        1
    })?;
    Ok(())
}

fn run_vm_file(path: &str) -> Result<(), i32> {
    let project = load_and_check(path, false)?;
    let program = flatten(&project)?;
    Vm::new().run_program(&program).map_err(|err| {
        print_errors(&project.sources, &[err]);
        1
    })?;
    Ok(())
}

fn disasm_file(path: &str) -> Result<(), i32> {
    let project = load_and_check(path, false)?;
    let chunk = BytecodeCompiler::compile_program(&flatten(&project)?).map_err(|err| {
        print_errors(&project.sources, &[err]);
        1
    })?;
    println!("{}", chunk.disassemble(path));
    Ok(())
}

fn build_file(path: &str, out_path: &Path) -> Result<(), i32> {
    let project = load_and_check(path, false)?;
    match codegen::build_native_exe(&flatten(&project)?, out_path) {
        Ok(()) => {
            println!("Compilado nativamente: '{}'", out_path.display());
            Ok(())
        }
        Err(msg) => {
            eprintln!("{}", msg);
            Err(1)
        }
    }
}

fn build_web_file(path: &str, out_path: &Path) -> Result<(), i32> {
    let project = load_and_check(path, false)?;
    let title = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let page = umbrix_web::build_page(&flatten(&project)?, &title);
    if !page.unavailable.is_empty() {
        eprintln!(
            "Aviso: el programa usa funciones que no existen en el navegador y fallarán al llamarlas: {}",
            page.unavailable.join(", ")
        );
    }
    if let Some(parent) = out_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(e) = fs::write(out_path, page.html) {
        eprintln!("No se pudo escribir '{}': {}", out_path.display(), e);
        return Err(1);
    }
    println!("Bundle web generado: '{}'", out_path.display());
    Ok(())
}

fn run_repl() {
    println!("Umbrix {} — Consola interactiva (REPL)", VERSION);
    println!("Escribe código Umbrix (.urx) o ':salir' para terminar.");
    println!();

    let mut interp = Interpreter::new();
    let mut checker = TypeChecker::new();
    let stdin = io::stdin();

    loop {
        print!("umbrix> ");
        let _ = io::stdout().flush();

        let mut line = String::new();
        match stdin.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => {
                eprintln!("Error leyendo entrada: {}", e);
                break;
            }
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if matches!(trimmed, ":salir" | ":exit" | ":quit" | ":q") {
            break;
        }

        let project = match Project::load("<repl>", trimmed, Path::new(".")) {
            Ok(p) => p,
            Err(e) => {
                print_errors(&e.sources, &e.errors);
                continue;
            }
        };
        for module in &project.modules {
            checker.import(&module.program);
        }
        if let Err(errs) = checker.check(&project.main) {
            print_errors(&project.sources, &errs);
            continue;
        }
        interp.set_main_source("<repl>", trimmed);
        match interp.eval_program(&project.main) {
            Ok(Value::Void) => {}
            Ok(val) => println!("=> {}", val),
            Err(err) => eprint!("{}", interp.format_error(&err)),
        }
    }
}

fn print_diagnostics(filename: &str, source: &str, diags: &[Diagnostic]) {
    for d in diags {
        eprint!("{}", d.format_with_source(filename, source));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn runs_bytecode_vm_fibonacci() {
        let src = r#"
            act fib(n: int) -> int {
                when n <= 1 => give n
                give fib(n - 1) + fib(n - 2)
            }
            say "fib(10) = {fib(10)}"
        "#;
        let tokens = Lexer::tokenize(src).unwrap();
        let program = Parser::parse(tokens).unwrap();
        let mut vm = Vm::with_captured_output();
        vm.run_program(&program).expect("vm should run");
        assert_eq!(vm.take_output(), vec!["fib(10) = 55"]);
    }

    #[test]
    fn enforces_def_immutability() {
        let src = r#"
            def fijo = 10
            fijo = 20
        "#;
        let errs = run_and_capture(src).expect_err("should fail");
        assert!(errs[0].message.contains("def"));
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
                "200|{\"count\":3,\"ok\":true}"
            ]
        );
    }
}
