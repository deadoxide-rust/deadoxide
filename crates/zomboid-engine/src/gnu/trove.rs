//! GNU Trove's primitive hash maps, where the game shows their iteration order (what it writes to a save, for one).
//! Open addressing with a second hash, prime capacities and marked removals, as in `gnu.trove.impl.hash`.

/// gnu.trove.impl.PrimeFinder.primeCapacities, sorted
const PRIME_CAPACITIES: [i32; 245] = [
    3, 5, 7, 11, 17, 23, 31, 37, 43, 47, 67, 79, 89, 97, 137, 163, 179, 197, 277, 311, 331, 359,
    379, 397, 433, 557, 599, 631, 673, 719, 761, 797, 877, 953, 1039, 1117, 1201, 1277, 1361, 1439,
    1523, 1597, 1759, 1907, 2081, 2237, 2411, 2557, 2729, 2879, 3049, 3203, 3527, 3821, 4177, 4481,
    4831, 5119, 5471, 5779, 6101, 6421, 7057, 7643, 8363, 8963, 9677, 10243, 10949, 11579, 12203,
    12853, 14143, 15287, 16729, 17929, 19373, 20507, 21911, 23159, 24407, 25717, 28289, 30577,
    33461, 35863, 38747, 41017, 43853, 46327, 48817, 51437, 56591, 61169, 66923, 71741, 77509,
    82037, 87719, 92657, 97649, 102877, 113189, 122347, 133853, 143483, 155027, 164089, 175447,
    185323, 195311, 205759, 226379, 244703, 267713, 286973, 310081, 328213, 350899, 370661, 390647,
    411527, 452759, 489407, 535481, 573953, 620171, 656429, 701819, 741337, 781301, 823117, 905551,
    978821, 1070981, 1147921, 1240361, 1312867, 1403641, 1482707, 1562611, 1646237, 1811107,
    1957651, 2141977, 2295859, 2480729, 2625761, 2807303, 2965421, 3125257, 3292489, 3622219,
    3915341, 4283963, 4591721, 4961459, 5251529, 5614657, 5930887, 6250537, 6584983, 7244441,
    7830701, 8567929, 9183457, 9922933, 10503061, 11229331, 11861791, 12501169, 13169977, 14488931,
    15661423, 17135863, 18366923, 19845871, 21006137, 22458671, 23723597, 25002389, 26339969,
    28977863, 31322867, 34271747, 36733847, 39691759, 42012281, 44917381, 47447201, 50004791,
    52679969, 57955739, 62645741, 68543509, 73467739, 79383533, 84024581, 89834777, 94894427,
    100009607, 105359939, 115911563, 125291483, 137087021, 146935499, 158767069, 168049163,
    179669557, 189788857, 200019221, 210719881, 231823147, 250582987, 274174111, 293871013,
    317534141, 336098327, 359339171, 379577741, 400038451, 421439783, 463646329, 501165979,
    548348231, 587742049, 635068283, 672196673, 718678369, 759155483, 800076929, 842879579,
    927292699, 1002331963, 1096696463, 1175484103, 1270136683, 1344393353, 1437356741, 1518310967,
    1600153859, 1685759167, 1854585413, 2004663929, 2147483647,
];

/// gnu.trove.impl.PrimeFinder.nextPrime
fn next_prime(desired: i32) -> i32 {
    PRIME_CAPACITIES[PRIME_CAPACITIES.partition_point(|p| *p < desired)]
}

/// gnu.trove.impl.HashFunctions.fastCeil
fn fast_ceil(v: f32) -> i32 {
    let i = v as i32;
    if v - i as f32 > 0.0 {
        i + 1
    } else {
        i
    }
}

/// A key and the hash the Trove map of its type gives it.
pub trait TroveKey: Clone + Default + PartialEq {
    fn hash(&self) -> i32;
}

impl TroveKey for i64 {
    /// gnu.trove.impl.HashFunctions.hash(long)
    fn hash(&self) -> i32 {
        (self ^ ((*self as u64) >> 32) as i64) as i32
    }
}

impl TroveKey for String {
    /// gnu.trove.impl.hash.TObjectHash.hash: String.hashCode
    fn hash(&self) -> i32 {
        crate::java::string_hash_code(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Free,
    Full,
    Removed,
}

/// gnu.trove.map.hash.TLongObjectHashMap, also TLongIntHashMap (the same key set and order).
pub type TLongHashMap<V> = TroveHashMap<i64, V>;
/// gnu.trove.map.hash.TObjectIntHashMap<String>; its TObjectHash probes as TLongHash does.
pub type TStringIntHashMap = TroveHashMap<String, i32>;

/// A Trove hash map with the default capacity and load factor.
#[derive(Clone, Debug)]
pub struct TroveHashMap<K, V> {
    set: Vec<K>,
    states: Vec<State>,
    values: Vec<Option<V>>,
    size: i32,
    free: i32,
    max_size: i32,
}

const LOAD_FACTOR: f32 = 0.5;

impl<K: TroveKey, V> Default for TroveHashMap<K, V> {
    /// THash(10, 0.5F).setUp
    fn default() -> Self {
        let initial = fast_ceil(10.0 / LOAD_FACTOR);
        let capacity = next_prime(initial);
        let mut m = TroveHashMap {
            set: Vec::new(),
            states: Vec::new(),
            values: Vec::new(),
            size: 0,
            free: 0,
            max_size: 0,
        };
        m.allocate(capacity);
        m.compute_max_size();
        m
    }
}

impl<K: TroveKey, V> TroveHashMap<K, V> {
    fn allocate(&mut self, capacity: i32) {
        self.set = vec![K::default(); capacity as usize];
        self.states = vec![State::Free; capacity as usize];
        self.values = (0..capacity).map(|_| None).collect();
    }

    fn capacity(&self) -> i32 {
        self.states.len() as i32
    }

    /// THash.computeMaxSize
    fn compute_max_size(&mut self) {
        let capacity = self.capacity();
        self.max_size = (capacity - 1).min((capacity as f32 * LOAD_FACTOR) as i32);
        self.free = capacity - self.size;
    }

    pub fn len(&self) -> usize {
        self.size as usize
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    /// TLongObjectHashMap.clear: the capacity stays.
    pub fn clear(&mut self) {
        self.size = 0;
        self.free = self.capacity();
        self.set.fill(K::default());
        self.states.fill(State::Free);
        self.values.iter_mut().for_each(|v| *v = None);
    }

    /// TLongHash.index / indexRehashed
    fn index(&self, key: &K) -> Option<usize> {
        let length = self.capacity();
        let hash = key.hash() & i32::MAX;
        let mut index = hash % length;
        match self.states[index as usize] {
            State::Free => return None,
            State::Full if self.set[index as usize] == *key => return Some(index as usize),
            _ => {}
        }
        let probe = 1 + hash % (length - 2);
        let start = index;
        loop {
            index -= probe;
            if index < 0 {
                index += length;
            }
            let i = index as usize;
            match self.states[i] {
                State::Free => return None,
                State::Full if self.set[i] == *key => return Some(i),
                _ => {}
            }
            if index == start {
                return None;
            }
        }
    }

    pub fn contains_key(&self, key: K) -> bool {
        self.index(&key).is_some()
    }

    pub fn get(&self, key: K) -> Option<&V> {
        self.index(&key).and_then(|i| self.values[i].as_ref())
    }

    /// TLongHash.insertKey / insertKeyRehash: the key's slot, whether it is new and whether it took a free slot (the
    /// original throws on a full set, which postInsertHook never leaves).
    fn insert_key(&mut self, key: K) -> (usize, bool, bool) {
        let length = self.capacity();
        let hash = key.hash() & i32::MAX;
        let mut index = hash % length;
        let mut state = self.states[index as usize];
        if state == State::Free {
            self.insert_key_at(index as usize, key);
            return (index as usize, true, true);
        }
        if state == State::Full && self.set[index as usize] == key {
            return (index as usize, false, false);
        }
        let probe = 1 + hash % (length - 2);
        let start = index;
        let mut first_removed = None;
        loop {
            if state == State::Removed && first_removed.is_none() {
                first_removed = Some(index as usize);
            }
            index -= probe;
            if index < 0 {
                index += length;
            }
            let i = index as usize;
            state = self.states[i];
            if state == State::Free {
                let at = first_removed.unwrap_or(i);
                self.insert_key_at(at, key);
                return (at, true, first_removed.is_none());
            }
            if state == State::Full && self.set[i] == key {
                return (i, false, false);
            }
            if index == start {
                break;
            }
        }
        let at = first_removed.unwrap_or(start as usize);
        self.insert_key_at(at, key);
        (at, true, false)
    }

    fn insert_key_at(&mut self, index: usize, key: K) {
        self.set[index] = key;
        self.states[index] = State::Full;
    }

    /// TLongObjectHashMap.put and THash.postInsertHook
    pub fn put(&mut self, key: K, value: V) {
        let (index, new, used_free) = self.insert_key(key);
        self.values[index] = Some(value);
        if !new {
            return;
        }
        if used_free {
            self.free -= 1;
        }
        self.size += 1;
        if self.size > self.max_size || self.free == 0 {
            let capacity = if self.size > self.max_size {
                next_prime(self.capacity() << 1)
            } else {
                self.capacity()
            };
            self.rehash(capacity);
            self.compute_max_size();
        }
    }

    /// TLongObjectHashMap.rehash: the entries again, from the last slot to the first.
    fn rehash(&mut self, capacity: i32) {
        let set = std::mem::take(&mut self.set);
        let states = std::mem::take(&mut self.states);
        let mut values = std::mem::take(&mut self.values);
        self.allocate(capacity);
        for i in (0..set.len()).rev() {
            if states[i] == State::Full {
                let (index, _, _) = self.insert_key(set[i].clone());
                self.values[index] = values[i].take();
            }
        }
    }

    /// The entries in the order forEachEntry and the iterators give them: from the last slot to the first.
    pub fn iter(&self) -> impl Iterator<Item = (K, &V)> + '_ {
        let slots = self.set.iter().zip(&self.values).rev();
        slots.filter_map(|(k, v)| v.as_ref().map(|v| (k.clone(), v)))
    }

    /// The entries `keep` refuses go, through the iterator's remove(), which never compacts the table.
    pub fn retain(&mut self, mut keep: impl FnMut(K, &V) -> bool) {
        for i in (0..self.set.len()).rev() {
            if self.values[i]
                .as_ref()
                .is_some_and(|v| !keep(self.set[i].clone(), v))
            {
                self.values[i] = None;
                self.set[i] = K::default();
                self.states[i] = State::Removed;
                self.size -= 1;
            }
        }
    }
}
