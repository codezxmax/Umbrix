//! What the end-to-end tests share. Not every one of them uses all of it.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

pub fn repo() -> PathBuf {
    // Not `canonicalize`: on Windows it gives paths that Node does not understand.
    let mut folders = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
    folders.nth(2).unwrap().to_path_buf()
}

/// Temporary folder outside the repository, with the standard library installed in its
/// own home (`HOME/.umbrix/std`) like after running the installer.
pub struct Sandbox {
    pub root: PathBuf,
}

impl Sandbox {
    pub fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "umbrix_test_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let std_dir = root.join("home/.umbrix/std");
        fs::create_dir_all(&std_dir).unwrap();
        fs::create_dir_all(root.join("work")).unwrap();
        for entry in fs::read_dir(repo().join("std")).unwrap() {
            let path = entry.unwrap().path();
            fs::copy(&path, std_dir.join(path.file_name().unwrap())).unwrap();
        }
        Self { root }
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.join("work").join(rel)
    }

    pub fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    pub fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }

    pub fn command(&self, program: impl AsRef<Path>) -> Command {
        let mut cmd = Command::new(program.as_ref());
        cmd.current_dir(self.root.join("work"))
            .env("HOME", self.root.join("home"))
            .env("USERPROFILE", self.root.join("home"))
            // rustc is a rustup proxy that looks for its toolchain in the real home.
            .env("RUSTUP_HOME", rustup_home())
            // Each sandbox has a new home: without this, all of them would compile the runtime.
            .env("UMBRIX_NATIVO", concat!(env!("CARGO_TARGET_TMPDIR"), "/nativo"))
            .env("UMBRIX_NO_UPDATE_CHECK", "1");
        cmd
    }

    pub fn umbrix(&self, args: &[&str]) -> Output {
        self.command(env!("CARGO_BIN_EXE_umbrix"))
            .args(args)
            .output()
            .unwrap()
    }

    /// Compiles `code` with rustc and returns its executable.
    pub fn native(&self, code: &str) -> PathBuf {
        // The first one also prepares the runtime: the others wait for it.
        static FIRST: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
        let mut is_ready = FIRST.lock().unwrap_or_else(|e| e.into_inner());
        self.write("main.urx", code);
        let exe = self.path(if cfg!(windows) { "x.exe" } else { "x" });
        let build = || ok(self.umbrix(&["build", "main.urx", "-o", exe.to_str().unwrap()]));
        let said = if *is_ready {
            drop(is_ready);
            build()
        } else {
            let said = build();
            *is_ready = true;
            said
        };
        assert!(said.contains("Compilado nativamente"), "{said}\n{code}");
        exe
    }

    /// Runs `code` and returns its output, failing the test if the program fails.
    pub fn run(&self, code: &str) -> String {
        self.write("main.urx", code);
        ok(self.umbrix(&["run", "main.urx"]))
    }

    /// Runs `code`, which must fail, and returns what it printed as error.
    pub fn run_err(&self, code: &str) -> String {
        self.write("main.urx", code);
        err(self.umbrix(&["run", "main.urx"]))
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn rustup_home() -> PathBuf {
    std::env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
            PathBuf::from(home.unwrap_or_default()).join(".rustup")
        })
}

pub fn lines(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

pub fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "salida: {}\nerror: {}",
        lines(&out.stdout),
        lines(&out.stderr)
    );
    lines(&out.stdout)
}

pub fn err(out: Output) -> String {
    // A controlled failure, not a crash of the runtime.
    assert_eq!(out.status.code(), Some(1), "error: {}", lines(&out.stderr));
    lines(&out.stderr)
}

pub fn has(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
