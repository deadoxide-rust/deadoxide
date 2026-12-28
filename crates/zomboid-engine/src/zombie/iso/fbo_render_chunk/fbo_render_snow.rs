//! zombie.iso.fboRenderChunk.FBORenderSnow: which e_newsnow_ground_1 tiles lie on a chunk level's squares for a snow
//! target (`IsoCell.snowFracTarget`). A tile is its number in the tileset.
//!
//! The drawing is `world_ground` of the client. NOT PORTED: getChunkLevel's cache on the chunk and its adjacentChunkLoadedCounter.
use crate::zombie::erosion::utils::noise2d::Noise2D;

const N: u8 = 1;
const E: u8 = 2;
const S: u8 = 4;
const W: u8 = 8;
const SIZE: i32 = 10;

/// zombie.iso.fboRenderChunk.FBORenderSnow.SnowGridTiles
#[derive(Clone, Copy, Debug)]
pub struct SnowGridTiles {
    pub id: i8,
    first: i32,
    step: i32,
    count: i32,
}

impl SnowGridTiles {
    fn get(&self, index: i32) -> u8 {
        (self.first + index * self.step) as u8
    }

    /// SnowGridTiles.getAt: both axes are offset by the meta grid's min X, as in the original.
    fn get_at(&self, world_x: i32, world_y: i32, meta_min_x: i32) -> u8 {
        let x = world_x - meta_min_x * 256;
        let y = world_y - meta_min_x * 256;
        self.get((x + y) % self.count)
    }

    fn contains(&self, tile: u8) -> bool {
        (0..self.count).any(|i| self.get(i) == tile)
    }
}

const fn tiles(id: i8, first: i32, step: i32, count: i32) -> SnowGridTiles {
    SnowGridTiles {
        id,
        first,
        step,
        count,
    }
}

// FBORenderSnow.initSnowGrid
const SQUARE: SnowGridTiles = tiles(0, 40, 1, 4);
const ENCLOSED: SnowGridTiles = tiles(1, 0, 1, 4);
const COVE: [SnowGridTiles; 4] = [
    tiles(2, 7, 4, 3),
    tiles(3, 5, 4, 3),
    tiles(4, 4, 4, 3),
    tiles(5, 6, 4, 3),
];
/// `snowFirstNonSquare`: the tile sets from here on are not drawn with the diamond shaper.
const FIRST_NON_SQUARE: i8 = 6;
const EDGE: [SnowGridTiles; 4] = [
    tiles(6, 16, 4, 3),
    tiles(7, 17, 4, 3),
    tiles(8, 18, 4, 3),
    tiles(9, 19, 4, 3),
];
const STRIP: [SnowGridTiles; 4] = [
    tiles(10, 28, 4, 3),
    tiles(11, 31, 4, 3),
    tiles(12, 29, 4, 3),
    tiles(13, 30, 4, 3),
];

/// `snowTileHasSeamE` / `snowTileHasSeamS`, one bit a tile.
fn seams(list: &[u8]) -> u64 {
    list.iter().fold(0, |m, &i| m | 1 << i)
}

fn seam_e(tile: u8) -> bool {
    let m = seams(&[
        0, 1, 2, 3, 5, 6, 7, 9, 10, 11, 13, 14, 15, 17, 19, 21, 23, 25, 27, 30, 34, 38,
    ]) | 0xff << 40;
    m >> tile & 1 != 0
}

fn seam_s(tile: u8) -> bool {
    let m = seams(&[
        0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 12, 13, 14, 17, 18, 21, 22, 25, 26, 31, 35, 39,
    ]) | 0xff << 40;
    m >> tile & 1 != 0
}

/// FBORenderSnow.initSnowGrid's noise.
fn snow_noise() -> Noise2D {
    let mut n = Noise2D::default();
    n.add_layer(16, 0.5, 3.0);
    n.add_layer(32, 2.0, 5.0);
    n.add_layer(64, 5.0, 8.0);
    n
}

/// One tile to draw: `dx`/`dy` from the square's own tile, and whether with the diamond shaper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnowTile {
    pub tile: u8,
    pub dx: i32,
    pub dy: i32,
    pub diamond: bool,
}

/// zombie.iso.fboRenderChunk.FBORenderSnow.SnowGrid: a chunk's 8x8 squares and the ring around them.
#[derive(Clone, Debug)]
pub struct SnowGrid {
    pub world_x: i32,
    pub world_y: i32,
    pub frac: i32,
    grid: [[[Option<u8>; 2]; SIZE as usize]; SIZE as usize],
    grid_type: [[[i8; 2]; SIZE as usize]; SIZE as usize],
}

fn wrap(v: i32) -> i32 {
    match v {
        SIZE => 0,
        -1 => SIZE - 1,
        v => v,
    }
}

impl SnowGrid {
    /// SnowGrid.init for the chunk (wx, wy) as updateSnow calls it. `winter`: the season or Core.isForceSnow.
    /// `ground(x, y)`: at level 0, `false` for a square that is missing or next to water; other levels are not asked.
    pub fn new(
        (wx, wy): (i32, i32),
        level: i32,
        frac: i32,
        winter: bool,
        meta_min_x: i32,
        ground: &dyn Fn(i32, i32) -> bool,
    ) -> SnowGrid {
        let mut g = SnowGrid {
            world_x: wx * 8 - 1,
            world_y: wy * 8 - 1,
            frac,
            grid: [[[None; 2]; SIZE as usize]; SIZE as usize],
            grid_type: [[[-1; 2]; SIZE as usize]; SIZE as usize],
        };
        if !winter {
            return g;
        }
        let noise = snow_noise();
        for y in 0..SIZE {
            for x in 0..SIZE {
                let (sx, sy) = (g.world_x + x, g.world_y + y);
                if level == 0 && !ground(sx, sy) {
                    continue;
                }
                let (nx, ny) = (sx.rem_euclid(256), sy.rem_euclid(256));
                if noise.layered_noise(nx as f32 / 10.0, ny as f32 / 10.0) <= frac as f32 / 100.0 {
                    g.set(x, y, 0, SQUARE, meta_min_x);
                }
            }
        }
        for y in 0..SIZE {
            for x in 0..SIZE {
                if g.grid[x as usize][y as usize][0].is_some() {
                    continue;
                }
                let n = g.check(x, y - 1);
                let s = g.check(x, y + 1);
                let w = g.check(x - 1, y);
                let e = g.check(x + 1, y);
                for (t, set) in pick(n, e, s, w).into_iter().enumerate() {
                    if let Some(set) = set {
                        g.set(x, y, t, set, meta_min_x);
                    }
                }
            }
        }
        g
    }

    /// SnowGrid.check: whether the cell is fully covered.
    pub fn check(&self, x: i32, y: i32) -> bool {
        let (x, y) = (wrap(x), wrap(y));
        (0..SIZE).contains(&x)
            && (0..SIZE).contains(&y)
            && self.grid[x as usize][y as usize][0].is_some_and(|t| SQUARE.contains(t))
    }

    fn set(&mut self, x: i32, y: i32, t: usize, set: SnowGridTiles, meta_min_x: i32) {
        let (x, y) = (wrap(x), wrap(y));
        if (0..SIZE).contains(&x) && (0..SIZE).contains(&y) {
            self.grid[x as usize][y as usize][t] =
                Some(set.get_at(self.world_x + x, self.world_y + y, meta_min_x));
            self.grid_type[x as usize][y as usize][t] = set.id;
        }
    }

    /// FBORenderSnow.RenderSnow for one exterior solid floor out of a room, as renderSnowTileGeneral and renderSnowTile
    /// draw it: `shore` is `shore_int` of a water square (the caller skips a water square with 0), `seam_floor` whether
    /// the square to the S (first) and E (second) has a floor.
    pub fn tiles_of(
        &self,
        (x, y): (i32, i32),
        shore: u8,
        seam_floor: (bool, bool),
    ) -> Vec<SnowTile> {
        let (gx, gy) = (x - self.world_x, y - self.world_y);
        let mut out = Vec::new();
        let tile = |tile, dx, dy, diamond| SnowTile {
            tile,
            dx,
            dy,
            diamond,
        };
        if !(0..SIZE).contains(&gx) || !(0..SIZE).contains(&gy) {
            return out;
        }
        for s in 0..2 {
            let Some(t) = self.grid[gx as usize][gy as usize][s] else {
                continue;
            };
            let diamond = self.grid_type[gx as usize][gy as usize][s] < FIRST_NON_SQUARE;
            if shore == 0 {
                out.push(tile(t, 0, 0, diamond));
                // DebugOptions.fboRenderChunk.seamFix2
                if s == 0 {
                    if y.rem_euclid(8) == 7 && seam_s(t) && seam_floor.0 {
                        out.push(tile(28, -64, 32, false));
                    }
                    if x.rem_euclid(8) == 7 && seam_e(t) && seam_floor.1 {
                        out.push(tile(29, 64, 32, false));
                    }
                }
            } else if s == 0 {
                self.shore_tiles((x, y), (gx, gy), shore, &mut out);
            }
        }
        out
    }

    /// The shore branch of FBORenderSnow.renderSnowTile.
    fn shore_tiles(
        &self,
        (x, y): (i32, i32),
        (gx, gy): (i32, i32),
        shore: u8,
        out: &mut Vec<SnowTile>,
    ) {
        let full = self.check(gx, gy);
        let n = shore & N != 0 && (full || self.check(gx, gy - 1));
        let e = shore & E != 0 && (full || self.check(gx + 1, gy));
        let s = shore & S != 0 && (full || self.check(gx, gy + 1));
        let w = shore & W != 0 && (full || self.check(gx - 1, gy));
        let [first, second] = pick(n, e, s, w);
        let Some(first) = first else {
            return;
        };
        let square = [n, e, s, w].iter().filter(|b| **b).count() >= 3;
        let var = (x + y) % first.count;
        out.push(SnowTile {
            tile: first.get(var),
            dx: 0,
            dy: 0,
            diamond: square,
        });
        if let Some(second) = second {
            out.push(SnowTile {
                tile: second.get(var),
                dx: 0,
                dy: 0,
                diamond: false,
            });
        }
    }
}

/// The tile sets for the covered (or shored) sides, the choice both SnowGrid.init and renderSnowTile make.
fn pick(n: bool, e: bool, s: bool, w: bool) -> [Option<SnowGridTiles>; 2] {
    let one = |t| [Some(t), None];
    match [n, e, s, w].iter().filter(|b| **b).count() {
        0 => [None, None],
        1 => one(if n {
            STRIP[0]
        } else if s {
            STRIP[1]
        } else if e {
            STRIP[3]
        } else {
            STRIP[2]
        }),
        2 => {
            if n && s {
                [Some(STRIP[0]), Some(STRIP[1])]
            } else if e && w {
                [Some(STRIP[2]), Some(STRIP[3])]
            } else if n {
                one(EDGE[if w { 0 } else { 3 }])
            } else if s {
                one(EDGE[if w { 2 } else { 1 }])
            } else if w {
                one(EDGE[if n { 0 } else { 2 }])
            } else {
                one(EDGE[if n { 3 } else { 1 }])
            }
        }
        3 => one(if !n {
            COVE[1]
        } else if !s {
            COVE[0]
        } else if !e {
            COVE[2]
        } else {
            COVE[3]
        }),
        _ => one(ENCLOSED),
    }
}

/// The noise SnowGrid.init asks for one square: whether a target covers it fully (in winter, and where the ground takes it)
pub fn is_covered((x, y): (i32, i32), frac: i32) -> bool {
    let (nx, ny) = (x.rem_euclid(256), y.rem_euclid(256));
    snow_noise().layered_noise(nx as f32 / 10.0, ny as f32 / 10.0) <= frac as f32 / 100.0
}

/// FBORenderSnow.getShoreInt: the sides whose level 0 square exists and is land.
pub fn shore_int((x, y): (i32, i32), land: &dyn Fn(i32, i32) -> bool) -> u8 {
    [(N, 0, -1), (E, 1, 0), (S, 0, 1), (W, -1, 0)]
        .iter()
        .filter(|(_, dx, dy)| land(x + dx, y + dy))
        .fold(0, |m, (bit, ..)| m | bit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_grows_with_the_target() {
        let all = |_, _| true;
        let summer = SnowGrid::new((0, 0), 0, 100, false, 0, &all);
        assert!(summer.tiles_of((3, 3), 0, (true, true)).is_empty());
        // the noise is 0..1, so a target of 100 covers every square with a full tile of 40..43
        let full = SnowGrid::new((0, 0), 0, 100, true, 0, &all);
        for y in 0..8 {
            for x in 0..8 {
                let t = full.tiles_of((x, y), 0, (false, false));
                assert_eq!(t.len(), 1);
                assert_eq!(t[0].tile, 40 + ((x + y) % 4) as u8);
                assert!(t[0].diamond);
            }
        }
        assert!(is_covered((3, 3), 100) && !is_covered((3, 3), -1));
        // the south edge of a chunk gets the seam tile under it
        assert_eq!(full.tiles_of((0, 7), 0, (true, false))[1].tile, 28);
        // nothing where the ground is refused
        let none = SnowGrid::new((0, 0), 0, 100, true, 0, &|_, _| false);
        assert!(none.tiles_of((3, 3), 0, (true, true)).is_empty());
    }

    #[test]
    fn one_covered_neighbour_gives_a_strip() {
        // only the squares of row y = 2 may take snow: the row below them gets the north strip
        let row = SnowGrid::new((0, 0), 0, 100, true, 0, &|_, y| y == 2);
        let t = row.tiles_of((3, 3), 0, (false, false));
        assert_eq!(t.len(), 1);
        assert!([28, 32, 36].contains(&t[0].tile));
        assert!(!t[0].diamond);
        assert_eq!(
            shore_int((5, 5), &|x, y| (x, y) == (5, 4) || (x, y) == (4, 5)),
            N | W
        );
    }
}
