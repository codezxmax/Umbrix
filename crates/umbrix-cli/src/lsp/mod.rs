//! `umbrix lsp`: what editors need to know about a program while someone writes it, with
//! the Language Server Protocol over the standard streams.

mod actions;
pub mod analysis;
mod completion;
pub mod docs;
mod errors;
pub mod json;
pub mod library;
mod navigation;
mod rename;
mod scope;
mod signature;
mod symbols;
pub mod text;
pub mod transport;

pub use actions::remedies;
pub use errors::marked;

use analysis::Analysis;
use json::Json;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, BufReader};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use text::Source;
use umbrix_eval::Value;

/// Pause in the typing after which the errors are shown.
const PAUSE: Duration = Duration::from_millis(150);
/// Someone who types without pausing sees them at least this often.
const PATIENCE: Duration = Duration::from_millis(1000);

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INTERNAL_ERROR: i64 = -32603;
const REQUEST_CANCELLED: i64 = -32800;
/// The request is right but cannot be done, and the message says why.
const REQUEST_FAILED: i64 = -32803;

/// Why a request has no answer: a code of the protocol and a message for the person.
#[derive(Debug)]
pub struct Refusal(i64, String);

impl Refusal {
    fn because(message: impl Into<String>) -> Self {
        Self(REQUEST_FAILED, message.into())
    }
}

type Answer = Result<Value, Refusal>;

struct Document {
    /// As the editor writes it.
    uri: String,
    /// Files not saved yet have a made up name.
    path: PathBuf,
    source: Source,
    version: Value,
    /// Nothing after a change, until someone asks.
    analysis: Option<Rc<Analysis>>,
    /// The last one of a text without syntax errors.
    complete: Option<Rc<Analysis>>,
    /// Its errors on screen are from an older text.
    pending: bool,
}

#[derive(Default)]
struct Server {
    documents: HashMap<String, Document>,
    root: Option<PathBuf>,
    snippets: bool,
    label_offsets: bool,
    closing: bool,
    library: OnceCell<Vec<library::Module>>,
}

/// Attends the editor until it closes. Returns the exit code.
pub fn run() -> i32 {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = BufReader::new(io::stdin());
        while let Ok(Some(message)) = transport::read(&mut input) {
            if sender.send(message).is_err() {
                break;
            }
        }
    });

    let mut server = Server::default();
    let mut queue: VecDeque<Value> = VecDeque::new();
    let mut cancelled: HashSet<String> = HashSet::new();
    let mut waiting_since: Option<Instant> = None;
    loop {
        let mut raw = Vec::new();
        if queue.is_empty() {
            let next = match waiting_since {
                Some(since) if since.elapsed() > PATIENCE => Err(RecvTimeoutError::Timeout),
                Some(_) => receiver.recv_timeout(PAUSE),
                None => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(message) => raw.push(message),
                Err(RecvTimeoutError::Timeout) => {
                    waiting_since = None;
                    server.show_errors().iter().for_each(send);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return i32::from(!server.closing),
            }
        }
        // Everything that already arrived: one analysis serves for many changes, and what
        // the editor no longer wants is not even started.
        raw.extend(receiver.try_iter());
        for body in raw {
            match json::parse(&body) {
                Some(m) if m.text_at("method").as_deref() == Some("$/cancelRequest") => {
                    let id = json::write(&m.at("params").at("id"));
                    if queue.iter().any(|q| json::write(&q.at("id")) == id) {
                        cancelled.insert(id);
                    }
                }
                Some(m) => queue.push_back(m),
                None => {
                    let why = Refusal(PARSE_ERROR, "El mensaje no es JSON".into());
                    send(&failure(Value::Void, why));
                }
            }
        }
        let Some(message) = queue.pop_front() else {
            continue;
        };
        let method = message.text_at("method");
        if method.as_deref() == Some("exit") {
            return i32::from(!server.closing);
        }
        let id = message.at("id");
        let is_request = method.is_some() && !matches!(id, Value::Void);
        if is_request && cancelled.remove(&json::write(&id)) {
            let why = Refusal(REQUEST_CANCELLED, "Solicitud cancelada".into());
            send(&failure(id, why));
            continue;
        }
        // Answers to requests of ours have no method, and none of them matters.
        let Some(method) = method else {
            continue;
        };
        let answer = guarded(|| server.attend(&method, &message.at("params"), is_request));
        if is_request {
            send(&match answer {
                Ok(result) => json::object([
                    ("jsonrpc", json::text("2.0")),
                    ("id", id),
                    ("result", result),
                ]),
                Err(why) => failure(id, why),
            });
        }
        if server.documents.values().any(|d| d.pending) {
            waiting_since.get_or_insert_with(Instant::now);
        }
    }
}

/// A mistake of ours in one request must not leave the person without the others.
fn guarded<T>(work: impl FnOnce() -> Result<T, Refusal>) -> Result<T, Refusal> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let detail = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("sin detalle");
        let message = format!("Error interno del servidor de Umbrix: {}", detail);
        Err(Refusal(INTERNAL_ERROR, message))
    })
}

fn send(message: &Value) {
    // When the editor is gone, reading its next message ends the program.
    let _ = transport::write(&mut io::stdout().lock(), &json::write(message));
}

fn failure(id: Value, Refusal(code, message): Refusal) -> Value {
    let error = json::object([
        ("code", Value::Int(code)),
        ("message", json::text(message)),
    ]);
    json::object([
        ("jsonrpc", json::text("2.0")),
        ("id", id),
        ("error", error),
    ])
}

/// Paths that lead to the same file become the same text, even if nobody has saved it yet.
fn canonical(path: &Path) -> PathBuf {
    let in_folder = || {
        let folder = path.parent()?.canonicalize().ok()?;
        Some(folder.join(path.file_name()?))
    };
    let known = path.canonicalize().ok().or_else(in_folder);
    known.unwrap_or_else(|| path.to_path_buf())
}

fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

/// What a request about a position in a document works with.
struct Spot {
    uri: String,
    offset: usize,
    analysis: Rc<Analysis>,
}

impl Server {
    fn attend(&mut self, method: &str, params: &Value, is_request: bool) -> Answer {
        if self.closing && is_request {
            let why = "El servidor ya se está cerrando".to_string();
            return Err(Refusal(INVALID_REQUEST, why));
        }
        match method {
            "initialize" => return Ok(self.initialize(params)),
            "shutdown" => self.closing = true,
            "textDocument/didOpen" => self.open(&params.at("textDocument")),
            "textDocument/didChange" => self.change(params),
            "textDocument/didClose" => self.close(params),
            "workspace/didChangeWatchedFiles" => self.forget(None),
            "textDocument/hover" => return self.with_spot(params, Self::hover),
            "textDocument/definition" => return self.with_spot(params, Self::definition),
            "textDocument/references" => {
                let context = params.at("context");
                let declaration = context.at("includeDeclaration").is_true();
                return self.with_spot(params, |s, spot| s.references(spot, declaration));
            }
            "textDocument/documentHighlight" => return self.with_spot(params, Self::highlights),
            "textDocument/prepareRename" => return self.with_spot(params, Self::prepare_rename),
            "textDocument/rename" => {
                let name = params.text_at("newName").unwrap_or_default();
                return self.with_spot(params, |s, spot| s.rename(spot, name.trim()));
            }
            "textDocument/completion" => return self.with_spot(params, Self::completion),
            "textDocument/signatureHelp" => return self.with_spot(params, Self::signature_help),
            "textDocument/documentSymbol" => return self.with_spot(params, Self::symbols),
            "textDocument/formatting" => return self.with_spot(params, Self::format),
            "textDocument/codeAction" => {
                let range = params.at("range");
                return self.with_spot(params, |s, spot| s.code_actions(spot, &range));
            }
            _ if is_request => {
                let why = format!("Umbrix no conoce la solicitud '{}'", method);
                return Err(Refusal(METHOD_NOT_FOUND, why));
            }
            _ => {}
        }
        Ok(Value::Void)
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let folder = params.at("workspaceFolders").items().into_iter().next();
        self.root = folder
            .and_then(|f| f.text_at("uri"))
            .or_else(|| params.text_at("rootUri"))
            .and_then(|uri| text::uri_to_path(&uri))
            .or_else(|| params.text_at("rootPath"))
            .map(|p| canonical(Path::new(&p)))
            .filter(|p| p.is_dir());
        if let Some(root) = &self.root {
            // Modules are also looked for in the folder of the project.
            let _ = std::env::set_current_dir(root);
        }
        let item = params.path("capabilities.textDocument.completion.completionItem");
        self.snippets = item.at("snippetSupport").is_true();
        self.label_offsets = params
            .path("capabilities.textDocument.signatureHelp.signatureInformation")
            .path("parameterInformation.labelOffsetSupport")
            .is_true();

        let yes = || Value::Bool(true);
        let texts = |items: &[&str]| json::list(items.iter().map(json::text));
        let capabilities = json::object([
            ("positionEncoding", json::text("utf-16")),
            (
                "textDocumentSync",
                json::object([("openClose", yes()), ("change", json::int(2))]),
            ),
            ("hoverProvider", yes()),
            ("definitionProvider", yes()),
            ("referencesProvider", yes()),
            ("documentHighlightProvider", yes()),
            ("documentSymbolProvider", yes()),
            ("documentFormattingProvider", yes()),
            ("renameProvider", json::object([("prepareProvider", yes())])),
            (
                "completionProvider",
                json::object([("triggerCharacters", texts(&[".", "\"", "/"]))]),
            ),
            (
                "signatureHelpProvider",
                json::object([
                    ("triggerCharacters", texts(&["(", ","])),
                    ("retriggerCharacters", texts(&[")"])),
                ]),
            ),
            (
                "codeActionProvider",
                json::object([("codeActionKinds", texts(&["quickfix"]))]),
            ),
        ]);
        let info = json::object([
            ("name", json::text("umbrix")),
            ("version", json::text(env!("CARGO_PKG_VERSION"))),
        ]);
        json::object([("capabilities", capabilities), ("serverInfo", info)])
    }

    // ---------- Documents ----------

    fn open(&mut self, item: &Value) {
        let (Some(uri), Some(text)) = (item.text_at("uri"), item.text_at("text")) else {
            return;
        };
        let path = match text::uri_to_path(&uri) {
            Some(path) => canonical(Path::new(&path)),
            None => {
                let folder = self.root.clone().unwrap_or_else(|| PathBuf::from("."));
                // `untitled:Untitled-1`: each one with its own name.
                let name = uri.rsplit(['/', ':']).next().unwrap_or_default();
                folder.join(format!("<sin guardar> {}", name))
            }
        };
        let document = Document {
            uri: uri.clone(),
            path: path.clone(),
            source: Source::new(text),
            version: item.at("version"),
            analysis: None,
            complete: None,
            pending: true,
        };
        self.documents.insert(uri, document);
        self.forget(Some(&path));
    }

    fn change(&mut self, params: &Value) {
        let target = params.at("textDocument");
        let uri = target.text_at("uri").unwrap_or_default();
        let Some(document) = self.documents.get_mut(&uri) else {
            return;
        };
        for change in params.at("contentChanges").items() {
            document.source.change(&change);
        }
        document.version = target.at("version");
        document.analysis = None;
        document.pending = true;
        let path = document.path.clone();
        self.forget(Some(&path));
    }

    fn close(&mut self, params: &Value) {
        let uri = params.at("textDocument").text_at("uri").unwrap_or_default();
        if let Some(document) = self.documents.remove(&uri) {
            self.forget(Some(&document.path));
            send(&errors::message(&uri, Value::Void, Vec::new()));
        }
    }

    /// Drops what was known about the documents that use a file, or about all of them.
    fn forget(&mut self, changed: Option<&Path>) {
        for document in self.documents.values_mut() {
            let affected = match (&document.analysis, changed) {
                // A module that did not exist may be there now.
                (Some(a), Some(path)) => {
                    !a.complete || a.files.iter().skip(1).any(|f| f.path == path)
                }
                _ => true,
            };
            if affected {
                document.analysis = None;
                document.pending = true;
            }
        }
    }

    /// Text of an open document.
    fn unsaved(&self, path: &Path) -> Option<String> {
        self.documents
            .values()
            .find(|d| d.path == path)
            .map(|d| d.source.as_str().to_string())
    }

    fn analyze(&self, path: &Path, text: &str) -> Analysis {
        Analysis::new(path, text, folder_of(path), &|p| self.unsaved(p))
    }

    fn analysis(&mut self, uri: &str) -> Option<Rc<Analysis>> {
        let document = self.documents.get(uri)?;
        if let Some(known) = &document.analysis {
            return Some(Rc::clone(known));
        }
        let fresh = Rc::new(self.analyze(&document.path, document.source.as_str()));
        let document = self.documents.get_mut(uri)?;
        if fresh.complete {
            document.complete = Some(Rc::clone(&fresh));
        }
        document.analysis = Some(Rc::clone(&fresh));
        Some(fresh)
    }

    fn with_spot(
        &mut self,
        params: &Value,
        work: impl FnOnce(&mut Self, &Spot) -> Answer,
    ) -> Answer {
        let uri = params.at("textDocument").text_at("uri").unwrap_or_default();
        let Some(document) = self.documents.get(&uri) else {
            return Err(Refusal::because("Ese archivo no está abierto"));
        };
        let offset = document.source.read_position(&params.at("position"));
        let Some(analysis) = self.analysis(&uri) else {
            return Ok(Value::Void);
        };
        let spot = Spot {
            uri,
            offset,
            analysis,
        };
        work(self, &spot)
    }

    /// The URI of a file, as the editor writes it if it has it open.
    fn uri_of(&self, path: &Path) -> String {
        self.documents
            .values()
            .find(|d| d.path == path)
            .map(|d| d.uri.clone())
            .unwrap_or_else(|| text::path_to_uri(&path.to_string_lossy()))
    }

    fn format(&mut self, spot: &Spot) -> Answer {
        let source = &spot.analysis.main().source;
        let old = source.as_str();
        // With mistakes nothing changes: they are already on screen.
        let Ok(mut new) = crate::fmt::format_source(old) else {
            return Ok(json::list([]));
        };
        if old.contains("\r\n") {
            new = new.replace('\n', "\r\n");
        }
        // Only the lines that change, so the cursor stays where it is.
        let (a, b): (Vec<&str>, Vec<&str>) = (
            old.split_inclusive('\n').collect(),
            new.split_inclusive('\n').collect(),
        );
        let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let pairs = a[head..].iter().rev().zip(b[head..].iter().rev());
        let tail = pairs.take_while(|(x, y)| x == y).count();
        if head + tail == a.len() && a.len() == b.len() {
            return Ok(json::list([]));
        }
        let bytes = |lines: &[&str]| lines.iter().map(|l| l.len()).sum::<usize>();
        let (from, to) = (bytes(&a[..head]), old.len() - bytes(&a[a.len() - tail..]));
        let edit = json::object([
            ("range", source.write_range(from, to)),
            ("newText", json::text(b[head..b.len() - tail].concat())),
        ]);
        Ok(json::list([edit]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_of_the_server_becomes_an_answer() {
        let answer: Answer = guarded(|| panic!("se rompió {}", 1));
        let Err(Refusal(code, message)) = answer else {
            panic!("debía fallar");
        };
        assert_eq!(code, INTERNAL_ERROR);
        assert!(message.contains("se rompió 1"));
        assert!(guarded(|| Ok(Value::Void)).is_ok());
    }

    /// Someone may write a new file in the editor before it is on the disk.
    #[cfg(unix)]
    #[test]
    fn a_file_has_the_same_path_before_and_after_it_is_saved() {
        let id = umbrix_eval::native_crypto::uuid_v4().unwrap();
        let base = std::env::temp_dir().join(format!("umbrix_rutas_{id}"));
        std::fs::create_dir_all(base.join("real")).unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("otro")).unwrap();
        let file = base.join("otro/nuevo.urx");
        let before = canonical(&file);
        std::fs::write(&file, "").unwrap();
        assert_eq!(before, canonical(&file));
        assert_eq!(before, canonical(&base.join("real/nuevo.urx")));
        let _ = std::fs::remove_dir_all(&base);
    }
}
