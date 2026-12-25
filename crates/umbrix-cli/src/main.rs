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
use umbrix_ast::{Diagnostic, Program, StmtKind};
use umbrix_eval::{Interpreter, Value};
use umbrix_lexer::Lexer;
use umbrix_parser::Parser;
use umbrix_typecheck::TypeChecker;
use umbrix_vm::{BytecodeCompiler, Vm};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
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
            if let Err(code) = run_file(path) {
                process::exit(code);
            }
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
                match tools::build_web_bundle(path, &out_html) {
                    Ok(()) => println!("Bundle web generado: '{}'", out_html.display()),
                    Err(e) => {
                        eprintln!("{}", e);
                        process::exit(1);
                    }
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
                eprintln!("Uso: umbrix add <paquete>");
                process::exit(1);
            };
            match tools::add_package(pkg) {
                Ok(()) => println!("Dependencia '{}' agregada a umbrix.toml.", pkg),
                Err(e) => {
                    eprintln!("{}", e);
                    process::exit(1);
                }
            }
        }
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
            let formatted = fmt::format_source(&source);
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
            if let Err(code) = check_file_mode(path, strict) {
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
            if let Err(code) = check_file_mode(path, true) {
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
            match parse_and_check(path) {
                Ok((_, prog)) => tools::run_benchmark(path, &prog),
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
                eprintln!("Uso: umbrix bundle <archivo.urx> [-o salida.exe] [--asset ruta]...");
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
    println!("  umbrix vm <archivo.urx>             Ejecuta en la Máquina Virtual de Bytecode");
    println!("  umbrix disasm <archivo.urx>         Muestra el bytecode desensamblado");
    println!("  umbrix build <archivo.urx> [-o out] Compila a ejecutable nativo (.exe)");
    println!("  umbrix build --web <archivo.urx>    Compila a bundle web HTML+JS autónomo");
    println!("  umbrix bundle <app.urx> [-o out.exe] Empaqueta app/setup en un .exe único");
    println!("  umbrix update [--check]             Actualiza Umbrix desde GitHub Releases");
    println!("  umbrix add <paquete>                Agrega una dependencia a umbrix.toml");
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

fn parse_and_check(path: &str) -> Result<(String, Program), i32> {
    let source = read_source(path);
    let tokens = Lexer::tokenize(&source).map_err(|errs| {
        print_diagnostics(path, &source, &errs);
        1
    })?;
    let program = Parser::parse(tokens).map_err(|errs| {
        print_diagnostics(path, &source, &errs);
        1
    })?;

    // Skip strict undefined check if file uses dynamic `use` imports (resolved at runtime/expansion).
    let has_use = program
        .stmts
        .iter()
        .any(|s| matches!(s.kind, StmtKind::Use { .. }));
    if !has_use {
        TypeChecker::check_program(&program).map_err(|errs| {
            print_diagnostics(path, &source, &errs);
            1
        })?;
    }
    Ok((source, program))
}

fn check_file_mode(path: &str, strict: bool) -> Result<(), i32> {
    let source = read_source(path);
    let tokens = Lexer::tokenize(&source).map_err(|errs| {
        print_diagnostics(path, &source, &errs);
        1
    })?;
    let program = Parser::parse(tokens).map_err(|errs| {
        print_diagnostics(path, &source, &errs);
        1
    })?;
    let has_use = program
        .stmts
        .iter()
        .any(|s| matches!(s.kind, StmtKind::Use { .. }));
    if has_use && !strict {
        return Ok(());
    }
    let res = if strict {
        TypeChecker::check_program_strict(&program)
    } else {
        TypeChecker::check_program(&program)
    };
    res.map_err(|errs| {
        print_diagnostics(path, &source, &errs);
        1
    })
}

fn run_file(path: &str) -> Result<(), i32> {
    let (source, program) = parse_and_check(path)?;
    let mut interp = Interpreter::new();
    if let Some(parent) = Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            interp.set_base_dir(parent);
        }
    }
    interp.eval_program(&program).map_err(|err| {
        print_diagnostics(path, &source, &[err]);
        1
    })?;
    Ok(())
}

fn run_vm_file(path: &str) -> Result<(), i32> {
    let (source, program) = parse_and_check(path)?;
    let base_dir = Path::new(path).parent().unwrap_or_else(|| Path::new("."));
    let expanded = codegen::expand_uses(&program, base_dir).map_err(|e| {
        eprintln!("{}", e);
        1
    })?;
    let mut vm = Vm::new();
    vm.run_program(&expanded).map_err(|err| {
        print_diagnostics(path, &source, &[err]);
        1
    })?;
    Ok(())
}

fn disasm_file(path: &str) -> Result<(), i32> {
    let (source, program) = parse_and_check(path)?;
    let chunk = BytecodeCompiler::compile_program(&program).map_err(|err| {
        print_diagnostics(path, &source, &[err]);
        1
    })?;
    println!("{}", chunk.disassemble(path));
    Ok(())
}

fn build_file(path: &str, out_path: &Path) -> Result<(), i32> {
    let (_source, program) = parse_and_check(path)?;
    let base_dir = Path::new(path).parent().unwrap_or_else(|| Path::new("."));
    match codegen::build_native_exe(&program, base_dir, out_path) {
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

        let tokens = match Lexer::tokenize(trimmed) {
            Ok(t) => t,
            Err(errs) => {
                print_diagnostics("<repl>", trimmed, &errs);
                continue;
            }
        };
        let program = match Parser::parse(tokens) {
            Ok(p) => p,
            Err(errs) => {
                print_diagnostics("<repl>", trimmed, &errs);
                continue;
            }
        };
        if let Err(errs) = checker.check(&program) {
            print_diagnostics("<repl>", trimmed, &errs);
            continue;
        }
        match interp.eval_program(&program) {
            Ok(Value::Void) => {}
            Ok(val) => println!("=> {}", val),
            Err(err) => print_diagnostics("<repl>", trimmed, &[err]),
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
