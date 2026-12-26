//! `umbrix convertir`: turns programs in Python, JavaScript or TypeScript into Umbrix, and the
//! ones in Umbrix into Python. The work is done by the programs of `convertidor/`, written in
//! Umbrix; this finds the files, saves the results and checks them.

use crate::fmt::format_source;
use crate::lsp::json::{self, Json};
use crate::program::{base_dir_of, print_errors, shown_path};
use crate::to_python;
use std::fs;
use std::path::{Path, PathBuf};
use umbrix_eval::modules::{load_tool, Project};
use umbrix_eval::{stdlib, Interpreter, Value};
use umbrix_typecheck::TypeChecker;

const USAGE: &str = "\
USO: umbrix convertir <archivo o carpeta> [-o salida] [--a python] [--mostrar] [--reemplazar]

  Pasa a Umbrix programas de Python (.py), JavaScript (.js, .mjs, .cjs) y TypeScript (.ts),
  y a Python los de Umbrix (.urx).
  -o salida       Dónde guardarlo. Si no, queda al lado del original
  --a python      De una carpeta con programas de varios lenguajes, convierte los de Umbrix
  --mostrar       Lo escribe en la pantalla, sin guardar nada
  --reemplazar    Escribe encima de lo que haya";

const ENDINGS: [&str; 7] = ["py", "js", "mjs", "cjs", "ts", "mts", "cts"];
/// Folders with code of others, or made by tools.
const FOREIGN: [&str; 6] = ["node_modules", "__pycache__", "venv", "env", "dist", "build"];

struct Options {
    from: PathBuf,
    to: Option<PathBuf>,
    /// From Umbrix to Python.
    is_back: bool,
    shows: bool,
    replaces: bool,
}

fn read_options(args: &[String]) -> Result<Options, String> {
    let (mut from, mut to, mut shows, mut replaces, mut is_back) = (None, None, false, false, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-o" | "--salida" => to = Some(args.next().ok_or("Falta dónde guardarlo después de -o")?.into()),
            "--mostrar" => shows = true,
            "--a" => match args.next().map(String::as_str) {
                Some("python") => is_back = true,
                Some("umbrix") => is_back = false,
                Some(other) => return Err(format!("No se puede convertir a '{}': solo a python o a umbrix", other)),
                None => return Err("Falta el lenguaje después de --a: python o umbrix".into()),
            },
            "--reemplazar" => replaces = true,
            option if option.starts_with('-') => {
                return Err(format!("'umbrix convertir' no tiene la opción '{}'", option))
            }
            path if from.is_none() => from = Some(PathBuf::from(path)),
            other => return Err(format!("Sobra '{}'", other)),
        }
    }
    let from = from.ok_or("Falta el archivo o la carpeta que quieres convertir")?;
    let is_back = is_back || (from.is_file() && is_umbrix(&from));
    Ok(Options { from, to, is_back, shows, replaces })
}

fn ending_of(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase()
}

fn is_umbrix(path: &Path) -> bool {
    ending_of(path) == "urx"
}

/// The programs in Python, JavaScript and TypeScript.
fn is_program(path: &Path) -> bool {
    let ending = ending_of(path);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // `.d.ts` only has types.
    ENDINGS.contains(&ending.as_str()) && !name.ends_with(".d.ts")
}

fn find(folder: &Path, is_wanted: fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> =
        fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if name.starts_with('.') || FOREIGN.contains(&name.as_str()) || path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            find(&path, is_wanted, out);
        } else if is_wanted(&path) {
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
        if !options.is_back {
            find(from, is_program, &mut files);
        }
        if files.is_empty() {
            // Only one way makes sense.
            find(from, is_umbrix, &mut files);
            if !files.is_empty() {
                return convert_back(options, &files);
            }
            return Err(format!("En '{}' no hay programas de Python, de JavaScript ni de Umbrix", from.display()));
        }
    } else if !from.is_file() {
        return Err(format!("No existe '{}'", from.display()));
    } else if options.is_back {
        return convert_back(options, std::slice::from_ref(from));
    } else if !is_program(from) {
        return Err(format!(
            "'{}' no es un programa de Python (.py), JavaScript (.js), TypeScript (.ts) ni Umbrix (.urx)",
            from.display()
        ));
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

/// Converts programs of Umbrix to Python. Next to them goes a folder with what they use of the
/// library.
fn convert_back(options: &Options, files: &[PathBuf]) -> Result<bool, String> {
    let from = &options.from;
    let folder_of = |path: &Path| path.parent().filter(|p| !p.as_os_str().is_empty()).map_or(".".into(), Path::to_path_buf);
    let root = if from.is_dir() { from.clone() } else { folder_of(from) };
    // `-o programa.py` also says how the program is called.
    let named = options.to.as_ref().filter(|to| !from.is_dir() && !to.is_dir() && ending_of(to) == "py");
    let folder = match (&options.to, named) {
        (_, Some(to)) => folder_of(to),
        (Some(to), None) => to.clone(),
        (None, None) => root.clone(),
    };
    let made = to_python::convert(files, &root, &folder)?;
    let target = |file: &to_python::PythonFile| match named {
        Some(to) if file.from.as_deref() == Some(from.as_path()) => to.clone(),
        _ => folder.join(&file.path),
    };
    if !options.shows && !options.replaces {
        // The ones of the library keep what they had for other programs.
        let mut mine = made.iter().filter(|f| f.from.is_some()).map(&target);
        if let Some(taken) = mine.find(|t| t.exists()) {
            return Err(format!("Ya existe '{}'. Usa --reemplazar para escribir encima", taken.display()));
        }
    }
    for file in &made {
        let Some(original) = &file.from else {
            if !options.shows {
                save(&target(file), &file.code)?;
            }
            continue;
        };
        if options.shows {
            if from.is_dir() || *original == *from {
                print!("{}", file.code);
            }
        } else {
            let to = target(file);
            save(&to, &file.code)?;
            println!("{} -> {}", shown_path(&original.to_string_lossy()), shown_path(&to.to_string_lossy()));
        }
        for (line, note) in &file.notes {
            eprintln!("  línea {}: {}", line, note);
        }
    }
    if !options.shows && made.iter().any(|f| f.from.is_none()) {
        println!("Lo que usan de Umbrix quedó en {}", shown_path(&folder.join("umbrix_std").to_string_lossy()));
    }
    Ok(true)
}

fn save(path: &Path, code: &str) -> Result<(), String> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    parent
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|_| fs::write(path, code))
        .map_err(|e| format!("No se pudo guardar '{}': {}", path.display(), e))
}
