//! `umbrix convertir`: every program of `tests/convertir` has to print, once it is Umbrix, what
//! the original prints. That is in the `.salida` files, written by Python and Node.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;

mod sandbox;
use sandbox::*;

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

/// Copies the programs, without what they print: with Git on Windows the lines end in `\r\n`.
fn copy_programs(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_programs(&path, &target);
        } else {
            fs::write(target, text(&path)).unwrap();
        }
    }
}

/// Runs what came out of a program and compares it with what the original printed.
fn difference(sb: &Sandbox, program: &Path, original: &Path) -> Option<String> {
    let mut child = sb
        .command(env!("CARGO_BIN_EXE_umbrix"))
        .arg("run")
        .arg(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let input = original.with_extension("entrada");
    if input.exists() {
        child.stdin.take().unwrap().write_all(text(&input).as_bytes()).unwrap();
    }
    drop(child.stdin.take());
    let out = child.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let expected = text(&original.with_extension("salida"));
    (said != expected).then(|| {
        format!(
            "{}\n--- se esperaba\n{}--- salió\n{}{}",
            original.display(),
            expected,
            said,
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

/// Converts a folder, runs the programs that are named and says which ones changed.
fn check(folder: &str, programs: impl Fn(&Path) -> Vec<PathBuf>) {
    let sb = Sandbox::new();
    let source = repo().join("tests/convertir").join(folder);
    copy_programs(&source, &sb.path("original"));
    let out = sb.umbrix(&["convertir", "original", "-o", "nuevo"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let pending = Mutex::new(programs(&source));
    assert!(!pending.lock().unwrap().is_empty());
    let changed = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let Some(original) = pending.lock().unwrap().pop() else { break };
                let inside = original.strip_prefix(&source).unwrap();
                let program = sb.path("nuevo").join(inside).with_extension("urx");
                changed.lock().unwrap().extend(difference(&sb, &program, &original));
            });
        }
    });
    let changed = changed.into_inner().unwrap();
    assert!(changed.is_empty(), "{} programa(s) cambiaron:\n{}", changed.len(), changed.join("\n"));
}

fn with_output(folder: &Path) -> Vec<PathBuf> {
    let paths = fs::read_dir(folder).unwrap().map(|e| e.unwrap().path());
    paths.filter(|p| p.extension().is_some_and(|e| e == "salida")).collect()
}

#[test]
fn python_programs_do_the_same() {
    check("python", with_output);
}

#[test]
fn javascript_and_typescript_programs_do_the_same() {
    check("js", with_output);
}

#[test]
fn projects_with_several_files_do_the_same() {
    check("proyectos", |folder| {
        let projects = fs::read_dir(folder).unwrap().map(|e| e.unwrap().path());
        projects.flat_map(|p| with_output(&p)).collect()
    });
}

#[test]
fn it_says_where_it_saves_and_what_it_could_not_convert() {
    let sb = Sandbox::new();
    sb.write("hola.py", "import otro_modulo\nprint('hola')\n");
    let out = sb.umbrix(&["convertir", "hola.py"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("hola.py -> hola.urx"));
    assert_eq!(sb.read("hola.urx"), "decir \"hola\"\n");

    // It does not overwrite by surprise.
    sb.write("hola.urx", "decir \"mío\"\n");
    let out = sb.umbrix(&["convertir", "hola.py"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Ya existe 'hola.urx'"));
    assert_eq!(sb.read("hola.urx"), "decir \"mío\"\n");
    assert!(sb.umbrix(&["convertir", "hola.py", "--reemplazar"]).status.success());
    assert_eq!(sb.read("hola.urx"), "decir \"hola\"\n");

    // What it does not know stops the program there, with a note.
    sb.write("raro.py", "print(1)\nprint(complex(1, 2))\n");
    let out = sb.umbrix(&["convertir", "raro.py", "--mostrar"]);
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("fallar(\"Falta convertir, de la línea 2"), "{said}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("línea 2:"));
    assert!(!sb.path("raro.urx").exists());

    // An error in the original has its line.
    sb.write("malo.py", "x = 1\ndef f(:\n");
    let out = sb.umbrix(&["convertir", "malo.py"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Línea 2"));
}
