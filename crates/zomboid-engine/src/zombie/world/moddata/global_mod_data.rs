//! zombie.world.moddata.GlobalModData: the world's Lua tables that the game's and mods' Lua keep by tag
//! (`ModData.getOrCreate`), saved in `global_mod_data.bin`.
use crate::java::hash_map_order_from;
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTable;
use crate::se::krka::kahlua::vm::object::TableRef;

/// zombie.world.moddata.GlobalModData: the `HashMap<String, KahluaTable>`, kept in first-put order (a later put of
/// the same tag replaces the table in place); `collect_table_names` gives the HashMap's iteration order.
/// The tables are in the saved form, or (`GlobalModData<TableRef>`) the live ones the Lua holds.
#[derive(Clone, Debug, PartialEq)]
pub struct GlobalModData<T = KahluaTable> {
    pub mod_data: Vec<(String, T)>,
    /// The buckets of the HashMap, which removals and `clear` keep.
    capacity: usize,
}

impl<T> Default for GlobalModData<T> {
    fn default() -> Self {
        GlobalModData {
            mod_data: Vec::new(),
            capacity: 16,
        }
    }
}

impl<T> GlobalModData<T> {
    /// zombie.world.moddata.GlobalModData.reset (the static `lastBlockSize`, which only sizes saving, is not modelled).
    pub fn reset(&mut self) {
        self.mod_data.clear();
    }

    /// zombie.world.moddata.GlobalModData.get
    pub fn get(&self, tag: &str) -> Option<&T> {
        self.mod_data.iter().find(|(t, _)| t == tag).map(|(_, v)| v)
    }

    /// zombie.world.moddata.GlobalModData.exists
    pub fn exists(&self, tag: &str) -> bool {
        self.get(tag).is_some()
    }

    /// zombie.world.moddata.GlobalModData.add
    pub fn add(&mut self, tag: String, table: T) {
        self.put(tag, table);
    }

    /// zombie.world.moddata.GlobalModData.remove
    pub fn remove(&mut self, tag: &str) -> Option<T> {
        let i = self.mod_data.iter().position(|(t, _)| t == tag)?;
        Some(self.mod_data.remove(i).1)
    }

    /// `HashMap.put`
    fn put(&mut self, tag: String, table: T) {
        match self.mod_data.iter_mut().find(|(t, _)| *t == tag) {
            Some(e) => e.1 = table,
            None => {
                self.mod_data.push((tag, table));
                if self.mod_data.len() * 4 > self.capacity * 3 {
                    self.capacity *= 2;
                }
            }
        }
    }

    /// zombie.world.moddata.GlobalModData.collectTableNames: the tags in the HashMap's iteration order.
    pub fn collect_table_names(&self) -> Vec<String> {
        let keys: Vec<&str> = self.mod_data.iter().map(|(t, _)| t.as_str()).collect();
        hash_map_order_from(&keys, self.capacity)
            .into_iter()
            .map(|i| keys[i].to_string())
            .collect()
    }
}

impl<T> GlobalModData<T> {
    /// zombie.world.moddata.GlobalModData.save: the bytes of `global_mod_data.bin`; `saved` gives a table's saved form.
    pub fn save(&self, saved: impl Fn(&T) -> KahluaTable) -> Vec<u8> {
        let mut w = ByteBufferWriter::new();
        w.put_int(253);
        w.put_int(self.mod_data.len() as i32);
        for tag in self.collect_table_names() {
            let Some(table) = self.get(&tag) else {
                continue;
            };
            let mut block = ByteBufferWriter::new();
            write_string(&mut block, Some(&tag));
            saved(table).save(&mut block);
            w.put_int(block.bytes().len() as i32);
            w.put_bytes(block.bytes());
        }
        w.bytes().to_vec()
    }
}

impl GlobalModData {
    /// zombie.world.moddata.GlobalModData.load over the bytes of the save's `global_mod_data.bin` (`None`: no file,
    /// nothing changes). The tables are dropped, then the world version, the count, and per table its block size
    /// (unused), tag and `KahluaTableImpl.load`. `Err` where the original throws (it rethrows as
    /// `IOException("Error loading GlobalModData.")`); the tables read before stay. `Core.isNoSave` is not
    /// modelled (false).
    pub fn load(&mut self, data: Option<&[u8]>) -> Result<(), String> {
        let Some(data) = data else {
            return Ok(());
        };
        self.mod_data.clear();
        let mut bb = ByteBuffer::wrap(data);
        let world_version = bb.get_int()?;
        let size = bb.get_int()?;
        for _ in 0..size {
            let _data_block_size = bb.get_int()?;
            let tag = read_string(&mut bb)?;
            let table = KahluaTable::load(&mut bb, world_version)?;
            self.put(tag, table);
        }
        Ok(())
    }
}

impl GlobalModData<TableRef> {
    /// zombie.world.moddata.GlobalModData.load into live tables (see the saved form's `load`).
    pub fn load_live(&mut self, data: Option<&[u8]>) -> Result<(), String> {
        if data.is_none() {
            return Ok(());
        }
        let mut saved = GlobalModData::<KahluaTable>::default();
        let r = saved.load(data);
        self.mod_data.clear();
        for (tag, table) in saved.mod_data {
            self.put(tag, table.to_live());
        }
        r
    }
}
