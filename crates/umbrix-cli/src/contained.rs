//! Runs a program that someone else wrote, like an assistant, with limits of time and
//! output and as few permissions as possible.
//!
//! `umbrix run --aislado` closes the system to the program. Without it, only a person can
//! accept the risk, by starting the server with `--permitir-ejecutar`.

use crate::program::load;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

pub const MAX_SECONDS: u64 = 60;
/// What is kept of each stream.
const MAX_OUTPUT: usize = 64 * 1024;
const ISOLATED: &str = "--aislado";

/// Variables without secrets that programs need to start.
const KEPT_VARIABLES: &[&str] = &[
    "PATH", "HOME", "USERPROFILE", "SystemRoot", "SYSTEMROOT", "COMSPEC", "PATHEXT", "TEMP", "TMP",
    "TMPDIR", "LANG", "LC_ALL", "TZ",
];

/// What the person who started the server allows.
#[derive(Debug, Clone, Default)]
pub struct Permit {
    /// Run without isolation.
    pub open: bool,
    /// `--permitir=...` and `--memoria=...` as they were written, for the isolation.
    pub extra: Vec<String>,
}

pub struct Outcome {
    /// Nothing if it was stopped.
    pub code: Option<i32>,
    pub output: String,
    pub errors: String,
    pub is_cut: bool,
    pub seconds: f64,
}

/// Whether this `umbrix` knows how to isolate a program. Asked by trying it.
fn can_isolate(exe: &Path) -> bool {
    static ANSWER: OnceLock<bool> = OnceLock::new();
    *ANSWER.get_or_init(|| {
        let Ok(folder) = Folder::new() else {
            return false;
        };
        let file = folder.path.join("prueba.urx");
        if std::fs::write(&file, "decir 1 + 1").is_err() {
            return false;
        }
        let out = Command::new(exe)
            .args(["run", ISOLATED])
            .arg(&file)
            .env("UMBRIX_NO_UPDATE_CHECK", "1")
            .stdin(Stdio::null())
            .output();
        out.is_ok_and(|o| o.status.success() && o.stdout.starts_with(b"2"))
    })
}

/// A folder of its own that goes away with it.
pub struct Folder {
    pub path: PathBuf,
}

impl Folder {
    pub fn new() -> Result<Self, String> {
        let name = format!("umbrix_mcp_{}", umbrix_eval::native_crypto::uuid_v4()?);
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
        }
        Ok(Self { path })
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub struct Request {
    pub file: PathBuf,
    /// Where it runs.
    pub folder: PathBuf,
    pub args: Vec<String>,
    pub input: String,
    pub seconds: u64,
}

/// The only way in which a program of an assistant runs.
pub fn run(
    request: &Request,
    permit: &Permit,
    cancelled: &Arc<AtomicBool>,
) -> Result<Outcome, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = Command::new(&exe);
    command.arg("run");
    // The isolation goes first: it is taken before anything else is read.
    if permit.open {
        // The person already said yes.
    } else if can_isolate(&exe) {
        command.arg(ISOLATED).args(&permit.extra);
    } else {
        return Err(
            "Esta versión de Umbrix no puede aislar un programa, así que no se ejecuta. Quien inició el servidor puede permitirlo, sabiendo que el programa podrá tocar sus archivos: umbrix mcp --permitir-ejecutar"
                .into(),
        );
    }
    command
        .arg("--json")
        .arg(&request.file)
        .args(&request.args)
        .current_dir(&request.folder)
        .env_clear();
    for name in KEPT_VARIABLES {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command.env("UMBRIX_NO_UPDATE_CHECK", "1");
    // Its own group, so that whatever it starts also ends.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let started = Instant::now();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("No se pudo iniciar el programa: {}", e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let input = request.input.clone();
        // The program may never read it.
        thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
    }
    let too_much = Arc::new(AtomicBool::new(false));
    let output = child.stdout.take().map(|s| collect(s, &too_much));
    let errors = child.stderr.take().map(|s| collect(s, &too_much));
    let limit = Duration::from_secs(request.seconds.clamp(1, MAX_SECONDS));
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status.code().unwrap_or(1)),
            Ok(None) => {}
            Err(e) => return Err(e.to_string()),
        }
        let is_over = started.elapsed() > limit
            || cancelled.load(Ordering::Relaxed)
            || too_much.load(Ordering::Relaxed);
        if is_over {
            stop(&mut child);
            break None;
        }
        thread::sleep(Duration::from_millis(10));
    };
    let text = |stream: Option<thread::JoinHandle<Vec<u8>>>| {
        let bytes = stream.and_then(|s| s.join().ok()).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok(Outcome {
        code,
        output: text(output),
        errors: text(errors),
        is_cut: too_much.load(Ordering::Relaxed),
        seconds: started.elapsed().as_secs_f64(),
    })
}

/// Reads a stream up to the limit, and tells when there was more.
fn collect(mut stream: impl Read + Send + 'static, too_much: &Arc<AtomicBool>) -> thread::JoinHandle<Vec<u8>> {
    let too_much = Arc::clone(too_much);
    thread::spawn(move || {
        let mut out = Vec::new();
        let mut part = [0u8; 8192];
        while let Ok(n @ 1..) = stream.read(&mut part) {
            let room = MAX_OUTPUT - out.len();
            out.extend_from_slice(&part[..n.min(room)]);
            if n > room {
                too_much.store(true, Ordering::Relaxed);
                break;
            }
        }
        out
    })
}

/// Ends a program and everything it started.
fn stop(child: &mut Child) {
    let id = child.id().to_string();
    let mut killer = if cfg!(windows) {
        let mut c = Command::new("taskkill");
        c.args(["/T", "/F", "/PID", &id]);
        c
    } else {
        let mut c = Command::new("kill");
        c.args(["-KILL", "--", &format!("-{}", id)]);
        c
    };
    let _ = killer.stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = child.kill();
    let _ = child.wait();
}

/// Whether every file that a program loads is a program inside a folder or comes with Umbrix,
/// so an error cannot show pieces of other files, like the ones with keys.
pub fn stays_inside(name: &str, text: &str, base: &Path, root: &Path) -> bool {
    // The modules that the person added to the library are fine too.
    let library = umbrix_eval::modules::home_dir()
        .and_then(|h| h.join(".umbrix/std").canonicalize().ok());
    let inside = |file: &str| {
        let is_known = |p: &Path| {
            p.starts_with(root) || library.as_ref().is_some_and(|l| p.starts_with(l))
        };
        let is_program = file.ends_with(".urx");
        file.starts_with('<')
            || (is_program && Path::new(file).canonicalize().is_ok_and(|p| is_known(&p)))
    };
    let check = |sources: &umbrix_eval::modules::Sources| {
        (1..).map_while(|i| sources.get(i)).all(|(file, _)| inside(file))
    };
    match load(name, text, base, false) {
        Ok(project) => check(&project.sources),
        Err(e) => check(&e.sources),
    }
}
