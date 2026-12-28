//! zombie.characters.PlayerCraftHistory: how often and when a player crafted each recipe, as a save stores it.
use std::collections::BTreeMap;

use crate::java;
use crate::java_nio::{ByteBuffer, ByteBufferWriter};

/// zombie.characters.PlayerCraftHistory.CraftHistoryEntry
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CraftHistoryEntry {
    pub craft_count: i32,
    pub last_craft_time: f64,
}

/// zombie.characters.PlayerCraftHistory, the saved map (a HashMap in the original; ordered here).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerCraftHistory {
    pub craft_history: BTreeMap<String, CraftHistoryEntry>,
}

const MAX_HISTORY_SIZE: usize = 20;
const MAX_RETAINED_ENTRIES: usize = 10;

impl PlayerCraftHistory {
    /// zombie.characters.PlayerCraftHistory.addCraftHistoryCraftedEvent
    pub fn add_crafted_event(&mut self, craft_type: &str, hours_survived: f64) {
        let new = CraftHistoryEntry {
            craft_count: 0,
            last_craft_time: 0.0,
        };
        let entry = self.craft_history.entry(craft_type.to_string());
        let entry = entry.or_insert(new);
        entry.craft_count += 1;
        entry.last_craft_time = hours_survived;
        if self.craft_history.len() > MAX_HISTORY_SIZE {
            self.cleanup_history();
        }
    }

    /// zombie.characters.PlayerCraftHistory.cleanupHistory: the latest and the 10 most crafted stay (of equals, those
    /// the original's HashMap gives last)
    fn cleanup_history(&mut self) {
        let names: Vec<String> = self.craft_history.keys().cloned().collect();
        let keys: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut entries: Vec<(String, CraftHistoryEntry)> = java::hash_map_order(&keys)
            .into_iter()
            .map(|i| (names[i].clone(), self.craft_history[&names[i]]))
            .collect();
        self.craft_history.clear();
        entries.sort_by(|a, b| a.1.last_craft_time.total_cmp(&b.1.last_craft_time));
        self.craft_history.extend(entries.last().cloned());
        entries.sort_by_key(|e| e.1.craft_count);
        let kept = entries.into_iter().rev().take(MAX_RETAINED_ENTRIES);
        self.craft_history.extend(kept);
    }

    /// zombie.characters.PlayerCraftHistory.save: count, Java UTF-16 key, craft count and last time for each entry.
    pub fn save(&self, output: &mut ByteBufferWriter) {
        output.put_int(self.craft_history.len() as i32);
        for (key, entry) in &self.craft_history {
            let units: Vec<u16> = key.encode_utf16().collect();
            output.put_int(units.len() as i32);
            for unit in units {
                output.put_short(unit as i16);
            }
            output.put_int(entry.craft_count);
            output.put_double(entry.last_craft_time);
        }
    }

    /// zombie.characters.PlayerCraftHistory.load: each key as a char count and Java chars (UTF-16 units).
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let mut h = PlayerCraftHistory::default();
        let entry_count = b.get_int()?;
        for _ in 0..entry_count {
            let key_char_count = b.get_int()?;
            let mut units = Vec::new();
            for _ in 0..key_char_count {
                units.push(b.get_char()?);
            }
            let key = String::from_utf16_lossy(&units);
            let craft_count = b.get_int()?;
            let last_craft_time = b.get_double()?;
            h.craft_history.insert(
                key,
                CraftHistoryEntry {
                    craft_count,
                    last_craft_time,
                },
            );
        }
        Ok(h)
    }
}
