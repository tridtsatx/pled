//! A small least-recently-used map capped by entry count and by bytes, for the
//! image caches (decoded cells, scaled boxes, encoded payloads). Recency is a
//! linear scan of the order queue: the caps keep it to a few dozen entries.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

#[cfg(test)]
#[path = "lru_tests.rs"]
mod lru_tests;

#[derive(Debug)]
pub struct Lru<K, V> {
    map: HashMap<K, (V, usize)>,
    order: VecDeque<K>,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl<K: Clone + Eq + Hash, V> Lru<K, V> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            bytes: 0,
            max_entries,
            max_bytes,
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Bytes of the entries kept, as their inserters weighed them.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn contains(&self, key: &K) -> bool {
        self.map.contains_key(key)
    }

    /// The entry, marked most recently used.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        if !self.map.contains_key(key) {
            return None;
        }
        self.touch(key);
        self.map.get(key).map(|(value, _)| value)
    }

    /// Keep `value` (weighing `size` bytes), then drop the least recently used
    /// entries past either cap. The newest entry always stays, even alone over
    /// the byte cap: a cache that cannot hold what was just asked for would
    /// ask again forever.
    pub fn insert(&mut self, key: K, value: V, size: usize) {
        self.remove(&key);
        self.bytes += size;
        self.map.insert(key.clone(), (value, size));
        self.order.push_back(key);
        while (self.map.len() > self.max_entries || self.bytes > self.max_bytes)
            && self.order.len() > 1
        {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some((_, size)) = self.map.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(size);
            }
        }
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let (value, size) = self.map.remove(key)?;
        self.bytes = self.bytes.saturating_sub(size);
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        Some(value)
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
        self.bytes = 0;
    }

    fn touch(&mut self, key: &K) {
        if let Some(pos) = self.order.iter().position(|k| k == key)
            && let Some(k) = self.order.remove(pos)
        {
            self.order.push_back(k);
        }
    }
}
