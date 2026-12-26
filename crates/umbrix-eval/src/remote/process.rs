//! The process of another language and the channel to talk with it.
//!
//! Umbrix writes `length + JSON` to its standard input. The answers come in its standard
//! output, each piece after a mark that only the two of them know: whatever a library writes
//! there by itself has no mark, so it is shown and never taken for a message.

use super::wire::write_text;
use crate::modules;
use crate::native_crypto;
use crate::permissions;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const PYTHON_BOOT: &str = include_str!("boot.py");
const PYTHON_HOST: &str = include_str!("host.py");
const JS_BOOT: &str = include_str!("boot.js");
const JS_HOST: &str = include_str!("host.js");

/// Largest message accepted from the other side.
const MAX_MESSAGE: usize = 1 << 30;
/// Time that a library has to finish what it has pending when the program ends.
const GOODBYE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Python,
    Js,
}

impl Lang {
    pub fn named(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "python" | "py" => Some(Self::Python),
            "js" | "javascript" | "node" => Some(Self::Js),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Python => "Python",
            Self::Js => "JavaScript",
        }
    }

    /// Name for `umbrix add` and for the tables of umbrix.toml.
    pub fn source(self) -> &'static str {
        match self {
            Self::Python => "python",
            Self::Js => "node",
        }
    }

    /// The program to use, or the ones to look for.
    pub(crate) fn programs(self) -> Vec<String> {
        let (variable, usual): (_, &[&str]) = match self {
            Self::Python => ("UMBRIX_PYTHON", &["python", "python3", "py"]),
            Self::Js => ("UMBRIX_NODE", &["node"]),
        };
        match std::env::var(variable) {
            Ok(own) if !own.is_empty() => vec![own],
            _ => usual.iter().map(|p| p.to_string()).collect(),
        }
    }

    fn missing(self) -> String {
        let (command, site) = match self {
            Self::Python if cfg!(windows) => ("winget install Python.Python.3.13", "https://www.python.org/downloads/"),
            Self::Python if cfg!(target_os = "macos") => ("brew install python", "https://www.python.org/downloads/"),
            Self::Python => ("sudo apt install python3 python3-pip", "https://www.python.org/downloads/"),
            Self::Js if cfg!(windows) => ("winget install OpenJS.NodeJS.LTS", "https://nodejs.org/"),
            Self::Js if cfg!(target_os = "macos") => ("brew install node", "https://nodejs.org/"),
            Self::Js => ("sudo apt install nodejs npm", "https://nodejs.org/"),
        };
        let name = match self {
            Self::Python => "Python 3",
            Self::Js => "Node.js",
        };
        format!(
            "No se encontró {} en este equipo. Instálalo con '{}' o desde {}, y abre otra vez la terminal",
            name, command, site
        )
    }
}

/// The program of a language that works in this computer.
pub fn library_program(lang: Lang) -> Result<String, String> {
    let check: &[&str] = match lang {
        Lang::Python => &["-c", "import sys; sys.exit(sys.version_info[0] < 3)"],
        Lang::Js => &["--version"],
    };
    lang.programs()
        .into_iter()
        .find(|program| {
            Command::new(program)
                .args(check)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        })
        .ok_or_else(|| lang.missing())
}

/// How a process ended, for people.
fn ending(status: ExitStatus) -> String {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return format!("señal {}", signal);
    }
    format!("código {}", status.code().unwrap_or(-1))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What arrives from the other side.
pub enum Heard {
    Message(Vec<u8>),
    /// Written by a library without going through its own `print`.
    Noise(Vec<u8>),
    /// The process ended.
    End,
}

struct Reader {
    from: ChildStdout,
    mark: Vec<u8>,
    buffer: Vec<u8>,
    /// Pieces of a message that is still coming.
    pieces: Vec<u8>,
}

impl Reader {
    fn more(&mut self) -> io::Result<bool> {
        let start = self.buffer.len();
        self.buffer.resize(start + 64 * 1024, 0);
        let read = self.from.read(&mut self.buffer[start..]);
        self.buffer.truncate(start + *read.as_ref().unwrap_or(&0));
        Ok(read? > 0)
    }

    fn take(&mut self, count: usize) -> Vec<u8> {
        let rest = self.buffer.split_off(count);
        std::mem::replace(&mut self.buffer, rest)
    }

    fn next(&mut self) -> Heard {
        loop {
            let at = self.buffer.windows(self.mark.len()).position(|w| w == self.mark);
            match at {
                Some(0) => match self.piece() {
                    Some(true) => return Heard::Message(std::mem::take(&mut self.pieces)),
                    Some(false) => continue,
                    None => return Heard::End,
                },
                Some(at) => return Heard::Noise(self.take(at)),
                // The end may be the beginning of a mark.
                None if self.buffer.len() >= self.mark.len() => {
                    let count = self.buffer.len() - self.mark.len() + 1;
                    let maybe = self.buffer[count..].iter().position(|b| *b == self.mark[0]);
                    let count = maybe.map_or(self.buffer.len(), |i| count + i);
                    return Heard::Noise(self.take(count));
                }
                None => {}
            }
            if !matches!(self.more(), Ok(true)) {
                return match self.buffer.len() {
                    0 => Heard::End,
                    all => Heard::Noise(self.take(all)),
                };
            }
        }
    }

    /// Reads the piece at the start of the buffer. Tells whether the message is complete.
    fn piece(&mut self) -> Option<bool> {
        let head = self.mark.len() + 9;
        while self.buffer.len() < head {
            if !self.more().ok()? {
                return None;
            }
        }
        let is_last = self.buffer[self.mark.len()] == b'.';
        let digits = std::str::from_utf8(&self.buffer[self.mark.len() + 1..head]).ok()?;
        let len = usize::from_str_radix(digits, 16).ok()?;
        if self.pieces.len() + len > MAX_MESSAGE {
            return None;
        }
        let have = self.buffer.len().min(head + len);
        self.pieces.extend_from_slice(&self.buffer[head..have]);
        self.take(have);
        let missing = head + len - have;
        if missing > 0 {
            let start = self.pieces.len();
            self.pieces.resize(start + missing, 0);
            self.from.read_exact(&mut self.pieces[start..]).ok()?;
        }
        Some(is_last)
    }
}

struct Pipe {
    to: ChildStdin,
    reader: Reader,
    child: Child,
}

#[derive(Default)]
struct Turns {
    /// Calls that have not been answered yet, each inside an action called by the previous.
    calls: Vec<u64>,
    /// Someone is talking right now.
    busy: bool,
    last: u64,
}

pub struct Connection {
    pub lang: Lang,
    /// Program that is running, to say how to install things in it.
    pub program: String,
    pipe: Mutex<Option<Pipe>>,
    turns: Mutex<Turns>,
    changed: Condvar,
    /// Objects of the other side that nobody here uses any more.
    dropped: Mutex<Vec<u64>>,
}

impl Connection {
    fn start(lang: Lang, base_dir: &Path) -> Result<Arc<Self>, String> {
        let mut problem = lang.missing();
        for program in lang.programs() {
            let boot = match lang {
                Lang::Python => ["-c", PYTHON_BOOT],
                Lang::Js => ["-e", JS_BOOT],
            };
            let mut command = Command::new(&program);
            permissions::clean_env(&mut command);
            let child = command
                .args(boot)
                .env("PYTHONIOENCODING", "utf-8")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn();
            let mut child = match child {
                Ok(child) => child,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => {
                    problem = format!("No se pudo iniciar '{}': {}", program, e);
                    continue;
                }
            };
            let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
                continue;
            };
            let mark = format!("\u{1e}{}", native_crypto::uuid_v4()?);
            let reader = Reader {
                from,
                mark: mark.clone().into_bytes(),
                buffer: Vec::new(),
                pieces: Vec::new(),
            };
            let mut pipe = Pipe { to, reader, child };
            if pipe.greet(lang, &mark, base_dir) {
                return Ok(Arc::new(Self {
                    lang,
                    program,
                    pipe: Mutex::new(Some(pipe)),
                    turns: Mutex::default(),
                    changed: Condvar::new(),
                    dropped: Mutex::default(),
                }));
            }
            let _ = pipe.child.kill();
            let _ = pipe.child.wait();
            problem = format!("'{}' no respondió como {}. {}", program, lang.title(), lang.missing());
        }
        Err(problem)
    }

    /// Waits until nobody else is talking and starts a call.
    pub fn enter(self: &Arc<Self>) -> Call {
        let mut turns = lock(&self.turns);
        while turns.busy {
            turns = self.changed.wait(turns).unwrap_or_else(PoisonError::into_inner);
        }
        turns.busy = true;
        turns.last += 1;
        let number = turns.last;
        turns.calls.push(number);
        Call {
            connection: Arc::clone(self),
            number,
        }
    }

    /// Whether a library is in the middle of something, waiting for an action.
    fn is_in_use(&self) -> bool {
        !lock(&self.turns).calls.is_empty()
    }

    pub fn forget(&self, object: u64) {
        lock(&self.dropped).push(object);
    }

    /// The objects to release, as they go at the start of every message.
    fn released(&self) -> String {
        let released = std::mem::take(&mut *lock(&self.dropped));
        let released: Vec<String> = released.iter().map(u64::to_string).collect();
        released.join(",")
    }

    pub fn is_alive(&self) -> bool {
        lock(&self.pipe).is_some()
    }

    /// Ends the process and gives what it still had to say to `show`.
    fn finish(&self, mut show: impl FnMut(Heard)) {
        let Some(Pipe { mut to, mut reader, mut child }) = lock(&self.pipe).take() else {
            return;
        };
        let _ = to.write_all(&framed("[[],\"end\"]"));
        drop(to);
        let (sender, heard) = mpsc::channel();
        // Read apart: a library that never ends must not keep the program waiting.
        thread::spawn(move || loop {
            let next = reader.next();
            let is_end = match &next {
                Heard::Message(m) => m.starts_with(b"[\"bye\""),
                Heard::Noise(_) => false,
                Heard::End => true,
            };
            if is_end || sender.send(next).is_err() {
                break;
            }
        });
        let until = Instant::now() + GOODBYE;
        while let Ok(next) = heard.recv_timeout(until.saturating_duration_since(Instant::now())) {
            show(next);
        }
        for _ in 0..200 {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.finish(|_| {});
    }
}

fn framed(message: &str) -> Vec<u8> {
    let mut out = format!("{:08x}", message.len()).into_bytes();
    out.extend_from_slice(message.as_bytes());
    out
}

impl Pipe {
    /// Sends the code of the other side, and waits for it to be ready.
    fn greet(&mut self, lang: Lang, mark: &str, base_dir: &Path) -> bool {
        // Not `canonicalize`: on Windows it gives paths that Node does not understand.
        let base = std::env::current_dir().unwrap_or_default().join(base_dir);
        let folder = match lang {
            Lang::Python => modules::PYTHON_DIR,
            Lang::Js => modules::NODE_DIR,
        };
        let mut config = String::from("{\"mark\":");
        write_text(mark, &mut config);
        config.push_str(",\"base\":");
        write_text(&base.to_string_lossy(), &mut config);
        config.push_str(",\"folders\":[");
        for (i, found) in modules::foreign_folders(base_dir, folder).iter().enumerate() {
            if i > 0 {
                config.push(',');
            }
            write_text(&found.to_string_lossy(), &mut config);
        }
        config.push_str("]}");
        let host = match lang {
            Lang::Python => PYTHON_HOST,
            Lang::Js => JS_HOST,
        };
        let mut hello = framed(host);
        hello.extend(framed(&config));
        if self.to.write_all(&hello).is_err() {
            return false;
        }
        loop {
            match self.reader.next() {
                Heard::Message(m) => return m.starts_with(b"[\"ready\""),
                Heard::Noise(_) => {}
                Heard::End => return false,
            }
        }
    }
}

/// The turn to talk with a process, until it is dropped.
pub struct Call {
    pub connection: Arc<Connection>,
    number: u64,
}

impl Call {
    /// Sends `[released, op, args...]`. The arguments already are JSON.
    pub fn send(&self, op: &str, args: &str) -> Result<(), String> {
        let connection = &self.connection;
        let mut pipe = lock(&connection.pipe);
        let Some(open) = pipe.as_mut() else {
            return Err(self.gone());
        };
        let comma = if args.is_empty() { "" } else { "," };
        let message = format!("[[{}],\"{}\"{}{}]", connection.released(), op, comma, args);
        // If it cannot be written, what it said before ending is still to be read.
        let _ = open.to.write_all(&framed(&message));
        Ok(())
    }

    pub fn receive(&self) -> Result<Heard, String> {
        let mut pipe = lock(&self.connection.pipe);
        let Some(open) = pipe.as_mut() else {
            return Err(self.gone());
        };
        match open.reader.next() {
            Heard::End => {
                let mut closed = pipe.take().expect("just used");
                drop(closed.to);
                let _ = closed.child.kill();
                let how = match closed.child.wait() {
                    Ok(status) => format!(" ({})", ending(status)),
                    Err(_) => String::new(),
                };
                Err(format!(
                    "{} se cerró de repente en medio de una llamada{}",
                    self.connection.lang.title(),
                    how
                ))
            }
            heard => Ok(heard),
        }
    }

    fn gone(&self) -> String {
        format!(
            "Este objeto ya no existe: el proceso de {} terminó",
            self.connection.lang.title()
        )
    }

    /// Lets others talk while an action called by a library runs.
    pub fn pause(&self) {
        lock(&self.connection.turns).busy = false;
        self.connection.changed.notify_all();
    }

    pub fn resume(&self) {
        let connection = &self.connection;
        let mut turns = lock(&connection.turns);
        // The other side answers the last call first.
        while turns.busy || turns.calls.last() != Some(&self.number) {
            turns = connection.changed.wait(turns).unwrap_or_else(PoisonError::into_inner);
        }
        turns.busy = true;
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let mut turns = lock(&self.connection.turns);
        turns.calls.retain(|n| *n != self.number);
        turns.busy = false;
        self.connection.changed.notify_all();
    }
}

/// The processes that a program has open, one for each language.
#[derive(Default)]
pub struct Bridges {
    open: Mutex<Vec<Arc<Connection>>>,
    used: AtomicBool,
}

impl Bridges {
    /// Whether some library was ever imported. Most programs never do.
    #[inline]
    pub fn used(&self) -> bool {
        self.used.load(Ordering::Relaxed)
    }

    pub fn get(&self, lang: Lang, base_dir: &Path) -> Result<Arc<Connection>, String> {
        let mut open = lock(&self.open);
        open.retain(|c| c.is_alive());
        if let Some(found) = open.iter().find(|c| c.lang == lang) {
            return Ok(Arc::clone(found));
        }
        let connection = Connection::start(lang, base_dir)?;
        open.push(Arc::clone(&connection));
        self.used.store(true, Ordering::Relaxed);
        Ok(connection)
    }

    /// Ends the processes, or only the one of a language.
    pub fn close(&self, lang: Option<Lang>, mut show: impl FnMut(Heard)) -> Result<(), String> {
        let ending: Vec<_> = {
            let mut open = lock(&self.open);
            let (ending, others) = std::mem::take(&mut *open)
                .into_iter()
                .partition(|c| lang.is_none_or(|l| l == c.lang));
            *open = others;
            ending
        };
        for connection in ending {
            if connection.is_in_use() {
                let lang = connection.lang.title();
                lock(&self.open).push(connection);
                return Err(format!("No se puede cerrar {} en medio de una llamada", lang));
            }
            connection.finish(&mut show);
        }
        Ok(())
    }
}
