use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    embed_runtime();
    println!("cargo:rerun-if-changed=../../assets/umbrix-icon.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir
        .join("..")
        .join("..")
        .join("assets")
        .join("umbrix-icon.ico");
    if !ico_path.exists() {
        return;
    }

    let Some(rc_exe) = find_rc_exe() else {
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_file = out_dir.join("umbrix_icon.rc");
    let res_file = out_dir.join("umbrix_icon.res");

    let escaped_ico = ico_path
        .canonicalize()
        .unwrap_or(ico_path)
        .to_string_lossy()
        .replace(r"\\?\", "")
        .replace('\\', "\\\\");

    let rc_content = format!("1 ICON \"{}\"\r\n", escaped_ico);
    if fs::write(&rc_file, rc_content).is_err() {
        return;
    }

    let status = Command::new(rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_file)
        .arg(&rc_file)
        .status();

    if status.is_ok_and(|s| s.success()) && res_file.exists() {
        println!("cargo:rustc-link-arg-bin=umbrix={}", res_file.display());
    }
}

/// The files of a crate, by their path inside `src` with `/`.
fn source_files(folder: &Path, inside: &str, out: &mut Vec<String>) {
    for entry in fs::read_dir(folder).expect("source folder") {
        let entry = entry.unwrap();
        let name = format!("{inside}{}", entry.file_name().into_string().unwrap());
        if entry.path().is_dir() {
            source_files(&entry.path(), &format!("{name}/"), out);
        } else if [".rs", ".txt", ".py", ".js"].iter().any(|end| name.ends_with(end)) {
            out.push(name);
        }
    }
}

/// The source of the runtime, for `umbrix build` (see `src/native/toolchain.rs`).
fn embed_runtime() {
    let crates = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("..");
    let mut out = String::from("const RUNTIME: &[(&str, &str, &str)] = &[\n");
    for name in ["ast", "lexer", "parser", "eval"] {
        let folder = crates.join(format!("umbrix-{name}")).join("src");
        println!("cargo:rerun-if-changed={}", folder.display());
        let mut files = Vec::new();
        source_files(&folder, "", &mut files);
        files.sort();
        for file in files {
            let path = folder.join(&file).canonicalize().unwrap();
            out.push_str(&format!(
                "    (\"umbrix_{name}\", {file:?}, include_str!({path:?})),\n"
            ));
        }
    }
    out.push_str("];\n");
    let target = PathBuf::from(env::var("OUT_DIR").unwrap()).join("runtime_sources.rs");
    fs::write(target, out).unwrap();
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(status) = Command::new("rc.exe").arg("/?").output() {
        if !status.stdout.is_empty() || !status.stderr.is_empty() {
            return Some(PathBuf::from("rc.exe"));
        }
    }
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if !kits_bin.exists() {
        return None;
    }
    let mut versions: Vec<PathBuf> = fs::read_dir(kits_bin)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    for v in versions.into_iter().rev() {
        let cand = v.join("x64").join("rc.exe");
        if cand.exists() {
            return Some(cand);
        }
    }
    None
}
