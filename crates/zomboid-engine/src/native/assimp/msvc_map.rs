//! The iteration order of MSVC's `std::unordered_map` (the STL the game's Windows `jassimp64.dll` is built with: it
//! links the runtime statically and imports only `KERNEL32.dll`). The library exposes that order in two places:
//! `glTF2Importer::ImportAnimations` (`GatherSamplers`' `std::unordered_map<unsigned int, ...>`) and the FBX importer,
//! whose `fbx_unordered_map` is `std::unordered_map` when `_MSC_VER > 1500` (`FBXCompileConfig.h`; the `__GNUC___`
//! test there never holds, so the libc++ build uses `std::map`): `PropertyTable::GetUnparsedProperties` and a
//! material's `TextureMap`, both keyed by `std::string`.
//!
//! The table follows microsoft/STL `stl/inc/xhash` (`_Hash`): one doubly linked list of every element plus, per
//! bucket, the inclusive range `[lo, hi]` of its elements in that list; `std::hash` is 64-bit FNV-1a over the key's
//! bytes (`_Fnv1a_append_value` for an `unsigned int`, `_Hash_array_representation` over the characters for a
//! `std::string`); 8 buckets to start, `max_load_factor` 1.0, a new key goes in front of its bucket's range
//! (`_Find_last` walks the bucket back to `lo`), or at the end of the list when the bucket is empty; growing
//! (`_Desired_grow_bucket_count`) multiplies the bucket count by 8 below 512 buckets, and `_Forced_rehash` walks the
//! list once, moving each element in front of its new bucket.

/// the list's sentinel (`_Myhead`), also the "empty bucket" mark
const END: usize = 0;

const FNV_OFFSET_BASIS: u64 = 14_695_981_039_346_656_037;
const FNV_PRIME: u64 = 1_099_511_628_211;

/// `_Fnv1a_append_bytes`
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h = FNV_OFFSET_BASIS;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

/// `std::hash<K>` of MSVC's STL (`size_t` = 64 bits).
pub trait MsvcHash: Eq {
    fn msvc_hash(&self) -> u64;
}

impl MsvcHash for u32 {
    /// `_Fnv1a_append_value` over the little-endian bytes
    fn msvc_hash(&self) -> u64 {
        fnv1a(&self.to_le_bytes())
    }
}

impl MsvcHash for String {
    /// `_Hash_array_representation` over the characters
    fn msvc_hash(&self) -> u64 {
        fnv1a(self.as_bytes())
    }
}

struct Node<K, V> {
    /// `None` for the sentinel only
    key: Option<K>,
    value: Option<V>,
    hash: u64,
    prev: usize,
    next: usize,
}

/// `std::unordered_map<K, V>` with `operator[]`-style insertion and iteration in MSVC order.
pub struct MsvcMap<K, V> {
    /// node 0 is the sentinel
    nodes: Vec<Node<K, V>>,
    /// `_Vec`: `lo` and `hi` of each bucket, `END` for an empty bucket
    buckets: Vec<(usize, usize)>,
    mask: u64,
    size: usize,
}

/// `std::unordered_map<unsigned int, V>`
pub type UintMap<V> = MsvcMap<u32, V>;

impl<K: MsvcHash, V: Default> Default for MsvcMap<K, V> {
    fn default() -> Self {
        const MIN_BUCKETS: usize = 8;
        MsvcMap {
            nodes: vec![Node {
                key: None,
                value: None,
                hash: 0,
                prev: END,
                next: END,
            }],
            buckets: vec![(END, END); MIN_BUCKETS],
            mask: MIN_BUCKETS as u64 - 1,
            size: 0,
        }
    }
}

impl<K: MsvcHash, V: Default> MsvcMap<K, V> {
    fn unlink(&mut self, n: usize) {
        let (p, x) = (self.nodes[n].prev, self.nodes[n].next);
        self.nodes[p].next = x;
        self.nodes[x].prev = p;
    }

    /// link `n` (not in the list) just before `before`
    fn link_before(&mut self, n: usize, before: usize) {
        let after = self.nodes[before].prev;
        self.nodes[n].prev = after;
        self.nodes[n].next = before;
        self.nodes[after].next = n;
        self.nodes[before].prev = n;
    }

    /// `_Find_last`: the node holding `key`, or `Err(insert_before)`.
    fn find_last(&self, key: &K, hash: u64) -> Result<usize, usize> {
        let (lo, hi) = self.buckets[(hash & self.mask) as usize];
        if hi == END {
            return Err(END);
        }
        let mut w = hi;
        loop {
            if self.nodes[w].key.as_ref() == Some(key) {
                return Ok(w);
            }
            if w == lo {
                return Err(w);
            }
            w = self.nodes[w].prev;
        }
    }

    /// `_Desired_grow_bucket_count(n)` (`max_load_factor` 1.0)
    fn desired_grow_bucket_count(&self, n: usize) -> usize {
        let old = self.buckets.len();
        let req = 8usize.max((n as f32).ceil() as usize);
        if old >= req {
            old
        } else if old < 512 && old * 8 >= req {
            old * 8
        } else {
            req
        }
    }

    /// `_Forced_rehash(buckets)` for a table of unique keys.
    fn forced_rehash(&mut self, buckets: usize) {
        let buckets = buckets.next_power_of_two();
        self.buckets = vec![(END, END); buckets];
        self.mask = buckets as u64 - 1;
        let mut inserted = self.nodes[END].next;
        while inserted != END {
            let next_inserted = self.nodes[inserted].next;
            let b = (self.nodes[inserted].hash & self.mask) as usize;
            let (lo, _) = self.buckets[b];
            if lo == END {
                self.buckets[b] = (inserted, inserted);
            } else {
                // no equal key in the bucket: `[_Bucket_hi, _Bucket_lo]` is walked down to `lo` and the element
                // spliced in front of it
                self.unlink(inserted);
                self.link_before(inserted, lo);
                self.buckets[b].0 = inserted;
            }
            inserted = next_inserted;
        }
    }

    /// `operator[]` (`_Try_emplace`): the value of `key`, inserted (default constructed) when it is not there yet.
    pub fn entry(&mut self, key: K) -> &mut V {
        let hash = key.msvc_hash();
        let mut target = self.find_last(&key, hash);
        if let Ok(n) = target {
            return self.nodes[n].value.get_or_insert_with(V::default);
        }
        // `_Check_rehash_required_1`: max_load_factor() < float(size + 1) / float(bucket_count())
        if 1.0f32 < (self.size + 1) as f32 / self.buckets.len() as f32 {
            let n = self.desired_grow_bucket_count(self.size + 1);
            self.forced_rehash(n);
            target = self.find_last(&key, hash);
        }
        let before = match target {
            Ok(n) | Err(n) => n,
        };
        let idx = self.nodes.len();
        self.nodes.push(Node {
            key: Some(key),
            value: Some(V::default()),
            hash,
            prev: END,
            next: END,
        });
        // `_Insert_new_node_before`
        let insert_after = self.nodes[before].prev;
        self.link_before(idx, before);
        self.size += 1;
        let b = (hash & self.mask) as usize;
        let (lo, hi) = self.buckets[b];
        if lo == END {
            self.buckets[b] = (idx, idx);
        } else if lo == before {
            self.buckets[b].0 = idx;
        } else if hi == insert_after {
            self.buckets[b].1 = idx;
        }
        self.nodes[idx].value.get_or_insert_with(V::default)
    }

    /// The elements in iteration order.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        let mut cur = self.nodes[END].next;
        std::iter::from_fn(move || {
            while cur != END {
                let n = &self.nodes[cur];
                cur = n.next;
                if let (Some(k), Some(v)) = (n.key.as_ref(), n.value.as_ref()) {
                    return Some((k, v));
                }
            }
            None
        })
    }
}

/// The keys in the order a `std::unordered_map<std::string, ...>` (MSVC) iterates them when it was filled by
/// `operator[]` of each key in turn; a repeated key keeps its first place.
pub fn iteration_order(keys: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut m: MsvcMap<String, ()> = MsvcMap::default();
    for k in keys {
        m.entry(k);
    }
    m.iter().map(|(k, _)| k.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(keys: &[u32]) -> Vec<u32> {
        let mut m: UintMap<()> = UintMap::default();
        for &k in keys {
            m.entry(k);
        }
        m.iter().map(|(k, _)| *k).collect()
    }

    #[test]
    fn fnv1a_of_the_key_bytes() {
        // FNV-1a 64 of the bytes 00 00 00 00 and 01 00 00 00 (an independent computation)
        assert_eq!(0u32.msvc_hash(), 0x4d25_767f_9dce_13f5);
        assert_eq!(1u32.msvc_hash(), 0xad2a_ca77_4798_5764);
        // FNV-1a 64 of "a" (the published test vector)
        assert_eq!("a".to_string().msvc_hash(), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn repeated_keys_are_one_element() {
        assert_eq!(order(&[7, 7, 7]), vec![7]);
    }

    #[test]
    fn every_key_is_listed_once_across_rehashes() {
        let keys: Vec<u32> = (0..700).map(|i| (i * 37) % 1009).collect();
        let mut got = order(&keys);
        got.sort_unstable();
        let mut want = keys.clone();
        want.sort_unstable();
        want.dedup();
        assert_eq!(got, want);
    }
}
