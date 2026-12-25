//! Shared text. Reading a variable does not copy its contents, `len` and `texto[i]` do not
//! walk it again, and `x += "..."` grows it in place when nobody else holds it.

use std::borrow::Borrow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

/// Texts up to this many bytes go together with their counter, in one piece of memory. Most
/// of them do: names, keys, words, letters.
const SHORT: usize = 30;

#[derive(Clone)]
enum Content {
    /// Its first bytes, as many as the number says, are valid UTF-8.
    Short(u8, [u8; SHORT]),
    Long(String),
}

impl Content {
    #[inline]
    fn as_str(&self) -> &str {
        match self {
            // SAFETY: only `new` and `push_str` write the bytes, and they copy whole texts.
            Content::Short(len, bytes) => unsafe {
                std::str::from_utf8_unchecked(&bytes[..*len as usize])
            },
            Content::Long(s) => s,
        }
    }

    #[inline]
    fn new(text: &str) -> Self {
        if text.len() > SHORT {
            return Content::Long(text.to_string());
        }
        let mut bytes = [0; SHORT];
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        Content::Short(text.len() as u8, bytes)
    }

    #[inline]
    fn push_str(&mut self, more: &str) {
        match self {
            Content::Long(s) => s.push_str(more),
            Content::Short(len, bytes) => {
                let (start, end) = (*len as usize, *len as usize + more.len());
                if let Some(free) = bytes.get_mut(start..end) {
                    free.copy_from_slice(more.as_bytes());
                    *len = end as u8;
                    return;
                }
                let mut long = String::with_capacity(end * 2);
                long.push_str(self.as_str());
                long.push_str(more);
                *self = Content::Long(long);
            }
        }
    }
}

struct Inner {
    /// Number of characters plus one, or 0 while nobody has asked.
    chars: AtomicUsize,
    content: Content,
}

/// A text while it is being written. A short one needs no memory until it is finished.
pub struct Writer(Content);

impl Writer {
    #[inline]
    pub fn new() -> Self {
        Self(Content::Short(0, [0; SHORT]))
    }

    #[inline]
    pub fn push_str(&mut self, more: &str) {
        self.0.push_str(more);
    }

    pub fn push_int(&mut self, v: i64) {
        with_digits(v, |digits| self.0.push_str(digits));
    }

    pub fn finish(self) -> Text {
        Text::made(self.0)
    }
}

impl Default for Writer {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Write for Writer {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s);
        Ok(())
    }
}

#[derive(Clone)]
pub struct Text(Arc<Inner>);

impl Text {
    fn made(content: Content) -> Self {
        Self(Arc::new(Inner {
            chars: AtomicUsize::new(0),
            content,
        }))
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        self.0.content.as_str()
    }

    /// One text after the other.
    pub fn joined(a: &str, b: &str) -> Self {
        if a.len() + b.len() > SHORT {
            let mut all = String::with_capacity(a.len() + b.len());
            all.push_str(a);
            all.push_str(b);
            return Self::made(Content::Long(all));
        }
        let mut all = Content::new(a);
        all.push_str(b);
        Self::made(all)
    }

    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn char_count(&self) -> usize {
        match self.0.chars.load(Ordering::Relaxed) {
            0 => {
                let n = self.as_str().chars().count();
                self.0.chars.store(n + 1, Ordering::Relaxed);
                n
            }
            n => n - 1,
        }
    }

    /// The character at a position, as a text.
    pub fn char_at(&self, i: usize) -> Option<Text> {
        let len = self.char_count();
        if i >= len {
            return None;
        }
        let text = self.as_str();
        if len == text.len() {
            return Some(Self::ascii(text.as_bytes()[i]));
        }
        text.chars().nth(i).map(Text::from)
    }

    /// Characters from `start` to `end`, both within the text.
    pub fn slice(&self, start: usize, end: usize) -> Text {
        let text = self.as_str();
        if self.char_count() == text.len() {
            return Text::from(&text[start..end]);
        }
        let mut places = text.char_indices().map(|(at, _)| at);
        let from = places.nth(start).unwrap_or(text.len());
        let tail = &text[from..];
        let to = tail
            .char_indices()
            .nth(end - start)
            .map_or(tail.len(), |(at, _)| at);
        Text::from(&tail[..to])
    }

    pub fn push_str(&mut self, more: &str) {
        if let Some(inner) = Arc::get_mut(&mut self.0) {
            inner.content.push_str(more);
            *inner.chars.get_mut() = 0;
            return;
        }
        let len = self.len() + more.len();
        if len <= SHORT {
            *self = Self::joined(self, more);
            return;
        }
        // It will probably grow again.
        let mut text = String::with_capacity(len * 2);
        text.push_str(self);
        text.push_str(more);
        *self = Self::made(Content::Long(text));
    }

    /// One ready-made text per ASCII character.
    fn ascii(byte: u8) -> Text {
        static TABLE: OnceLock<Vec<Text>> = OnceLock::new();
        TABLE.get_or_init(|| (0u8..128).map(|b| Text::from((b as char).to_string())).collect())
            [byte as usize]
            .clone()
    }
}

/// The digits of a number, faster than the formatting of the standard library.
fn with_digits<T>(v: i64, take: impl FnOnce(&str) -> T) -> T {
    let mut digits = [0u8; 20];
    let mut at = digits.len();
    let mut rest = v.unsigned_abs();
    loop {
        at -= 1;
        digits[at] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    if v < 0 {
        at -= 1;
        digits[at] = b'-';
    }
    take(std::str::from_utf8(&digits[at..]).expect("only digits"))
}

/// Adds a number to a text.
pub fn write_int(out: &mut String, v: i64) {
    with_digits(v, |digits| out.push_str(digits));
}

impl Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        Self::made(match text.len() {
            ..=SHORT => Content::new(&text),
            _ => Content::Long(text),
        })
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self::made(Content::new(text))
    }
}

impl From<&String> for Text {
    fn from(text: &String) -> Self {
        text.as_str().into()
    }
}

impl From<char> for Text {
    fn from(c: char) -> Self {
        if c.is_ascii() {
            Self::ascii(c as u8)
        } else {
            Text::from(&*c.encode_utf8(&mut [0; 4]))
        }
    }
}

impl From<&Text> for Text {
    fn from(text: &Text) -> Self {
        text.clone()
    }
}

impl From<Text> for String {
    fn from(text: Text) -> Self {
        match Arc::try_unwrap(text.0) {
            Ok(Inner {
                content: Content::Long(text),
                ..
            }) => text,
            Ok(inner) => inner.content.as_str().to_string(),
            Err(shared) => shared.content.as_str().to_string(),
        }
    }
}

impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool {
        self.same(other) || self.as_str() == other.as_str()
    }
}

impl Eq for Text {}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialOrd for Text {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Text {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl Hash for Text {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl Borrow<str> for Text {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_count_characters() {
        for text in ["umbrix", "ñandú 🚀 fin"] {
            let t = Text::from(text);
            let chars: Vec<char> = text.chars().collect();
            assert_eq!(t.char_count(), chars.len());
            for (i, c) in chars.iter().enumerate() {
                assert_eq!(t.char_at(i).unwrap().as_str(), c.to_string());
            }
            assert!(t.char_at(chars.len()).is_none());
            for a in 0..=chars.len() {
                for b in a..=chars.len() {
                    let expected: String = chars[a..b].iter().collect();
                    assert_eq!(t.slice(a, b).as_str(), expected);
                }
            }
        }
    }

    #[test]
    fn numbers_are_written_like_the_library_does() {
        for v in [0, 7, -7, 10, 1234567890, i64::MAX, i64::MIN, -100] {
            let mut out = String::from(">");
            write_int(&mut out, v);
            assert_eq!(out, format!(">{v}"));
        }
    }

    #[test]
    fn short_texts_become_long_ones() {
        for step in ["a", "ñ", "🚀", "doce letras."] {
            let (mut text, mut writer, mut expected) = (Text::from(""), Writer::new(), String::new());
            for _ in 0..40 {
                text.push_str(step);
                writer.push_str(step);
                let before = expected.clone();
                expected.push_str(step);
                assert_eq!(text.as_str(), expected);
                assert_eq!(Text::joined(&before, step).as_str(), expected);
                assert_eq!(Text::from(expected.clone()).as_str(), expected);
                assert_eq!(String::from(Text::from(&expected)), expected);
            }
            writer.push_int(-120);
            assert_eq!(writer.finish().as_str(), expected + "-120");
        }
    }

    #[test]
    fn growing_does_not_touch_other_holders() {
        let mut a = Text::from("ho");
        assert_eq!(a.char_count(), 2);
        let b = a.clone();
        a.push_str("la");
        a.push_str("ñ");
        assert_eq!((a.as_str(), b.as_str(), a.char_count()), ("holañ", "ho", 5));
    }
}
