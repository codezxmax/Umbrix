//! `umbrix test`: runs each test file on its own, several at the same time.

use crate::answers;
use crate::coverage::{self, Report};
use crate::isolation;
use crate::lsp::json::{self, Json};
use crate::program::find_programs;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};
use umbrix_eval::Value;

const USAGE: &str = "Uso: umbrix test [carpeta o archivo] [--cobertura] [--vigilar] [--filtro texto] [--hilos n] [--json] [--aislado]";

#[derive(Debug, PartialEq)]
struct Options {
    target: PathBuf,
    coverage: bool,
    watch: bool,
    json: bool,
    filter: Option<String>,
    threads: usize,
}

impl Options {
    fn read(args: &[String]) -> Result<Self, String> {
        let mut out = Self {
            target: PathBuf::from("."),
            coverage: false,
            watch: false,
            json: false,
            filter: None,
            threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
        };
        let mut args = args.iter();
        let mut has_target = false;
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--cobertura" => out.coverage = true,
                "--vigilar" => out.watch = true,
                "--json" => out.json = true,
                "--filtro" => match args.next() {
                    Some(text) => out.filter = Some(text.to_lowercase()),
                    None => return Err("A '--filtro' le falta el texto que buscas".into()),
                },
                "--hilos" => match args.next().and_then(|n| n.parse().ok()) {
                    Some(n) if n > 0 => out.threads = n,
                    _ => return Err("'--hilos' necesita un número desde 1".into()),
                },
                other if other.starts_with('-') => {
                    return Err(format!("Opción desconocida '{}'\n{}", other, USAGE))
                }
                target if !has_target => {
                    has_target = true;
                    out.target = PathBuf::from(target);
                }
                other => return Err(format!("Sobra '{}'\n{}", other, USAGE)),
            }
        }
        if out.json && (out.watch || out.coverage) {
            return Err("'--json' no va con '--vigilar' ni con '--cobertura'".into());
        }
        Ok(out)
    }
}

/// Runs the command and returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let options = match Options::read(args) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("{}", e);
            return 1;
        }
    };
    if options.watch {
        watch(&options);
    }
    run_once(&options)
}

/// Whether a file is a test: the ones in folders called `tests` or `pruebas`, plus
/// `test_*.urx`, `*_test.urx` and the like anywhere.
fn is_test(path: &Path) -> bool {
    let folders = path.parent().into_iter().flat_map(Path::iter);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    folders.into_iter().any(|f| f == "tests" || f == "pruebas")
        || ["test", "prueba"].iter().any(|w| {
            stem.starts_with(&format!("{}_", w)) || stem.ends_with(&format!("_{}", w))
        })
}

/// The tests of a file or a folder.
pub fn tests_in(target: &Path) -> Vec<PathBuf> {
    let options = Options {
        target: target.to_path_buf(),
        coverage: false,
        watch: false,
        json: false,
        filter: None,
        threads: 1,
    };
    find_tests(&options)
}

fn find_tests(options: &Options) -> Vec<PathBuf> {
    if options.target.is_file() {
        return vec![options.target.clone()];
    }
    let mut files = Vec::new();
    find_programs(&options.target, &mut files);
    // Asking for a folder called `tests` is asking for what it has.
    let full = options.target.canonicalize().unwrap_or_default();
    let all = full.ends_with("tests") || full.ends_with("pruebas");
    files.retain(|f| all || is_test(f.strip_prefix(&options.target).unwrap_or(f)));
    if let Some(text) = &options.filter {
        files.retain(|f| f.to_string_lossy().to_lowercase().contains(text));
    }
    files
}

struct Outcome {
    ok: bool,
    seconds: f64,
    /// What helps to find the problem.
    details: Vec<String>,
    report: Report,
    /// What `run --json` said, if it was asked for.
    answer: String,
}

impl Outcome {
    fn into_answer(self, file: &Path) -> Value {
        let answer = json::parse(&self.answer).unwrap_or(Value::Void);
        json::object([
            ("archivo", json::text(shown(file.strip_prefix("./").unwrap_or(file)))),
            ("ok", Value::Bool(self.ok)),
            ("segundos", Value::Float((self.seconds * 1000.0).round() / 1000.0)),
            ("errores", json::list(answer.at("errores").items())),
            ("detalle", json::list(self.details.iter().map(json::text))),
        ])
    }
}

fn run_file(exe: &Path, file: &Path, options: &Options) -> Outcome {
    let started = Instant::now();
    let mut command = Command::new(exe);
    let notes = options.coverage.then(coverage::temporary_file);
    command.arg(if options.coverage { coverage::COMMAND } else { "run" });
    // The table of the project is for the program: its tests need other things.
    match isolation::flags().written {
        flags if flags.is_empty() => command.arg(isolation::EVERYTHING),
        flags => command.args(flags),
    };
    if options.json {
        command.arg("--json");
    }
    command.args(&notes);
    let result = command.arg(file).output();
    let seconds = started.elapsed().as_secs_f64();
    let report = notes.map(|n| Report::read_and_remove(&n)).unwrap_or_default();
    let mut answer = String::new();
    let (ok, details) = match result {
        Ok(out) if out.status.success() => (true, Vec::new()),
        Ok(out) => {
            // Only what helps, not every test that passed.
            let mut text =
                [out.stdout, out.stderr].map(|t| String::from_utf8_lossy(&t).to_string());
            if options.json {
                // Its answer is the last line, unless the program ended by itself.
                let (before, last) = text[1].trim_end().rsplit_once('\n').unwrap_or(("", &text[1]));
                if last.starts_with("{\"esquema\"") {
                    answer = last.to_string();
                    text[1] = before.to_string();
                }
            }
            let lines = text.iter().flat_map(|t| t.lines());
            let useful = lines.filter(|l| !l.trim_start().starts_with("[OK]"));
            (false, useful.map(String::from).collect())
        }
        Err(e) => (false, vec![e.to_string()]),
    };
    Outcome {
        ok,
        seconds,
        details,
        report,
        answer,
    }
}

fn run_once(options: &Options) -> i32 {
    let files = find_tests(options);
    if files.is_empty() {
        let why = match &options.filter {
            Some(text) => format!(
                "Ninguna prueba de '{}' contiene '{}' en su nombre.",
                options.target.display(),
                text
            ),
            None => format!(
                "No se encontraron pruebas en '{}'. Guárdalas en una carpeta 'tests' o llámalas test_algo.urx.",
                options.target.display()
            ),
        };
        if options.json {
            let errors = json::list([answers::plain_error(&why)]);
            println!("{}", json::write(&answers::answer("test", errors)));
        } else {
            eprintln!("{}", why);
        }
        return 1;
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            eprintln!("No se pudo localizar umbrix: {}", e);
            return 1;
        }
    };
    let start = Instant::now();
    let mut failed = 0;
    let mut report = Report::default();
    let mut found = Vec::new();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let (sender, results) = mpsc::channel();
        for _ in 0..options.threads.min(files.len()) {
            let sender = sender.clone();
            let (next, files, exe) = (&next, &files, &exe);
            scope.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(file) = files.get(i) else {
                    break;
                };
                let outcome = run_file(exe, file, options);
                if sender.send((i, outcome)).is_err() {
                    break;
                }
            });
        }
        drop(sender);
        // Shown in order, each one as soon as the ones before it have ended.
        let mut waiting: BTreeMap<usize, Outcome> = BTreeMap::new();
        let mut turn = 0;
        for (i, outcome) in results {
            waiting.insert(i, outcome);
            while let Some(outcome) = waiting.remove(&turn) {
                failed += usize::from(!outcome.ok);
                turn += 1;
                if options.json {
                    found.push(outcome.into_answer(&files[turn - 1]));
                    continue;
                }
                let file = files[turn - 1].strip_prefix("./").unwrap_or(&files[turn - 1]);
                let mark = if outcome.ok { "[OK]   " } else { "[FALLA]" };
                println!("  {} {} ({:.2} s)", mark, shown(file), outcome.seconds);
                for line in &outcome.details {
                    println!("          {}", line);
                }
                report.add(outcome.report);
            }
        }
    });
    if options.json {
        let errors = found.iter().flat_map(|a| a.at("errores").items());
        let answer = answers::answer("test", json::list(errors));
        json::set(&answer, "ok", Value::Bool(failed == 0));
        json::set(&answer, "correctos", json::int(files.len() - failed));
        json::set(&answer, "fallas", json::int(failed));
        json::set(&answer, "archivos", json::list(found));
        println!("{}", json::write(&answer));
        return i32::from(failed > 0);
    }
    println!(
        "{} archivo(s): {} correctos, {} con fallas ({:.2} s)",
        files.len(),
        files.len() - failed,
        failed,
        start.elapsed().as_secs_f64()
    );
    if options.coverage {
        report.add(unused_files(options, &report));
        report.retain(|path| !is_test(Path::new(path)));
        print!("{}", report.show());
    }
    i32::from(failed > 0)
}

/// Programs of the folder that no test loads: nothing in them is tested.
fn unused_files(options: &Options, seen: &Report) -> Report {
    let mut files = Vec::new();
    if options.target.is_dir() && options.filter.is_none() {
        find_programs(&options.target, &mut files);
    }
    let mut out = Report::default();
    for file in files {
        let name = crate::program::shown_path(&file.to_string_lossy());
        if !name.starts_with("std/") && !seen.has(&name) {
            if let Ok(text) = fs::read_to_string(&file) {
                out.add_unused(&name, &text);
            }
        }
    }
    out
}

/// When each file that matters changed for the last time.
fn stamps(options: &Options) -> BTreeMap<PathBuf, SystemTime> {
    let mut files = Vec::new();
    find_programs(Path::new("."), &mut files);
    if options.target.is_dir() {
        find_programs(&options.target, &mut files);
    } else {
        files.push(options.target.clone());
    }
    let time = |f: PathBuf| {
        let changed = fs::metadata(&f).and_then(|m| m.modified()).ok()?;
        Some((f, changed))
    };
    files.into_iter().filter_map(time).collect()
}

/// A path as it is written in a program, in any system.
fn shown(file: &Path) -> String {
    file.to_string_lossy().replace('\\', "/")
}

/// Runs the tests again each time a program changes, until the person stops it.
fn watch(options: &Options) -> ! {
    let mut before = stamps(options);
    run_once(options);
    println!("\nEsperando cambios. Presiona Ctrl+C para terminar.");
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let now = stamps(options);
        if now == before {
            continue;
        }
        let changed = now
            .iter()
            .find(|(f, t)| before.get(*f) != Some(t))
            .map(|(f, _)| f)
            .or_else(|| before.keys().find(|f| !now.contains_key(*f)));
        if let Some(file) = changed {
            let file = file.strip_prefix("./").unwrap_or(file);
            println!("\nCambió {}:", shown(file));
        }
        before = now;
        run_once(options);
        println!("\nEsperando cambios. Presiona Ctrl+C para terminar.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_are_found_by_their_name_or_folder() {
        for (path, expected) in [
            ("tests/x.urx", true),
            ("a/pruebas/b/x.urx", true),
            ("test_x.urx", true),
            ("a/x_prueba.urx", true),
            ("testigo.urx", false),
            ("src/main.urx", false),
        ] {
            assert_eq!(is_test(Path::new(path)), expected, "{path}");
        }
    }

    #[test]
    fn options_are_read_in_any_order() {
        let read = |line: &str| {
            let args: Vec<String> = line.split(' ').map(String::from).collect();
            Options::read(&args)
        };
        let o = read("--filtro Suma mis --hilos 2 --cobertura").unwrap();
        assert_eq!((o.target.to_str(), o.threads), (Some("mis"), 2));
        assert_eq!(o.filter.as_deref(), Some("suma"));
        assert!(o.coverage && !o.watch);
        for bad in ["--filtro", "--hilos 0", "--nada", "a b"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
