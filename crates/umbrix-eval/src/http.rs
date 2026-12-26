//! HTTP client on top of the `curl` program, present in every supported system.

use crate::native_crypto;
use crate::permissions;
use crate::server;
use crate::stdlib::{run_with_input, to_json};
use crate::value::Value;
use crate::value_map::ValueMap;
use std::cell::RefCell;
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Instant;
use umbrix_ast::Span;

pub struct Reply {
    pub status: i64,
    /// Names in lower case. A repeated header keeps its values separated by commas.
    pub headers: ValueMap,
    pub body: String,
}

impl Reply {
    pub fn into_value(self) -> Value {
        Value::Map(Rc::new(RefCell::new(ValueMap::from([
            ("status".to_string(), Value::Int(self.status)),
            (
                "ok".to_string(),
                Value::Bool((200..300).contains(&self.status)),
            ),
            (
                "headers".to_string(),
                Value::Map(Rc::new(RefCell::new(self.headers))),
            ),
            ("body".to_string(), Value::text(self.body)),
        ]))))
    }
}

/// Quotes a value for a curl configuration file.
fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Longest chain of redirects that is followed.
const MAX_REDIRECTS: usize = 20;

/// Sends a request and follows its redirects. Not curl: it would give the keys of a site to
/// another one, and a confined program has to be allowed to go to each address.
pub fn request(
    method: &str,
    url: &str,
    body: Option<&Value>,
    headers: Option<&Value>,
    timeout_secs: Option<f64>,
) -> Result<Reply, String> {
    let started = Instant::now();
    let mut method = method.to_ascii_uppercase();
    let mut url = url.to_string();
    let mut headers = headers.cloned();
    let mut body = body;
    for _ in 0..=MAX_REDIRECTS {
        permissions::may_connect(&url)?;
        let left = timeout_secs.map(|t| t - started.elapsed().as_secs_f64());
        let reply = send(&method, &url, body, headers.as_ref(), left)?;
        let to = match reply.headers.get("location") {
            Some(Value::Text(to)) if matches!(reply.status, 301 | 302 | 303 | 307 | 308) => to.clone(),
            _ => return Ok(reply),
        };
        // What was sent already arrived, except when the answer asks to send it there.
        let is_done = match reply.status {
            303 => method != "HEAD",
            301 | 302 => method == "POST",
            _ => false,
        };
        if is_done {
            method = "GET".into();
            body = None;
            headers = headers.map(|h| only(h, |name| !name.starts_with("content-")));
        }
        let next = follow(&url, &to);
        if site_of(&next) != site_of(&url) {
            headers = headers.map(|h| only(h, |name| FOR_ANYONE.contains(&name)));
        }
        url = next;
    }
    Err(format!("demasiadas redirecciones (más de {})", MAX_REDIRECTS))
}

/// The address that a redirect means, from the one that gave it.
fn follow(from: &str, to: &str) -> String {
    let (scheme, rest) = from.split_once("://").unwrap_or(("http", from));
    let (host, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let path = path.split(['?', '#']).next().unwrap_or("");
    if to.contains("://") {
        to.into()
    } else if to.starts_with("//") {
        format!("{scheme}:{to}")
    } else if to.starts_with('/') {
        format!("{scheme}://{host}{to}")
    } else if to.starts_with('?') {
        format!("{scheme}://{host}{path}{to}")
    } else {
        let folder = path.rfind('/').map_or("/", |at| &path[..=at]);
        format!("{scheme}://{host}{folder}{to}")
    }
}

fn site_of(url: &str) -> &str {
    let after = url.find("://").map_or(0, |at| at + 3);
    let end = url[after..].find(['/', '?', '#']).map_or(url.len(), |at| after + at);
    &url[..end]
}

/// The headers that another site may see. Any other could be a key, whatever its name.
const FOR_ANYONE: [&str; 9] = [
    "accept",
    "accept-language",
    "cache-control",
    "content-language",
    "content-type",
    "if-modified-since",
    "if-none-match",
    "range",
    "user-agent",
];

/// The headers whose name, in lower case, passes.
fn only(headers: Value, passes: impl Fn(&str) -> bool) -> Value {
    let Value::Map(all) = &headers else {
        return headers;
    };
    let all = all.borrow();
    let kept = all.iter().filter(|(k, _)| passes(&k.to_ascii_lowercase()));
    Value::map(kept.map(|(k, v)| (k.clone(), v.clone())).collect())
}

/// What curl reads from its standard input: keys and data never show up in the process
/// list or hit argument limits. A body that is not a text travels as JSON.
fn settings(
    method: &str,
    url: &str,
    body: Option<&Value>,
    headers: Option<&Value>,
    timeout_secs: Option<f64>,
) -> Result<String, String> {
    let method = method.to_ascii_uppercase();
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(format!("Método HTTP inválido: '{}'", method));
    }
    // curl also understands file://, which would turn a URL into a local file read.
    if let Some((scheme, _)) = url.split_once("://") {
        if !["http", "https"]
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s))
        {
            return Err("solo se admiten direcciones http:// y https://".into());
        }
    }

    let mut config = format!("url = {}\n", quote(url));
    match method.as_str() {
        "GET" if body.is_none() => {}
        // Asking curl for "HEAD" by name would leave it waiting for a body.
        "HEAD" => config.push_str("head\n"),
        other => config.push_str(&format!("request = {}\n", quote(other))),
    }
    if let Some(secs) = timeout_secs {
        config.push_str(&format!("max-time = {}\n", quote(&secs.max(0.001).to_string())));
    }
    let mut has_content_type = false;
    if let Some(Value::Map(headers)) = headers {
        for (k, v) in headers.borrow().iter() {
            let line = format!("{}: {}", k, v);
            if line.contains(['\r', '\n']) {
                return Err(format!("la cabecera '{}' contiene saltos de línea", k));
            }
            // With '@' first, curl would read the headers from a file.
            if !server::valid_header_name(k) {
                return Err(format!("'{}' no sirve como nombre de una cabecera", k));
            }
            has_content_type |= k.eq_ignore_ascii_case("content-type");
            config.push_str(&format!("header = {}\n", quote(&line)));
        }
    }
    if let Some(body) = body {
        if !has_content_type {
            config.push_str("header = \"Content-Type: application/json\"\n");
        }
        let text = match body {
            Value::Text(s) => s.to_string(),
            other => to_json(other, Span::default()).map_err(|e| e.message)?,
        };
        config.push_str(&format!("data-raw = {}\n", quote(&text)));
    }
    Ok(config)
}

/// Sends one request.
fn send(
    method: &str,
    url: &str,
    body: Option<&Value>,
    headers: Option<&Value>,
    timeout_secs: Option<f64>,
) -> Result<Reply, String> {
    let config = settings(method, url, body, headers, timeout_secs)?;
    let method = method.to_ascii_uppercase();

    // The headers go to their own file: in the output they could not be told from a body
    // that happens to look like them.
    let headers_file =
        std::env::temp_dir().join(format!("umbrix_http_{}", native_crypto::uuid_v4()?));
    create_private(&headers_file).map_err(|e| e.to_string())?;
    let mut curl = Command::new("curl");
    if permissions::active().is_some() {
        // Not even the settings of the person, which may change where it connects.
        curl.arg("-q");
    }
    let result = run_with_input(
        curl.args(["-sS", "--globoff", "--proto", "=http,https", "-D"])
            .arg(&headers_file)
            .args(["-K", "-"]),
        &config,
    );
    let head = fs::read(&headers_file).unwrap_or_default();
    let _ = fs::remove_file(&headers_file);
    let out = result.map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let (status, headers) = parse_head(&String::from_utf8_lossy(&head));
    Ok(Reply {
        status,
        headers,
        body: if method == "HEAD" {
            String::new()
        } else {
            String::from_utf8_lossy(&out.stdout).into_owned()
        },
    })
}

/// Longest line and longest answer that are kept in memory.
const MAX_LINE: u64 = 8 * 1024 * 1024;
const MAX_BODY: u64 = 64 * 1024 * 1024;

/// Sends a request and gives each line of a good answer to `on_line` as soon as it arrives,
/// until it says no. Without `on_line`, or when the server refuses, the reply brings the
/// whole body. Redirects are not followed: the keys are for this address and no other.
pub fn stream<E>(
    method: &str,
    url: &str,
    body: Option<&Value>,
    headers: Option<&Value>,
    timeout_secs: Option<f64>,
    mut on_line: Option<&mut dyn FnMut(String) -> Result<bool, E>>,
) -> Result<Result<Reply, E>, String> {
    let config = settings(method, url, body, headers, timeout_secs)?;
    let headers_file =
        std::env::temp_dir().join(format!("umbrix_http_{}", native_crypto::uuid_v4()?));
    create_private(&headers_file).map_err(|e| e.to_string())?;
    let read_head = || parse_head(&String::from_utf8_lossy(&fs::read(&headers_file).unwrap_or_default()));
    let mut work = || -> Result<Result<Reply, E>, String> {
        let mut curl = Command::new("curl");
        if permissions::active().is_some() {
            permissions::may_connect(url)?;
            // Confined: not even the settings of the person, which may change where it connects.
            curl.arg("-q");
        }
        let mut child = curl
            .args(["-sSN", "--globoff", "--proto", "=http,https", "-D"])
            .arg(&headers_file)
            .args(["-K", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(mut stdin) = child.stdin.take() {
            // curl reads all its settings before it writes anything.
            stdin.write_all(config.as_bytes()).map_err(|e| e.to_string())?;
        }
        let mut output = io::BufReader::new(child.stdout.take().expect("asked for above"));
        let mut kept = Vec::new();
        let mut line = Vec::new();
        let mut is_good = None;
        loop {
            line.clear();
            let read = (&mut output).take(MAX_LINE).read_until(b'\n', &mut line);
            if read.map_err(|e| e.to_string())? == 0 {
                break;
            }
            // The headers are complete when the body begins.
            let is_good = *is_good.get_or_insert_with(|| (200..300).contains(&read_head().0));
            let Some(on_line) = on_line.as_mut().filter(|_| is_good) else {
                kept.extend_from_slice(&line);
                if kept.len() as u64 > MAX_BODY {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("la respuesta es demasiado grande".into());
                }
                continue;
            };
            let text = String::from_utf8_lossy(&line);
            let goes_on = on_line(text.trim_end_matches(['\r', '\n']).to_string());
            if !matches!(goes_on, Ok(true)) {
                let _ = child.kill();
                let _ = child.wait();
                if let Err(e) = goes_on {
                    return Ok(Err(e));
                }
                let (status, headers) = read_head();
                let body = String::new();
                return Ok(Ok(Reply { status, headers, body }));
            }
        }
        let mut problem = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut problem);
        }
        if !child.wait().map_err(|e| e.to_string())?.success() {
            return Err(problem.trim().to_string());
        }
        let (status, headers) = read_head();
        let body = String::from_utf8_lossy(&kept).into_owned();
        Ok(Ok(Reply { status, headers, body }))
    };
    let result = work();
    let _ = fs::remove_file(&headers_file);
    result
}

/// The answer may bring the keys of a session: nobody else in this computer may read them.
fn create_private(path: &Path) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).map(|_| ())
}

/// Reads the last block of headers: the earlier ones belong to redirects and proxies.
fn parse_head(text: &str) -> (i64, ValueMap) {
    let mut status = 0;
    let mut headers = ValueMap::new();
    for line in text.lines() {
        if line.starts_with("HTTP/") {
            headers = ValueMap::new();
            status = line
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        } else if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            match headers.get_mut(&name) {
                Some(Value::Text(previous)) => {
                    previous.push_str(", ");
                    previous.push_str(value);
                }
                _ => headers.insert(name, Value::text(value.to_string())),
            }
        }
    }
    (status, headers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read_the_headers() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("umbrix_http_test_{}", std::process::id()));
        create_private(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert!(create_private(&path).is_err(), "no debe usar un archivo de otro");
        fs::remove_file(&path).unwrap();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn redirects_start_where_they_are() {
        for (from, to, expected) in [
            ("http://a.cl/x/y?z", "/b", "http://a.cl/b"),
            ("http://a.cl/x/y?z=/1", "b?c", "http://a.cl/x/b?c"),
            ("http://a.cl", "b", "http://a.cl/b"),
            ("http://a.cl?x", "?y", "http://a.cl?y"),
            ("https://a.cl/x", "//b.cl/c", "https://b.cl/c"),
            ("https://a.cl/x", "http://b.cl", "http://b.cl"),
        ] {
            assert_eq!(follow(from, to), expected);
        }
        assert_eq!(site_of("https://a.cl:8/x/y"), "https://a.cl:8");
        assert_eq!(site_of("https://a.cl"), "https://a.cl");
        let headers = [("X-Api-Key", Value::Int(1)), ("Accept", Value::Int(2))];
        let kept = only(Value::map(headers.into()), |name| FOR_ANYONE.contains(&name));
        assert_eq!(kept.to_string(), "{ Accept: 2 }");
    }

    #[test]
    fn only_the_final_response_counts() {
        let (status, headers) = parse_head(
            "HTTP/1.1 302 Found\r\nLocation: /b\r\n\r\nHTTP/2 404\r\nSet-Cookie: a=1\r\nset-cookie: b=2\r\n\r\n",
        );
        assert_eq!(status, 404);
        assert!(headers.get("location").is_none());
        assert_eq!(headers.get("set-cookie").unwrap().to_string(), "a=1, b=2");
    }
}
