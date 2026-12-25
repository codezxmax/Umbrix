//! Minimal HTTP/1.1 front end for `web.serve`.
//!
//! Each connection is read and written on its own thread with time and size limits,
//! while handlers run one at a time on the interpreter thread. A slow or idle client
//! therefore never blocks the others.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

const MAX_CONNECTIONS: usize = 256;
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 10 * 1024 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(15);
const REQUEST_DEADLINE: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub struct Request {
    pub method: String,
    pub target: String,
    /// Names in lower case, in arrival order.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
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
        if matches!(req.method.as_str(), "GET" | "HEAD" | "OPTIONS") {
            return false;
        }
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

struct Job {
    request: Request,
    reply: mpsc::Sender<Response>,
}

/// Serves forever. `handle` is called on the current thread.
pub fn serve(listener: TcpListener, cors: Cors, mut handle: impl FnMut(Request) -> Response) {
    let (jobs, inbox) = mpsc::sync_channel::<Job>(MAX_CONNECTIONS);
    let cors = Arc::new(cors);
    thread::spawn(move || {
        let active = Arc::new(AtomicUsize::new(0));
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                // Typically "too many open files": give connections time to finish.
                thread::sleep(Duration::from_millis(20));
                continue;
            };
            let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
            let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
            if active.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
                let _ = write_response(
                    &mut stream,
                    &Response::text(503, "503 Servidor ocupado"),
                    false,
                );
                continue;
            }
            active.fetch_add(1, Ordering::Relaxed);
            let guard = ActiveGuard(Arc::clone(&active));
            let (jobs, cors) = (jobs.clone(), Arc::clone(&cors));
            // If the thread cannot start, the closure is dropped and so is the guard.
            let _ = thread::Builder::new().spawn(move || {
                let _guard = guard;
                let _ = serve_connection(stream, &cors, &jobs);
            });
        }
    });
    for job in inbox {
        let _ = job.reply.send(handle(job.request));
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

struct ActiveGuard(Arc<AtomicUsize>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn serve_connection(
    stream: TcpStream,
    cors: &Cors,
    jobs: &mpsc::SyncSender<Job>,
) -> io::Result<()> {
    let mut writer = stream.try_clone()?;
    let request = match read_request(&stream, &mut writer) {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(()),
        Err(refusal) => return write_response(&mut writer, &refusal, false),
    };

    let extra = cors.headers_for(&request);
    let head_only = request.method == "HEAD";
    let mut response = if request.method == "OPTIONS" {
        Response {
            status: 204,
            headers: Vec::new(),
            body: Vec::new(),
        }
    } else if cors.is_foreign_write(&request) {
        Response::text(
            403,
            "403 Petición de otro origen rechazada. Autorízalo con web.serve(puerto, rutas, \
             { cors: \"https://tu-origen\" })",
        )
    } else {
        let (reply, answer) = mpsc::channel();
        if jobs.send(Job { request, reply }).is_err() {
            return Ok(());
        }
        match answer.recv() {
            Ok(r) => r,
            Err(_) => return Ok(()),
        }
    };
    response.headers.extend(extra);
    write_response(&mut writer, &response, head_only)
}

fn read_request(stream: &TcpStream, writer: &mut TcpStream) -> Result<Option<Request>, Response> {
    let started = Instant::now();
    let mut reader = BufReader::new(stream);
    let mut budget = MAX_HEADER_BYTES;
    let mut next_line = |reader: &mut BufReader<&TcpStream>| -> Result<String, Response> {
        if started.elapsed() > REQUEST_DEADLINE {
            return Err(Response::text(408, "408 Tiempo de espera agotado"));
        }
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
    if length > MAX_BODY_BYTES {
        return Err(Response::text(413, "413 Cuerpo demasiado grande (máximo 10 MB)"));
    }
    if length > 0 && request.header("expect").is_some() {
        let _ = writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
    }
    // Grow with the data actually received instead of trusting the declared length.
    let mut chunk = [0u8; 16 * 1024];
    while request.body.len() < length {
        if started.elapsed() > REQUEST_DEADLINE {
            return Err(Response::text(408, "408 Tiempo de espera agotado"));
        }
        let want = chunk.len().min(length - request.body.len());
        match reader.read(&mut chunk[..want]) {
            Ok(0) => return Err(Response::text(400, "400 Cuerpo incompleto")),
            Ok(n) => request.body.extend_from_slice(&chunk[..n]),
            Err(_) => return Err(Response::text(408, "408 Tiempo de espera agotado")),
        }
    }
    Ok(Some(request))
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
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "",
    }
}

fn valid_header_name(name: &str) -> bool {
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
