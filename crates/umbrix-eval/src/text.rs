//! Shared text. Reading a variable does not copy its contents, `len` and `texto[i]` do not
//! walk it again, and `x += "..."` grows it in place when nobody else holds it.

use std::borrow::Borrow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

struct Inner {
    text: String,
    /// Number of characters plus one, or 0 while nobody has asked.
    chars: AtomicUsize,
}

#[derive(Clone)]
pub struct Text(Arc<Inner>);

impl Text {
    pub fn as_str(&self) -> &str {
        &self.0.text
    }

    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn char_count(&self) -> usize {
        match self.0.chars.load(Ordering::Relaxed) {
            0 => {
                let n = self.0.text.chars().count();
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
        if len == self.0.text.len() {
            return Some(Self::ascii(self.0.text.as_bytes()[i]));
        }
        self.0.text.chars().nth(i).map(Text::from)
    }

    /// Characters from `start` to `end`, both within the text.
    pub fn slice(&self, start: usize, end: usize) -> Text {
        if self.char_count() == self.0.text.len() {
            return Text::from(&self.0.text[start..end]);
        }
        let mut places = self.0.text.char_indices().map(|(at, _)| at);
        let from = places.nth(start).unwrap_or(self.0.text.len());
        let tail = &self.0.text[from..];
        let to = tail
            .char_indices()
            .nth(end - start)
            .map_or(tail.len(), |(at, _)| at);
        Text::from(&tail[..to])
    }

    pub fn push_str(&mut self, more: &str) {
        match Arc::get_mut(&mut self.0) {
            Some(inner) => {
                inner.text.push_str(more);
                *inner.chars.get_mut() = 0;
            }
            None => {
                let mut text = String::with_capacity((self.0.text.len() + more.len()) * 2);
                text.push_str(&self.0.text);
                text.push_str(more);
                *self = text.into();
            }
        }
    }

    /// One ready-made text per ASCII character.
    fn ascii(byte: u8) -> Text {
        static TABLE: OnceLock<Vec<Text>> = OnceLock::new();
        TABLE.get_or_init(|| (0u8..128).map(|b| Text::from((b as char).to_string())).collect())
            [byte as usize]
            .clone()
    }
}

impl Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        Self(Arc::new(Inner {
            text,
            chars: AtomicUsize::new(0),
        }))
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}

impl From<&String> for Text {
    fn from(text: &String) -> Self {
        text.clone().into()
    }
}

impl From<char> for Text {
    fn from(c: char) -> Self {
        if c.is_ascii() {
            Self::ascii(c as u8)
        } else {
            c.to_string().into()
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
            Ok(inner) => inner.text,
            Err(shared) => shared.text.clone(),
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
    fn growing_does_not_touch_other_holders() {
        let mut a = Text::from("ho");
        assert_eq!(a.char_count(), 2);
        let b = a.clone();
        a.push_str("la");
        a.push_str("ñ");
        assert_eq!((a.as_str(), b.as_str(), a.char_count()), ("holañ", "ho", 5));
    }
}
