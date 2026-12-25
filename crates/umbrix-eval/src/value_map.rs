//! Text-keyed map that remembers insertion order, so walking `{ nombre: .., edad: .. }`
//! gives the fields as they were written.

use crate::text::Text;
use crate::value::Value;
use std::collections::HashMap;

/// Up to this many entries a plain search beats hashing.
const SMALL: usize = 8;

#[derive(Debug, Clone, Default)]
pub struct ValueMap {
    /// Removed entries leave a hole, so the others keep their place in `index`.
    entries: Vec<Option<(Text, Value)>>,
    len: usize,
    /// Only for maps that have outgrown `SMALL`.
    index: Option<HashMap<Text, usize>>,
}

impl ValueMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(n: usize) -> Self {
        Self {
            entries: Vec::with_capacity(n),
            ..Self::default()
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn position(&self, key: &str) -> Option<usize> {
        match &self.index {
            Some(index) => index.get(key).copied(),
            None => self
                .entries
                .iter()
                .position(|e| matches!(e, Some((k, _)) if k.as_str() == key)),
        }
    }

    /// Like `position`, but two uses of one name in a program share the same text.
    fn position_of(&self, key: &Text) -> Option<usize> {
        if self.index.is_none() {
            let same = |e: &Option<(Text, Value)>| matches!(e, Some((k, _)) if k.same(key));
            if let Some(i) = self.entries.iter().position(same) {
                return Some(i);
            }
        }
        self.position(key)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.position(key).is_some()
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.position(key)
            .and_then(|i| self.entries[i].as_ref())
            .map(|(_, v)| v)
    }

    pub fn get_name(&self, key: &Text) -> Option<&Value> {
        self.position_of(key)
            .and_then(|i| self.entries[i].as_ref())
            .map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        let i = self.position(key)?;
        self.entries[i].as_mut().map(|(_, v)| v)
    }

    /// Replacing a value keeps its position.
    pub fn insert(&mut self, key: impl Into<Text>, value: Value) {
        let key = key.into();
        if let Some(i) = self.position_of(&key) {
            self.entries[i] = Some((key, value));
            return;
        }
        if let Some(index) = &mut self.index {
            index.insert(key.clone(), self.entries.len());
        }
        self.entries.push(Some((key, value)));
        self.len += 1;
        if self.index.is_none() && self.entries.len() > SMALL {
            self.compact();
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let i = self.position(key)?;
        let (key, value) = self.entries[i].take()?;
        if let Some(index) = &mut self.index {
            index.remove(&key);
        }
        self.len -= 1;
        if self.entries.len() > SMALL && self.entries.len() > self.len * 2 {
            self.compact();
        }
        Some(value)
    }

    /// Closes the holes and rebuilds the index if the map is still big.
    fn compact(&mut self) {
        self.entries.retain(Option::is_some);
        self.index = (self.entries.len() > SMALL).then(|| {
            self.entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| e.as_ref().map(|(k, _)| (k.clone(), i)))
                .collect()
        });
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Text, &Value)> {
        self.entries.iter().flatten().map(|(k, v)| (k, v))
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
