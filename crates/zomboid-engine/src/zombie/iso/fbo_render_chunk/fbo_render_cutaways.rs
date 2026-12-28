//! zombie.iso.fboRenderChunk.FBORenderCutaways: the wall cutaway of the FBO chunk renderer, and the cutaway part of
//! zombie.iso.IsoCell (`SetCutawayRoomsForPlayer`, `GetBuildingsInFrontOfCharacter`, `GetSquaresAroundPlayerSquare`) and of
//! zombie.iso.IsoGridOcclusionData that it feeds on.
//!
//! What changed from the Java, and only that (the algorithms, their order, their int/float widths and their quirks are the
//! original's):
//! - references between objects are handles: a chunk is its index in `ChunkStatics::chunks`, a square is its
//!   `(x, y, z)`, a building is its `BuildingRef` (`BuildingDef`) or an index into `IsoMetaGrid::iso_buildings`
//!   (`IsoBuilding`); `square.associatedBuilding` is `IsoMetaGrid::get_associated_building_at` of the square's tile (that
//!   is what `IsoChunk.setSquare` stores);
//! - the singletons the original reads are explicit: `System.currentTimeMillis()` is `Env::current_time_millis`,
//!   `IsoCamera.frameState` is `Env::frame`, `IsoPlayer.players` is `Env::players`, `Core.tileScale` is
//!   `Env::tile_scale`, `PerformanceSettings.fboRenderChunk` is `Env::fbo_render_chunk`;
//! - PLACEHOLDER: the square visibility (`isCouldSee`, `isCanSee`, `getCanSee`) comes from the native lighting
//!   (LightingJNI), which is not ported: it is the caller's `Visibility`;
//! - `IsoGridOcclusionData` is computed on each call instead of cached per square until `IsoGridOcclusionData.SquareChanged`
//!   (the cache only saves time while no square changes). Its `THashSet<IsoBuilding>` iterates in identity-hash order in the
//!   original; here the buildings come out in the order they were found, which is the same list when at most one
//!   building is involved;
//! - what only draws (`LineDrawer` debug rects, `ChunkLevelData.debugRender`) and the pools of reusable objects are left out;
//! - the per-chunk data the original hangs on `IsoChunk` (`getCutawayData`, `getRenderLevels`) lives in
//!   `FboRenderCutaways::chunks`, by chunk handle.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::fbo_render_levels::{x_to_screen, y_to_screen, FboRenderLevels};
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::core::properties::fascia_edge::FasciaEdge;
use crate::zombie::core::properties::iso_property_type as pt;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::iso_cell::IsoCell;
use crate::zombie::iso::iso_chunk_map::ChunkStatics;
use crate::zombie::iso::iso_directions::{IsoDirections, VALUES as DIRECTIONS};
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::iso_meta_grid::{BuildingRef, IsoMetaGrid};
use crate::zombie::iso::iso_object::ObjectKind;
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;

/// A square: its world position (the original passes the `IsoGridSquare`).
pub type Sq = (i32, i32, i32);

/// IsoCell.maxHeight
pub const MAX_HEIGHT: i32 = 32;
/// FBORenderCutaways.CLDSF_NONE
pub const CLDSF_NONE: u8 = 0;
/// FBORenderCutaways.CLDSF_SHOULD_RENDER
pub const CLDSF_SHOULD_RENDER: u8 = 1;

/// zombie.iso.fboRenderChunk.FBORenderCutaways.PlayerInRange
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerInRange {
    Unset,
    True,
    False,
}

impl PlayerInRange {
    /// The first letter of the constant's name (`Enum.toString().charAt(0)`).
    pub fn initial(self) -> char {
        match self {
            PlayerInRange::Unset => 'U',
            PlayerInRange::True => 'T',
            PlayerInRange::False => 'F',
        }
    }
}

/// The square visibility the original reads from the native lighting (`IsoGridSquare.lighting[playerIndex]`:
/// `bCouldSee`, `bCanSee`). PLACEHOLDER: LightingJNI is not ported, the caller says what is visible.
pub trait Visibility {
    /// zombie.iso.IsoGridSquare.isCouldSee
    fn is_could_see(&self, player_index: usize, x: i32, y: i32, z: i32) -> bool;
    /// zombie.iso.IsoGridSquare.isCanSee / getCanSee
    fn is_can_see(&self, player_index: usize, x: i32, y: i32, z: i32) -> bool;
}

/// Nothing is visible: what the headless server (no lighting thread) has.
#[derive(Clone, Copy, Debug, Default)]
pub struct NothingVisible;

impl Visibility for NothingVisible {
    fn is_could_see(&self, _: usize, _: i32, _: i32, _: i32) -> bool {
        false
    }
    fn is_can_see(&self, _: usize, _: i32, _: i32, _: i32) -> bool {
        false
    }
}

/// zombie.iso.IsoCamera.FrameState: what `FrameState.set` leaves for the cutaway code.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameState {
    pub player_index: usize,
    pub cam_character_x: f32,
    pub cam_character_y: f32,
    pub cam_character_z: f32,
    pub cam_character_square: Option<Sq>,
    pub off_x: f32,
    pub off_y: f32,
    pub offscreen_width: i32,
    pub offscreen_height: i32,
    pub zoom: f32,
    /// zombie.input.Mouse.getX / getY (the aiming point of interest)
    pub mouse_x: i32,
    pub mouse_y: i32,
    /// zombie.iso.IsoCamera.getOffX / getOffY of the player's camera (`IsoUtils.XToIso`)
    pub camera_off_x: f32,
    pub camera_off_y: f32,
}

/// What the cutaway code reads of `IsoPlayer.players[n]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerState {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// getForwardDirection
    pub forward_x: f32,
    pub forward_y: f32,
    /// isAiming
    pub aiming: bool,
    /// getJoypadBind (-1: the mouse)
    pub joypad_bind: i32,
    /// IsoMovingObject.current (getCurrentSquare; `getSquare` is `current` too: `square` of an IsoPlayer is never set)
    pub current: Option<Sq>,
    /// IsoPlayer.dirtyRecalcGridStack
    pub dirty_recalc_grid_stack: bool,
}

/// Everything the cutaway code reads or writes outside of its own state: the chunks and their squares, the meta grid, the
/// sprites, the camera, the players and the clock.
pub struct Env<'a> {
    /// IsoChunkMap's chunk pool (a chunk reference is an index into `chunks`)
    pub st: &'a mut ChunkStatics,
    /// IsoWorld.currentCell
    pub cell: &'a mut IsoCell,
    pub meta: &'a IsoMetaGrid,
    pub sm: &'a IsoSpriteManager,
    pub alias: &'a TilePropertyAliasMap,
    pub frame: FrameState,
    pub players: [Option<PlayerState>; 4],
    pub vis: &'a dyn Visibility,
    /// System.currentTimeMillis()
    pub current_time_millis: i64,
    /// PerformanceSettings.fboRenderChunk
    pub fbo_render_chunk: bool,
    /// Core.tileScale
    pub tile_scale: i32,
}

/// java.awt.Rectangle.contains(int, int) of the rectangle `(x, y, w, h)`
fn rect_contains(x: i32, y: i32, w: i32, h: i32, px: i32, py: i32) -> bool {
    if (w | h) < 0 {
        return false;
    }
    if px < x || py < y {
        return false;
    }
    let w = w.wrapping_add(x);
    let h = h.wrapping_add(y);
    (w < x || w > px) && (h < y || h > py)
}

impl Env<'_> {
    /// zombie.iso.IsoChunkMap.getGridSquare (world position) of a player's chunk map: where the square is, as the pool
    /// index of its chunk and its index in the chunk, `None` outside the map or in a chunk that is not loaded.
    fn map_locate(&self, player_index: usize, x: i32, y: i32, z: i32) -> Option<(usize, usize)> {
        let map = &self.cell.chunk_map[player_index];
        let w = self.st.chunk_grid_width;
        let cmx = x - (map.world_x - w / 2) * 8;
        let cmy = y - (map.world_y - w / 2) * 8;
        let stride = self.st.chunk_width_in_tiles;
        if cmx < 0 || cmx >= stride || cmy < 0 || cmy >= stride || !(-32..=31).contains(&z) {
            return None;
        }
        let c = map.get_chunk(self.st, cmx / 8, cmy / 8).ok().flatten()?;
        if !self.st.chunks[c].loaded {
            return None;
        }
        Some((c, ((cmx % 8) + (cmy % 8) * 8) as usize))
    }

    /// zombie.iso.IsoChunkMap.getGridSquare of player `player_index`'s map
    pub fn map_sq(&self, player_index: usize, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        let (c, i) = self.map_locate(player_index, x, y, z)?;
        self.st.chunks[c].get_grid_square(i as i32 % 8, i as i32 / 8, z)
    }

    /// zombie.iso.IsoCell.getGridSquare(int, int, int) (client, `GameServer.server` false): the first chunk map that is
    /// not ignored and holds the square.
    pub fn sq(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        for n in 0..4 {
            if self.cell.chunk_map[n].ignore {
                continue;
            }
            if let Some(s) = self.map_sq(n, x, y, z) {
                return Some(s);
            }
        }
        None
    }

    fn sq_at(&self, p: Sq) -> Option<&IsoGridSquare> {
        self.sq(p.0, p.1, p.2)
    }

    fn sq_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut IsoGridSquare> {
        for n in 0..4 {
            if self.cell.chunk_map[n].ignore {
                continue;
            }
            if let Some((c, i)) = self.map_locate(n, x, y, z) {
                return self.st.chunks[c].get_grid_square_mut(i as i32 % 8, i as i32 / 8, z);
            }
        }
        None
    }

    /// zombie.iso.IsoGridSquare.chunk of the square at a tile of player `player_index`'s map.
    pub fn chunk_for_tile(&self, player_index: usize, x: i32, y: i32) -> Option<usize> {
        let map = &self.cell.chunk_map[player_index];
        let w = self.st.chunk_grid_width;
        let cmx = x - (map.world_x - w / 2) * 8;
        let cmy = y - (map.world_y - w / 2) * 8;
        if cmx < 0 || cmy < 0 {
            return None;
        }
        map.get_chunk(self.st, cmx / 8, cmy / 8).ok().flatten()
    }

    /// zombie.iso.IsoChunkMap.getChunk(wx - getWorldXMin(), wy - getWorldYMin()): the chunk at a world chunk position.
    pub fn chunk_at(&self, player_index: usize, wx: i32, wy: i32) -> Option<usize> {
        let map = &self.cell.chunk_map[player_index];
        let w = self.st.chunk_grid_width;
        map.get_chunk(
            self.st,
            wx - (map.world_x - w / 2),
            wy - (map.world_y - w / 2),
        )
        .ok()
        .flatten()
    }

    /// zombie.iso.IsoChunk.getGridSquare(x, y, z) with the chunk-local x and y
    fn chunk_sq(&self, chunk: usize, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.st.chunks[chunk].get_grid_square(x, y, z)
    }

    /// zombie.iso.IsoGridSquare.getRoom: an index into `IsoMetaGrid::iso_rooms`
    fn room_of(s: &IsoGridSquare) -> Option<usize> {
        if s.room_id == -1 {
            None
        } else {
            s.room
        }
    }

    /// zombie.iso.IsoGridSquare.getBuilding: an index into `IsoMetaGrid::iso_buildings`
    pub fn building_of(&self, s: &IsoGridSquare) -> Option<usize> {
        let b = self.meta.iso_rooms.get(Self::room_of(s)?)?.building;
        (b != usize::MAX).then_some(b)
    }

    /// zombie.iso.IsoGridSquare.getBuildingDef
    pub fn building_def_of(&self, s: &IsoGridSquare) -> Option<BuildingRef> {
        Some(self.meta.iso_buildings[self.building_of(s)?].def)
    }

    /// zombie.iso.areas.IsoBuilding.isEntirelyEmptyOutside
    fn building_entirely_empty_outside(&self, b: usize) -> bool {
        self.meta
            .building(self.meta.iso_buildings[b].def)
            .is_entirely_empty_outside()
    }

    /// zombie.iso.IsoGridSquare.getWallExcludingObject (is there one)
    fn has_wall_excluding(&self, s: &IsoGridSquare, north: bool, exclude: Option<usize>) -> bool {
        s.objects.iter().enumerate().any(|(i, o)| {
            let Some(sprite) = o.sprite.filter(|_| Some(i) != exclude) else {
                return false;
            };
            let sprite = self.sm.sprite(sprite);
            !o.is_wall_se(self.sm)
                && if north {
                    sprite.cut_n || sprite.properties.has(F::WallN)
                } else {
                    sprite.cut_w || sprite.properties.has(F::WallW)
                }
        })
    }

    /// zombie.iso.IsoObject.isFascia
    pub fn is_fascia(&self, square: Sq, object: usize) -> bool {
        let Some(sq) = self.sq_at(square) else {
            return false;
        };
        let Some(sprite) = sq.objects.get(object).and_then(|o| o.sprite) else {
            return false;
        };
        let (x, y, z) = square;
        let me = Some(object);
        match self.sm.sprite(sprite).fascia_edge {
            None => false,
            Some(FasciaEdge::North) => !self.has_wall_excluding(sq, true, me),
            Some(FasciaEdge::West) => !self.has_wall_excluding(sq, false, me),
            Some(FasciaEdge::South) => self
                .sq(x, y + 1, z)
                .is_some_and(|s| !self.has_wall_excluding(s, true, None)),
            Some(FasciaEdge::East) => self
                .sq(x + 1, y, z)
                .is_some_and(|s| !self.has_wall_excluding(s, false, None)),
            Some(_) => true,
        }
    }

    /// zombie.iso.IsoObject.getFasciaAttachedSquare
    fn fascia_attached_square(&self, square: Sq, object: usize) -> Option<Sq> {
        let sprite = self.sq_at(square)?.objects.get(object)?.sprite?;
        let sprite = self.sm.sprite(sprite);
        let reversible = sprite.properties.get(self.alias, "FasciaEdgeReversible") == Some("true");
        let (dx, dy, reversible) = match sprite.fascia_edge? {
            FasciaEdge::North => (0, -1, reversible),
            FasciaEdge::South => (0, 1, false),
            FasciaEdge::East => (1, 0, false),
            FasciaEdge::West => (-1, 0, reversible),
            FasciaEdge::NorthEastCorner => (1, -1, false),
            FasciaEdge::SouthEastCorner => (1, 1, false),
            FasciaEdge::SouthWestCorner => (-1, 1, false),
            FasciaEdge::NorthWestCorner => (-1, -1, false),
            FasciaEdge::NorthAndWest
            | FasciaEdge::NorthAndEast
            | FasciaEdge::SouthAndEast
            | FasciaEdge::SouthAndWest => (0, 0, false),
        };
        let at = |dx, dy| {
            self.sq(square.0 + dx, square.1 + dy, square.2 + 1)
                .map(|s| (s.x, s.y, s.z))
        };
        at(dx, dy).or_else(|| if reversible { at(0, 0) } else { None })
    }

    /// zombie.iso.IsoGridSquare.associatedBuilding (what `IsoChunk.setSquare` stored)
    pub fn associated_building(&self, s: &IsoGridSquare) -> Option<BuildingRef> {
        self.meta.get_associated_building_at(s.x, s.y)
    }

    /// zombie.iso.IsoGridSquare.getPlayerBuiltFloor (is there one)
    fn has_player_built_floor(&self, s: &IsoGridSquare) -> bool {
        self.building_of(s).is_none()
            && s.roof_hide_building
                .is_none_or(|b| self.building_entirely_empty_outside(b))
            && s.get_floor(self.sm).is_some()
    }

    /// zombie.iso.IsoGridSquare.HasStairsBelow
    fn has_stairs_below(&self, s: &IsoGridSquare) -> bool {
        self.sq(s.x, s.y, s.z - 1)
            .is_some_and(IsoGridSquare::has_stairs)
    }

    /// zombie.iso.IsoGridSquare.hasFloorAtTopOfStairs
    fn has_floor_at_top_of_stairs(&self, s: &IsoGridSquare) -> bool {
        if s.get_floor(self.sm).is_none() {
            return false;
        }
        if let Some(south) = self.sq(s.x, s.y + 1, s.z) {
            if self.has_stairs_below(south) {
                return true;
            }
        }
        self.sq(s.x + 1, s.y, s.z)
            .is_some_and(|e| self.has_stairs_below(e))
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.isRoofRoomSquare
    pub fn is_roof_room_square(&self, s: Option<&IsoGridSquare>) -> bool {
        let Some(s) = s else { return false };
        s.z != 0
            && s.room_id == -1
            && self.associated_building(s).is_some()
            && s.treat_as_solid_floor(self.alias)
    }

    /// The room id of a square, a roof room's id when it has no room and is a roof room square (the lines
    /// `roomID = square.getRoomID(); if (roomID == -1L && isRoofRoomSquare(square)) roomID = ...getRoofRoomID(z)`).
    fn room_id_or_roof(&self, s: &IsoGridSquare, level: i32) -> i64 {
        let mut room_id = s.room_id;
        if room_id == -1 && self.is_roof_room_square(Some(s)) {
            if let Some(b) = self.associated_building(s) {
                room_id = self.meta.building(b).get_roof_room_id(b, self.meta, level);
            }
        }
        room_id
    }

    /// zombie.iso.IsoChunk.IsOnScreen: is the chunk (all its levels) inside the camera's view?
    pub fn chunk_is_on_screen(&self, chunk: usize, _half_tile_border: bool) -> bool {
        let ts = self.tile_scale;
        let c = &self.st.chunks[chunk];
        let (wx, wy) = ((c.wx * 8) as f32, (c.wy * 8) as f32);
        let (min_level, max_level) = (c.get_min_level(), c.get_max_level());
        let xs = |x: f32, y: f32| x_to_screen(x, y, ts);
        let ys = |x: f32, y: f32, z: i32| y_to_screen(x, y, z as f32, 0, ts);
        let mut x1 = xs(wx, wy);
        let mut y1 = ys(wx, wy, min_level);
        let mut x2 = xs(wx + 8.0, wy);
        let mut y2 = ys(wx + 8.0, wy, min_level);
        let mut x3 = xs(wx + 8.0, wy + 8.0);
        let mut y3 = ys(wx + 8.0, wy + 8.0, min_level);
        let mut x4 = xs(wx, wy + 8.0);
        let mut y4 = ys(wx, wy + 8.0, min_level);
        let mut min_x = x1.min(x2).min(x3).min(x4);
        let mut max_x = x1.max(x2).max(x3).max(x4);
        let mut min_y = y1.min(y2).min(y3).min(y4);
        let mut max_y = y1.max(y2).max(y3).max(y4);
        x1 = xs(wx, wy);
        y1 = ys(wx, wy, max_level + 1);
        x2 = xs(wx + 8.0, wy);
        y2 = ys(wx + 8.0, wy, max_level + 1);
        x3 = xs(wx + 8.0, wy + 8.0);
        y3 = ys(wx + 8.0, wy + 8.0, max_level + 1);
        x4 = xs(wx, wy + 8.0);
        y4 = ys(wx, wy + 8.0, max_level + 1);
        min_x = min_x.min(x1).min(x2).min(x3).min(x4);
        max_x = max_x.max(x1).max(x2).max(x3).max(x4);
        min_y = min_y.min(y1).min(y2).min(y3).min(y4);
        max_y = max_y.max(y1).max(y2).max(y3).max(y4);
        min_y -= FboRenderLevels::extra_height_for_jumbo_trees(min_level, max_level, ts) as f32;
        if min_level == 0 {
            let mut v = ys(wx, wy, min_level);
            v += (32 * ts) as f32;
            v -= (32 * ts * 16) as f32;
            min_y = min_y.min(v);
        }
        let off_x = self.frame.off_x;
        let off_y = self.frame.off_y;
        min_x -= off_x;
        min_y -= off_y;
        max_x -= off_x;
        max_y -= off_y;
        max_x > 0.0
            && max_y > 0.0
            && min_x < self.frame.offscreen_width as f32
            && min_y < self.frame.offscreen_height as f32
    }

    /// zombie.iso.IsoCell.GetSquaresAroundPlayerSquare
    pub fn get_squares_around_player_square(
        &self,
        player: &PlayerState,
        square: Sq,
        left: &mut Vec<Sq>,
        right: &mut Vec<Sq>,
    ) {
        let f_min_x = player.x - 4.0;
        let f_min_y = player.y - 4.0;
        let start_x = fastfloor(f_min_x);
        let start_y = fastfloor(f_min_y);
        let z = square.2;
        for y in start_y..start_y + 10 {
            for x in start_x..start_x + 10 {
                if (x >= fastfloor(player.x) || y >= fastfloor(player.y))
                    && (x != fastfloor(player.x) || y != fastfloor(player.y))
                {
                    let delta_x = x as f32 - player.x;
                    let delta_y = y as f32 - player.y;
                    if f64::from(delta_y) < f64::from(delta_x) + 4.5
                        && f64::from(delta_y) > f64::from(delta_x) - 4.5
                        && self.sq(x, y, z).is_some()
                    {
                        if delta_y >= delta_x {
                            left.push((x, y, z));
                        }
                        if delta_y <= delta_x {
                            right.push((x, y, z));
                        }
                    }
                }
            }
        }
    }

    /// zombie.iso.IsoGridOcclusionData.GetBuildingFloorsProjectedOnSquare: the buildings whose floors lie on the line of
    /// squares that the three-squares-per-level projection runs through; true when orphan structures (floors outside
    /// any building) do.
    fn get_building_floors_projected_on_square(
        &self,
        out: &mut Vec<usize>,
        in_x: i32,
        in_y: i32,
        in_z: i32,
    ) -> bool {
        let mut occluded_by_orphan = false;
        let (mut x, mut y) = (in_x, in_y);
        let mut z = in_z;
        while z < MAX_HEIGHT {
            if let Some(test) = self.sq(x, y, z) {
                let mut building = self.building_of(test);
                if building.is_none() {
                    building = test.roof_hide_building;
                    if test.z > 0
                        && building.is_some_and(|b| self.building_entirely_empty_outside(b))
                    {
                        building = None;
                        occluded_by_orphan = true;
                    }
                }
                if let Some(b) = building {
                    if !out.contains(&b) {
                        out.push(b);
                    }
                }
                let mut drop_z = z - 1;
                while drop_z >= 0 && building.is_none() {
                    if let Some(drop) = self.sq(x, y, drop_z) {
                        building = self.building_of(drop).or(drop.roof_hide_building);
                        if let Some(b) = building {
                            if !out.contains(&b) {
                                out.push(b);
                            }
                        }
                    }
                    drop_z -= 1;
                }
                if building.is_none()
                    && !occluded_by_orphan
                    && test.z != 0
                    && self.has_player_built_floor(test)
                {
                    occluded_by_orphan = true;
                }
            }
            z += 1;
            x += 3;
            y += 3;
        }
        occluded_by_orphan
    }

    /// zombie.iso.IsoGridOcclusionData.LazyInitializeSoftOccluders for the square at `(x, y, z)`: whether the left and
    /// the right side are occluded by orphan structures, and the buildings that can occlude the left side, the right
    /// side and both.
    fn occlusion_data(&self, x: i32, y: i32, z: i32) -> Occlusion {
        let mut all = Vec::new();
        let mut left = Vec::new();
        let mut right = Vec::new();
        let mut occ = false;
        occ |= self.get_building_floors_projected_on_square(&mut all, x, y, z);
        occ |= self.get_building_floors_projected_on_square(&mut all, x + 1, y + 1, z);
        occ |= self.get_building_floors_projected_on_square(&mut all, x + 2, y + 2, z);
        occ |= self.get_building_floors_projected_on_square(&mut all, x + 3, y + 3, z);
        let mut left_occ = false;
        let mut right_occ = false;
        left_occ |= self.get_building_floors_projected_on_square(&mut left, x, y + 1, z);
        left_occ |= self.get_building_floors_projected_on_square(&mut left, x + 1, y + 2, z);
        left_occ |= self.get_building_floors_projected_on_square(&mut left, x + 2, y + 3, z);
        right_occ |= self.get_building_floors_projected_on_square(&mut right, x + 1, y, z);
        right_occ |= self.get_building_floors_projected_on_square(&mut right, x + 2, y + 1, z);
        right_occ |= self.get_building_floors_projected_on_square(&mut right, x + 3, y + 2, z);
        left_occ |= occ;
        for b in &all {
            if !left.contains(b) {
                left.push(*b);
            }
        }
        right_occ |= occ;
        for b in &all {
            if !right.contains(b) {
                right.push(*b);
            }
        }
        let mut all2 = left.clone();
        for b in &right {
            if !all2.contains(b) {
                all2.push(*b);
            }
        }
        Occlusion {
            left_occluded_by_orphan_structures: left_occ,
            right_occluded_by_orphan_structures: right_occ,
            left,
            right,
            all: all2,
        }
    }

    /// zombie.iso.IsoCell.GetBuildingsInFrontOfCharacter: the buildings that can hide `square` (looked at from the left
    /// or from the right of it), in `buildings` (the `IsoBuilding`s, as indices into `iso_buildings`); sets
    /// `occludedByOrphanStructureFlag` of the cell.
    pub fn get_buildings_in_front_of_character(
        &mut self,
        buildings: &mut Vec<usize>,
        square: Option<Sq>,
        b_right_of_square: bool,
    ) {
        buildings.clear();
        self.cell.occluded_by_orphan_structure_flag = false;
        if let Some((x, y, z)) = square {
            self.get_buildings_in_front_of_character_square(x, y, z, b_right_of_square, buildings);
            if z < MAX_HEIGHT {
                self.get_buildings_in_front_of_character_square(
                    x - 1 + 3,
                    y - 1 + 3,
                    z + 1,
                    b_right_of_square,
                    buildings,
                );
                self.get_buildings_in_front_of_character_square(
                    x - 2 + 3,
                    y - 2 + 3,
                    z + 1,
                    b_right_of_square,
                    buildings,
                );
                if b_right_of_square {
                    self.get_buildings_in_front_of_character_square(
                        x + 3,
                        y - 1 + 3,
                        z + 1,
                        !b_right_of_square,
                        buildings,
                    );
                    self.get_buildings_in_front_of_character_square(
                        x - 1 + 3,
                        y - 2 + 3,
                        z + 1,
                        !b_right_of_square,
                        buildings,
                    );
                } else {
                    self.get_buildings_in_front_of_character_square(
                        x - 1 + 3,
                        y + 3,
                        z + 1,
                        !b_right_of_square,
                        buildings,
                    );
                    self.get_buildings_in_front_of_character_square(
                        x - 2 + 3,
                        y - 1 + 3,
                        z + 1,
                        !b_right_of_square,
                        buildings,
                    );
                }
            }
        }
    }

    /// zombie.iso.IsoCell.GetBuildingsInFrontOfCharacterSquare
    fn get_buildings_in_front_of_character_square(
        &mut self,
        in_x: i32,
        in_y: i32,
        in_z: i32,
        b_right_of_square: bool,
        out: &mut Vec<usize>,
    ) {
        if self.sq(in_x, in_y, in_z).is_none() {
            if in_z < MAX_HEIGHT {
                self.get_buildings_in_front_of_character_square(
                    in_x + 3,
                    in_y + 3,
                    in_z + 1,
                    b_right_of_square,
                    out,
                );
            }
        } else {
            let occlusion = self.occlusion_data(in_x, in_y, in_z);
            let (orphan, occluders) = if b_right_of_square {
                (
                    occlusion.right_occluded_by_orphan_structures,
                    &occlusion.right,
                )
            } else {
                (
                    occlusion.left_occluded_by_orphan_structures,
                    &occlusion.left,
                )
            };
            self.cell.occluded_by_orphan_structure_flag |= orphan;
            for b in occluders {
                // IsoCell.AddUniqueToBuildingList
                if !out.contains(b) {
                    out.push(*b);
                }
            }
        }
    }

    /// zombie.iso.IsoCell.SetCutawayRoomsForPlayer: the rooms the player can see into (the cutaway rooms), in
    /// `tempPlayerCutawayRoomIds`; true when they changed or a forced update was asked for.
    pub fn set_cutaway_rooms_for_player(&mut self) -> bool {
        let pi = self.frame.player_index;
        let player = self.players[pi].unwrap_or_default();
        // the previous list and the current one swap, the new current one is emptied
        let c = &mut *self.cell;
        std::mem::swap(
            &mut c.temp_prev_player_cutaway_room_ids[pi],
            &mut c.temp_player_cutaway_room_ids[pi],
        );
        c.temp_player_cutaway_room_ids[pi].clear();
        let Some(player_square) = player.current else {
            return false;
        };
        let Some(ps) = self.sq_at(player_square) else {
            return false;
        };
        let player_room_id = self.room_id_or_roof(ps, ps.z);
        let player_z = ps.z;
        let mut b_force_cutaway_update = false;
        let mut added: Vec<i64> = Vec::new();
        if player_room_id == -1 {
            if self.cell.player_window_peeking_room_id[pi] != -1 {
                added.push(self.cell.player_window_peeking_room_id[pi]);
            } else {
                b_force_cutaway_update = self.cell.player_cutaways_dirty[pi];
            }
        } else {
            let min_x = (player.x - 1.5) as i32;
            let min_y = (player.y - 1.5) as i32;
            let max_x = (player.x + 1.5) as i32;
            let max_y = (player.y + 1.5) as i32;
            for x in min_x..=max_x {
                for y in min_y..=max_y {
                    let Some(sqr) = self.sq(x, y, player_z) else {
                        continue;
                    };
                    let room_id = self.room_id_or_roof(sqr, sqr.z);
                    let is_player_square = (sqr.x, sqr.y, sqr.z) == player_square;
                    if (self.vis.is_can_see(pi, sqr.x, sqr.y, sqr.z) || is_player_square)
                        && room_id != -1
                        && !added.contains(&room_id)
                    {
                        let vx = sqr.x as f32 + 0.5 - player.x;
                        let vy = sqr.y as f32 + 0.5 - player.y;
                        if is_player_square || player.forward_x * vx + player.forward_y * vy > 0.0 {
                            added.push(room_id);
                        }
                    }
                }
            }
            added.sort_unstable();
        }
        self.cell.temp_player_cutaway_room_ids[pi] = added;
        b_force_cutaway_update
            || self.cell.temp_player_cutaway_room_ids[pi]
                != self.cell.temp_prev_player_cutaway_room_ids[pi]
    }
}

/// What `IsoGridOcclusionData` holds for one square after `LazyInitializeSoftOccluders`.
struct Occlusion {
    left_occluded_by_orphan_structures: bool,
    right_occluded_by_orphan_structures: bool,
    left: Vec<usize>,
    right: Vec<usize>,
    #[allow(dead_code)]
    all: Vec<usize>,
}

/// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall: a run of squares with a north (horizontal: `y1 == y2`) or a
/// west wall, in world tile coordinates, `x1..x2` or `y1..y2`.
#[derive(Clone, Debug, PartialEq)]
pub struct CutawayWall {
    /// the chunk and level whose `ChunkLevelData` owns the wall
    pub chunk: usize,
    pub level: i32,
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
    pub player_in_range: [PlayerInRange; 4],
    pub occluded_room_ids: Vec<i64>,
    pub occluded_squares_mask_for_seen_rooms: [i32; 4],
}

const NORTH_WALL_DXY: [i32; 12] = [-1, -1, -2, -2, -3, -3, 0, -1, -1, -2, -2, -3];
const WEST_WALL_DXY: [i32; 12] = [-1, -1, -2, -2, -3, -3, -1, 0, -2, -1, -3, -2];

impl CutawayWall {
    fn new(chunk: usize, level: i32, x1: i32, y1: i32) -> Self {
        CutawayWall {
            chunk,
            level,
            x1,
            y1,
            x2: 0,
            y2: 0,
            player_in_range: [PlayerInRange::Unset; 4],
            occluded_room_ids: Vec::new(),
            occluded_squares_mask_for_seen_rooms: [0; 4],
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall.isHorizontal
    pub fn is_horizontal(&self) -> bool {
        self.y1 == self.y2
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall.isPlayerInRange
    pub fn is_player_in_range(&self, player_index: usize, in_range: PlayerInRange) -> bool {
        self.player_in_range[player_index] == in_range
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall.calculateOccludedRooms
    fn calculate_occluded_rooms(&mut self, env: &Env) {
        let table: &[i32; 12] = if self.is_horizontal() {
            &NORTH_WALL_DXY
        } else {
            &WEST_WALL_DXY
        };
        let range = if self.is_horizontal() {
            self.x1..self.x2
        } else {
            self.y1..self.y2
        };
        for v in range {
            for i in (0..table.len() - 1).step_by(2) {
                let (x, y) = if self.is_horizontal() {
                    (v + table[i], self.y1 + table[i + 1])
                } else {
                    (self.x1 + table[i], v + table[i + 1])
                };
                if let Some(square) = env.sq(x, y, self.level) {
                    let room_id = env.room_id_or_roof(square, square.z);
                    if room_id != -1 && !self.occluded_room_ids.contains(&room_id) {
                        self.occluded_room_ids.push(room_id);
                    }
                }
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall.shouldCutawayFence
    fn should_cutaway_fence(&self, env: &Env, pois: &[PointOfInterest]) -> bool {
        let mut max = 1;
        if env.frame.player_index == 0 && env.players[0].is_some_and(|p| p.aiming) {
            max = 2;
        }
        max = max.min(pois.len());
        for (i, poi) in pois.iter().enumerate() {
            if i >= max {
                if self.should_cutaway_fence_at(env, poi.get_square(env), 3) {
                    return true;
                }
            } else if self.should_cutaway_fence_at(env, poi.get_square(env), 6) {
                return true;
            }
        }
        false
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall.shouldCutawayFence (IsoGridSquare, int)
    fn should_cutaway_fence_at(&self, env: &Env, square: Option<Sq>, range: i32) -> bool {
        let Some((x, y, z)) = square else {
            return false;
        };
        if !env.vis.is_can_see(env.frame.player_index, x, y, z) {
            return false;
        }
        if self.is_horizontal() {
            y < self.y1 && y >= self.y1 - range
        } else {
            x < self.x1 && x >= self.x1 - range
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall.shouldCutawayBuilding
    fn should_cutaway_building(&self, env: &Env, player_index: usize) -> bool {
        env.cell.temp_player_cutaway_room_ids[player_index]
            .iter()
            .any(|r| self.occluded_room_ids.contains(r))
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall.calculateOccludedSquaresMask
    fn calculate_occluded_squares_mask(&self, env: &Env, player_index: usize, room_id: i64) -> i32 {
        if !self.occluded_room_ids.contains(&room_id) {
            return 0;
        }
        let player_z = fastfloor(env.frame.cam_character_z);
        let mut mask = 0i32;
        let horizontal = self.is_horizontal();
        let table: &[i32; 12] = if horizontal {
            &NORTH_WALL_DXY
        } else {
            &WEST_WALL_DXY
        };
        let range = if horizontal {
            self.x1..self.x2
        } else {
            self.y1..self.y2
        };
        for v in range {
            for j in (0..table.len() - 1).step_by(2) {
                let (x, y) = if horizontal {
                    (v + table[j], self.y1 + table[j + 1])
                } else {
                    (self.x1 + table[j], v + table[j + 1])
                };
                if let Some(square) = env.map_sq(player_index, x, y, player_z) {
                    if !square.objects.is_empty()
                        && env
                            .vis
                            .is_could_see(player_index, square.x, square.y, square.z)
                    {
                        let square_room_id = env.room_id_or_roof(square, player_z);
                        if square_room_id == room_id {
                            let bit = if horizontal { v - self.x1 } else { v - self.y1 };
                            mask |= 1i32.wrapping_shl(bit as u32);
                            break;
                        }
                    }
                }
            }
        }
        mask
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall.calculateOccludedSquaresMaskForSeenRooms
    fn calculate_occluded_squares_mask_for_seen_rooms(
        &self,
        env: &Env,
        player_index: usize,
    ) -> i32 {
        let mut mask = 0;
        for &room_id in &env.cell.temp_player_cutaway_room_ids[player_index] {
            mask |= self.calculate_occluded_squares_mask(env, player_index, room_id);
        }
        mask
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall.setPlayerCutawayFlag
    fn set_player_cutaway_flag(&self, env: &mut Env, player_index: usize, cutaway: bool) {
        let horizontal = self.is_horizontal();
        let range = if horizontal {
            self.x1..self.x2
        } else {
            self.y1..self.y2
        };
        for v in range {
            let (x, y) = if horizontal {
                (v, self.y1)
            } else {
                (self.x1, v)
            };
            if let Some(square) = env.sq_mut(x, y, self.level) {
                let bit = if horizontal { 1 } else { 2 };
                if cutaway {
                    square.add_player_cutaway_flag(player_index, bit, 0);
                } else {
                    square.clear_player_cutaway_flag(player_index, bit, 0);
                }
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall.setVisitedSquares
    fn set_visited_squares(&self, env: &Env, pd: &mut PerPlayerData) {
        if self.is_horizontal() {
            for x in self.x1..self.x2 {
                if env.sq(x, self.y1, self.level).is_some() {
                    pd.cutaway_visitor_results_north
                        .insert((x, self.y1, self.level));
                }
            }
        } else {
            for y in self.y1..self.y2 {
                if env.sq(self.x1, y, self.level).is_some() {
                    pd.cutaway_visitor_results_west
                        .insert((self.x1, y, self.level));
                }
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CutawayWall.isPartOfBuilding
    fn is_part_of_building(&self, env: &Env, building: BuildingRef) -> bool {
        let def = env.meta.building(building);
        let pi = env.frame.player_index;
        let of_building = |x: i32, y: i32| -> bool {
            env.map_sq(pi, x, y, self.level)
                .is_some_and(|s| env.building_def_of(s) == Some(building))
        };
        if self.is_horizontal() {
            if self.y1 < def.y || self.y1 > def.y2 {
                return false;
            }
            for x in self.x1..self.x2 {
                if of_building(x, self.y1) || of_building(x, self.y1 - 1) {
                    return true;
                }
            }
        } else {
            if self.x1 < def.x || self.x1 > def.x2 {
                return false;
            }
            for y in self.y1..self.y2 {
                if of_building(self.x1, y) || of_building(self.x1 - 1, y) {
                    return true;
                }
            }
        }
        false
    }
}

/// zombie.iso.fboRenderChunk.FBORenderCutaways.SlopedSurface: a run of squares of a sloped surface (a ramp) that runs
/// along the x axis (`x2 > x1`) or the y axis.
#[derive(Clone, Debug, PartialEq)]
pub struct SlopedSurface {
    pub chunk: usize,
    pub level: i32,
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
    pub player_in_range: [PlayerInRange; 4],
}

impl SlopedSurface {
    /// zombie.iso.fboRenderChunk.FBORenderCutaways.SlopedSurface.isHorizontal
    pub fn is_horizontal(&self) -> bool {
        self.x2 > self.x1
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.SlopedSurface.isPlayerInRange
    pub fn is_player_in_range(&self, player_index: usize, in_range: PlayerInRange) -> bool {
        self.player_in_range[player_index] == in_range
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.SlopedSurface.shouldCutaway
    fn should_cutaway(&self, env: &Env, pois: &[PointOfInterest]) -> bool {
        let mut max = 1;
        if env.frame.player_index == 0 && env.players[0].is_some_and(|p| p.aiming) {
            max = 2;
        }
        max = max.min(pois.len());
        for (i, poi) in pois.iter().enumerate() {
            if i >= max {
                if self.should_cutaway_at(env, poi.get_square(env), 3) {
                    return true;
                }
            } else if self.should_cutaway_at(env, poi.get_square(env), 6) {
                return true;
            }
        }
        false
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.SlopedSurface.shouldCutaway (IsoGridSquare, int)
    fn should_cutaway_at(&self, env: &Env, square: Option<Sq>, range: i32) -> bool {
        let Some((x, y, z)) = square else {
            return false;
        };
        if let Some(cam) = env.frame.cam_character_square {
            if env
                .sq_at(cam)
                .is_some_and(|s| s.has_sloped_surface(env.alias))
            {
                return false;
            }
        }
        if !env.vis.is_can_see(env.frame.player_index, x, y, z) {
            return false;
        }
        if self.is_horizontal() {
            y < self.y1 && y >= self.y1 - range
        } else {
            x < self.x1 && x >= self.x1 - range && y >= self.y1 && y < self.y2
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.SlopedSurface.setPlayerCutawayFlag (the last square is included)
    fn set_player_cutaway_flag(&self, env: &mut Env, player_index: usize, cutaway: bool) {
        let horizontal = self.is_horizontal();
        let range = if horizontal {
            self.x1..=self.x2
        } else {
            self.y1..=self.y2
        };
        for v in range {
            let (x, y) = if horizontal {
                (v, self.y1)
            } else {
                (self.x1, v)
            };
            if let Some(square) = env.sq_mut(x, y, self.level) {
                let bit = if horizontal { 1 } else { 2 };
                if cutaway {
                    square.add_player_cutaway_flag(player_index, bit, 0);
                } else {
                    square.clear_player_cutaway_flag(player_index, bit, 0);
                }
            }
        }
    }
}

/// zombie.iso.fboRenderChunk.FBORenderCutaways.OrphanStructures: the squares of a level of a chunk that are floors,
/// stairs or pillars outside any building (player built) and so need hiding when something occludes the player.
#[derive(Clone, Debug, PartialEq)]
pub struct OrphanStructures {
    pub chunk: usize,
    pub level: i32,
    pub player_in_range: [PlayerInRange; 4],
    pub has_orphan_structures: bool,
    pub is_orphan_structure_square: u64,
    pub adjacent_chunk_loaded_counter: i32,
}

impl OrphanStructures {
    fn new(chunk: usize, level: i32) -> Self {
        OrphanStructures {
            chunk,
            level,
            player_in_range: [PlayerInRange::Unset; 4],
            has_orphan_structures: false,
            is_orphan_structure_square: 0,
            adjacent_chunk_loaded_counter: 0,
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.OrphanStructures.isPlayerInRange
    pub fn is_player_in_range(&self, player_index: usize, in_range: PlayerInRange) -> bool {
        self.player_in_range[player_index] == in_range
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.OrphanStructures.resetForStore
    fn reset_for_store(&mut self) {
        self.player_in_range = [PlayerInRange::Unset; 4];
        self.has_orphan_structures = false;
        self.is_orphan_structure_square = 0;
        self.adjacent_chunk_loaded_counter = 0;
    }
}

/// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelData: one level of one chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct ChunkLevelData {
    pub chunk: usize,
    pub level: i32,
    pub adjacent_chunk_loaded_counter: i32,
    pub exterior_walls: Vec<CutawayWall>,
    pub all_walls: Vec<CutawayWall>,
    pub orphan_structures: OrphanStructures,
    pub sloped_surfaces: Vec<SlopedSurface>,
    /// per player, per square (`x + y * 8`): `CLDSF_SHOULD_RENDER` or `CLDSF_NONE`
    pub square_flags: [[u8; 64]; 4],
    pub has_cutaway_north_walls_on_west_edge: bool,
    pub has_cutaway_north_walls_on_east_edge: bool,
    pub has_cutaway_west_walls_on_north_edge: bool,
    pub has_cutaway_west_walls_on_south_edge: bool,
    pub occluding_squares: [i64; 4],
}

impl ChunkLevelData {
    fn new(chunk: usize, level: i32) -> Self {
        ChunkLevelData {
            chunk,
            level,
            adjacent_chunk_loaded_counter: 0,
            exterior_walls: Vec::new(),
            all_walls: Vec::new(),
            orphan_structures: OrphanStructures::new(chunk, level),
            sloped_surfaces: Vec::new(),
            square_flags: [[0; 64]; 4],
            has_cutaway_north_walls_on_west_edge: false,
            has_cutaway_north_walls_on_east_edge: false,
            has_cutaway_west_walls_on_north_edge: false,
            has_cutaway_west_walls_on_south_edge: false,
            occluding_squares: [0; 4],
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelData.shouldRenderSquare: `chunk_wx`/`chunk_wy` are the
    /// position of the chunk the square is in.
    pub fn should_render_square(
        &self,
        player_index: usize,
        chunk_wx: i32,
        chunk_wy: i32,
        square: Sq,
    ) -> bool {
        if square.2 == self.level {
            let lx = square.0 - chunk_wx * 8;
            let ly = square.1 - chunk_wy * 8;
            if (0..8).contains(&lx) && (0..8).contains(&ly) {
                return self.square_flags[player_index][(lx + ly * 8) as usize] & 1 != 0;
            }
        }
        false
    }
}

/// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData plus the render levels of `IsoChunk.getRenderLevels`:
/// everything the cutaway code keeps per chunk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkCutawayState {
    pub level_data: BTreeMap<i32, ChunkLevelData>,
    pub render_levels: [FboRenderLevels; 4],
}

/// zombie.iso.fboRenderChunk.FBORenderCutaways.PointOfInterest
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointOfInterest {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub mouse_pointer: bool,
}

impl PointOfInterest {
    /// zombie.iso.fboRenderChunk.FBORenderCutaways.PointOfInterest.getSquare
    pub fn get_square(&self, env: &Env) -> Option<Sq> {
        env.sq(self.x, self.y, self.z)
            .map(|_| (self.x, self.y, self.z))
    }
}

/// zombie.iso.fboRenderChunk.FBORenderCutaways.BuildingsToCollapse
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuildingsToCollapse {
    pub buildings_to_collapse: Vec<BuildingRef>,
    pub temp_last_buildings_to_collapse: Vec<BuildingRef>,
    pub max_visible_level: HashMap<BuildingRef, i32>,
}

/// zombie.iso.fboRenderChunk.FBORenderCutaways.PerPlayerData (the `HashSet`s are sorted sets: the original's iteration
/// order is its identity hash, and nothing that is done with them depends on the order)
#[derive(Clone, Debug, PartialEq)]
pub struct PerPlayerData {
    pub last_player_room_id: i64,
    pub cutaway_visitor_results_north: BTreeSet<Sq>,
    pub cutaway_visitor_results_west: BTreeSet<Sq>,
    pub last_cutaway_visitor_results: Vec<Sq>,
    pub cutaway_visitor_visited_north: BTreeSet<Sq>,
    pub cutaway_visitor_visited_west: BTreeSet<Sq>,
    pub check_square: Option<Sq>,
    pub cutaway_walls: Vec<CutawayWall>,
    pub buildings_to_collapse: BuildingsToCollapse,
}

impl Default for PerPlayerData {
    fn default() -> Self {
        PerPlayerData {
            last_player_room_id: -1,
            cutaway_visitor_results_north: BTreeSet::new(),
            cutaway_visitor_results_west: BTreeSet::new(),
            last_cutaway_visitor_results: Vec::new(),
            cutaway_visitor_visited_north: BTreeSet::new(),
            cutaway_visitor_visited_west: BTreeSet::new(),
            check_square: None,
            cutaway_walls: Vec::new(),
            buildings_to_collapse: BuildingsToCollapse::default(),
        }
    }
}

/// What a frame's cutaway checks decided (the booleans of `FBORenderCell.renderTilesInternal`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameResult {
    /// CalculateBuildingsToCollapse
    pub buildings_changed: bool,
    /// checkHiddenBuildingLevels
    pub hidden_levels_changed: bool,
    /// checkPlayerRoom
    pub player_room_changed: bool,
    /// IsoCell.SetCutawayRoomsForPlayer
    pub cutaway_rooms_changed: bool,
    /// checkExteriorWalls
    pub exterior_walls_changed: bool,
    /// checkSlopedSurfaces
    pub sloped_surfaces_changed: bool,
    /// checkOccludedRooms
    pub occluded_rooms_changed: bool,
    /// bForceCutawayUpdate at the end: the squares were visited again
    pub force: bool,
}

/// The buildings and the flag, by square and `right of the square`.
type BuildingsInFront = HashMap<(Option<Sq>, bool), (Vec<usize>, bool)>;

/// zombie.iso.fboRenderChunk.FBORenderCutaways
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FboRenderCutaways {
    pub per_player_data: [PerPlayerData; 4],
    /// `IsoChunk.getCutawayData` and `getRenderLevels` of every chunk, by chunk handle
    pub chunks: HashMap<usize, ChunkCutawayState>,
    pub point_of_interest: Vec<PointOfInterest>,
    /// What `Env::get_buildings_in_front_of_character` answered for a square and side, and the flag it left in the
    /// cell. The original keeps the same answer per square (`IsoGridOcclusionData.LazyInitializeSoftOccluders`); set to
    /// `Some` only by a caller whose chunks do not change while this value lives.
    pub buildings_in_front: Option<BuildingsInFront>,
}

impl FboRenderCutaways {
    /// zombie.iso.fboRenderChunk.FBORenderCutaways()
    pub fn new() -> Self {
        Self::default()
    }

    /// The chunk's cutaway data and render levels, made on first use (`IsoChunk.getCutawayData` / `getRenderLevels`).
    pub fn chunk_state(&mut self, chunk: usize) -> &mut ChunkCutawayState {
        self.chunks.entry(chunk).or_default()
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.getDataForLevel: `None` (null) outside -32..=31.
    pub fn get_data_for_level(&mut self, chunk: usize, level: i32) -> Option<&mut ChunkLevelData> {
        if !(-32..=31).contains(&level) {
            return None;
        }
        Some(
            self.chunk_state(chunk)
                .level_data
                .entry(level)
                .or_insert_with(|| ChunkLevelData::new(chunk, level)),
        )
    }

    /// The level data when it exists (a level that was never asked for has the all-zero data of a new one).
    pub fn level_data(&self, chunk: usize, level: i32) -> Option<&ChunkLevelData> {
        self.chunks.get(&chunk)?.level_data.get(&level)
    }

    /// What `should_render_building_square` and `should_hide_elevated_floor` read that a frame can change (the chunks
    /// themselves apart): the player's level, the collapsed buildings and the orphan structures.
    pub fn hiding_state(
        &self,
        player_index: usize,
        level: i32,
    ) -> (i32, Vec<BuildingRef>, Vec<OrphanStructures>) {
        let mut orphans: Vec<OrphanStructures> = (self.chunks.values())
            .flat_map(|c| c.level_data.values().map(|d| d.orphan_structures.clone()))
            .collect();
        orphans.sort_unstable_by_key(|o| (o.chunk, o.level));
        (
            level,
            self.get_collapsed_buildings(player_index).to_vec(),
            orphans,
        )
    }

    /// zombie.iso.IsoChunk.getRenderLevels
    pub fn render_levels(&mut self, chunk: usize, player_index: usize) -> &mut FboRenderLevels {
        &mut self.chunk_state(chunk).render_levels[player_index]
    }

    fn invalidate_level(&mut self, chunk: usize, player_index: usize, level: i32, flags: u64) {
        self.render_levels(chunk, player_index)
            .invalidate_level(level, flags);
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.squareChanged
    pub fn square_changed(&mut self, env: &Env) {
        let _ = env;
        for pd in self.per_player_data.iter_mut().take(1) {
            pd.check_square = None;
        }
        // IsoPlayer.numPlayers is 1 for a single-player game; the other players' data is reset when they exist
        for (i, pd) in self.per_player_data.iter_mut().enumerate().skip(1) {
            if env.players[i].is_some() {
                pd.check_square = None;
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.checkPlayerRoom
    pub fn check_player_room(&mut self, env: &Env, player_index: usize) -> bool {
        let mut b_force_cutaway_update = false;
        if let Some(player_square) = env.frame.cam_character_square.and_then(|p| env.sq_at(p)) {
            let room_id = env.room_id_or_roof(player_square, player_square.z);
            let pd = &mut self.per_player_data[player_index];
            if pd.last_player_room_id != -1 && room_id == -1 {
                b_force_cutaway_update = true;
                pd.last_player_room_id = -1;
            } else if room_id != -1 && pd.last_player_room_id != room_id {
                b_force_cutaway_update = true;
                pd.last_player_room_id = room_id;
            }
        }
        b_force_cutaway_update
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.checkExteriorWalls
    pub fn check_exterior_walls(&mut self, env: &mut Env, on_screen_chunks: &[usize]) -> bool {
        if env
            .frame
            .cam_character_square
            .and_then(|p| env.sq_at(p))
            .is_none()
        {
            return false;
        }
        let player_index = env.frame.player_index;
        let z = fastfloor(env.frame.cam_character_z);
        let zoom = env.frame.zoom;
        let mut b_force_cutaway_update = false;
        for &chunk in on_screen_chunks {
            let (c_min, c_max, c_counter) = {
                let c = &env.st.chunks[chunk];
                (
                    c.get_min_level(),
                    c.get_max_level(),
                    c.adjacent_chunk_loaded_counter,
                )
            };
            if !self.render_levels(chunk, player_index).is_on_screen(z) {
                continue;
            }
            let (rl_min, rl_max) = {
                let rl = self.render_levels(chunk, player_index);
                (rl.get_min_level(z, c_min), rl.get_max_level(z, c_max))
            };
            let level_counter = self
                .get_data_for_level(chunk, z)
                .map(|d| d.adjacent_chunk_loaded_counter);
            if level_counter != Some(c_counter) {
                if let Some(d) = self.get_data_for_level(chunk, z) {
                    d.adjacent_chunk_loaded_counter = c_counter;
                    d.orphan_structures.adjacent_chunk_loaded_counter = c_counter;
                }
                for z1 in rl_min..=rl_max {
                    self.recreate_level(env, chunk, z1);
                }
                b_force_cutaway_update = true;
            } else {
                for z1 in c_min..=c_max {
                    let rl = self.render_levels(chunk, player_index);
                    if rl.is_on_screen(z1) && rl.is_dirty_flags(z1, 192, zoom) {
                        self.recreate_level(env, chunk, z1);
                        b_force_cutaway_update = true;
                    }
                }
            }
            b_force_cutaway_update |= self.check_orphan_structures(env, player_index, chunk);
            let has_walls = self
                .get_data_for_level(chunk, z)
                .is_some_and(|d| !d.exterior_walls.is_empty());
            if has_walls {
                let mut b_invalidate = false;
                let mut walls = self
                    .get_data_for_level(chunk, z)
                    .map(|d| std::mem::take(&mut d.exterior_walls))
                    .unwrap_or_default();
                for wall in &mut walls {
                    if wall.should_cutaway_fence(env, &self.point_of_interest) {
                        if !wall.is_player_in_range(player_index, PlayerInRange::True) {
                            wall.player_in_range[player_index] = PlayerInRange::True;
                            wall.set_player_cutaway_flag(env, player_index, true);
                            b_invalidate = true;
                        }
                    } else if !wall.is_player_in_range(player_index, PlayerInRange::False) {
                        wall.player_in_range[player_index] = PlayerInRange::False;
                        wall.set_player_cutaway_flag(env, player_index, false);
                        b_invalidate = true;
                    }
                }
                if let Some(d) = self.get_data_for_level(chunk, z) {
                    d.exterior_walls = walls;
                }
                if b_invalidate {
                    self.invalidate_level(chunk, player_index, z, 2048);
                }
            }
        }
        b_force_cutaway_update
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.checkSlopedSurfaces
    pub fn check_sloped_surfaces(&mut self, env: &mut Env, on_screen_chunks: &[usize]) -> bool {
        if env
            .frame
            .cam_character_square
            .and_then(|p| env.sq_at(p))
            .is_none()
        {
            return false;
        }
        let player_index = env.frame.player_index;
        let z = fastfloor(env.frame.cam_character_z);
        for &chunk in on_screen_chunks {
            if !self.render_levels(chunk, player_index).is_on_screen(z) {
                continue;
            }
            let has = self
                .get_data_for_level(chunk, z)
                .is_some_and(|d| !d.sloped_surfaces.is_empty());
            if has {
                let mut b_invalidate = false;
                let mut surfaces = self
                    .get_data_for_level(chunk, z)
                    .map(|d| std::mem::take(&mut d.sloped_surfaces))
                    .unwrap_or_default();
                for s in &mut surfaces {
                    if s.should_cutaway(env, &self.point_of_interest) {
                        if !s.is_player_in_range(player_index, PlayerInRange::True) {
                            s.player_in_range[player_index] = PlayerInRange::True;
                            s.set_player_cutaway_flag(env, player_index, true);
                            b_invalidate = true;
                        }
                    } else if !s.is_player_in_range(player_index, PlayerInRange::False) {
                        s.player_in_range[player_index] = PlayerInRange::False;
                        s.set_player_cutaway_flag(env, player_index, false);
                        b_invalidate = true;
                    }
                }
                if let Some(d) = self.get_data_for_level(chunk, z) {
                    d.sloped_surfaces = surfaces;
                }
                if b_invalidate {
                    self.invalidate_level(chunk, player_index, z, 2048);
                }
            }
        }
        false
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.checkOccludedRooms
    pub fn check_occluded_rooms(
        &mut self,
        env: &mut Env,
        player_index: usize,
        on_screen_chunks: &[usize],
    ) -> bool {
        let Some(cam_square) = env
            .frame
            .cam_character_square
            .filter(|p| env.sq_at(*p).is_some())
        else {
            return false;
        };
        if self.per_player_data[player_index].check_square == Some(cam_square) {
            return false;
        }
        self.per_player_data[player_index].check_square = Some(cam_square);
        let z = fastfloor(env.frame.cam_character_z);
        let mut b_force_cutaway_update = false;
        for &chunk in on_screen_chunks {
            if !self.render_levels(chunk, player_index).is_on_screen(z) {
                continue;
            }
            let has = self
                .get_data_for_level(chunk, z)
                .is_some_and(|d| !d.all_walls.is_empty());
            if has {
                let mut b_invalidate = false;
                let mut walls = self
                    .get_data_for_level(chunk, z)
                    .map(|d| std::mem::take(&mut d.all_walls))
                    .unwrap_or_default();
                for wall in &mut walls {
                    if wall.should_cutaway_building(env, player_index) {
                        if wall.is_player_in_range(player_index, PlayerInRange::True) {
                            let mask = wall
                                .calculate_occluded_squares_mask_for_seen_rooms(env, player_index);
                            if mask != wall.occluded_squares_mask_for_seen_rooms[player_index] {
                                wall.occluded_squares_mask_for_seen_rooms[player_index] = mask;
                                b_force_cutaway_update = true;
                                b_invalidate = true;
                            }
                        } else {
                            wall.player_in_range[player_index] = PlayerInRange::True;
                            wall.occluded_squares_mask_for_seen_rooms[player_index] = wall
                                .calculate_occluded_squares_mask_for_seen_rooms(env, player_index);
                            b_force_cutaway_update = true;
                            b_invalidate = true;
                        }
                    } else if !wall.is_player_in_range(player_index, PlayerInRange::False) {
                        wall.player_in_range[player_index] = PlayerInRange::False;
                        b_force_cutaway_update = true;
                        b_invalidate = true;
                    }
                }
                if let Some(d) = self.get_data_for_level(chunk, z) {
                    d.all_walls = walls;
                }
                if b_invalidate {
                    self.invalidate_level(chunk, player_index, z, 2048);
                }
            }
        }
        b_force_cutaway_update
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.checkOrphanStructures
    fn check_orphan_structures(&mut self, env: &Env, player_index: usize, chunk: usize) -> bool {
        let (c_min, c_max) = {
            let c = &env.st.chunks[chunk];
            (c.get_min_level(), c.get_max_level())
        };
        let mut b_force_cutaway_update = false;
        for z2 in 1.max(c_min)..=c_max {
            let (has, should, in_true, in_false) = {
                let Some(d) = self.get_data_for_level(chunk, z2) else {
                    continue;
                };
                (
                    d.orphan_structures.has_orphan_structures,
                    env.cell.occluded_by_orphan_structure_flag
                        && d.orphan_structures.level > fastfloor(env.frame.cam_character_z),
                    d.orphan_structures
                        .is_player_in_range(player_index, PlayerInRange::True),
                    d.orphan_structures
                        .is_player_in_range(player_index, PlayerInRange::False),
                )
            };
            if has {
                let (new_range, changed) = if should {
                    (PlayerInRange::True, !in_true)
                } else {
                    (PlayerInRange::False, !in_false)
                };
                if changed {
                    if let Some(d) = self.get_data_for_level(chunk, z2) {
                        d.orphan_structures.player_in_range[player_index] = new_range;
                    }
                    b_force_cutaway_update = true;
                    self.invalidate_level(chunk, player_index, z2, 2048);
                    if z2 < c_max {
                        self.invalidate_level(chunk, player_index, z2 + 1, 2048);
                    }
                }
            }
        }
        b_force_cutaway_update
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.doCutawayVisitSquares (int, ArrayList)
    pub fn do_cutaway_visit_squares(
        &mut self,
        env: &mut Env,
        player_index: usize,
        on_screen_chunks: &[usize],
    ) {
        {
            let pd = &mut self.per_player_data[player_index];
            pd.last_cutaway_visitor_results.clear();
            let north: Vec<Sq> = pd.cutaway_visitor_results_north.iter().copied().collect();
            let west: Vec<Sq> = pd.cutaway_visitor_results_west.iter().copied().collect();
            pd.last_cutaway_visitor_results.extend(north);
            pd.last_cutaway_visitor_results.extend(west);
            pd.cutaway_visitor_results_north.clear();
            pd.cutaway_visitor_results_west.clear();
            pd.cutaway_visitor_visited_north.clear();
            pd.cutaway_visitor_visited_west.clear();
        }
        let player_z = fastfloor(env.frame.cam_character_z);
        let mut walls: Vec<CutawayWall> = Vec::new();
        for &chunk in on_screen_chunks {
            let (c_min, c_max) = {
                let c = &env.st.chunks[chunk];
                (c.get_min_level(), c.get_max_level())
            };
            if player_z >= c_min
                && player_z <= c_max
                && self
                    .render_levels(chunk, player_index)
                    .is_on_screen(player_z)
            {
                if let Some(d) = self.get_data_for_level(chunk, player_z) {
                    walls.extend(d.all_walls.iter().cloned());
                }
            }
        }
        self.per_player_data[player_index].cutaway_walls = walls;
        let current_time_millis = env.current_time_millis;
        for i in 0..self.point_of_interest.len() {
            let poi = self.point_of_interest[i];
            if poi.z == player_z {
                let pos = env
                    .map_sq(player_index, poi.x, poi.y, poi.z)
                    .map(|s| (s.x, s.y, s.z));
                if let Some(sq) = pos {
                    let pd = &self.per_player_data[player_index];
                    if !pd.cutaway_visitor_visited_north.contains(&sq)
                        && !pd.cutaway_visitor_visited_west.contains(&sq)
                    {
                        self.cutaway_visit(env, sq, current_time_millis);
                    }
                }
            }
        }
        let mut invalidated_chunks: BTreeSet<usize> = BTreeSet::new();
        let last: Vec<Sq> = self.per_player_data[player_index]
            .last_cutaway_visitor_results
            .clone();
        for (x, y, z) in last {
            if let Some(square) = env.sq_mut(x, y, z) {
                square.set_player_cutaway_flag(player_index, 0, current_time_millis);
            }
            if let Some(chunk) = env.chunk_for_tile(player_index, x, y) {
                if invalidated_chunks.insert(chunk) {
                    self.invalidate_level(chunk, player_index, z, 2048);
                    if !env.chunk_is_on_screen(chunk, false) {
                        self.invalidate_occluded_squares_mask_for_seen_rooms(
                            chunk,
                            player_index,
                            z,
                        );
                    }
                }
            }
        }
        for &chunk in on_screen_chunks {
            let (c_min, c_max) = {
                let c = &env.st.chunks[chunk];
                (c.get_min_level(), c.get_max_level())
            };
            if player_z >= c_min
                && player_z <= c_max
                && self
                    .render_levels(chunk, player_index)
                    .is_on_screen(player_z)
            {
                let walls = self
                    .get_data_for_level(chunk, player_z)
                    .map(|d| d.exterior_walls.clone())
                    .unwrap_or_default();
                for wall in &walls {
                    if !wall.is_player_in_range(player_index, PlayerInRange::False) {
                        let mut pd = std::mem::take(&mut self.per_player_data[player_index]);
                        wall.set_visited_squares(env, &mut pd);
                        self.per_player_data[player_index] = pd;
                    }
                }
            }
        }
        let north: Vec<Sq> = self.per_player_data[player_index]
            .cutaway_visitor_results_north
            .iter()
            .copied()
            .collect();
        for (x, y, z) in north {
            if let Some(square) = env.sq_mut(x, y, z) {
                square.add_player_cutaway_flag(player_index, 1, current_time_millis);
            }
            if let Some(chunk) = env.chunk_for_tile(player_index, x, y) {
                if invalidated_chunks.insert(chunk) {
                    self.invalidate_level(chunk, player_index, z, 2048);
                }
            }
        }
        let west: Vec<Sq> = self.per_player_data[player_index]
            .cutaway_visitor_results_west
            .iter()
            .copied()
            .collect();
        for (x, y, z) in west {
            if let Some(square) = env.sq_mut(x, y, z) {
                square.add_player_cutaway_flag(player_index, 2, current_time_millis);
            }
            if let Some(chunk) = env.chunk_for_tile(player_index, x, y) {
                if invalidated_chunks.insert(chunk) {
                    self.invalidate_level(chunk, player_index, z, 2048);
                }
            }
        }
        for &chunk in &invalidated_chunks {
            let (wx, wy) = (env.st.chunks[chunk].wx, env.st.chunks[chunk].wy);
            if self.get_data_for_level(chunk, player_z).is_none() {
                continue;
            }
            let west_edge =
                self.has_any_cutaway_walls(env, player_index, chunk, player_z, 1, 0, 0, 0, 7);
            let old = self
                .get_data_for_level(chunk, player_z)
                .map(|d| d.has_cutaway_north_walls_on_west_edge);
            if Some(west_edge) != old {
                if let Some(d) = self.get_data_for_level(chunk, player_z) {
                    d.has_cutaway_north_walls_on_west_edge = west_edge;
                }
                self.invalidate_chunk(env, player_index, wx - 1, wy, player_z);
            }
            let east_edge =
                self.has_any_cutaway_walls(env, player_index, chunk, player_z, 1, 7, 0, 7, 7);
            let old = self
                .get_data_for_level(chunk, player_z)
                .map(|d| d.has_cutaway_north_walls_on_east_edge);
            if Some(east_edge) != old {
                if let Some(d) = self.get_data_for_level(chunk, player_z) {
                    d.has_cutaway_north_walls_on_east_edge = east_edge;
                }
                self.invalidate_chunk(env, player_index, wx + 1, wy, player_z);
            }
            let north_edge =
                self.has_any_cutaway_walls(env, player_index, chunk, player_z, 2, 0, 0, 7, 0);
            let old = self
                .get_data_for_level(chunk, player_z)
                .map(|d| d.has_cutaway_west_walls_on_north_edge);
            if Some(north_edge) != old {
                if let Some(d) = self.get_data_for_level(chunk, player_z) {
                    d.has_cutaway_west_walls_on_north_edge = north_edge;
                }
                self.invalidate_chunk(env, player_index, wx, wy - 1, player_z);
            }
            let south_edge =
                self.has_any_cutaway_walls(env, player_index, chunk, player_z, 2, 0, 7, 7, 7);
            let old = self
                .get_data_for_level(chunk, player_z)
                .map(|d| d.has_cutaway_west_walls_on_south_edge);
            if Some(south_edge) != old {
                if let Some(d) = self.get_data_for_level(chunk, player_z) {
                    // the original stores the north edge's answer here (decompiled: `= bHasCutawayWestWallsOnNorthEdge`)
                    d.has_cutaway_west_walls_on_south_edge = north_edge;
                }
                self.invalidate_chunk(env, player_index, wx, wy + 1, player_z);
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.invalidateChunk
    fn invalidate_chunk(&mut self, env: &Env, player_index: usize, wx: i32, wy: i32, z: i32) {
        if let Some(chunk) = env.chunk_at(player_index, wx, wy) {
            self.invalidate_level(chunk, player_index, z, 2048);
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.hasAnyCutawayWalls
    #[allow(clippy::too_many_arguments)]
    fn has_any_cutaway_walls(
        &self,
        env: &Env,
        player_index: usize,
        chunk: usize,
        z: i32,
        pcf: i32,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
    ) -> bool {
        for y in y1..=y2 {
            for x in x1..=x2 {
                if let Some(square) = env.chunk_sq(chunk, x, y, z) {
                    if square.get_player_cutaway_flag(player_index, 0, env.fbo_render_chunk) & pcf
                        != 0
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.IsCutawaySquare
    fn is_cutaway_square(&self, env: &Env, wall: &CutawayWall, poi_square: Sq, square: Sq) -> bool {
        let player_index = env.frame.player_index;
        let Some(sq) = env.sq_at(square) else {
            return false;
        };
        if poi_square.2 != sq.z {
            return false;
        }
        let temp_ids = &env.cell.temp_player_cutaway_room_ids[player_index];
        if temp_ids.is_empty() {
            self.is_collapsible_building_square(env, wall, sq)
        } else if self.is_cutaway_due_to_peeking(env, wall, sq) {
            true
        } else {
            for room_id in temp_ids {
                if wall.occluded_room_ids.contains(room_id) {
                    let bit = if wall.is_horizontal() {
                        sq.x - wall.x1
                    } else {
                        sq.y - wall.y1
                    };
                    return wall.occluded_squares_mask_for_seen_rooms[player_index]
                        & 1i32.wrapping_shl(bit as u32)
                        != 0;
                }
            }
            false
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.isCutawayDueToPeeking
    fn is_cutaway_due_to_peeking(
        &self,
        env: &Env,
        wall: &CutawayWall,
        square: &IsoGridSquare,
    ) -> bool {
        let player_index = env.frame.player_index;
        if env.cell.player_window_peeking_room_id[player_index] == -1 {
            return false;
        }
        let player_x = fastfloor(env.frame.cam_character_x);
        let player_y = fastfloor(env.frame.cam_character_y);
        let has_garage = square.properties.has_str(env.alias, pt::GARAGE_DOOR);
        if wall.is_horizontal() {
            if (player_y == wall.y1 - 1 || player_y == wall.y1) && has_garage {
                if let Some(door) = garage_door_of(env, square, true) {
                    let (first, last) = garage_door_ends(env, door);
                    return square.x >= first.0 .0 && square.x <= last.0 .0;
                }
            }
            if (player_y == wall.y1 - 1 || player_y == wall.y1)
                && square.x >= player_x
                && square.x <= player_x + 1
            {
                return true;
            }
        } else {
            if (player_x == wall.x1 - 1 || player_x == wall.x1) && has_garage {
                if let Some(door) = garage_door_of(env, square, true) {
                    let (first, last) = garage_door_ends(env, door);
                    return square.y >= first.0 .1 && square.y <= last.0 .1;
                }
            }
            if (player_x == wall.x1 - 1 || player_x == wall.x1)
                && square.y >= player_y
                && square.y <= player_y + 1
            {
                return true;
            }
        }
        false
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.cutawayVisit
    fn cutaway_visit(&mut self, env: &Env, poi_square: Sq, _current_time_millis: i64) {
        let player_index = env.frame.player_index;
        if env.cell.chunk_map[player_index].ignore {
            return;
        }
        let walls = self.per_player_data[player_index].cutaway_walls.clone();
        for wall in &walls {
            let level = wall.level;
            let horizontal = wall.is_horizontal();
            let range = if horizontal {
                wall.x1..wall.x2
            } else {
                wall.y1..wall.y2
            };
            for v in range {
                let (x, y) = if horizontal {
                    (v, wall.y1)
                } else {
                    (wall.x1, v)
                };
                // north walls look the square up in the player's chunk map, west walls in the cell: the same square
                let found = if horizontal {
                    env.map_sq(player_index, x, y, poi_square.2)
                } else {
                    env.sq(x, y, poi_square.2)
                };
                let Some(test) = found else { continue };
                let test_pos: Sq = (test.x, test.y, test.z);
                let pd = &mut self.per_player_data[player_index];
                let visited_set = if horizontal {
                    &mut pd.cutaway_visitor_visited_north
                } else {
                    &mut pd.cutaway_visitor_visited_west
                };
                let b_visited = !visited_set.insert(test_pos);
                let should_render = env
                    .chunk_for_tile(player_index, test.x, test.y)
                    .and_then(|c| {
                        let (wx, wy) = (env.st.chunks[c].wx, env.st.chunks[c].wy);
                        self.level_data(c, level)
                            .map(|d| d.should_render_square(player_index, wx, wy, test_pos))
                    })
                    .unwrap_or(false);
                if should_render
                    && !test.objects.is_empty()
                    && !b_visited
                    && self.is_cutaway_square(env, wall, poi_square, test_pos)
                {
                    let wall_se = test.has(F::WallSE);
                    let pd = &mut self.per_player_data[player_index];
                    if horizontal {
                        pd.cutaway_visitor_results_north.insert(test_pos);
                        if wall_se {
                            pd.cutaway_visitor_results_west.insert(test_pos);
                        }
                    } else {
                        pd.cutaway_visitor_results_west.insert(test_pos);
                        if wall_se {
                            pd.cutaway_visitor_results_north.insert(test_pos);
                        }
                    }
                }
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CalculateBuildingsToCollapse
    pub fn calculate_buildings_to_collapse(&mut self, env: &mut Env) -> bool {
        let player_index = env.frame.player_index;
        self.per_player_data[player_index]
            .buildings_to_collapse
            .buildings_to_collapse
            .clear();
        let mut buildings: Vec<usize> = Vec::new();
        let mut cache = self.buildings_in_front.take();
        let mut in_front =
            |env: &mut Env, out: &mut Vec<usize>, square: Option<Sq>, right: bool| {
                let Some(cache) = cache.as_mut() else {
                    env.get_buildings_in_front_of_character(out, square, right);
                    return;
                };
                let (list, flag) = cache.entry((square, right)).or_insert_with(|| {
                    let mut list = Vec::new();
                    env.get_buildings_in_front_of_character(&mut list, square, right);
                    (list, env.cell.occluded_by_orphan_structure_flag)
                });
                out.clone_from(list);
                env.cell.occluded_by_orphan_structure_flag = *flag;
            };
        let mut b_occluded_by_orphan_structure_flag = false;
        let mut collapse: Vec<BuildingRef> = Vec::new();
        for poi in &self.point_of_interest {
            if !poi.mouse_pointer {
                let square = env.sq(poi.x, poi.y, poi.z).map(|s| (s.x, s.y, s.z));
                in_front(env, &mut buildings, square, false);
                b_occluded_by_orphan_structure_flag |= env.cell.occluded_by_orphan_structure_flag;
                if buildings.is_empty() {
                    in_front(env, &mut buildings, square, true);
                    b_occluded_by_orphan_structure_flag |=
                        env.cell.occluded_by_orphan_structure_flag;
                }
                for &b in &buildings {
                    let def = env.meta.iso_buildings[b].def;
                    if !collapse.contains(&def) {
                        collapse.push(def);
                    }
                }
            }
        }
        self.buildings_in_front = cache;
        env.cell.occluded_by_orphan_structure_flag = b_occluded_by_orphan_structure_flag;
        let peeked_room_id = env.cell.player_window_peeking_room_id[player_index];
        if peeked_room_id != -1 {
            // IsoMetaGrid.getRoomByID(id).building.getDef(): the room exists once a square of it was loaded
            if let Some(&room) = env.meta.iso_room_by_id.get(&peeked_room_id) {
                let def = env.meta.iso_buildings[env.meta.iso_rooms[room].building].def;
                if !collapse.contains(&def) {
                    collapse.push(def);
                }
            }
        }
        let btc = &mut self.per_player_data[player_index].buildings_to_collapse;
        btc.buildings_to_collapse = collapse;
        let changed = btc.temp_last_buildings_to_collapse != btc.buildings_to_collapse;
        if changed {
            let player_z = fastfloor(env.frame.cam_character_z);
            let last = btc.temp_last_buildings_to_collapse.clone();
            let now = btc.buildings_to_collapse.clone();
            for def in &last {
                if !now.contains(def) {
                    self.invalidate_overlapped_chunk_levels_above(
                        env,
                        *def,
                        player_index,
                        player_z,
                        18432,
                    );
                }
            }
            for def in &now {
                if !last.contains(def) {
                    self.invalidate_overlapped_chunk_levels_above(
                        env,
                        *def,
                        player_index,
                        player_z,
                        18432,
                    );
                }
            }
        }
        let btc = &mut self.per_player_data[player_index].buildings_to_collapse;
        btc.temp_last_buildings_to_collapse = btc.buildings_to_collapse.clone();
        changed
    }

    /// zombie.iso.BuildingDef.invalidateOverlappedChunkLevelsAbove
    pub fn invalidate_overlapped_chunk_levels_above(
        &mut self,
        env: &Env,
        building: BuildingRef,
        player_index: usize,
        min_level: i32,
        dirty_flags: u64,
    ) {
        let def = env.meta.building(building);
        for pair in def.overlapped_chunks.as_chunks::<2>().0 {
            let (wx, wy) = (i32::from(pair[0]), i32::from(pair[1]));
            if let Some(chunk) = env.chunk_at(player_index, wx, wy) {
                let (c_min, c_max) = {
                    let c = &env.st.chunks[chunk];
                    (c.get_min_level(), c.get_max_level())
                };
                for z in min_level.max(c_min)..=c_max {
                    self.invalidate_level(chunk, player_index, z, dirty_flags);
                }
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.getCollapsedBuildings
    pub fn get_collapsed_buildings(&self, player_index: usize) -> &[BuildingRef] {
        &self.per_player_data[player_index]
            .buildings_to_collapse
            .buildings_to_collapse
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.isAnyBuildingCollapsed
    pub fn is_any_building_collapsed(&self, player_index: usize) -> bool {
        !self.get_collapsed_buildings(player_index).is_empty()
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.isBuildingCollapsed
    pub fn is_building_collapsed(&self, player_index: usize, building: BuildingRef) -> bool {
        self.get_collapsed_buildings(player_index)
            .contains(&building)
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.checkHiddenBuildingLevels
    pub fn check_hidden_building_levels(&mut self, env: &Env) -> bool {
        let player_index = env.frame.player_index;
        let player_z = fastfloor(env.frame.cam_character_z);
        let mut b_force_cutaway_update = false;
        let list: Vec<BuildingRef> = self.get_collapsed_buildings(player_index).to_vec();
        for def in list {
            let known = self.per_player_data[player_index]
                .buildings_to_collapse
                .max_visible_level
                .get(&def)
                .copied();
            if let Some(level) = known {
                if level != player_z {
                    let min_level = level.min(player_z);
                    self.per_player_data[player_index]
                        .buildings_to_collapse
                        .max_visible_level
                        .insert(def, player_z);
                    self.invalidate_overlapped_chunk_levels_above(
                        env,
                        def,
                        player_index,
                        min_level,
                        2048,
                    );
                    b_force_cutaway_update = true;
                }
            } else {
                self.per_player_data[player_index]
                    .buildings_to_collapse
                    .max_visible_level
                    .insert(def, player_z);
                self.invalidate_overlapped_chunk_levels_above(
                    env,
                    def,
                    player_index,
                    player_z,
                    2048,
                );
            }
        }
        b_force_cutaway_update
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CanBuildingSquareOccludePlayer
    pub fn can_building_square_occlude_player(
        &self,
        env: &Env,
        square: Sq,
        player_index: usize,
    ) -> bool {
        for &def_ref in self.get_collapsed_buildings(player_index) {
            let def = env.meta.building(def_ref);
            let (bx, by) = (def.x, def.y);
            let (bw, bh) = (def.x2 - bx, def.y2 - by);
            if rect_contains(bx - 1, by - 1, bw + 2, bh + 2, square.0, square.1) {
                return true;
            }
        }
        false
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.getFirstMultiLevelObject: the index of the first object of the square
    /// that is a sprite grid of more than one level.
    pub fn get_first_multi_level_object(&self, env: &Env, square: &IsoGridSquare) -> Option<usize> {
        if !square.properties.has_str(env.alias, pt::SPRITE_GRID_POS) {
            return None;
        }
        square.objects.iter().position(|o| {
            o.sprite
                .and_then(|s| env.sm.sprite(s).sprite_grid)
                .is_some_and(|g| env.sm.grid(g).get_levels() > 1)
        })
    }

    /// The `z - spriteGrid.getSpriteGridPosZ(sprite) <= playerZ` test of `isForceRenderSquare` and
    /// `shouldRenderBuildingSquare`.
    fn multi_level_object_reaches(
        &self,
        env: &Env,
        square: &IsoGridSquare,
        player_z: i32,
    ) -> Option<bool> {
        let obj = self.get_first_multi_level_object(env, square)?;
        let sprite = env.sm.sprite(square.objects[obj].sprite?);
        let grid = env.sm.grid(sprite.sprite_grid?);
        let sref = square.objects[obj].sprite?;
        Some(square.z - grid.get_sprite_grid_pos_z(sref) <= player_z)
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.isForceRenderSquare
    pub fn is_force_render_square(
        &self,
        env: &Env,
        player_index: usize,
        square: &IsoGridSquare,
    ) -> bool {
        let player_z = fastfloor(env.frame.cam_character_z);
        let btc = &self.per_player_data[player_index].buildings_to_collapse;
        if let Some(b) = env.associated_building(square) {
            if btc.buildings_to_collapse.contains(&b) && square.z > player_z {
                return self.multi_level_object_reaches(env, square, player_z) == Some(true);
            }
        }
        false
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.shouldHideElevatedFloor
    pub fn should_hide_elevated_floor(
        &self,
        env: &Env,
        player_index: usize,
        square: Sq,
        object: usize,
    ) -> bool {
        let Some(sq) = env.sq_at(square) else {
            return false;
        };
        let Some(sprite) = sq.objects.get(object).and_then(|o| o.sprite) else {
            return false;
        };
        let props = &env.sm.sprite(sprite).properties;
        if !props.has(F::FloorHeightOneThird) && !props.has(F::FloorHeightTwoThirds) {
            return false;
        }
        let player_z = fastfloor(env.frame.cam_character_z);
        if sq.z != player_z {
            return false;
        }
        let btc = &self.per_player_data[player_index].buildings_to_collapse;
        env.associated_building(sq)
            .is_some_and(|b| btc.buildings_to_collapse.contains(&b))
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.shouldRenderBuildingSquare
    pub fn should_render_building_square(
        &mut self,
        env: &Env,
        player_index: usize,
        square: Sq,
    ) -> bool {
        let Some(sq) = env.sq_at(square) else {
            return false;
        };
        let player_z = fastfloor(env.frame.cam_character_z);
        let in_collapsed = env.associated_building(sq).is_some_and(|b| {
            self.per_player_data[player_index]
                .buildings_to_collapse
                .buildings_to_collapse
                .contains(&b)
        });
        if in_collapsed && sq.z > player_z {
            return self.multi_level_object_reaches(env, sq, player_z) == Some(true);
        }
        if sq.z > player_z && player_z < 0 {
            return false;
        }
        if sq.z == player_z + 1 && env.has_floor_at_top_of_stairs(sq) {
            return true;
        }
        if sq.z > player_z {
            let Some(chunk) = env.chunk_for_tile(player_index, sq.x, sq.y) else {
                return true;
            };
            let c_counter = env.st.chunks[chunk].adjacent_chunk_loaded_counter;
            let stale = self
                .get_data_for_level(chunk, sq.z)
                .is_some_and(|d| d.orphan_structures.adjacent_chunk_loaded_counter != c_counter);
            if stale {
                if let Some(d) = self.get_data_for_level(chunk, sq.z) {
                    d.orphan_structures.adjacent_chunk_loaded_counter = c_counter;
                }
                self.calculate_orphan_structures(env, chunk, sq.z);
            }
            let (has, in_range) = self
                .get_data_for_level(chunk, sq.z)
                .map(|d| {
                    (
                        d.orphan_structures.has_orphan_structures,
                        d.orphan_structures
                            .is_player_in_range(player_index, PlayerInRange::True),
                    )
                })
                .unwrap_or((false, false));
            if has
                && in_range
                && (self.is_orphan_structure_square(env, chunk, sq.z, Some(square))
                    || self.is_adjacent_to_orphan_structure(env, chunk, sq.z, square))
            {
                return false;
            }
        }
        true
    }

    /// zombie.iso.fboRenderChunk.FBORenderCell.shouldHideFascia of an object for which `Env::is_fascia` holds
    pub fn should_hide_fascia(
        &mut self,
        env: &Env,
        player_index: usize,
        square: Sq,
        object: usize,
    ) -> bool {
        env.fascia_attached_square(square, object)
            .is_some_and(|s| !self.should_render_building_square(env, player_index, s))
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.IsCollapsibleBuildingSquare
    fn is_collapsible_building_square(
        &self,
        env: &Env,
        wall: &CutawayWall,
        square: &IsoGridSquare,
    ) -> bool {
        if square.properties.has(F::forceRender) {
            return false;
        }
        if env.frame.cam_character_square.is_some() {
            let player_index = env.frame.player_index;
            for &b in self.get_collapsed_buildings(player_index) {
                if wall.is_part_of_building(env, b) {
                    let def = env.meta.building(b);
                    if rect_contains(
                        def.x - 1,
                        def.y - 1,
                        def.get_w() + 2,
                        def.get_h() + 2,
                        square.x,
                        square.y,
                    ) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.CalculatePointsOfInterest
    pub fn calculate_points_of_interest(&mut self, env: &mut Env) {
        self.point_of_interest.clear();
        let player_index = env.frame.player_index;
        let Some(player) = env.players[player_index] else {
            return;
        };
        self.add_point_of_interest(player.x, player.y, player.z, false);
        if player_index == 0 && player.aiming && player.joypad_bind == -1 {
            let mx = env.frame.mouse_x;
            let my = env.frame.mouse_y + 52 * env.tile_scale;
            let floor = fastfloor(player.z) as f32;
            let px = mx as f32 + env.frame.camera_off_x;
            let py = my as f32 + env.frame.camera_off_y;
            let ix = (px + 2.0 * py) / (64.0 * env.tile_scale as f32) + 3.0 * floor;
            let iy = (px - 2.0 * py) / (-64.0 * env.tile_scale as f32) + 3.0 * floor;
            self.add_point_of_interest(ix, iy, player.z, true);
        }
        if let Some(current) = player.current {
            let mut left: Vec<Sq> = Vec::new();
            let mut right: Vec<Sq> = Vec::new();
            env.get_squares_around_player_square(&player, current, &mut left, &mut right);
            let player_building = env.sq_at(current).and_then(|s| env.building_of(s));
            for list in [&left, &right] {
                for &(x, y, z) in list {
                    let Some(square) = env.sq(x, y, z) else {
                        continue;
                    };
                    if env.vis.is_could_see(player_index, x, y, z) {
                        let b = env.building_of(square);
                        if b.is_none() || b == player_building {
                            self.add_point_of_interest(x as f32, y as f32, z as f32, false);
                        }
                    }
                }
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.AddPointOfInterest
    fn add_point_of_interest(&mut self, x: f32, y: f32, z: f32, mouse_pointer: bool) {
        self.point_of_interest.push(PointOfInterest {
            x: fastfloor(x),
            y: fastfloor(y),
            z: fastfloor(z),
            mouse_pointer,
        });
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.invalidateOccludedSquaresMaskForSeenRooms
    pub fn invalidate_occluded_squares_mask_for_seen_rooms(
        &mut self,
        chunk: usize,
        player_index: usize,
        level: i32,
    ) {
        if let Some(d) = self.get_data_for_level(chunk, level) {
            for wall in &mut d.all_walls {
                wall.occluded_squares_mask_for_seen_rooms[player_index] = 0;
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.invalidateAll
    pub fn invalidate_all(&mut self, env: &Env, chunk: usize) {
        let (c_min, c_max) = {
            let c = &env.st.chunks[chunk];
            (c.get_min_level(), c.get_max_level())
        };
        for z in c_min..=c_max {
            if let Some(d) = self.chunk_state(chunk).level_data.get_mut(&z) {
                d.adjacent_chunk_loaded_counter = 0;
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.removeFromWorld (and `ChunkLevelData.removeFromWorld`)
    pub fn remove_from_world(&mut self, chunk: usize) {
        for d in self.chunk_state(chunk).level_data.values_mut() {
            d.adjacent_chunk_loaded_counter = 0;
            d.exterior_walls.clear();
            d.all_walls.clear();
            d.square_flags = [[0; 64]; 4];
            d.occluding_squares = [0; 4];
            d.orphan_structures.reset_for_store();
            d.has_cutaway_north_walls_on_west_edge = false;
            d.has_cutaway_north_walls_on_east_edge = false;
            d.has_cutaway_west_walls_on_north_edge = false;
            d.has_cutaway_west_walls_on_south_edge = false;
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelData.calculateOccludingSquares: marks in `occluded_grid`
    /// the highest level of a rendered square over each grid cell and returns whether the level's occluding squares
    /// changed.
    pub fn calculate_occluding_squares(
        &mut self,
        env: &Env,
        chunk: usize,
        level: i32,
        player_index: usize,
        occluded: (i32, i32, i32, i32),
        occluded_grid: &mut [i32],
    ) -> bool {
        let (occluded_x1, occluded_y1, occluded_x2, occluded_y2) = occluded;
        let occluded_width = occluded_x2 - occluded_x1 + 1;
        let (wx, wy) = (env.st.chunks[chunk].wx, env.st.chunks[chunk].wy);
        let old = self
            .get_data_for_level(chunk, level)
            .map_or(0, |d| d.occluding_squares[player_index]);
        let mut now: i64 = 0;
        let squares = env.st.chunks[chunk].get_squares_for_level(level);
        for i in 0..64usize {
            let Some(square) = squares.get(i).and_then(|s| s.as_deref()) else {
                continue;
            };
            let zero_x = square.x - square.z * 3 - occluded_x1;
            let zero_y = square.y - square.z * 3 - occluded_y1;
            if zero_x >= 0
                && zero_y >= 0
                && zero_x <= occluded_x2 - occluded_x1
                && zero_y <= occluded_y2 - occluded_y1
                && self.level_data(chunk, level).is_some_and(|d| {
                    d.should_render_square(player_index, wx, wy, (square.x, square.y, square.z))
                })
                && (vision_matrix_bit(square.vision_matrix, 0, 0, -1)
                    || env.st.chunks[chunk]
                        .get_grid_square(i as i32 % 8, i as i32 / 8, square.z - 1)
                        .is_none())
            {
                let zero_index = (zero_x + zero_y * occluded_width) as usize;
                occluded_grid[zero_index] = occluded_grid[zero_index].max(square.z);
                let (x, y) = (i as i32 % 8, i as i32 / 8);
                let bit = 1i32.wrapping_shl((x + y * 8) as u32);
                now |= i64::from(bit);
            }
        }
        if let Some(d) = self.get_data_for_level(chunk, level) {
            d.occluding_squares[player_index] = now;
        }
        now != old
    }

    /// zombie.iso.fboRenderChunk.FBORenderCell.prepareChunksForUpdating (prepareChunkForUpdating): for the dirty
    /// levels the renderer is about to redraw, which squares it will draw (`squareFlags`), by
    /// `FBORenderCutaways.shouldRenderBuildingSquare`. PLACEHOLDER: the renderer's own condition that the square has
    /// light info (native lighting) is taken as true.
    pub fn prepare_chunks_for_updating(
        &mut self,
        env: &Env,
        player_index: usize,
        on_screen_chunks: &[usize],
    ) {
        let zoom = env.frame.zoom;
        for &chunk in on_screen_chunks {
            let (c_min, c_max) = {
                let c = &env.st.chunks[chunk];
                (c.get_min_level(), c.get_max_level())
            };
            for z in c_min..=c_max {
                let rl = self.render_levels(chunk, player_index);
                if z == rl.get_min_level(z, c_min) && rl.is_on_screen(z) && rl.is_dirty(z, zoom) {
                    let (min_level, max_level) =
                        (rl.get_min_level(z, c_min), rl.get_max_level(z, c_max));
                    for z2 in min_level..=max_level {
                        for y in 0..8 {
                            for x in 0..8 {
                                let pos = env.chunk_sq(chunk, x, y, z2).map(|s| (s.x, s.y, s.z));
                                let render = match pos {
                                    Some(p) => {
                                        self.should_render_building_square(env, player_index, p)
                                    }
                                    None => false,
                                };
                                if let Some(d) = self.get_data_for_level(chunk, z2) {
                                    d.square_flags[player_index][(x + y * 8) as usize] = if render {
                                        CLDSF_SHOULD_RENDER
                                    } else {
                                        CLDSF_NONE
                                    };
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// One frame of the cutaway as zombie.iso.fboRenderChunk.FBORenderCell.renderTilesInternal runs it for the player
    /// of `env.frame.player_index` (the player's square, camera and clock are in `env`): points of interest, buildings
    /// to collapse, hidden levels, player room, cutaway rooms, exterior walls, sloped surfaces, occluded rooms, the
    /// renderer's prepareChunksForUpdating and, when anything forced it, doCutawayVisitSquares. `on_screen_chunks` are
    /// the chunk handles of the chunks on screen, in the renderer's order. Afterwards a square's cutaway flag is
    /// `env.sq(x, y, z)?.get_player_cutaway_flag(player_index, env.current_time_millis, env.fbo_render_chunk)`
    /// (bit 1: north wall cut away, bit 2: west wall).
    pub fn run_frame(&mut self, env: &mut Env, on_screen_chunks: &[usize]) -> FrameResult {
        let pi = env.frame.player_index;
        let mut r = FrameResult::default();
        let mut force = false;
        self.calculate_points_of_interest(env);
        r.buildings_changed = self.calculate_buildings_to_collapse(env);
        r.hidden_levels_changed = self.check_hidden_building_levels(env);
        force |= r.buildings_changed;
        force |= r.hidden_levels_changed;
        force |= env.players[pi].is_some_and(|p| p.dirty_recalc_grid_stack);
        if force {
            self.square_changed(env);
        }
        r.player_room_changed = self.check_player_room(env, pi);
        r.cutaway_rooms_changed = env.set_cutaway_rooms_for_player();
        r.exterior_walls_changed = self.check_exterior_walls(env, on_screen_chunks);
        r.sloped_surfaces_changed = self.check_sloped_surfaces(env, on_screen_chunks);
        force |= r.player_room_changed
            | r.cutaway_rooms_changed
            | r.exterior_walls_changed
            | r.sloped_surfaces_changed;
        if force {
            self.square_changed(env);
        }
        r.occluded_rooms_changed = self.check_occluded_rooms(env, pi, on_screen_chunks);
        force |= r.occluded_rooms_changed;
        self.prepare_chunks_for_updating(env, pi, on_screen_chunks);
        if force {
            self.do_cutaway_visit_squares(env, pi, on_screen_chunks);
        }
        env.cell.player_cutaways_dirty[pi] = false;
        r.force = force;
        r
    }

    // ---- ChunkLevelsData: the walls, sloped surfaces and orphan structures of a chunk's levels ----

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.recreateLevel
    pub fn recreate_level(&mut self, env: &mut Env, chunk: usize, level: i32) {
        self.recreate_level_exterior_walls(env, chunk, level);
        self.recreate_level_all_walls(env, chunk, level);
        self.recreate_level_sloped_surfaces(env, chunk, level);
        if level > 0 {
            self.calculate_orphan_structures(env, chunk, level);
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.OrphanStructures.calculate
    pub fn calculate_orphan_structures(&mut self, env: &Env, chunk: usize, level: i32) {
        let (c_min, c_max) = {
            let c = &env.st.chunks[chunk];
            (c.get_min_level(), c.get_max_level())
        };
        let mut has = false;
        let mut mask = 0u64;
        if level >= c_min && level <= c_max {
            let squares = env.st.chunks[chunk].get_squares_for_level(level);
            for (i, s) in squares.iter().enumerate() {
                if let Some(s) = s.as_deref() {
                    if self.calculate_orphan_structure_square(env, s) {
                        has = true;
                        mask |= 1u64 << i;
                    }
                }
            }
        }
        if let Some(d) = self.get_data_for_level(chunk, level) {
            let os = &mut d.orphan_structures;
            os.player_in_range = [PlayerInRange::Unset; 4];
            os.has_orphan_structures = has;
            os.is_orphan_structure_square = mask;
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.OrphanStructures.calculateOrphanStructureSquare
    fn calculate_orphan_structure_square(&self, env: &Env, square: &IsoGridSquare) -> bool {
        let mut square_building = env.building_of(square);
        if square_building.is_none() {
            square_building = square.roof_hide_building;
            if square_building.is_some_and(|b| env.building_entirely_empty_outside(b)) {
                return true;
            }
        }
        let mut drop_z = square.z - 1;
        while drop_z >= 0 && square_building.is_none() {
            if let Some(test) = env.sq(square.x, square.y, drop_z) {
                square_building = env.building_of(test).or(test.roof_hide_building);
            }
            drop_z -= 1;
        }
        if square_building.is_some() {
            return false;
        }
        if env.associated_building(square).is_some() {
            return false;
        }
        if self.is_player_built_square(env, square) {
            return true;
        }
        for dir in [IsoDirections::N, IsoDirections::W] {
            if let Some(adj) = env.sq(square.x + dir.dx(), square.y + dir.dy(), square.z) {
                if env.building_of(adj).is_none() {
                    if self.is_player_built_square(env, adj) {
                        return true;
                    }
                    if env.has_stairs_below(adj) {
                        return true;
                    }
                }
            }
        }
        if square.has(F::WallSE) {
            let dir = IsoDirections::NW;
            if let Some(adj) = env.sq(square.x + dir.dx(), square.y + dir.dy(), square.z) {
                if env.building_of(adj).is_none() {
                    if self.is_player_built_square(env, adj) {
                        return true;
                    }
                    if env.has_stairs_below(adj) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.OrphanStructures.isPlayerBuiltSquare
    fn is_player_built_square(&self, env: &Env, square: &IsoGridSquare) -> bool {
        env.has_player_built_floor(square)
            || square.has_stairs()
            || square.get_stair_pillar(env.sm).is_some()
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.OrphanStructures.isOrphanStructureSquare of the orphan structures of
    /// `owner_chunk`'s level `level`.
    fn is_orphan_structure_square(
        &mut self,
        env: &Env,
        owner_chunk: usize,
        level: i32,
        square: Option<Sq>,
    ) -> bool {
        let Some(sq) = square else { return false };
        let Some(chunk) = env.chunk_for_tile(env.frame.player_index, sq.0, sq.1) else {
            return false;
        };
        if chunk != owner_chunk {
            let lvl = sq.2;
            if env.st.chunks[chunk].is_valid_level(lvl) {
                let c_counter = env.st.chunks[chunk].adjacent_chunk_loaded_counter;
                let stale = self.get_data_for_level(chunk, lvl).is_some_and(|d| {
                    d.orphan_structures.adjacent_chunk_loaded_counter != c_counter
                });
                if stale {
                    if let Some(d) = self.get_data_for_level(chunk, lvl) {
                        d.orphan_structures.adjacent_chunk_loaded_counter = c_counter;
                    }
                    self.calculate_orphan_structures(env, chunk, lvl);
                }
                self.is_orphan_structure_square(env, chunk, lvl, square)
            } else {
                false
            }
        } else {
            let lx = sq.0 - env.st.chunks[chunk].wx * 8;
            let ly = sq.1 - env.st.chunks[chunk].wy * 8;
            let index = lx + ly * 8;
            let _ = level;
            self.get_data_for_level(owner_chunk, level)
                .is_some_and(|d| {
                    d.orphan_structures.is_orphan_structure_square & (1u64 << index) != 0
                })
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.OrphanStructures.isAdjacentToOrphanStructure
    fn is_adjacent_to_orphan_structure(
        &mut self,
        env: &Env,
        owner_chunk: usize,
        level: i32,
        square: Sq,
    ) -> bool {
        for dir in DIRECTIONS {
            let adj = env
                .sq(square.0 + dir.dx(), square.1 + dir.dy(), square.2)
                .map(|s| (s.x, s.y, s.z));
            if self.is_orphan_structure_square(env, owner_chunk, level, adj) {
                return true;
            }
        }
        false
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.isAdjacentToRoom
    fn is_adjacent_to_room(&self, env: &Env, square: &IsoGridSquare, dir: IsoDirections) -> bool {
        let adj = env.sq(square.x + dir.dx(), square.y + dir.dy(), square.z);
        let adj_free = match adj {
            None => true,
            Some(a) => {
                env.building_of(a).is_none()
                    && a.roof_hide_building.is_none()
                    && !self.has_room_below(env, a)
            }
        };
        if adj_free {
            FboRenderCutaways::room_of(square).is_some()
                || square.roof_hide_building.is_some()
                || self.has_room_below(env, square)
        } else {
            true
        }
    }

    fn room_of(s: &IsoGridSquare) -> Option<usize> {
        Env::room_of(s)
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.hasRoomBelow
    fn has_room_below(&self, env: &Env, square: &IsoGridSquare) -> bool {
        let Some(chunk) = env.chunk_for_tile(env.frame.player_index, square.x, square.y) else {
            return false;
        };
        if square.z == 0 {
            return false;
        }
        let min_level = env.st.chunks[chunk].get_min_level();
        let mut z = square.z - 1;
        while z >= min_level {
            if let Some(below) = env.sq(square.x, square.y, z) {
                if env.building_of(below).is_some() || below.roof_hide_building.is_some() {
                    return true;
                }
            }
            z -= 1;
        }
        false
    }

    /// The runs of the walls of a level, shared by the exterior and the all walls: for each row (north walls) and each
    /// column (west walls) the squares where `wall_like(square, north)` holds are joined into walls.
    fn collect_walls(
        &self,
        env: &Env,
        chunk: usize,
        level: i32,
        wall_like: &dyn Fn(&Self, &Env, &IsoGridSquare, bool) -> bool,
        with_rooms: bool,
        out: &mut Vec<CutawayWall>,
    ) {
        let c = &env.st.chunks[chunk];
        let (c_wx, c_wy) = (c.wx, c.wy);
        if !(level >= c.get_min_level() && level <= c.get_max_level()) {
            return;
        }
        let squares = c.get_squares_for_level(level);
        let at = |x: i32, y: i32| squares[(x + y * 8) as usize].as_deref();
        for y in 0..8 {
            let mut wall: Option<CutawayWall> = None;
            for x in 0..8 {
                let square = at(x, y);
                if let Some(s) = square.filter(|s| wall_like(self, env, s, true)) {
                    if wall.is_none() {
                        wall = Some(CutawayWall::new(chunk, level, s.x, s.y));
                    }
                } else if let Some(mut w) = wall.take() {
                    w.x2 = c_wx * 8 + x;
                    w.y2 = c_wy * 8 + y;
                    if with_rooms {
                        w.calculate_occluded_rooms(env);
                    }
                    out.push(w);
                }
            }
            if let Some(mut w) = wall.take() {
                w.x2 = c_wx * 8 + 8;
                w.y2 = c_wy * 8 + y;
                if with_rooms {
                    w.calculate_occluded_rooms(env);
                }
                out.push(w);
            }
        }
        for x in 0..8 {
            let mut wall: Option<CutawayWall> = None;
            for y in 0..8 {
                let square = at(x, y);
                if let Some(s) = square.filter(|s| wall_like(self, env, s, false)) {
                    if wall.is_none() {
                        wall = Some(CutawayWall::new(chunk, level, s.x, s.y));
                    }
                } else if let Some(mut w) = wall.take() {
                    w.x2 = c_wx * 8 + x;
                    w.y2 = c_wy * 8 + y;
                    if with_rooms {
                        w.calculate_occluded_rooms(env);
                    }
                    out.push(w);
                }
            }
            if let Some(mut w) = wall.take() {
                w.x2 = c_wx * 8 + x;
                w.y2 = c_wy * 8 + 8;
                if with_rooms {
                    w.calculate_occluded_rooms(env);
                }
                out.push(w);
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.recreateLevel_ExteriorWalls
    pub fn recreate_level_exterior_walls(&mut self, env: &mut Env, chunk: usize, level: i32) {
        let old = self
            .get_data_for_level(chunk, level)
            .map(|d| std::mem::take(&mut d.exterior_walls))
            .unwrap_or_default();
        self.clear_player_cutaway_flags(env, chunk, level, &old);
        let mut walls = Vec::new();
        let like = |this: &Self, env: &Env, s: &IsoGridSquare, north: bool| -> bool {
            if north {
                s.get_wall(env.sm, true).is_some()
                    && (s.has(F::WallN)
                        || s.has(F::WallNW)
                        || s.has(F::DoorWallN)
                        || s.has(F::WindowN))
                    && !this.is_adjacent_to_room(env, s, IsoDirections::N)
            } else {
                s.get_wall(env.sm, false).is_some()
                    && (s.has(F::WallW)
                        || s.has(F::WallNW)
                        || s.has(F::DoorWallW)
                        || s.has(F::WindowW))
                    && !this.is_adjacent_to_room(env, s, IsoDirections::W)
            }
        };
        self.collect_walls(env, chunk, level, &like, false, &mut walls);
        if let Some(d) = self.get_data_for_level(chunk, level) {
            d.exterior_walls = walls;
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.recreateLevel_AllWalls
    pub fn recreate_level_all_walls(&mut self, env: &mut Env, chunk: usize, level: i32) {
        let old = self
            .get_data_for_level(chunk, level)
            .map(|d| std::mem::take(&mut d.all_walls))
            .unwrap_or_default();
        self.clear_player_cutaway_flags(env, chunk, level, &old);
        let mut walls = Vec::new();
        let like = |_this: &Self, env: &Env, s: &IsoGridSquare, north: bool| -> bool {
            let mut wall_like = if north {
                (s.get_wall(env.sm, true).is_some() || s.has(F::WindowN))
                    && (s.has(F::WallN)
                        || s.has(F::WallNW)
                        || s.has(F::DoorWallN)
                        || s.has(F::WindowN))
            } else {
                (s.get_wall(env.sm, false).is_some() || s.has(F::WindowW))
                    && (s.has(F::WallW)
                        || s.has(F::WallNW)
                        || s.has(F::DoorWallW)
                        || s.has(F::WindowW))
            };
            if !wall_like {
                wall_like |= matches!(s.get_garage_door(env.sm, env.alias, north), Ok(Some(_)));
            }
            wall_like
        };
        self.collect_walls(env, chunk, level, &like, true, &mut walls);
        if let Some(d) = self.get_data_for_level(chunk, level) {
            d.all_walls = walls;
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.recreateLevel_SlopedSurfaces
    pub fn recreate_level_sloped_surfaces(&mut self, env: &mut Env, chunk: usize, level: i32) {
        let old = self
            .get_data_for_level(chunk, level)
            .map(|d| std::mem::take(&mut d.sloped_surfaces))
            .unwrap_or_default();
        self.clear_player_cutaway_flags2(env, chunk, level, &old);
        let mut surfaces: Vec<SlopedSurface> = Vec::new();
        let c = &env.st.chunks[chunk];
        let (c_wx, c_wy) = (c.wx, c.wy);
        if level >= c.get_min_level() && level <= c.get_max_level() {
            let squares = c.get_squares_for_level(level);
            let at = |x: i32, y: i32| squares[(x + y * 8) as usize].as_deref();
            let dir_of = |s: Option<&IsoGridSquare>| {
                s.and_then(|s| s.get_sloped_surface_direction(env.alias))
            };
            let new_surface = |s: &IsoGridSquare| SlopedSurface {
                chunk,
                level,
                x1: s.x,
                y1: s.y,
                x2: 0,
                y2: 0,
                player_in_range: [PlayerInRange::Unset; 4],
            };
            for y in 0..8 {
                let mut cur: Option<SlopedSurface> = None;
                for x in 0..8 {
                    let s = at(x, y);
                    let d = dir_of(s);
                    if d == Some(IsoDirections::W) || d == Some(IsoDirections::E) {
                        if cur.is_none() {
                            cur = s.map(new_surface);
                        }
                    } else if let Some(mut w) = cur.take() {
                        w.x2 = c_wx * 8 + x;
                        w.y2 = c_wy * 8 + y;
                        surfaces.push(w);
                    }
                }
                if let Some(mut w) = cur.take() {
                    w.x2 = c_wx * 8 + 8;
                    w.y2 = c_wy * 8 + y;
                    surfaces.push(w);
                }
            }
            for x in 0..8 {
                let mut cur: Option<SlopedSurface> = None;
                for y in 0..8 {
                    let s = at(x, y);
                    let d = dir_of(s);
                    if d == Some(IsoDirections::N) || d == Some(IsoDirections::S) {
                        if cur.is_none() {
                            cur = s.map(new_surface);
                        }
                    } else if let Some(mut w) = cur.take() {
                        w.x2 = c_wx * 8 + x;
                        w.y2 = c_wy * 8 + y;
                        surfaces.push(w);
                    }
                }
                if let Some(mut w) = cur.take() {
                    w.x2 = c_wx * 8 + x;
                    w.y2 = c_wy * 8 + 8;
                    surfaces.push(w);
                }
            }
        }
        if let Some(d) = self.get_data_for_level(chunk, level) {
            d.sloped_surfaces = surfaces;
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.clearPlayerCutawayFlags
    fn clear_player_cutaway_flags(
        &mut self,
        env: &mut Env,
        chunk: usize,
        level: i32,
        walls: &[CutawayWall],
    ) {
        let mut b_invalidate = 0;
        for wall in walls {
            for player_index in 0..4 {
                if wall.is_player_in_range(player_index, PlayerInRange::True) {
                    wall.set_player_cutaway_flag(env, player_index, false);
                    b_invalidate |= 1 << player_index;
                }
            }
        }
        if b_invalidate != 0 {
            for player_index in 0..4 {
                if b_invalidate & (1 << player_index) != 0 {
                    self.invalidate_level(chunk, player_index, level, 2048);
                }
            }
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCutaways.ChunkLevelsData.clearPlayerCutawayFlags2
    fn clear_player_cutaway_flags2(
        &mut self,
        env: &mut Env,
        chunk: usize,
        level: i32,
        surfaces: &[SlopedSurface],
    ) {
        let mut b_invalidate = 0;
        for s in surfaces {
            for player_index in 0..4 {
                if s.is_player_in_range(player_index, PlayerInRange::True) {
                    s.set_player_cutaway_flag(env, player_index, false);
                    b_invalidate |= 1 << player_index;
                }
            }
        }
        if b_invalidate != 0 {
            for player_index in 0..4 {
                if b_invalidate & (1 << player_index) != 0 {
                    self.invalidate_level(chunk, player_index, level, 2048);
                }
            }
        }
    }
}

/// zombie.iso.IsoGridSquare.getMatrixBit with the offsets of `getVisionMatrix(dx, dy, dz)`
fn vision_matrix_bit(matrix: i32, dx: i32, dy: i32, dz: i32) -> bool {
    let (x, y, z) = (dx + 1, dy + 1, dz + 1);
    (matrix >> (x + y * 3 + z * 9)) & 1 != 0
}

/// An object on a square: the square and the index in its objects.
type ObjRef = (Sq, usize);

/// zombie.iso.objects.IsoDoor.getGarageDoorIndex of an `IsoDoor` or `IsoThumpable` (-1: not a garage door part). A
/// malformed `GarageDoor` property (a NumberFormatException in the original) counts as -1.
fn garage_door_index(env: &Env, o: ObjRef) -> i32 {
    let Some(sq) = env.sq_at(o.0) else { return -1 };
    let Some(obj) = sq.objects.get(o.1) else {
        return -1;
    };
    let Some(sprite) = obj.sprite else { return -1 };
    let Some(v) = env
        .sm
        .sprite(sprite)
        .properties
        .get(env.alias, pt::GARAGE_DOOR)
    else {
        return -1;
    };
    let Some(dd_index) = crate::java::parse_int(v) else {
        return -1;
    };
    if !(1..=6).contains(&dd_index) {
        return -1;
    }
    let open = match &obj.kind {
        ObjectKind::IsoDoor(d) => d.open,
        ObjectKind::IsoThumpable(t) => t.open,
        _ => return -1,
    };
    if !open {
        dd_index
    } else if dd_index >= 4 {
        dd_index - 3
    } else {
        -1
    }
}

/// `north` of an IsoDoor or IsoThumpable
fn garage_door_north(env: &Env, o: ObjRef) -> Option<bool> {
    match &env.sq_at(o.0)?.objects.get(o.1)?.kind {
        ObjectKind::IsoDoor(d) => Some(d.north),
        ObjectKind::IsoThumpable(t) => Some(t.north),
        _ => None,
    }
}

/// zombie.iso.IsoGridSquare.getGarageDoor
fn garage_door_of(env: &Env, square: &IsoGridSquare, b_north: bool) -> Option<ObjRef> {
    let pos = (square.x, square.y, square.z);
    for n in 0..square.objects.len() {
        if garage_door_index(env, (pos, n)) != -1
            && garage_door_north(env, (pos, n)) == Some(b_north)
        {
            return Some((pos, n));
        }
    }
    None
}

/// The special object of a square of the same kind (door or thumpable) and facing as `o` that satisfies `ok`.
fn find_garage_door_part(env: &Env, at: Sq, o: ObjRef, ok: &dyn Fn(i32) -> bool) -> Option<ObjRef> {
    let sq = env.sq_at(at)?;
    let north = garage_door_north(env, o)?;
    let is_door = matches!(
        env.sq_at(o.0)?.objects.get(o.1)?.kind,
        ObjectKind::IsoDoor(_)
    );
    for (i, obj) in sq.objects.iter().enumerate() {
        if !obj.special {
            continue;
        }
        let same_kind = match &obj.kind {
            ObjectKind::IsoDoor(d) => is_door && d.north == north,
            ObjectKind::IsoThumpable(t) => !is_door && t.north == north,
            _ => false,
        };
        if same_kind && ok(garage_door_index(env, (at, i))) {
            return Some((at, i));
        }
    }
    None
}

/// zombie.iso.objects.IsoDoor.getGarageDoorPrev
fn garage_door_prev(env: &Env, o: ObjRef) -> Option<ObjRef> {
    let index = garage_door_index(env, o);
    if index == -1 || index == 1 {
        return None;
    }
    let north = garage_door_north(env, o)?;
    let (x, y, z) = o.0;
    let at = (x - i32::from(north), y + i32::from(!north), z);
    find_garage_door_part(env, at, o, &|i| i <= index)
}

/// zombie.iso.objects.IsoDoor.getGarageDoorNext
fn garage_door_next(env: &Env, o: ObjRef) -> Option<ObjRef> {
    let index = garage_door_index(env, o);
    if index == -1 || index == 3 {
        return None;
    }
    let north = garage_door_north(env, o)?;
    let (x, y, z) = o.0;
    let at = (x + i32::from(north), y - i32::from(!north), z);
    find_garage_door_part(env, at, o, &|i| i >= index)
}

/// The first and last part of the garage door `door` belongs to (the two `while` loops of `isCutawayDueToPeeking`).
fn garage_door_ends(env: &Env, door: ObjRef) -> (ObjRef, ObjRef) {
    let mut first = door;
    while let Some(prev) = garage_door_prev(env, first) {
        first = prev;
    }
    let mut last = door;
    while let Some(next) = garage_door_next(env, last) {
        last = next;
    }
    (first, last)
}
