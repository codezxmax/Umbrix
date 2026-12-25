//! Runs the web server for an Umbrix program: turns requests into calls to its actions.

use crate::exec::{fail, Res};
use crate::multipart::{self, Folder};
use crate::server::{self, Request, Response};
use crate::value::Value;
use crate::value_map::ValueMap;
use crate::websocket::{self, Message, Socket};
use crate::{permissions, stdlib, Canvas, Interpreter, Seed, CANVAS_HOOK, EXIT_HOOK, SPAWN_STACK};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use umbrix_ast::Span;

impl Interpreter {
    pub(crate) fn serve_http(&mut self, args: &[Value], span: Span) -> Res<Value> {
        let Some(Value::Int(port)) = args.first() else {
            return Err(fail("web.serve(puerto, handler_o_rutas) espera un puerto entero como primer argumento",
                span,
            ));
        };
        let Some(handler_or_routes) = args.get(1).cloned() else {
            return Err(fail("web.serve(puerto, handler_o_rutas) espera un handler o mapa de rutas",
                span,
            ));
        };

        let options = server_options(args.get(2)).map_err(|e| fail(e, span))?;
        let port = u16::try_from(*port)
            .map_err(|_| fail(format!("El puerto {} no existe: va de 0 a 65535", port), span))?;
        let addr = SocketAddr::new(options.address, port);
        permissions::may_serve(addr).map_err(|r| Box::new(r.at(span)))?;
        let listener = TcpListener::bind(addr).map_err(|e| {
            fail(format!("No se pudo abrir el servidor en {}: {}", addr, e),
                span,
            )
        })?;
        self.emit_line(&format!("Servidor Umbrix escuchando en http://{}", addr));

        let server = server::start(listener, options.server, options.workers > 0);
        if let Some(requests) = server.requests {
            let seed = Arc::new(self.seed(&handler_or_routes));
            for _ in 0..options.workers {
                let (seed, requests) = (Arc::clone(&seed), requests.clone());
                thread::Builder::new()
                    .stack_size(SPAWN_STACK)
                    .spawn(move || {
                        // A worker that breaks leaves its place to a new one.
                        while catch_unwind(AssertUnwindSafe(|| work(&seed, &requests, span))).is_err() {}
                    })
                    .map_err(|e| fail(format!("No se pudo iniciar un obrero: {}", e), span))?;
            }
        }
        server.inbox.attend(&mut Site::new(self, handler_or_routes, span));
        Ok(Value::Void)
    }

    /// `lienzo.abrir`: the drawing happens in a page made from this same program, so here
    /// the program ends once that page is closed.
    pub(crate) fn open_canvas(&mut self, args: &[Value], span: Span) -> Res<Value> {
        let hook = CANVAS_HOOK.get().filter(|_| self.captured_output.is_none());
        let (Some(hook), Some((name, code))) = (hook, self.sources.get(0)) else {
            return Err(fail("Los dibujos necesitan un navegador: usa 'umbrix build --web programa.urx'",
                span,
            ));
        };
        hook(Canvas {
            name,
            code,
            base_dir: &self.base_dir,
            width: stdlib::num_arg(args, 0, "lienzo.abrir", span)? as i64,
            height: stdlib::num_arg(args, 1, "lienzo.abrir", span)? as i64,
        })
        .map_err(|e| fail(e, span))?;
        self.exit(&[], span)
    }

    pub(crate) fn exit(&mut self, args: &[Value], span: Span) -> Res<Value> {
        let code = match args.first() {
            None => 0,
            Some(_) => stdlib::num_arg(args, 0, "os.exit", span)? as i32,
        };
        // An embedded interpreter must never take its host process down.
        if self.captured_output.is_some() {
            return Err(fail(format!("El programa terminó con código {}", code),
                span,
            ));
        }
        let _ = io::stdout().flush();
        self.finish();
        // If a library is what is running, its process ends on its own.
        let _ = self.close_bridges(None);
        if let Some(hook) = EXIT_HOOK.get() {
            hook();
        }
        std::process::exit(code)
    }
}

/// Answers requests with a copy of the program.
fn work(seed: &Seed, requests: &server::Inbox, span: Span) {
    let (mut program, target) = seed.wake();
    requests.attend(&mut Site::new(&mut program, target, span));
}

struct ServeOptions {
    server: server::Options,
    address: IpAddr,
    /// How many copies of the program answer. Zero is the program itself, one at a time.
    workers: i64,
}

/// The last argument of `web.serve`.
fn server_options(given: Option<&Value>) -> Result<ServeOptions, String> {
    let mut out = ServeOptions {
        server: server::Options::default(),
        address: Ipv4Addr::LOCALHOST.into(),
        workers: 0,
    };
    let options = match given {
        None => return Ok(out),
        Some(Value::Map(options)) => options.borrow(),
        Some(_) => {
            return Err("Las opciones de web.serve() deben ser un mapa, por ejemplo { cors: \"*\" }".into())
        }
    };
    const KNOWN: [&str; 7] =
        ["cors", "proxy", "solo_local", "obreros", "max_mb", "direccion", "cabeceras"];
    if let Some((unknown, _)) = options.iter().find(|(k, _)| !KNOWN.contains(&k.as_str())) {
        return Err(format!(
            "web.serve() no tiene la opción '{}'. Tiene: {}",
            unknown,
            KNOWN.join(", ")
        ));
    }
    out.server.cors.origins = match options.get("cors") {
        None => Vec::new(),
        Some(Value::List(l)) => l.borrow().iter().map(|v| v.to_string()).collect(),
        Some(v) => vec![v.to_string()],
    };
    let flag = |name: &str| match options.get(name) {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("La opción '{}' de web.serve() es verdadero o falso", name)),
    };
    out.server.headers = match options.get("cabeceras") {
        None => Vec::new(),
        Some(Value::Map(m)) => {
            m.borrow().iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
        }
        Some(_) => {
            return Err("La opción 'cabeceras' de web.serve() es un mapa: { \"X-Frame-Options\": \"DENY\" }".into())
        }
    };
    out.server.behind_proxy = flag("proxy")?;
    out.server.local_only = flag("solo_local")?;
    let number = |name: &str, most: i64| match options.get(name) {
        None => Ok(None),
        Some(Value::Int(n)) if (1..=most).contains(n) => Ok(Some(*n)),
        Some(_) => Err(format!("La opción '{}' de web.serve() va de 1 a {}", name, most)),
    };
    out.workers = number("obreros", 64)?.unwrap_or(0);
    if let Some(mb) = number("max_mb", 1024)? {
        out.server.max_body = mb as usize * 1024 * 1024;
    }
    if let Some(address) = options.get("direccion") {
        out.address = address.to_string().parse().map_err(|_| {
            format!("La opción 'direccion' de web.serve() debe ser como \"0.0.0.0\", no \"{}\"", address)
        })?;
    }
    Ok(out)
}

/// The program behind a server.
struct Site<'p> {
    program: &'p mut Interpreter,
    /// An action for everything, or a map of routes.
    target: Value,
    /// For each open WebSocket, what its route does and the value that stands for it.
    sockets: HashMap<i64, (Value, Value)>,
    span: Span,
}

impl<'p> Site<'p> {
    fn new(program: &'p mut Interpreter, target: Value, span: Span) -> Self {
        Self {
            program,
            target,
            sockets: HashMap::new(),
            span,
        }
    }

    fn failure(&self, error: &umbrix_ast::Diagnostic) -> Response {
        eprint!("{}", self.program.format_error(error));
        // The message may say names of files or pieces of a query.
        Response::text(500, "500 Error interno. El detalle está en la consola del servidor.")
    }

    /// Calls what the route of a WebSocket has for an event, if anything.
    fn react(&mut self, route: &Value, event: [&str; 2], args: Vec<Value>) -> Res<Value> {
        let action = match route {
            Value::Map(m) => {
                let m = m.borrow();
                event.iter().find_map(|name| m.get(name).cloned())
            }
            // A lone action receives the messages.
            other => (event[0] == "mensaje").then(|| other.clone()),
        };
        match action {
            Some(action) => self.program.invoke_value(&action, args, self.span),
            None => Ok(Value::Void),
        }
    }
}

impl server::Handler for Site<'_> {
    fn request(&mut self, req: Request) -> Response {
        let (path, query) = parse_path_and_query(&req.target);
        let route = match &self.target {
            Value::Map(routes) => find_route(&routes.borrow(), &req.method, &path),
            action => Some((action.clone(), ValueMap::new())),
        };
        let Some((handler, params)) = route else {
            return Response::text(
                404,
                format!("404 Ruta no encontrada: {} {}", req.method, path),
            );
        };
        let mut value = request_value(&req, path, query, params);
        let sent = match Sent::read(&req) {
            Ok(sent) => sent,
            Err(refusal) => return refusal,
        };
        value.insert("body", Value::text(sent.body));
        value.insert("form", Value::map(sent.form));
        value.insert("files", Value::list(sent.files));
        // Until the program has answered.
        let _folder = sent.folder;
        let args = vec![Value::map(value)];
        match self.program.invoke_value(&handler, args, self.span) {
            Ok(Value::Map(m)) if stdlib::is_web_response(&m.borrow()) => {
                build_response(&m.borrow())
            }
            Ok(v) => Response::text(200, v.to_string()),
            Err(e) => self.failure(&e),
        }
    }

    fn open(&mut self, req: Request, socket: &Socket) -> Option<Response> {
        let (path, query) = parse_path_and_query(&req.target);
        let route = match &self.target {
            Value::Map(routes) => find_with_method(&routes.borrow(), &["WS"], &path),
            _ => None,
        };
        let Some((route, params)) = route else {
            return Some(Response::text(
                404,
                format!("404 Aquí no hay ningún WebSocket: {}", path),
            ));
        };
        let mut value = request_value(&req, path, query, params);
        value.insert("id", Value::Int(socket.id));
        value.insert("datos", Value::map(ValueMap::new()));
        let value = Value::map(value);
        let refusal = match self.react(&route, ["abrir", "open"], vec![value.clone()]) {
            Ok(Value::Bool(false)) => Response::text(403, "403 Conexión rechazada"),
            Ok(Value::Map(m)) if stdlib::is_web_response(&m.borrow()) => {
                build_response(&m.borrow())
            }
            Ok(_) => {
                self.sockets.insert(socket.id, (route, value));
                return None;
            }
            Err(e) => self.failure(&e),
        };
        Some(refusal)
    }

    fn message(&mut self, id: i64, message: Message) {
        let Some((route, socket)) = self.sockets.get(&id).cloned() else {
            return;
        };
        let message = match message {
            Message::Text(s) => Value::text(s),
            Message::Binary(b) => {
                Value::list(b.into_iter().map(|b| Value::Int(b.into())).collect())
            }
        };
        if let Err(e) = self.react(&route, ["mensaje", "message"], vec![socket, message]) {
            self.failure(&e);
        }
    }

    fn closed(&mut self, id: i64) {
        let Some((route, socket)) = self.sockets.remove(&id) else {
            return;
        };
        if let Err(e) = self.react(&route, ["cerrar", "close"], vec![socket]) {
            self.failure(&e);
        }
    }
}

/// What a request brings, read according to how it was sent.
#[derive(Default)]
struct Sent {
    body: String,
    /// What was written in a form.
    form: ValueMap,
    files: Vec<Value>,
    folder: Option<Folder>,
}

impl Sent {
    fn read(req: &Request) -> Result<Self, Response> {
        let mut out = Self::default();
        let Some(parts) = multipart::parts(req) else {
            out.body = String::from_utf8_lossy(&req.body).into_owned();
            let kind = req.header("content-type").unwrap_or_default();
            if kind.to_ascii_lowercase().starts_with("application/x-www-form-urlencoded") {
                out.form = parse_form(&out.body);
            }
            return Ok(out);
        };
        let parts =
            parts.map_err(|e| Response::text(400, format!("400 El formulario {}", e)))?;
        let unsaved = |e: io::Error| {
            eprintln!("No se pudo guardar un archivo recibido: {}", e);
            Response::text(500, "500 No se pudo guardar el archivo")
        };
        for part in parts {
            let Some(name) = &part.file else {
                let text = String::from_utf8_lossy(part.data).into_owned();
                out.form.insert(part.field, Value::text(text));
                continue;
            };
            // An empty field for files also comes, without a name.
            if name.is_empty() && part.data.is_empty() {
                continue;
            }
            let folder = match &mut out.folder {
                Some(folder) => folder,
                empty => empty.insert(Folder::new().map_err(unsaved)?),
            };
            let path = folder.save(out.files.len(), &part).map_err(unsaved)?;
            out.files.push(Value::map(ValueMap::from([
                ("field", Value::text(part.field.clone())),
                ("name", Value::text(name.clone())),
                ("type", Value::text(part.kind.clone())),
                ("size", Value::Int(part.data.len() as i64)),
                ("path", Value::text(path.to_string_lossy().into_owned())),
            ])));
        }
        Ok(out)
    }
}

/// What the program sees of a request, except what it brings.
fn request_value(req: &Request, path: String, query: ValueMap, params: ValueMap) -> ValueMap {
    let mut headers = ValueMap::new();
    for (name, value) in &req.headers {
        match headers.get_mut(name) {
            Some(Value::Text(prev)) => {
                let sep = if name == "cookie" { "; " } else { ", " };
                prev.push_str(sep);
                prev.push_str(value);
            }
            _ => headers.insert(name.clone(), Value::text(value.clone())),
        }
    }
    let cookies: ValueMap = headers
        .get("cookie")
        .map(|v| v.to_string())
        .unwrap_or_default()
        .split(';')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), Value::text(v.trim().to_string())))
        .collect();
    ValueMap::from([
        ("method", Value::text(req.method.clone())),
        ("path", Value::text(path)),
        ("query", Value::map(query)),
        ("params", Value::map(params)),
        ("headers", Value::map(headers)),
        ("cookies", Value::map(cookies)),
        ("ip", Value::text(req.ip.clone())),
    ])
}

/// The connection meant by the first argument of `web.send` and `web.close`: the value its
/// route received, or just its number.
fn socket_id(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Int(id) => Some(*id),
        Value::Map(m) => match m.borrow().get("id") {
            Some(Value::Int(id)) => Some(*id),
            _ => None,
        },
        _ => None,
    }
}

/// `web.send(conexion, mensaje)`. Gives false when the connection is already closed.
pub(crate) fn send(args: &[Value], span: Span) -> Result<Value, umbrix_ast::Diagnostic> {
    let (Some(id), Some(message)) = (socket_id(args.first()), args.get(1)) else {
        return Err(*fail("web.send(conexion, mensaje) espera la conexión que recibió la ruta 'WS'", span));
    };
    let text = match message {
        Value::Text(s) => s.to_string(),
        other => stdlib::to_json(other, span)?,
    };
    let sent = websocket::find(id).is_some_and(|s| s.send(&Message::Text(text)));
    Ok(Value::Bool(sent))
}

/// `web.close(conexion [, codigo [, motivo]])`
pub(crate) fn close(args: &[Value], span: Span) -> Result<Value, umbrix_ast::Diagnostic> {
    let Some(id) = socket_id(args.first()) else {
        return Err(*fail("web.close(conexion) espera la conexión que recibió la ruta 'WS'", span));
    };
    let code = match args.get(1) {
        None => 1000,
        // The other codes have a meaning that only the protocol itself may give.
        Some(Value::Int(n @ (1000 | 1001 | 1008 | 1011 | 3000..=4999))) => *n as u16,
        Some(_) => {
            return Err(*fail("El código de cierre debe ser 1000 o estar entre 3000 y 4999", span))
        }
    };
    let reason = args.get(2).map(|v| v.to_string()).unwrap_or_default();
    if let Some(socket) = websocket::find(id) {
        socket.close(code, &reason);
    }
    Ok(Value::Void)
}

/// Chooses the handler for a request: the exact route first, then the ones with
/// parameters in the order they were declared, and finally `*`.
fn find_route(routes: &ValueMap, method: &str, path: &str) -> Option<(Value, ValueMap)> {
    let methods: &[&str] = match method {
        "HEAD" => &["HEAD", "GET"],
        _ => &[method],
    };
    let exact = methods
        .iter()
        .find_map(|m| routes.get(&format!("{} {}", m, path)))
        .or_else(|| routes.get(path));
    if let Some(handler) = exact {
        return Some((handler.clone(), ValueMap::new()));
    }
    let with_params = |(key, handler): (&crate::Text, &Value)| {
        let any_method = key.starts_with('/').then_some(key.as_str());
        let pattern = any_method.or_else(|| pattern_for(key, methods))?;
        Some((handler.clone(), path_params(pattern, path)?))
    };
    routes
        .iter()
        .find_map(with_params)
        .or_else(|| Some((routes.get("*")?.clone(), ValueMap::new())))
}

/// `/usuarios/:id` from `GET /usuarios/:id`, if it is for one of these methods.
fn pattern_for<'k>(key: &'k str, methods: &[&str]) -> Option<&'k str> {
    let (method, pattern) = key.split_once(' ')?;
    methods.contains(&method).then_some(pattern)
}

fn path_params(pattern: &str, path: &str) -> Option<ValueMap> {
    let params = server::match_path(pattern, path)?;
    Some(
        params
            .into_iter()
            .map(|(k, v)| (k, Value::text(server::percent_decode(&v))))
            .collect(),
    )
}

/// Like `find_route`, but only among the routes that name the method.
fn find_with_method(routes: &ValueMap, methods: &[&str], path: &str) -> Option<(Value, ValueMap)> {
    routes.iter().find_map(|(key, handler)| {
        let pattern = pattern_for(key, methods)?;
        Some((handler.clone(), path_params(pattern, path)?))
    })
}

/// Turns the map returned by `web.html`, `web.json`, etc. into an HTTP response.
fn build_response(m: &ValueMap) -> Response {
    let mut status = match m.get("status") {
        Some(Value::Int(c)) => *c,
        _ => 200,
    };
    let mut content_type = m
        .get("content_type")
        .map(|v| v.to_string())
        .unwrap_or_else(|| "text/plain; charset=utf-8".to_string());
    let body = match m.get("file") {
        Some(path) => read_streamed(&path.to_string()).unwrap_or_else(|| {
            status = 404;
            content_type = "text/plain; charset=utf-8".to_string();
            b"404 Archivo no disponible".to_vec()
        }),
        None => match m.get("body") {
            // A PDF or an image made on the spot.
            Some(Value::Bytes(b)) => b.borrow().clone(),
            other => other.map(|v| v.to_string()).unwrap_or_default().into_bytes(),
        },
    };
    let mut headers = Vec::new();
    if let Some(Value::Map(extra)) = m.get("headers") {
        for (k, v) in extra.borrow().iter() {
            match v {
                Value::List(items) => headers.extend(
                    items
                        .borrow()
                        .iter()
                        .map(|item| (k.to_string(), item.to_string())),
                ),
                single => headers.push((k.to_string(), single.to_string())),
            }
        }
    }
    if !headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
    {
        headers.push(("Content-Type".to_string(), content_type));
    }
    Response {
        status,
        headers,
        body,
    }
}

/// The file of a `web.file`. The program could have changed which one after making it.
fn read_streamed(path: &str) -> Option<Vec<u8>> {
    let _turn = permissions::files_turn();
    if !permissions::may_read(Path::new(path)) {
        return None;
    }
    fs::read(path).ok()
}

fn parse_path_and_query(raw: &str) -> (String, ValueMap) {
    match raw.split_once('?') {
        Some((path, query)) => (path.to_string(), parse_form(query)),
        None => (raw.to_string(), ValueMap::new()),
    }
}

/// Reads `a=1&b=dos+palabras`, the format of query strings and HTML forms.
pub(crate) fn parse_form(text: &str) -> ValueMap {
    text.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (url_decode(k), Value::text(url_decode(v)))
        })
        .collect()
}

fn url_decode(s: &str) -> String {
    server::percent_decode(&s.replace('+', " "))
}
