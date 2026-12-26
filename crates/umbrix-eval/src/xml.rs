//! `xml.trocear`: cuts an XML text into tags and texts, a group at a time.
//!
//! It knows the five entities of XML and the numeric ones. What a DOCTYPE declares is skipped
//! and never read, so there are no external entities nor entities that expand.

use crate::text::Text;
use crate::value::Value;
use crate::value_map::ValueMap;
use std::collections::HashMap;

/// Attributes one tag may have.
const MAX_ATTRIBUTES: usize = 1000;

struct Reader<'a> {
    text: &'a str,
    at: usize,
    /// Names repeat thousands of times: each one is stored once.
    names: HashMap<&'a str, Text>,
}

/// `xml.trocear(texto, desde, cuantos)`: at most `count` pieces from a position. Gives the
/// pieces and the position that follows, or -1 at the end.
///
/// A piece is a text, `[name, attributes]` for a tag that opens or `[name]` for one that ends.
pub fn call(name: &str, args: &[Value]) -> Option<Result<Value, String>> {
    if name != "xml.trocear" {
        return None;
    }
    Some(match args {
        [Value::Text(text), rest @ ..] => {
            let number = |i: usize, default: i64| match rest.get(i) {
                Some(Value::Int(n)) => *n,
                _ => default,
            };
            pieces(text, number(0, 0).max(0) as usize, number(1, i64::MAX).max(1) as usize)
        }
        _ => Err("xml.trocear(texto, desde, cuantos) recibe un texto y dos enteros".into()),
    })
}

fn pieces(text: &str, from: usize, count: usize) -> Result<Value, String> {
    if from > text.len() || !text.is_char_boundary(from) {
        return Err("xml.trocear(): esa posición no es del texto".into());
    }
    let mut r = Reader {
        text,
        at: from,
        names: HashMap::new(),
    };
    if from == 0 && text.starts_with('\u{feff}') {
        r.at = 3;
    }
    let mut out = Vec::new();
    let mut words = String::new();
    // A text may come in several parts, between comments and CDATA.
    let mut has_text = false;
    loop {
        let rest = &text[r.at..];
        let Some(open) = rest.find('<') else {
            if !rest.is_empty() {
                r.decode(rest, &mut words)?;
                has_text = true;
            }
            r.at = text.len();
            break;
        };
        if open > 0 {
            r.decode(&rest[..open], &mut words)?;
            has_text = true;
            r.at += open;
        }
        let rest = &text[r.at..];
        if let Some(data) = rest.strip_prefix("<![CDATA[") {
            let end = data.find("]]>").ok_or_else(|| r.error("un CDATA sin terminar"))?;
            words.push_str(&data[..end]);
            has_text = true;
            r.at += 9 + end + 3;
            continue;
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            let end = comment.find("-->").ok_or_else(|| r.error("un comentario sin terminar"))?;
            r.at += 4 + end + 3;
            continue;
        }
        if rest.starts_with("<?") {
            let end = rest.find("?>").ok_or_else(|| r.error("una instrucción sin terminar"))?;
            r.at += end + 2;
            continue;
        }
        if rest.starts_with("<!") {
            r.skip_doctype()?;
            continue;
        }
        if has_text {
            out.push(Value::text(std::mem::take(&mut words)));
            has_text = false;
        }
        if out.len() >= count {
            break;
        }
        r.tag(&mut out)?;
    }
    if has_text {
        out.push(Value::text(words));
    }
    let next = if r.at >= text.len() { -1 } else { r.at as i64 };
    Ok(Value::list(vec![Value::list(out), Value::Int(next)]))
}

fn is_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b':' || b >= 0x80
}

fn is_name(b: u8) -> bool {
    is_name_start(b) || b.is_ascii_digit() || b == b'-' || b == b'.'
}

impl<'a> Reader<'a> {
    fn error(&self, what: &str) -> String {
        let line = self.text[..self.at].matches('\n').count() + 1;
        format!("XML inválido en la línea {}: {}", line, what)
    }

    fn peek(&self) -> u8 {
        self.text.as_bytes().get(self.at).copied().unwrap_or(0)
    }

    fn spaces(&mut self) -> bool {
        let start = self.at;
        while matches!(self.peek(), b' ' | b'\t' | b'\r' | b'\n') {
            self.at += 1;
        }
        self.at > start
    }

    fn name(&mut self) -> Result<&'a str, String> {
        let start = self.at;
        if is_name_start(self.peek()) {
            while is_name(self.peek()) {
                self.at += 1;
            }
            return Ok(&self.text[start..self.at]);
        }
        Err(self.error("se esperaba un nombre. Un '<' suelto se escribe &lt;"))
    }

    fn shared(&mut self, name: &'a str) -> Text {
        self.names.entry(name).or_insert_with(|| name.into()).clone()
    }

    fn tag(&mut self, out: &mut Vec<Value>) -> Result<(), String> {
        self.at += 1;
        if self.peek() == b'/' {
            self.at += 1;
            let name = self.name()?;
            self.spaces();
            if self.peek() != b'>' {
                return Err(self.error("una etiqueta de cierre mal escrita"));
            }
            self.at += 1;
            let name = self.shared(name);
            out.push(Value::list(vec![Value::Text(name)]));
            return Ok(());
        }
        let name = self.name()?;
        let name = self.shared(name);
        let mut attributes = ValueMap::new();
        loop {
            let apart = self.spaces();
            match self.peek() {
                b'>' => {
                    self.at += 1;
                    out.push(Value::list(vec![Value::Text(name), Value::map(attributes)]));
                    return Ok(());
                }
                b'/' if self.text.as_bytes().get(self.at + 1) == Some(&b'>') => {
                    self.at += 2;
                    out.push(Value::list(vec![Value::Text(name.clone()), Value::map(attributes)]));
                    out.push(Value::list(vec![Value::Text(name)]));
                    return Ok(());
                }
                0 if self.at >= self.text.len() => return Err(self.error("una etiqueta sin terminar")),
                _ if !apart => return Err(self.error("falta un espacio antes de un atributo")),
                _ => {}
            }
            let key = self.name()?;
            self.spaces();
            if self.peek() != b'=' {
                return Err(self.error(&format!("el atributo '{}' no tiene valor", key)));
            }
            self.at += 1;
            self.spaces();
            let quote = self.peek();
            if quote != b'"' && quote != b'\'' {
                return Err(self.error(&format!("el valor de '{}' va entre comillas", key)));
            }
            self.at += 1;
            let rest = &self.text[self.at..];
            let end = rest
                .find(quote as char)
                .ok_or_else(|| self.error(&format!("falta cerrar las comillas de '{}'", key)))?;
            if rest[..end].contains('<') {
                return Err(self.error("un '<' dentro de un atributo se escribe &lt;"));
            }
            let mut value = String::with_capacity(end);
            self.decode(&rest[..end], &mut value)?;
            self.at += end + 1;
            let key = self.shared(key);
            if attributes.contains_key(&key) {
                return Err(self.error(&format!("el atributo '{}' está dos veces", key)));
            }
            if attributes.len() >= MAX_ATTRIBUTES {
                return Err(self.error("una etiqueta con demasiados atributos"));
            }
            attributes.insert(key, Value::text(value));
        }
    }

    /// Adds a text with its entities replaced.
    fn decode(&self, raw: &str, out: &mut String) -> Result<(), String> {
        let mut rest = raw;
        while let Some(at) = rest.find(['&', '\r']) {
            out.push_str(&rest[..at]);
            if rest.as_bytes()[at] == b'\r' {
                // Every end of line is read as a single one.
                out.push('\n');
                rest = &rest[at + 1..];
                rest = rest.strip_prefix('\n').unwrap_or(rest);
                continue;
            }
            rest = &rest[at + 1..];
            let end = rest
                .bytes()
                .take(12)
                .position(|b| b == b';')
                .ok_or_else(|| self.error("un '&' suelto se escribe &amp;"))?;
            let name = &rest[..end];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => name
                    .strip_prefix("#x")
                    .map(|n| u32::from_str_radix(n, 16))
                    .or_else(|| name.strip_prefix('#').map(str::parse))
                    .and_then(Result::ok)
                    .filter(|n| *n >= 0x20 || matches!(n, 9 | 10 | 13))
                    .and_then(char::from_u32),
            };
            out.push(c.ok_or_else(|| self.error(&format!("no se conoce '&{};'", name)))?);
            rest = &rest[end + 1..];
        }
        out.push_str(rest);
        Ok(())
    }

    /// `<!DOCTYPE ... [ ... ]>`: finds where it ends without reading what it says.
    fn skip_doctype(&mut self) -> Result<(), String> {
        let (mut depth, mut quote) = (0, 0u8);
        for (i, b) in self.text.as_bytes()[self.at..].iter().enumerate() {
            match b {
                _ if quote != 0 => {
                    if *b == quote {
                        quote = 0;
                    }
                }
                b'"' | b'\'' => quote = *b,
                b'<' | b'[' => depth += 1,
                b']' => depth -= 1,
                b'>' => {
                    depth -= 1;
                    if depth <= 0 {
                        self.at += i + 1;
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        Err(self.error("un DOCTYPE sin terminar"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> String {
        match pieces(text, 0, usize::MAX) {
            Ok(v) => v.to_string(),
            Err(e) => format!("ERROR {}", e),
        }
    }

    #[test]
    fn tags_and_texts_are_told_apart() {
        assert_eq!(
            cut("<?xml version='1.0'?><a x=\"1 &amp; 2\"><!-- no -->ñ<![CDATA[<b>]]>&#241;&lt;<b/></a >"),
            "[[[a, { x: 1 & 2 }], ñ<b>ñ<, [b, {  }], [b], [a]], -1]"
        );
        assert_eq!(cut("<!DOCTYPE a [<!ENTITY x \"]>\"><!ELEMENT a ANY>]><a/>"), "[[[a, {  }], [a]], -1]");
    }

    #[test]
    fn groups_join_into_the_same_pieces() {
        let text = "<a>uno<b x='1'/>dos<c>tres</c></a>";
        let whole = cut(text);
        let (mut at, mut all) = (0, Vec::new());
        while at >= 0 {
            let part = pieces(text, at as usize, 2).unwrap();
            let Value::List(l) = &part else { panic!() };
            let l = l.borrow();
            let (Value::List(items), Value::Int(next)) = (&l[0], &l[1]) else { panic!() };
            all.extend(items.borrow().iter().cloned());
            assert!(*next == -1 || *next > at);
            at = *next;
        }
        assert_eq!(format!("[{}, -1]", Value::list(all)), whole);
    }

    #[test]
    fn mistakes_and_entities_of_others_are_errors() {
        for bad in [
            "<a", "<a x>", "<a x=1>", "<a x='1' x='2'>", "<a x='<'>", "&nada;", "a & b", "<1>",
            "&#0;", "&#xD800;", "<!-- ", "<![CDATA[", "<!DOCTYPE a [", "<a x='1'y='2'>", "</a b>", "&#x110000;",
        ] {
            assert!(cut(bad).starts_with("ERROR"), "{}", bad);
        }
    }
}
