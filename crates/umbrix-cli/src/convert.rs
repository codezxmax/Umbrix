//! `umbrix convertir`: turns programs in Python, JavaScript or TypeScript into Umbrix. The
//! work is done by the programs of `convertidor/`, written in Umbrix; this finds the files,
//! saves the results and checks them.

use crate::fmt::format_source;
use crate::lsp::json::{self, Json};
use crate::program::{base_dir_of, print_errors, shown_path};
use std::fs;
use std::path::{Path, PathBuf};
use umbrix_eval::modules::{load_tool, Project};
use umbrix_eval::{stdlib, Interpreter, Value};
use umbrix_typecheck::TypeChecker;

const USAGE: &str = "\
USO: umbrix convertir <archivo o carpeta> [-o salida] [--mostrar] [--reemplazar]

  Pasa a Umbrix programas de Python (.py), JavaScript (.js, .mjs, .cjs) y TypeScript (.ts).
  -o salida       Dónde guardarlo. Si no, queda al lado del original con extensión .urx
  --mostrar       Lo escribe en la pantalla, sin guardar nada
  --reemplazar    Escribe encima de lo que haya";

const ENDINGS: [&str; 7] = ["py", "js", "mjs", "cjs", "ts", "mts", "cts"];
/// Folders with code of others, or made by tools.
const FOREIGN: [&str; 6] = ["node_modules", "__pycache__", "venv", "env", "dist", "build"];

struct Options {
    from: PathBuf,
    to: Option<PathBuf>,
    shows: bool,
    replaces: bool,
}

fn read_options(args: &[String]) -> Result<Options, String> {
    let (mut from, mut to, mut shows, mut replaces) = (None, None, false, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-o" | "--salida" => to = Some(args.next().ok_or("Falta dónde guardarlo después de -o")?.into()),
            "--mostrar" => shows = true,
            "--reemplazar" => replaces = true,
            option if option.starts_with('-') => {
                return Err(format!("'umbrix convertir' no tiene la opción '{}'", option))
            }
            path if from.is_none() => from = Some(PathBuf::from(path)),
            other => return Err(format!("Sobra '{}'", other)),
        }
    }
    let from = from.ok_or("Falta el archivo o la carpeta que quieres convertir")?;
    Ok(Options { from, to, shows, replaces })
}

fn is_program(path: &Path) -> bool {
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // `.d.ts` only has types.
    ENDINGS.contains(&ending.as_str()) && !name.ends_with(".d.ts")
}

fn find(folder: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> =
        fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if name.starts_with('.') || FOREIGN.contains(&name.as_str()) || path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            find(&path, out);
        } else if is_program(&path) {
            out.push(path);
        }
    }
}

/// The program in Umbrix, and what is worth a look with its line in the original.
struct Converted {
    code: String,
    notes: Vec<(usize, String)>,
}

/// Converts the files of a project, all together: what one uses of another is known.
fn convert(files: &[PathBuf]) -> Result<Vec<Result<Converted, String>>, String> {
    let tool = load_tool("convertidor/main.urx").map_err(|e| {
        print_errors(&e.sources, &e.errors);
        "El convertidor no se pudo abrir".to_string()
    })?;
    stdlib::set_program_args(files.iter().map(|f| f.to_string_lossy().into_owned()).collect());
    let mut program = Interpreter::with_captured_output();
    let result = program.run_project(&tool);
    let said = program.take_output().join("\n");
    result.map_err(|e| program.format_error(&e))?;
    let answer = json::parse(&said).ok_or("El convertidor no respondió lo que se esperaba")?;
    Ok(answer.items().iter().map(read_converted).collect())
}

fn read_converted(answer: &Value) -> Result<Converted, String> {
    if let Some(error) = answer.text_at("error").filter(|e| !e.is_empty()) {
        return Err(error);
    }
    let code = answer.text_at("codigo").unwrap_or_default();
    let notes = answer.at("notas").items();
    Ok(Converted {
        // What cannot be formatted has a mistake, and the check will say which.
        code: format_source(&code).unwrap_or(code),
        notes: notes
            .iter()
            .map(|n| (n.at("linea").as_index().unwrap_or(0), n.text_at("texto").unwrap_or_default()))
            .collect(),
    })
}

/// Whether the result has mistakes that keep it from running, which are shown.
fn has_mistakes(path: &Path, code: &str) -> bool {
    let name = path.to_string_lossy();
    let project = match Project::load(&name, code, base_dir_of(&name)) {
        Ok(project) => project,
        Err(e) => {
            print_errors(&e.sources, &e.errors);
            return true;
        }
    };
    let modules: Vec<_> = project.modules.iter().map(|m| (&m.program, !m.is_std)).collect();
    match TypeChecker::check_project(&project.main, &modules, false) {
        Ok(()) => false,
        Err(errors) => {
            print_errors(&project.sources, &errors);
            true
        }
    }
}

pub fn run(args: &[String]) -> i32 {
    if args.is_empty() || args.iter().any(|a| a == "--ayuda" || a == "--help") {
        println!("{}", USAGE);
        return i32::from(args.is_empty());
    }
    match read_options(args).and_then(|options| convert_all(&options)) {
        Ok(good) => i32::from(!good),
        Err(why) => {
            eprintln!("{}\n\n{}", why, USAGE);
            1
        }
    }
}

/// Converts what the options say. Whether every result can run.
fn convert_all(options: &Options) -> Result<bool, String> {
    let from = &options.from;
    let mut files = Vec::new();
    if from.is_dir() {
        find(from, &mut files);
        if files.is_empty() {
            return Err(format!("En '{}' no hay programas de Python ni de JavaScript", from.display()));
        }
    } else if !from.is_file() {
        return Err(format!("No existe '{}'", from.display()));
    } else if !is_program(from) {
        return Err(format!("'{}' no es un programa de Python (.py), JavaScript (.js) ni TypeScript (.ts)", from.display()));
    } else {
        files.push(from.clone());
    }
    let target = |file: &Path| match (&options.to, from.is_dir()) {
        (None, _) => file.with_extension("urx"),
        (Some(to), true) => to.join(file.strip_prefix(from).unwrap_or(file)).with_extension("urx"),
        (Some(to), false) if to.is_dir() => {
            to.join(file.file_name().unwrap_or_default()).with_extension("urx")
        }
        (Some(to), false) => to.clone(),
    };
    if !options.shows && !options.replaces {
        // Before converting anything, so nothing is left half done.
        if let Some(taken) = files.iter().map(|f| target(f)).find(|t| t.exists()) {
            return Err(format!("Ya existe '{}'. Usa --reemplazar para escribir encima", taken.display()));
        }
    }
    let mut targets: Vec<PathBuf> = files.iter().map(|f| target(f)).collect();
    targets.sort();
    if let Some(pair) = targets.windows(2).find(|p| p[0] == p[1]) {
        return Err(format!("Dos archivos quedarían en '{}': conviértelos por separado", pair[0].display()));
    }
    let converted = convert(&files)?;
    let mut results = Vec::new();
    let mut good = true;
    for (file, made) in files.iter().zip(converted) {
        let shown = shown_path(&file.to_string_lossy());
        let made = match made {
            Ok(made) => made,
            Err(why) => {
                eprintln!("{}: no se pudo convertir. {}", shown, why);
                good = false;
                continue;
            }
        };
        let to = target(file);
        if options.shows {
            print!("{}", made.code);
        } else {
            save(&to, &made.code)?;
            println!("{} -> {}", shown, shown_path(&to.to_string_lossy()));
        }
        for (line, note) in &made.notes {
            eprintln!("  línea {}: {}", line, note);
        }
        results.push((to, made.code));
    }
    // At the end, because some may use the others.
    let broken = results.iter().filter(|(path, code)| has_mistakes(path, code)).count();
    if broken > 0 {
        eprintln!("{} programa(s) todavía no funcionan: corrige lo que dicen los errores.", broken);
    }
    if results.len() > 1 {
        println!("{} programa(s) convertidos.", results.len());
    }
    Ok(good && broken == 0)
}

fn save(path: &Path, code: &str) -> Result<(), String> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    parent
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|_| fs::write(path, code))
        .map_err(|e| format!("No se pudo guardar '{}': {}", path.display(), e))
}
