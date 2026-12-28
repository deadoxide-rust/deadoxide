//! LRU for disposable immutable assets. Budget is accounted payload plus
//! estimated key/entry bytes, not allocator overhead or active external Arcs.
use std::{collections::HashMap, hash::Hash};
#[derive(Clone, Copy, Debug, Default)]
pub struct CacheStats {
    pub bytes: usize,
    pub budget: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub entries: usize,
}
impl CacheStats {
    pub fn add(&mut self, o: &Self) {
        self.bytes += o.bytes;
        self.budget += o.budget;
        self.hits += o.hits;
        self.misses += o.misses;
        self.evictions += o.evictions;
        self.entries += o.entries;
    }
}
pub struct ByteCache<K, V> {
    entries: HashMap<K, (V, usize, u64)>,
    limit: usize,
    clock: u64,
    stats: CacheStats,
}
impl<K: Eq + Hash + Clone, V> ByteCache<K, V> {
    pub fn new(budget: usize, limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            limit,
            clock: 0,
            stats: CacheStats {
                budget,
                ..Default::default()
            },
        }
    }
    pub fn get(&mut self, key: &K) -> Option<&V> {
        self.clock += 1;
        if let Some((v, _, stamp)) = self.entries.get_mut(key) {
            self.stats.hits += 1;
            *stamp = self.clock;
            Some(v)
        } else {
            self.stats.misses += 1;
            None
        }
    }
    pub fn insert(&mut self, key: K, value: V, payload: usize) {
        let bytes = payload.saturating_add(std::mem::size_of::<(K, V, usize, u64)>());
        if let Some((_, old, _)) = self.entries.remove(&key) {
            self.stats.bytes -= old;
        }
        if bytes > self.stats.budget || self.limit == 0 {
            return;
        }
        while self.stats.bytes > self.stats.budget - bytes || self.entries.len() >= self.limit {
            let Some(old) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, _, stamp))| *stamp)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            let (_, size, _) = self.entries.remove(&old).expect("LRU entry");
            self.stats.bytes -= size;
            self.stats.evictions += 1;
        }
        self.clock += 1;
        self.stats.bytes += bytes;
        self.entries.insert(key, (value, bytes, self.clock));
    }
    pub fn stats(&self) -> CacheStats {
        CacheStats {
            entries: self.entries.len(),
            ..self.stats
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evicts_lru_but_active_shared_values_survive() {
        let mut cache = ByteCache::new(400, 2);
        let a = std::sync::Arc::new(vec![1u8; 100]);
        cache.insert(1, a.clone(), 100);
        cache.insert(2, std::sync::Arc::new(vec![2; 100]), 100);
        assert!(cache.get(&1).is_some());
        cache.insert(3, std::sync::Arc::new(vec![3; 100]), 100);
        assert!(cache.get(&2).is_none());
        assert!(cache.get(&1).is_some());
        assert_eq!(a[0], 1);
        assert!(cache.stats().bytes <= 400);
        cache.insert(4, std::sync::Arc::new(vec![4; 500]), 500);
        assert!(cache.get(&4).is_none());
        assert_eq!(cache.stats().evictions, 1);
    }
}
