//! zombie.iso.IsoMetaGrid.load(ByteBuffer): `map_meta.bin`, the saved state of the meta grid's rooms and buildings and
//! the world lists stored after them (safehouses, non-PvP zones, factions, designation zones, stashes, unique
//! randomized-building stories).
use super::iso_meta_grid::IsoMetaGrid;
use crate::java::JavaRandom;
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::characters::faction::Faction;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::stash::stash_system::StashSystem;
use crate::zombie::iso::areas::designation_zone::DesignationZone;
use crate::zombie::iso::areas::non_pvp_zone::NonPvpZone;
use crate::zombie::iso::areas::safe_house::SafeHouse;

/// Which kind of game reads the file: `GameServer.server`, `GameClient.client`, or neither (single player). The
/// stash part differs: a server's file has the stash block's end position in front of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetaSide {
    SinglePlayer,
    Server,
    Client,
}

/// What `IsoMetaGrid.load` reads besides the room and building state it writes into the grid.
#[derive(Clone, Debug, PartialEq)]
pub struct MapMeta {
    pub world_version: i32,
    pub total_buildings: i32,
    pub total_alarmed: i32,
    /// zombie.iso.areas.SafeHouse.safehouseList
    pub safehouses: Vec<SafeHouse>,
    /// zombie.iso.areas.NonPvpZone.nonPvpZoneList
    pub non_pvp_zones: Vec<NonPvpZone>,
    /// zombie.characters.Faction.factions
    pub factions: Vec<Faction>,
    /// zombie.iso.areas.DesignationZoneAnimal.designationAnimalZoneList (`DesignationZone.allZones`: see `in_all_zones`)
    pub designation_zones: Vec<DesignationZone>,
    /// `None` on a client, which skips the stash block.
    pub stash_system: Option<StashSystem>,
    /// zombie.randomizedWorld.randomizedBuilding.RBBasic.uniqueRDSSpawned
    pub unique_rds_spawned: Vec<String>,
    /// What the original logs (size mismatch, meta ids the grid does not know) and reads past.
    pub log: Vec<String>,
}

/// A world without a `map_meta.bin`: every list empty, the stash system initialised.
impl Default for MapMeta {
    fn default() -> Self {
        MapMeta {
            world_version: 0,
            total_buildings: 0,
            total_alarmed: 0,
            safehouses: Vec::new(),
            non_pvp_zones: Vec::new(),
            factions: Vec::new(),
            designation_zones: Vec::new(),
            stash_system: Some(StashSystem::default()),
            unique_rds_spawned: Vec::new(),
            log: Vec::new(),
        }
    }
}

/// The world version whose `map_meta.bin` lists are laid out as today's (SafeHouse got its last fields there).
const WORLD_LISTS_VERSION: i32 = 223;

/// A whole `map_meta.bin`: these rooms and buildings, and the lists of `existing` (`save_keeping_world_lists`).
pub fn keep_world_lists(rooms_and_buildings: &[u8], existing: Option<&[u8]>) -> Vec<u8> {
    let mut output = ByteBufferWriter::new();
    output.put_bytes(rooms_and_buildings);
    let kept = existing.and_then(|data| {
        let (version, start) = world_lists_start(data).ok()?;
        (version >= WORLD_LISTS_VERSION).then(|| &data[start..])
    });
    match kept {
        Some(lists) => output.put_bytes(lists),
        None => MapMeta::default().save_world_lists(&mut output),
    }
    output.bytes().to_vec()
}

/// Where each cell (x, y) of `savePart` 0's bytes is, in the file's order.
#[allow(clippy::type_complexity)]
fn cells_of(data: &[u8]) -> Result<Vec<(i32, i32, std::ops::Range<usize>)>, String> {
    let mut b = ByteBuffer::wrap(data);
    b.set_position(8)?;
    let (x1, y1, x2, y2) = (b.get_int()?, b.get_int()?, b.get_int()?, b.get_int()?);
    let mut cells = Vec::new();
    for x in x1..=x2 {
        for y in y1..=y2 {
            let start = b.position();
            // rooms: metaID, flags; buildings: as `world_lists_start` of the present version
            for size in [10, 23] {
                let count = usize::try_from(b.get_int()?).map_err(|e| e.to_string())?;
                b.set_position(b.position() + count * size)?;
            }
            cells.push((x, y, start..b.position()));
        }
    }
    Ok(cells)
}

/// Where the world lists of a `map_meta.bin` start (the end of `savePart` 0), and the file's world version.
pub fn world_lists_start(data: &[u8]) -> Result<(i32, usize), String> {
    let mut b = ByteBuffer::wrap(data);
    if b.get_bytes(4)? != b"META" {
        return Err("invalid map_meta magic".into());
    }
    let version = b.get_int()?;
    let (x1, y1, x2, y2) = (b.get_int()?, b.get_int()?, b.get_int()?, b.get_int()?);
    let mut skip = |size: usize| -> Result<(), String> {
        let count = usize::try_from(b.get_int()?).map_err(|e| e.to_string())?;
        if count > b.remaining() / size {
            return Err("invalid map_meta count".into());
        }
        b.set_position(b.position() + count * size)
    };
    // metaID, alarmed, keyId, seen, visited, lootRespawnHour, alarmDecay (201)
    let building = if version >= 201 { 23 } else { 19 };
    for _ in x1..=x2 {
        for _ in y1..=y2 {
            skip(10)?;
            skip(building)?;
        }
    }
    Ok((version, b.position()))
}

/// Whether the file is one this port wrote before 2026-12-24: every list empty and no stash block between them.
pub fn is_missing_stash_block(data: &[u8]) -> bool {
    world_lists_start(data).is_ok_and(|(_, start)| data[start..] == [0; 20])
}

impl MapMeta {
    /// zombie.iso.IsoMetaGrid.savePart, part 1, in single player. `stash_system` None is StashSystem.allStashes null:
    /// StashSystem.save then writes nothing.
    pub fn save_world_lists(&self, output: &mut ByteBufferWriter) {
        output.put_int(self.safehouses.len() as i32);
        for safehouse in &self.safehouses {
            safehouse.save(output);
        }
        output.put_int(self.non_pvp_zones.len() as i32);
        for zone in &self.non_pvp_zones {
            zone.save(output);
        }
        output.put_int(self.factions.len() as i32);
        for faction in &self.factions {
            faction.save(output);
        }
        let all_zones = || self.designation_zones.iter().filter(|z| z.in_all_zones);
        output.put_int(all_zones().count() as i32);
        for zone in all_zones() {
            zone.save(output);
        }
        if let Some(stash_system) = &self.stash_system {
            stash_system.save(output);
        }
        output.put_int(self.unique_rds_spawned.len() as i32);
        for name in &self.unique_rds_spawned {
            write_string(output, Some(name));
        }
    }
}

impl IsoMetaGrid {
    /// zombie.iso.IsoMetaGrid.save(ByteBuffer) in single player: savePart 0, then 1.
    pub fn save_single_player(&self, meta: &MapMeta, output: &mut ByteBufferWriter) {
        self.save_rooms_and_buildings(output);
        meta.save_world_lists(output);
    }

    /// The whole `map_meta.bin` with this grid's rooms and buildings and the world lists of `existing`, the save's file
    /// as it is, byte for byte (NOT the original, which has both in one process: here the world scene holds the live
    /// grid and the menu session the lists). Without a file, or with lists of a format before `WORLD_LISTS_VERSION`,
    /// the lists are `MapMeta::default()`'s.
    pub fn save_keeping_world_lists(&self, existing: Option<&[u8]>) -> Vec<u8> {
        let mut output = ByteBufferWriter::new();
        self.save_rooms_and_buildings(&mut output);
        keep_world_lists(output.bytes(), existing)
    }

    /// `load` of the rooms and buildings another grid of this world saved (`save_rooms_and_buildings`), where `before`
    /// are the ones loaded last: only the cells that differ are read again.
    pub fn load_rooms_and_buildings(
        &mut self,
        before: Option<&[u8]>,
        now: &[u8],
    ) -> Result<(), String> {
        let mut lists = ByteBufferWriter::new();
        MapMeta::default().save_world_lists(&mut lists);
        let rand = &mut RandAbstract::new(crate::java::Random::new(0));
        let mut load = |grid: &mut Self, parts: &[&[u8]]| {
            let file = [&parts.concat()[..], lists.bytes()].concat();
            grid.load(&mut ByteBuffer::wrap(&file), MetaSide::SinglePlayer, rand)
                .map(|_| ())
        };
        let cells = |data| cells_of(data).ok();
        let same_cells = before.and_then(|b| Some((b, cells(b)?, cells(now)?)));
        let Some((before, old, new)) = same_cells.filter(|(b, ..)| b[..24] == now[..24]) else {
            return load(self, &[now]);
        };
        for ((x, y, was), (_, _, is)) in old.into_iter().zip(new) {
            if before[was] != now[is.clone()] {
                let range = [x, y, x, y].map(i32::to_be_bytes).concat();
                load(self, &[&now[..8], &range, &now[is]])?;
            }
        }
        Ok(())
    }

    /// zombie.iso.IsoMetaGrid.savePart, part 0: the room and building state in column-major cell order.
    pub fn save_rooms_and_buildings(&self, output: &mut ByteBufferWriter) {
        output.put_bytes(b"META");
        output.put_int(253);
        output.put_int(self.min_x);
        output.put_int(self.min_y);
        output.put_int(self.max_x);
        output.put_int(self.max_y);
        for x in self.min_x..=self.max_x {
            for y in self.min_y..=self.max_y {
                let cell = self
                    .get_cell_data(x, y)
                    .filter(|c| c.info_priority.is_some());
                let rooms: Vec<_> = cell
                    .into_iter()
                    .flat_map(|c| &c.room_list)
                    .map(|&r| self.room(r))
                    .filter(|r| !r.user_defined)
                    .collect();
                output.put_int(rooms.len() as i32);
                for room in rooms {
                    output.put_long(room.meta_id);
                    let flags = i16::from(room.explored)
                        | (i16::from(room.lights_active) << 1)
                        | (i16::from(room.done_spawn) << 2)
                        | (i16::from(room.roof_fixed) << 3);
                    output.put_short(flags);
                }
                let buildings: Vec<_> = cell
                    .into_iter()
                    .flat_map(|c| &c.buildings)
                    .map(|&b| self.building(b))
                    .filter(|b| !b.user_defined)
                    .collect();
                output.put_int(buildings.len() as i32);
                for building in buildings {
                    output.put_long(building.meta_id);
                    output.put(i8::from(building.alarmed));
                    output.put_int(building.key_id);
                    output.put(i8::from(building.seen));
                    output.put(i8::from(building.has_been_visited));
                    output.put_int(building.loot_respawn_hour);
                    output.put_int(building.alarm_decay);
                }
            }
        }
    }

    /// Read only original building key identities for the scene. Do not
    /// partially apply corrupt metadata or invent missing building keys.
    pub fn load_building_keys(&mut self, b: &mut ByteBuffer) -> Result<usize, String> {
        if b.get_bytes(4)? != b"META" {
            return Err("invalid map_meta magic".into());
        }
        let version = b.get_int()?;
        if !(201..=253).contains(&version) {
            return Err("unsupported map_meta version".into());
        }
        let (x1, y1, x2, y2) = (b.get_int()?, b.get_int()?, b.get_int()?, b.get_int()?);
        let width = i64::from(x2) - i64::from(x1) + 1;
        let height = i64::from(y2) - i64::from(y1) + 1;
        if width <= 0
            || height <= 0
            || width
                .checked_mul(height)
                .is_none_or(|n| n as u64 > b.remaining() as u64 / 8)
        {
            return Err("invalid map_meta cell range".into());
        }
        let mut keys = Vec::new();
        for x in x1..=x2 {
            for y in y1..=y2 {
                let rooms = b.get_int()?;
                if rooms < 0 || rooms as usize > b.remaining() / 10 {
                    return Err("invalid room count".into());
                }
                b.get_bytes(rooms as usize * 10)?;
                let count = b.get_int()?;
                if count < 0 || count as usize > b.remaining() / 23 {
                    return Err("invalid building count".into());
                }
                let mut seen = std::collections::HashSet::new();
                for _ in 0..count {
                    let id = b.get_long()?;
                    if !seen.insert(id) {
                        return Err(format!("duplicate building metaID #{id} in cell {x},{y}"));
                    }
                    b.get()?;
                    let key = b.get_int()?;
                    b.get_bytes(10)?;
                    if let Some(def) = self
                        .get_cell_data(x, y)
                        .and_then(|c| c.building_by_meta_id.get(&id).copied())
                    {
                        keys.push((def, key));
                    }
                }
            }
        }
        let n = keys.len();
        for (def, key) in keys {
            self.building_mut(def).key_id = key;
        }
        Ok(n)
    }

    /// zombie.iso.IsoMetaGrid.load(ByteBuffer): magic, world version and the saved cell range, then for every cell of
    /// the range (columns first) its rooms (meta id, flags: explored, lights active, done spawn, roof fixed) and
    /// buildings (meta id, alarmed, key id, seen, visited, loot respawn hour, alarm decay from world version 201),
    /// applied to the room or building with that meta id in a loaded cell; then the safehouses, non-PvP zones,
    /// factions, designation zones, the stash system and `RBBasic.uniqueRDSSpawned`.
    /// `rand` is `Rand`: a faction without a tag and a new designation zone draw from it.
    pub fn load<R: JavaRandom>(
        &mut self,
        b: &mut ByteBuffer,
        side: MetaSide,
        rand: &mut RandAbstract<R>,
    ) -> Result<MapMeta, String> {
        let _magic = b.get_bytes(4)?;
        let world_version = b.get_int()?;
        let (x1, y1, x2, y2) = (b.get_int()?, b.get_int()?, b.get_int()?, b.get_int()?);
        let mut m = MapMeta {
            world_version,
            ..MapMeta::default()
        };
        let (w, h) = (
            x2.wrapping_sub(x1).wrapping_add(1),
            y2.wrapping_sub(y1).wrapping_add(1),
        );
        if w != self.grid_x() || h != self.grid_y() {
            m.log.push(format!(
                "map_meta.bin world size ({w}x{h}) does not match the current map size ({}x{})",
                self.grid_x(),
                self.grid_y()
            ));
        }
        for x in x1..=x2 {
            for y in y1..=y2 {
                // cell != null && cell.info != null
                let loaded = self
                    .get_cell_data(x, y)
                    .is_some_and(|c| c.info_priority.is_some());
                for _ in 0..b.get_int()? {
                    let meta_id = b.get_long()?;
                    let flags = b.get_short()?;
                    if !loaded {
                        continue;
                    }
                    let r = self
                        .get_cell_data(x, y)
                        .and_then(|c| c.room_by_meta_id.get(&meta_id).copied());
                    match r {
                        Some(r) => {
                            let room = self.room_mut(r);
                            room.explored = flags & 1 != 0;
                            room.lights_active = flags & 2 != 0;
                            room.done_spawn = flags & 4 != 0;
                            room.roof_fixed = flags & 8 != 0;
                        }
                        None => m.log.push(format!(
                            "invalid room metaID #{meta_id} in cell {x},{y} while reading map_meta.bin"
                        )),
                    }
                }
                let num_buildings = b.get_int()?;
                m.total_buildings = m.total_buildings.wrapping_add(num_buildings);
                for _ in 0..num_buildings {
                    let meta_id = b.get_long()?;
                    let alarmed = b.get()? != 0;
                    let key_id = b.get_int()?;
                    let seen = b.get()? != 0;
                    let has_been_visited = b.get()? != 0;
                    let loot_respawn_hour = b.get_int()?;
                    let alarm_decay = if world_version >= 201 {
                        b.get_int()?
                    } else {
                        0
                    };
                    if !loaded {
                        continue;
                    }
                    let d = self
                        .get_cell_data(x, y)
                        .and_then(|c| c.building_by_meta_id.get(&meta_id).copied());
                    match d {
                        Some(d) => {
                            if alarmed {
                                m.total_alarmed += 1;
                            }
                            let def = self.building_mut(d);
                            def.alarmed = alarmed;
                            def.key_id = key_id;
                            def.seen = seen;
                            def.has_been_visited = has_been_visited;
                            def.loot_respawn_hour = loot_respawn_hour;
                            def.alarm_decay = alarm_decay;
                        }
                        None => m.log.push(format!(
                            "invalid building metaID #{meta_id} in cell {x},{y} while reading map_meta.bin"
                        )),
                    }
                }
            }
        }
        for _ in 0..b.get_int()? {
            m.safehouses.push(SafeHouse::load(b, world_version)?);
        }
        for _ in 0..b.get_int()? {
            m.non_pvp_zones.push(NonPvpZone::load(b, world_version)?);
        }
        for _ in 0..b.get_int()? {
            m.factions.push(Faction::load(b, world_version, rand)?);
        }
        for _ in 0..b.get_int()? {
            DesignationZone::load(b, world_version, &mut m.designation_zones, rand)?;
        }
        match side {
            MetaSide::Server => {
                let _position = b.get_int()?;
                m.stash_system = Some(StashSystem::load(b, world_version)?);
            }
            MetaSide::Client => {
                let position = b.get_int()?;
                b.set_position(usize::try_from(position).map_err(|e| e.to_string())?)?;
                m.stash_system = None;
            }
            MetaSide::SinglePlayer => m.stash_system = Some(StashSystem::load(b, world_version)?),
        }
        for _ in 0..b.get_int()? {
            m.unique_rds_spawned.push(read_string(b)?);
        }
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java_nio::ByteBufferWriter;
    use crate::zombie::iso::{
        building_def::BuildingDef, iso_meta_cell::IsoMetaCell, iso_meta_grid::BuildingRef,
    };

    /// Two grids of one world: what changes in one reaches the other, and a cell that did not change is not read again.
    #[test]
    fn only_the_cells_that_changed_are_loaded_again() {
        let grid = || {
            let mut grid = IsoMetaGrid::default();
            grid.create_step1(std::path::Path::new("."), &[], (0, 0, 1, 1))
                .unwrap();
            for (x, y, id) in [(0, 0, 42), (1, 1, 99)] {
                let mut cell = IsoMetaCell::new(x, y, Some(0));
                let r = BuildingRef(grid.building_defs.len() as u32);
                grid.building_defs.push(BuildingDef {
                    meta_id: id,
                    ..Default::default()
                });
                cell.buildings.push(r);
                cell.building_by_meta_id.insert(id, r);
                grid.set_cell(grid.cell_index(x, y).unwrap(), cell);
            }
            grid
        };
        let save = |g: &IsoMetaGrid| {
            let mut w = ByteBufferWriter::new();
            g.save_rooms_and_buildings(&mut w);
            w.bytes().to_vec()
        };
        let (mut scene, mut session) = (grid(), grid());
        scene.building_defs[0].key_id = 5;
        let first = save(&scene);
        session.load_rooms_and_buildings(None, &first).unwrap();
        assert_eq!(session.building_defs[0].key_id, 5);
        scene.building_defs[1].has_been_visited = true;
        session.building_defs[0].key_id = 6;
        let second = save(&scene);
        session
            .load_rooms_and_buildings(Some(&first), &second)
            .unwrap();
        assert!(session.building_defs[1].has_been_visited);
        assert_eq!(session.building_defs[0].key_id, 6);
    }

    #[test]
    fn building_keys_match_cell_and_meta_identity_transactionally() {
        let mut grid = IsoMetaGrid::default();
        grid.create_step1(std::path::Path::new("."), &[], (0, 0, 1, 1))
            .unwrap();
        for (x, y, id) in [(0, 0, 42), (0, 1, 42), (1, 0, 99)] {
            let mut cell = IsoMetaCell::new(x, y, Some(0));
            let r = BuildingRef(grid.building_defs.len() as u32);
            grid.building_defs.push(BuildingDef {
                meta_id: id,
                key_id: -1,
                ..Default::default()
            });
            cell.building_by_meta_id.insert(id, r);
            grid.set_cell(grid.cell_index(x, y).unwrap(), cell);
        }
        let mut w = ByteBufferWriter::new();
        w.put_bytes(b"META");
        w.put_int(249);
        for n in [0, 0, 1, 1] {
            w.put_int(n);
        }
        for (id, key) in [(42, 123), (42, 456), (101, 789), (42, 999)] {
            w.put_int(0);
            w.put_int(1);
            w.put_long(id);
            w.put(0);
            w.put_int(key);
            w.put(0);
            w.put(0);
            w.put_int(0);
            w.put_int(0);
        }
        let bytes = w.bytes();
        assert!(grid
            .load_building_keys(&mut ByteBuffer::wrap(&bytes[..bytes.len() - 1]))
            .is_err());
        assert!(grid.building_defs.iter().all(|b| b.key_id == -1));
        assert_eq!(
            grid.load_building_keys(&mut ByteBuffer::wrap(bytes))
                .unwrap(),
            2
        );
        assert_eq!(
            grid.building_defs
                .iter()
                .map(|b| b.key_id)
                .collect::<Vec<_>>(),
            vec![123, 456, -1]
        );
    }
    #[test]
    #[ignore = "requires installed original lot headers and worker15 original server save"]
    fn real_original_server_building_keys() -> Result<(), String> {
        use crate::zombie::basements::Basements;
        use crate::zombie::iso::iso_meta_grid::AlarmSettings;
        let root = std::path::PathBuf::from(
            std::env::var("DEADOXIDE_GAME_ROOT").map_err(|e| e.to_string())?,
        );
        let save = std::env::var("DEADOXIDE_META_FIXTURE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
                    "../../target/oracle/pz-oracle-saved-player-fixture/Saves/Multiplayer/oracle",
                )
            });
        let media = root.join("media");
        let dirs = IsoMetaGrid::lot_directories(&media, "Muldraugh, KY");
        let read = |name: &str| std::fs::read(save.join(name)).map_err(|e| e.to_string());
        let data = read("map_meta.bin")?;
        let basement = read("map_basements.bin")?;
        let mut grid = IsoMetaGrid::default();
        grid.create_step1(&media, &dirs, (-250, -250, 250, 250))?;
        let errors = grid.load_all_cells(&mut |_| 1, &mut |_, _| Vec::new());
        assert!(errors.is_empty(), "{errors:?}");
        grid.create_step2(
            &AlarmSettings {
                last_stand: false,
                power_grid_exists: true,
                alarm: 1,
                alarm_decay: 1,
            },
            &mut |_| 1,
            &mut |a, _| a,
        );
        Basements::before_load_meta_grid_from_save(&media, &mut grid, &dirs, &basement)?;
        let mut keys = ByteBuffer::wrap(&data);
        let count = grid.load_building_keys(&mut keys)?;
        // Independent byte inspection of worker15's original save: 9978
        // building rows and the first four authored identities in cell 0,34.
        assert_eq!(count, 9978);
        for (id, key) in [
            (15990880, 3732107),
            (14418034, 5521275),
            (12976207, 37978421),
            (13631607, 82527723),
        ] {
            let def = grid.get_cell_data(0, 34).unwrap().building_by_meta_id[&id];
            assert_eq!(grid.building(def).key_id, key);
        }
        assert_eq!(keys.position(), 3154266);
        let expected: Vec<_> = grid.building_defs.iter().map(|d| d.key_id).collect();
        for d in &mut grid.building_defs {
            d.key_id = -1;
        }
        let mut full = ByteBuffer::wrap(&data);
        let parsed = grid.load(
            &mut full,
            MetaSide::Server,
            &mut RandAbstract::new(crate::java::Random::new(0)),
        )?;
        assert_eq!(parsed.world_version, 249);
        assert_eq!(parsed.total_buildings, 9978);
        assert_eq!(full.remaining(), 0);
        assert_eq!(
            grid.building_defs
                .iter()
                .map(|d| d.key_id)
                .collect::<Vec<_>>(),
            expected
        );
        Ok(())
    }

    #[test]
    fn future_and_duplicate_building_rows_are_atomic() {
        let mut grid = IsoMetaGrid::default();
        grid.create_step1(std::path::Path::new("."), &[], (0, 0, 0, 0))
            .unwrap();
        let mut cell = IsoMetaCell::new(0, 0, Some(0));
        grid.building_defs.push(BuildingDef {
            meta_id: 42,
            key_id: -1,
            ..Default::default()
        });
        cell.building_by_meta_id.insert(42, BuildingRef(0));
        grid.set_cell(grid.cell_index(0, 0).unwrap(), cell);
        for version in [249, 253, 254] {
            let mut w = ByteBufferWriter::new();
            w.put_bytes(b"META");
            w.put_int(version);
            for _ in 0..4 {
                w.put_int(0);
            }
            w.put_int(0);
            w.put_int(2);
            for key in [123, 456] {
                w.put_long(42);
                w.put(0);
                w.put_int(key);
                w.put(0);
                w.put(0);
                w.put_int(0);
                w.put_int(0);
            }
            assert!(grid
                .load_building_keys(&mut ByteBuffer::wrap(w.bytes()))
                .is_err());
            assert_eq!(grid.building_defs[0].key_id, -1);
        }
    }
}
