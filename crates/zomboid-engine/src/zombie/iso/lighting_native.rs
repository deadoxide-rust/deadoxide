//! The visibility half of `Lighting64.dll` (the native library behind `zombie.iso.LightingJNI`), ported from the
//! disassembly of the player's DLL: per square of the loaded window, can the local player see it (`seen`, `canSee`,
//! `couldSee`)?
//!
//! The DLL keeps its own copy of the squares (fed by `LightingJNI.updateChunk`: vision matrix, stairs flag, room id and
//! the curtains, doors, thumpables and windows of the square) and runs its own line of sight over it. This module holds
//! that copy ([`LightingState`]) and the update pass. Every address below is in `Lighting64.dll` of the Steam build
//! 25485521 (image base 0x180000000). Z values are the ones the DLL sees: the level plus 32.
//!
//! The rest of the DLL (colours, light propagation, vertex colours, exterior flood) is not ported: slices B and C.
use std::collections::{BTreeSet, HashMap};

use crate::zombie::core::math::pz_math::fastfloor;

/// Level offset of `LightingJNI`: the DLL sees `z + 32`.
pub const LEVEL_OFFSET: i32 = 32;

/// `LosUtil.TestResults` ordinals as the DLL returns them (`testVisionAdjacent` result).
pub const CLEAR: u8 = 0;
pub const CLEAR_THROUGH_OPEN_DOOR: u8 = 1;
pub const CLEAR_THROUGH_WINDOW: u8 = 2;
pub const BLOCKED: u8 = 3;
pub const CLEAR_THROUGH_CLOSED_DOOR: u8 = 4;

/// LOS cache size of `LosUtil` (200 x 200 x 32), `memset` size 0x138800 at 0x180009d65.
const SIZE_X: i32 = 200;
const SIZE_Y: i32 = 200;
const SIZE_Z: i32 = 32;

pub type Key = (i32, i32, i32);

/// Kinds of the object records `squareAddCurtain/Door/Thumpable/Window` create (field +8).
pub const OBJ_CURTAIN: u8 = 0;
pub const OBJ_DOOR: u8 = 1;
pub const OBJ_THUMPABLE: u8 = 2;
pub const OBJ_WINDOW: u8 = 3;

/// An object record of the DLL (`squareAddCurtain` 0x180015...: field +0 owner square, +8 kind, +0xc flags).
/// Flags: curtain `wnes | (2 if wnes & 0x28) | (1 if open)` (W 4, N 8, E 16, S 32); door `2 north | 1 open | 4 trans`;
/// thumpable `2 north | 1 open | 4 isDoor | 8 doorTrans`; window `2 north | 1 open | 4 opaque`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisObject {
    pub kind: u8,
    pub flags: u16,
    pub owner: Key,
}

/// A square of the DLL's copy (`squareSet`): what the vision path reads.
#[derive(Clone, Debug, Default)]
pub struct VisSquare {
    pub x: i32,
    pub y: i32,
    /// level + 32
    pub z: i32,
    /// `IsoGridSquare.visionMatrix` (+0x78)
    pub vision_matrix: u32,
    /// the `1 << 27 + player` bit of the fed vision matrix (byte +0x1d bit 4): the square was seen before
    pub seen_fed: bool,
    /// `hasElevatedFloor` (byte +0x1d bit 3)
    pub elevated: bool,
    /// room id (+0x88), -1 without a room
    pub room_id: i64,
    pub objects: Vec<VisObject>,
    /// the published flag byte: bit 0 seen, bit 1 canSee, bit 2 couldSee
    pub flags: u8,
    /// `fVar24` of 0x1800041a0 (array +0x38 of the level bank): 1.0 when the square is seen (or in view), 0.0 when not.
    /// Left as it was when the vision pass returns early (see-all, no player square).
    pub target: f32,
    /// colour half inputs (`squareSet` / `squareSetLightTransmission`), see `lighting_colour`
    pub colour: ColourInputs,
}

/// What `LightingJNI.updateChunk` hands the library besides the vision inputs: byte +0x1c (the eight
/// `testVisionAdjacent != Blocked` bits, permuted: bit 0 W, 1 N, 2 E, 3 S, 4 NW, 5 NE, 6 SE, 7 SW), byte +0x1d bits
/// 0 canGoUp, 1 canGoDown, 2 openAir, the fed `lightLevel` (+0x18) and the four light-transmission records
/// (W, N, E, S: r, g, b, intensity, 0 at +0xa8, +0xbc, +0xd0, +0xe4).
#[derive(Clone, Debug, Default)]
pub struct ColourInputs {
    pub vision_unblocked: u8,
    pub can_go_up: bool,
    pub can_go_down: bool,
    pub open_air: bool,
    pub light_level: i32,
    pub transmission: [[f32; 5]; 4],
}

impl VisSquare {
    pub fn key(&self) -> Key {
        (self.x, self.y, self.z)
    }
}

/// The player record `playerSet` fills (0x180014af0): +0x10 x, +0x14 y, +0x18 z (level + 32), +0x1c/+0x20 look,
/// +0x24 flag, +0x25 reanimated, +0x2c perception distance, +0x30 fatigue, +0x34 vision cone.
#[derive(Clone, Copy, Debug, Default)]
pub struct VisPlayer {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub look_x: f32,
    pub look_y: f32,
    pub see_all: bool,
    pub reanimated: bool,
    pub fatigue: f32,
    pub perception_distance: f32,
    pub cone: f32,
}

/// One player's state of the DLL (the object at `0x18008fe20 + 8 * player`).
pub struct LightingState {
    /// tiles: `chunkMap.getWorldXMin() * 8` (state +4, +8) and the grid width in tiles (state +0xc, +0x10)
    pub xmin: i32,
    pub ymin: i32,
    pub width: i32,
    pub squares: HashMap<Key, VisSquare>,
    pub player: VisPlayer,
    /// the visible-rooms set (state +0x140118)
    pub visible_rooms: BTreeSet<i64>,
    /// `LosUtil` cache of this player (state +0xda, 0x138800 bytes)
    cache: Vec<u8>,
    /// floor of the player's position at the last update (state +0x1388dc..e4)
    last_pos: (i32, i32, i32),
    /// state +0x1388da: the cache must be cleared
    pub cache_cleared: bool,
    zmin: i32,
    zmax: i32,
}

/// 0x18000d3c0: float -> int the way `PZMath.fastfloor` does.
fn d3c0(v: f32) -> i32 {
    fastfloor(v)
}

impl LightingState {
    pub fn new(xmin_chunk: i32, ymin_chunk: i32, width_chunks: i32) -> Self {
        LightingState {
            xmin: xmin_chunk * 8,
            ymin: ymin_chunk * 8,
            width: width_chunks * 8,
            squares: HashMap::new(),
            player: VisPlayer::default(),
            visible_rooms: BTreeSet::new(),
            cache: vec![0; (SIZE_X * SIZE_Y * SIZE_Z) as usize],
            last_pos: (0, 0, 0),
            cache_cleared: true,
            zmin: i32::MAX,
            zmax: i32::MIN,
        }
    }

    /// `squareSet` + `squareEndUpdate`: the square replaces the one of the same position. The published flag byte
    /// is not part of the feed: a chunk the pass has not processed yet starts from the fed seen bit
    /// (0x180009f4c.. / 0x18000a061: byte +0x1d bit 4), and from then on the previous result stays (the pass
    /// copies the published bit 0 for a chunk already marked at 0x18000ab01).
    pub fn set_square(&mut self, mut s: VisSquare) {
        self.zmin = self.zmin.min(s.z);
        self.zmax = self.zmax.max(s.z);
        s.flags = match self.squares.get(&s.key()) {
            Some(old) => old.flags,
            None => u8::from(s.seen_fed),
        };
        self.squares.insert(s.key(), s);
    }

    /// `squareSetNull`
    pub fn set_null(&mut self, x: i32, y: i32, z: i32) {
        self.squares.remove(&(x, y, z));
    }

    /// 0x18000d440: the square at world (x, y, z) when inside the window.
    fn get(&self, x: i32, y: i32, z: i32) -> Option<&VisSquare> {
        if x < self.xmin
            || y < self.ymin
            || x >= self.xmin + self.width
            || y >= self.ymin + self.width
        {
            return None;
        }
        self.squares.get(&(x, y, z))
    }

    /// The flag byte (seen 1, canSee 2, couldSee 4) the library publishes for the square (`getSquareLighting`).
    pub fn vis_flags(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        self.get(x, y, z).map(|s| s.flags)
    }

    /// The flag bytes of this pass, apart from the state: what the main thread reads (`getSquareLighting`) while
    /// `zombie.iso.LightingThread` runs the next pass on the state.
    pub fn vis_snapshot(&self) -> VisSnapshot {
        VisSnapshot {
            xmin: self.xmin,
            ymin: self.ymin,
            width: self.width,
            flags: self.squares.iter().map(|(k, s)| (*k, s.flags)).collect(),
        }
    }

    /// 0x180003310: `TestVision` of one object record seen from `a` into `b`. 0 no effect, 1 blocked, 2 unblocked.
    fn object_test_vision(o: &VisObject, a: &VisSquare, b: &VisSquare) -> u8 {
        let w = o.flags as i32;
        let north = w & 2 != 0;
        let open = w & 1 != 0;
        let at_owner = a.key() == o.owner;
        if b.z != a.z {
            return 0;
        }
        match o.kind {
            OBJ_CURTAIN => {
                // the sides of the square the curtain hangs on: W/N from the owner square, E/S from the neighbour
                let c = if at_owner {
                    w & 4 != 0 || w & 8 != 0
                } else {
                    w & 0x10 != 0 || w & 0x20 != 0
                };
                if c {
                    let cross = if north { b.y < a.y } else { b.x < a.x };
                    if !cross || open {
                        0
                    } else {
                        1
                    }
                } else {
                    let cross = if north { b.y > a.y } else { b.x > a.x };
                    if cross && !open {
                        1
                    } else {
                        0
                    }
                }
            }
            OBJ_DOOR => {
                // an open door stands along the other edge
                let n = if open { !north } else { north };
                let cross = Self::cross(at_owner, n, a, b);
                if !cross {
                    0
                } else if w & 4 != 0 {
                    2
                } else {
                    1
                }
            }
            OBJ_THUMPABLE => {
                if w & 8 != 0 {
                    return 0;
                }
                let n = if open { !north } else { north };
                u8::from(Self::cross(at_owner, n, a, b))
            }
            OBJ_WINDOW => {
                if !Self::cross(at_owner, north, a, b) {
                    0
                } else if w & 4 != 0 {
                    1
                } else {
                    2
                }
            }
            _ => 0,
        }
    }

    /// the edge test of doors, thumpables and windows: towards lower coordinates from the owner square, towards higher
    /// ones into it
    fn cross(at_owner: bool, north: bool, a: &VisSquare, b: &VisSquare) -> bool {
        if at_owner {
            if north {
                b.y < a.y
            } else {
                b.x < a.x
            }
        } else if north {
            b.y > a.y
        } else {
            b.x > a.x
        }
    }

    /// 0x1800046b0 (`IsoGridSquare.DoDiagnalCheck`)
    fn do_diagonal_check(&self, a: Key, dx: i32, dy: i32, dz: i32, ignore_doors: bool) -> u8 {
        let r1 = self.test_vision_adjacent(a, dx, 0, dz, false, ignore_doors);
        if r1 == BLOCKED {
            return BLOCKED;
        }
        let r2 = self.test_vision_adjacent(a, 0, dy, dz, false, ignore_doors);
        if r2 == BLOCKED {
            return BLOCKED;
        }
        if r1 == CLEAR_THROUGH_WINDOW || r2 == CLEAR_THROUGH_WINDOW {
            return CLEAR_THROUGH_WINDOW;
        }
        self.test_vision_adjacent(a, dx, dy, dz, false, ignore_doors)
    }

    /// 0x1800060e0 (`IsoGridSquare.testVisionAdjacent`, client side: the diagonal is also checked from the far side).
    pub fn test_vision_adjacent(
        &self,
        start: Key,
        dx: i32,
        dy: i32,
        dz: i32,
        special_diag: bool,
        ignore_doors: bool,
    ) -> u8 {
        if !(-1..=1).contains(&dx) || !(-1..=1).contains(&dy) {
            return BLOCKED;
        }
        let mut a = start;
        let mut dz = dz;
        // 0x180006133..: stairs substitute the square or the level
        let mut try_diag = true;
        loop {
            if !(-1..=1).contains(&dz) {
                return BLOCKED;
            }
            let Some(sq) = self.squares.get(&a) else {
                return BLOCKED;
            };
            if sq.elevated && dz == 1 {
                if dx == 0 && dy == 0 {
                    try_diag = false;
                } else if let Some(n) = self.get(sq.x, sq.y, sq.z + 1) {
                    a = n.key();
                    dz = 0;
                    continue;
                }
            } else if dz == -1 {
                if dx == 0 && dy == 0 {
                    try_diag = false;
                } else if self
                    .get(sq.x + dx, sq.y + dy, sq.z - 1)
                    .is_some_and(|n| n.elevated)
                {
                    dz = 0;
                    continue;
                }
            }
            break;
        }
        let sq = &self.squares[&a];
        // 0x1800061bf: the diagonal
        if try_diag && dx != 0 && dy != 0 && special_diag {
            let mut r = self.do_diagonal_check(a, dx, dy, dz, ignore_doors);
            if r <= CLEAR_THROUGH_WINDOW || r == CLEAR_THROUGH_CLOSED_DOOR {
                if let Some(n) = self.get(sq.x + dx, sq.y + dy, sq.z + dz) {
                    r = self.do_diagonal_check(n.key(), -dx, -dy, -dz, ignore_doors);
                }
            }
            return r;
        }
        // 0x180006257: the objects of both squares
        let mut ret = CLEAR;
        if let Some(n) = self.get(sq.x + dx, sq.y + dy, sq.z + dz) {
            if n.z == sq.z {
                for owner in [sq, n] {
                    for o in &owner.objects {
                        match Self::object_test_vision(o, sq, n) {
                            0 => {}
                            2 => match o.kind {
                                OBJ_DOOR => {
                                    ret = if o.flags & 1 != 0 {
                                        CLEAR_THROUGH_OPEN_DOOR
                                    } else {
                                        CLEAR_THROUGH_CLOSED_DOOR
                                    }
                                }
                                OBJ_THUMPABLE => {
                                    if o.flags & 4 != 0 {
                                        ret = CLEAR_THROUGH_OPEN_DOOR;
                                    }
                                }
                                OBJ_WINDOW => ret = CLEAR_THROUGH_WINDOW,
                                _ => {}
                            },
                            1 => match o.kind {
                                OBJ_DOOR => {
                                    if !ignore_doors {
                                        return BLOCKED;
                                    }
                                }
                                OBJ_THUMPABLE => {
                                    if o.flags & 4 != 0 && !ignore_doors {
                                        return BLOCKED;
                                    }
                                }
                                OBJ_CURTAIN | OBJ_WINDOW => return BLOCKED,
                                _ => {}
                            },
                            _ => {}
                        }
                    }
                }
            }
        }
        // 0x1800064bd: the vision matrix
        let idx = dx + 3 * dy + 9 * dz + 13;
        if (sq.vision_matrix >> (idx as u32 & 31)) & 1 != 0 {
            return BLOCKED;
        }
        ret
    }

    /// 0x18000de50 (`LosUtil.lineClearCached`): the cached line of sight from the player's square (x0, y0, z0) to the
    /// square (x1, y1, z1). Returns a `LosUtil.TestResults` ordinal.
    #[allow(clippy::too_many_arguments)]
    pub fn line_clear_cached(
        &mut self,
        x1: i32,
        y1: i32,
        z1: i32,
        x0: i32,
        y0: i32,
        z0: i32,
        ignore_doors: bool,
    ) -> u8 {
        let mut z1 = z1;
        if z1 == z0 - 1 && self.get(x1, y1, z1).is_some_and(|s| s.elevated) {
            z1 = z0;
        }
        let (sx, sy, sz) = (x0, y0, z0);
        let (mut x0, mut y0, mut z0) = (x0, y0, z0);
        let mut dy = y1 - y0;
        let mut dx = x1 - x0;
        let mut dz = z1 - z0;
        let cx = dx + SIZE_X / 2;
        let cy = dy + SIZE_Y / 2;
        let cz = dz + SIZE_Z / 2;
        if !(cx >= 0 && cy >= 0 && cz >= 0 && cx < SIZE_X && cy < SIZE_Y && cz < SIZE_Z) {
            return BLOCKED;
        }
        let ci = |x: i32, y: i32, z: i32| ((x * SIZE_Y + y) * SIZE_Z + z) as usize;
        let cached = self.cache[ci(cx, cy, cz)];
        if cached != 0 {
            return match cached {
                1 => CLEAR,
                2 | 5 => CLEAR_THROUGH_OPEN_DOOR,
                3 => CLEAR_THROUGH_WINDOW,
                _ => BLOCKED,
            };
        }
        let mut propagate: u8 = 1;
        let mut t = 0.5f32;
        let mut t2 = 0.5f32;
        let mut b: Option<Key> = self.get(x0, y0, z0).map(|s| s.key());
        // One step of the three variants: `a` is the square reached, `(px, py, pz)` its cache cell.
        macro_rules! step {
            ($a:expr, $px:expr, $py:expr, $pz:expr) => {{
                let a: Option<Key> = $a;
                if let (Some(ak), Some(bk)) = (a, b) {
                    if propagate != 4
                        && self.test_vision_adjacent(
                            ak,
                            bk.0 - ak.0,
                            bk.1 - ak.1,
                            bk.2 - ak.2,
                            true,
                            ignore_doors,
                        ) == BLOCKED
                    {
                        propagate = 4;
                    }
                }
                let i = ci(
                    $px - sx + SIZE_X / 2,
                    $py - sy + SIZE_Y / 2,
                    $pz - sz + SIZE_Z / 2,
                );
                if self.cache[i] == 0 {
                    self.cache[i] = propagate;
                }
                b = a;
            }};
        }
        if dx.abs() > dy.abs() && dx.abs() > dz.abs() {
            let mut m = dy as f32 / dx as f32;
            let mut m2 = dz as f32 / dx as f32;
            t += y0 as f32;
            t2 += z0 as f32;
            dx = if dx < 0 { -1 } else { 1 };
            m *= dx as f32;
            m2 *= dx as f32;
            while x0 != x1 {
                x0 += dx;
                t += m;
                t2 += m2;
                let (fy, fz) = (fastfloor(t), fastfloor(t2));
                let a = self.get(x0, fy, fz).map(|s| s.key());
                step!(a, x0, fy, fz);
            }
        } else {
            t += x0 as f32;
            if dy.abs() >= dx.abs() && dy.abs() > dz.abs() {
                let mut m = dx as f32 / dy as f32;
                let mut m2 = dz as f32 / dy as f32;
                t2 += z0 as f32;
                dy = if dy < 0 { -1 } else { 1 };
                m *= dy as f32;
                m2 *= dy as f32;
                while y0 != y1 {
                    y0 += dy;
                    t += m;
                    t2 += m2;
                    let (fx, fz) = (fastfloor(t), fastfloor(t2));
                    let a = self.get(fx, y0, fz).map(|s| s.key());
                    step!(a, fx, y0, fz);
                }
            } else {
                let mut m = dx as f32 / dz as f32;
                let mut m2 = dy as f32 / dz as f32;
                t2 += y0 as f32;
                dz = if dz < 0 { -1 } else { 1 };
                m *= dz as f32;
                m2 *= dz as f32;
                while z0 != z1 {
                    z0 += dz;
                    t += m;
                    t2 += m2;
                    let (fx, fy) = (fastfloor(t), fastfloor(t2));
                    let a = self.get(fx, fy, z0).map(|s| s.key());
                    step!(a, fx, fy, z0);
                }
            }
        }
        let i = ci(cx, cy, cz);
        if propagate == 1 {
            self.cache[i] = 1;
            CLEAR
        } else {
            self.cache[i] = propagate;
            BLOCKED
        }
    }

    /// 0x1800041a0: the vision of the player for one square. `psq` is the player's own square.
    fn vision_square(&mut self, key: Key, psq: Option<Key>) {
        let p = self.player;
        let Some(sq) = self.squares.get(&key) else {
            return;
        };
        let (sx, sy, sz) = (sq.x, sq.y, sq.z);
        let room_id = sq.room_id;
        let was_seen = sq.flags & 1 != 0;
        if p.see_all && !p.reanimated {
            if let Some(s) = self.squares.get_mut(&key) {
                s.flags |= 7;
            }
            return;
        }
        if psq.is_none() {
            return;
        }
        // direction from the square to the player, and the player's look, both normalised
        let mut nx = p.x - (sx as f32 + 0.5);
        let mut ny = p.y - (sy as f32 + 0.5);
        let dist = (ny * ny + nx * nx).sqrt();
        if dist == 0.0 {
            nx = 0.0;
            ny = 0.0;
        } else {
            nx /= dist;
            ny /= dist;
        }
        let (mut lx, mut ly) = (p.look_x, p.look_y);
        let len = (ly * ly + lx * lx).sqrt();
        if len == 0.0 {
            lx = 0.0;
            ly = 0.0;
        } else {
            lx /= len;
            ly /= len;
        }
        let mut dot = ny * ly + nx * lx;
        if psq == Some(key) {
            dot = -1.0;
        }
        if (1.0 - p.fatigue) * p.perception_distance > dist {
            dot = -1.0;
        }
        let los = self.line_clear_cached(sx, sy, sz, d3c0(p.x), d3c0(p.y), d3c0(p.z), false);
        let (seen, can_see, could_see);
        if dot > p.cone {
            could_see = los != BLOCKED;
            can_see = false;
            seen = was_seen;
        } else if los != BLOCKED {
            could_see = true;
            can_see = true;
            seen = true;
        } else {
            could_see = false;
            can_see = false;
            seen = was_seen;
        }
        if could_see && room_id != -1 {
            self.visible_rooms.insert(room_id);
        }
        // 0x180004551: `fVar24` is 1.0 unless the square is neither seen before nor seen now (`bVar16 == 0`)
        let target = if seen { 1.0 } else { 0.0 };
        if let Some(s) = self.squares.get_mut(&key) {
            s.flags = u8::from(seen) | (u8::from(can_see) << 1) | (u8::from(could_see) << 2);
            s.target = target;
        }
    }

    /// 0x180009c30 (the vision part): one pass over the grid for the player. Levels ascend; per level the rows
    /// `0..H/2` come first, then `H-1` down to `H/2`; the order decides what the LOS cache holds.
    pub fn update(&mut self, cache_cleared: bool) {
        if self.squares.is_empty() {
            return;
        }
        let p = self.player;
        // 0x180009ce8: clear the cache when asked or when the player's square changed
        let pos = (d3c0(p.x), d3c0(p.y), d3c0(p.z));
        if self.cache_cleared || cache_cleared || self.last_pos != pos {
            self.last_pos = pos;
            self.cache.iter_mut().for_each(|b| *b = 0);
            self.cache_cleared = false;
        }
        self.visible_rooms.clear();
        // the player's square (0x18000cff2: truncated position)
        let psq = self
            .get(p.x as i32, p.y as i32, p.z as i32)
            .map(|s| s.key());
        let w = self.width;
        let h = self.width;
        let (zmin, zmax) = (self.zmin.min(LEVEL_OFFSET), self.zmax.max(LEVEL_OFFSET));
        for z in zmin..=zmax {
            let rows = (0..h / 2).chain((h / 2..h).rev());
            for yi in rows {
                for xi in 0..w {
                    let key = (self.xmin + xi, self.ymin + yi, z);
                    if !self.squares.contains_key(&key) {
                        continue;
                    }
                    self.vision_square(key, psq);
                }
            }
        }
    }
}

/// zombie.iso.LightingJNI.ForcedVis: per forward direction (ordinal of `IsoDirections`), the offsets (dx, dy) from the
/// player's square that count as `canSee` when they are `couldSee` (the squares right in front of the player).
pub const FORCED_VIS: [[i32; 20]; 8] = [
    [
        -1, 0, -1, -1, 0, -1, 1, -1, 1, 0, -2, -2, -1, -2, 0, -2, 1, -2, 2, -2,
    ],
    [
        -1, 1, -1, 0, -1, -1, 0, -1, 1, -1, -2, 0, -2, -1, -2, -2, -1, -2, 0, -2,
    ],
    [
        0, 1, -1, 1, -1, 0, -1, -1, 0, -1, -2, 2, -2, 1, -2, 0, -2, -1, -2, -2,
    ],
    [
        1, 1, 0, 1, -1, 1, -1, 0, -1, -1, 0, 2, -1, 2, -2, 2, -2, 1, -2, 0,
    ],
    [
        1, 0, 1, 1, 0, 1, -1, 1, -1, 0, 2, 2, 1, 2, 0, 2, -1, 2, -2, 2,
    ],
    [-1, 1, 0, 1, 1, 1, 1, 0, 1, -1, 2, 0, 2, 1, 2, 2, 1, 2, 0, 2],
    [
        0, 1, 1, 1, 1, 0, 1, -1, 0, -1, 2, -2, 2, -1, 2, 0, 2, 1, 2, 2,
    ],
    [
        -1, -1, 0, -1, 1, -1, 1, 0, 1, 1, 0, -2, 1, -2, 2, -2, 2, -1, 2, 0,
    ],
];

/// The published flag byte of a square at world (x, y, level + 32), `None` outside the window: a [`LightingState`] or a
/// [`VisSnapshot`] of one of its passes.
pub trait VisFlags {
    fn vis_flags(&self, x: i32, y: i32, z: i32) -> Option<u8>;
}

impl VisFlags for LightingState {
    fn vis_flags(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        LightingState::vis_flags(self, x, y, z)
    }
}

/// The flag bytes of one finished pass ([`LightingState::vis_snapshot`]), with the window they were computed for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisSnapshot {
    pub xmin: i32,
    pub ymin: i32,
    pub width: i32,
    pub flags: HashMap<Key, u8>,
}

impl VisFlags for VisSnapshot {
    fn vis_flags(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        if x < self.xmin
            || y < self.ymin
            || x >= self.xmin + self.width
            || y >= self.ymin + self.width
        {
            return None;
        }
        self.flags.get(&(x, y, z)).copied()
    }
}

/// `IsoGridSquare.isCouldSee` / `isCanSee` of player 0 over a [`LightingState`] (zombie.iso.LightingJNI.JNILighting:
/// `couldSee` is bit 4 of the published byte; `canSee` is bit 2, plus the forced squares right in front of the player).
pub struct LightingVisibility<'a> {
    pub state: &'a dyn VisFlags,
    /// floor of the player's position
    pub player_x: i32,
    pub player_y: i32,
    /// ordinal of `player.getForwardIsoDirection()`
    pub forward_direction: usize,
}

impl crate::zombie::iso::fbo_render_chunk::fbo_render_cutaways::Visibility
    for LightingVisibility<'_>
{
    fn is_could_see(&self, _player: usize, x: i32, y: i32, z: i32) -> bool {
        self.state
            .vis_flags(x, y, z + LEVEL_OFFSET)
            .is_some_and(|f| f & 4 != 0)
    }
    fn is_can_see(&self, _player: usize, x: i32, y: i32, z: i32) -> bool {
        let Some(f) = self.state.vis_flags(x, y, z + LEVEL_OFFSET) else {
            return false;
        };
        if f & 2 != 0 {
            return true;
        }
        if f & 4 == 0 {
            return false;
        }
        let (dx, dy) = (x - self.player_x, y - self.player_y);
        if dx.abs() > 2 || dy.abs() > 2 {
            return false;
        }
        FORCED_VIS[self.forward_direction & 7]
            .as_chunks::<2>()
            .0
            .iter()
            .any(|p| p[0] == dx && p[1] == dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16 x 16 open field of one level (chunks 0..2), no walls or objects.
    fn field() -> LightingState {
        let mut st = LightingState::new(0, 0, 2);
        for y in 0..16 {
            for x in 0..16 {
                st.set_square(VisSquare {
                    x,
                    y,
                    z: LEVEL_OFFSET,
                    room_id: -1,
                    ..VisSquare::default()
                });
            }
        }
        st
    }

    fn look(st: &mut LightingState, lx: f32) {
        // `updatePlayer` of an unremarkable character: perception 3.5, the 144 degree cone
        st.player = VisPlayer {
            x: 8.5,
            y: 8.5,
            z: LEVEL_OFFSET as f32,
            look_x: lx,
            look_y: 0.0,
            perception_distance: 3.5,
            cone: (144.0f32 - 180.0) / 180.0,
            ..VisPlayer::default()
        };
        st.update(false);
    }

    /// 0x1800041a0 keeps the old seen bit (`was_seen`): what the player looked at stays seen after turning away, the
    /// squares behind stay unseen, and the dark target follows the seen bit.
    #[test]
    fn what_was_seen_stays_seen_when_the_player_turns_away() {
        let mut st = field();
        look(&mut st, 1.0);
        let east = st.vis_flags(14, 8, LEVEL_OFFSET).unwrap();
        let west = st.vis_flags(2, 8, LEVEL_OFFSET).unwrap();
        assert_eq!(
            east & 7,
            7,
            "east of a player looking east: seen, canSee, couldSee"
        );
        assert_eq!(west & 1, 0, "behind the player: not seen");
        assert_eq!(west & 4, 4, "behind the player, clear line: couldSee");
        look(&mut st, -1.0);
        let east = st.vis_flags(14, 8, LEVEL_OFFSET).unwrap();
        let west = st.vis_flags(2, 8, LEVEL_OFFSET).unwrap();
        assert_eq!(
            east & 1,
            1,
            "the east stays seen after the player turned west"
        );
        assert_eq!(east & 2, 0, "but it can no longer be seen");
        assert_eq!(west & 7, 7, "the west is seen now");
        assert_eq!(st.squares[&(14, 8, LEVEL_OFFSET)].target, 1.0);
        // a library state built after the turn (what the client did every frame before) never saw the east
        let mut fresh = field();
        look(&mut fresh, -1.0);
        assert_eq!(fresh.vis_flags(14, 8, LEVEL_OFFSET).unwrap() & 1, 0);
        assert_eq!(fresh.squares[&(14, 8, LEVEL_OFFSET)].target, 0.0);
    }

    /// What the main thread reads from a published pass is what the state answers, inside and outside its window, and
    /// it does not follow the state's later passes.
    #[test]
    fn a_published_snapshot_answers_as_its_pass() {
        let mut st = field();
        look(&mut st, 1.0);
        let snap = st.vis_snapshot();
        for y in -2..18 {
            for x in -2..18 {
                for z in [LEVEL_OFFSET, LEVEL_OFFSET + 1] {
                    assert_eq!(
                        VisFlags::vis_flags(&snap, x, y, z),
                        st.vis_flags(x, y, z),
                        "{x},{y},{z}"
                    );
                }
            }
        }
        look(&mut st, -1.0);
        assert_eq!(
            snap.vis_flags(2, 8, LEVEL_OFFSET).map(|f| f & 1),
            Some(0),
            "the west was not seen in that pass"
        );
        assert_eq!(st.vis_flags(2, 8, LEVEL_OFFSET).map(|f| f & 1), Some(1));
    }

    /// A square fed with the seen bit (the chunk's saved `vis` byte, or the client's memory) starts seen.
    #[test]
    fn a_fed_seen_bit_starts_the_square_seen() {
        let mut st = LightingState::new(0, 0, 2);
        for y in 0..16 {
            for x in 0..16 {
                st.set_square(VisSquare {
                    x,
                    y,
                    z: LEVEL_OFFSET,
                    room_id: -1,
                    seen_fed: x == 14 && y == 8,
                    ..VisSquare::default()
                });
            }
        }
        look(&mut st, -1.0);
        assert_eq!(st.vis_flags(14, 8, LEVEL_OFFSET).unwrap() & 1, 1);
        assert_eq!(st.vis_flags(13, 8, LEVEL_OFFSET).unwrap() & 1, 0);
    }
}
