//! Compiles the Rust that `emit` writes. The runtime it needs travels inside `umbrix` as
//! source, because a compiled library only works with the rustc that made it. It is compiled
//! the first time and kept in `~/.umbrix/nativo`, or in the folder that `UMBRIX_NATIVO` says,
//! so later builds only compile the program.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use umbrix_eval::modules::{home_dir, resources};
use umbrix_eval::native_crypto;

// (crate, file inside its `src`, text)
include!(concat!(env!("OUT_DIR"), "/runtime_sources.rs"));

/// The crates of the runtime, each after the ones it uses.
const CRATES: [(&str, &[&str]); 4] = [
    ("umbrix_ast", &[]),
    ("umbrix_lexer", &["umbrix_ast"]),
    ("umbrix_parser", &["umbrix_ast", "umbrix_lexer"]),
    ("umbrix_eval", &["umbrix_ast", "umbrix_lexer", "umbrix_parser"]),
];

const HINT: &str = "Para compilar a código nativo instala Rust desde https://rustup.rs.";

pub fn compile(code: &str, out: &Path) -> Result<(), String> {
    let runtime = runtime()?;
    let work = Workshop::new(&std::env::temp_dir())?;
    let source = work.0.join("programa.rs");
    fs::write(&source, code).map_err(|e| format!("No se pudo escribir el programa: {e}"))?;
    let made = work.0.join(if cfg!(windows) { "programa.exe" } else { "programa" });
    let mut rustc = rustc();
    rustc.arg(&source).arg("-o").arg(&made);
    rustc.args(["--crate-name", "programa", "-C", "strip=debuginfo"]);
    use_crate(&mut rustc, &runtime, "umbrix_eval");
    run(&mut rustc)?;
    // Copied, not moved: the temporary folder may be on another disk.
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::copy(&made, out)
        .map(drop)
        .map_err(|e| format!("No se pudo guardar '{}': {e}", out.display()))
}

fn rustc() -> Command {
    let mut rustc = Command::new("rustc");
    rustc.args(["--edition=2021", "-A", "warnings", "-C", "opt-level=3"]);
    rustc
}

fn library(name: &str) -> String {
    format!("lib{name}.rlib")
}

fn use_crate(rustc: &mut Command, folder: &Path, name: &str) {
    let mut path = std::ffi::OsString::from(format!("{name}="));
    path.push(folder.join(library(name)));
    rustc.arg("--extern").arg(path).arg("-L").arg(folder);
}

fn run(rustc: &mut Command) -> Result<(), String> {
    let result = rustc.output().map_err(missing)?;
    if result.status.success() {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(&result.stderr);
    let first = detail.lines().find(|l| l.starts_with("error")).unwrap_or("error desconocido");
    Err(format!("rustc no pudo compilar el programa ({first}).\n{detail}"))
}

fn missing(e: io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => format!("No se encontró 'rustc'. {HINT}"),
        _ => format!("No se pudo ejecutar 'rustc': {e}"),
    }
}

/// The folder with the compiled runtime, made now if needed.
fn runtime() -> Result<PathBuf, String> {
    let version = Command::new("rustc").arg("-vV").output().map_err(missing)?;
    if !version.status.success() {
        return Err(format!("'rustc' no funciona. {HINT}"));
    }
    let mut identity = String::from_utf8_lossy(&version.stdout).into_owned();
    for (name, file, text) in RUNTIME {
        identity.push_str(&format!("{name}/{file} {}\n{text}", text.len()));
    }
    // The library also goes inside it.
    for (name, text) in resources() {
        identity.push_str(&format!("{name} {}\n{text}", text.len()));
    }
    let name = format!("motor-{}", &native_crypto::sha256_hex(identity.as_bytes())[..16]);
    let shelf = match std::env::var_os("UMBRIX_NATIVO") {
        Some(folder) => PathBuf::from(folder),
        None => {
            let home = home_dir().ok_or("No se encontró tu carpeta personal")?;
            home.join(".umbrix").join("nativo")
        }
    };
    let ready = shelf.join(&name);
    if ready.join(library("umbrix_eval")).is_file() {
        let _ = fs::write(ready.join(LAST_USE), "");
        return Ok(ready);
    }
    private_folder(&shelf)?;
    eprintln!("Preparando el motor nativo. Solo ocurre la primera vez y tarda cerca de medio minuto...");
    // Made apart and then given its name, so nobody finds it half done.
    let work = Workshop::new(&shelf)?;
    build_runtime(&work.0)?;
    let _ = fs::write(work.0.join(LAST_USE), "");
    if fs::rename(&work.0, &ready).is_err() && !ready.is_dir() {
        return Err(format!("No se pudo guardar el motor en '{}'", ready.display()));
    }
    forget_old(&shelf, &name);
    Ok(ready)
}

fn build_runtime(folder: &Path) -> Result<(), String> {
    let write = |path: PathBuf, text: &str| {
        let parent = path.parent().map_or(Ok(()), fs::create_dir_all);
        parent.and_then(|_| fs::write(&path, text)).map_err(|e| e.to_string())
    };
    let sources = folder.join("src");
    for (name, file, text) in RUNTIME {
        write(sources.join(name).join(file), text)?;
    }
    let embedded = |std: bool| -> Vec<&(&str, &str)> {
        resources().filter(|(n, _)| n.starts_with("std/") == std).collect()
    };
    let list = |files: Vec<&(&str, &str)>| format!("&{files:?}");
    let std_and_js = format!(
        "pub const STD: &[(&str, &str)] = {};\nconst JS: &[(&str, &str)] = {};\nconst TOOLS: &[(&str, &str)] = &[];\n",
        list(embedded(true)),
        list(embedded(false))
    );
    write(folder.join("embedded_std.rs"), &std_and_js)?;
    for (name, uses) in CRATES {
        let mut rustc = rustc();
        rustc
            .arg(sources.join(name).join("lib.rs"))
            .args(["--crate-type", "rlib", "--crate-name", name])
            .arg("--out-dir")
            .arg(folder)
            .env("OUT_DIR", folder)
            .env("CARGO_PKG_VERSION", crate::VERSION);
        for used in uses {
            use_crate(&mut rustc, folder, used);
        }
        run(&mut rustc)?;
    }
    let _ = fs::remove_dir_all(sources);
    let _ = fs::remove_file(folder.join("embedded_std.rs"));
    Ok(())
}

/// Its date tells when a runtime was used for the last time.
const LAST_USE: &str = "usado";
const MONTH: Duration = Duration::from_secs(30 * 24 * 3600);

/// Removes the runtimes of other versions that nobody has used for a month. A newer one may
/// belong to another `umbrix` that is compiling right now.
fn forget_old(shelf: &Path, current: &str) {
    for entry in fs::read_dir(shelf).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let used = fs::metadata(entry.path().join(LAST_USE)).and_then(|m| m.modified());
        let is_old = used.is_ok_and(|at| at.elapsed().is_ok_and(|t| t > MONTH));
        if name.starts_with("motor-") && name != current && is_old {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// What is in it ends up inside programs, so only its owner may write there.
fn private_folder(path: &Path) -> Result<(), String> {
    let mut folder = fs::DirBuilder::new();
    folder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder
        .create(path)
        .map_err(|e| format!("No se pudo crear '{}': {e}", path.display()))
}

/// A temporary folder with a name that nobody can guess, which goes away at the end.
struct Workshop(PathBuf);

impl Workshop {
    fn new(inside: &Path) -> Result<Self, String> {
        let path = inside.join(format!("umbrix_{}", native_crypto::uuid_v4()?));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut folder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        folder
            .create(&path)
            .map_err(|e| format!("No se pudo crear una carpeta temporal: {e}"))?;
        Ok(Self(path))
    }
}

impl Drop for Workshop {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
