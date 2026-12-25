//! `umbrix dap`: starts a program for an editor and passes the messages between both.
//!
//! The program runs on its own, in a terminal of the editor if there is one, so it can also
//! ask things to the person. It then connects here.

use super::LINK;
use crate::lsp::json::{self, int, list, object, set, text, Json};
use crate::lsp::transport;
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, StdinLock};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use umbrix_eval::{native_crypto, Value};

/// How long a program may take to start.
const PATIENCE: Duration = Duration::from_secs(30);

/// The answer to a request, or the message that says why it has none.
pub(super) fn answer(request: &Value, result: Result<Value, String>) -> Value {
    let out = object([
        ("type", text("response")),
        ("request_seq", request.at("seq")),
        ("command", request.at("command")),
        ("success", Value::Bool(result.is_ok())),
    ]);
    match result {
        Ok(body) => set(&out, "body", body),
        Err(why) => {
            set(&out, "message", text(&why));
            let shown = object([
                ("id", int(1)),
                ("format", text(&why)),
                ("showUser", Value::Bool(true)),
            ]);
            set(&out, "body", object([("error", shown)]));
        }
    }
    out
}

fn send(message: &Value) -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    set(message, "seq", int(number));
    let _ = transport::write(&mut io::stdout().lock(), &json::write(message));
    number
}

fn event(name: &str, body: Value) {
    send(&object([
        ("type", text("event")),
        ("event", text(name)),
        ("body", body),
    ]));
}

struct Editor {
    input: BufReader<StdinLock<'static>>,
    /// Messages that arrived while waiting for another one.
    early: VecDeque<Value>,
    has_terminal: bool,
}

impl Editor {
    fn next(&mut self) -> Option<Value> {
        if let Some(message) = self.early.pop_front() {
            return Some(message);
        }
        loop {
            let raw = transport::read(&mut self.input).ok()??;
            if let Some(message) = json::parse(&raw) {
                return Some(message);
            }
        }
    }

    /// The answer of the editor to a request of ours.
    fn answer_to(&mut self, number: usize) -> Option<Value> {
        let mut others = std::mem::take(&mut self.early);
        let answer = loop {
            let message = self.next()?;
            if message.at("request_seq").as_index() == Some(number) {
                break message;
            }
            others.push_back(message);
        };
        self.early = others;
        Some(answer)
    }
}

/// Attends an editor until it closes. Returns the exit code.
pub fn run() -> i32 {
    let mut editor = Editor {
        input: BufReader::new(io::stdin().lock()),
        early: VecDeque::new(),
        has_terminal: false,
    };
    while let Some(request) = editor.next() {
        let result = match request.text_at("command").as_deref() {
            Some("initialize") => {
                let can = request.path("arguments.supportsRunInTerminalRequest");
                editor.has_terminal = can.is_true();
                Ok(object(
                    [
                        "supportsConfigurationDoneRequest",
                        "supportsConditionalBreakpoints",
                        "supportsLogPoints",
                        "supportsEvaluateForHovers",
                        "supportsTerminateRequest",
                    ]
                    .map(|name| (name, Value::Bool(true))),
                ))
            }
            Some("launch") => match launch(&mut editor, &request.at("arguments")) {
                Ok(program) => {
                    pass_on(editor, program, &request);
                    return 0;
                }
                Err(why) => Err(why),
            },
            Some("disconnect" | "terminate") => {
                send(&answer(&request, Ok(Value::Void)));
                return 0;
            }
            Some(other) => Err(format!("Antes de '{}' hay que abrir un programa", other)),
            None => continue,
        };
        send(&answer(&request, result));
    }
    0
}

/// Starts the program and waits for it to connect.
fn launch(editor: &mut Editor, options: &Value) -> Result<TcpStream, String> {
    let program = options.text_at("program").filter(|p| !p.is_empty());
    let program = program.ok_or("Falta 'program': la ruta del archivo .urx")?;
    if !Path::new(&program).is_file() {
        return Err(format!("No existe el archivo '{}'", program));
    }
    let folder = match options.text_at("cwd").filter(|c| !c.is_empty()) {
        Some(folder) => folder,
        None => Path::new(&program).parent().unwrap_or(Path::new("")).to_string_lossy().into(),
    };
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = vec![own.to_string_lossy().into_owned(), "depurar".into(), program];
    command.extend(options.at("args").items().iter().map(|a| a.to_string()));

    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let word = native_crypto::uuid_v4()?;
    let link = format!("{}:{}", port, word);
    let in_terminal = options.text_at("console").as_deref() != Some("interna");
    if editor.has_terminal && in_terminal {
        let number = send(&object([
            ("type", text("request")),
            ("command", text("runInTerminal")),
            (
                "arguments",
                object([
                    ("kind", text("integrated")),
                    ("title", text("Umbrix")),
                    ("cwd", text(folder)),
                    ("args", list(command.iter().map(text))),
                    ("env", object([(LINK, text(&link))])),
                ]),
            ),
        ]));
        let answer = editor.answer_to(number).ok_or("El editor se cerró")?;
        if !answer.at("success").is_true() {
            return Err("El editor no pudo abrir una terminal para el programa".into());
        }
    } else {
        let mut child = Command::new(&command[0])
            .args(&command[1..])
            .current_dir(Some(folder.as_str()).filter(|f| !f.is_empty()).unwrap_or("."))
            .env(LINK, &link)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("No se pudo iniciar el programa: {}", e))?;
        show_output("stdout", child.stdout.take());
        show_output("stderr", child.stderr.take());
        thread::spawn(move || child.wait());
    }
    accept(&listener, &word)
}

/// The connection of the program: whoever knows the word.
fn accept(listener: &TcpListener, word: &str) -> Result<TcpStream, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let started = Instant::now();
    while started.elapsed() < PATIENCE {
        let Ok((stream, _)) = listener.accept() else {
            thread::sleep(Duration::from_millis(5));
            continue;
        };
        let knows = || {
            stream.set_nonblocking(false).ok()?;
            stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
            // One byte at a time: what comes after belongs to the conversation.
            let mut first = BufReader::with_capacity(1, &stream);
            let said = json::parse(&transport::read(&mut first).ok()??)?;
            stream.set_read_timeout(None).ok()?;
            (said.as_text()? == word).then_some(())
        };
        if knows().is_some() {
            return Ok(stream);
        }
    }
    Err("El programa no arrancó. Mira la terminal.".into())
}

/// What the program prints, when it has no terminal.
fn show_output(category: &'static str, output: Option<impl Read + Send + 'static>) {
    let Some(output) = output else {
        return;
    };
    thread::spawn(move || {
        let mut output = BufReader::new(output);
        let mut line = Vec::new();
        while matches!(output.read_until(b'\n', &mut line), Ok(n) if n > 0) {
            let shown = String::from_utf8_lossy(&line);
            event("output", object([("category", text(category)), ("output", text(shown))]));
            line.clear();
        }
    });
}

/// Passes the messages from one side to the other until the program ends.
fn pass_on(mut editor: Editor, program: TcpStream, launch: &Value) {
    let Ok(mut to_program) = program.try_clone() else {
        return;
    };
    let _ = transport::write(&mut to_program, &json::write(launch));
    // The messages have values that stay in their thread, so this one keeps the editor.
    let from_program = thread::spawn(move || {
        let mut input = BufReader::new(program);
        while let Ok(Some(raw)) = transport::read(&mut input) {
            let _ = transport::write(&mut io::stdout().lock(), &raw);
        }
        // What it printed last may still be on its way.
        thread::sleep(Duration::from_millis(50));
        event("terminated", Value::Void);
        std::process::exit(0);
    });
    while let Some(message) = editor.next() {
        if transport::write(&mut to_program, &json::write(&message)).is_err() {
            break;
        }
    }
    // Without an editor, the program sees the end of the conversation and also ends.
    let _ = to_program.shutdown(std::net::Shutdown::Write);
    let _ = from_program.join();
}
