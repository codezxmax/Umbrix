//! `umbrix convertir`: every program of `tests/convertir` has to print, once it is Umbrix, what
//! the original prints. That is in the `.salida` files, written by Python and Node. And the way
//! back: programs of Umbrix that have to print the same in Python.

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
    sb.write("raro.py", "print(1)\nprint(eval(\"1 + 1\"))\n");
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

/// A Python new enough for what the converter writes.
fn python() -> Option<&'static str> {
    let recent = |name: &&str| {
        let asked = std::process::Command::new(name)
            .args(["-c", "import sys; sys.exit(sys.version_info < (3, 10))"])
            .output();
        asked.is_ok_and(|out| out.status.success())
    };
    ["python3", "python"].into_iter().find(recent)
}

/// What a converted program prints, with its errors after it if it did not end well.
fn run_python(sb: &Sandbox, python: &str, program: &Path) -> String {
    let mut child = sb
        .command(python)
        .env("PYTHONUTF8", "1")
        .arg(program)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdin.take());
    let out = child.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    if out.status.success() {
        said
    } else {
        said + &String::from_utf8_lossy(&out.stderr)
    }
}

fn to_python(sb: &Sandbox, from: &str, to: &str) {
    let out = sb.umbrix(&["convertir", from, "--a", "python", "-o", to]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn umbrix_programs_do_the_same_in_python() {
    let Some(python) = python() else { return };
    let sb = Sandbox::new();
    let names = ["basico", "etiquetas", "tipos", "lenguaje16"];
    for name in names {
        sb.write(&format!("programas/{name}.urx"), &text(&repo().join(format!("tests/programas/{name}.urx"))));
    }
    to_python(&sb, "programas", "salida");
    for name in names {
        let expected = sb.umbrix(&["run", &format!("programas/{name}.urx")]);
        let expected = String::from_utf8_lossy(&expected.stdout).replace("\r\n", "\n");
        let program = sb.path("salida").join(format!("{name}.py"));
        assert_eq!(run_python(&sb, python, &program), expected, "{name}");
    }
}

/// Python to Umbrix and back, and also what came from JavaScript.
#[test]
fn what_was_converted_also_goes_to_python() {
    let Some(python) = python() else { return };
    let programs = [
        "python/53_reenvio.py",
        "python/56_errores.py",
        "python/57_generadores.py",
        "python/59_clases_dificiles.py",
        "js/37_objeto_metodos.js",
        "js/55_dificil_control.js",
        "js/56_dificil_clases.js",
        "js/60_atajos.js",
    ];
    let sb = Sandbox::new();
    let folder = repo().join("tests/convertir");
    // A module of Python cannot start with a number.
    let plain = |name: &str| {
        let (part, file) = name.split_once('/').unwrap();
        (part.to_string(), file.split_once('_').unwrap().1.to_string())
    };
    for name in programs {
        let (part, file) = plain(name);
        sb.write(&format!("{part}/{file}"), &text(&folder.join(name)));
    }
    copy_programs(&folder.join("proyectos/atajos"), &sb.path("atajos"));
    for part in ["python", "js", "atajos"] {
        let (umbrix, back) = (format!("{part}_urx"), format!("{part}_py"));
        let out = sb.umbrix(&["convertir", part, "-o", &umbrix]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        to_python(&sb, &umbrix, &back);
    }
    for name in programs {
        let (part, file) = plain(name);
        let program = sb.path(&format!("{part}_py")).join(file).with_extension("py");
        let expected = text(&folder.join(name).with_extension("salida"));
        assert_eq!(run_python(&sb, python, &program), expected, "{name}");
    }
    let expected = text(&folder.join("proyectos/atajos/principal.salida"));
    assert_eq!(run_python(&sb, python, &sb.path("atajos_py/principal.py")), expected);
}

#[test]
fn what_python_does_not_have_says_so() {
    let sb = Sandbox::new();
    sb.write("red.urx", "decir \"hola\"\nfijo t = tensor.crear([1.0, 2.0])\ndecir t\n");
    let out = sb.umbrix(&["convertir", "red.urx"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("tensor.crear"));
    if let Some(python) = python() {
        let said = run_python(&sb, python, &sb.path("red.py"));
        assert!(said.starts_with("hola\n") && said.contains("'tensor.crear' no está disponible en Python"), "{said}");
    }
}
