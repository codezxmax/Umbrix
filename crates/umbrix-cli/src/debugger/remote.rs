//! The program under an editor: it answers the requests that `umbrix dap` passes on.
//!
//! The program itself attends to what needs to look at it, and only while it is stopped. A
//! second thread attends to the rest, so an editor can always change a breakpoint, or end a
//! program that is waiting for someone.

use super::{evaluate, is_data, running, Lines, Mode, Place, Walk};
use crate::lsp::json::{self, int, list, object, set, text, Json};
use crate::lsp::transport;
use crate::program::{self, load_and_check};
use std::collections::BTreeMap;
use std::io::BufReader;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use umbrix_ast::Span;
use umbrix_eval::modules::Project;
use umbrix_eval::{Interpreter, Value};

/// Characters shown of a value before opening it.
const MAX_PREVIEW: usize = 200;
/// Elements shown of a list, a map or a shape.
const MAX_CHILDREN: usize = 1000;
/// Parallel tasks are not followed, so there is only one.
const THREAD: usize = 1;

/// The conversation with the editor.
struct Editor {
    stream: Mutex<TcpStream>,
    next: AtomicUsize,
}

impl Editor {
    fn send(&self, message: &Value) {
        // The adapter also speaks to the editor, with smaller numbers.
        let number = 1000 + self.next.fetch_add(1, Ordering::Relaxed);
        set(message, "seq", int(number));
        let mut stream = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = transport::write(&mut *stream, &json::write(message));
    }

    fn event(&self, name: &str, body: Value) {
        self.send(&object([
            ("type", text("event")),
            ("event", text(name)),
            ("body", body),
        ]));
    }

    fn answer(&self, request: &Value, result: Result<Value, String>) {
        self.send(&super::adapter::answer(request, result));
    }
}

/// A line where the program stops, or where it says something and goes on.
#[derive(Clone)]
struct Point {
    condition: Option<String>,
    message: Option<String>,
}

/// What both threads need.
struct Shared {
    editor: Editor,
    lines: Lines,
    /// The files where the program can stop.
    files: Vec<(u32, PathBuf)>,
    points: Mutex<BTreeMap<Place, Point>>,
    pause: AtomicBool,
    stopped: AtomicBool,
}

impl Shared {
    fn points(&self) -> MutexGuard<'_, BTreeMap<Place, Point>> {
        self.points.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the breakpoints of a file.
    fn set_points(&self, arguments: &Value) -> Value {
        let path = arguments.path("source.path").as_text().unwrap_or_default();
        let real = Path::new(&path).canonicalize().unwrap_or_default();
        let file = self.files.iter().find(|(_, p)| *p == real).map(|(f, _)| *f);
        let mut points = self.points();
        points.retain(|(f, _), _| Some(*f) != file);
        let wanted = arguments.at("breakpoints").items();
        let placed = wanted.iter().map(|wanted| {
            let line = wanted.at("line").as_index().unwrap_or_default();
            let given = |name| wanted.text_at(name).filter(|t| !t.trim().is_empty());
            let refused = |why: &str| {
                object([
                    ("verified", Value::Bool(false)),
                    ("line", int(line)),
                    ("message", text(why)),
                ])
            };
            let Some(file) = file else {
                return refused("Este programa no usa el archivo");
            };
            let Some(line) = self.lines.from(file, line) else {
                return refused("Desde esta línea no hay nada que ejecutar");
            };
            let point = Point {
                condition: given("condition"),
                message: given("logMessage"),
            };
            points.insert((file, line), point);
            object([("verified", Value::Bool(true)), ("line", int(line))])
        });
        let placed = list(placed.collect::<Vec<_>>());
        object([("breakpoints", placed)])
    }
}

/// Runs a program for the adapter that waits at `link`. Returns the exit code.
pub fn run(path: &str, link: &str) -> i32 {
    let connected = link.split_once(':').and_then(|(port, word)| {
        let mut stream = TcpStream::connect(("127.0.0.1", port.parse().ok()?)).ok()?;
        transport::write(&mut stream, &json::write(&text(word))).ok()?;
        Some(stream)
    });
    let Some((stream, copy)) = connected.and_then(|s| Some((s.try_clone().ok()?, s))) else {
        eprintln!("No se pudo hablar con el editor que quería depurar el programa");
        return 1;
    };
    let editor = Editor {
        stream: Mutex::new(stream),
        next: AtomicUsize::new(0),
    };
    let mut input = BufReader::new(copy);
    let Some(launch) = next(&mut input) else {
        return 1;
    };
    let project = match load_and_check(path, false) {
        Ok(project) => Rc::new(project),
        Err(code) => {
            let why = "El programa tiene errores. Están en la terminal.";
            editor.answer(&launch, Err(why.into()));
            return code;
        }
    };
    let lines = Lines::of(&project);
    let real = |f| Some((f, Path::new(project.sources.get(f)?.0).canonicalize().ok()?));
    let shared = Arc::new(Shared {
        files: lines.files().filter_map(real).collect(),
        lines,
        editor,
        points: Mutex::default(),
        pause: AtomicBool::new(false),
        stopped: AtomicBool::new(false),
    });
    let (sender, requests) = mpsc::channel();
    let (ready, start) = mpsc::channel();
    let other = Arc::clone(&shared);
    thread::spawn(move || {
        while let Some(request) = next(&mut input) {
            attend_any_time(&other, request, &sender, &ready);
        }
        // Without an editor there is nobody to tell it to go on.
        std::process::exit(0);
    });
    shared.editor.event("initialized", Value::Void);
    let _ = start.recv();
    shared.editor.answer(&launch, Ok(Value::Void));

    let entry = launch.path("arguments.stopOnEntry").is_true();
    let folder = std::path::absolute(path).ok().and_then(|p| Some(p.parent()?.to_path_buf()));
    let mut session = Session {
        project: Rc::clone(&project),
        folder: folder.and_then(|f| Some((f.canonicalize().ok()?, f))),
        shared: Arc::clone(&shared),
        walk: Walk::new(if entry { Mode::Into } else { Mode::Free }),
        why: if entry { "entry" } else { "step" },
        requests,
        opened: Vec::new(),
    };
    let code = program::run(path, &project, |interp| {
        interp.start_debug(Box::new(move |interp, at| session.before(interp, at)));
    });
    let code_given = object([("exitCode", Value::Int(code.into()))]);
    shared.editor.event("exited", code_given);
    code
}

/// A message, as another thread can receive it.
type Raw = String;

fn next(input: &mut BufReader<TcpStream>) -> Option<Value> {
    loop {
        let raw = transport::read(input).ok()??;
        if let Some(message) = json::parse(&raw) {
            return Some(message);
        }
    }
}

/// Attends to what does not need the program, and leaves the rest for it.
fn attend_any_time(
    shared: &Shared,
    request: Value,
    program: &mpsc::Sender<Raw>,
    ready: &mpsc::Sender<()>,
) {
    let command = request.text_at("command").unwrap_or_default();
    let arguments = request.at("arguments");
    let answer = match command.as_str() {
        "setBreakpoints" => Ok(shared.set_points(&arguments)),
        "setExceptionBreakpoints" => Ok(Value::Void),
        "threads" => Ok(object([(
            "threads",
            list([object([("id", int(THREAD)), ("name", text("programa"))])]),
        )])),
        "pause" => {
            shared.pause.store(true, Ordering::Relaxed);
            Ok(Value::Void)
        }
        "configurationDone" => {
            // The answer goes first: a short program ends, and this with it, before sending it.
            shared.editor.answer(&request, Ok(Value::Void));
            let _ = ready.send(());
            return;
        }
        "disconnect" | "terminate" => {
            shared.editor.answer(&request, Ok(Value::Void));
            std::process::exit(0);
        }
        _ if shared.stopped.load(Ordering::Acquire) => {
            let _ = program.send(json::write(&request));
            return;
        }
        _ => Err("El programa se está ejecutando: antes hay que pausarlo".to_string()),
    };
    shared.editor.answer(&request, answer);
}

struct Session {
    project: Rc<Project>,
    /// The folder of the program: its real path, and as the editor calls it.
    folder: Option<(PathBuf, PathBuf)>,
    shared: Arc<Shared>,
    walk: Walk,
    /// Reason of the next stop that is not a breakpoint.
    why: &'static str,
    requests: mpsc::Receiver<Raw>,
    /// Values that the editor can open while the program is stopped, by their number less one.
    opened: Vec<Children>,
}

enum Children {
    Of(Value),
    Variables(Vec<(String, Value)>),
}

impl Session {
    /// Called before each statement: decides whether the program stops there.
    fn before(&mut self, interp: &mut Interpreter, at: Span) {
        let depth = interp.running().len();
        let Some(steps) = self.walk.arrive(&self.shared.lines, at, depth) else {
            return;
        };
        let why = if self.reaches_point(interp, at) {
            "breakpoint"
        } else if self.shared.pause.swap(false, Ordering::Relaxed) {
            "pause"
        } else if steps {
            self.why
        } else {
            return;
        };
        self.why = "step";
        self.shared.stopped.store(true, Ordering::Release);
        self.shared.editor.event(
            "stopped",
            object([
                ("reason", text(why)),
                ("threadId", int(THREAD)),
                ("allThreadsStopped", Value::Bool(true)),
            ]),
        );
        self.attend(interp, at, depth);
        self.opened.clear();
    }

    /// Whether a breakpoint stops the program here. Some only say something.
    fn reaches_point(&mut self, interp: &mut Interpreter, at: Span) -> bool {
        let point = self.shared.points().get(&(at.file, at.line)).cloned();
        let Some(point) = point else {
            return false;
        };
        if let Some(condition) = &point.condition {
            match evaluate(interp, &self.project, at, condition) {
                Ok(Value::Bool(false) | Value::Void) => return false,
                Ok(_) => {}
                Err(why) => {
                    let why = format!("La condición '{}' falló: {}", condition, why);
                    self.say(&why, at);
                    return true;
                }
            }
        }
        let Some(message) = &point.message else {
            return true;
        };
        let said = evaluate(interp, &self.project, at, &as_template(message));
        let said = said.map_or_else(|why| why, |v| interp.show_value(&v));
        self.say(&said, at);
        false
    }

    /// Writes a line in the debug console of the editor.
    fn say(&self, message: &str, at: Span) {
        let body = object([
            ("category", text("console")),
            ("output", text(format!("{}\n", message))),
            ("source", self.source(at.file)),
            ("line", int(at.line)),
        ]);
        self.shared.editor.event("output", body);
    }

    /// Answers requests until one of them lets the program go on.
    fn attend(&mut self, interp: &mut Interpreter, at: Span, depth: usize) {
        while let Ok(raw) = self.requests.recv() {
            let Some(request) = json::parse(&raw) else {
                continue;
            };
            let command = request.text_at("command").unwrap_or_default();
            let arguments = request.at("arguments");
            let mode = match command.as_str() {
                "continue" => Mode::Free,
                "next" => Mode::Over(depth),
                "stepIn" => Mode::Into,
                "stepOut" => Mode::out(depth),
                _ => {
                    let answer = self.look(interp, at, &command, &arguments);
                    self.shared.editor.answer(&request, answer);
                    continue;
                }
            };
            self.walk.mode = mode;
            self.shared.stopped.store(false, Ordering::Release);
            self.shared.editor.answer(&request, Ok(Value::Void));
            return;
        }
    }

    fn look(
        &mut self,
        interp: &mut Interpreter,
        at: Span,
        command: &str,
        arguments: &Value,
    ) -> Result<Value, String> {
        Ok(match command {
            "stackTrace" => {
                let frames = running(interp, at);
                let total = int(frames.len());
                let from = arguments.at("startFrame").as_index().unwrap_or(0);
                let most = arguments.at("levels").as_index().filter(|n| *n > 0);
                let frames = frames.into_iter().enumerate();
                let shown = frames.skip(from).take(most.unwrap_or(usize::MAX));
                let shown = shown.map(|(i, (name, place))| {
                    object([
                        ("id", int(i)),
                        ("name", text(name)),
                        ("source", self.source(place.file)),
                        ("line", int(place.line)),
                        ("column", int(place.col)),
                    ])
                });
                object([("stackFrames", list(shown)), ("totalFrames", total)])
            }
            "scopes" => {
                let mut scopes = Vec::new();
                // Only the variables of the action that is running are at hand.
                if arguments.at("frameId").as_index() == Some(0) {
                    let locals = interp.local_variables(at).into_iter().filter(is_data);
                    scopes.push(("De esta acción", locals.collect::<Vec<_>>()));
                }
                let globals = interp.global_variables().into_iter().filter(is_data);
                scopes.push(("Del programa", globals.collect()));
                scopes.retain(|(_, variables)| !variables.is_empty());
                object([(
                    "scopes",
                    list(scopes.into_iter().map(|(name, variables)| {
                        object([
                            ("name", text(name)),
                            ("variablesReference", self.open(Children::Variables(variables))),
                            ("expensive", Value::Bool(false)),
                        ])
                    })),
                )])
            }
            "variables" => {
                let number = arguments.at("variablesReference").as_index().unwrap_or(0);
                let children = match number.checked_sub(1).and_then(|i| self.opened.get(i)) {
                    Some(Children::Variables(v)) => v.clone(),
                    Some(Children::Of(value)) => children(value),
                    None => Vec::new(),
                };
                let shown = children.into_iter().take(MAX_CHILDREN).map(|(name, value)| {
                    let out = self.shown(interp, "value", &value);
                    set(&out, "name", text(name));
                    out
                });
                object([("variables", list(shown.collect::<Vec<_>>()))])
            }
            "evaluate" => {
                let code = arguments.text_at("expression").unwrap_or_default();
                let value = evaluate(interp, &self.project, at, &code)?;
                self.shown(interp, "result", &value)
            }
            "source" => {
                let number = arguments.at("sourceReference").as_index().unwrap_or(0);
                let file = number.checked_sub(1).and_then(|f| u32::try_from(f).ok());
                let source = file.and_then(|f| self.project.sources.get(f));
                let (_, code) = source.ok_or("No existe ese archivo")?;
                object([("content", text(code))])
            }
            other => return Err(format!("Umbrix no conoce la orden '{}'", other)),
        })
    }

    fn open(&mut self, children: Children) -> Value {
        self.opened.push(children);
        int(self.opened.len())
    }

    /// A value for the editor, with its text in the field `field`.
    fn shown(&mut self, interp: &mut Interpreter, field: &str, value: &Value) -> Value {
        let whole = match value {
            Value::Text(_) => json::write(value),
            Value::Void => "nulo".to_string(),
            other => interp.show_value(other),
        };
        let mut short: String = whole.chars().take(MAX_PREVIEW).collect();
        if short.len() < whole.len() {
            short.push_str("...");
        }
        let reference = match children(value).is_empty() {
            true => int(0),
            false => self.open(Children::Of(value.clone())),
        };
        object([
            (field, text(short)),
            ("type", text(value.type_name())),
            ("variablesReference", reference),
        ])
    }

    fn source(&self, file: u32) -> Value {
        let name = self.project.sources.get(file).map_or("", |(name, _)| name);
        let is_own = self.shared.lines.files().any(|f| f == file);
        let path = Path::new(name);
        let short = path.file_name().unwrap_or(path.as_os_str());
        if is_own {
            let whole = std::path::absolute(path).unwrap_or_else(|_| path.into());
            // An editor that receives another name for a file opens it twice.
            let known = self.folder.as_ref().filter(|(_, known)| !whole.starts_with(known));
            let known = known.and_then(|(real, known)| {
                Some(known.join(whole.strip_prefix(real).ok()?))
            });
            let whole = known.unwrap_or(whole).to_string_lossy().into_owned();
            // What Windows puts before a real path.
            let whole = whole.strip_prefix(r"\\?\").unwrap_or(&whole);
            return object([
                ("name", text(short.to_string_lossy())),
                ("path", text(whole)),
            ]);
        }
        // The library is inside the program: the editor has to ask for it.
        object([
            ("name", text(name)),
            ("sourceReference", int(file as usize + 1)),
            ("presentationHint", text("deemphasize")),
        ])
    }
}

/// What there is inside a value.
fn children(value: &Value) -> Vec<(String, Value)> {
    let numbered = |items: &[Value]| {
        let items = items.iter().enumerate();
        items.map(|(i, v)| (i.to_string(), v.clone())).collect()
    };
    match value {
        Value::List(l) => numbered(&l.borrow()),
        Value::Map(m) => m.borrow().iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
        Value::Shape(s) => {
            let fields = s.fields.borrow();
            fields.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
        }
        Value::Variant(v) => {
            let names = v.info.fields.iter().map(|f| f.name.to_string());
            names.zip(v.values.iter().cloned()).collect()
        }
        _ => Vec::new(),
    }
}

/// `Total: {total}` as the code of a text. What is inside the braces is already code.
fn as_template(message: &str) -> String {
    let mut out = String::from("\"");
    let mut depth = 0usize;
    for c in message.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '"' | '\\' if depth == 0 => out.push('\\'),
            _ => {}
        }
        out.push(c);
    }
    out.push('"');
    out
}
