//! The actual original PZPopMan population service. Rust owns resident
//! IsoZombie actors and the installed JNI library owns virtual population,
//! with the world's own `zpop` and `chunkdata` save files.
use super::DesktopPlayer;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use zomboid_engine::{
    native::population_bridge::{
        MetaCell, MetaChunk, PopulationBridge, PopulationConfig, RealZombie, SpawnRecord,
    },
    zombie::{
        iso::{iso_grid_square::GetSquare, iso_meta_grid::IsoMetaGrid},
        population_spawn::PlayerSpawnProtection,
        sandbox_options::{SandboxOptions, Value},
    },
};
use zomboid_scene::{
    scene::{population::PopulationLifecycle, population_geometry::chunk_bits, Scene, SceneState},
    sim::{GameClock, Zombie},
};

/// A population whose library is starting on its own thread.
pub(super) struct StartingPopulation {
    bridge: std::thread::JoinHandle<Result<PopulationBridge, String>>,
    protection: Option<PlayerSpawnProtection>,
    removal: i32,
}

pub(super) struct DesktopPopulation {
    bridge: PopulationBridge,
    // revision, current ground-level bits, new-chunk flag for this residency
    resident: HashMap<(i32, i32), (u64, [u8; 64], bool)>,
    current_chunks: HashSet<(i32, i32)>,
    visited: HashSet<(i32, i32)>,
    area: Option<[i32; 4]>,
    ids: HashMap<usize, i32>,
    dead_slots: HashSet<usize>,
    protection: Option<PlayerSpawnProtection>,
    protection_started: Instant,
    removal: i32,
    last_push: Instant,
    // Unsupported actor state is retained explicitly rather than respawned as
    // a healthy/default actor or repeatedly returned and re-drawn each tick.
    deferred: Vec<SpawnRecord>,
    indoor: PopulationLifecycle,
    started: bool,
}

fn config(
    meta: &IsoMetaGrid,
    s: &SandboxOptions,
    save_dir: Option<&std::path::Path>,
    no_save: bool,
) -> Result<PopulationConfig, String> {
    let integer = |name: &str| {
        s.get_int(name)
            .ok_or_else(|| format!("missing population sandbox integer {name}"))
    };
    let float = |name: &str| match s.get(name) {
        Some(Value::Double(v)) => Ok(*v as f32),
        _ => Err(format!("missing population sandbox float {name}")),
    };
    Ok(PopulationConfig {
        save_dir: save_dir.map(std::path::Path::to_path_buf),
        no_save,
        min_x: meta.min_x,
        min_y: meta.min_y,
        width: meta.grid_x(),
        height: meta.grid_y(),
        game_mode: "Apocalypse".into(),
        last_stand: false,
        zombies_disabled: integer("Zombies")? == 6,
        distribution: integer("Distribution")?,
        zombies: integer("Zombies")?,
        population_multiplier: float("ZombieConfig.PopulationMultiplier")?,
        population_start_multiplier: float("ZombieConfig.PopulationStartMultiplier")?,
        population_peak_multiplier: float("ZombieConfig.PopulationPeakMultiplier")?,
        population_peak_day: integer("ZombieConfig.PopulationPeakDay")?,
        respawn_hours: float("ZombieConfig.RespawnHours")?,
        respawn_unseen_hours: float("ZombieConfig.RespawnUnseenHours")?,
        respawn_multiplier: float("ZombieConfig.RespawnMultiplier")?,
        redistribute_hours: float("ZombieConfig.RedistributeHours")?,
        follow_sound_distance: integer("ZombieConfig.FollowSoundDistance")?,
        min_zombies_per_chunk: 0.0,
        max_zombies_per_chunk: 255.0,
    })
}

/// MapCollisionData.init uses the map folder priority and LotHeader's
/// adjusted intensity lookup, NOT IsoMetaChunk.getZombieIntensity (which
/// applies other random factors for the Java-side room population).
/// The rows are read on every core and joined in their order.
fn meta_inputs(meta: &IsoMetaGrid) -> (Vec<MetaCell>, Vec<MetaChunk>) {
    let rows: Vec<i32> = (meta.min_y..=meta.max_y).collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let part = rows.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let jobs: Vec<_> = rows
            .chunks(part)
            .map(|rows| s.spawn(move || meta_rows(meta, rows)))
            .collect();
        let (mut cells, mut chunks) = (Vec::new(), Vec::new());
        for job in jobs {
            match job.join() {
                Ok((a, b)) => {
                    cells.extend(a);
                    chunks.extend(b);
                }
                Err(e) => std::panic::resume_unwind(e),
            }
        }
        (cells, chunks)
    })
}

fn meta_rows(meta: &IsoMetaGrid, rows: &[i32]) -> (Vec<MetaCell>, Vec<MetaChunk>) {
    let mut cells = Vec::new();
    let mut chunks = Vec::new();
    for &cy in rows {
        for cx in meta.min_x..=meta.max_x {
            let filename = format!("chunkdata_{cx}_{cy}.bin");
            for map in &meta.map_files {
                if let Some(path) = map.info_file_names.get(&filename) {
                    cells.push(MetaCell {
                        x: cx,
                        y: cy,
                        // the game root is often relative (`..`), the bridge runs in another folder
                        chunkdata_path: std::path::absolute(path).unwrap_or_else(|_| path.into()),
                    });
                }
            }
            if let Some(cell) = meta.get_cell_data(cx, cy) {
                for wy in 0..32 {
                    for wx in 0..32 {
                        let intensity = cell.info_priority.map_or(0, |priority| {
                            meta.get_zombie_intensity_for_chunk(priority, cx, cy, wx, wy)
                                .max(0) as u8
                        });
                        chunks.push(MetaChunk {
                            cell_x: cx,
                            cell_y: cy,
                            chunk_x: wx,
                            chunk_y: wy,
                            intensity,
                        });
                    }
                }
            }
        }
    }
    (cells, chunks)
}

fn square(record: &SpawnRecord) -> (i32, i32, i32) {
    (
        record.x.floor() as i32,
        record.y.floor() as i32,
        record.z.floor() as i32,
    )
}
fn chunk(record: &SpawnRecord) -> (i32, i32) {
    let (x, y, _) = square(record);
    (x.div_euclid(8), y.div_euclid(8))
}
fn on_edge(area: Option<[i32; 4]>, x: i32, y: i32) -> bool {
    let Some([cx, cy, w, h]) = area else {
        return false;
    };
    let (x0, y0, x1, y1) = (cx * 8, cy * 8, (cx + w) * 8, (cy + h) * 8);
    ((x0..x1).contains(&x) && (y == y0 || y == y1 - 1))
        || ((y0..y1).contains(&y) && (x == x0 || x == x1 - 1))
}

fn player_protection(st: &SceneState, p: [i32; 3]) -> Option<PlayerSpawnProtection> {
    let grid = &st.world.meta_grid;
    let room = grid.get_room_at(p[0], p[1], p[2])?;
    let building = grid.room(room).building?;
    let b = grid.building(building);
    Some(PlayerSpawnProtection {
        building: Some(building.0),
        room: Some(room.0),
        bounds: [b.x, b.y, b.x2, b.y2],
    })
}

impl DesktopPopulation {
    fn synchronize_chunks(
        &mut self,
        player: &mut DesktopPlayer,
        scene: &Scene,
        zombies: &mut [Zombie],
    ) -> Result<(), String> {
        let st = scene
            .state
            .as_ref()
            .ok_or("population requires native scene")?;
        self.current_chunks.clear();
        self.current_chunks
            .extend(st.chunks.iter().map(|c| (c.wx, c.wy)));
        let current = &self.current_chunks;
        let mut removed: Vec<_> = self
            .resident
            .keys()
            .filter(|c| !current.contains(c))
            .copied()
            .collect();
        removed.sort_unstable();
        for (x, y) in removed {
            self.bridge
                .load_chunk(x, y, false)
                .map_err(|e| e.to_string())?;
        }
        let mut pending = Vec::new();
        for r in std::mem::take(&mut self.deferred) {
            if current.contains(&chunk(&r)) {
                pending.push(r);
            } else {
                self.bridge.add_zombie(&r).map_err(|e| e.to_string())?;
            }
        }
        self.deferred = pending;
        let mut evicted = Vec::new();
        for (&id, &pid) in &self.ids {
            if player.population_actor_dead(id)? {
                self.bridge.release_zombie(pid).map_err(|e| e.to_string())?;
                self.dead_slots.insert(id);
                evicted.push((id, false));
                continue;
            }
            let key = player.population_actor_chunk(id)?;
            if !current.contains(&key) || player.population_virtualization_pending(id) {
                let mut r = player.export_population_actor(id, pid)?;
                let (x, y, z) = square(&r);
                // removeChunkFromWorld virtualizes indoor, upper-level and
                // non-walking actors as stationary. Use the last published
                // ground collision room bit when its square was just evicted.
                let room = self.resident.get(&key).is_some_and(|(_, bits, _)| {
                    bits[(x.rem_euclid(8) + y.rem_euclid(8) * 8) as usize] & 16 != 0
                });
                if z != 0 || room {
                    r.path_target_x = i32::MIN;
                    r.path_target_y = i32::MIN;
                }
                self.bridge.add_zombie(&r).map_err(|e| e.to_string())?;
                // IsoZombie.removeFromWorld unregisters the real ID AFTER
                // n_addZombie stores the virtual record with that same ID.
                self.bridge.release_zombie(pid).map_err(|e| e.to_string())?;
                evicted.push((id, true));
            }
        }
        for (id, remove_actor) in evicted {
            self.ids.remove(&id);
            if remove_actor {
                player.evict_population_actor(zombies, id)?;
            }
        }
        let mut retired = Vec::new();
        for &id in &self.dead_slots {
            let actor = player
                .combat
                .actors
                .get(id)
                .and_then(Option::as_ref)
                .ok_or("missing released dead actor")?;
            let m = &actor.character.moving;
            if actor.sp.died_body
                || !current.contains(&(
                    (m.x.floor() as i32).div_euclid(8),
                    (m.y.floor() as i32).div_euclid(8),
                ))
            {
                retired.push(id);
            }
        }
        for id in retired {
            player.evict_population_actor(zombies, id)?;
            self.dead_slots.remove(&id);
        }
        self.resident.retain(|c, _| current.contains(c));
        for c in &st.chunks {
            let key = (c.wx, c.wy);
            let revision = scene.fbo_chunk_revision(c.wx, c.wy);
            if self.resident.get(&key).is_some_and(|v| v.0 == revision) {
                continue;
            }
            let bits = chunk_bits(c);
            if let Some(old) = self.resident.get_mut(&key) {
                for (i, (&before, &after)) in old.1.iter().zip(&bits).enumerate() {
                    if before != after {
                        self.bridge
                            .collision_square(
                                c.wx * 8 + (i % 8) as i32,
                                c.wy * 8 + (i / 8) as i32,
                                after,
                            )
                            .map_err(|e| e.to_string())?;
                    }
                }
                old.0 = revision;
                old.1 = bits;
            } else {
                self.bridge
                    .collision_chunk(c.wx, c.wy, &bits)
                    .map_err(|e| e.to_string())?;
                self.bridge
                    .load_chunk(c.wx, c.wy, true)
                    .map_err(|e| e.to_string())?;
                let new_chunk = self.visited.insert(key) && c.population_new;
                self.resident.insert(key, (revision, bits, new_chunk));
            }
        }
        let area = st
            .population_loaded_area()
            .ok_or("missing population loaded area")?;
        if self.area != Some(area) {
            self.bridge
                .loaded_areas(&[area])
                .map_err(|e| e.to_string())?;
            self.area = Some(area);
        }
        Ok(())
    }

    fn admit(
        &mut self,
        player: &mut DesktopPlayer,
        scene: &Scene,
        zombies: &mut Vec<Zombie>,
        clock: Option<&GameClock>,
        mut r: SpawnRecord,
    ) -> Result<(), String> {
        if ![r.x, r.y, r.z].iter().all(|v| v.is_finite()) || r.direction > 7 {
            return Err("invalid PZPopMan spawn record".into());
        }
        let st = scene
            .state
            .as_ref()
            .ok_or("population requires native scene")?;
        let (x, y, z) = square(&r);
        let key = chunk(&r);
        // A stale record is not a second real zombie.
        if r.persistent_id != 0
            && (self.ids.values().any(|&id| id == r.persistent_id)
                || self
                    .deferred
                    .iter()
                    .any(|d| d.persistent_id == r.persistent_id))
        {
            return Ok(());
        }
        if on_edge(self.area, x, y) {
            r.path_target_x = i32::MIN;
            r.path_target_y = i32::MIN;
        }
        if !self.resident.contains_key(&key) {
            self.bridge.add_zombie(&r).map_err(|e| e.to_string())?;
            return Ok(());
        }
        let Some(sq) = st.get_grid_square(x, y, z) else {
            return Ok(());
        };
        if self.resident.get(&key).is_some_and(|v| v.2) && sq.room_id != -1 {
            return Ok(());
        }
        if !sq.treat_as_solid_floor(&st.world.alias) {
            return Ok(());
        }
        let grid = &st.world.meta_grid;
        if let Some(p) = self
            .protection
            .filter(|_| self.protection_started.elapsed() < Duration::from_secs(10))
        {
            let room = grid.get_room_at(x, y, z);
            let building = room.and_then(|r| grid.room(r).building);
            if !p.allows(
                self.removal,
                [x, y, z],
                building.map(|b| b.0),
                room.map(|r| r.0),
            ) {
                return Ok(());
            }
        }
        match player.admit_population_actor(scene, zombies, &r, clock) {
            Ok(slot) => {
                let real = player.export_population_actor(slot, r.persistent_id)?;
                let pid = self
                    .bridge
                    .register_zombie(&real)
                    .map_err(|e| e.to_string())?;
                if pid == 0 || self.ids.values().any(|&id| id == pid) {
                    return Err(format!("invalid native registered population ID {pid}"));
                }
                self.ids.insert(slot, pid);
            }
            Err(e) => {
                log::warn!(
                    "PZPopMan record {} deferred at ({x},{y},{z}): {e}",
                    r.persistent_id
                );
                self.deferred.push(r);
            }
        }
        Ok(())
    }

    fn update(
        &mut self,
        player: &mut DesktopPlayer,
        scene: &mut Scene,
        zombies: &mut Vec<Zombie>,
        clock: Option<&GameClock>,
    ) -> Result<usize, String> {
        self.synchronize_chunks(player, scene, zombies)?;
        for slot in player.populate_indoor(scene, zombies, clock, &mut self.indoor)? {
            let record = player.export_population_actor(slot, 0)?;
            let pid = self
                .bridge
                .register_zombie(&record)
                .map_err(|e| e.to_string())?;
            if pid == 0 || self.ids.values().any(|&id| id == pid) {
                return Err(format!("invalid native indoor population ID {pid}"));
            }
            self.ids.insert(slot, pid);
        }
        let mut made = player.spawn_story_people(scene, zombies, clock)?;
        made.extend(player.wake_corpses(scene, zombies, clock)?);
        for slot in made {
            let record = player.export_population_actor(slot, 0)?;
            let pid = self
                .bridge
                .register_zombie(&record)
                .map_err(|e| e.to_string())?;
            if pid == 0 || self.ids.values().any(|&id| id == pid) {
                return Err(format!("invalid native story population ID {pid}"));
            }
            self.ids.insert(slot, pid);
        }
        for [x, y, radius, volume] in player.combat.sounds.take_population_events() {
            self.bridge
                .world_sound(x, y, radius, volume)
                .map_err(|e| e.to_string())?;
        }
        let time = DesktopPlayer::inventory_clock(clock);
        let records = if !self.started {
            self.started = true;
            self.bridge
                .start_game(time.get_multiplier(), time.get_world_age_hours())
        } else {
            self.bridge
                .tick(time.get_multiplier(), time.get_world_age_hours())
        }
        .map_err(|e| e.to_string())?;
        let count = records.len();
        for r in records {
            self.admit(player, scene, zombies, clock, r)?;
        }
        if self.last_push.elapsed() >= Duration::from_secs(5) || count > 0 {
            self.push_real_zombies(player)?;
        }
        Ok(count)
    }

    /// zombie.popman.ZombiePopulationManager.updateRealZombies.
    fn push_real_zombies(&mut self, player: &DesktopPlayer) -> Result<(), String> {
        let mut real = Vec::with_capacity(self.ids.len());
        for (&slot, &pid) in &self.ids {
            let r = player.export_population_actor(slot, pid)?;
            real.push(RealZombie {
                persistent_id: pid,
                state: r.state,
                x: r.x,
                y: r.y,
                z: r.z,
            });
        }
        self.bridge
            .update_real_zombies(&real)
            .map_err(|e| e.to_string())?;
        self.last_push = Instant::now();
        Ok(())
    }

    /// zombie.MapCollisionData.save. The records this port cannot make an actor of go back to the library first.
    fn save(&mut self, player: &DesktopPlayer) -> Result<(), String> {
        for r in std::mem::take(&mut self.deferred) {
            self.bridge.add_zombie(&r).map_err(|e| e.to_string())?;
        }
        self.push_real_zombies(player)?;
        self.bridge.save().map_err(|e| e.to_string())
    }
}

impl DesktopPlayer {
    /// zombie.MapCollisionData.init, ZombiePopulationManager.init and MapCollisionData.startGame: the population of the
    /// world saved in `save_dir` (made anew where the save has none); `no_save` leaves that folder unwritten.
    /// The library starts on its own thread; `finish_population` makes the zombies.
    pub(crate) fn start_population(
        &mut self,
        scene: &Scene,
        save_dir: Option<&std::path::Path>,
        no_save: bool,
    ) -> Result<(), String> {
        let st = scene
            .state
            .as_ref()
            .ok_or("population requires native scene")?;
        let sandbox = self.assets.inventory_sandbox();
        let conf = config(&st.world.meta_grid, sandbox, save_dir, no_save)?;
        if conf.zombies_disabled {
            return Ok(());
        }
        // The ordinary installed Muldraugh map has no SpawnOrigin entries.
        // Do not silently ignore custom map spawn-origin Lua.
        for map in &st.world.meta_grid.map_files {
            if map
                .map_directory_absolute_path
                .join("spawnOrigins.lua")
                .exists()
            {
                return Err("custom map spawnOrigins.lua not integrated".into());
            }
        }
        let (cells, chunks) = meta_inputs(&st.world.meta_grid);
        let outfits = self
            .combat
            .outfits
            .as_ref()
            .ok_or("missing native outfit manager")?
            .population_outfit_names()
            .to_vec();
        let pos = self.collision.position();
        let protection = player_protection(
            st,
            [
                pos.x.floor() as i32,
                pos.y.floor() as i32,
                pos.z.floor() as i32,
            ],
        );
        let removal = sandbox
            .get_int("ZombieLore.PlayerSpawnZombieRemoval")
            .ok_or("missing PlayerSpawnZombieRemoval")?;
        crate::start_phase("population: map read");
        println!(
            "PZPopMan: initializing {}x{} metagrid, {} collision files, {} chunk intensities",
            conf.width,
            conf.height,
            cells.len(),
            chunks.len()
        );
        let root = self.equipment_root.clone();
        let bridge = std::thread::Builder::new()
            .name("population-start".into())
            .spawn(move || {
                let made = PopulationBridge::start(&root, &conf, &cells, &chunks, &outfits, &[]);
                crate::start_phase("population: library started (its thread)");
                made.map_err(|e| e.to_string())
            })
            .map_err(|e| e.to_string())?;
        self.combat.population_start = Some(StartingPopulation {
            bridge,
            protection,
            removal,
        });
        Ok(())
    }

    /// Whether `finish_population` would wait for the library.
    pub(crate) fn population_starting(&self) -> bool {
        let start = self.combat.population_start.as_ref();
        start.is_some_and(|s| !s.bridge.is_finished())
    }

    /// The zombies `start_population`'s library gives; nothing without one.
    pub(crate) fn finish_population(
        &mut self,
        scene: &mut Scene,
        zombies: &mut Vec<Zombie>,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        let Some(start) = self.combat.population_start.take() else {
            return Ok(());
        };
        let bridge = start
            .bridge
            .join()
            .map_err(|_| "the population's thread panicked")??;
        let mut pop = DesktopPopulation {
            bridge,
            resident: HashMap::new(),
            current_chunks: HashSet::new(),
            visited: HashSet::new(),
            area: None,
            ids: HashMap::new(),
            dead_slots: HashSet::new(),
            protection: start.protection,
            protection_started: Instant::now(),
            removal: start.removal,
            last_push: Instant::now(),
            deferred: Vec::new(),
            indoor: PopulationLifecycle::default(),
            started: false,
        };
        self.combat.sounds.enable_population_forwarding();
        let count = pop.update(self, scene, zombies, clock)?;
        println!(
            "PZPopMan: {count} initial native records, {} real actors, {} deferred",
            pop.ids.len(),
            pop.deferred.len()
        );
        let _ = pop.bridge.take_request_timing();
        self.combat.population = Some(pop);
        Ok(())
    }

    pub(crate) fn take_population_ipc_timing(&mut self) -> (f64, u64) {
        self.combat.population.as_mut().map_or((0., 0), |p| {
            let (elapsed, count) = p.bridge.take_request_timing();
            (elapsed.as_secs_f64() * 1000., count)
        })
    }

    pub(crate) fn population_enabled(&self) -> bool {
        self.combat.population.is_some()
    }

    /// The zombies' part of zombie.GameWindow.save; nothing without a population.
    pub(crate) fn save_population(&mut self) -> Result<(), String> {
        let Some(mut pop) = self.combat.population.take() else {
            return Ok(());
        };
        let result = pop.save(self);
        self.combat.population = Some(pop);
        result
    }

    pub(crate) fn update_population(
        &mut self,
        scene: &mut Scene,
        zombies: &mut Vec<Zombie>,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        let Some(mut pop) = self.combat.population.take() else {
            return Ok(());
        };
        // a failed bridge is terminal: the population is dropped with it, its last save stays
        pop.update(self, scene, zombies, clock)?;
        self.combat.population = Some(pop);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zomboid_engine::zombie::characters::iso_zombie_hit::HitWeapon;
    #[test]
    fn loaded_area_edge_matches_original_tiles() {
        let a = Some([10, 20, 3, 5]);
        assert!(on_edge(a, 80, 170));
        assert!(on_edge(a, 103, 170));
        assert!(on_edge(a, 90, 160));
        assert!(on_edge(a, 90, 199));
        assert!(!on_edge(a, 81, 161));
        assert!(!on_edge(a, 104, 170));
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21.0, its bundled JVM and javac"]
    fn original_native_population_streaming() -> Result<(), String> {
        let root = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let _ = env_logger::builder()
            .is_test(true)
            .filter_level(log::LevelFilter::Info)
            .try_init();
        let spawn = zomboid_scene::sim::Player {
            x: 8308.5,
            y: 11636.5,
            z: 0,
        };
        let mut scene =
            zomboid_scene::scene::load_streaming(&root, None, spawn.x, spawn.y, 4, false)
                .map_err(|e| e.to_string())?;
        let mut p = DesktopPlayer::new(&root, &scene, spawn, None)?;
        let clock = p.fresh_world_clock()?;
        let mut zombies = Vec::new();
        p.init_live_zombies(&scene, &mut zombies, Some(&clock), None)?;
        p.start_population(&scene, None, false)?;
        p.finish_population(&mut scene, &mut zombies, Some(&clock))?;
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(110));
            p.update_population(&mut scene, &mut zombies, Some(&clock))?;
        }
        let before = p
            .combat
            .population
            .as_ref()
            .ok_or("population did not start")?;
        let original: HashSet<_> = before.ids.values().copied().collect();
        println!(
            "POPULATION initial={} deferred={} chunks={}",
            original.len(),
            before.deferred.len(),
            before.resident.len()
        );
        assert!(
            !original.is_empty(),
            "expected actual native records near fixture"
        );
        assert_eq!(original.len(), before.ids.len());
        for (&slot, &pid) in &before.ids {
            let r = p.export_population_actor(slot, pid)?;
            assert!(scene.current_square(r.x, r.y, r.z).is_some());
            assert!(zombies[slot].native_owned && !zombies[slot].population_inactive);
        }
        // Move only the residency window, not the player or any zombie. The
        // actual native service must receive chunk unload and virtual records.
        let away = (spawn.x + 160.0, spawn.y);
        scene
            .stream_around(away.0, away.1)
            .map_err(|e| e.to_string())?;
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(110));
            p.update_population(&mut scene, &mut zombies, Some(&clock))?;
        }
        let far = p.combat.population.as_ref().unwrap();
        assert!(
            far.ids.values().all(|id| !original.contains(id)),
            "old resident IDs were not virtualized"
        );
        println!(
            "POPULATION unloaded original={} far={}",
            original.len(),
            far.ids.len()
        );
        scene
            .stream_around(spawn.x, spawn.y)
            .map_err(|e| e.to_string())?;
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(110));
            p.update_population(&mut scene, &mut zombies, Some(&clock))?;
        }
        let after = p.combat.population.as_ref().unwrap();
        let returned = after
            .ids
            .values()
            .filter(|id| original.contains(id))
            .count();
        println!(
            "POPULATION reloaded={} returned_original_ids={} deferred={}",
            after.ids.len(),
            returned,
            after.deferred.len()
        );
        assert!(
            returned > 0,
            "native virtualization did not return any original IDs"
        );
        Ok(())
    }

    /// A measurement, not a check: a crowd from the original library around the player for `PZ_SOAK` =
    /// `x,y,ticks`. The log names what stops an actor ("suspended") or keeps one out ("deferred").
    #[test]
    #[ignore = "a measurement; requires the installed game (PZ_ROOT, PZ_SOAK)"]
    fn population_soak() -> Result<(), String> {
        let root = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let soak = std::env::var("PZ_SOAK").map_err(|e| e.to_string())?;
        let soak: Vec<f32> = soak.split(',').filter_map(|v| v.parse().ok()).collect();
        let [x, y, ticks] = soak[..] else {
            return Err("PZ_SOAK=x,y,ticks".into());
        };
        // a save whose world gets the corpses: the zombies are clubbed to death one by one
        let save = std::env::var_os("PZ_SOAK_SAVE").map(std::path::PathBuf::from);
        let _ = env_logger::builder()
            .is_test(true)
            .filter_level(log::LevelFilter::Warn)
            .try_init();
        let spawn = zomboid_scene::sim::Player { x, y, z: 0 };
        let mut scene =
            zomboid_scene::scene::load_streaming(&root, save.as_deref(), x, y, 4, save.is_some())
                .map_err(|e| e.to_string())?;
        let mut p = DesktopPlayer::new(&root, &scene, spawn, None)?;
        let mut clock = p.fresh_world_clock()?;
        let mut zombies = Vec::new();
        p.init_live_zombies(&scene, &mut zombies, Some(&clock), None)?;
        p.start_population(&scene, None, false)?;
        p.finish_population(&mut scene, &mut zombies, Some(&clock))?;
        let mut states: HashMap<String, usize> = HashMap::new();
        let (mut worst, mut died, mut most) = (Duration::ZERO, 0, 0);
        let (mut fallen, mut dressing) = (0, Duration::ZERO);
        let begun = Instant::now();
        for tick in 0..ticks as usize {
            clock.advance(false);
            if save.is_some() && tick % 60 == 30 {
                let st = scene.state.as_ref().ok_or("no scene")?;
                let bat = st.world.scripts.item("Base.BaseballBat").ok_or("no bat")?;
                let bat = HitWeapon::from_item(bat)?;
                p.sync_combat_world(&scene, false);
                let combat = &mut p.combat;
                let world = combat.world.as_mut().ok_or("no combat world")?;
                let standing = combat.actors.iter_mut().enumerate().find_map(|(id, a)| {
                    let a = a.as_mut()?;
                    (!a.is_dead() && !a.sp.died_body).then_some((id, a))
                });
                if let Some((id, a)) = standing {
                    if let Some(sp) = world.sp.as_mut() {
                        sp.zombie_object_id = (id + 1) as i32;
                    }
                    a.character.health = a.character.health.min(0.01);
                    a.hit_live_sp(world, st, &bat, 1.0, Default::default())?;
                }
            }
            p.update_population(&mut scene, &mut zombies, Some(&clock))?;
            let pos = p.position();
            let near = p
                .live_zombie_actors()
                .filter(|(_, a)| !a.is_dead())
                .map(|(_, a)| (a.character.moving.x - pos.x, a.character.moving.y - pos.y))
                .min_by(|a, b| a.0.hypot(a.1).total_cmp(&b.0.hypot(b.1)))
                .filter(|d| d.0.hypot(d.1) < 1.5);
            let aim = near.map(|(dx, dy)| {
                let l = dx.hypot(dy).max(0.001);
                zomboid_engine::zombie::iso::vector2::Vector2 {
                    x: dx / l,
                    y: dy / l,
                }
            });
            let mut keys = [false; 4];
            keys[(tick / 90) % 4] = near.is_none() && !p.controller.player.is_dead();
            let started = Instant::now();
            p.tick_with_combat(
                &scene,
                keys,
                true,
                false,
                false,
                aim,
                false,
                aim.is_some() && tick % 20 == 0,
                Some(&clock),
                &mut zombies,
                |_, _| {},
            )
            .map_err(|e| format!("tick {tick}: the player stopped: {e}"))?;
            worst = worst.max(started.elapsed());
            for corpse in p.take_corpses() {
                fallen += 1;
                let started = Instant::now();
                scene.add_corpse_unrebuilt(&corpse)?;
                dressing = dressing.max(started.elapsed());
            }
            if let Some(batch) = p.take_zombie_thump_batch() {
                scene.apply_zombie_thump_batch(&batch)?;
                p.acknowledge_zombie_thump()?;
            }
            let mut alive = 0;
            for (_, a) in p.live_zombie_actors() {
                *states.entry(format!("{:?}", a.current_state)).or_default() += 1;
                alive += usize::from(!a.is_dead());
            }
            most = most.max(alive);
            if p.controller.player.is_dead() && died == 0 {
                died = tick;
            }
        }
        let lying = |scene: &Scene| -> Vec<_> {
            (scene.state.iter().flat_map(|st| &st.chunks))
                .flat_map(|c| scene.corpses((c.wx, c.wy)))
                .cloned()
                .collect()
        };
        let corpses = lying(&scene);
        let dressed: usize = corpses.iter().map(|b| b.item_visuals().len()).sum();
        println!(
            "corpses: {fallen} fell, {} lie in the loaded chunks with {dressed} pieces of clothing; the slowest took {:.1} ms",
            corpses.len(),
            dressing.as_secs_f32() * 1000.0,
        );
        if let Some(save) = &save {
            scene.save_changed_chunks(true).map_err(|e| e.to_string())?;
            let again = zomboid_scene::scene::load_streaming(&root, Some(save), x, y, 4, true)
                .map_err(|e| e.to_string())?;
            let bytes = |bodies: &[_]| -> Result<Vec<Vec<u8>>, String> {
                let save =
                    |b: &zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody| {
                        let mut w = zomboid_engine::java_nio::ByteBufferWriter::new();
                        // a load drops the saved offsets
                        let mut b = b.clone();
                        (b.moving.offset_x, b.moving.offset_y) = (0.0, 0.0);
                        b.save(&mut w).map(|()| w.bytes().to_vec())
                    };
                let mut all: Vec<_> = bodies.iter().map(save).collect::<Result<_, _>>()?;
                all.sort();
                Ok(all)
            };
            if bytes(&lying(&again))? != bytes(&corpses)? {
                return Err("the corpses are not those saved".into());
            }
        }
        let mut states: Vec<_> = states.into_iter().collect();
        states.sort_by_key(|s| std::cmp::Reverse(s.1));
        println!(
            "SOAK at ({x},{y}): {ticks} ticks in {:.1}s, worst {:.1} ms; most alive {most}, suspended {}, deferred {}, player died at {died}; states {states:?}",
            begun.elapsed().as_secs_f32(),
            worst.as_secs_f32() * 1000.0,
            p.combat.suspended.len(),
            p.combat.population.as_ref().map_or(0, |p| p.deferred.len()),
        );
        Ok(())
    }
}
