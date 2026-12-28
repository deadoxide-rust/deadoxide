//! The snow on the ground of the resident chunks: what FBORenderSnow asks of the squares, and `gridSquareIsSnow`.
//!
//! NOT PORTED: the water-flow zones of the map (`IsoWaterFlow.getShore`), which the scene does not have: every floor of
//! blends_natural next to water counts as a shore.
use super::SceneState;
use zomboid_engine::zombie::iso::fbo_render_chunk::fbo_render_snow::{
    is_covered, shore_int, SnowGrid, SnowTile,
};
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;

/// `IsoCell.getSnowTarget` and whether it is winter (the season or Core.isForceSnow)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Snow {
    pub target: i32,
    pub winter: bool,
}

impl Snow {
    pub fn lies(self) -> bool {
        self.target > 0 && self.winter
    }
}

/// A square's tiles, and how much higher than its level its floor is
pub struct SnowSquare {
    pub at: (i32, i32, i32),
    pub tiles: Vec<SnowTile>,
    pub raise: f32,
}

const AROUND: [(i32, i32); 8] = [
    (0, -1),
    (-1, -1),
    (-1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
    (1, 0),
    (1, -1),
];

impl SceneState {
    /// The water flag, or a valid IsoWaterGeometry
    fn has_water_geometry(&self, sq: &IsoGridSquare) -> bool {
        if sq.has(F::water) {
            return true;
        }
        let sprites = &self.world.sprites;
        let floor = sq.get_floor(sprites).and_then(|i| sq.objects.get(i));
        let name = floor.and_then(|o| sprites.sprite(o.sprite?).name.as_deref());
        name.is_some_and(|n| n.starts_with("blends_natural"))
            && AROUND
                .iter()
                .all(|(dx, dy)| self.get_grid_square(sq.x + dx, sq.y + dy, sq.z).is_some())
            && AROUND.iter().any(|(dx, dy)| {
                let n = self.get_grid_square(sq.x + dx, sq.y + dy, sq.z);
                n.is_some_and(|n| n.has(F::water))
            })
    }

    /// SnowGrid.init's question of a square at level 0. A chunk that is not here yet counts as land: its neighbours are not
    /// painted again when it comes.
    fn takes_snow(&self, x: i32, y: i32) -> bool {
        if self.chunk(x, y).is_none() {
            return true;
        }
        self.get_grid_square(x, y, 0).is_some()
            && !AROUND.iter().any(|(dx, dy)| {
                let n = self.get_grid_square(x + dx, y + dy, 0);
                n.is_some_and(|n| self.has_water_geometry(n))
            })
    }

    /// zombie.iso.fboRenderChunk.FBORenderSnow.RenderSnow of a chunk's level: what to draw, in its order
    pub fn snow_tiles(&self, (wx, wy): (i32, i32), level: i32) -> Vec<SnowSquare> {
        let snow = self.snow;
        let mut out = Vec::new();
        if !snow.lies() {
            return out;
        }
        let mut grid = None;
        for y in wy * 8..wy * 8 + 8 {
            for x in wx * 8..wx * 8 + 8 {
                let Some(sq) = self.get_grid_square(x, y, level) else {
                    continue;
                };
                if sq.room_id != -1 || !sq.has(F::exterior) || !sq.has(F::solidfloor) {
                    continue;
                }
                let mut shore = 0;
                if self.has_water_geometry(sq) {
                    let land = |x, y| {
                        let n = self.get_grid_square(x, y, 0);
                        n.is_some_and(|n| !self.has_water_geometry(n))
                    };
                    shore = shore_int((x, y), &land);
                    if shore == 0 {
                        continue;
                    }
                }
                let floor = |x, y| {
                    self.chunk(x, y).is_none()
                        || self
                            .get_grid_square(x, y, level)
                            .is_some_and(|n| n.get_floor(&self.world.sprites).is_some())
                };
                let grid = grid.get_or_insert_with(|| {
                    let min_x = self.world.meta_grid.min_x;
                    let ground = |x, y| self.takes_snow(x, y);
                    SnowGrid::new((wx, wy), level, snow.target, snow.winter, min_x, &ground)
                });
                let seams = (floor(x, y + 1), floor(x + 1, y));
                let tiles = grid.tiles_of((x, y), shore, seams);
                if tiles.is_empty() {
                    continue;
                }
                let mut raise = 0.0;
                if sq.has(F::FloorHeightOneThird) {
                    raise += 64.0;
                }
                if sq.has(F::FloorHeightTwoThirds) {
                    raise += 128.0;
                }
                let at = (x, y, level);
                out.push(SnowSquare { at, tiles, raise });
            }
        }
        out
    }

    /// zombie.iso.fboRenderChunk.FBORenderSnow.gridSquareIsSnow
    pub fn grid_square_is_snow(&self, (x, y, z): (i32, i32, i32)) -> bool {
        self.snow.lies()
            && self.get_grid_square(x, y, z).is_some_and(|sq| {
                sq.has(F::solidfloor)
                    && sq.has(F::exterior)
                    && sq.room_id == -1
                    && !self.has_water_geometry(sq)
            })
            && is_covered((x, y), self.snow.target)
            && (z != 0 || self.takes_snow(x, y))
    }
}
