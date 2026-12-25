mod bundle;
mod canvas;
mod codegen;
mod compile;
mod coverage;
mod debugger;
mod doc;
mod fmt;
mod lsp;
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

    let args: Vec<String> = env::args().skip(1).collect();
    let command = args.first().map_or("repl", String::as_str);
    // The editor and the tests run these on their own, and only want their answer.
    let is_quiet = matches!(
        command,
        "lsp" | "update" | "--version" | "-v" | "version" | coverage::COMMAND
    );
    if !is_quiet {
        updater::maybe_notify_update(VERSION);
    }

    match command {
        // `vm` was a second engine for part of the language; now there is only one.
        "run" | "vm" => with_file(&args, "umbrix run <archivo.urx>", |path| {
            stdlib::set_program_args(args[2..].to_vec());
            run_file(path)
        }),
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
        "disasm" => {
            eprintln!("'umbrix disasm' ya no existe: Umbrix usa un solo motor, sin bytecode. Para ver cómo se lee un programa usa 'umbrix ast'.");
            1
        }
        "build" => compile::run(&args[1..]),
        "bundle" => bundle::run(&args[1..]),
        "add" => {
            let usage = "umbrix add github:usuario/repositorio[@versión]";
            with_file(&args, usage, |package| report(packages::add(package)))
        }
        "install" => report(packages::install()),
        "actualizar" | "update-packages" => report(packages::update(&args[1..])),
        "new" => scaffold::run(&args[1..]),
        "fmt" => fmt::run(&args[1..]),
        "check" => with_file(&args, "umbrix check <archivo.urx> [--strict]", |path| {
            let strict = args.iter().any(|a| a == "--strict");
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
        "lint" => with_file(&args, "umbrix lint <archivo.urx>", |path| {
            if let Err(code) = load_and_check(path, true) {
                return code;
            }
            println!("OK [LINT]: '{}' sin variables sin usar ni mutabilidad innecesaria.", path);
            0
        }),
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

/// Runs a command that needs an argument, or shows how to use it.
fn with_file(args: &[String], usage: &str, work: impl FnOnce(&str) -> i32) -> i32 {
    match args.get(1) {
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
    ("dev <archivo.urx>", "Lo ejecuta de nuevo cada vez que lo guardas"),
    ("new <proyecto> [--plantilla p]", "Crea un proyecto: consola, web, api o juego"),
    ("", ""),
    ("test [carpeta o archivo]", "Ejecuta las pruebas del proyecto"),
    ("         --cobertura", "Dice qué líneas no prueba nadie"),
    ("         --vigilar", "Las repite cada vez que guardas un archivo"),
    ("         --filtro texto", "Solo las que tienen ese texto en el nombre"),
    ("check <archivo.urx> [--strict]", "Busca errores sin ejecutar"),
    ("lint <archivo.urx>", "Además avisa de variables sin usar y parecidos"),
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
    ("add github:usuario/repo[@v1.0]", "Agrega un paquete al proyecto"),
    ("install", "Descarga los paquetes del proyecto, según umbrix.lock"),
    ("actualizar [paquete]", "Trae la última versión de los paquetes"),
    ("", ""),
    ("lsp", "Ayuda para editores: errores, autocompletado, renombrar"),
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
