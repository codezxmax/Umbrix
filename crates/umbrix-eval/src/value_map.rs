//! Text-keyed map that remembers insertion order, so walking `{ nombre: .., edad: .. }`
//! gives the fields as they were written.

use crate::free::{freeing, Holder};
use crate::hash::hash;
use crate::text::Text;
use crate::value::Value;

/// Up to this many entries a plain search beats hashing.
const SMALL: usize = 8;

#[derive(Debug, Clone)]
struct Entry {
    /// Of the key. It is not worked out while the map is small.
    hash: u64,
    key: Text,
    value: Value,
}

#[derive(Debug, Clone, Default)]
pub struct ValueMap {
    /// In the order they were added. Removed ones leave a hole, so the others keep their
    /// place in `table`.
    entries: Vec<Option<Entry>>,
    len: usize,
    /// Only for maps that have outgrown `SMALL`: where the hash of a key leads, or the next
    /// free place after it, is its position in `entries` plus one. Zero is a free place.
    /// Its length is a power of two.
    table: Vec<u32>,
}

impl Holder for ValueMap {
    fn empty_into(&mut self, out: &mut Vec<Value>) {
        out.extend(self.entries.drain(..).flatten().map(|e| e.value));
    }
}

impl Drop for ValueMap {
    #[inline]
    fn drop(&mut self) {
        freeing(self);
    }
}

impl ValueMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(n: usize) -> Self {
        let mut map = Self::new();
        map.entries.reserve_exact(n);
        map
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn position(&self, key: &str) -> Option<usize> {
        if self.table.is_empty() {
            let same = |e: &Option<Entry>| e.as_ref().is_some_and(|e| e.key.as_str() == key);
            return self.entries.iter().position(same);
        }
        self.search(hash(key), |k| k.as_str() == key)
    }

    /// Like `position`, but two uses of one name in a program share the same text.
    #[inline]
    fn position_of(&self, key: &Text) -> Option<usize> {
        if self.table.is_empty() {
            let same = |e: &Option<Entry>| e.as_ref().is_some_and(|e| e.key.same(key));
            if let Some(i) = self.entries.iter().position(same) {
                return Some(i);
            }
        }
        self.position(key)
    }

    fn search(&self, hash: u64, is_it: impl Fn(&Text) -> bool) -> Option<usize> {
        let mask = self.table.len() - 1;
        let mut at = hash as usize & mask;
        loop {
            let i = match self.table[at] {
                0 => return None,
                next => next as usize - 1,
            };
            match &self.entries[i] {
                Some(e) if e.hash == hash && is_it(&e.key) => return Some(i),
                _ => at = (at + 1) & mask,
            }
        }
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.position(key).is_some()
    }

    fn at(&self, position: Option<usize>) -> Option<&Value> {
        self.entries[position?].as_ref().map(|e| &e.value)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.at(self.position(key))
    }

    pub fn get_name(&self, key: &Text) -> Option<&Value> {
        self.at(self.position_of(key))
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        let i = self.position(key)?;
        self.entries[i].as_mut().map(|e| &mut e.value)
    }

    /// Replacing a value keeps its position.
    pub fn insert(&mut self, key: impl Into<Text>, value: Value) {
        self.replace(&key.into(), value);
    }

    /// Like `insert`, and returns the value that was there.
    pub fn replace(&mut self, key: &Text, value: Value) -> Option<Value> {
        if let Some(i) = self.position_of(key) {
            let old = self.entries[i].as_mut().expect("its position is not a hole");
            return Some(std::mem::replace(&mut old.value, value));
        }
        let hash = if self.table.is_empty() { 0 } else { hash(key) };
        self.entries.push(Some(Entry {
            hash,
            key: key.clone(),
            value,
        }));
        self.len += 1;
        if self.table.is_empty() {
            if self.entries.len() > SMALL {
                self.compact();
            }
        } else if self.entries.len() * 4 > self.table.len() * 3 {
            self.compact();
        } else {
            self.note(hash, self.entries.len() - 1);
        }
        None
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let i = self.position(key)?;
        // Its place in the table leads to a hole from now on, which `search` skips.
        let gone = self.entries[i].take()?;
        self.len -= 1;
        if self.entries.len() > SMALL && self.entries.len() > self.len * 2 {
            self.compact();
        }
        Some(gone.value)
    }

    /// Writes in the table where an entry is.
    fn note(&mut self, hash: u64, position: usize) {
        let mask = self.table.len() - 1;
        let mut at = hash as usize & mask;
        while self.table[at] != 0 {
            at = (at + 1) & mask;
        }
        self.table[at] = u32::try_from(position + 1).expect("un mapa de más de 4 mil millones");
    }

    /// Closes the holes, and makes the table again if the map is still big.
    fn compact(&mut self) {
        self.entries.retain(Option::is_some);
        self.table.clear();
        if self.entries.len() <= SMALL {
            return;
        }
        // At least twice the entries, so there is always a free place to end a search.
        self.table.resize((self.entries.len() * 2).next_power_of_two(), 0);
        for i in 0..self.entries.len() {
            let entry = self.entries[i].as_mut().expect("the holes are gone");
            entry.hash = hash(&entry.key);
            let hash = entry.hash;
            self.note(hash, i);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Text, &Value)> {
        self.entries.iter().flatten().map(|e| (&e.key, &e.value))
    }

    pub fn keys(&self) -> impl Iterator<Item = &Text> {
        self.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.iter().map(|(_, v)| v)
    }
}

impl<K: Into<Text>> FromIterator<(K, Value)> for ValueMap {
    fn from_iter<I: IntoIterator<Item = (K, Value)>>(iter: I) -> Self {
        let mut map = Self::new();
        for (k, v) in iter {
            map.insert(k, v);
        }
        map
    }
}

impl<K: Into<Text>, const N: usize> From<[(K, Value); N]> for ValueMap {
    fn from(items: [(K, Value); N]) -> Self {
        items.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_across_changes() {
        let mut m: ValueMap = ["c", "a", "b"]
            .into_iter()
            .enumerate()
            .map(|(i, k)| (k, Value::Int(i as i64)))
            .collect();
        m.insert("c", Value::Int(9));
        assert!(matches!(m.remove("a"), Some(Value::Int(1))));
        m.insert("a", Value::Int(3));
        let keys: Vec<&str> = m.keys().map(|k| k.as_str()).collect();
        assert_eq!(keys, ["c", "b", "a"]);
        assert!(matches!(m.get("b"), Some(Value::Int(2))));
        assert!(matches!(m.get("a"), Some(Value::Int(3))));
        assert!(m.remove("zzz").is_none());
        assert_eq!(m.len(), 3);
    }

    /// Compares against a plain list through thousands of random changes.
    #[test]
    fn behaves_like_a_list_of_pairs() {
        let mut map = ValueMap::new();
        let mut list: Vec<(String, i64)> = Vec::new();
        let mut seed = 7u64;
        for step in 0..20_000i64 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            // The number of keys grows and shrinks around the limit of small maps.
            let keys = if (step / 1000) % 2 == 0 { 40 } else { 10 };
            let key = format!("k{}", (seed >> 33) % keys);
            if (seed >> 20).is_multiple_of(3) {
                let expected = list.iter().position(|(k, _)| *k == key).map(|i| list.remove(i).1);
                let got = map.remove(&key).map(|v| match v {
                    Value::Int(i) => i,
                    _ => unreachable!(),
                });
                assert_eq!(got, expected);
            } else {
                map.insert(key.as_str(), Value::Int(step));
                match list.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, v)) => *v = step,
                    None => list.push((key, step)),
                }
            }
            assert_eq!(map.len(), list.len());
            if step % 97 == 0 {
                let now: Vec<(String, i64)> = map
                    .iter()
                    .map(|(k, v)| (k.to_string(), if let Value::Int(i) = v { *i } else { 0 }))
                    .collect();
                assert_eq!(now, list);
                assert!(list.iter().all(|(k, _)| map.contains_key(k)));
            }
        }
    }
}
