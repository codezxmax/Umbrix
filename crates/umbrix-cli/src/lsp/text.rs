//! Positions of the editor, which counts UTF-16 units, and of Umbrix, which counts bytes.

use super::json::{self, Json};
use umbrix_eval::Value;

/// A text that knows where its lines start.
#[derive(Debug, Clone, Default)]
pub struct Source {
    text: String,
    lines: Vec<usize>,
}

impl Source {
    pub fn new(text: String) -> Self {
        let bytes = text.as_bytes();
        let mut lines = vec![0];
        for (i, b) in bytes.iter().enumerate() {
            if *b == b'\n' || (*b == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
                lines.push(i + 1);
            }
        }
        Self { text, lines }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Where a line starts; the end of the text when there is no such line.
    pub fn line_start(&self, line: usize) -> usize {
        self.lines.get(line).copied().unwrap_or(self.text.len())
    }

    /// The line without its line break.
    pub fn line(&self, line: usize) -> &str {
        let range = self.line_start(line)..self.line_start(line + 1);
        self.text[range].trim_end_matches(['\n', '\r'])
    }

    /// Number of the line that contains a byte.
    pub fn line_of(&self, offset: usize) -> usize {
        self.lines.partition_point(|s| *s <= offset) - 1
    }

    /// Byte at a line and a column in UTF-16 units. Whatever is out of range goes to the
    /// closest place, as the protocol asks.
    pub fn offset(&self, line: usize, column: usize) -> usize {
        if line >= self.lines.len() {
            return self.text.len();
        }
        let start = self.lines[line];
        let mut units = 0;
        for (i, c) in self.line(line).char_indices() {
            if units >= column {
                return start + i;
            }
            units += c.len_utf16();
        }
        start + self.line(line).len()
    }

    /// Line and column in UTF-16 units of a byte.
    pub fn position(&self, offset: usize) -> (usize, usize) {
        let mut offset = offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        let line = self.line_of(offset);
        let before = &self.text[self.lines[line]..offset];
        (line, before.chars().map(char::len_utf16).sum())
    }

    /// The byte that a `{ line, character }` points at.
    pub fn read_position(&self, position: &Value) -> usize {
        let number = |key| position.at(key).as_index().unwrap_or(0);
        self.offset(number("line"), number("character"))
    }

    pub fn write_position(&self, offset: usize) -> Value {
        let (line, column) = self.position(offset);
        json::object([("line", json::int(line)), ("character", json::int(column))])
    }

    pub fn write_range(&self, start: usize, end: usize) -> Value {
        json::object([
            ("start", self.write_position(start)),
            ("end", self.write_position(end.max(start))),
        ])
    }

    /// Applies one change of `textDocument/didChange`.
    pub fn change(&mut self, change: &Value) {
        let Some(new) = change.text_at("text") else {
            return;
        };
        let range = change.at("range");
        if matches!(range, Value::Void) {
            *self = Self::new(new);
            return;
        }
        let start = self.read_position(&range.at("start"));
        let end = self.read_position(&range.at("end")).max(start);
        let mut text = std::mem::take(&mut self.text);
        text.replace_range(start..end, &new);
        *self = Self::new(text);
    }

    /// The name around a byte, even if the byte is right after it.
    pub fn word_at(&self, offset: usize) -> std::ops::Range<usize> {
        let part = |c: &char| c.is_alphanumeric() || *c == '_';
        let offset = offset.min(self.text.len());
        let (before, after) = self.text.split_at(offset);
        let left: usize = before.chars().rev().take_while(part).map(char::len_utf8).sum();
        let right: usize = after.chars().take_while(part).map(char::len_utf8).sum();
        offset - left..offset + right
    }
}

/// Path of a `file:` URI. Other schemes, like the ones of unsaved files, have none.
pub fn uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    // `file://servidor/carpeta` is a network folder on Windows.
    let (host, path) = rest.split_at(rest.find('/')?);
    let mut bytes = Vec::new();
    let mut chars = path.bytes();
    while let Some(b) = chars.next() {
        if b != b'%' {
            bytes.push(b);
            continue;
        }
        let hex = [chars.next()?, chars.next()?];
        let hex = std::str::from_utf8(&hex).ok()?;
        bytes.push(u8::from_str_radix(hex, 16).ok()?);
    }
    let path = String::from_utf8(bytes).ok()?;
    let is_drive = |p: &str| {
        let b = p.as_bytes();
        b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':'
    };
    if is_drive(&path) {
        return Some(path[1..].replace('/', "\\"));
    }
    if !host.is_empty() && host != "localhost" {
        return Some(format!("\\\\{}{}", host, path.replace('/', "\\")));
    }
    Some(path)
}

pub fn path_to_uri(path: &str) -> String {
    // What `canonicalize` adds on Windows.
    let (path, network) = match path.strip_prefix(r"\\?\UNC\") {
        Some(rest) => (rest.to_string(), true),
        None => {
            let path = path.strip_prefix(r"\\?\").unwrap_or(path);
            match path.strip_prefix(r"\\") {
                Some(rest) => (rest.to_string(), true),
                None => (path.to_string(), false),
            }
        }
    };
    let is_windows = network || path.as_bytes().get(1) == Some(&b':');
    let path = if is_windows {
        path.replace('\\', "/")
    } else {
        path
    };
    let mut uri = String::from("file://");
    if !network && !path.starts_with('/') {
        uri.push('/');
    }
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{:02X}", b));
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_counted_as_the_editor_does() {
        let s = Source::new("añ🚀b\r\n\nfin".into());
        // The rocket takes two units and four bytes.
        for (offset, position) in [(0, (0, 0)), (3, (0, 2)), (7, (0, 4)), (8, (0, 5))] {
            assert_eq!(s.position(offset), position);
            assert_eq!(s.offset(position.0, position.1), offset);
        }
        assert_eq!(s.offset(0, 99), 8);
        assert_eq!(s.offset(2, 1), 12);
        assert_eq!(s.offset(9, 0), s.as_str().len());
        assert_eq!(s.line(0), "añ🚀b");
        assert_eq!(s.word_at(1), 0..3);
    }

    #[test]
    fn changes_replace_a_range() {
        let mut s = Source::new("decir \"🚀\"\n".into());
        let change = json::parse(
            r#"{"range":{"start":{"line":0,"character":7},"end":{"line":0,"character":9}},"text":"ñ"}"#,
        );
        s.change(&change.unwrap());
        assert_eq!(s.as_str(), "decir \"ñ\"\n");
        s.change(&json::parse(r#"{"text":"x"}"#).unwrap());
        assert_eq!(s.as_str(), "x");
    }

    #[test]
    fn uris_and_paths_are_the_same_place() {
        for (uri, path) in [
            ("file:///home/ana/mi%20app/a%C3%B1o.urx", "/home/ana/mi app/año.urx"),
            ("file:///C%3A/Users/a.urx", r"C:\Users\a.urx"),
            ("file://servidor/x/a.urx", r"\\servidor\x\a.urx"),
        ] {
            assert_eq!(uri_to_path(uri).as_deref(), Some(path));
            assert_eq!(path_to_uri(path), uri);
        }
        assert_eq!(uri_to_path("file:///c:/a.urx").as_deref(), Some(r"c:\a.urx"));
        assert_eq!(path_to_uri(r"\\?\C:\a.urx"), "file:///C%3A/a.urx");
        assert_eq!(uri_to_path("untitled:Sin-1"), None);
        assert_eq!(uri_to_path("file:///a%2"), None);
    }
}
