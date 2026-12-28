//! zombie.radio.media.RecordedMedia: the save's table of recorded media (CDs, VHS tapes) that items refer to by index.
use std::collections::HashMap;

use super::media_data::MediaData;
use crate::java::{self, JavaRandom};
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// zombie.radio.media.RecordedMedia, the part a save stores (`recorded_media.bin`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordedMedia {
    /// Media ids by index, as the save stores them. `register` (from the Lua `OnInitRecordedMedia` handler) appends
    /// ids the file does not have (`MediaLibrary::register`).
    pub indexes: Vec<String>,
    pub legacy_listened_lines: Vec<String>,
    /// `homeVhsSpawned` (a `HashSet<Short>`) in insertion order, without repeats
    pub home_vhs_spawned: Vec<i16>,
}

/// The whole zombie.radio.media.RecordedMedia: what a save stores, and the media the Lua registered this session.
#[derive(Clone, Debug, Default)]
pub struct MediaLibrary {
    pub saved: RecordedMedia,
    /// `mediaDataMap`'s values in registration order; `by_id` is its keys
    pub media: Vec<MediaData>,
    by_id: HashMap<String, usize>,
    /// `categories`, in the order they appeared, each with its list of `categorizedMap`
    pub categories: Vec<(String, Vec<usize>)>,
    /// `retailVhsSpawnTable` and `retailCdSpawnTable`: common, rare and exceptional
    retail_vhs: [Vec<usize>; 3],
    retail_cds: [Vec<usize>; 3],
    /// `requiresSaving`, which starts true
    saved_once: bool,
}

/// zombie.radio.media.RecordedMedia.getMediaTypeForCategory: -1 for null, 0 for a CD, 1 for a tape.
pub fn get_media_type_for_category(category: Option<&str>) -> i8 {
    match category {
        None => -1,
        Some(c) if java::equals_ignore_case(c, "cds") => 0,
        Some(_) => 1,
    }
}

impl MediaLibrary {
    /// zombie.radio.media.RecordedMedia.load on a player's own world: the ids and the spawned tapes of `data` (`None`:
    /// no file). What was read before an error stays (the original logs it), so the error is returned with the state.
    pub fn load(&mut self, data: Option<&[u8]>) -> Result<(), String> {
        self.saved.indexes.clear();
        match data {
            Some(d) => self.saved.read(d),
            None => Ok(()),
        }
    }

    /// The second half of zombie.radio.media.RecordedMedia.init, after `OnInitRecordedMedia`: the retail spawn tables.
    /// Returns what it logs for a category nobody registered.
    pub fn fill_spawn_tables(&mut self) -> Vec<String> {
        let mut logged = Vec::new();
        for (name, cds) in [("CDs", true), ("Retail-VHS", false)] {
            let mut table: [Vec<usize>; 3] = Default::default();
            match self.category(name) {
                Some(list) => {
                    for &i in list {
                        let rarity = match self.media[i].spawning {
                            1 => 1,
                            2 => 2,
                            _ => 0,
                        };
                        table[rarity].push(i);
                    }
                }
                None => logged.push(format!("categorizedMap with {name} is empty")),
            }
            if cds {
                self.retail_cds = table;
            } else {
                self.retail_vhs = table;
            }
        }
        logged
    }

    /// `categorizedMap.get(category)`
    fn category(&self, name: &str) -> Option<&[usize]> {
        self.categories
            .iter()
            .find(|(c, _)| c == name)
            .map(|(_, l)| l.as_slice())
    }

    /// zombie.radio.media.RecordedMedia.register: the new medium's position in `media`; None (logged) for a known id.
    pub fn register(
        &mut self,
        category: &str,
        id: &str,
        item_display_name: Option<String>,
        spawning: i32,
    ) -> Option<usize> {
        if self.by_id.contains_key(id) {
            return None;
        }
        let index = match self.saved.indexes.iter().position(|i| i == id) {
            Some(i) => i as i16,
            None => {
                self.saved.indexes.push(id.to_string());
                (self.saved.indexes.len() - 1) as i16
            }
        };
        let at = self.media.len();
        self.media.push(MediaData {
            id: id.to_string(),
            item_display_name,
            index,
            category: Some(category.to_string()),
            spawning: spawning.max(0),
            ..MediaData::default()
        });
        self.by_id.insert(id.to_string(), at);
        match self.categories.iter_mut().find(|(c, _)| c == category) {
            Some((_, l)) => l.push(at),
            None => self.categories.push((category.to_string(), vec![at])),
        }
        self.saved_once = false;
        Some(at)
    }

    /// zombie.radio.media.RecordedMedia.getMediaData
    pub fn get_media_data(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// zombie.radio.media.RecordedMedia.getMediaDataFromIndex
    pub fn get_media_data_from_index(&self, index: i16) -> Option<usize> {
        self.get_media_data(self.saved.indexes.get(usize::try_from(index).ok()?)?)
    }

    /// zombie.radio.media.RecordedMedia.getIndexForMediaData
    pub fn get_index_for_media_data(&self, at: usize) -> i16 {
        let id = &self.media[at].id;
        (self.saved.indexes.iter().position(|i| i == id)).map_or(-1, |i| i as i16)
    }

    /// zombie.radio.media.RecordedMedia.getAllMediaForType / getAllMediaForCategory: the media `keep` takes, in
    /// mediaDataMap's order, then sorted by their translated names (`MediaNameSorter`; `names` by position in `media`).
    pub fn get_all_media(&self, keep: impl Fn(&MediaData) -> bool, names: &[String]) -> Vec<usize> {
        let ids: Vec<&str> = self.media.iter().map(|m| m.id.as_str()).collect();
        let mut list: Vec<usize> = java::hash_map_order(&ids)
            .into_iter()
            .filter(|i| keep(&self.media[*i]))
            .collect();
        list.sort_by(|a, b| java::compare_to_ignore_case(&names[*a], &names[*b]));
        list
    }

    /// zombie.radio.media.RecordedMedia.getRandomFromCategory. An error is the exception of an empty common table.
    pub fn get_random_from_category<R: JavaRandom>(
        &mut self,
        cat: &str,
        rand: &mut RandAbstract<R>,
    ) -> Result<Option<usize>, String> {
        let Some(list) = self.category(cat) else {
            return Ok(None);
        };
        let table = if java::equals_ignore_case(cat, "cds") {
            &self.retail_cds
        } else if java::equals_ignore_case(cat, "retail-vhs") {
            &self.retail_vhs
        } else {
            if java::equals_ignore_case(cat, "home-vhs") && rand.next_range(0, 1000) < 200 {
                // categorizedMap.get("Home-VHS"), which is `cat` itself when it has that spelling
                let list = match cat {
                    "Home-VHS" => list,
                    _ => self
                        .category("Home-VHS")
                        .ok_or("java.lang.NullPointerException")?,
                };
                let at = list[rand.next_range(0, list.len() as i32) as usize];
                let index = self.media[at].index;
                if !self.saved.home_vhs_spawned.contains(&index) {
                    self.saved.home_vhs_spawned.push(index);
                    self.saved_once = false;
                    return Ok(Some(at));
                }
            }
            return Ok(None);
        };
        let chance = rand.next_range(0, 1000);
        let mut rarity = &table[match chance {
            ..100 => 2,
            100..400 => 1,
            _ => 0,
        }];
        if rarity.is_empty() {
            rarity = &table[0];
        }
        if rarity.is_empty() {
            return Err("java.lang.IndexOutOfBoundsException".to_string());
        }
        Ok(Some(
            rarity[rand.next_range(0, rarity.len() as i32) as usize],
        ))
    }

    /// zombie.radio.media.RecordedMedia.save: the bytes of `recorded_media.bin`, None when nothing changed since the last.
    pub fn save(&mut self) -> Option<Vec<u8>> {
        if self.saved_once {
            return None;
        }
        self.saved_once = true;
        Some(self.saved.save())
    }
}

impl RecordedMedia {
    /// zombie.radio.media.RecordedMedia.load: version, the ids, (version 1) the listened lines, the spawned home VHS
    /// indexes. The original logs and keeps what it read when the file is broken; this returns the error.
    pub fn load(data: &[u8]) -> Result<Self, String> {
        let mut m = RecordedMedia::default();
        m.read(data)?;
        Ok(m)
    }

    /// The file half of `load`, onto what this one already has.
    fn read(&mut self, data: &[u8]) -> Result<(), String> {
        let mut b = ByteBuffer::wrap(data);
        let version = b.get_int()?;
        let size = b.get_int()?;
        for _ in 0..size {
            self.indexes.push(read_string(&mut b)?);
        }
        if version == 1 {
            let size = b.get_int()?;
            for _ in 0..size {
                self.legacy_listened_lines.push(read_string(&mut b)?);
            }
        }
        let size = b.get_int()?;
        for _ in 0..size {
            let index = b.get_short()?;
            if !self.home_vhs_spawned.contains(&index) {
                self.home_vhs_spawned.push(index);
            }
        }
        Ok(())
    }

    /// zombie.radio.media.RecordedMedia.getMediaDataFromIndex: the id at `index` where `registered` says a MediaData
    /// exists for it (`getMediaData(id) != null`).
    pub fn get_media_data_from_index(
        &self,
        index: i16,
        registered: &dyn Fn(&str) -> bool,
    ) -> Option<&str> {
        let id = self.indexes.get(usize::try_from(index).ok()?)?;
        registered(id).then_some(id.as_str())
    }

    /// zombie.radio.media.RecordedMedia.save: version 2, the `indexes` strings, and the `home_vhs_spawned` shorts in
    /// their HashSet's order.
    pub fn save(&self) -> Vec<u8> {
        let mut w = ByteBufferWriter::new();
        w.put_int(2);
        w.put_int(self.indexes.len() as i32);
        for id in &self.indexes {
            write_string(&mut w, Some(id));
        }
        w.put_int(self.home_vhs_spawned.len() as i32);
        let spawned: Vec<i32> = self.home_vhs_spawned.iter().map(|i| (*i).into()).collect();
        for at in java::int_hash_map_order(&spawned) {
            w.put_short(self.home_vhs_spawned[at]);
        }
        w.bytes().to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_media_save_load_roundtrip() {
        let orig = RecordedMedia {
            indexes: vec![
                "RM_Woodcraft_Ep1".to_string(),
                "RM_LifeAndLiving_Cooking".to_string(),
                "RM_HomeVHS_01".to_string(),
            ],
            legacy_listened_lines: Vec::new(),
            home_vhs_spawned: vec![2],
        };
        let bytes1 = orig.save();
        let loaded = RecordedMedia::load(&bytes1).expect("load recorded_media.bin");
        assert_eq!(loaded, orig);
        assert_eq!(loaded.save(), bytes1);
    }
}
