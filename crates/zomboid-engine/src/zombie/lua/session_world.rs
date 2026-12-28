//! What the session's Lua UI sees of the world around the player. The world scene owns the world of the game: it makes,
//! fills and saves the chunks and the player's inventory (`Saves/<mode>/<name>`); the menu session reads them back from
//! those files as Continue does, so both sides hold the same containers without sharing sprite or room indexes.
//! Ownership restructured: in the original both are the one IsoWorld. The session's IsoChunkMap follows the player
//! (IsoChunkMap.ProcessChunkPos moves it one chunk at a time there); only the 3x3 chunks around the player are read
//! again, as nothing in the UI looks further, and those the vehicles and the stories ask for (`bring_chunks`).
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::client_boot::MenuSession;
use super::world_init_host::ChunkTables;
use crate::java;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::game_states::game_loading_state::GameLoadingHost;
use crate::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use crate::zombie::iso::chunk_save::SaveLoadContext;
use crate::zombie::iso::iso_chunk::{IsoChunk, JobType};
use crate::zombie::iso::iso_chunk_map::{shared_key, ChunkStatics, IsoChunkMap};
use crate::zombie::world::dictionary_data::DictionaryData;

type Stamp = (SystemTime, u64);

fn stamp(p: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// What the session has read back from the save so far.
#[derive(Default)]
pub struct SavedWorldFollow {
    /// The chunk files read, or that failed, by (wx, wy)
    chunks: HashMap<(i32, i32), Stamp>,
    /// players.db as last read for a new game's inventory
    inventory: Option<Stamp>,
    inventory_read: bool,
    frame: u32,
}

impl MenuSession {
    /// Once per frame in the game, after `sync_player`: the dictionary and the inventory of a new game once the world
    /// scene has saved them, then at most one chunk file that is new or has changed.
    pub fn follow_saved_world(&mut self) -> Result<(), String> {
        let Some(p) = self.world_load.player0.clone() else {
            return Ok(());
        };
        let dir = PathBuf::from(GameLoadingHost::current_save_dir(self));
        if !self.dictionary_ready(&dir)? {
            return Ok(());
        }
        // a player that Continue loaded has its inventory
        let new_game = self.world_load.player.is_none();
        let db = dir.join("players.db");
        let saved = (new_game && !self.world_load.follow.inventory_read)
            .then(|| stamp(&db))
            .flatten()
            .filter(|now| self.world_load.follow.inventory != Some(*now));
        if let Some(now) = saved {
            self.world_load.follow.inventory = Some(now);
            // the row is first written without the inventory; a row being written is read again at its next stamp
            let Some(loaded) = self
                .read_saved_player(&db, 1)
                .filter(|l| !l.character.saved_items.is_empty())
            else {
                return Ok(());
            };
            self.world_load.follow.inventory_read = true;
            let mut ip = p.player.borrow_mut();
            let (c, from) = (&mut ip.character, loaded.character);
            c.inventory = from.inventory;
            c.saved_items = from.saved_items;
            c.saved_inventory = from.saved_inventory;
            c.left_hand = from.left_hand;
            c.right_hand = from.right_hand;
            c.visual = from.visual;
            ip.worn_items = loaded.worn_items;
            drop(ip);
            p.inventory.lists.borrow_mut().clear();
            p.inv_page_dirty.set(true);
            super::timed_action::weapon_changed(&self.lm.statics, &p)
                .map_err(|e| format!("IsoPlayer.load Weapon: {e:?}"))?;
            // the hotbar made from the empty player: IsoGameCharacter.setWornItem's event
            let env = self.lm.env.clone();
            let player = super::exposed_player::object(&p);
            self.lm
                .statics
                .events
                .trigger_event("OnClothingUpdated", &env, &mut self.lm.thread, &[player])
                .map_err(|e| format!("{e:?}"))?;
        }
        let center = {
            let ip = p.player.borrow();
            let m = &ip.character.moving;
            (fastfloor(m.x / 8.0), fastfloor(m.y / 8.0))
        };
        self.recenter_chunks(center);
        // shortcut: the files are looked at every 8th frame, every frame if a container's change must show at once
        self.world_load.follow.frame = self.world_load.follow.frame.wrapping_add(1);
        if self.world_load.follow.frame % 8 != 1 {
            return Ok(());
        }
        let mut near: Vec<(i32, i32)> = (-1..=1)
            .flat_map(|dy| (-1..=1).map(move |dx| (center.0 + dx, center.1 + dy)))
            .collect();
        near.sort_by_key(|k| (k.0 - center.0).abs() + (k.1 - center.1).abs());
        for (wx, wy) in near {
            let file = dir
                .join("map")
                .join(wx.to_string())
                .join(format!("{wy}.bin"));
            let Some(now) = stamp(&file) else {
                continue;
            };
            if self.world_load.follow.chunks.get(&(wx, wy)) == Some(&now) {
                continue;
            }
            self.world_load.follow.chunks.insert((wx, wy), now);
            let data = crate::vfs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            self.take_meta_grid();
            let replaced = self.replace_chunk(wx, wy, &data);
            self.lend_meta_grid();
            replaced?;
            p.inv_page_dirty.set(true);
            break;
        }
        Ok(())
    }

    /// Reads the asked chunks that are not here, or whose file changed: at most one a call, those of `first` before the
    /// others; the others are given back.
    /// NOT the original's: there every loaded chunk is in the one IsoWorld.
    pub fn bring_chunks(
        &mut self,
        mut wanted: BTreeSet<(i32, i32)>,
        first: &BTreeSet<(i32, i32)>,
    ) -> Result<BTreeSet<(i32, i32)>, String> {
        if wanted.is_empty() || !matches!(*self.world_load.chunk_tables.borrow(), Some(Ok(_))) {
            return Ok(wanted);
        }
        let map = PathBuf::from(GameLoadingHost::current_save_dir(self)).join("map");
        let (now, later): (Vec<_>, Vec<_>) = wanted.iter().partition(|c| first.contains(c));
        for (wx, wy) in now.into_iter().chain(later) {
            let file = map.join(wx.to_string()).join(format!("{wy}.bin"));
            let Some(now) = stamp(&file) else {
                continue;
            };
            wanted.remove(&(wx, wy));
            if self.world_load.follow.chunks.get(&(wx, wy)) == Some(&now) {
                continue;
            }
            self.world_load.follow.chunks.insert((wx, wy), now);
            let data = crate::vfs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            self.take_meta_grid();
            let replaced = self.replace_chunk(wx, wy, &data);
            self.lend_meta_grid();
            replaced?;
            break;
        }
        Ok(wanted)
    }

    /// The chunk loads' tables; a new game's were made before the world scene wrote `WorldDictionary.bin`.
    fn dictionary_ready(&mut self, dir: &Path) -> Result<bool, String> {
        if matches!(*self.world_load.chunk_tables.borrow(), Some(Ok(_))) {
            return Ok(true);
        }
        let file = dir.join("WorldDictionary.bin");
        if self.world_load.tables_without_dictionary.borrow().is_none() || !file.is_file() {
            return Ok(false);
        }
        let data = crate::vfs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let dictionary = DictionaryData::load_from_byte_buffer(&data)?;
        let made = self.world_load.tables_without_dictionary.take();
        if let Some(mut t) = made {
            t.dictionary = dictionary;
            *self.world_load.chunk_tables.borrow_mut() = Some(Ok(t));
        }
        Ok(true)
    }

    /// The session's chunk map around chunk `center`: the loaded chunks take their new places, those that fall out of
    /// it are let go.
    fn recenter_chunks(&mut self, center: (i32, i32)) {
        let mut guard = self.world_load.grid.borrow_mut();
        let grid = &mut *guard;
        let Some(cell) = grid.cell.as_mut() else {
            return;
        };
        let (map, st) = (&mut cell.chunk_map[0], &mut grid.chunks);
        if (map.world_x, map.world_y) == center {
            return;
        }
        map.set_initial_pos(center.0, center.1);
        map.chunks_swap_a.fill(None);
        map.chunks_swap_b.fill(None);
        let w = st.chunk_grid_width;
        let mut gone = Vec::new();
        for (key, c) in &st.shared_chunks {
            let chunk = &st.chunks[*c];
            let (x, y) = (chunk.wx - center.0 + w / 2, chunk.wy - center.1 + w / 2);
            if x >= 0 && y >= 0 && x < w && y < w {
                place(map, w, x, y, *c);
            } else {
                gone.push((*key, *c, (chunk.wx, chunk.wy)));
            }
        }
        for (key, c, at) in gone {
            st.shared_chunks.remove(&key);
            st.chunks[c] = IsoChunk::new(0, 0);
            st.store_chunk(c);
            self.world_load.follow.chunks.remove(&at);
            forget_squares(&self.lm.statics.state, at);
        }
    }

    /// Puts the chunk of a chunk file at (wx, wy) of the session's chunk map (IsoChunk.LoadFromDiskOrBuffer, then
    /// loadInWorldStreamerThread as the World Streamer runs it).
    fn replace_chunk(&mut self, wx: i32, wy: i32, data: &[u8]) -> Result<(), String> {
        let lua = super::chunk_reread::before(&self.lm.statics, (wx, wy));
        let client = self.lm.statics.state.client.borrow().clone();
        let scripts = client
            .as_ref()
            .and_then(|c| c.shared.get())
            .map(|s| &s.scripts)
            .ok_or("ScriptManager")?;
        let tables = self.world_load.chunk_tables.clone();
        let mut tables = tables.borrow_mut();
        let Some(Ok(t)) = tables.as_mut() else {
            return Ok(());
        };
        let ChunkTables {
            sprites,
            alias,
            dictionary,
            recorded_media,
            recorded_media_lua,
            item_factory,
            ..
        } = &mut **t;
        let meta_grid = self.world_load.meta_grid.as_mut().ok_or("IsoMetaGrid")?;
        let items = match item_factory.take() {
            Some(made) => InventoryItemFactory::from_tables(dictionary, made),
            None => {
                let mut items = InventoryItemFactory::new(
                    dictionary,
                    scripts,
                    recorded_media.clone(),
                    recorded_media_lua,
                );
                items.set_flatpack_sprites(sprites, alias);
                items
            }
        };
        // the game's `Rand` stays the world scene's: this second reading of the chunk draws from its own
        let mut rand = RandAbstract::new(java::Random::new(0));
        let has_lot_header = meta_grid
            .get_header(wx.div_euclid(32), wy.div_euclid(32))
            .is_some();
        let loaded = IsoChunk::load_from_disk_or_buffer(
            data,
            wx,
            wy,
            &mut SaveLoadContext {
                sprites: &mut *sprites,
                alias,
                dictionary,
                items: &items,
                meta_grid: &mut *meta_grid,
                rand: &mut rand,
                has_lot_header,
            },
        );
        *item_factory = Some(items.into_tables());
        let mut ch = loaded?;
        ch.load_in_world_streamer_thread(sprites, meta_grid, alias, &mut |n| rand.next(n));
        ch.set_loaded();
        ch.job_type = JobType::None;
        ch.refs = vec![0];
        let mut guard = self.world_load.grid.borrow_mut();
        let grid = &mut *guard;
        grid.note_rooms(meta_grid);
        let Some(cell) = grid.cell.as_mut() else {
            return Ok(());
        };
        let c = slot(&mut grid.chunks, wx, wy);
        grid.chunks.chunks[c] = ch;
        let w = grid.chunks.chunk_grid_width;
        let map = &mut cell.chunk_map[0];
        let (x, y) = (wx - map.world_x + w / 2, wy - map.world_y + w / 2);
        if x >= 0 && y >= 0 && x < w && y < w {
            place(map, w, x, y, c);
        }
        drop(guard);
        drop(tables);
        super::chunk_reread::after(&self.lm.statics, lua)
            .map_err(|e| format!("the chunk ({wx}, {wy}) read again: {e:?}"))?;
        super::appliances::chunk_loaded(&self.lm.statics.state, (wx, wy));
        Ok(())
    }
}

/// Whether the session's map has the chunk at (wx, wy).
pub(super) fn has_chunk(state: &super::exposed_methods::State, (wx, wy): (i32, i32)) -> bool {
    let grid = state.world_grid.borrow();
    grid.as_ref().is_some_and(|g| {
        let g = g.borrow();
        let w = g.chunks.chunk_grid_width;
        let Some(map) = g.cell.as_ref().map(|c| &c.chunk_map[0]) else {
            return false;
        };
        let place = (wx - map.world_x + w / 2, wy - map.world_y + w / 2);
        (0..w).contains(&place.0)
            && (0..w).contains(&place.1)
            && g.chunks.shared_chunks.contains_key(&shared_key(wx, wy))
    })
}

fn place(map: &mut IsoChunkMap, w: i32, x: i32, y: i32, c: usize) {
    let i = (w * y + x) as usize;
    let chunks = if map.read_buffer_a {
        &mut map.chunks_swap_a
    } else {
        &mut map.chunks_swap_b
    };
    if let Some(s) = chunks.get_mut(i) {
        *s = Some(c);
    }
}

/// The chunk object at (wx, wy), a stored or new one when there is none.
fn slot(st: &mut ChunkStatics, wx: i32, wy: i32) -> usize {
    let key = shared_key(wx, wy);
    if let Some(&c) = st.shared_chunks.get(&key) {
        return c;
    }
    let c = st.chunk_store.pop_front().unwrap_or_else(|| {
        st.chunks.push(IsoChunk::new(0, 0));
        st.chunks.len() - 1
    });
    st.shared_chunks.insert(key, c);
    c
}

/// The Lua lists of the objects of a chunk's squares are made again from the chunk now there.
fn forget_squares(state: &super::exposed_methods::State, (wx, wy): (i32, i32)) {
    for ((x, y, _), q) in state.squares.borrow().iter() {
        if (x.div_euclid(8), y.div_euclid(8)) == (wx, wy) {
            q.forget_objects();
        }
    }
}
