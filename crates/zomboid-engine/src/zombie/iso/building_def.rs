use super::iso_meta_grid::{BuildingRef, IsoMetaGrid, RoomRef};
use super::room_def::{nearest, RoomDef};
use super::room_id;
use crate::zombie::core::math::pz_math;

/// zombie.iso.BuildingDef: the map-file side of a building. `rooms` and `emptyoutside` are handles into
/// `IsoMetaGrid::room_defs` (the original holds RoomDef references).
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct BuildingDef {
    pub emptyoutside: Vec<RoomRef>,
    pub rooms: Vec<RoomRef>,
    /// Pairs (chunk x, chunk y) as shorts, in insertion order.
    pub overlapped_chunks: Vec<i16>,
    pub alarmed: bool,
    pub alarm_decay: i32,
    pub x: i32,
    pub y: i32,
    pub x2: i32,
    pub y2: i32,
    pub id: i64,
    pub meta_id: i64,
    pub seen: bool,
    pub has_been_visited: bool,
    pub loot_respawn_hour: i32,
    /// `keyId`. The original's constructor sets it with `Rand.Next(100000000)`; that draw is not modelled here
    /// (default -1, the field initialiser), so only a loaded value (`map_meta.bin`) is the original's.
    pub key_id: i32,
    pub user_defined: bool,
}

impl Default for BuildingDef {
    fn default() -> Self {
        BuildingDef {
            emptyoutside: Vec::new(),
            rooms: Vec::new(),
            overlapped_chunks: Vec::new(),
            alarmed: false,
            alarm_decay: 10000000,
            x: 10000000,
            y: 10000000,
            x2: -10000000,
            y2: -10000000,
            id: 0,
            meta_id: 0,
            seen: false,
            has_been_visited: false,
            loot_respawn_hour: -1,
            key_id: -1,
            user_defined: false,
        }
    }
}

impl BuildingDef {
    /// zombie.iso.BuildingDef.getClosestPoint
    pub fn get_closest_point(
        &self,
        room_list: &[RoomDef],
        x: f32,
        y: f32,
        closest: &mut (f32, f32),
    ) -> f32 {
        nearest(&self.rooms, closest, |r, c| {
            room_list[r.0 as usize].get_closest_point(x, y, c)
        })
    }

    /// zombie.iso.BuildingDef.CalculateBounds: bounding box over all rects, then the list of chunks any rect touches
    /// (with a one-square margin on the low side, integer division truncating toward zero as in Java).
    pub fn calculate_bounds(&mut self, room_list: &[RoomDef]) {
        self.x = i32::MAX;
        self.y = i32::MAX;
        self.x2 = i32::MIN;
        self.y2 = i32::MIN;
        for &r in self.rooms.iter().chain(&self.emptyoutside) {
            for rect in &room_list[r.0 as usize].rects {
                if rect.x < self.x {
                    self.x = rect.x;
                }
                if rect.y < self.y {
                    self.y = rect.y;
                }
                if rect.x.wrapping_add(rect.w) > self.x2 {
                    self.x2 = rect.x.wrapping_add(rect.w);
                }
                if rect.y.wrapping_add(rect.h) > self.y2 {
                    self.y2 = rect.y.wrapping_add(rect.h);
                }
            }
        }
        self.overlapped_chunks.clear();
        let all: Vec<RoomRef> = self
            .rooms
            .iter()
            .chain(&self.emptyoutside)
            .copied()
            .collect();
        for r in all {
            for rect in &room_list[r.0 as usize].rects {
                let min_x = rect.x.wrapping_sub(1) / 8;
                let min_y = rect.y.wrapping_sub(1) / 8;
                let max_x = rect.x.wrapping_add(rect.w) / 8;
                let max_y = rect.y.wrapping_add(rect.h) / 8;
                for wy in min_y..=max_y {
                    for wx in min_x..=max_x {
                        if !self.overlaps_chunk(wx, wy) {
                            self.overlapped_chunks.push(wx as i16);
                            self.overlapped_chunks.push(wy as i16);
                        }
                    }
                }
            }
        }
    }

    /// zombie.iso.BuildingDef.calculateMetaID: lowest level, then the same rect choice as `RoomDef.calculateMetaID`.
    pub fn calculate_meta_id(&self, room_list: &[RoomDef], cell_x: i32, cell_y: i32) -> i64 {
        let (mut min_x, mut min_y, mut min_z) = (i32::MAX, i32::MAX, i32::MAX);
        let room_defs = if self.rooms.is_empty() {
            &self.emptyoutside
        } else {
            &self.rooms
        };
        for &r in room_defs {
            let room_def = &room_list[r.0 as usize];
            if room_def.level <= min_z {
                if room_def.level < min_z {
                    min_x = i32::MAX;
                    min_y = i32::MAX;
                }
                min_z = room_def.level;
                for rect in &room_def.rects {
                    if rect.x <= min_x && rect.y < min_y {
                        min_x = rect.x;
                        min_y = rect.y;
                    }
                }
            }
        }
        min_x = min_x.wrapping_sub(cell_x.wrapping_mul(256));
        min_y = min_y.wrapping_sub(cell_y.wrapping_mul(256));
        (min_z as i64) << 32 | (min_y as i64) << 16 | min_x as i64
    }

    /// zombie.iso.BuildingDef.getMinLevel: lowest level of the proper rooms, 100 when there are none.
    pub fn get_min_level(&self, room_list: &[RoomDef]) -> i32 {
        self.rooms
            .iter()
            .map(|r| room_list[r.0 as usize].level)
            .fold(100, i32::min)
    }
    /// zombie.iso.BuildingDef.getMaxLevel: highest level of the proper rooms, -100 when there are none.
    pub fn get_max_level(&self, room_list: &[RoomDef]) -> i32 {
        self.rooms
            .iter()
            .map(|r| room_list[r.0 as usize].level)
            .fold(-100, i32::max)
    }
    /// zombie.iso.BuildingDef.isEntirelyEmptyOutside: no proper room, only "emptyoutside" ones.
    pub fn is_entirely_empty_outside(&self) -> bool {
        self.rooms.is_empty() && !self.emptyoutside.is_empty()
    }

    /// zombie.iso.BuildingDef.getRoofRoomID: the id of the building's roof "room" on a level, made from the position of
    /// the building in its meta cell (`me` is this building's handle). -1 when the cell or the building is not in the
    /// meta grid. The original caches the answer per level in `roofRoomId`; nothing it reads changes afterwards, so the
    /// answer is computed again here.
    pub fn get_roof_room_id(&self, me: BuildingRef, meta: &IsoMetaGrid, level: i32) -> i64 {
        let cell_x = self.x / 256;
        let cell_y = self.y / 256;
        let Some(meta_cell) = meta.get_cell_data(cell_x, cell_y) else {
            return -1;
        };
        let Some(building_index) = meta_cell.buildings.iter().position(|b| *b == me) else {
            return -1;
        };
        let room_index = (meta_cell.rooms.len() as i32)
            .wrapping_add((building_index as i32).wrapping_mul(64))
            .wrapping_add(32)
            .wrapping_add(level);
        room_id::make_id(cell_x, cell_y, room_index)
    }

    /// zombie.iso.BuildingDef.getW
    pub fn get_w(&self) -> i32 {
        self.x2 - self.x
    }
    /// zombie.iso.BuildingDef.getH
    pub fn get_h(&self) -> i32 {
        self.y2 - self.y
    }
    /// zombie.iso.BuildingDef.isAdjacent (BuildingDef): two rooms on the same level whose rects touch or overlap.
    pub fn is_adjacent(&self, other: &BuildingDef, room_list: &[RoomDef]) -> bool {
        self.rooms.iter().any(|a| {
            let a = &room_list[a.0 as usize];
            other.rooms.iter().any(|b| {
                let b = &room_list[b.0 as usize];
                a.level == b.level && a.is_adjacent(b)
            })
        })
    }

    /// zombie.iso.BuildingDef.overlapsChunk
    pub fn overlaps_chunk(&self, wx: i32, wy: i32) -> bool {
        self.overlapped_chunks
            .as_chunks::<2>()
            .0
            .iter()
            .any(|c| wx == c[0] as i32 && wy == c[1] as i32)
    }

    /// Chunk range of the bounding box, as `CalculateBounds` computes it before listing overlapped chunks.
    pub fn bounds_chunks(&self) -> (i32, i32, i32, i32) {
        (
            pz_math::fastfloor(self.x as f32 / 8.0),
            pz_math::fastfloor(self.y as f32 / 8.0),
            pz_math::fastfloor(self.x2 as f32 / 8.0),
            pz_math::fastfloor(self.y2 as f32 / 8.0),
        )
    }
}
