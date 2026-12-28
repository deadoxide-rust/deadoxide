//! zombie.iso.SpawnPoints: every place a new character can start at and the buildings around them (the stories and the
//! alarms leave those alone). A server's own spawn point (parseServerSpawnPoint) is NOT PORTED.
use super::iso_meta_grid::{BuildingRef, IsoMetaGrid};
use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef};

#[derive(Clone, Default)]
pub struct SpawnPoints {
    pub spawn_regions: Option<TableRef>,
    /// IsoGameCharacter.Location: x, y, z
    pub spawn_points: Vec<(i32, i32, i32)>,
    pub spawn_buildings: Vec<BuildingRef>,
    /// The lines DebugType.General warns
    pub warnings: Vec<String>,
    temp_location: (i32, i32, i32),
}

/// `Type.tryCastTo(table.rawget(key), Double.class)`, as `intValue`
fn number(t: &TableRef, key: &str) -> Option<i32> {
    match rawget(t, key) {
        Object::Number(v) => Some(v as i32),
        _ => None,
    }
}

fn rawget(t: &TableRef, key: &str) -> Object {
    // a string key never fails
    KahluaTableImpl::rawget(t, &Object::str(key)).unwrap_or(Object::Nil)
}

/// The values of a table that are tables, in its iterator's order
fn tables(t: &TableRef) -> impl Iterator<Item = TableRef> {
    let entries = KahluaTableImpl::iterate_snapshot(t);
    entries.into_iter().filter_map(|(_, v)| match v {
        Object::Table(t) => Some(t),
        _ => None,
    })
}

impl SpawnPoints {
    /// initSinglePlayer after initSpawnRegions: `regions` is what the Lua's `SpawnRegionMgr.getSpawnRegions` gave (None:
    /// an empty table), `random_seed` seeds the `new Random()` of a point in the middle of the map.
    pub fn init_single_player(
        &mut self,
        regions: Option<TableRef>,
        grid: &IsoMetaGrid,
        random_seed: i64,
    ) {
        self.spawn_points.clear();
        self.spawn_buildings.clear();
        self.warnings.clear();
        self.spawn_regions = regions;
        self.parse_spawn_regions(grid, random_seed);
        self.init_spawn_buildings(grid);
    }

    /// parseSpawnRegions, parseRegion and parseProfession
    fn parse_spawn_regions(&mut self, grid: &IsoMetaGrid, random_seed: i64) {
        let Some(regions) = self.spawn_regions.clone() else {
            return;
        };
        for region in tables(&regions) {
            let Object::Table(points) = rawget(&region, "points") else {
                continue;
            };
            for point in tables(&points).flat_map(|p| tables(&p)) {
                self.parse_point(&point, grid, random_seed);
            }
        }
    }

    fn parse_point(&mut self, point: &TableRef, grid: &IsoMetaGrid, random_seed: i64) {
        let position = rawget(point, "position");
        let (x, y) = (number(point, "posX"), number(point, "posY"));
        let z = number(point, "posZ").unwrap_or(0);
        if matches!(position, Object::String(_)) {
            if position.java_to_string().to_lowercase() != "center" {
                return;
            }
            let mut random = java::Random::new(random_seed);
            let middle = |min: i32, max: i32| ((max - min) / 2 + min) * 256;
            let x = middle(grid.min_x, grid.max_x) + random.next_int_bound(32);
            let y = middle(grid.min_y, grid.max_y) + random.next_int_bound(32);
            self.temp_location = (x, y, 0);
        } else if !rawget(point, "worldX").is_nil() {
            let world = (number(point, "worldX"), number(point, "worldY"));
            let ((Some(wx), Some(wy)), Some(x), Some(y)) = (world, x, y) else {
                return;
            };
            let at = |w: i32, p: i32| w.wrapping_mul(300).wrapping_add(p);
            self.temp_location = (at(wx, x), at(wy, y), z);
        } else {
            let (Some(x), Some(y)) = (x, y) else {
                return;
            };
            self.temp_location = (x, y, z);
        }
        if !self.spawn_points.contains(&self.temp_location) {
            self.spawn_points.push(self.temp_location);
        }
    }

    fn init_spawn_buildings(&mut self, grid: &IsoMetaGrid) {
        for (x, y, z) in &self.spawn_points {
            let room = grid.get_room_at(*x, *y, *z);
            match room.and_then(|r| grid.room(r).building) {
                Some(b) => self.spawn_buildings.push(b),
                None => self.warnings.push(format!(
                    "initSpawnBuildings: no room or building at {x},{y},{z}"
                )),
            }
        }
    }

    /// isSpawnBuilding
    pub fn is_spawn_building(&self, building: BuildingRef) -> bool {
        self.spawn_buildings.contains(&building)
    }
}
