//! se.krka.kahlua.j2se.KahluaTableImpl: the live table of the VM and the save form of a Lua table (object and
//! square `modData`).
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::java_nio::{
    read_string, read_string_stream, write_string, write_string_stream, ByteBuffer,
    ByteBufferWriter,
};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{
    cast_string, classes, identity_hash_code, rstr, JavaClass, JavaFunction, KeyHasher, Object,
    TableRef, Throwable, R,
};

/// A Lua value as a saved table can hold it.
#[derive(Clone, Debug, PartialEq)]
pub enum LuaValue {
    String(String),
    Number(f64),
    Boolean(bool),
    Table(KahluaTable),
}

/// se.krka.kahlua.j2se.KahluaTableImpl: entries in first-insertion order (`rawset` of an existing key replaces the
/// value in place). That is the original's order too: `J2SEPlatform.newTable` backs every table with a
/// `LinkedHashMap` (an earlier note here said "hash order", which was wrong).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KahluaTable {
    pub entries: Vec<(LuaValue, LuaValue)>,
}

/// Raw key equality: strings and booleans by value, numbers as `Double.equals` (bit pattern), tables by identity
/// (two loaded tables are never the same key).
fn same_key(a: &LuaValue, b: &LuaValue) -> bool {
    match (a, b) {
        (LuaValue::String(x), LuaValue::String(y)) => x == y,
        (LuaValue::Number(x), LuaValue::Number(y)) => x.to_bits() == y.to_bits(),
        (LuaValue::Boolean(x), LuaValue::Boolean(y)) => x == y,
        _ => false,
    }
}

impl KahluaTable {
    /// The live table this saved one is (KahluaTableImpl.load fills a live table directly; here the saved form
    /// is read first and becomes live when the Lua first reaches it): every entry rawset in the saved order, a
    /// nested table as its own live table.
    pub fn to_live(&self) -> TableRef {
        let t = KahluaTableImpl::new_ref();
        let obj = |v: &LuaValue| match v {
            LuaValue::String(s) => Object::str(s),
            LuaValue::Number(d) => Object::Number(*d),
            LuaValue::Boolean(b) => Object::Boolean(*b),
            LuaValue::Table(t) => Object::Table(t.to_live()),
        };
        for (k, v) in &self.entries {
            KahluaTableImpl::rawset(&t, obj(k), obj(v));
        }
        t
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.rawset for a non-nil value.
    pub fn rawset(&mut self, key: LuaValue, value: LuaValue) {
        match self.entries.iter_mut().find(|(k, _)| same_key(k, &key)) {
            Some(e) => e.1 = value,
            None => self.entries.push((key, value)),
        }
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.rawset with a nil value: the key is removed.
    pub fn rawset_nil(&mut self, key: &LuaValue) {
        self.entries.retain(|(k, _)| !same_key(k, key));
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.rawget: `None` is nil.
    pub fn rawget(&self, key: &LuaValue) -> Option<&LuaValue> {
        self.entries
            .iter()
            .find(|(k, _)| same_key(k, key))
            .map(|(_, v)| v)
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.getKeyByte: a string is 0, a number 1, anything else -1.
    fn key_byte(k: &LuaValue) -> i8 {
        match k {
            LuaValue::String(_) => 0,
            LuaValue::Number(_) => 1,
            _ => -1,
        }
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.getValueByte: string 0, number 1, boolean 3, table 2.
    fn value_byte(v: &LuaValue) -> i8 {
        match v {
            LuaValue::String(_) => 0,
            LuaValue::Number(_) => 1,
            LuaValue::Boolean(_) => 3,
            LuaValue::Table(_) => 2,
        }
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.save (ByteBuffer): the number of entries that can be saved, then each with
    /// its type byte (an entry whose key is neither a string nor a number is skipped).
    pub fn save(&self, w: &mut ByteBufferWriter) {
        let count = self
            .entries
            .iter()
            .filter(|(k, v)| Self::key_byte(k) != -1 && Self::value_byte(v) != -1)
            .count();
        w.put_int(count as i32);
        for (k, v) in &self.entries {
            let (kb, vb) = (Self::key_byte(k), Self::value_byte(v));
            if kb != -1 && vb != -1 {
                Self::save_value(w, kb, k);
                Self::save_value(w, vb, v);
            }
        }
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.save (ByteBuffer, byte, Object)
    fn save_value(w: &mut ByteBufferWriter, sbyt: i8, o: &LuaValue) {
        w.put(sbyt);
        match o {
            LuaValue::String(s) => write_string(w, Some(s)),
            LuaValue::Number(d) => w.put_double(*d),
            LuaValue::Boolean(b) => w.put(i8::from(*b)),
            LuaValue::Table(t) => t.save(w),
        }
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.load (ByteBuffer, int): a count, then typed keys and values (world
    /// version 25 and later; older saves stored string keys only).
    pub fn load(b: &mut ByteBuffer, world_version: i32) -> Result<Self, String> {
        let mut t = KahluaTable::default();
        t.load_into(b, world_version)?;
        Ok(t)
    }

    /// The same read into an existing table (`this.load(input, WorldVersion)`): the table is wiped after the count
    /// is read, and a failure part-way leaves the entries read before it (a nested table that fails is dropped
    /// whole, since the original sets it only after it has loaded).
    pub fn load_into(&mut self, b: &mut ByteBuffer, world_version: i32) -> Result<(), String> {
        let count = b.get_int()?;
        self.entries.clear();
        for _ in 0..count {
            if world_version >= 25 {
                let key_byte = b.get()?;
                let key = Self::load_value(b, world_version, key_byte)?;
                let value_byte = b.get()?;
                let value = Self::load_value(b, world_version, value_byte)?;
                self.rawset(key, value);
            } else {
                let value_byte = b.get()?;
                let key = LuaValue::String(read_string(b)?);
                let value = Self::load_value(b, world_version, value_byte)?;
                self.rawset(key, value);
            }
        }
        Ok(())
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.load(DataInputStream, int): as the ByteBuffer form, but into this table
    /// without wiping it (entries already there stay unless a loaded key replaces them), with strings as
    /// `GameWindow.ReadString(DataInputStream)`, and a boolean true only for byte 1.
    pub fn load_stream(&mut self, b: &mut ByteBuffer, world_version: i32) -> Result<(), String> {
        let count = b.get_int()?;
        for _ in 0..count {
            if world_version >= 25 {
                let key_byte = b.get()?;
                let key = Self::load_value_stream(b, world_version, key_byte)?;
                let value_byte = b.get()?;
                let value = Self::load_value_stream(b, world_version, value_byte)?;
                self.rawset(key, value);
            } else {
                let value_byte = b.get()?;
                let key = LuaValue::String(read_string_stream(b)?);
                let value = Self::load_value_stream(b, world_version, value_byte)?;
                self.rawset(key, value);
            }
        }
        Ok(())
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.load(DataInputStream, int, byte): a nested table is a new table.
    fn load_value_stream(
        b: &mut ByteBuffer,
        world_version: i32,
        sbyt: i8,
    ) -> Result<LuaValue, String> {
        Ok(match sbyt {
            0 => LuaValue::String(read_string_stream(b)?),
            1 => LuaValue::Number(b.get_double()?),
            3 => LuaValue::Boolean(b.get()? == 1),
            2 => {
                let mut t = KahluaTable::default();
                t.load_stream(b, world_version)?;
                LuaValue::Table(t)
            }
            _ => {
                return Err(format!(
                    "java.lang.RuntimeException: invalid lua table type {sbyt}"
                ))
            }
        })
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.save(DataOutputStream)
    pub fn save_stream(&self, w: &mut ByteBufferWriter) {
        w.put_int(self.entries.len() as i32);
        for (k, v) in &self.entries {
            Self::save_value_stream(w, k);
            Self::save_value_stream(w, v);
        }
    }

    fn save_value_stream(w: &mut ByteBufferWriter, val: &LuaValue) {
        match val {
            LuaValue::String(s) => {
                w.put(0);
                write_string_stream(w, Some(s));
            }
            LuaValue::Number(n) => {
                w.put(1);
                w.put_double(*n);
            }
            LuaValue::Table(t) => {
                w.put(2);
                t.save_stream(w);
            }
            LuaValue::Boolean(b) => {
                w.put(3);
                w.put(i8::from(*b));
            }
        }
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.load (ByteBuffer, int, byte)
    fn load_value(b: &mut ByteBuffer, world_version: i32, sbyt: i8) -> Result<LuaValue, String> {
        Ok(match sbyt {
            0 => LuaValue::String(read_string(b)?),
            1 => LuaValue::Number(b.get_double()?),
            3 => LuaValue::Boolean(b.get()? != 0),
            2 => LuaValue::Table(Self::load(b, world_version)?),
            _ => {
                return Err(format!(
                    "java.lang.RuntimeException: invalid lua table type {sbyt}"
                ))
            }
        })
    }
}

/// se.krka.kahlua.j2se.KahluaTableImpl as the VM uses it: a `LinkedHashMap` delegate (insertion order; putting an
/// existing key keeps its place, removing and putting again moves it to the end) and a metatable. `rawget` falls
/// through to the metatable's `rawget` for a missing key, as the original does. `reloadReplace` (a reload feature)
/// and the `Core.debug` data breakpoints are not ported.
#[derive(Default)]
pub struct KahluaTableImpl {
    entries: Vec<Option<(Object, Object)>>,
    /// Open addressing over `entries`: 0 for a free slot, else a slot of `entries` plus 1. Empty while the table has
    /// at most `SCANNED_ENTRIES`: the scripts make hundreds of thousands of small tables.
    index: Box<[u32]>,
    /// How many of `entries` are set.
    len: u32,
    pub metatable: Option<TableRef>,
}

/// Metatable hops before `rawget` gives up with the StackOverflowError a cycle of metatables throws in the original.
const RAWGET_CHAIN_LIMIT: usize = 10_000;

/// Tables up to this many entries are searched without an index.
const SCANNED_ENTRIES: usize = 8;

impl KahluaTableImpl {
    /// se.krka.kahlua.j2se.J2SEPlatform.newTable
    pub fn new_ref() -> TableRef {
        Rc::new(RefCell::new(KahluaTableImpl::default()))
    }

    /// The slot of `key` in `entries`.
    fn find(&self, key: &Object) -> Option<usize> {
        self.find_hashed(key, &mut None)
    }

    /// `find` with the key's hash, which the first table that needs it computes.
    fn find_hashed(&self, key: &Object, hash: &mut Option<usize>) -> Option<usize> {
        if self.index.is_empty() {
            return self
                .entries
                .iter()
                .position(|e| e.as_ref().is_some_and(|(k, _)| k.key_eq(key)));
        }
        let mask = self.index.len() - 1;
        let mut at = *hash.get_or_insert_with(|| Self::hash(key)) & mask;
        while self.index[at] != 0 {
            let i = self.index[at] as usize - 1;
            if self.entries[i].as_ref().is_some_and(|(k, _)| k.key_eq(key)) {
                return Some(i);
            }
            at = (at + 1) & mask;
        }
        None
    }

    fn hash(key: &Object) -> usize {
        let mut h = KeyHasher::default();
        key.key_hash(&mut h);
        std::hash::Hasher::finish(&h) as usize
    }

    /// Writes `index` again over `entries`, or drops it for a table a scan serves.
    fn rebuild_index(&mut self) {
        if self.entries.len() <= SCANNED_ENTRIES {
            self.index = Box::default();
            return;
        }
        self.index = vec![0; (self.entries.len() * 2).next_power_of_two()].into();
        for i in 0..self.entries.len() {
            self.index_entry(i);
        }
    }

    fn index_entry(&mut self, i: usize) {
        if let Some((k, _)) = &self.entries[i] {
            let mask = self.index.len() - 1;
            let mut at = Self::hash(k) & mask;
            while self.index[at] != 0 {
                at = (at + 1) & mask;
            }
            self.index[at] = i as u32 + 1;
        }
    }

    fn delegate_get(&self, key: &Object) -> Option<&Object> {
        self.entries[self.find(key)?].as_ref().map(|(_, v)| v)
    }

    fn delegate_put(&mut self, key: Object, value: Object) {
        match self.find(&key) {
            Some(i) => {
                if let Some(e) = self.entries[i].as_mut() {
                    e.1 = value;
                }
            }
            None => {
                // `Vec` alone would take room for 4 entries at once and then double: most tables hold 1 to 3
                if self.entries.len() == self.entries.capacity() {
                    self.entries.reserve_exact((self.entries.len() / 2).max(2));
                }
                self.entries.push(Some((key, value)));
                self.len += 1;
                // removed entries keep their index slot until the next rebuild, so `entries` bounds the slots in use
                let n = self.entries.len();
                if n > SCANNED_ENTRIES && n * 4 > self.index.len() * 3 {
                    self.rebuild_index();
                } else if !self.index.is_empty() {
                    self.index_entry(n - 1);
                }
            }
        }
    }

    fn delegate_remove(&mut self, key: &Object) {
        if let Some(i) = self.find(key) {
            self.entries[i] = None;
            self.len -= 1;
            if self.entries.len() > 32 && self.len as usize * 2 < self.entries.len() {
                self.entries.retain(Option::is_some);
                self.rebuild_index();
            }
        }
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.size
    pub fn size(&self) -> i32 {
        self.len as i32
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.isEmpty
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.wipe
    pub fn wipe(&mut self) {
        self.entries.clear();
        self.index = Box::default();
        self.len = 0;
    }

    /// Not in the original: moves the table's keys, values and metatable to `out` and leaves it empty
    /// (`vm::release`).
    pub(crate) fn take_references(&mut self, out: &mut Vec<Object>) {
        self.index = Box::default();
        self.len = 0;
        for (k, v) in std::mem::take(&mut self.entries).into_iter().flatten() {
            out.extend([k, v]);
        }
        out.extend(self.metatable.take().map(Object::Table));
    }

    /// `delegate.keySet().toArray()`: the keys in iteration order.
    pub fn keys(&self) -> Vec<Object> {
        self.entries
            .iter()
            .flatten()
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// `delegate.get(key)` without the metatable (what the iterator reads).
    pub fn get_direct(&self, key: &Object) -> Object {
        self.delegate_get(key).cloned().unwrap_or_default()
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.rawget(Object)
    pub fn rawget(t: &TableRef, key: &Object) -> R<Object> {
        if key.is_nil() {
            return Ok(Object::Nil);
        }
        let mut cur = t.clone();
        let mut hash = None;
        for _ in 0..RAWGET_CHAIN_LIMIT {
            let next = {
                let b = cur.borrow();
                if let Some((_, v)) = b
                    .find_hashed(key, &mut hash)
                    .and_then(|i| b.entries[i].as_ref())
                {
                    return Ok(v.clone());
                }
                match &b.metatable {
                    None => return Ok(Object::Nil),
                    Some(m) => m.clone(),
                }
            };
            cur = next;
        }
        Err(Throwable::stack_overflow())
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.rawset(Object, Object): nil removes the key; a nil key is stored like
    /// any other (`LinkedHashMap` takes a null key).
    pub fn rawset(t: &TableRef, key: Object, value: Object) {
        let mut b = t.borrow_mut();
        if value.is_nil() {
            b.delegate_remove(&key);
        } else {
            b.delegate_put(key, value);
        }
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.rawget(int)
    pub fn rawget_int(t: &TableRef, key: i32) -> R<Object> {
        Self::rawget(t, &Object::Number(f64::from(key)))
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.rawgetStr(Object): `(String) rawget(key)` (nil is null, any other
    /// non-string a ClassCastException).
    pub fn rawget_str(t: &TableRef, key: &str) -> R<Option<String>> {
        Ok(cast_string(&Self::rawget(t, &Object::str(key))?)?.map(|s| rstr(&s)))
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.rawgetInt(Object): a number's `intValue()`, else -1.
    pub fn rawget_int_of(t: &TableRef, key: &str) -> R<i32> {
        Ok(match Self::rawget(t, &Object::str(key))? {
            Object::Number(d) => d as i32,
            _ => -1,
        })
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.rawgetFloat(Object): a Double's `floatValue()`, a Float as it is, else
    /// -1.0F. A Lua table only holds a java.lang.Float when Lua stored an exposer static field in it (the port keeps
    /// those opaque, without their value): that case is not ported and throws.
    pub fn rawget_float(t: &TableRef, key: &str) -> R<f32> {
        match Self::rawget(t, &Object::str(key))? {
            Object::Number(d) => Ok(d as f32),
            Object::Userdata(u) if u.class().name == "java.lang.Float" => Err(Throwable::runtime(
                "not ported: KahluaTableImpl.rawgetFloat of a java.lang.Float",
            )),
            _ => Ok(-1.0),
        }
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.rawgetBool(Object): a boolean, else false.
    pub fn rawget_bool(t: &TableRef, key: &str) -> R<bool> {
        Ok(matches!(
            Self::rawget(t, &Object::str(key))?,
            Object::Boolean(true)
        ))
    }

    /// `(KahluaTableImpl) table.rawget(key)`: nil is null, any other non-table a ClassCastException.
    pub fn rawget_table(t: &TableRef, key: &str) -> R<Option<TableRef>> {
        match Self::rawget(t, &Object::str(key))? {
            Object::Nil => Ok(None),
            Object::Table(t) => Ok(Some(t)),
            o => Err(Throwable::class_cast(
                &o,
                "se.krka.kahlua.j2se.KahluaTableImpl",
            )),
        }
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.rawset(int, Object)
    pub fn rawset_int(t: &TableRef, key: i32, value: Object) {
        Self::rawset(t, Object::Number(f64::from(key)), value)
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.len
    pub fn len(t: &TableRef) -> R<i32> {
        let size = t.borrow().size();
        crate::se::krka::kahlua::vm::kahlua_util::len(t, 0, 2 * size)
    }

    /// The pairs of `iterator()` run to the end: the keys taken when it starts, each value read when reached.
    pub fn iterate_snapshot(t: &TableRef) -> Vec<(Object, Object)> {
        let keys = t.borrow().keys();
        keys.into_iter()
            .map(|k| {
                let v = t.borrow().get_direct(&k);
                (k, v)
            })
            .collect()
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.iterator: a function object over the keys present now.
    pub fn iterator(t: &TableRef) -> Object {
        let keys = t.borrow().keys();
        Object::Function(Rc::new(TableIterator {
            table: t.clone(),
            keys,
            key_index: Cell::new(0),
        }))
    }

    /// se.krka.kahlua.j2se.KahluaTableImpl.toString
    pub fn java_to_string(t: &TableRef) -> String {
        let hash = identity_hash_code(t);
        match Self::rawget(t, &Object::str("Type")) {
            Ok(Object::String(ty)) => format!("{} 0x{hash}", rstr(&ty)),
            _ => format!("table 0x{hash}"),
        }
    }
}

/// The anonymous `KahluaTableIterator` of `KahluaTableImpl.iterator()`.
pub struct TableIterator {
    table: TableRef,
    keys: Vec<Object>,
    key_index: Cell<usize>,
}

impl TableIterator {
    /// advance + getKey/getValue: the next pair, or none at the end.
    pub fn advance(&self) -> Option<(Object, Object)> {
        let i = self.key_index.get();
        let k = self.keys.get(i)?.clone();
        let v = self.table.borrow().get_direct(&k);
        self.key_index.set(i + 1);
        Some((k, v))
    }
}

impl JavaFunction for TableIterator {
    /// KahluaTableImpl$1.call
    fn call(&self, _thread: &mut KahluaThread, frame: &FrameRef, _n_arguments: i32) -> R<i32> {
        match self.advance() {
            Some((k, v)) => frame.push2(k, v),
            None => Ok(0),
        }
    }
    fn java_to_string(&self) -> String {
        format!(
            "se.krka.kahlua.j2se.KahluaTableImpl$1@{:x}",
            identity_hash_code(&self.table)
        )
    }
    fn class(&self) -> &'static JavaClass {
        &classes::TABLE_ITERATOR
    }
}

#[cfg(test)]
mod index_tests {
    use super::*;

    /// Against a plain list, through the sizes where the index appears, grows and is made again.
    #[test]
    fn puts_and_removals_keep_the_insertion_order_and_find_every_key() {
        let mut t = KahluaTableImpl::default();
        let mut list: Vec<(u32, u32)> = Vec::new();
        let key = |k: u32| match k % 2 {
            0 => Object::Number(f64::from(k)),
            _ => Object::str(&format!("k{k}")),
        };
        let mut random = 12345u32;
        for step in 0..20_000u32 {
            random = random.wrapping_mul(1_103_515_245).wrapping_add(12345);
            // grows for a while, then shrinks to nothing, over and over
            let (k, remove) = (random >> 16 & 255, (random >> 28) < 2 + step / 500 % 2 * 12);
            let at = list.iter().position(|e| e.0 == k);
            match (remove, at) {
                (true, Some(i)) => drop(list.remove(i)),
                (true, None) => {}
                (false, Some(i)) => list[i].1 = step,
                (false, None) => list.push((k, step)),
            }
            if remove {
                t.delegate_remove(&key(k));
            } else {
                t.delegate_put(key(k), Object::Number(f64::from(step)));
            }
            let number = |o: &Object| match o {
                Object::Number(n) => Some(*n as u32),
                _ => None,
            };
            assert_eq!(
                t.delegate_get(&key(k)).and_then(number),
                (!remove).then_some(step)
            );
            assert_eq!(t.size() as usize, list.len());
            if step % 97 == 0 {
                let entries = t.entries.iter().flatten();
                assert!(entries
                    .map(|(k, v)| (k, number(v)))
                    .zip(&list)
                    .all(|((k, v), e)| k.key_eq(&key(e.0)) && v == Some(e.1)));
                for e in &list {
                    assert_eq!(t.delegate_get(&key(e.0)).and_then(number), Some(e.1));
                }
            }
        }
    }
}
