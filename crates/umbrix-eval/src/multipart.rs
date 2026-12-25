//! Reads `multipart/form-data`, the way in which a page sends files.

use crate::{native_crypto, permissions};
use crate::server::Request;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const MAX_PARTS: usize = 1000;
const MAX_HEAD: usize = 8 * 1024;

pub struct Part<'a> {
    pub field: String,
    /// What the person's file is called, when the part is a file.
    pub file: Option<String>,
    pub kind: String,
    pub data: &'a [u8],
}

/// The parts of a request, or `None` if it does not say that it has them.
pub fn parts(request: &Request) -> Option<Result<Vec<Part<'_>>, &'static str>> {
    let kind = request.header("content-type")?;
    let (name, params) = kind.split_once(';')?;
    if !name.trim().eq_ignore_ascii_case("multipart/form-data") {
        return None;
    }
    Some(match param(params, "boundary") {
        Some(b) if !b.is_empty() && b.len() <= 70 => split(&request.body, &b),
        _ => Err("no dice cómo se separan sus partes"),
    })
}

/// The value of `name` in `a=1; name="value"`.
fn param(text: &str, name: &str) -> Option<String> {
    let mut rest = text;
    loop {
        let (key, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let value;
        (value, rest) = match after.strip_prefix('"') {
            Some(quoted) => {
                let end = quoted.find('"')?;
                (&quoted[..end], &quoted[end + 1..])
            }
            None => after.split_at(after.find(';').unwrap_or(after.len())),
        };
        if key.trim_matches([' ', ';', '\t']).eq_ignore_ascii_case(name) {
            return Some(value.trim().to_string());
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let first = needle[0];
    let mut from = 0;
    while let Some(at) = haystack[from..].iter().position(|b| *b == first) {
        let at = from + at;
        if haystack[at..].starts_with(needle) {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

fn split<'a>(body: &'a [u8], boundary: &str) -> Result<Vec<Part<'a>>, &'static str> {
    const BROKEN: &str = "está incompleto";
    let line = format!("\r\n--{}", boundary);
    let mut rest = body.strip_prefix(&line.as_bytes()[2..]).ok_or(BROKEN)?;
    let mut out = Vec::new();
    while !rest.starts_with(b"--") {
        rest = rest.strip_prefix(b"\r\n").ok_or(BROKEN)?;
        let head = &rest[..rest.len().min(MAX_HEAD)];
        let end = find(head, b"\r\n\r\n").ok_or(BROKEN)?;
        let head = String::from_utf8_lossy(&head[..end]).into_owned();
        rest = &rest[end + 4..];
        let end = find(rest, line.as_bytes()).ok_or(BROKEN)?;
        out.push(part(&head, &rest[..end]).ok_or("tiene una parte sin nombre")?);
        rest = &rest[end + line.len()..];
        if out.len() > MAX_PARTS {
            return Err("tiene demasiadas partes");
        }
    }
    Ok(out)
}

fn part<'a>(head: &str, data: &'a [u8]) -> Option<Part<'a>> {
    let header = |name: &str| {
        head.split("\r\n")
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
    };
    let (_, params) = header("content-disposition")?.split_once(';')?;
    Some(Part {
        field: unescape(&param(params, "name")?),
        file: param(params, "filename").map(|n| base_name(&unescape(&n))),
        kind: header("content-type").unwrap_or("text/plain").to_string(),
        data,
    })
}

/// Browsers write only these three this way.
fn unescape(s: &str) -> String {
    s.replace("%22", "\"").replace("%0D", "\r").replace("%0A", "\n")
}

/// A name without folders, since it may say `../../algo`.
fn base_name(given: &str) -> String {
    let name = given.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    match name.trim() {
        "." | ".." => String::new(),
        name => name.to_string(),
    }
}

/// Where the files of a request wait while the program looks at them. It goes away with them.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> io::Result<Self> {
        let name = native_crypto::uuid_v4().map_err(io::Error::other)?;
        let path = std::env::temp_dir().join(format!("umbrix_subida_{}", name));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        // What people send is only for this program.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&path)?;
        permissions::lend(&path);
        Ok(Self(path))
    }

    /// Saves a file with a name of ours that keeps its extension.
    pub fn save(&self, number: usize, part: &Part) -> io::Result<PathBuf> {
        let extension = Path::new(part.file.as_deref().unwrap_or_default())
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| e.len() <= 10 && e.bytes().all(|b| b.is_ascii_alphanumeric()));
        let path = self.0.join(match extension {
            Some(e) => format!("{}.{}", number, e.to_ascii_lowercase()),
            None => number.to_string(),
        });
        fs::write(&path, part.data)?;
        Ok(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        permissions::take_back(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(kind: &str, body: &[u8]) -> Request {
        Request {
            method: "POST".into(),
            target: "/".into(),
            headers: vec![("content-type".into(), kind.into())],
            body: body.to_vec(),
            ip: String::new(),
        }
    }

    #[test]
    fn reads_fields_and_files() {
        let body = b"--X\r\nContent-Disposition: form-data; name=\"nota\"\r\n\r\nhola\r\n--Xno\r\n\
            --X\r\nContent-Disposition: form-data; name=\"foto\"; filename=\"..\\../m%22i.PNG\"\r\n\
            Content-Type: image/png\r\n\r\n\x00\r\n\xff\r\n--X--\r\n";
        // The separator has to be whole: `--Xno` is not one, but its beginning is.
        assert!(parts(&request("multipart/form-data; boundary=X", body)).unwrap().is_err());
        let body = String::from_utf8_lossy(body).replace("--Xno\r\n", "-X no\r\n");
        let request = request("multipart/form-data; charset=utf-8; boundary=\"X\"", body.as_bytes());
        let found = parts(&request).unwrap().unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].field.as_str(), found[0].data), ("nota", &b"hola\r\n-X no"[..]));
        assert_eq!(found[0].file, None);
        assert_eq!(found[1].file.as_deref(), Some("m\"i.PNG"));
        assert_eq!(found[1].kind, "image/png");
    }

    #[test]
    fn broken_ones_are_refused() {
        let kind = "multipart/form-data; boundary=X";
        for body in ["", "--X", "--X\r\n\r\n", "--X\r\nA: b\r\n\r\nx\r\n--X--", "otra cosa"] {
            assert!(parts(&request(kind, body.as_bytes())).unwrap().is_err(), "{body:?}");
        }
        assert!(parts(&request(kind, b"--X--")).unwrap().unwrap().is_empty());
        assert!(parts(&request("multipart/form-data; x=1", b"")).unwrap().is_err());
        assert!(parts(&request("application/json", b"")).is_none());
    }

    #[test]
    fn files_leave_with_their_folder() {
        let folder = Folder::new().unwrap();
        let part = |name: &str| Part {
            field: "f".into(),
            file: Some(name.into()),
            kind: String::new(),
            data: b"x",
        };
        let path = folder.save(0, &part("a.PNG")).unwrap();
        assert_eq!(path.file_name().unwrap(), "0.png");
        assert_eq!(folder.save(1, &part("a.b/c")).unwrap().file_name().unwrap(), "1");
        drop(folder);
        assert!(!path.exists());
    }
}
