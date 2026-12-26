mod answers;
mod audit;
mod bundle;
mod canvas;
mod catalog;
mod compile;
mod contained;
mod convert;
mod to_python;
mod coverage;
mod datos;
mod debugger;
mod doc;
mod explicar;
mod fmt;
mod guide;
mod isolation;
mod libraries;
mod lsp;
mod mcp;
mod native;
mod packages;
mod profile;
mod program;
mod repl;
mod scaffold;
mod testing;
mod tools;
mod updater;

use program::{load_and_check, read_source};
use std::path::{Path, PathBuf};
use std::{env, process};
use umbrix_ast::Diagnostic;
use umbrix_eval::stdlib;
use umbrix_lexer::Lexer;
use umbrix_parser::Parser;

#[global_allocator]
static MEMORY: umbrix_eval::limits::Counted = umbrix_eval::limits::Counted;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    process::exit(umbrix_eval::with_large_stack(run_cli));
}

/// Attends one command and returns the exit code.
fn run_cli() -> i32 {
    umbrix_eval::set_canvas_hook(canvas::show);
    if let Some(code) = bundle::try_run_embedded_bundle() {
        return code;
    }

    let mut args: Vec<String> = env::args().skip(1).collect();
    let taken = match args.first().map(String::as_str) {
        // `--json` may go before or after the ones of the isolation.
        Some("run") => {
            let first = 1 + args.iter().skip(1).take_while(|a| *a == "--json").count();
            isolation::take_flags(&mut args, first)
        }
        Some("vm" | "dev" | "perfil" | "profile" | "depurar" | "debug" | coverage::COMMAND) => {
            isolation::take_flags(&mut args, 1)
        }
        Some("test" | "bundle") => isolation::take_all_flags(&mut args),
        Some(first) if first.starts_with("--") || first.ends_with(".urx") => {
            isolation::take_flags(&mut args, 0)
        }
        _ => Ok(()),
    };
    if let Err(e) = taken {
        eprintln!("{}", e);
        return 1;
    }
    let command = args.first().map_or("repl", String::as_str);
    // The editor and the tests run these on their own, and only want their answer.
    let is_quiet = matches!(
        command,
        "lsp" | "mcp" | "update" | "--version" | "-v" | "version" | coverage::COMMAND
    );
    if !is_quiet {
        updater::maybe_notify_update(VERSION);
    }

    match command {
        // `vm` was a second engine for part of the language; now there is only one.
        "run" | "vm" => run_command(&args[1..]),
        "test" => testing::run(&args[1..]),
        coverage::COMMAND => match &args[1..] {
            [notes, path] => coverage::run(notes, path),
            _ => 1,
        },
        "perfil" | "profile" => with_file(&args, "umbrix perfil <archivo.urx>", |path| {
            stdlib::set_program_args(args[2..].to_vec());
            profile::run(path)
        }),
        "depurar" | "debug" => with_file(&args, "umbrix depurar <archivo.urx>", |path| {
            stdlib::set_program_args(args[2..].to_vec());
            debugger::run(path)
        }),
        "dap" => debugger::adapter::run(),
        "disasm" => {
            eprintln!("'umbrix disasm' ya no existe: Umbrix usa un solo motor, sin bytecode. Para ver cómo se lee un programa usa 'umbrix ast'.");
            1
        }
        "build" => compile::run(&args[1..]),
        "bundle" => bundle::run(&args[1..]),
        "add" => {
            let usage = "umbrix add github:usuario/repositorio[@versión] | python:numpy | node:lodash";
            with_file(&args, usage, |package| report(packages::add(package)))
        }
        "install" => report(packages::install()),
        "actualizar" | "update-packages" => report(packages::update(&args[1..])),
        "new" => scaffold::run(&args[1..]),
        "convertir" => convert::run(&args[1..]),
        "convertir-datos" => datos::convert(&args[1..]),
        "api" => datos::api_client(&args[1..]),
        "auditar" | "audit" => audit::run(&args[1..]),
        "fmt" => fmt::run(&args[1..]),
        "check" => with_file(&args, "umbrix check <archivo.urx> [--strict] [--json]", |path| {
            let strict = has(&args, "--strict");
            if has(&args, "--json") {
                return answers::check("check", path, strict);
            }
            if let Err(code) = load_and_check(path, strict) {
                return code;
            }
            if strict {
                println!("OK [STRICT]: '{}' cumple todas las reglas estrictas estilo Rust.", path);
            } else {
                println!("OK: '{}' pasó el análisis léxico, sintáctico y de tipos.", path);
            }
            0
        }),
        "lint" => with_file(&args, "umbrix lint <archivo.urx> [--json]", |path| {
            if has(&args, "--json") {
                return answers::check("lint", path, true);
            }
            if let Err(code) = load_and_check(path, true) {
                return code;
            }
            println!("OK [LINT]: '{}' sin variables sin usar ni mutabilidad innecesaria.", path);
            0
        }),
        "explicar" | "explain" => explicar::run(&args[1..]),
        "doc" => {
            let dir = args.get(1).map_or(Path::new("std"), Path::new);
            let out = option(&args, "-o").unwrap_or("docs/api.html");
            report(doc::generate(dir, Path::new(out)).map(|n| {
                println!("Documentación generada: '{}' ({} módulos .urx)", out, n);
            }))
        }
        "bench" => with_file(&args, "umbrix bench <archivo.urx>", |path| {
            match load_and_check(path, false) {
                Ok(project) => {
                    tools::run_benchmark(path, &project);
                    0
                }
                Err(code) => code,
            }
        }),
        "dev" => with_file(&args, "umbrix dev <archivo.urx>", |path| {
            tools::run_dev_watcher(path);
            1
        }),
        "update" => {
            let check_only = args.iter().any(|a| a == "--check");
            report(updater::run_update(VERSION, check_only))
        }
        "tokens" => with_file(&args, "umbrix tokens <archivo.urx>", |path| {
            let source = read_source(path);
            let tokens = Lexer::tokenize(&source).map(|tokens| {
                for tok in tokens {
                    println!("{}:{}\t{:?}", tok.span.line, tok.span.col, tok.kind);
                }
            });
            explain(path, &source, tokens)
        }),
        "ast" => with_file(&args, "umbrix ast <archivo.urx>", |path| {
            let source = read_source(path);
            let program = Lexer::tokenize(&source).and_then(Parser::parse);
            explain(path, &source, program.map(|p| println!("{:#?}", p)))
        }),
        "lsp" => lsp::run(),
        "mcp" => mcp::run(&args[1..]),
        "guia-ia" => guide::run(),
        "repl" => {
            repl::run();
            0
        }
        "-h" | "--help" | "help" | "ayuda" => {
            print_help();
            0
        }
        "-v" | "--version" | "version" => {
            println!("Umbrix {}", VERSION);
            0
        }
        path if path.ends_with(".urx") => {
            stdlib::set_program_args(args[1..].to_vec());
            run_file(path)
        }
        other => {
            eprintln!("Comando desconocido: '{}'", other);
            print_help();
            1
        }
    }
}

fn has(args: &[String], option: &str) -> bool {
    args.iter().any(|a| a == option)
}

/// Runs a command that needs an argument, or shows how to use it. The options may go
/// before it.
fn with_file(args: &[String], usage: &str, work: impl FnOnce(&str) -> i32) -> i32 {
    match args[1..].iter().find(|a| !a.starts_with("--")) {
        Some(path) => work(path),
        None => {
            eprintln!("Uso: {}", usage);
            1
        }
    }
}

/// The value that follows an option like `-o`.
fn option<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let at = args.iter().position(|a| a == name)?;
    args.get(at + 1).map(String::as_str)
}

fn report(result: Result<(), String>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

fn explain(path: &str, source: &str, result: Result<(), Vec<Diagnostic>>) -> i32 {
    let errors = result.err().unwrap_or_default();
    for d in &errors {
        eprint!("{}", d.format_with_source(path, source));
    }
    i32::from(!errors.is_empty())
}

/// `umbrix run [--json] <archivo.urx> [argumentos]`: what goes after the file is for the
/// program.
fn run_command(args: &[String]) -> i32 {
    let first = args.iter().position(|a| !a.starts_with("--")).unwrap_or(args.len());
    let (options, rest) = args.split_at(first);
    if let Some(unknown) = options.iter().find(|o| *o != "--json") {
        eprintln!("Opción desconocida '{}'. Las del programa van después de su archivo", unknown);
        return 1;
    }
    let Some(path) = rest.first() else {
        eprintln!("Uso: umbrix run [--json] <archivo.urx> [argumentos]");
        return 1;
    };
    stdlib::set_program_args(rest[1..].to_vec());
    if options.is_empty() {
        run_file(path)
    } else {
        answers::run(path)
    }
}

fn run_file(path: &str) -> i32 {
    match load_and_check(path, false) {
        Ok(project) => program::run(path, &project, |_| {}),
        Err(code) => code,
    }
}

/// Refuses to write the result of a program over the program itself.
fn keep_program(path: &Path, out: &Path) -> Result<(), String> {
    let is_same = path.canonicalize().is_ok_and(|p| out.canonicalize().is_ok_and(|o| o == p));
    if !is_same {
        return Ok(());
    }
    Err(format!(
        "El resultado reemplazaría a tu programa '{}'. Elige otro nombre con -o",
        path.display()
    ))
}

fn default_exe_path(src: &str) -> PathBuf {
    PathBuf::from(src).with_extension(if cfg!(windows) { "exe" } else { "" })
}

const HELP: &[(&str, &str)] = &[
    ("", "Inicia la consola interactiva"),
    ("<archivo.urx> [argumentos]", "Ejecuta un programa"),
    ("run <archivo.urx> [argumentos]", "Lo mismo, con el nombre de la orden"),
    ("run --aislado <archivo.urx>", "Lo ejecuta sin archivos, red, programas ni variables"),
    ("         --permitir=leer:datos,red:a.cl", "Abre solo eso. También: escribir, servir,"),
    ("                    ", "ejecutar, entorno, ventana, y proyecto para lo que pide umbrix.toml"),
    ("         --tiempo=10s --memoria=200MB", "Lo detiene si se pasa"),
    ("         --json", "Los errores como datos, en la última línea de error"),
    ("dev <archivo.urx>", "Lo ejecuta de nuevo cada vez que lo guardas"),
    ("new <proyecto> [--plantilla p]", "Crea un proyecto: consola, web, api o juego"),
    ("", ""),
    ("test [carpeta o archivo]", "Ejecuta las pruebas del proyecto"),
    ("         --cobertura", "Dice qué líneas no prueba nadie"),
    ("         --vigilar", "Las repite cada vez que guardas un archivo"),
    ("         --filtro texto", "Solo las que tienen ese texto en el nombre"),
    ("         --aislado --permitir=...", "Con los mismos límites que run --aislado"),
    ("check <archivo.urx> [--strict]", "Busca errores sin ejecutar"),
    ("      --json", "Los da como datos. También en lint, test y fmt --revisar"),
    ("explicar <archivo.urx>", "Cuenta qué hace un programa; con --diagrama, lo dibuja"),
    ("explicar <U0301>", "Explica un error, con su ejemplo corregido"),
    ("explicar \"leer un csv\"", "Busca qué función o módulo hace algo"),
    ("lint <archivo.urx>", "Además avisa de variables sin usar y parecidos"),
    ("auditar [carpeta] [--json]", "Busca fallas de seguridad y dice cómo arreglarlas"),
    ("fmt [rutas] [--revisar]", "Ordena los espacios del código; con --revisar solo avisa"),
    ("depurar <archivo.urx>", "Ejecuta paso a paso, mostrando las variables"),
    ("perfil <archivo.urx>", "Muestra cuánto tarda cada acción"),
    ("bench <archivo.urx>", "Mide el programa, también compilado"),
    ("doc [carpeta] [-o api.html]", "Genera la documentación de tus módulos"),
    ("", ""),
    ("build <archivo.urx> [-o salida]", "Compila a un ejecutable"),
    ("build --web <archivo.urx> [-o p]", "Compila a una página web"),
    ("build --node <archivo.urx> [-o p]", "Compila a un programa JavaScript para Node"),
    ("bundle <app.urx> [-o salida]", "Empaqueta la app con sus archivos (--asset ruta)"),
    ("", ""),
    ("convertir <archivo o carpeta>", "Pasa programas de Python, JavaScript o TypeScript a Umbrix"),
    ("api <openapi.json> [-o cliente.urx]", "Hace el cliente de una API desde su documento OpenAPI"),
    ("convertir-datos <de> <a>", "Pasa datos entre CSV, Excel, JSON, YAML, XML, SQLite..."),
    ("", ""),
    ("add github:usuario/repo[@v1.0]", "Agrega un paquete al proyecto"),
    ("add python:numpy | node:lodash", "Agrega una biblioteca de otro lenguaje"),
    ("install", "Descarga los paquetes del proyecto, según umbrix.lock"),
    ("actualizar [paquete]", "Trae la última versión de los paquetes"),
    ("", ""),
    ("lsp", "Ayuda para editores: errores, autocompletado, renombrar"),
    ("mcp [--carpeta ruta]", "Herramientas de Umbrix para asistentes de IA (MCP)"),
    ("guia-ia", "Todo el lenguaje en pocas páginas, para dárselo a una IA"),
    ("dap", "Depurador para editores"),
    ("tokens | ast <archivo.urx>", "Muestra cómo se lee un programa"),
    ("update [--check]", "Actualiza Umbrix"),
    ("--version", "Muestra la versión"),
];

fn print_help() {
    println!("Umbrix {} — Lenguaje de programación moderno (.urx)", VERSION);
    println!();
    println!("USO:");
    for (command, meaning) in HELP {
        if meaning.is_empty() {
            println!();
        } else if command.starts_with(' ') {
            // An option of the command above.
            println!("  {:<41} {}", command, meaning);
        } else {
            println!("  umbrix {:<34} {}", command, meaning);
        }
    }
}
