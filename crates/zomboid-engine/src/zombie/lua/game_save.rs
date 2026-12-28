//! zombie.GameWindow.save on the session: the files of the save whose state the session keeps. The files the world scene
//! writes (`map_ver.bin`, `map_sand.bin`, the chunks, `players.db`) stay its own; `map_meta.bin` is half and half.
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::exposed_global_objects::saved_table;
use crate::java::Random;
use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::game_states::game_loading_state::GameLoadingHost;
use crate::zombie::iso::chunk_save_worker;
use crate::zombie::iso::instance_tracker::{self, Format, Sort};
use crate::zombie::iso::map_meta::{keep_world_lists, world_lists_start, MapMeta, MetaSide};
use crate::zombie::iso::meta_tracker;

#[cfg(windows)]
const LINE_SEPARATOR: &str = "\r\n";
#[cfg(not(windows))]
const LINE_SEPARATOR: &str = "\n";

impl MenuSession {
    /// zombie.GameWindow.save(boolean) in single player, in its order. NOT PORTED: SavefileThumbnail.create (it draws the
    /// world; a loading world has no player yet, so the original makes none), VirtualVehicleManager.save (no vehicle
    /// is virtual here) and the native AnimalPopulationManager and MapCollisionData.
    pub(super) fn game_window_save(&mut self) -> Result<(), String> {
        chunk_save_worker::finish();
        let (save_world, tutorial) = {
            let g = self.lm.statics.state.game.borrow();
            (g.game_save_world.clone(), g.game_mode == "Tutorial")
        };
        let cache_dir = GameLoadingHost::cache_dir(self);
        // without a cell the original does nothing; a preview has no save to write to
        let cell = {
            let grid = self.world_load.grid.borrow();
            grid.cell.as_ref().map(|c| (c.width, c.height))
        };
        let Some((width, height)) = cell else {
            return Ok(());
        };
        if save_world.is_empty() || cache_dir.is_empty() || tutorial {
            return Ok(());
        }
        let l = &self.world_load;
        let trackers = [
            ("map_worldgen.bin", l.world_gen.save()),
            ("iTrack.bin", l.instance_tracker.save()),
            ("metadata.bin", meta_tracker::save(&l.helicopter, &l.alarms)),
            ("statistics.bin", l.statistics.save()),
        ];
        // InstanceTracker.exportFile(List.of("Item Spawns", "Container Rolls"), "ItemTracker.log", TEXT, KEY)
        let log: String = [instance_tracker::ITEMS, instance_tracker::CONTAINERS]
            .iter()
            .map(|g| (l.instance_tracker).export_group(g, Format::Text, Sort::Key, LINE_SEPARATOR))
            .collect();
        for (name, data) in trackers {
            self.write_to_save(name, &data);
            if name == "iTrack.bin" {
                self.write_logged(
                    &Path::new(&cache_dir).join("ItemTracker.log"),
                    log.as_bytes(),
                );
            }
        }
        self.trigger_event("OnSave");

        // IsoCell.save
        let mut w = ByteBufferWriter::new();
        w.put_int(width);
        w.put_int(height);
        w.put_int(32);
        self.write_to_save("map.bin", w.bytes());
        match self.game_time_bytes() {
            Ok(time) => self.write_to_save("map_t.bin", &time),
            Err(e) => self.world_load.logged.push(e),
        }
        self.save_zones(None)?;
        self.save_reanimated_players();
        self.not_ported("MapCollisionData.save (native)");

        // SGlobalObjects.save
        let systems: Vec<(String, Vec<u8>)> = {
            let g = self.lm.statics.state.global_objects.borrow();
            let of = |s: &std::rc::Rc<super::exposed_global_objects::SystemObject>| {
                (format!("gos_{}.bin", s.name), s.save())
            };
            g.server.systems.iter().map(of).collect()
        };
        for (name, data) in systems {
            self.write_to_save(&name, &data);
        }
        self.save_radio();
        self.save_global_mod_data()?;

        self.save_world_map();
        let fish = self.lm.statics.state.fish.borrow().save();
        self.write_to_save("fishingData.bin", &fish);
        let entities = self.world_load.systems.entities.save();
        self.write_to_save("entity_data.bin", &entities);
        Ok(())
    }

    fn save_world_map(&mut self) {
        // MapItem.SaveWorldMap
        let mut w = ByteBufferWriter::new();
        w.put_bytes(b"WMSY");
        w.put_int(253);
        super::exposed_map_symbols::get_singleton(&self.lm.statics)
            .symbols
            .borrow()
            .save(&mut w);
        self.write_to_save("map_symbols.bin", w.bytes());
        // WorldMapVisited.SaveAll
        let visited = self.lm.statics.state.map_visited.borrow().instance.clone();
        if let Some(data) = visited.map(|v| v.0.borrow().save()) {
            self.write_to_save("map_visited.bin", &data);
        }
    }

    /// zombie.iso.ChunkSaveWorker.HotsaveAncilliarySystems, after the world scene wrote its chunks and the player: the
    /// meta grid, the time, the world map and the entities. No Lua event. What fails is given back; the files are
    /// written by `chunk_save_worker`, which tells its own failures. `rooms`: the rooms and buildings of the scene's
    /// grid (`IsoMetaGrid::save_rooms_and_buildings`).
    pub fn hot_save(&mut self, rooms: Vec<u8>) -> Vec<String> {
        self.world_load.hot_saving = true;
        let errors = self.hot_save_files(rooms);
        self.world_load.hot_saving = false;
        errors
    }

    fn hot_save_files(&mut self, rooms: Vec<u8>) -> Vec<String> {
        self.world_load.logged.clear();
        let mut errors: Vec<String> = self.save_zones(Some(rooms)).err().into_iter().collect();
        match self.game_time_bytes() {
            Ok(time) => self.write_to_save("map_t.bin", &time),
            Err(e) => errors.push(e),
        }
        self.save_world_map();
        let entities = self.world_load.systems.entities.save();
        self.write_to_save("entity_data.bin", &entities);
        errors.append(&mut self.world_load.logged);
        errors
    }

    /// zombie.GameWindow.save as the game is left, for the window client: what fails is in the errors given back.
    pub fn save_game(&mut self) -> Vec<String> {
        self.world_load.logged.clear();
        let mut errors: Vec<String> = self.game_window_save().err().into_iter().collect();
        errors.append(&mut self.world_load.logged);
        errors
    }

    /// zombie.iso.IsoMetaGrid.save's `map_meta.bin`. The world scene, whose copy of the grid is the one that lives, has
    /// just written its rooms and buildings (`IsoMetaGrid::save_keeping_world_lists`): they stay, and the world lists
    /// are the session's. Without its file, or with one of an older version, the session's own grid is written.
    /// `rooms`: a hot save's, which the scene gives here and has not written.
    fn save_map_meta(&mut self, rooms: Option<Vec<u8>>) {
        let l = &self.world_load;
        if l.map_meta_unread {
            if let Some(rooms) = rooms {
                let file = GameLoadingHost::file_in_current_save(self, "map_meta.bin");
                chunk_save_worker::write(move || write_keeping_world_lists(&file, &rooms));
            }
            return self
                .not_ported("iso.IsoMetaGrid.save (map_meta.bin: the save's could not be read)");
        }
        let mut meta = l.map_meta.clone().unwrap_or_default();
        let statics = &self.lm.statics.state;
        meta.stash_system = statics.world_state.borrow().stash.saved();
        self.animal_zones_to_save(&mut meta.designation_zones);
        let mut w = ByteBufferWriter::new();
        let file = GameLoadingHost::file_in_current_save(self, "map_meta.bin");
        if let Some(rooms) = rooms {
            let l = &mut self.world_load;
            let rooms = Rc::new(rooms);
            if let (Some(grid), Some(stash)) = (&mut l.meta_grid, &mut meta.stash_system) {
                let before = l.hot_rooms.take();
                match grid.load_rooms_and_buildings(before.as_ref().map(|b| &b[..]), &rooms) {
                    Ok(()) => l.hot_rooms = Some(Rc::clone(&rooms)),
                    Err(e) => l.logged.push(e),
                }
                for def in grid.building_defs.iter().filter(|d| d.has_been_visited) {
                    stash.visited_building(def);
                }
            }
            w.put_bytes(&rooms);
            meta.save_world_lists(&mut w);
            return self.write_to_save("map_meta.bin", w.bytes());
        }
        self.world_load.hot_rooms = None;
        let existing = std::fs::read(file).unwrap_or_default();
        let start = world_lists_start(&existing);
        let l = &mut self.world_load;
        // BuildingDef.setHasBeenVisited's StashSystem.visitedBuilding, for the visits the scene has just written.
        // shortcut: the running session keeps offering those stashes until its next load; tell it at the visit once
        // reading an annotated map is ported.
        if let (Ok((253, start)), Some(grid), Some(stash)) =
            (&start, &mut l.meta_grid, &mut meta.stash_system)
        {
            let mut scene = ByteBufferWriter::new();
            scene.put_bytes(&existing[..*start]);
            MapMeta::default().save_world_lists(&mut scene);
            let rand = &mut RandAbstract::new(Random::new(0));
            let mut scene = ByteBuffer::wrap(scene.bytes());
            grid.load(&mut scene, MetaSide::SinglePlayer, rand)
                .map(|_| ())
                .unwrap_or_else(|e| l.logged.push(e));
            for def in grid.building_defs.iter().filter(|d| d.has_been_visited) {
                stash.visited_building(def);
            }
        }
        match (start, &l.meta_grid) {
            (Ok((253, start)), _) => w.put_bytes(&existing[..start]),
            (_, Some(grid)) => grid.save_rooms_and_buildings(&mut w),
            (_, None) => return,
        }
        meta.save_world_lists(&mut w);
        self.write_to_save("map_meta.bin", w.bytes());
    }

    fn save_zones(&mut self, rooms: Option<Vec<u8>>) -> Result<(), String> {
        self.take_meta_grid();
        let saved = self.save_meta_grid(rooms);
        self.lend_meta_grid();
        saved
    }

    /// zombie.iso.IsoMetaGrid.save's `map_zone.bin`, for a save without one: from then on the world scene keeps it, with
    /// what the player built.
    fn save_meta_grid(&mut self, rooms: Option<Vec<u8>>) -> Result<(), String> {
        self.save_map_meta(rooms);
        let errors = self.save_animals();
        self.world_load.logged.extend(errors);
        if GameLoadingHost::file_in_current_save(self, "map_zone.bin").exists() {
            return Ok(());
        }
        let l = &mut self.world_load;
        let Some(grid) = l.meta_grid.as_mut() else {
            return Ok(());
        };
        let none = Default::default();
        let spawned = l.map_zone.as_ref().map(|m| &m.spawned_zombie_zone);
        let data = grid.save_zone(spawned.unwrap_or(&none))?;
        self.write_to_save("map_zone.bin", &data);
        Ok(())
    }

    /// zombie.ReanimatedPlayers.saveReanimatedPlayers. A save's zombies stay in the file they came from, unread.
    fn save_reanimated_players(&mut self) {
        let file = GameLoadingHost::file_in_current_save(self, "reanimated.bin");
        // version, count
        let has_zombies =
            std::fs::read(&file).is_ok_and(|d| d.get(4..8).is_some_and(|n| n != [0; 4]));
        if has_zombies {
            return self.not_ported("ReanimatedPlayers.saveReanimatedPlayers (IsoZombie.save)");
        }
        let mut w = ByteBufferWriter::new();
        w.put_int(253);
        w.put_int(0);
        self.write_to_save("reanimated.bin", w.bytes());
    }

    /// zombie.radio.ZomboidRadio.Save and RecordedMedia.save. `Init` makes the folder; here the first save does.
    fn save_radio(&mut self) {
        let dir: PathBuf = GameLoadingHost::file_in_current_save(self, "radio").join("data");
        let file = dir.join("RADIO_SAVE.txt");
        let (text, media) = {
            let mut r = self.lm.statics.state.radio.borrow_mut();
            let r = &mut *r;
            let text = r.radio.save(&file.to_string_lossy(), LINE_SEPARATOR);
            // the load's own save, kept until now
            let kept = r.media_file.take();
            (text, r.media.save().or(kept))
        };
        if let Some(text) = text {
            self.write_radio_save(&dir, &text);
        }
        if let Some(data) = media {
            self.write_to_save("recorded_media.bin", &data);
        }
    }

    /// `radio/data/RADIO_SAVE.txt`
    pub(super) fn write_radio_save(&mut self, dir: &Path, text: &str) {
        if let Err(e) = std::fs::create_dir_all(dir) {
            self.world_load
                .logged
                .push(format!("{}: {e}", dir.display()));
        }
        self.write_logged(&dir.join("RADIO_SAVE.txt"), text.as_bytes());
    }

    /// zombie.world.moddata.GlobalModData.save: written aside, then copied over the save's file.
    fn save_global_mod_data(&mut self) -> Result<(), String> {
        let data = {
            let state = self.lm.statics.state.world_state.borrow();
            state.mod_data.save(|t| saved_table(t, None))
        };
        let tmp = GameLoadingHost::file_in_current_save(self, "global_mod_data.tmp");
        let file = GameLoadingHost::file_in_current_save(self, "global_mod_data.bin");
        std::fs::write(&tmp, data)
            .and_then(|()| std::fs::copy(&tmp, &file))
            .and_then(|_| std::fs::remove_file(&tmp))
            .map_err(|e| format!("java.io.IOException: Error saving GlobalModData. {e}"))
    }

    pub(super) fn write_to_save(&mut self, name: &str, data: &[u8]) {
        let path = GameLoadingHost::file_in_current_save(self, name);
        self.write_logged(&path, data);
    }

    /// The file whole; a failure is logged and the save goes on.
    fn write_logged(&mut self, path: &Path, data: &[u8]) {
        if self.world_load.hot_saving {
            let (path, data) = (path.to_path_buf(), data.to_vec());
            return chunk_save_worker::write(move || {
                std::fs::write(&path, data).map_err(|e| format!("{}: {e}", path.display()))
            });
        }
        if let Err(e) = std::fs::write(path, data) {
            self.world_load
                .logged
                .push(format!("{}: {e}", path.display()));
        }
    }
}

/// The scene's half of `map_meta.bin`, with the lists the file has.
pub fn write_keeping_world_lists(file: &Path, rooms: &[u8]) -> Result<(), String> {
    let existing = match std::fs::read(file) {
        Ok(data) => Some(data),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    std::fs::write(file, keep_world_lists(rooms, existing.as_deref())).map_err(|e| e.to_string())
}
