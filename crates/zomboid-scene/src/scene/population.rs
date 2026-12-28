//! Resident indoor population triggers from IsoRoom.onSee,
//! FBORenderCell.checkSeenRooms, IsoCell.ProcessSpottedRooms and
//! IsoChunk.randomizeBuildingsEtc. No outdoor population synthesis.
use super::{ChunkSave, GetSquare, SceneState};
use std::collections::{HashMap, HashSet, VecDeque};
use zomboid_engine::{
    java::JavaRandom,
    zombie::{
        core::random::rand_abstract::RandAbstract,
        iso::{
            iso_directions::IsoDirections,
            iso_meta_grid::{BuildingRef, RoomRef},
            room_def::RoomDef,
            room_id,
        },
        population_spawn::{self, RoomSpawnFacts, RoomSpawned, SpawnSquare},
    },
};

#[derive(Clone, Copy, Debug)]
pub struct PopulationRules {
    pub zombies_disabled: bool,
    pub client: bool,
    pub last_stand: bool,
    pub tutorial: bool,
    pub zombies: i32,
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use zomboid_engine::{
        java::Random,
        zombie::iso::{building_def::BuildingDef, room_def::RoomRect},
    };

    fn rules() -> PopulationRules {
        PopulationRules {
            zombies_disabled: false,
            client: false,
            last_stand: false,
            tutorial: false,
            zombies: 4,
        }
    }

    #[test]
    fn deferred_full_room_survives_snapshot_and_chunk_reentry() {
        let mut scene = super::super::low_fence_tests::fixture();
        let state = scene.state.as_mut().unwrap();
        let mut room = RoomDef::new(42, "bedroom".into());
        room.building = Some(BuildingRef(0));
        room.rects.push(RoomRect {
            x: 1,
            y: 1,
            w: 1,
            h: 1,
        });
        room.calculate_bounds();
        room.spawn_count = 1;
        let r = RoomRef(0);
        state.world.meta_grid.room_defs.push(room);
        state.world.meta_grid.building_defs.push(BuildingDef {
            rooms: vec![r],
            overlapped_chunks: vec![0, 0],
            alarmed: true,
            ..BuildingDef::default()
        });
        let mut lifecycle = PopulationLifecycle::default();
        lifecycle.observe(state, [3, 3, 0], [r], rules());
        let mut rand = RandAbstract::new(Random::new(14));
        let deferred =
            lifecycle.process(state, rules(), &mut rand, |_| None, |_, _, _| Ok(Some(())));
        assert_eq!(deferred.deferred_rooms, vec![r]);
        assert!(deferred.spawned.is_empty() && deferred.errors.is_empty());
        assert!(!state.world.meta_grid.room(r).done_spawn);
        assert!(state.world.meta_grid.room(r).explored);
        assert!(state.chunks[0].save.is_none());

        // Unload the full building while its historical seen data is absent.
        let chunk = state.chunks.pop().unwrap();
        state.chunk_index.clear();
        lifecycle.observe(state, [3, 3, 0], [], rules());
        let absent = lifecycle.process(state, rules(), &mut rand, |_| None, |_, _, _| Ok(Some(())));
        assert_eq!(absent.deferred_rooms, vec![r]);
        assert!(!state.world.meta_grid.room(r).done_spawn);
        state.chunks.push(chunk);
        state.chunk_index.insert((0, 0), 0);
        lifecycle.observe(state, [3, 3, 0], [], rules());
        let completed = lifecycle.process(
            state,
            rules(),
            &mut rand,
            |_| Some(true),
            |_, _, _| Ok(Some(())),
        );
        assert_eq!(completed.spawned.len(), 1);
        assert_eq!(completed.spawned[0].square, [1, 1, 0]);
        assert!(completed.deferred_rooms.is_empty() && completed.errors.is_empty());
        assert!(state.world.meta_grid.room(r).done_spawn);
        assert!(!state.world.meta_grid.building(BuildingRef(0)).alarmed);
        assert_eq!(
            state.chunks[0].save.as_ref().unwrap().spawned_rooms,
            vec![42]
        );

        // Simulate a stale asynchronous replacement of the same resident
        // chunk: its previous snapshot has no room mark.
        state.chunks[0].save = None;
        lifecycle.observe(state, [3, 3, 0], [r], rules());
        assert_eq!(
            state.chunks[0].save.as_ref().unwrap().spawned_rooms,
            vec![42]
        );
        let again = lifecycle.process(state, rules(), &mut rand, |_| None, |_, _, _| Ok(Some(())));
        assert!(again.spawned.is_empty() && again.deferred_rooms.is_empty());
    }
}

/// Foreground-owned state, retained for the entire world session. The
/// streaming worker does not own population state; its chunk snapshots may
/// predate room spawning. Never reuse this ledger for a different world.
#[derive(Default)]
pub struct PopulationLifecycle {
    resident: HashSet<[i32; 2]>,
    next_resident: HashSet<[i32; 2]>,
    spotted: VecDeque<RoomRef>,
    chunk_jobs: VecDeque<([i32; 2], RoomRef)>,
    spawned_rooms: HashMap<[i32; 2], Vec<i64>>,
    awaiting_visibility: HashSet<RoomRef>,
}

pub struct PopulationUpdate<T> {
    pub spawned: Vec<RoomSpawned<T>>,
    pub deferred_rooms: Vec<RoomRef>,
    pub errors: Vec<String>,
}

impl PopulationLifecycle {
    /// IsoChunk.randomizeBuildingsEtc and FBORenderCell.checkSeenRooms:
    /// invoke after accepting a snapshot, and after player movement. The
    /// optional room events must come from actual IsoRoom.onSee admission.
    pub fn observe(
        &mut self,
        state: &mut SceneState,
        player_square: [i32; 3],
        seen_rooms: impl IntoIterator<Item = RoomRef>,
        rules: PopulationRules,
    ) {
        self.restore_chunk_flags(state);
        self.next_resident.clear();
        self.next_resident
            .extend(state.chunks.iter().map(|c| [c.wx, c.wy]));
        self.chunk_jobs
            .retain(|(c, _)| self.next_resident.contains(c));
        if !rules.client {
            for chunk in state.chunks.iter().map(|c| [c.wx, c.wy]) {
                if !self.resident.contains(&chunk) {
                    for room in state.population_chunk_rooms(chunk, &[player_square[2]]) {
                        self.chunk_jobs.push_back((chunk, room));
                    }
                }
            }
            for room in seen_rooms {
                for r in state.population_room_seen(room, &[player_square[2]]) {
                    self.enqueue(state, r);
                }
            }
            state.population_visit_building(player_square);
            for room in state.population_check_seen_rooms(player_square) {
                self.enqueue(state, room);
            }
        }
        std::mem::swap(&mut self.resident, &mut self.next_resident);
    }

    fn enqueue(&mut self, state: &SceneState, room: RoomRef) {
        if !state.world.meta_grid.room(room).done_spawn && !self.spotted.contains(&room) {
            self.spotted.push_back(room);
        }
    }

    // Copy actual observed flags, including those loaded from native saves.
    // Restore before considering a new chunk eligible, not after allocation.
    fn restore_chunk_flags(&mut self, state: &mut SceneState) {
        for i in 0..state.chunks.len() {
            let p = [state.chunks[i].wx, state.chunks[i].wy];
            if let Some(save) = state.chunks[i].save.as_ref() {
                if !save.spawned_rooms.is_empty() {
                    let known = self.spawned_rooms.entry(p).or_default();
                    for &id in &save.spawned_rooms {
                        if !known.contains(&id) {
                            known.push(id);
                        }
                    }
                }
            }
            if let Some(known) = self.spawned_rooms.get(&p) {
                for &id in known {
                    state.population_mark_chunk(p, id);
                }
            }
        }
    }

    /// IsoCell.ProcessSpottedRooms: process actual load and room events.
    /// Unknown native lighting bits defer the event; never guess them. Errors
    /// are returned alongside already-created actors, not in place of them.
    pub fn process<R: JavaRandom, T>(
        &mut self,
        state: &mut SceneState,
        rules: PopulationRules,
        rand: &mut RandAbstract<R>,
        seen: impl Fn([i32; 3]) -> Option<bool>,
        mut create: impl FnMut(
            &mut RandAbstract<R>,
            [i32; 3],
            IsoDirections,
        ) -> Result<Option<T>, String>,
    ) -> PopulationUpdate<T> {
        self.process_with_scene(state, rules, rand, seen, |_, rand, square, dir| {
            create(rand, square, dir)
        })
    }

    /// The constructor may inspect the actual resident square and room
    /// metadata, without borrowing the foreground scene across its mutations.
    pub fn process_with_scene<R: JavaRandom, T>(
        &mut self,
        state: &mut SceneState,
        rules: PopulationRules,
        rand: &mut RandAbstract<R>,
        seen: impl Fn([i32; 3]) -> Option<bool>,
        mut create: impl FnMut(
            &SceneState,
            &mut RandAbstract<R>,
            [i32; 3],
            IsoDirections,
        ) -> Result<Option<T>, String>,
    ) -> PopulationUpdate<T> {
        let mut update = PopulationUpdate {
            spawned: Vec::new(),
            deferred_rooms: Vec::new(),
            errors: Vec::new(),
        };
        if rules.client {
            return update;
        }
        while let Some((chunk, room)) = self.chunk_jobs.pop_front() {
            match state.population_spawn_room_into(
                room,
                Some(chunk),
                rules,
                rand,
                &seen,
                &mut create,
                &mut update.spawned,
            ) {
                Ok(()) => {}
                Err(err) => update.errors.push(err),
            }
        }
        for _ in 0..self.spotted.len() {
            let Some(room) = self.spotted.pop_front() else {
                break;
            };
            // A deferred full-building event must not silently turn into the
            // different partial-building algorithm when the player leaves.
            if self.awaiting_visibility.contains(&room)
                && !state
                    .world
                    .meta_grid
                    .room(room)
                    .building
                    .is_some_and(|b| state.population_fully_streamed(b))
            {
                self.spotted.push_back(room);
                update.deferred_rooms.push(room);
                continue;
            }
            match state.population_spawn_room_into(
                room,
                None,
                rules,
                rand,
                &seen,
                &mut create,
                &mut update.spawned,
            ) {
                Ok(()) => {
                    self.awaiting_visibility.remove(&room);
                }
                Err(err) if !state.world.meta_grid.room(room).done_spawn => {
                    self.spotted.push_back(room);
                    update.deferred_rooms.push(room);
                    if err.starts_with("missing original seen flag") {
                        self.awaiting_visibility.insert(room);
                    } else {
                        update.errors.push(err);
                    }
                }
                Err(err) => update.errors.push(err),
            }
        }
        self.restore_chunk_flags(state);
        update
    }
}

impl SceneState {
    /// zombie.util.AddCoopPlayer (CheckMapLoading): the new character's room and building are explored.
    pub fn explore_spawn(&mut self, (x, y, z): (i32, i32, i32)) {
        let g = &mut self.world.meta_grid;
        let Some(room) = g.get_room_at(x, y, z) else {
            return;
        };
        g.room_defs[room.0 as usize].explored = true;
        if let Some(b) = g.room(room).building {
            for r in g.building(b).rooms.clone() {
                g.room_defs[r.0 as usize].explored = true;
            }
        }
    }

    // The foreground and asynchronous worker create runtime IsoRoom indices
    // independently. A streamed square's stable room ID, unlike sq.room, can
    // identify the original metadata without trusting the worker's index.
    fn population_room_at(&self, p: [i32; 3]) -> Option<RoomRef> {
        let id = self.get_grid_square(p[0], p[1], p[2])?.room_id;
        if id == -1 {
            return None;
        }
        let grid = &self.world.meta_grid;
        grid.get_cell_data(room_id::get_cell_x(id), room_id::get_cell_y(id))?
            .rooms
            .get(&id)
            .copied()
    }

    fn population_building_rooms(&self, room: RoomRef) -> Vec<RoomRef> {
        let grid = &self.world.meta_grid;
        if let Some(building) = self
            .population_runtime_room(room)
            .and_then(|i| grid.iso_rooms.get(i))
            .and_then(|r| grid.iso_buildings.get(r.building))
        {
            return building
                .rooms
                .iter()
                .filter_map(|i| grid.iso_rooms.get(*i).map(|r| r.def))
                .collect();
        }
        // IsoBuilding.CreateFrom traverses BuildingDef.rooms in this order.
        // A worker may have instantiated the building before the foreground.
        grid.room_defs
            .get(room.0 as usize)
            .and_then(|r| r.building)
            .and_then(|b| grid.building_defs.get(b.0 as usize))
            .map(|b| b.rooms.clone())
            .unwrap_or_default()
    }
    fn population_runtime_room(&self, room: RoomRef) -> Option<usize> {
        let grid = &self.world.meta_grid;
        let id = grid.room_defs.get(room.0 as usize)?.id;
        grid.iso_room_by_id.get(&id).copied()
    }

    /// IsoPlayer.updateInternal2: the building the player stands in has been visited (BuildingDef.setHasBeenVisited; its
    /// stashes leave the session's list when the game is saved). An invisible player does not exist here.
    fn population_visit_building(&mut self, player_square: [i32; 3]) {
        let grid = &self.world.meta_grid;
        let building = self
            .population_room_at(player_square)
            .and_then(|room| grid.room(room).building);
        if let Some(building) = building {
            self.world.meta_grid.building_defs[building.0 as usize].has_been_visited = true;
        }
    }

    /// FBORenderCell.checkSeenRooms: the player's actual current building,
    /// not a synthetic view cone. Return the roomSpotted queue in building
    /// runtime room order. Caller retains these until processed.
    pub fn population_check_seen_rooms(&mut self, player_square: [i32; 3]) -> Vec<RoomRef> {
        let z = player_square[2];
        let Some(room) = self.population_room_at(player_square) else {
            return Vec::new();
        };
        let refs = self.population_building_rooms(room);
        let mut result = Vec::new();
        for r in refs {
            let def = &mut self.world.meta_grid.room_defs[r.0 as usize];
            if !def.explored && (def.level - z).abs() <= 1 {
                def.explored = true;
                result.push(r);
            }
        }
        result
    }

    /// IsoRoom.onSee. Only call on an actual seen-room event supplied by
    /// the host. This marks every runtime room in the same building at an
    /// admitted player level, just like Java, not arbitrary nearby rooms.
    pub fn population_room_seen(&mut self, room: RoomRef, player_levels: &[i32]) -> Vec<RoomRef> {
        let refs = self.population_building_rooms(room);
        let mut result = Vec::new();
        for r in refs {
            let def = &mut self.world.meta_grid.room_defs[r.0 as usize];
            if player_levels.iter().any(|z| (def.level - *z).abs() <= 1) {
                def.explored = true;
                if !result.contains(&r) {
                    result.push(r);
                }
            }
        }
        result
    }

    /// Loaded chunks of RoomDef.forEachChunk, in rectangle traversal order.
    /// Java's final HashSet iteration is identity-hash dependent; this
    /// deterministic order is not claimed RNG-identical across chunks.
    fn population_room_chunks(&self, room: &RoomDef) -> Vec<[i32; 2]> {
        let mut result = Vec::new();
        for r in &room.rects {
            let (x2, y2) = (r.get_x2(), r.get_y2());
            let max_x = x2 / 8 - i32::from(x2.rem_euclid(8) == 0);
            let max_y = y2 / 8 - i32::from(y2.rem_euclid(8) == 0);
            for cy in r.y / 8..=max_y {
                for cx in r.x / 8..=max_x {
                    let p = [cx, cy];
                    if self.chunk_index.contains_key(&(cx, cy)) && !result.contains(&p) {
                        result.push(p);
                    }
                }
            }
        }
        result
    }

    /// IsoChunk.randomizeBuildingsEtc: call for an actual loaded chunk,
    /// after its rooms have been instantiated. Uses saved spawnedRooms,
    /// actual building rooms, doneSpawn, level and rectangle intersection.
    pub fn population_chunk_rooms(&self, chunk: [i32; 2], player_levels: &[i32]) -> Vec<RoomRef> {
        let [cx, cy] = chunk;
        let Some(&ix) = self.chunk_index.get(&(cx, cy)) else {
            return Vec::new();
        };
        let flags = self.chunks[ix]
            .save
            .as_ref()
            .map_or(&[][..], |s| s.spawned_rooms.as_slice());
        let grid = &self.world.meta_grid;
        let mut buildings = Vec::new();
        // Java asks metaGrid.getRoomsIntersecting(chunk origin - 1,9,9).
        // Read the real metadata lists of intersecting chunks rather than
        // the foreground's potentially stale runtime room table.
        let (x, y) = (cx * 8 - 1, cy * 8 - 1);
        for yy in y / 8..=cy {
            for xx in x / 8..=cx {
                if let Some(meta) = grid.get_chunk_data(xx, yy) {
                    for &r in meta.rooms() {
                        let def = grid.room(r);
                        if let Some(b) = def.building {
                            if !def.intersects(x, y, 9, 9)
                                || (def.is_empty_outside() && !grid.building(b).rooms.is_empty())
                            {
                                continue;
                            }
                            if !buildings.iter().any(|(id, _)| *id == b) {
                                buildings.push((b, r));
                            }
                        }
                    }
                }
            }
        }
        let mut result = Vec::new();
        for (_, room) in buildings {
            for r in self.population_building_rooms(room) {
                if population_spawn::should_spawn_chunk_room(
                    grid.room(r),
                    chunk,
                    flags,
                    player_levels,
                    false,
                ) {
                    result.push(r);
                }
            }
        }
        result
    }

    /// Original isFree(false), floor material Water and pathMatrix cardinal
    /// neighbours. Recompute the path matrix against the actual resident
    /// getter (including adjacent chunks), not the renderer collision grid.
    pub fn population_spawn_square(&self, p: [i32; 3], seen: bool) -> Option<SpawnSquare> {
        let [x, y, z] = p;
        let sq = self.get_grid_square(x, y, z)?;
        let (_, matrix, _) = sq.calculate_matrices(&self.world.alias, self);
        let adjacent = [(0, -1), (0, 1), (-1, 0), (1, 0)].map(|(dx, dy)| {
            self.get_grid_square(x + dx, y + dy, z)
                .map(|_| matrix & (1 << ((1 + dx) + (1 + dy) * 3 + 9)) != 0)
        });
        let water = sq
            .get_floor(&self.world.sprites)
            .and_then(|i| sq.objects[i].sprite)
            .and_then(|s| {
                self.world
                    .sprites
                    .sprite(s)
                    .properties
                    .get(&self.world.alias, "FloorMaterial")
            })
            == Some("Water");
        Some(SpawnSquare {
            free: sq.is_free(false, false),
            seen,
            water,
            adjacent,
        })
    }

    pub fn population_room_facts(
        &self,
        room: RoomRef,
        rules: PopulationRules,
    ) -> Result<RoomSpawnFacts, String> {
        let grid = &self.world.meta_grid;
        let def = grid
            .room_defs
            .get(room.0 as usize)
            .ok_or("missing population room definition")?;
        let building_rooms = def
            .building
            .map(|_| self.population_building_rooms(room).len() as i32);
        let meta_intensity = grid
            .get_chunk_data(def.x / 8, def.y / 8)
            .map(|m| m.get_unadjusted_zombie_intensity() as u8);
        Ok(RoomSpawnFacts {
            zombies_disabled: rules.zombies_disabled,
            client: rules.client,
            last_stand: rules.last_stand,
            tutorial: rules.tutorial,
            zombies: rules.zombies,
            building_rooms,
            meta_intensity,
        })
    }

    fn population_fully_streamed(&self, building: BuildingRef) -> bool {
        self.world
            .meta_grid
            .building(building)
            .overlapped_chunks
            .as_chunks::<2>()
            .0
            .iter()
            .all(|p| {
                self.chunk_index
                    .contains_key(&(i32::from(p[0]), i32::from(p[1])))
            })
    }

    fn population_mark_chunk(&mut self, chunk: [i32; 2], id: i64) {
        let key = (chunk[0], chunk[1]);
        if let Some(&i) = self.chunk_index.get(&key) {
            let save = self.chunks[i]
                .save
                .get_or_insert_with(|| Box::new(ChunkSave::default()));
            if !save.spawned_rooms.contains(&id) {
                save.spawned_rooms.push(id);
                if let Some(stream) = self.stream.as_mut() {
                    stream.dirty.insert(key);
                }
            }
        }
    }

    /// Process a queued roomSpotted (chunk=None), or a previously spotted
    /// room's new loaded chunk (Some). Exact seen bits are needed only for
    /// the full-building branch. Unknown visibility returns an error before
    /// committing spawn flags or drawing spawn locations. The original room
    /// count is computed and cached first; rooms with zero need no seen bits.
    /// Host create callback owns actual zombie construction and its RNG.
    pub fn population_spawn_room<R: JavaRandom, T>(
        &mut self,
        room: RoomRef,
        chunk: Option<[i32; 2]>,
        rules: PopulationRules,
        rand: &mut RandAbstract<R>,
        seen: impl Fn([i32; 3]) -> Option<bool>,
        mut create: impl FnMut(
            &mut RandAbstract<R>,
            [i32; 3],
            IsoDirections,
        ) -> Result<Option<T>, String>,
    ) -> Result<Vec<RoomSpawned<T>>, String> {
        let mut out = Vec::new();
        self.population_spawn_room_into(
            room,
            chunk,
            rules,
            rand,
            seen,
            |_, rand, square, dir| create(rand, square, dir),
            &mut out,
        )?;
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    fn population_spawn_room_into<R: JavaRandom, T>(
        &mut self,
        room: RoomRef,
        chunk: Option<[i32; 2]>,
        rules: PopulationRules,
        rand: &mut RandAbstract<R>,
        seen: impl Fn([i32; 3]) -> Option<bool>,
        mut create: impl FnMut(
            &SceneState,
            &mut RandAbstract<R>,
            [i32; 3],
            IsoDirections,
        ) -> Result<Option<T>, String>,
        out: &mut Vec<RoomSpawned<T>>,
    ) -> Result<(), String> {
        if rules.client {
            return Ok(());
        }
        let mut def = self
            .world
            .meta_grid
            .room_defs
            .get(room.0 as usize)
            .ok_or("missing population room")?
            .clone();
        if chunk.is_none() && def.done_spawn {
            return Ok(());
        }
        if let Some([cx, cy]) = chunk {
            let Some(&i) = self.chunk_index.get(&(cx, cy)) else {
                return Ok(());
            };
            if !def.done_spawn
                || population_spawn::chunk_area_fraction(&def, [cx, cy]) <= 0.0
                || self.chunks[i]
                    .save
                    .as_ref()
                    .is_some_and(|s| s.spawned_rooms.contains(&def.id))
            {
                return Ok(());
            }
        }
        let building = def.building.ok_or("population room has no building")?;
        let facts = self.population_room_facts(room, rules)?;
        let full = chunk.is_none() && self.population_fully_streamed(building);
        let chunks = chunk.map_or_else(|| self.population_room_chunks(&def), |p| vec![p]);
        let count = population_spawn::cached_room_count(
            &mut self.world.meta_grid.room_defs[room.0 as usize],
            facts,
            rand,
        )?;
        // Preflight only real candidates; never infer isSeen from proximity,
        // LOS or current room membership. Unseen-weighted branch cannot run
        // until caller has actual visibility flags.
        let mut seen_bits = std::collections::HashMap::new();
        if full && !rules.zombies_disabled && !rules.tutorial && count > 0 {
            for r in &def.rects {
                for x in r.x..r.get_x2() {
                    for y in r.y..r.get_y2() {
                        let p = [x, y, def.level];
                        if population_spawn::can_spawn_at(p, &|p| {
                            self.population_spawn_square(p, false)
                        }) {
                            let value = seen(p).ok_or_else(|| {
                                format!("missing original seen flag for indoor spawn square {p:?}")
                            })?;
                            seen_bits.insert(p, value);
                        }
                    }
                }
            }
        }
        if chunk.is_none() {
            self.world.meta_grid.room_defs[room.0 as usize].done_spawn = true;
        }
        // roomSpotted marks every currently resident room chunk before count.
        for &c in &chunks {
            self.population_mark_chunk(c, def.id);
        }
        if count <= 0 {
            return Ok(());
        }
        def.spawn_count = count;
        let groups = if full {
            vec![None]
        } else {
            chunks.into_iter().map(Some).collect()
        };
        for group in groups {
            let eligible =
                |p| self.population_spawn_square(p, seen_bits.get(&p).copied().unwrap_or(false));
            // The Java method clears building.alarmed when it has at least
            // one choice (even if all constructor attempts fail).
            let has_choice = !rules.zombies_disabled
                && !(group.is_none() && rules.tutorial)
                && def.rects.iter().any(|r| {
                    let (mut x1, mut y1, mut x2, mut y2) = (r.x, r.y, r.get_x2(), r.get_y2());
                    if let Some([cx, cy]) = group {
                        x1 = x1.max(cx * 8);
                        y1 = y1.max(cy * 8);
                        x2 = x2.min((cx + 1) * 8);
                        y2 = y2.min((cy + 1) * 8);
                    }
                    (x1..x2).any(|x| {
                        (y1..y2)
                            .any(|y| population_spawn::can_spawn_at([x, y, def.level], &eligible))
                    })
                });
            if has_choice {
                self.world.meta_grid.building_defs[building.0 as usize].alarmed = false;
            }
            population_spawn::spawn_room_into(
                &def,
                count,
                group,
                facts,
                rand,
                |p| self.population_spawn_square(p, seen_bits.get(&p).copied().unwrap_or(false)),
                |rand, square, dir| create(self, rand, square, dir),
                out,
            )?;
        }
        Ok(())
    }
}
