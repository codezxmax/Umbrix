//! `umbrix mcp`: a server of the Model Context Protocol over the standard streams, so
//! assistants can check, format, run and learn Umbrix.
//!
//! It attends the stateless versions of the protocol (2026-07-28), where each request says
//! its version in `_meta`, and the earlier ones, which begin with `initialize`. The messages
//! are the ones of the public specification: one JSON-RPC message per line.

use crate::contained::{self, Folder, Permit, Request};
use crate::lsp::json::{self, Json};
use crate::{answers, audit, catalog, explicar, fmt, guide, program, testing};
use std::collections::HashMap;
use std::io::{self, BufRead, IsTerminal, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use umbrix_eval::Value;

/// The versions without `initialize`.
const MODERN: &[&str] = &["2026-07-28"];
/// The ones with it, the newest first.
const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;
const UNSUPPORTED_VERSION: i64 = -32022;
/// Only for the versions with `initialize`.
const RESOURCE_NOT_FOUND: i64 = -32002;

const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";

/// Nobody writes a program this long, and reading it would take all the memory.
const MAX_MESSAGE: usize = 8 * 1024 * 1024;
const MAX_CODE: usize = 512 * 1024;
/// Programs running at the same time.
const MAX_RUNNING: usize = 4;
const DEFAULT_SECONDS: u64 = 10;
const MAX_TEST_FILES: usize = 50;
const MAX_AUDITED: usize = 200;
/// What a client may keep: it only changes with a new version of Umbrix.
const FRESH_MS: usize = 3_600_000;

const INSTRUCTIONS: &str = "Umbrix (.urx) es un lenguaje de programación en español, distinto de Python y JavaScript. Antes de escribir tu primer programa lee el recurso umbrix://guia (o usa la herramienta 'ejemplos'). Después de escribir código usa 'revisar': cada error trae un código, su lugar y, a menudo, el cambio que lo corrige. Si el programa recibe datos de otras personas, usa también 'auditar'. 'buscar' encuentra qué función o módulo hace algo, y 'documentacion' da sus detalles. No inventes nombres de funciones. / Umbrix is a Spanish-language programming language: read umbrix://guia first, then check every program with 'revisar'.";

struct Tool {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    schema: &'static str,
    /// It runs programs, so it takes time and may change things.
    runs: bool,
}

const CODE: &str = r#""codigo":{"type":"string","description":"El texto del programa"},"archivo":{"type":"string","description":"Ruta de un archivo .urx dentro de la carpeta del servidor. Úsala en vez de codigo si el programa importa otros archivos del proyecto"}"#;

const TOOLS: &[Tool] = &[
    Tool {
        name: "revisar",
        title: "Revisar un programa",
        description: "Busca errores en un programa Umbrix sin ejecutarlo. Da cada error con su código, línea, columna, consejo y el cambio que lo corrige cuando se conoce. Úsala siempre después de escribir código. (Check an Umbrix program without running it.)",
        schema: r#"{"type":"object","properties":{@CODE@,"estricto":{"type":"boolean","description":"Avisar también de variables sin usar y parámetros sin tipo"}},"additionalProperties":false}"#,
        runs: false,
    },
    Tool {
        name: "formatear",
        title: "Ordenar los espacios",
        description: "Devuelve el programa con los espacios y la sangría de Umbrix. No cambia el archivo. (Format an Umbrix program.)",
        schema: r#"{"type":"object","properties":{@CODE@},"additionalProperties":false}"#,
        runs: false,
    },
    Tool {
        name: "ejecutar",
        title: "Ejecutar un programa",
        description: "Ejecuta un programa Umbrix con límites de tiempo y de texto, y da lo que mostró y su error si falló. (Run an Umbrix program.)",
        schema: r#"{"type":"object","properties":{@CODE@,"entrada":{"type":"string","description":"Lo que la persona escribiría para input()"},"argumentos":{"type":"array","items":{"type":"string"},"description":"Lo que recibe os.args()"},"segundos":{"type":"integer","minimum":1,"maximum":60,"description":"Tiempo máximo. Si se omite, 10"}},"additionalProperties":false}"#,
        runs: true,
    },
    Tool {
        name: "probar",
        title: "Ejecutar las pruebas",
        description: "Ejecuta pruebas escritas con std/test: un programa, un archivo o una carpeta del proyecto. (Run Umbrix tests.)",
        schema: r#"{"type":"object","properties":{"codigo":{"type":"string","description":"El texto de un archivo de pruebas"},"archivo":{"type":"string","description":"Archivo o carpeta con pruebas, dentro de la carpeta del servidor"},"segundos":{"type":"integer","minimum":1,"maximum":60,"description":"Tiempo máximo de cada archivo. Si se omite, 10"}},"additionalProperties":false}"#,
        runs: true,
    },
    Tool {
        name: "auditar",
        title: "Buscar fallas de seguridad",
        description: "Sigue los datos que vienen de otras personas hasta donde harían daño (SQL, HTML, órdenes, rutas, redirecciones), y busca claves escritas en el código y otros descuidos. Da cada hallazgo con su lugar y cómo se arregla. Úsala en todo programa que atienda a otras personas. (Find security problems.)",
        schema: r#"{"type":"object","properties":{"codigo":{"type":"string","description":"El texto del programa"},"archivo":{"type":"string","description":"Archivo .urx o carpeta, dentro de la carpeta del servidor. Un punto es toda la carpeta"}},"additionalProperties":false}"#,
        runs: false,
    },
    Tool {
        name: "buscar",
        title: "Buscar en la librería",
        description: "Encuentra funciones, módulos y palabras de Umbrix por lo que hacen, en español o en inglés: \"leer un csv\", \"hash a password\". (Search the standard library by meaning.)",
        schema: r#"{"type":"object","properties":{"consulta":{"type":"string","description":"Qué quieres hacer"},"limite":{"type":"integer","minimum":1,"maximum":30,"description":"Cuántos resultados. Si se omite, 8"}},"required":["consulta"],"additionalProperties":false}"#,
        runs: false,
    },
    Tool {
        name: "documentacion",
        title: "Documentación",
        description: "Da la documentación de un módulo (std/csv), una función (math.round, csv_parse) o una palabra del lenguaje (segun). Sin tema, la lista de módulos. (Documentation of a module, function or keyword.)",
        schema: r#"{"type":"object","properties":{"tema":{"type":"string","description":"El módulo, la función o la palabra"}},"additionalProperties":false}"#,
        runs: false,
    },
    Tool {
        name: "ejemplos",
        title: "Ejemplos que funcionan",
        description: "Da trozos de la guía de Umbrix con ejemplos probados sobre un tema: bucles, estructuras, archivos, web, pruebas... Sin tema, la lista de temas. (Working examples about a topic.)",
        schema: r#"{"type":"object","properties":{"tema":{"type":"string","description":"Sobre qué"}},"additionalProperties":false}"#,
        runs: false,
    },
    Tool {
        name: "explicar_error",
        title: "Explicar un error",
        description: "Explica un código de error como U0301: qué significa, un ejemplo malo, el correcto y por qué. (Explain an error code.)",
        schema: r#"{"type":"object","properties":{"codigo":{"type":"string","description":"El código, como U0301"}},"required":["codigo"],"additionalProperties":false}"#,
        runs: false,
    },
    Tool {
        name: "explicar_programa",
        title: "Explicar un programa",
        description: "Cuenta en español sencillo qué hace un programa Umbrix: para qué es, qué usa, cada acción paso a paso, y qué lee y escribe fuera. (Explain what an Umbrix program does.)",
        schema: r#"{"type":"object","properties":{@CODE@},"additionalProperties":false}"#,
        runs: false,
    },
];

/// Why a request has no answer.
struct Refusal {
    code: i64,
    message: String,
    data: Value,
}

fn refuse(code: i64, message: impl Into<String>) -> Refusal {
    Refusal {
        code,
        message: message.into(),
        data: Value::Void,
    }
}

type Answer = Result<Value, Refusal>;

/// What a tool gives: the text for the assistant and the same as data.
struct Given {
    text: String,
    data: Value,
    failed: bool,
}

impl Given {
    fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            data: Value::Void,
            failed: false,
        }
    }

    fn failure(text: impl Into<String>) -> Self {
        Self {
            failed: true,
            ..Self::text(text)
        }
    }

    fn into_value(self) -> Value {
        let content = json::object([
            ("type", json::text("text")),
            ("text", json::text(self.text)),
        ]);
        let out = json::object([
            ("content", json::list([content])),
            ("isError", Value::Bool(self.failed)),
        ]);
        if !matches!(self.data, Value::Void) {
            json::set(&out, "structuredContent", self.data);
        }
        out
    }
}

/// How the client speaks.
#[derive(Clone, Copy, PartialEq)]
enum Era {
    Modern,
    Legacy,
}

enum Event {
    Line(String),
    TooLong,
    /// A program that was running has ended, and this is the whole message.
    Done { key: String, message: String },
    Closed,
}

struct Server {
    root: PathBuf,
    permit: Permit,
    /// The version agreed with `initialize`.
    session: Option<&'static str>,
    /// The programs running, by the id of their request.
    running: HashMap<String, Arc<AtomicBool>>,
    events: Sender<Event>,
}

/// For someone who runs it by hand to see what it is.
const WELCOME: &str = r#"umbrix mcp espera los mensajes de un programa de inteligencia artificial (Model Context
Protocol). No se escribe aquí: se agrega en la configuración de ese programa.

  Claude Code:       claude mcp add umbrix -- umbrix mcp
  Claude Desktop, Cursor, Windsurf y otros, en su archivo de servidores MCP:
      { "mcpServers": { "umbrix": { "command": "umbrix", "args": ["mcp", "--carpeta", "/ruta/del/proyecto"] } } }
  VS Code, en .vscode/mcp.json:
      { "servers": { "umbrix": { "command": "umbrix", "args": ["mcp"] } } }

Ctrl+C para terminar."#;

const USAGE: &str = "Uso: umbrix mcp [--carpeta ruta] [--permitir=...] [--permitir-ejecutar]

Lo inicia un programa de inteligencia artificial, no una persona.
  --carpeta ruta         Los archivos que puede leer. Si se omite, la actual
  --permitir=...         Lo que se permite a los programas aislados (ver umbrix run --aislado)
  --permitir-ejecutar    Ejecuta los programas SIN aislarlos: podrán tocar tus archivos";

/// Attends the client until it closes. Returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let mut root = PathBuf::from(".");
    let mut permit = Permit::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--permitir-ejecutar" => permit.open = true,
            a if a.starts_with("--permitir=") || a.starts_with("--memoria=") => {
                permit.extra.push(arg.clone())
            }
            "--carpeta" => match args.next() {
                Some(folder) => root = PathBuf::from(folder),
                None => {
                    eprintln!("A '--carpeta' le falta la ruta");
                    return 1;
                }
            },
            _ => {
                eprintln!("{}", USAGE);
                return 1;
            }
        }
    }
    let Ok(root) = root.canonicalize() else {
        eprintln!("No existe la carpeta '{}'", root.display());
        return 1;
    };
    // The paths of the errors are shown from here.
    let _ = std::env::set_current_dir(&root);
    if io::stdin().is_terminal() {
        eprintln!("{}", WELCOME);
    }
    let (events, received) = mpsc::channel();
    let reader = events.clone();
    std::thread::spawn(move || read_lines(io::stdin().lock(), &reader));
    let mut server = Server {
        root,
        permit,
        session: None,
        running: HashMap::new(),
        events,
    };
    for event in received {
        match event {
            Event::Line(line) => {
                if let Some(answer) = server.attend(&line) {
                    send(&answer);
                }
            }
            Event::TooLong => {
                let why = refuse(INVALID_REQUEST, "El mensaje es demasiado largo");
                send(&failure(&Value::Void, why));
            }
            Event::Done { key, message } => {
                // A cancelled request gets no answer.
                let known = server.running.remove(&key);
                if known.is_some_and(|c| !c.load(Ordering::Relaxed)) {
                    send(&message);
                }
            }
            Event::Closed => break,
        }
    }
    for cancelled in server.running.values() {
        cancelled.store(true, Ordering::Relaxed);
    }
    // Time to stop the programs that were running.
    if !server.running.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    0
}

fn read_lines(mut input: impl BufRead, events: &Sender<Event>) {
    loop {
        let mut line = Vec::new();
        let mut is_long = false;
        loop {
            let Ok(part) = input.fill_buf() else {
                let _ = events.send(Event::Closed);
                return;
            };
            if part.is_empty() {
                if !line.is_empty() {
                    let _ = events.send(Event::Line(String::from_utf8_lossy(&line).into_owned()));
                }
                let _ = events.send(Event::Closed);
                return;
            }
            let end = part.iter().position(|b| *b == b'\n');
            let taken = end.unwrap_or(part.len());
            if line.len() + taken > MAX_MESSAGE {
                is_long = true;
            } else {
                line.extend_from_slice(&part[..taken]);
            }
            input.consume(end.map_or(taken, |e| e + 1));
            if end.is_some() {
                break;
            }
        }
        let event = if is_long {
            Event::TooLong
        } else {
            Event::Line(String::from_utf8_lossy(&line).into_owned())
        };
        if events.send(event).is_err() {
            return;
        }
    }
}

/// One message is one line: the JSON never has loose line breaks.
fn send(message: &str) {
    let mut out = io::stdout().lock();
    // When the client is gone, reading its next message ends the program.
    let _ = writeln!(out, "{}", message);
    let _ = out.flush();
}

fn failure(id: &Value, why: Refusal) -> String {
    let error = json::object([
        ("code", Value::Int(why.code)),
        ("message", json::text(why.message)),
    ]);
    if !matches!(why.data, Value::Void) {
        json::set(&error, "data", why.data);
    }
    let out = json::object([("jsonrpc", json::text("2.0"))]);
    if !matches!(id, Value::Void) {
        json::set(&out, "id", id.clone());
    }
    json::set(&out, "error", error);
    json::write(&out)
}

fn success(id: &Value, era: Era, result: Value) -> String {
    if era == Era::Modern {
        json::set(&result, "resultType", json::text("complete"));
        json::set(&result, "_meta", json::object([(SERVER_KEY, server_info())]));
    }
    json::write(&json::object([
        ("jsonrpc", json::text("2.0")),
        ("id", id.clone()),
        ("result", result),
    ]))
}

fn server_info() -> Value {
    json::object([
        ("name", json::text("umbrix")),
        ("title", json::text("Umbrix")),
        ("version", json::text(env!("CARGO_PKG_VERSION"))),
    ])
}

fn capabilities() -> Value {
    let none = || json::object::<0>([]);
    json::object([("tools", none()), ("resources", none())])
}

/// A mistake of ours in one request must not leave the client without the others.
fn guarded<T>(work: impl FnOnce() -> T) -> Result<T, Refusal> {
    catch_unwind(AssertUnwindSafe(work))
        .map_err(|_| refuse(INTERNAL_ERROR, "Error interno del servidor de Umbrix"))
}

impl Server {
    /// The answer to a line, if it needs one now.
    fn attend(&mut self, line: &str) -> Option<String> {
        if line.trim().is_empty() {
            return None;
        }
        let Some(message) = json::parse(line) else {
            let why = refuse(PARSE_ERROR, "El mensaje no es JSON");
            return Some(failure(&Value::Void, why));
        };
        // Version 2025-03-26 could join several messages in a list.
        if let Value::List(_) = &message {
            let answers: Vec<String> =
                message.items().iter().take(100).filter_map(|m| self.attend_one(m)).collect();
            return (!answers.is_empty()).then(|| format!("[{}]", answers.join(",")));
        }
        self.attend_one(&message)
    }

    fn attend_one(&mut self, message: &Value) -> Option<String> {
        let id = message.at("id");
        let has_id = matches!(id, Value::Int(_) | Value::Text(_));
        let Some(method) = message.text_at("method") else {
            // An answer to something that was not asked, or nothing with sense.
            let is_answer = !matches!(message.at("result"), Value::Void)
                || !matches!(message.at("error"), Value::Void);
            let why = refuse(INVALID_REQUEST, "Falta 'method'");
            return (!is_answer).then(|| failure(if has_id { &id } else { &Value::Void }, why));
        };
        let params = message.at("params");
        if !has_id {
            if method == "notifications/cancelled" {
                let key = json::write(&params.at("requestId"));
                if let Some(cancelled) = self.running.get(&key) {
                    cancelled.store(true, Ordering::Relaxed);
                }
            }
            return None;
        }
        let era = match self.era_of(&method, &params) {
            Ok(era) => era,
            Err(why) => return Some(failure(&id, why)),
        };
        if method == "tools/call" {
            return self.call(&id, era, &params);
        }
        let result = guarded(|| self.answer(&method, &params, era)).and_then(|r| r);
        Some(match result {
            Ok(result) => success(&id, era, result),
            Err(why) => failure(&id, why),
        })
    }

    /// Each request says its version, except after an `initialize`.
    fn era_of(&self, method: &str, params: &Value) -> Result<Era, Refusal> {
        let meta = params.at("_meta");
        if let Some(version) = meta.text_at(VERSION_KEY) {
            if !MODERN.contains(&version.as_str()) {
                // The earlier ones are served too, but not with `_meta`.
                let is_legacy = LEGACY.contains(&version.as_str());
                let others = LEGACY.iter().filter(|_| !is_legacy);
                let known = MODERN.iter().chain(others).map(json::text);
                return Err(Refusal {
                    code: UNSUPPORTED_VERSION,
                    message: "Unsupported protocol version".into(),
                    data: json::object([
                        ("supported", json::list(known)),
                        ("requested", json::text(version)),
                    ]),
                });
            }
            if !matches!(meta.at(CAPABILITIES_KEY), Value::Map(_)) {
                return Err(refuse(
                    INVALID_PARAMS,
                    format!("Falta '{}' en '_meta'", CAPABILITIES_KEY),
                ));
            }
            return Ok(Era::Modern);
        }
        if method == "initialize" || method == "ping" || self.session.is_some() {
            return Ok(Era::Legacy);
        }
        Err(refuse(
            INVALID_PARAMS,
            format!(
                "Falta '{}' en '_meta'. Versiones: {}. Las anteriores ({}) empiezan con 'initialize'",
                VERSION_KEY,
                MODERN.join(", "),
                LEGACY.join(", ")
            ),
        ))
    }

    fn answer(&mut self, method: &str, params: &Value, era: Era) -> Answer {
        let cached = |out: Value| {
            if era == Era::Modern {
                json::set(&out, "ttlMs", json::int(FRESH_MS));
                json::set(&out, "cacheScope", json::text("public"));
            }
            out
        };
        match (method, era) {
            ("initialize", Era::Legacy) => {
                let asked = params.text_at("protocolVersion").unwrap_or_default();
                let agreed = LEGACY.iter().find(|v| **v == asked).unwrap_or(&LEGACY[0]);
                self.session = Some(agreed);
                Ok(json::object([
                    ("protocolVersion", json::text(agreed)),
                    ("capabilities", capabilities()),
                    ("serverInfo", server_info()),
                    ("instructions", json::text(INSTRUCTIONS)),
                ]))
            }
            ("ping", Era::Legacy) => Ok(json::object::<0>([])),
            ("server/discover", Era::Modern) => Ok(cached(json::object([
                ("supportedVersions", json::list(MODERN.iter().map(json::text))),
                ("capabilities", capabilities()),
                ("instructions", json::text(INSTRUCTIONS)),
            ]))),
            ("tools/list", _) => Ok(cached(json::object([(
                "tools",
                json::list(TOOLS.iter().map(describe)),
            )]))),
            ("resources/list", _) => Ok(cached(json::object([("resources", resources())]))),
            ("resources/templates/list", _) => {
                Ok(cached(json::object([("resourceTemplates", templates())])))
            }
            ("resources/read", _) => {
                let uri = params.text_at("uri").unwrap_or_default();
                let Some((kind, text)) = read_resource(&uri) else {
                    let code = match era {
                        Era::Modern => INVALID_PARAMS,
                        Era::Legacy => RESOURCE_NOT_FOUND,
                    };
                    return Err(Refusal {
                        code,
                        message: format!("No existe el recurso '{}'", uri),
                        data: json::object([("uri", json::text(uri))]),
                    });
                };
                let contents = json::object([
                    ("uri", json::text(uri)),
                    ("mimeType", json::text(kind)),
                    ("text", json::text(text)),
                ]);
                Ok(cached(json::object([("contents", json::list([contents]))])))
            }
            _ => Err(refuse(
                METHOD_NOT_FOUND,
                format!("Umbrix no conoce el método '{}'", method),
            )),
        }
    }

    // ---------- Tools ----------

    /// Attends `tools/call`. What runs programs answers later, from its own thread.
    fn call(&mut self, id: &Value, era: Era, params: &Value) -> Option<String> {
        let name = params.text_at("name").unwrap_or_default();
        let Some(tool) = TOOLS.iter().find(|t| t.name == name) else {
            let known: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
            let why = format!("No existe la herramienta '{}'. Hay: {}", name, known.join(", "));
            return Some(failure(id, refuse(INVALID_PARAMS, why)));
        };
        let args = params.at("arguments");
        if let Err(problem) = check_arguments(tool, &args) {
            return Some(success(id, era, Given::failure(problem).into_value()));
        }
        if !tool.runs {
            return Some(match guarded(|| self.quick(tool.name, &args)) {
                Ok(given) => success(id, era, given.unwrap_or_else(Given::failure).into_value()),
                Err(why) => failure(id, why),
            });
        }
        let key = json::write(id);
        if self.running.contains_key(&key) {
            let why = refuse(INVALID_REQUEST, "Ya hay una solicitud en marcha con ese 'id'");
            return Some(failure(id, why));
        }
        if self.running.len() >= MAX_RUNNING {
            let given = Given::failure("Ya hay varios programas en marcha. Espera a que terminen");
            return Some(success(id, era, given.into_value()));
        }
        let job = match self.prepare(tool.name, &args) {
            Ok(job) => job,
            Err(problem) => return Some(success(id, era, Given::failure(problem).into_value())),
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        self.running.insert(key.clone(), Arc::clone(&cancelled));
        let (permit, events, id) = (self.permit.clone(), self.events.clone(), key.clone());
        // The values of the runtime do not travel between threads; their text does.
        std::thread::spawn(move || {
            let id_value = json::parse(&id).unwrap_or(Value::Void);
            let message = match guarded(|| job.run(&permit, &cancelled)) {
                Ok(given) => {
                    let given = given.unwrap_or_else(Given::failure);
                    success(&id_value, era, given.into_value())
                }
                Err(why) => failure(&id_value, why),
            };
            let _ = events.send(Event::Done { key, message });
        });
        None
    }

    fn quick(&self, name: &str, args: &Value) -> Result<Given, String> {
        match name {
            "revisar" => {
                let (label, text, base) = self.program(args)?;
                let strict = args.at("estricto").is_true();
                Ok(match program::load(&label, &text, &base, strict) {
                    Ok(_) => Given {
                        data: answers::answer("check", json::list([])),
                        ..Given::text("Sin errores.")
                    },
                    Err(e) => Given {
                        data: answers::answer("check", answers::errors(&e.errors, &e.sources)),
                        ..Given::text(answers::errors_as_text(&e.errors, &e.sources))
                    },
                })
            }
            "formatear" => {
                let (label, text, _) = self.program(args)?;
                match fmt::format_source(&text) {
                    Ok(clean) => Ok(Given::text(clean)),
                    Err(mut found) => {
                        let sources = umbrix_eval::modules::Sources::new(&label, &text);
                        umbrix_eval::foreign::advise(&mut found, &sources);
                        let shown = answers::errors_as_text(&found, &sources);
                        Err(format!("Tiene errores y no se puede ordenar:\n{}", shown))
                    }
                }
            }
            "auditar" => self.audit(args),
            "buscar" => {
                let question = args.text_at("consulta").unwrap_or_default();
                let limit = args.at("limite").as_index().unwrap_or(8).clamp(1, 30);
                let found = catalog::search(&question, limit);
                if found.is_empty() {
                    return Ok(Given::text(
                        "No se encontró nada. Prueba con otras palabras, o mira la lista de módulos con 'documentacion' sin tema.",
                    ));
                }
                let shown: Vec<String> = found.iter().map(|(e, _)| e.show()).collect();
                let data = found.iter().map(|(e, _)| {
                    json::object([
                        ("nombre", json::text(&e.name)),
                        ("usar", if e.module.is_empty() { Value::Void } else { json::text(&e.module) }),
                        ("firma", json::text(&e.signature)),
                        ("descripcion", json::text(&e.about)),
                    ])
                });
                Ok(Given {
                    data: json::object([("resultados", json::list(data))]),
                    ..Given::text(shown.join("\n\n"))
                })
            }
            "documentacion" => {
                let topic = args.text_at("tema").unwrap_or_default();
                if topic.trim().is_empty() {
                    return Ok(Given::text(list_modules()));
                }
                match explicar::describe(topic.trim()) {
                    Some(text) => Ok(Given::text(text)),
                    None => {
                        let near: Vec<String> = catalog::search(&topic, 5)
                            .iter()
                            .map(|(e, _)| e.show())
                            .collect();
                        Err(if near.is_empty() {
                            format!("No se conoce '{}'", topic)
                        } else {
                            format!("No se conoce '{}'. Lo más parecido:\n\n{}", topic, near.join("\n\n"))
                        })
                    }
                }
            }
            "ejemplos" => {
                let topic = args.text_at("tema").unwrap_or_default();
                Ok(Given::text(guide::examples(&topic)))
            }
            "explicar_error" => {
                let code = args.text_at("codigo").unwrap_or_default();
                match explicar::page(code.trim()) {
                    Some(page) => Ok(Given {
                        data: page.data(),
                        ..Given::text(page.show())
                    }),
                    None => Err(format!("No existe el error '{}'", code)),
                }
            }
            "explicar_programa" => {
                let (label, text, base) = self.program(args)?;
                explicar::explain_text(&label, &text, &base).map(Given::text)
            }
            _ => Err("Herramienta sin implementar".into()),
        }
    }

    /// The program that the arguments speak about: how to call it, its text and the folder
    /// where its modules are.
    fn program(&self, args: &Value) -> Result<(String, String, PathBuf), String> {
        let (label, text, base) = match (args.text_at("codigo"), args.text_at("archivo")) {
            (Some(code), None) => ("programa.urx".to_string(), code, self.root.clone()),
            (None, Some(file)) => {
                let path = self.inside(&file)?;
                let is_program = path.extension().is_some_and(|e| e == "urx");
                let size = std::fs::metadata(&path).ok().filter(|m| m.is_file()).map(|m| m.len());
                if !is_program || size.is_none_or(|s| s > MAX_CODE as u64) {
                    return Err(format!("'{}' no es un programa .urx, o es demasiado largo", file));
                }
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("No se pudo leer '{}': {}", file, e))?;
                let base = path.parent().unwrap_or(&self.root).to_path_buf();
                (program::shown_path(&path.to_string_lossy()), text, base)
            }
            _ => return Err("Da 'codigo' o 'archivo', uno de los dos".into()),
        };
        if text.len() > MAX_CODE {
            return Err("El programa es demasiado largo".into());
        }
        if !contained::stays_inside(&label, &text, &base, &self.root) {
            return Err("El programa importa archivos que no son .urx o están fuera de la carpeta del servidor".into());
        }
        Ok((label, text, base))
    }

    fn audit(&self, args: &Value) -> Result<Given, String> {
        let mut temporary = None;
        let target = match (args.text_at("codigo"), args.text_at("archivo")) {
            (Some(_), None) => {
                let (_, text, _) = self.program(args)?;
                let folder = Folder::new()?;
                let file = folder.path.join("programa.urx");
                std::fs::write(&file, text).map_err(|e| e.to_string())?;
                temporary = Some(folder);
                file
            }
            (None, Some(name)) => {
                let target = self.inside(&name)?;
                let mut files = Vec::new();
                if target.is_dir() {
                    program::find_programs(&target, &mut files);
                } else {
                    files.push(target.clone());
                }
                if files.len() > MAX_AUDITED {
                    return Err(format!("Son más de {} programas: pide una carpeta más pequeña", MAX_AUDITED));
                }
                for file in &files {
                    let shown = file.strip_prefix(&self.root).unwrap_or(file).to_string_lossy();
                    self.program(&json::object([("archivo", json::text(&shown))]))
                        .map_err(|e| format!("{}: {}", shown, e))?;
                }
                target
            }
            _ => return Err("Da 'codigo' o 'archivo', uno de los dos".into()),
        };
        let (mut shown, mut data) = audit::look_into(&target)?;
        if let Some(folder) = &temporary {
            // The person never saw that file.
            let whole = program::shown_path(&folder.path.join("programa.urx").to_string_lossy());
            shown = shown.replace(&whole, "programa.urx");
            data = data.replace(json::write(&json::text(&whole)).trim_matches('"'), "programa.urx");
        }
        Ok(Given {
            data: json::parse(&data).unwrap_or(Value::Void),
            ..Given::text(shown.trim_end())
        })
    }

    /// A path of the client, only if it does not leave the folder of the server.
    fn inside(&self, path: &str) -> Result<PathBuf, String> {
        let full = self
            .root
            .join(path)
            .canonicalize()
            .map_err(|_| format!("No existe '{}' en la carpeta del servidor", path))?;
        if !full.starts_with(&self.root) {
            return Err(format!("'{}' está fuera de la carpeta del servidor", path));
        }
        Ok(full)
    }

    fn prepare(&self, tool: &str, args: &Value) -> Result<Job, String> {
        let seconds = args.at("segundos").as_index().map_or(DEFAULT_SECONDS, |n| n as u64);
        let is_test = tool == "probar";
        let mut temporary = None;
        let files = match (args.text_at("codigo"), args.text_at("archivo")) {
            (Some(code), None) => {
                if code.len() > MAX_CODE {
                    return Err("El programa es demasiado largo".into());
                }
                let folder = Folder::new()?;
                let file = folder.path.join("programa.urx");
                std::fs::write(&file, code).map_err(|e| e.to_string())?;
                temporary = Some(folder);
                vec![file]
            }
            (None, Some(name)) => {
                let path = self.inside(&name)?;
                if is_test {
                    testing::tests_in(&path)
                } else if path.is_file() && path.extension().is_some_and(|e| e == "urx") {
                    vec![path]
                } else {
                    return Err(format!("'{}' no es un programa .urx", name));
                }
            }
            _ => return Err("Da 'codigo' o 'archivo', uno de los dos".into()),
        };
        if files.is_empty() {
            return Err("Ahí no hay pruebas. Van en una carpeta 'tests' o se llaman algo_test.urx".into());
        }
        let folder = temporary.as_ref().map_or(self.root.clone(), |t| t.path.clone());
        let input = args.text_at("entrada").unwrap_or_default();
        let given = args.at("argumentos").items();
        let requests = files.into_iter().take(MAX_TEST_FILES).map(|file| Request {
            file,
            folder: folder.clone(),
            args: given.iter().filter_map(Json::as_text).collect(),
            input: input.clone(),
            seconds,
        });
        Ok(Job {
            requests: requests.collect(),
            is_test,
            _temporary: temporary,
        })
    }
}

/// Programs to run, away from the thread that attends the client.
struct Job {
    requests: Vec<Request>,
    is_test: bool,
    /// Its folder is removed when the job ends.
    _temporary: Option<Folder>,
}

impl Job {
    fn run(&self, permit: &Permit, cancelled: &Arc<AtomicBool>) -> Result<Given, String> {
        let mut parts = Vec::new();
        let mut data = Vec::new();
        for request in &self.requests {
            if cancelled.load(Ordering::Relaxed) {
                return Err("Cancelado".into());
            }
            let outcome = contained::run(request, permit, cancelled)?;
            let (shown, value) = self.describe(request, outcome);
            parts.push(shown);
            data.push(value);
        }
        if !self.is_test {
            return Ok(Given {
                data: data.remove(0),
                ..Given::text(parts.remove(0))
            });
        }
        let good = data.iter().filter(|d| d.at("ok").is_true()).count();
        parts.push(format!("{} archivo(s): {} correctos, {} con fallas", data.len(), good, data.len() - good));
        Ok(Given {
            data: json::object([
                ("ok", Value::Bool(good == data.len())),
                ("archivos", json::list(data)),
            ]),
            ..Given::text(parts.join("\n\n"))
        })
    }

    fn describe(&self, request: &Request, outcome: contained::Outcome) -> (String, Value) {
        // The answer of `run --json` is the last line, unless the program was stopped.
        let mut errors = outcome.errors.trim_end();
        let mut answer = Value::Void;
        let (before, last) = errors.rsplit_once('\n').unwrap_or(("", errors));
        if last.starts_with("{\"esquema\"") {
            answer = json::parse(last).unwrap_or(Value::Void);
            errors = before.trim_end();
        }
        let ending = match outcome.code {
            Some(0) => "Terminó bien.".to_string(),
            Some(code) => format!("Terminó con código {}.", code),
            None if outcome.is_cut => "Se detuvo: mostraba demasiado texto.".to_string(),
            None => format!("Se detuvo: tardó más de {} segundos.", request.seconds),
        };
        let mut out = String::new();
        if self.is_test {
            let name = request.file.strip_prefix(&request.folder).unwrap_or(&request.file);
            out.push_str(&format!("== {} ==\n", name.display()));
        }
        out.push_str(&ending);
        if !outcome.output.trim().is_empty() {
            out.push_str(&format!("\n\nMostró:\n{}", outcome.output.trim_end()));
        }
        for e in answer.at("errores").items() {
            let place = e.at("linea").as_index().map_or(String::new(), |line| {
                let column = e.at("columna").as_index().unwrap_or(1);
                format!(" (línea {}, columna {})", line, column)
            });
            out.push_str(&format!(
                "\n\n{} [{}]{}: {}",
                e.text_at("clase").unwrap_or_default(),
                e.text_at("codigo").unwrap_or_default(),
                place,
                e.text_at("mensaje").unwrap_or_default()
            ));
            if let Some(hint) = e.text_at("ayuda") {
                out.push_str(&format!("\n  ayuda: {}", hint));
            }
            for fix in e.at("arreglos").items() {
                out.push_str(&format!("\n  arreglo: {}", fix.text_at("titulo").unwrap_or_default()));
            }
        }
        if !errors.is_empty() {
            out.push_str(&format!("\n\nErrores:\n{}", errors));
        }
        let value = json::object([
            ("ok", Value::Bool(outcome.code == Some(0))),
            (
                "codigo_salida",
                outcome.code.map_or(Value::Void, |c| Value::Int(c.into())),
            ),
            ("detenido", Value::Bool(outcome.code.is_none())),
            ("segundos", Value::Float((outcome.seconds * 1000.0).round() / 1000.0)),
            ("salida", json::text(&outcome.output)),
            ("errores", json::list(answer.at("errores").items())),
        ]);
        (out, value)
    }
}

fn schema_of(tool: &Tool) -> Value {
    json::parse(&tool.schema.replace("@CODE@", CODE)).expect("the schemas are JSON")
}

fn describe(tool: &Tool) -> Value {
    let annotations = json::object([
        ("title", json::text(tool.title)),
        ("readOnlyHint", Value::Bool(!tool.runs)),
        ("openWorldHint", Value::Bool(tool.runs)),
    ]);
    if tool.runs {
        json::set(&annotations, "destructiveHint", Value::Bool(true));
    }
    json::object([
        ("name", json::text(tool.name)),
        ("title", json::text(tool.title)),
        ("description", json::text(tool.description)),
        ("inputSchema", schema_of(tool)),
        ("annotations", annotations),
    ])
}

/// What does not follow the schema of the tool, said so that the assistant can correct it.
fn check_arguments(tool: &Tool, args: &Value) -> Result<(), String> {
    let given: Vec<(String, Value)> = match args {
        Value::Void => Vec::new(),
        Value::Map(m) => m.borrow().iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
        _ => return Err("Los argumentos van en un objeto".into()),
    };
    let schema = schema_of(tool);
    let known = schema.at("properties");
    for (name, value) in &given {
        let expected = known.at(name).text_at("type");
        let fits = match (expected.as_deref(), value) {
            (None, _) => return Err(format!("'{}' no tiene el argumento '{}'", tool.name, name)),
            (Some("string"), Value::Text(_)) | (Some("boolean"), Value::Bool(_)) => true,
            (Some("integer"), v) => v.as_index().is_some_and(|n| {
                let limit = |key| known.at(name).at(key).as_index();
                limit("minimum").is_none_or(|m| n >= m) && limit("maximum").is_none_or(|m| n <= m)
            }),
            (Some("array"), Value::List(items)) => {
                items.borrow().iter().all(|v| matches!(v, Value::Text(_)))
            }
            _ => false,
        };
        if !fits {
            return Err(format!(
                "El argumento '{}' no es válido: {}",
                name,
                json::write(&known.at(name))
            ));
        }
    }
    for name in schema.at("required").items().iter().filter_map(Json::as_text) {
        if !given.iter().any(|(n, _)| *n == name) {
            return Err(format!("Falta el argumento '{}'", name));
        }
    }
    Ok(())
}

// ---------- Resources ----------

const REFERENCE: &str = include_str!("../../../docs/UMBRIX_SPEC.md");

fn list_modules() -> String {
    let mut out = String::from("Módulos de la librería (se importan con usar \"std/...\"):\n");
    for module in catalog::modules() {
        let about = module.about.lines().next().unwrap_or_default();
        out.push_str(&format!("\n- {}: {}", module.path, about));
    }
    out
}

fn resource(uri: &str, name: &str, title: &str, about: &str) -> Value {
    json::object([
        ("uri", json::text(uri)),
        ("name", json::text(name)),
        ("title", json::text(title)),
        ("description", json::text(about)),
        ("mimeType", json::text("text/markdown")),
    ])
}

fn resources() -> Value {
    let mut out = vec![
        resource(
            "umbrix://guia",
            "guia",
            "Guía de Umbrix para asistentes",
            "Todo el lenguaje en pocas páginas, con sus trampas y ejemplos probados. Léela antes de escribir Umbrix.",
        ),
        resource(
            "umbrix://referencia",
            "referencia",
            "Referencia del lenguaje",
            "Qué es un programa válido y qué significa, con la gramática.",
        ),
        resource(
            "umbrix://errores",
            "errores",
            "Los errores de Umbrix",
            "Cada código de error con su ejemplo malo y el correcto.",
        ),
        resource(
            "umbrix://modulos",
            "modulos",
            "Módulos de la librería",
            "La lista de los módulos de std y para qué sirve cada uno.",
        ),
    ];
    for module in catalog::modules() {
        let about = module.about.lines().next().unwrap_or_default();
        let uri = format!("umbrix://{}", module.path);
        out.push(resource(&uri, &module.path, &module.path, about));
    }
    json::list(out)
}

fn templates() -> Value {
    let template = |uri: &str, name: &str, about: &str| {
        json::object([
            ("uriTemplate", json::text(uri)),
            ("name", json::text(name)),
            ("description", json::text(about)),
            ("mimeType", json::text("text/markdown")),
        ])
    };
    json::list([
        template("umbrix://std/{modulo}", "modulo", "Lo que ofrece un módulo de la librería"),
        template("umbrix://error/{codigo}", "error", "La explicación de un error, como U0301"),
    ])
}

/// The kind and the text of a resource.
fn read_resource(uri: &str) -> Option<(&'static str, String)> {
    let path = uri.strip_prefix("umbrix://")?;
    let text = match path {
        "guia" => guide::full(),
        "referencia" => REFERENCE.to_string(),
        "errores" => explicar::BOOK.to_string(),
        "modulos" => list_modules(),
        _ => match path.strip_prefix("error/") {
            Some(code) => explicar::page(code)?.show(),
            None => catalog::module(path.strip_prefix("std/").map(|_| path)?)?.show(),
        },
    };
    Some(("text/markdown", text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schemas_are_json_and_their_names_are_valid() {
        for tool in TOOLS {
            assert_eq!(schema_of(tool).text_at("type").as_deref(), Some("object"));
            assert!(tool.name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
        }
    }

    #[test]
    fn long_lines_do_not_fill_the_memory() {
        let (events, received) = mpsc::channel();
        let mut input = vec![b'x'; MAX_MESSAGE + 10];
        input.extend(b"\n{}\nfin");
        read_lines(&input[..], &events);
        let seen: Vec<Event> = received.try_iter().collect();
        assert!(matches!(seen[0], Event::TooLong));
        assert!(matches!(&seen[1], Event::Line(l) if l == "{}"));
        assert!(matches!(&seen[2], Event::Line(l) if l == "fin"));
        assert!(matches!(seen[3], Event::Closed));
    }
}
