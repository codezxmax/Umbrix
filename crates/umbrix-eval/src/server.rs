//! Minimal HTTP/1.1 front end for `web.serve`.
//!
//! Each connection is read and written on its own thread with time and size limits,
//! while the program answers one request at a time, so a slow or idle client never blocks
//! the others. A program may also have several workers, each with its own copy of it, that
//! share the requests. WebSockets always belong to the program that opened the server: their
//! threads only read and write, and what they receive waits for its turn.

use crate::websocket::{self, Message, Socket};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const MAX_CONNECTIONS: usize = 256;
/// Counted apart: they stay open for hours and must not leave the pages without room.
const MAX_SOCKETS: usize = 1024;
const MAX_HEADER_BYTES: usize = 64 * 1024;
/// Without `Options::max_body`.
const MAX_BODY_BYTES: usize = 10 * 1024 * 1024;
/// Memory for what clients are sending, together, if it is enough for two of the longest
/// ones. The small things do not count, so a form always gets through.
const MAX_INCOMING: usize = 128 * 1024 * 1024;
const SMALL: usize = 64 * 1024;
/// Longest silence of a client in the middle of something.
const IO_TIMEOUT: Duration = Duration::from_secs(15);
/// For a whole request to arrive, however slowly: a fixed part, plus a second for each of
/// these bytes.
const REQUEST_DEADLINE: Duration = Duration::from_secs(60);
const SLOWEST_WRITER: u64 = 256 * 1024;
/// For a whole answer to leave: a fixed part, plus a second for each of these bytes.
const RESPONSE_DEADLINE: Duration = Duration::from_secs(30);
const SLOWEST_READER: u64 = 16 * 1024;

#[derive(Debug)]
pub struct Request {
    pub method: String,
    pub target: String,
    /// Names in lower case, in arrival order.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Address of the client. With `Options::behind_proxy`, the one that the proxy saw.
    pub ip: String,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: i64,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(status: i64, body: impl Into<String>) -> Self {
        Self {
            status,
            headers: vec![(
                "Content-Type".into(),
                "text/plain; charset=utf-8".to_string(),
            )],
            body: body.into().into_bytes(),
        }
    }
}

/// Origins allowed to call the server from another web page. None by default.
#[derive(Debug, Clone, Default)]
pub struct Cors {
    pub origins: Vec<String>,
}

impl Cors {
    fn headers_for(&self, req: &Request) -> Vec<(String, String)> {
        let origin = req.header("origin").unwrap_or("");
        let allowed = if self.origins.iter().any(|o| o == "*") {
            "*"
        } else if !origin.is_empty() && self.origins.iter().any(|o| o == origin) {
            origin
        } else {
            return Vec::new();
        };
        let mut out = vec![
            ("Access-Control-Allow-Origin".to_string(), allowed.to_string()),
            (
                "Access-Control-Allow-Methods".to_string(),
                "GET, POST, PUT, PATCH, DELETE, OPTIONS".to_string(),
            ),
            (
                "Access-Control-Allow-Headers".to_string(),
                "Content-Type, Authorization".to_string(),
            ),
        ];
        if allowed != "*" {
            out.push(("Vary".into(), "Origin".into()));
        }
        out
    }

    /// True for a state-changing request sent by some other web page. Browsers deliver
    /// those even without CORS, so a local app would otherwise obey any open tab.
    fn is_foreign_write(&self, req: &Request) -> bool {
        !matches!(req.method.as_str(), "GET" | "HEAD" | "OPTIONS") && self.is_foreign(req)
    }

    /// True if some other web page sent the request. A WebSocket needs this check even to
    /// read, because browsers let any page open one and take the user's cookies with it.
    fn is_foreign(&self, req: &Request) -> bool {
        let Some(origin) = req.header("origin") else {
            return false;
        };
        if req.header("sec-fetch-site") == Some("same-origin")
            || self.origins.iter().any(|o| o == "*" || o == origin)
        {
            return false;
        }
        let host = origin.split_once("://").map(|(_, h)| h);
        host.is_none() || (host != req.header("host") && host != req.header("x-forwarded-host"))
    }
}

/// How a server treats the ones that call it.
#[derive(Debug, Clone)]
pub struct Options {
    pub cors: Cors,
    /// Everyone arrives through a proxy, which notes in `X-Forwarded-For` who is asking.
    pub behind_proxy: bool,
    /// Only for this computer. A page of the internet can make its own name lead here, but
    /// the browser still says that name in `Host`.
    pub local_only: bool,
    /// Headers for every answer that does not have its own. An empty one is not sent.
    pub headers: Vec<(String, String)>,
    /// Bytes that a request may have after its headers.
    pub max_body: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            cors: Cors::default(),
            behind_proxy: false,
            local_only: false,
            headers: Vec::new(),
            max_body: MAX_BODY_BYTES,
        }
    }
}

/// What every answer says to the browser unless the program decides otherwise.
const PROTECTIONS: [(&str, &str); 3] = [
    // To trust the type of the answer, and not to run as a page what says to be a picture.
    ("X-Content-Type-Options", "nosniff"),
    // No other site can show this one inside its own page to steal clicks.
    ("X-Frame-Options", "SAMEORIGIN"),
    // Links to other sites only tell the name of this one, not the whole address.
    ("Referrer-Policy", "strict-origin-when-cross-origin"),
];

impl Options {
    /// Completes the headers of an answer. `is_loose` lets an older program go on serving its
    /// own scripts with `web.text`, which browsers accept as long as nobody says otherwise.
    fn protect(&self, response: &mut Response, is_loose: bool) {
        let has = |headers: &[(String, String)], name: &str| {
            headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
        };
        let own_frames = response.headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("content-security-policy") && v.contains("frame-ancestors")
        });
        let is_text = response.headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("content-type") && v.starts_with("text/plain")
        });
        for (name, value) in &self.headers {
            if !has(&response.headers, name) {
                response.headers.push((name.clone(), value.clone()));
            }
        }
        for (name, value) in PROTECTIONS {
            let skip = match name {
                "X-Frame-Options" => own_frames,
                "X-Content-Type-Options" => is_loose && is_text,
                _ => false,
            };
            if !skip && !has(&response.headers, name) {
                response.headers.push((name.into(), value.into()));
            }
        }
        let is_known = |name: &str| {
            let own = self.headers.iter().map(|(k, _)| k.as_str());
            own.chain(PROTECTIONS.map(|(k, _)| k)).any(|k| k.eq_ignore_ascii_case(name))
        };
        response.headers.retain(|(k, v)| !v.is_empty() || !is_known(k));
    }

    fn refuses(&self, req: &Request) -> bool {
        self.local_only && !req.header("host").is_some_and(is_this_computer)
    }
}

fn is_this_computer(host: &str) -> bool {
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

/// The address noted by the closest proxy: the ones before it are only what the client says.
fn forwarded_ip(req: &Request) -> Option<String> {
    let notes = req.headers.iter().rev().find(|(k, _)| k == "x-forwarded-for")?;
    let last = notes.1.rsplit(',').next()?.trim();
    last.parse::<IpAddr>().ok().map(|ip| ip.to_string())
}

/// A connection that must finish before a moment, no matter how little by little it goes.
struct Timed<'a> {
    stream: &'a TcpStream,
    until: Instant,
}

impl Timed<'_> {
    /// How long the next step may take.
    fn left(&self) -> io::Result<Option<Duration>> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(Some(left.min(IO_TIMEOUT)))
    }
}

impl Read for Timed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(self.left()?)?;
        self.stream.read(buf)
    }
}

impl Write for Timed<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(self.left()?)?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// The part of `MAX_INCOMING` that a client is using, given back when it is dropped.
pub(crate) struct Room<'a> {
    used: usize,
    total: &'a AtomicUsize,
    most: usize,
}

impl Room<'static> {
    /// For someone that may send up to `longest` bytes.
    pub fn new(longest: usize) -> Self {
        static TOTAL: AtomicUsize = AtomicUsize::new(0);
        Self::in_total(&TOTAL, longest)
    }
}

impl<'a> Room<'a> {
    fn in_total(total: &'a AtomicUsize, longest: usize) -> Self {
        Self {
            used: 0,
            total,
            most: MAX_INCOMING.max(longest.saturating_mul(2)),
        }
    }

    /// Notes that the client uses `size` bytes now. False when they do not fit.
    pub fn set(&mut self, size: usize) -> bool {
        let size = if size > SMALL { size } else { 0 };
        let before = std::mem::replace(&mut self.used, size);
        if size <= before {
            self.total.fetch_sub(before - size, Ordering::Relaxed);
            return true;
        }
        let more = size - before;
        self.total.fetch_add(more, Ordering::Relaxed) + more <= self.most
    }
}

impl Drop for Room<'_> {
    fn drop(&mut self) {
        self.set(0);
    }
}

enum Job {
    Request {
        request: Request,
        reply: mpsc::Sender<Response>,
    },
    Open {
        request: Request,
        socket: Arc<Socket>,
        reply: mpsc::Sender<Option<Response>>,
    },
    Message(i64, Message),
    Closed(i64),
}

/// What a program does with everything that reaches its server.
pub trait Handler {
    fn request(&mut self, request: Request) -> Response;

    /// A client asks for a WebSocket. A response refuses it.
    fn open(&mut self, _request: Request, _socket: &Socket) -> Option<Response> {
        Some(Response::text(404, "404 Aquí no hay ningún WebSocket"))
    }

    fn message(&mut self, _socket: i64, _message: Message) {}

    fn closed(&mut self, _socket: i64) {}
}

/// What waits for an answer. Several workers may take from it.
#[derive(Clone)]
pub struct Inbox(Arc<Mutex<mpsc::Receiver<Job>>>);

impl Inbox {
    fn new() -> (mpsc::SyncSender<Job>, Self) {
        let (jobs, inbox) = mpsc::sync_channel(MAX_CONNECTIONS);
        (jobs, Self(Arc::new(Mutex::new(inbox))))
    }

    fn next(&self) -> Option<Job> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).recv().ok()
    }

    /// Answers with `handler`, on the current thread, for as long as the server lives.
    pub fn attend(&self, handler: &mut impl Handler) {
        while let Some(job) = self.next() {
            match job {
                Job::Request { request, reply } => {
                    let _ = reply.send(handler.request(request));
                }
                Job::Open { request, socket, reply } => {
                    let _ = reply.send(handler.open(request, &socket));
                }
                Job::Message(id, message) => handler.message(id, message),
                Job::Closed(id) => handler.closed(id),
            }
        }
    }
}

/// Where each connection leaves what it receives.
#[derive(Clone)]
struct Jobs {
    requests: mpsc::SyncSender<Job>,
    sockets: mpsc::SyncSender<Job>,
}

/// An open server, and who has to attend to it.
pub struct Server {
    /// For the program that opened it.
    pub inbox: Inbox,
    /// The requests, when they are for the workers.
    pub requests: Option<Inbox>,
}

/// Starts to receive connections. Nothing is answered until someone attends to them.
pub fn start(listener: TcpListener, options: Options, has_workers: bool) -> Server {
    let (sockets, inbox) = Inbox::new();
    let (requests, for_workers) = match has_workers {
        true => {
            let (requests, inbox) = Inbox::new();
            (requests, Some(inbox))
        }
        false => (sockets.clone(), None),
    };
    let jobs = Jobs { requests, sockets };
    let options = Arc::new(options);
    thread::spawn(move || {
        let active = Arc::new(AtomicUsize::new(0));
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                // Typically "too many open files": give connections time to finish.
                thread::sleep(Duration::from_millis(20));
                continue;
            };
            if active.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                // From this thread, so it cannot wait for anyone.
                let mut out = Timed {
                    stream: &stream,
                    until: Instant::now() + Duration::from_millis(200),
                };
                let _ = write_response(&mut out, &busy(), false);
                continue;
            }
            active.fetch_add(1, Ordering::Relaxed);
            let guard = ActiveGuard(Arc::clone(&active));
            let (jobs, options) = (jobs.clone(), Arc::clone(&options));
            // If the thread cannot start, the closure is dropped and so is the guard.
            let _ = thread::Builder::new().spawn(move || {
                let _ = serve_connection(stream, &options, &jobs, guard);
            });
        }
    });
    Server {
        inbox,
        requests: for_workers,
    }
}

/// Values of the `:name` segments when `path` fits `pattern`, e.g. `/usuarios/:id`.
/// A final `*` accepts the rest of the path, available as `*`.
pub fn match_path(pattern: &str, path: &str) -> Option<Vec<(String, String)>> {
    let mut params = Vec::new();
    let mut parts = path.split('/');
    for expected in pattern.split('/') {
        if expected == "*" {
            let rest: Vec<&str> = parts.collect();
            params.push(("*".to_string(), rest.join("/")));
            return Some(params);
        }
        let actual = parts.next()?;
        match expected.strip_prefix(':') {
            Some(name) if !actual.is_empty() => params.push((name.to_string(), actual.to_string())),
            Some(_) => return None,
            None if expected == actual => {}
            None => return None,
        }
    }
    parts.next().is_none().then_some(params)
}

/// Undoes the `%20` and the like of an address.
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn busy() -> Response {
    Response::text(503, "503 Servidor ocupado")
}

const NOT_LOCAL: &str = "403 Este programa solo atiende en http://127.0.0.1 o http://localhost";

const FOREIGN: &str = "403 Petición de otro origen rechazada. Autorízalo con \
    web.serve(puerto, rutas, { cors: \"https://tu-origen\" })";

struct ActiveGuard(Arc<AtomicUsize>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn serve_connection(
    stream: TcpStream,
    options: &Options,
    jobs: &Jobs,
    active: ActiveGuard,
) -> io::Result<()> {
    // The body is in memory until the program answers.
    let mut room = Room::new(options.max_body);
    let (mut request, early) = match read_request(&stream, options.max_body, &mut room) {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(()),
        Err(refusal) => return refuse(&stream, &refusal),
    };
    if options.refuses(&request) {
        return refuse(&stream, &Response::text(403, NOT_LOCAL));
    }
    if options.behind_proxy {
        request.ip = forwarded_ip(&request).unwrap_or(request.ip);
    }
    let cors = &options.cors;
    if websocket::is_upgrade(&request) {
        return serve_socket(stream, request, early, cors, &jobs.sockets, active);
    }

    let extra = cors.headers_for(&request);
    let is_loose = request.header("sec-fetch-site") == Some("same-origin")
        && matches!(request.header("sec-fetch-dest"), Some("script" | "style" | "worker"));
    let head_only = request.method == "HEAD";
    let mut response = if request.method == "OPTIONS" {
        Response {
            status: 204,
            headers: Vec::new(),
            body: Vec::new(),
        }
    } else if cors.is_foreign_write(&request) {
        Response::text(403, FOREIGN)
    } else {
        let (reply, answer) = mpsc::channel();
        if jobs.requests.send(Job::Request { request, reply }).is_err() {
            return Ok(());
        }
        match answer.recv() {
            Ok(r) => r,
            Err(_) => return Ok(()),
        }
    };
    drop(room);
    response.headers.extend(extra);
    options.protect(&mut response, is_loose);
    answer_with(&stream, &response, head_only)
}

/// Sends an answer, giving more time to the long ones.
fn answer_with(stream: &TcpStream, response: &Response, head_only: bool) -> io::Result<()> {
    let extra = Duration::from_secs(response.body.len() as u64 / SLOWEST_READER);
    let mut out = Timed {
        stream,
        until: Instant::now() + RESPONSE_DEADLINE + extra,
    };
    write_response(&mut out, response, head_only)
}

/// Answers someone who may not have finished talking.
fn refuse(stream: &TcpStream, refusal: &Response) -> io::Result<()> {
    answer_with(stream, refusal, false)?;
    stream.shutdown(Shutdown::Write)?;
    // Closing with data unread would make the system drop the answer.
    let mut rest = Timed {
        stream,
        until: Instant::now() + Duration::from_secs(2),
    };
    io::copy(&mut rest, &mut io::sink()).map(|_| ())
}

fn serve_socket(
    stream: TcpStream,
    request: Request,
    early: Vec<u8>,
    cors: &Cors,
    jobs: &mpsc::SyncSender<Job>,
    active: ActiveGuard,
) -> io::Result<()> {
    let refusal = if cors.is_foreign(&request) {
        Err(Response::text(403, FOREIGN))
    } else if websocket::count() >= MAX_SOCKETS {
        Err(busy())
    } else {
        websocket::accept(&request)
    };
    let answer = match refusal {
        Ok(answer) => answer,
        Err(refusal) => return refuse(&stream, &refusal),
    };
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let (socket, queue) = Socket::open(stream.try_clone()?);
    let (reply, decision) = mpsc::channel();
    let ask = Job::Open {
        request,
        socket: Arc::clone(&socket),
        reply,
    };
    let refusal = match jobs.send(ask).map(|_| decision.recv()) {
        Ok(Ok(None)) => None,
        Ok(Ok(refusal)) => refusal,
        _ => Some(busy()),
    };
    if let Some(refusal) = refusal {
        socket.forget();
        return refuse(&stream, &refusal);
    }
    drop(active);
    let result = websocket::serve(&socket, answer, queue, early, |message| {
        jobs.send(Job::Message(socket.id, message)).is_ok()
    });
    socket.forget();
    let _ = jobs.send(Job::Closed(socket.id));
    result
}

/// A request, and whatever the client sent after it.
type Received = (Request, Vec<u8>);

fn read_request(
    stream: &TcpStream,
    max_body: usize,
    room: &mut Room,
) -> Result<Option<Received>, Response> {
    let mut reader = BufReader::new(Timed {
        stream,
        until: Instant::now() + REQUEST_DEADLINE,
    });
    let mut budget = MAX_HEADER_BYTES;
    let mut next_line = |reader: &mut BufReader<Timed>| -> Result<String, Response> {
        let mut line = Vec::new();
        let read = reader
            .by_ref()
            .take(budget as u64)
            .read_until(b'\n', &mut line)
            .map_err(|_| Response::text(408, "408 Tiempo de espera agotado"))?;
        budget -= read;
        if budget == 0 {
            return Err(Response::text(431, "431 Cabeceras demasiado grandes"));
        }
        Ok(String::from_utf8_lossy(&line).trim_end().to_string())
    };

    let first = next_line(&mut reader)?;
    if first.is_empty() {
        return Ok(None);
    }
    let mut parts = first.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return Err(Response::text(400, "400 Petición inválida"));
    };
    let (method, target) = (method.to_string(), target.to_string());

    let mut headers = Vec::new();
    loop {
        let line = next_line(&mut reader)?;
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    let mut request = Request {
        method,
        target,
        headers,
        body: Vec::new(),
        ip: stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default(),
    };

    if request.header("transfer-encoding").is_some() {
        return Err(Response::text(411, "411 Se requiere Content-Length"));
    }
    let length = match request.header("content-length") {
        None => 0,
        Some(v) => v
            .parse::<usize>()
            .map_err(|_| Response::text(400, "400 Content-Length inválido"))?,
    };
    if length > max_body {
        let most = max_body / (1024 * 1024);
        return Err(Response::text(413, format!("413 Cuerpo demasiado grande (máximo {} MB)", most)));
    }
    reader.get_mut().until += Duration::from_secs(length as u64 / SLOWEST_WRITER);
    if length > 0 && request.header("expect").is_some() {
        let _ = reader.get_mut().write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
    }
    // Grow with the data actually received instead of trusting the declared length.
    let mut chunk = [0u8; 16 * 1024];
    while request.body.len() < length {
        let want = chunk.len().min(length - request.body.len());
        match reader.read(&mut chunk[..want]) {
            Ok(0) => return Err(Response::text(400, "400 Cuerpo incompleto")),
            Ok(n) if room.set(request.body.len() + n) => {
                request.body.extend_from_slice(&chunk[..n])
            }
            Ok(_) => return Err(busy()),
            Err(_) => return Err(Response::text(408, "408 Tiempo de espera agotado")),
        }
    }
    let early = reader.buffer().to_vec();
    Ok(Some((request, early)))
}

fn reason(status: i64) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Content Too Large",
        422 => "Unprocessable Content",
        426 => "Upgrade Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "",
    }
}

pub(crate) fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn write_response(out: &mut impl Write, res: &Response, head_only: bool) -> io::Result<()> {
    // Anything outside this range is not a final HTTP status.
    let status = if (200..=599).contains(&res.status) {
        res.status
    } else {
        500
    };
    let has_body = status != 204 && status != 304;
    let mut head = format!("HTTP/1.1 {} {}\r\n", status, reason(status));
    for (k, v) in &res.headers {
        let reserved = ["content-length", "connection", "transfer-encoding"]
            .iter()
            .any(|r| k.eq_ignore_ascii_case(r));
        if valid_header_name(k) && !reserved {
            // Line breaks in a value would let it inject other headers.
            let clean: String = v.chars().filter(|c| !c.is_control()).collect();
            head.push_str(&format!("{}: {}\r\n", k, clean));
        }
    }
    if has_body {
        head.push_str(&format!("Content-Length: {}\r\n", res.body.len()));
    }
    head.push_str("Connection: close\r\n\r\n");
    out.write_all(head.as_bytes())?;
    if has_body && !head_only {
        out.write_all(&res.body)?;
    }
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(headers: &[(&str, &str)]) -> Request {
        Request {
            method: "POST".into(),
            target: "/".into(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            body: Vec::new(),
            ip: String::new(),
        }
    }

    #[test]
    fn rejects_only_cross_origin_writes() {
        let closed = Cors::default();
        let host = ("host", "127.0.0.1:8080");
        assert!(!closed.is_foreign_write(&post(&[host])));
        assert!(!closed.is_foreign_write(&post(&[host, ("origin", "http://127.0.0.1:8080")])));
        assert!(closed.is_foreign_write(&post(&[host, ("origin", "https://evil.example")])));
        assert!(closed.is_foreign_write(&post(&[host, ("origin", "null")])));
        let open = Cors {
            origins: vec!["https://app.example".into()],
        };
        assert!(!open.is_foreign_write(&post(&[host, ("origin", "https://app.example")])));
        assert!(open.is_foreign_write(&post(&[host, ("origin", "https://evil.example")])));
    }

    #[test]
    fn only_the_closest_proxy_is_believed() {
        let ip = |headers: &[(&str, &str)]| forwarded_ip(&post(headers));
        let name = "x-forwarded-for";
        assert_eq!(ip(&[(name, "1.1.1.1, 203.0.113.9")]).as_deref(), Some("203.0.113.9"));
        assert_eq!(ip(&[(name, "1.1.1.1"), (name, "2001:db8::1")]).as_deref(), Some("2001:db8::1"));
        assert_eq!(ip(&[(name, "1.1.1.1, x")]), None);
        assert_eq!(ip(&[]), None);
    }

    #[test]
    fn a_name_of_the_internet_is_not_this_computer() {
        let options = Options { local_only: true, ..Options::default() };
        for host in ["127.0.0.1:8080", "localhost:8080", "LocalHost", "127.0.0.1"] {
            assert!(!options.refuses(&post(&[("host", host)])), "{host}");
        }
        for host in ["malo.example:8080", "127.0.0.1.malo.example", "localhost.malo.example", ""] {
            assert!(options.refuses(&post(&[("host", host)])), "{host}");
        }
        assert!(options.refuses(&post(&[])));
        assert!(!Options::default().refuses(&post(&[("host", "malo.example")])));
    }

    #[test]
    fn answers_are_protected_unless_the_program_says_otherwise() {
        let sent = |options: &Options, own: &[(&str, &str)], is_loose| {
            let mut res = Response::text(200, "");
            let own = own.iter().map(|(k, v)| (k.to_string(), v.to_string()));
            res.headers.extend(own);
            options.protect(&mut res, is_loose);
            let all = res.headers.iter().skip(1).map(|(k, v)| format!("{k}: {v}"));
            all.collect::<Vec<_>>().join("\n")
        };
        let plain = Options::default();
        let all = "X-Content-Type-Options: nosniff\nX-Frame-Options: SAMEORIGIN\n\
            Referrer-Policy: strict-origin-when-cross-origin";
        assert_eq!(sent(&plain, &[], false), all);
        assert!(!sent(&plain, &[], true).contains("nosniff"));
        let own = sent(&plain, &[("x-frame-options", "DENY"), ("Referrer-Policy", "")], false);
        assert_eq!(own, "x-frame-options: DENY\nX-Content-Type-Options: nosniff");
        let policy = sent(&plain, &[("Content-Security-Policy", "frame-ancestors *")], false);
        assert!(!policy.contains("X-Frame-Options"));
        let options = Options {
            headers: vec![("X-Frame-Options".into(), "".into()), ("X-Mia".into(), "1".into())],
            ..Options::default()
        };
        let out = sent(&options, &[], false);
        assert!(!out.contains("X-Frame-Options") && out.contains("X-Mia: 1"), "{out}");
        assert!(sent(&options, &[("X-Mia", "2")], false).contains("X-Mia: 2"));
    }

    #[test]
    fn what_clients_send_has_a_limit_together() {
        let total = AtomicUsize::new(0);
        let mut rooms: Vec<Room> = (0..13).map(|_| Room::in_total(&total, MAX_BODY_BYTES)).collect();
        let fit = rooms.iter_mut().filter_map(|r| r.set(MAX_BODY_BYTES).then_some(())).count();
        assert_eq!(fit, 12);
        // The small ones always fit, and what is given back serves for others.
        assert!(Room::in_total(&total, 0).set(SMALL));
        // Unless one alone may need more than that.
        assert!(Room::in_total(&total, MAX_INCOMING).set(MAX_BODY_BYTES));
        rooms.truncate(5);
        assert!(rooms[0].set(100));
        assert_eq!(total.load(Ordering::Relaxed), 4 * MAX_BODY_BYTES);
        drop(rooms);
        assert_eq!(total.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn going_little_by_little_does_not_give_more_time() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        thread::spawn(move || {
            while client.write_all(b"a").is_ok() {
                thread::sleep(Duration::from_millis(10));
            }
        });
        let started = Instant::now();
        let timed = Timed { stream: &stream, until: started + Duration::from_millis(300) };
        let error = BufReader::new(timed).read_until(b'\n', &mut Vec::new()).unwrap_err();
        assert!(matches!(error.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn paths_with_parameters() {
        let get = |pattern, path| {
            match_path(pattern, path).map(|p| {
                p.iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        };
        assert_eq!(get("/u/:id", "/u/7").as_deref(), Some("id=7"));
        assert_eq!(get("/u/:id/f/:n", "/u/7/f/x").as_deref(), Some("id=7 n=x"));
        assert_eq!(get("/a/*", "/a/b/c.png").as_deref(), Some("*=b/c.png"));
        for (pattern, path) in [("/u/:id", "/u/"), ("/u/:id", "/u"), ("/u/:id", "/u/7/x"), ("/u", "/v")] {
            assert_eq!(get(pattern, path), None, "{pattern} {path}");
        }
    }

    #[test]
    fn header_values_cannot_inject_lines() {
        let mut res = Response::text(200, "hola");
        res.headers.push(("X-A".into(), "1\r\nX-B: 2".into()));
        res.headers.push(("X C".into(), "3".into()));
        let mut out = Vec::new();
        write_response(&mut out, &res, false).unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("X-A: 1X-B: 2\r\n"));
        assert!(!out.contains("\r\nX-B"));
        assert!(!out.contains("X C"));
        assert!(out.ends_with("\r\n\r\nhola"));
    }
}
