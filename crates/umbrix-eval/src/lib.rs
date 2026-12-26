//! Interpreter of Umbrix programs.
//!
//! `resolve` turns the syntax tree into `ir`, where names already are positions, and `exec`
//! runs it. `builtins`, `stdlib` and `web` hold the native functions.

mod basics;
mod builtins;
mod bytes;
mod channel;
mod clib;
mod collections;
pub mod compiled;
mod compress;
mod datetime;
mod debug;
pub mod exec;
pub mod foreign;
mod free;
mod hash;
mod http;
mod image;
pub mod ir;
pub mod limits;
mod link;
pub mod modules;
mod multipart;
pub mod native;
pub mod native_crypto;
pub mod native_regex;
pub mod permissions;
mod profile;
mod remote;
pub mod resolve;
pub mod server;
mod snapshot;
mod sqlite;
pub mod stdlib;
mod task;
mod tensor;
mod text;
pub mod value;
pub mod value_map;
mod web;
pub mod websocket;
mod xml;

use exec::{fail, stack_position, Res};
use ir::Proto;
use modules::{Project, Sources};
use resolve::Names;
use snapshot::Snapshot;
use std::cell::Cell;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use task::{Awake, Outcome, Task};
use umbrix_ast::{Diagnostic, DiagnosticKind, Program, Span};
use value::{CellRef, ShapeDef};

pub use debug::Debugger;
pub use profile::ActionStats;
pub use remote::{library_program, Lang};
pub use text::Text;
pub use value::{ShapeInstance, Value, VariantValue};
pub use value_map::ValueMap;

/// Stack reserved for running Umbrix code; the system only commits what is used.
const LARGE_STACK: usize = 256 * 1024 * 1024;
const SPAWN_STACK: usize = 64 * 1024 * 1024;
/// Part of the stack kept free for native code called by the interpreter.
const STACK_RESERVE: usize = 2 * 1024 * 1024;
/// Budget on threads of unknown size: Windows gives the main one only 1 MB.
const DEFAULT_STACK_BUDGET: usize = 512 * 1024;

thread_local! {
    static STACK_BUDGET: Cell<usize> = const { Cell::new(DEFAULT_STACK_BUDGET) };
}

/// Runs `f` on a thread with room for deep recursion and returns its result.
pub fn with_large_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    thread::scope(|s| {
        let worker = thread::Builder::new()
            .name("umbrix".into())
            .stack_size(LARGE_STACK)
            .spawn_scoped(s, || {
                STACK_BUDGET.set(LARGE_STACK - STACK_RESERVE);
                free::set_room(LARGE_STACK / 8);
                f()
            })
            .expect("no se pudo crear el hilo principal de Umbrix");
        match worker.join() {
            Ok(v) => v,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

type ExitHook = Box<dyn Fn() + Send + Sync>;
static EXIT_HOOK: OnceLock<ExitHook> = OnceLock::new();

/// Registers cleanup to run when a program ends through `os.exit`.
pub fn set_exit_hook(hook: impl Fn() + Send + Sync + 'static) {
    let _ = EXIT_HOOK.set(Box::new(hook));
}

/// What a program with drawings needs to be shown in a window.
pub struct Canvas<'a> {
    /// Name and text of the program itself.
    pub name: &'a str,
    pub code: &'a str,
    pub base_dir: &'a Path,
    pub width: i64,
    pub height: i64,
}

type CanvasHook = Box<dyn Fn(Canvas) -> Result<(), String> + Send + Sync>;
static CANVAS_HOOK: OnceLock<CanvasHook> = OnceLock::new();

/// Registers what `lienzo.abrir` does outside a browser: show the program in a page, where
/// it can draw. It returns when the page is closed.
pub fn set_canvas_hook(hook: impl Fn(Canvas) -> Result<(), String> + Send + Sync + 'static) {
    let _ = CANVAS_HOOK.set(Box::new(hook));
}

/// A `spawn` of this program that has not been cleaned up yet.
struct Background {
    task: Arc<Task>,
    /// Whether an error in it was already shown or handed to the code that waits for it.
    reported: bool,
}

/// A variable outside any block. It has no value until its declaration runs.
struct Global {
    value: Option<Value>,
    mutable: bool,
    name: Text,
}

/// Methods that a contract gives to the shapes that lack them.
type ContractMethods = Vec<(Text, Arc<Proto>)>;

/// Times each statement ran, by the name of its file and the position where it starts.
pub type Coverage = HashMap<String, HashMap<usize, u64>>;

type BeforeExit = Box<dyn FnOnce(&mut Interpreter)>;

pub struct Interpreter {
    names: Names,
    globals: Vec<Global>,
    shapes: Vec<Option<Arc<ShapeDef>>>,
    contracts: Vec<Option<ContractMethods>>,

    /// Variables of every running action, one frame after another.
    stack: Vec<Value>,
    base: usize,
    /// Variables shared with inner actions, also by frames.
    cells: Vec<Option<CellRef>>,
    cell_base: usize,
    /// Outer variables of the running action.
    upvalues: Rc<[CellRef]>,

    captured_output: Option<Vec<String>>,
    base_dir: PathBuf,
    /// Modules already imported, with the names they declare.
    loaded_modules: HashMap<PathBuf, Vec<Text>>,
    /// The program already contains the modules it imports.
    is_linked: bool,
    tasks: Vec<Background>,
    sources: Sources,
    stack_base: usize,
    stack_budget: usize,
    /// Shared with the background tasks.
    coverage: Option<Arc<Mutex<Coverage>>>,
    profile: Option<profile::Profile>,
    debugger: Option<Debugger>,
    /// The running actions and where they were called, only for the debugger.
    running: Vec<(Text, Span)>,
    /// Someone wants to know about each statement: the coverage or the debugger.
    is_watched: bool,
    /// Someone wants to know about each call: the profile or the debugger.
    is_traced: bool,
    /// Globals of the runtime, which come first.
    native_count: usize,
    before_exit: Option<BeforeExit>,
    /// Processes with libraries of other languages, shared with the background tasks.
    bridges: Arc<remote::Bridges>,
    lent: remote::Lent,
    /// Only in programs made by `umbrix build`.
    constants: Option<&'static compiled::Constants>,
}

/// A copied program, ready to continue on another thread.
struct Seed {
    /// The value it was made for, and then the globals.
    values: Snapshot,
    mutable: Vec<bool>,
    names: Names,
    shapes: Vec<Option<Arc<ShapeDef>>>,
    contracts: Vec<Option<ContractMethods>>,
    base_dir: PathBuf,
    loaded_modules: HashMap<PathBuf, Vec<Text>>,
    is_linked: bool,
    sources: Sources,
    capture: bool,
    coverage: Option<Arc<Mutex<Coverage>>>,
    bridges: Arc<remote::Bridges>,
    constants: Option<&'static compiled::Constants>,
}

impl Seed {
    /// Starts a copy on this thread, which must have a stack of `SPAWN_STACK`.
    fn wake(&self) -> (Interpreter, Value) {
        STACK_BUDGET.set(SPAWN_STACK - STACK_RESERVE);
        free::set_room(SPAWN_STACK / 8);
        let mut out = Interpreter::empty();
        let mut values = self.values.restore().into_iter();
        let value = values.next().flatten().unwrap_or(Value::Void);
        out.globals = values
            .zip(&self.mutable)
            .zip(self.names.globals.names())
            .map(|((value, mutable), name)| Global {
                value,
                mutable: *mutable,
                name: name.clone(),
            })
            .collect();
        out.names = self.names.clone();
        out.sync_globals();
        out.shapes = self.shapes.clone();
        out.contracts = self.contracts.clone();
        out.base_dir = self.base_dir.clone();
        out.loaded_modules = self.loaded_modules.clone();
        out.is_linked = self.is_linked;
        out.sources = self.sources.clone();
        out.captured_output = self.capture.then(Vec::new);
        out.is_watched = self.coverage.is_some();
        out.coverage = self.coverage.clone();
        out.bridges = Arc::clone(&self.bridges);
        out.constants = self.constants;
        out.stack_base = stack_position();
        (out, value)
    }
}

impl Interpreter {
    pub fn new() -> Self {
        let mut interp = Self::empty();
        for (name, value) in stdlib::natives() {
            interp.names.add_native(name, &value);
            interp.globals.push(Global {
                value: Some(value),
                mutable: false,
                name: name.into(),
            });
        }
        interp.native_count = interp.globals.len();
        interp
    }

    fn empty() -> Self {
        Self {
            names: Names::default(),
            globals: Vec::new(),
            shapes: Vec::new(),
            contracts: Vec::new(),
            stack: Vec::new(),
            base: 0,
            cells: Vec::new(),
            cell_base: 0,
            upvalues: Rc::from([]),
            captured_output: None,
            base_dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            loaded_modules: HashMap::new(),
            is_linked: false,
            tasks: Vec::new(),
            sources: Sources::new("<programa>", ""),
            stack_base: 0,
            stack_budget: STACK_BUDGET.get(),
            coverage: None,
            profile: None,
            debugger: None,
            running: Vec::new(),
            is_watched: false,
            is_traced: false,
            native_count: 0,
            before_exit: None,
            bridges: Arc::default(),
            lent: remote::Lent::default(),
            constants: None,
        }
    }

    /// Makes room for the globals that new code mentions.
    fn sync_globals(&mut self) {
        for name in &self.names.globals.names()[self.globals.len()..] {
            self.globals.push(Global {
                value: None,
                mutable: false,
                name: link::plain_name(name).into(),
            });
        }
    }

    /// Name and text of the entry file, used to show where an error happened.
    pub fn set_main_source(&mut self, name: &str, text: &str) {
        self.sources.set_main(name, text);
        // A module that imports the entry file back must not run it again.
        if let Ok(path) = Path::new(name).canonicalize() {
            self.loaded_modules.insert(path, Vec::new());
        }
    }

    /// Runs a program together with everything it imports.
    pub fn run_project(&mut self, project: &Project) -> Result<Value, Diagnostic> {
        self.sources = project.sources.clone();
        self.is_linked = true;
        self.eval_program(&project.flatten())
    }

    /// Formats an error against the file it belongs to, be it the program or a module.
    pub fn format_error(&self, err: &Diagnostic) -> String {
        self.sources.format(err)
    }

    pub fn sources(&self) -> &Sources {
        &self.sources
    }

    /// Name and text of a file seen by the program, by the number in its spans.
    pub fn source(&self, file: u32) -> Option<(&str, &str)> {
        self.sources.get(file)
    }

    pub fn set_base_dir(&mut self, dir: impl AsRef<Path>) {
        self.base_dir = dir.as_ref().to_path_buf();
    }

    pub fn with_captured_output() -> Self {
        let mut interp = Self::new();
        interp.captured_output = Some(Vec::new());
        interp
    }

    pub fn take_output(&mut self) -> Vec<String> {
        self.captured_output
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// Counts how many times each statement runs from now on.
    pub fn start_coverage(&mut self) {
        self.coverage = Some(Arc::default());
        self.is_watched = true;
    }

    pub fn take_coverage(&mut self) -> Coverage {
        match self.coverage.take() {
            Some(seen) => std::mem::take(&mut *seen.lock().unwrap_or_else(|e| e.into_inner())),
            None => Coverage::new(),
        }
    }

    /// Runs `f` when the program ends, be it with `finish` or by itself with `os.exit`.
    pub fn before_exit(&mut self, f: impl FnOnce(&mut Interpreter) + 'static) {
        self.before_exit = Some(Box::new(f));
    }

    pub fn finish(&mut self) {
        if let Some(f) = self.before_exit.take() {
            f(self);
        }
    }

    /// Names visible everywhere, for the completions of the console.
    pub fn global_names(&self) -> Vec<String> {
        self.globals
            .iter()
            .filter(|g| g.value.is_some())
            .map(|g| g.name.to_string())
            .collect()
    }

    /// Runs a program and returns the value of its last expression.
    pub fn eval_program(&mut self, program: &Program) -> Result<Value, Diagnostic> {
        self.stack_base = stack_position();
        let proto = resolve::resolve(program, &mut self.names);
        let result = self.run_main(&proto);
        // Background tasks always end before the program does.
        self.finish_tasks();
        // Nothing can be in the middle of a call any more.
        let _ = self.close_bridges(None);
        result.map(|(value, _)| value).map_err(|e| *e)
    }

    /// Adds a text that is not in a file, and returns its number for the spans.
    pub fn add_source(&mut self, name: &str, text: &str) -> u32 {
        self.sources.add(name.to_string(), text)
    }

    /// Runs one more part of a program that goes on, like the lines of the console. Unlike
    /// `eval_program`, it does not wait for the background tasks.
    pub fn eval_entry(&mut self, program: &Program) -> Result<Value, Diagnostic> {
        self.stack_base = stack_position();
        self.run_part(program)
    }

    fn run_part(&mut self, program: &Program) -> Result<Value, Diagnostic> {
        let proto = resolve::resolve(program, &mut self.names);
        let result = self.run_main(&proto);
        result.map(|(value, _)| value).map_err(|e| *e)
    }

    /// A value as `decir` shows it, also when its shape has `a_texto`.
    pub fn show_value(&mut self, value: &Value) -> String {
        self.show(value, Span::default())
            .map(|t| t.to_string())
            .unwrap_or_else(|_| value.to_string())
    }

    fn finish_tasks(&mut self) {
        for background in std::mem::take(&mut self.tasks) {
            // One that waits for a channel that is not used any more ends with the program.
            if !background.task.is_done_at_last() {
                continue;
            }
            let result = background.task.wait();
            if let (Err(message), false) = (&*result, background.reported) {
                eprintln!("[paralelo] {}", message);
            }
            if let Some(buf) = &mut self.captured_output {
                buf.extend(background.task.take_output());
            }
        }
    }

    /// A copy of this program that can wake up on other threads, along with some value of it.
    fn seed(&self, value: &Value) -> Seed {
        let globals = self.globals.iter().map(|g| g.value.as_ref());
        Seed {
            values: Snapshot::capture(std::iter::once(Some(value)).chain(globals)),
            mutable: self.globals.iter().map(|g| g.mutable).collect(),
            names: self.names.clone(),
            shapes: self.shapes.clone(),
            contracts: self.contracts.clone(),
            base_dir: self.base_dir.clone(),
            loaded_modules: self.loaded_modules.clone(),
            is_linked: self.is_linked,
            sources: self.sources.clone(),
            capture: self.captured_output.is_some(),
            coverage: self.coverage.clone(),
            bridges: Arc::clone(&self.bridges),
            constants: self.constants,
        }
    }

    /// Runs `code`, an action without parameters, on another thread and with its own copy
    /// of the variables it uses.
    fn start_task(&mut self, code: Value, span: Span, reported: bool) -> Res<Arc<Task>> {
        let seed = self.seed(&code);
        let capture = seed.capture;
        let awake = Awake::new();
        let handle = thread::Builder::new()
            .stack_size(SPAWN_STACK)
            .spawn(move || {
                let (mut worker, code) = seed.wake();
                let result = worker.invoke_value(&code, Vec::new(), span);
                drop(awake);
                worker.finish_tasks();
                Outcome {
                    result: match result {
                        Ok(value) => Ok(Snapshot::of(&value)),
                        Err(mut err) => {
                            // The block itself is not an action the user called.
                            if let Some(trace) = &mut err.trace {
                                trace.frames.retain(|f| f.action != "<paralelo>");
                            }
                            if reported {
                                eprintln!("[paralelo] {}", worker.format_error(&err));
                            }
                            Err(err.message)
                        }
                    },
                    output: worker.take_output(),
                }
            })
            .map_err(|e| fail(format!("No se pudo iniciar la tarea en paralelo: {}", e), span))?;
        let task = Task::new(handle);
        // A server may start tasks forever: forget the ones that have nothing left to say.
        if !capture {
            self.tasks
                .retain(|b| !(b.reported && b.task.is_finished()));
        }
        self.tasks.push(Background {
            task: Arc::clone(&task),
            reported,
        });
        Ok(task)
    }

    /// `esperar(tarea)` or `esperar([tareas])`.
    fn wait_for(&mut self, value: &Value, span: Span) -> Res<Value> {
        match value {
            Value::Task(task) => {
                let result = task.wait();
                for b in self.tasks.iter_mut().filter(|b| Arc::ptr_eq(&b.task, task)) {
                    b.reported = true;
                }
                if let Some(buf) = &mut self.captured_output {
                    buf.extend(task.take_output());
                }
                match &*result {
                    Ok(snapshot) => Ok(snapshot.value()),
                    Err(message) => Err(fail(message.clone(), span)),
                }
            }
            Value::List(items) => {
                let items = items.borrow().clone();
                items
                    .iter()
                    .map(|t| self.wait_for(t, span))
                    .collect::<Res<Vec<_>>>()
                    .map(Value::list)
            }
            other => Err(fail(
                format!(
                    "esperar() necesita una tarea creada con 'paralelo', no '{}'",
                    other.type_name()
                ),
                span,
            )),
        }
    }
}

impl Default for Interpreter {
    fn default() -> Self {
        Self::new()
    }
}

/// Runs `script` with the first runtime that is installed, and only with that one.
fn run_first_available(runtimes: &[&str], script: &str) -> io::Result<std::process::Output> {
    let mut last = io::Error::from(io::ErrorKind::NotFound);
    for exe in runtimes {
        let mut cmd = Command::new(exe);
        permissions::clean_env(&mut cmd);
        cmd.arg("-").env("PYTHONIOENCODING", "utf-8");
        match stdlib::run_with_input(&mut cmd, script) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => last = e,
            other => return other,
        }
    }
    Err(last)
}

fn exec_bridge(lang: &str, script: &str, span: Span) -> Result<Value, Diagnostic> {
    // Any of the names of a language allows it.
    let run = |runtimes: &[&str]| {
        if !runtimes.iter().any(|r| permissions::may_run(r).is_ok()) {
            permissions::may_run(runtimes[0]).map_err(|r| r.at(span))?;
        }
        Ok(run_first_available(runtimes, script))
    };
    let output = match lang.to_lowercase().as_str() {
        // Scripts travel through standard input: unlike arguments they have no size
        // limit and other users cannot read them in the process list.
        "python" | "py" => run(&["python", "python3", "py"])?,
        "js" | "javascript" | "node" => run(&["node"])?,
        other => {
            return Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("Lenguaje de bridge no soportado aún en ejecución directa: '{}'", other),
                span,
            )
            .with_hint("Usa 'puente python \"...\"' o 'puente js \"...\"' (para C/C++/Go/C# usa la librería C-ABI 'umbrix-ffi')"));
        }
    };

    match output {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout)
                .trim_end_matches(&['\r', '\n'][..])
                .to_string();
            Ok(Value::text(stdout))
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("Error en bridge {}: {}", lang, stderr),
                span,
            ))
        }
        Err(e) => Err(Diagnostic::new(
            DiagnosticKind::RuntimeError,
            format!("No se pudo ejecutar el runtime de '{}': {}", lang, e),
            span,
        )),
    }
}
