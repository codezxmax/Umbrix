//! HTTP client on top of the `curl` program, present in every supported system.

use crate::native_crypto;
use crate::stdlib::{run_with_input, to_json};
use crate::value::Value;
use crate::value_map::ValueMap;
use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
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

/// Sends a request. A body that is not a text travels as JSON. The settings reach curl
/// through its standard input, so keys and data never show up in the process list or hit
/// argument limits.
pub fn request(
    method: &str,
    url: &str,
    body: Option<&Value>,
    headers: Option<&Value>,
    timeout_secs: Option<f64>,
) -> Result<Reply, String> {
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

    // The headers go to their own file: in the output they could not be told from a body
    // that happens to look like them.
    let headers_file =
        std::env::temp_dir().join(format!("umbrix_http_{}", native_crypto::uuid_v4()?));
    create_private(&headers_file).map_err(|e| e.to_string())?;
    let result = run_with_input(
        Command::new("curl")
            .args(["-sSL", "--globoff", "--proto", "=http,https", "-D"])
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
    fn only_the_final_response_counts() {
        let (status, headers) = parse_head(
            "HTTP/1.1 302 Found\r\nLocation: /b\r\n\r\nHTTP/2 404\r\nSet-Cookie: a=1\r\nset-cookie: b=2\r\n\r\n",
        );
        assert_eq!(status, 404);
        assert!(headers.get("location").is_none());
        assert_eq!(headers.get("set-cookie").unwrap().to_string(), "a=1, b=2");
    }
}
