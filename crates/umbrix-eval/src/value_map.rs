//! Text-keyed map that remembers insertion order, so walking `{ nombre: .., edad: .. }`
//! gives the fields as they were written.

use crate::value::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct ValueMap {
    entries: Vec<(String, Value)>,
    index: HashMap<String, usize>,
}

impl ValueMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.index.contains_key(key)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.index.get(key).map(|&i| &self.entries[i].1)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.index.get(key).map(|&i| &mut self.entries[i].1)
    }

    /// Replacing a value keeps its position.
    pub fn insert(&mut self, key: String, value: Value) {
        match self.index.get(&key) {
            Some(&i) => self.entries[i].1 = value,
            None => {
                self.index.insert(key.clone(), self.entries.len());
                self.entries.push((key, value));
            }
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let at = self.index.remove(key)?;
        for i in self.index.values_mut().filter(|i| **i > at) {
            *i -= 1;
        }
        Some(self.entries.remove(at).1)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.entries.iter().map(|(k, v)| (k, v))
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.entries.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.entries.iter().map(|(_, v)| v)
    }
}

impl FromIterator<(String, Value)> for ValueMap {
    fn from_iter<I: IntoIterator<Item = (String, Value)>>(iter: I) -> Self {
        let mut map = Self::new();
        for (k, v) in iter {
            map.insert(k, v);
        }
        map
    }
}

impl<const N: usize> From<[(String, Value); N]> for ValueMap {
    fn from(items: [(String, Value); N]) -> Self {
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
            .map(|(i, k)| (k.to_string(), Value::Int(i as i64)))
            .collect();
        m.insert("c".into(), Value::Int(9));
        assert!(matches!(m.remove("a"), Some(Value::Int(1))));
        m.insert("a".into(), Value::Int(3));
        assert_eq!(m.keys().collect::<Vec<_>>(), ["c", "b", "a"]);
        assert!(matches!(m.get("b"), Some(Value::Int(2))));
        assert!(matches!(m.get("a"), Some(Value::Int(3))));
        assert!(m.remove("zzz").is_none());
        assert_eq!(m.len(), 3);
    }
}
