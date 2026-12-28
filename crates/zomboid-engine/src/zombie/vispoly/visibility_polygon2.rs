//! zombie.vispoly.VisibilityPolygon2 (the default `Visibility.UseNew` path): the geometry of the shadow the original lays over
//! the player's level, outside the view cone and behind walls and solid squares.
//!
//! `ChunkLevelData.recreate` finds the wall runs of a chunk level and its solid squares; `Drawer.calculateVisibilityPolygonNew`
//! turns the player's position, look and vision cone into a list of triangles (`shadowVerts`: x, y in tiles and the blur width
//! per vertex). The original then projects them through the player camera, draws them into a half-resolution target with the
//! `visPolygon` shader and blends the `visibilityBlur` quad over the scene (see the client for that half).
//!
//! `dirX1/dirY1/dirX2/dirY2` of the Java `Drawer` are only written by `calculateVisibilityPolygonOld`, so on this path they stay 0:
//! `lineSegmentsIntersects` then returns false for every segment (IEEE `inf`/`NaN` compared as in Java), and `isInViewCone` is
//! true only for a segment with a corner or its middle inside the cone. The Java `static edge` Vector2 that
//! `intersectLineSegmentWithAABBEdge` fills is kept in `Drawer.edge` the same way.
use crate::java_fdlibm as fdlibm;
use crate::zombie::iso::vector2::Vector2;

/// `Drawer.shadowBlurRamp`
pub const SHADOW_BLUR_RAMP: f32 = 0.015;

/// zombie.vispoly.VisibilityPolygon2.VisibilityWall: a straight run of wall squares, in tile corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibilityWall {
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
}

impl VisibilityWall {
    /// `VisibilityWall.isHorizontal`
    pub fn is_horizontal(&self) -> bool {
        self.y1 == self.y2
    }
}

/// What `ChunkLevelData.recreate` reads of one square. The caller answers `testVisionAdjacent(0, -1, 0, false, false) == Blocked`
/// and the west one with the ported `IsoGridSquare.test_vision_adjacent`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SquareFacts {
    pub x: i32,
    pub y: i32,
    /// `IsoGridSquare.isSolid`
    pub solid: bool,
    /// `square.has(IsoObjectType.tree)`
    pub has_tree: bool,
    /// `tree != null && tree.getProperties() != null && has(IsoFlagType.blocksight)`
    pub tree_blocks_sight: bool,
    /// `testVisionAdjacent(0, -1, 0, false, false) == Blocked`
    pub vision_blocked_north: bool,
    /// `testVisionAdjacent(-1, 0, 0, false, false) == Blocked`
    pub vision_blocked_west: bool,
}

/// zombie.vispoly.VisibilityPolygon2.ChunkLevelData: the walls and solid squares of one chunk level.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChunkLevelData {
    pub walls: Vec<VisibilityWall>,
    /// the squares (x, y) that block sight as a whole: solid squares and trees that block sight
    pub solid_squares: Vec<(i32, i32)>,
}

fn has_north_wall(s: Option<&SquareFacts>) -> bool {
    match s {
        None => false,
        Some(s) if s.solid => false,
        Some(s) if s.has_tree => false,
        Some(s) => s.vision_blocked_north,
    }
}

fn has_west_wall(s: Option<&SquareFacts>) -> bool {
    match s {
        None => false,
        Some(s) if s.solid => false,
        Some(s) if s.has_tree => false,
        Some(s) => s.vision_blocked_west,
    }
}

impl ChunkLevelData {
    /// `ChunkLevelData.recreate` of a chunk at (wx, wy): `squares` is `chunk.squares[level]` (x + y * 8).
    pub fn recreate(wx: i32, wy: i32, squares: &[Option<SquareFacts>; 64]) -> ChunkLevelData {
        let mut d = ChunkLevelData::default();
        for y in 0..8i32 {
            let mut wall: Option<VisibilityWall> = None;
            for x in 0..8i32 {
                let square = squares[(x + y * 8) as usize].as_ref();
                if has_north_wall(square) {
                    if wall.is_none() {
                        let s = square.expect("a wall square exists");
                        wall = Some(VisibilityWall {
                            x1: s.x,
                            y1: s.y,
                            x2: 0,
                            y2: 0,
                        });
                    }
                } else if let Some(mut w) = wall.take() {
                    w.x2 = wx * 8 + x;
                    w.y2 = wy * 8 + y;
                    d.walls.push(w);
                }
                if let Some(s) = square {
                    if s.has_tree {
                        if s.tree_blocks_sight {
                            d.solid_squares.push((s.x, s.y));
                        }
                    } else if s.solid {
                        d.solid_squares.push((s.x, s.y));
                    }
                }
            }
            if let Some(mut w) = wall {
                w.x2 = wx * 8 + 8;
                w.y2 = wy * 8 + y;
                d.walls.push(w);
            }
        }
        for x in 0..8i32 {
            let mut wall: Option<VisibilityWall> = None;
            for y in 0..8i32 {
                let square = squares[(x + y * 8) as usize].as_ref();
                if has_west_wall(square) {
                    if wall.is_none() {
                        let s = square.expect("a wall square exists");
                        wall = Some(VisibilityWall {
                            x1: s.x,
                            y1: s.y,
                            x2: 0,
                            y2: 0,
                        });
                    }
                } else if let Some(mut w) = wall.take() {
                    w.x2 = wx * 8 + x;
                    w.y2 = wy * 8 + y;
                    d.walls.push(w);
                }
            }
            if let Some(mut w) = wall {
                w.x2 = wx * 8 + x;
                w.y2 = wy * 8 + 8;
                d.walls.push(w);
            }
        }
        d
    }
}

/// `Float.compare`: -0.0 below 0.0, NaN above everything and equal to itself.
fn float_compare(a: f32, b: f32) -> i32 {
    if a < b {
        -1
    } else if a > b {
        1
    } else {
        let (x, y) = (a.to_bits() as i32, b.to_bits() as i32);
        // the bits of equal non-NaN values differ only for 0.0 / -0.0; NaNs compare by canonical bits
        let canon = |v: f32, bits: i32| if v.is_nan() { 0x7fc0_0000 } else { bits };
        let (x, y) = (canon(a, x), canon(b, y));
        match x.cmp(&y) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    }
}

/// `Drawer.intersectLineSegments`: the crossing of two segments, written to `intersection` when there is one.
#[allow(clippy::too_many_arguments)]
pub fn intersect_line_segments(
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    x3: f32,
    y3: f32,
    x4: f32,
    y4: f32,
    intersection: &mut Vector2,
) -> bool {
    let d = (y4 - y3) * (x2 - x1) - (x4 - x3) * (y2 - y1);
    if d == 0.0 {
        return false;
    }
    let yd = y1 - y3;
    let xd = x1 - x3;
    let ua = ((x4 - x3) * yd - (y4 - y3) * xd) / d;
    if ua < 0.0 || ua > 1.0 {
        return false;
    }
    let ub = ((x2 - x1) * yd - (y2 - y1) * xd) / d;
    if ub < 0.0 || ub > 1.0 {
        return false;
    }
    intersection.set(x1 + (x2 - x1) * ua, y1 + (y2 - y1) * ua);
    true
}

/// `Drawer.intersectLineSegmentWithAABBEdge`: 0 when the segment leaves through no edge, else 1 north, 2 east, 3 south,
/// 4 west (the first edge in that order that it crosses).
#[allow(clippy::too_many_arguments)]
pub fn intersect_line_segment_with_aabb_edge(
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    rx1: f32,
    ry1: f32,
    rx2: f32,
    ry2: f32,
    intersection: &mut Vector2,
) -> i32 {
    if intersect_line_segments(x1, y1, x2, y2, rx1, ry1, rx2, ry1, intersection) {
        1
    } else if intersect_line_segments(x1, y1, x2, y2, rx2, ry1, rx2, ry2, intersection) {
        2
    } else if intersect_line_segments(x1, y1, x2, y2, rx2, ry2, rx1, ry2, intersection) {
        3
    } else if intersect_line_segments(x1, y1, x2, y2, rx1, ry2, rx1, ry1, intersection) {
        4
    } else {
        0
    }
}

/// The loaded window in tiles (`IsoChunkMap.getWorldXMinTiles` ... `getWorldYMaxTiles`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapBounds {
    pub x_min: i32,
    pub y_min: i32,
    pub x_max: i32,
    pub y_max: i32,
}

/// `Drawer.calculateVisibilityPolygonNew`'s inputs for one frame of player `playerIndex`.
pub struct ShadowInput<'a> {
    /// `IsoCamera.frameState.camCharacterX/Y`
    pub px: f32,
    pub py: f32,
    /// `LightingJNI.calculateVisionCone(player)`: the cone in `degreesToCone` units (-0.2 for the 144 degree cone)
    pub vision_cone: f32,
    /// `player.getLookAngleRadians()`, plus PI when reversing a vehicle
    pub look_angle_radians: f32,
    /// `player.getLookVector`, rotated the same way
    pub look: Vector2,
    pub bounds: MapBounds,
    /// the player stands in a tree that blocks sight
    pub inside_tree: bool,
    /// the chunk levels of the player's level that are on screen and lit once (`chunk.loaded`, `!lightingNeverDone`,
    /// `isOnScreen(pz)`, `chunk.IsOnScreen(false)`), in `chunkMap.getChunks()` order
    pub chunks: &'a [&'a ChunkLevelData],
}

struct Drawer<'a> {
    inp: &'a ShadowInput<'a>,
    /// `Drawer.shadowVerts`
    verts: Vec<f32>,
    /// the `static Vector2 edge`
    edge: Vector2,
}

impl Drawer<'_> {
    fn add(&mut self, x: f32, y: f32, b: f32) {
        self.verts.push(x);
        self.verts.push(y);
        self.verts.push(b);
    }

    fn get_len(x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
        let x = x2 - x1;
        let y = y2 - y1;
        // PZMath.sqrt
        f64::from(x * x + y * y).sqrt() as f32
    }

    /// `Drawer.getDotWithLookVector`
    fn dot_with_look(&self, x: f32, y: f32) -> f32 {
        let mut v = Vector2::new(x - self.inp.px, y - self.inp.py);
        v.normalize();
        v.x * self.inp.look.x + v.y * self.inp.look.y
    }

    /// `Drawer.lineSegmentsIntersects` with `dirX/dirY` of the caller (0 on this path).
    #[allow(clippy::too_many_arguments)]
    fn line_segments_intersects(
        sx: f32,
        sy: f32,
        dir_x: f32,
        dir_y: f32,
        ax: f32,
        ay: f32,
        bx: f32,
        by: f32,
    ) -> bool {
        let doa_x = sx - ax;
        let doa_y = sy - ay;
        let dba_x = bx - ax;
        let dba_y = by - ay;
        let inv = 1.0 / (dba_y * dir_x - dba_x * dir_y);
        let t = (dba_x * doa_y - dba_y * doa_x) * inv;
        if (0.0..=1500.0).contains(&t) {
            let t2 = (doa_y * dir_x - doa_x * dir_y) * inv;
            if (0.0..=1.0).contains(&t2) {
                return true;
            }
        }
        false
    }

    /// `Drawer.isInViewCone(x1, y1, x2, y2)` (`useCircle` false)
    fn is_in_view_cone(&self, x1: f32, y1: f32, x2: f32, y2: f32) -> bool {
        let dot1 = self.dot_with_look(x1, y1);
        let dot2 = self.dot_with_look(x2, y2);
        let dot3 = self.dot_with_look(x1 + (x2 - x1) * 0.5, y1 + (y2 - y1) * 0.5);
        let c = -self.inp.vision_cone;
        if float_compare(dot1, c) < 0 && float_compare(dot2, c) < 0 && float_compare(dot3, c) < 0 {
            let (px, py) = (self.inp.px, self.inp.py);
            // the Java tries the two cone edges (dirX1/dirY1, then dirX2/dirY2); both are 0 on this path, so the two calls
            // are the same one
            Self::line_segments_intersects(px, py, 0.0, 0.0, x1, y1, x2, y2)
        } else {
            true
        }
    }

    /// `Drawer.isInViewCone(IsoGridSquare)`
    fn square_in_view_cone(&self, sx: i32, sy: i32) -> bool {
        let (x, y) = (sx as f32, sy as f32);
        self.is_in_view_cone(x, y, x + 1.0, y)
            || self.is_in_view_cone(x + 1.0, y, x + 1.0, y + 1.0)
            || self.is_in_view_cone(x + 1.0, y + 1.0, x, y + 1.0)
            || self.is_in_view_cone(x, y + 1.0, x, y)
    }

    /// `Drawer.addFullScreenShadow`
    fn add_full_screen_shadow(&mut self) {
        let b = self.inp.bounds;
        let (x_min, y_min, x_max, y_max) = (
            b.x_min as f32,
            b.y_min as f32,
            b.x_max as f32,
            b.y_max as f32,
        );
        for (x, y) in [
            (x_min, y_min),
            (x_max, y_min),
            (x_max, y_max),
            (x_min, y_min),
            (x_max, y_max),
            (x_min, y_max),
        ] {
            self.add(x, y, 0.0);
        }
    }

    /// `Drawer.addViewShadow`: the fan of the area outside the view cone, up to the window's border.
    fn add_view_shadow(&mut self) {
        let inp = self.inp;
        let (px, py) = (inp.px, inp.py);
        let b = inp.bounds;
        let (x_min, y_min, x_max, y_max) = (
            b.x_min as f32,
            b.y_min as f32,
            b.x_max as f32,
            b.y_max as f32,
        );
        let offset = fdlibm::acos(f64::from(-inp.vision_cone)) as f32;
        let dir_l = inp.look_angle_radians - offset;
        let dir_r = inp.look_angle_radians + offset;
        let angle_xl = fdlibm::cos(f64::from(dir_l)) as f32;
        let angle_yl = fdlibm::sin(f64::from(dir_l)) as f32;
        let angle_xr = fdlibm::cos(f64::from(dir_r)) as f32;
        let angle_yr = fdlibm::sin(f64::from(dir_r)) as f32;
        let mut px_l = px + angle_xl * 1500.0;
        let mut py_l = py + angle_yl * 1500.0;
        let mut px_r = px + angle_xr * 1500.0;
        let mut py_r = py + angle_yr * 1500.0;
        intersect_line_segment_with_aabb_edge(
            px,
            py,
            px_r,
            py_r,
            x_min,
            y_min,
            x_max,
            y_max,
            &mut self.edge,
        );
        px_r = self.edge.x;
        py_r = self.edge.y;
        intersect_line_segment_with_aabb_edge(
            px,
            py,
            px_l,
            py_l,
            x_min,
            y_min,
            x_max,
            y_max,
            &mut self.edge,
        );
        px_l = self.edge.x;
        py_l = self.edge.y;
        let angle_l = Vector2::direction_of(px_l - px, py_l - py);
        let angle_r = Vector2::direction_of(px_r - px, py_r - py);
        // the four corners with their angle from the player: top-left, top-right, bottom-right, bottom-left of the window
        let corners = [
            (x_min, y_min),
            (x_max, y_min),
            (x_max, y_max),
            (x_min, y_max),
        ];
        let angles: [(f32, f32, f32); 4] = std::array::from_fn(|i| {
            (
                corners[i].0,
                corners[i].1,
                Vector2::direction_of(corners[i].0 - px, corners[i].1 - py),
            )
        });
        self.add(px, py, 0.0);
        let len_r = Self::get_len(px, py, px_r, py_r) * SHADOW_BLUR_RAMP;
        self.add(px_r, py_r, len_r);
        let corner = |s: &mut Self, a: (f32, f32, f32)| {
            let len = Self::get_len(px, py, a.0, a.1) * SHADOW_BLUR_RAMP;
            s.add(a.0, a.1, len);
            s.add(px, py, 0.0);
            s.add(a.0, a.1, len);
        };
        if angle_l > angle_r {
            for a in angles {
                if a.2 > angle_r && a.2 < angle_l {
                    corner(self, a);
                }
            }
        } else {
            for a in angles {
                if a.2 > angle_r {
                    corner(self, a);
                }
            }
            for a in angles {
                if a.2 < angle_l {
                    corner(self, a);
                }
            }
        }
        let len_l = Self::get_len(px, py, px_l, py_l) * SHADOW_BLUR_RAMP;
        self.add(px_l, py_l, len_l);
    }

    /// `Drawer.addLineShadow`: the wall segment pushed 70 tiles away from the player, two triangles.
    fn add_line_shadow(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        let (px, py) = (self.inp.px, self.inp.py);
        let x1d = x1 - px;
        let y1d = y1 - py;
        let x2d = x2 - px;
        let y2d = y2 - py;
        let sqr1 = x1d * x1d + y1d * y1d;
        // PZMath.sqrt(PZMath.max(0.01F, sqr1))
        let mag1 = f64::from(if 0.01f32 > sqr1 { 0.01f32 } else { sqr1 }).sqrt() as f32;
        let sqr2 = x2d * x2d + y2d * y2d;
        let mag2 = f64::from(if 0.01f32 > sqr2 { 0.01f32 } else { sqr2 }).sqrt() as f32;
        let x1n = x1d / mag1;
        let y1n = y1d / mag1;
        let x2n = x2d / mag2;
        let y2n = y2d / mag2;
        let len = 70.0f32 * SHADOW_BLUR_RAMP;
        self.add(x1, y1, 0.0);
        self.add(x2, y2, 0.0);
        self.add(x1 + x1n * 70.0, y1 + y1n * 70.0, len);
        self.add(x2, y2, 0.0);
        self.add(x1 + x1n * 70.0, y1 + y1n * 70.0, len);
        self.add(x2 + x2n * 70.0, y2 + y2n * 70.0, len);
    }

    /// `Drawer.addSquareShadow`: the two faces of a solid square that face away from the player.
    fn add_square_shadow(&mut self, sx: i32, sy: i32) {
        let (x, y) = (sx as f32, sy as f32);
        if x < self.inp.px {
            self.add_line_shadow(x + 1.0, y, x + 1.0, y + 1.0);
        } else {
            self.add_line_shadow(x, y, x, y + 1.0);
        }
        if y < self.inp.py {
            self.add_line_shadow(x, y + 1.0, x + 1.0, y + 1.0);
        } else {
            self.add_line_shadow(x, y, x + 1.0, y);
        }
    }
}

/// `Drawer.calculateVisibilityPolygonNew`: `shadowVerts` for the player (x, y, blur width per vertex, three vertices per
/// triangle). Inside a tree that blocks sight the whole window is shadow.
pub fn calculate_visibility_polygon_new(inp: &ShadowInput<'_>) -> Vec<f32> {
    let mut d = Drawer {
        inp,
        verts: Vec::new(),
        edge: Vector2::default(),
    };
    if inp.inside_tree {
        d.add_full_screen_shadow();
        return d.verts;
    }
    d.add_view_shadow();
    let b = inp.bounds;
    for chunk in inp.chunks {
        for wall in &chunk.walls {
            let on_border = if wall.is_horizontal() {
                wall.y1 == b.y_min || wall.y1 == b.y_max
            } else {
                wall.x1 == b.x_min || wall.x1 == b.x_max
            };
            if !on_border
                && d.is_in_view_cone(
                    wall.x1 as f32,
                    wall.y1 as f32,
                    wall.x2 as f32,
                    wall.y2 as f32,
                )
            {
                d.add_line_shadow(
                    wall.x1 as f32,
                    wall.y1 as f32,
                    wall.x2 as f32,
                    wall.y2 as f32,
                );
            }
        }
        for &(sx, sy) in &chunk.solid_squares {
            if d.square_in_view_cone(sx, sy) {
                d.add_square_shadow(sx, sy);
            }
        }
    }
    d.verts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input<'a>(
        px: f32,
        py: f32,
        angle: f32,
        chunks: &'a [&'a ChunkLevelData],
    ) -> ShadowInput<'a> {
        let mut look = Vector2::default();
        look.set_length_and_direction(angle, 1.0);
        ShadowInput {
            px,
            py,
            vision_cone: (144.0f32 - 180.0) / 180.0,
            look_angle_radians: angle,
            look,
            bounds: MapBounds {
                x_min: 0,
                y_min: 0,
                x_max: 160,
                y_max: 160,
            },
            inside_tree: false,
            chunks,
        }
    }

    fn facts(x: i32, y: i32) -> SquareFacts {
        SquareFacts {
            x,
            y,
            ..SquareFacts::default()
        }
    }

    #[test]
    fn a_run_of_north_walls_becomes_one_wall_to_the_end_of_the_run() {
        let mut sq: [Option<SquareFacts>; 64] =
            std::array::from_fn(|i| Some(facts(16 + (i % 8) as i32, 24 + (i / 8) as i32)));
        for x in 2..6 {
            if let Some(s) = sq[x + 3 * 8].as_mut() {
                s.vision_blocked_north = true;
            }
        }
        let d = ChunkLevelData::recreate(2, 3, &sq);
        // squares 18..21 of row 27: one wall from tile corner (18, 27) to (22, 27)
        assert_eq!(
            d.walls,
            vec![VisibilityWall {
                x1: 18,
                y1: 27,
                x2: 22,
                y2: 27
            }]
        );
        assert!(d.walls[0].is_horizontal());
        assert!(d.solid_squares.is_empty());
    }

    #[test]
    fn a_west_wall_runs_down_the_column_and_closes_at_the_chunk_edge() {
        let mut sq: [Option<SquareFacts>; 64] =
            std::array::from_fn(|i| Some(facts((i % 8) as i32, (i / 8) as i32)));
        for y in 5..8 {
            if let Some(s) = sq[1 + y * 8].as_mut() {
                s.vision_blocked_west = true;
            }
        }
        let d = ChunkLevelData::recreate(0, 0, &sq);
        assert_eq!(
            d.walls,
            vec![VisibilityWall {
                x1: 1,
                y1: 5,
                x2: 1,
                y2: 8
            }]
        );
        assert!(!d.walls[0].is_horizontal());
    }

    #[test]
    fn solid_squares_and_blocking_trees_cast_shadow_but_trees_never_have_walls() {
        let mut sq: [Option<SquareFacts>; 64] =
            std::array::from_fn(|i| Some(facts((i % 8) as i32, (i / 8) as i32)));
        sq[0].as_mut().expect("square").solid = true;
        let tree = sq[9].as_mut().expect("square");
        tree.has_tree = true;
        tree.tree_blocks_sight = true;
        tree.vision_blocked_north = true;
        let soft = sq[10].as_mut().expect("square");
        soft.has_tree = true;
        let d = ChunkLevelData::recreate(0, 0, &sq);
        assert_eq!(d.solid_squares, vec![(0, 0), (1, 1)]);
        assert!(d.walls.is_empty());
    }

    #[test]
    fn the_view_shadow_is_a_fan_from_the_player_with_zero_blur_at_the_player() {
        let none: Vec<&ChunkLevelData> = Vec::new();
        let v = calculate_visibility_polygon_new(&input(80.5, 80.5, 0.0, &none));
        assert_eq!(v.len() % 3, 0);
        // the first vertex is the player with no blur, the second the right edge of the cone on the window border
        assert_eq!(&v[0..3], &[80.5, 80.5, 0.0]);
        // looking along +x (angle 0): the cone edges point 78.46 degrees off the look, so the right edge ends on the
        // bottom border (y = 160) of the window at x = 80.5 + (160 - 80.5) / tan(78.46 degrees)
        let (x, y, b) = (v[3], v[4], v[5]);
        assert_eq!(y, 160.0);
        assert!(
            (x - (80.5 + 79.5 / (78.4630f32.to_radians()).tan())).abs() < 0.01,
            "{x}"
        );
        assert!(
            (b - (((x - 80.5).powi(2) + (y - 80.5).powi(2)).sqrt() * SHADOW_BLUR_RAMP)).abs()
                < 1e-4
        );
        // the last vertex is the left edge on the top border
        let n = v.len();
        assert_eq!(v[n - 2], 0.0);
    }

    #[test]
    fn a_wall_inside_the_cone_casts_two_triangles_seventy_tiles_away_and_one_behind_does_not() {
        // a north wall of three squares 5 tiles east of the player, in front of one looking east; and one behind
        let ahead = ChunkLevelData {
            walls: vec![VisibilityWall {
                x1: 85,
                y1: 79,
                x2: 88,
                y2: 79,
            }],
            solid_squares: vec![],
        };
        let behind = ChunkLevelData {
            walls: vec![VisibilityWall {
                x1: 70,
                y1: 79,
                x2: 73,
                y2: 79,
            }],
            solid_squares: vec![],
        };
        let base = calculate_visibility_polygon_new(&input(80.5, 80.5, 0.0, &[])).len();
        let with_ahead = calculate_visibility_polygon_new(&input(80.5, 80.5, 0.0, &[&ahead]));
        assert_eq!(
            with_ahead.len(),
            base + 18,
            "two triangles of three vertices of three floats"
        );
        let w = &with_ahead[base..];
        assert_eq!(&w[0..3], &[85.0, 79.0, 0.0]);
        assert_eq!(&w[3..6], &[88.0, 79.0, 0.0]);
        assert!((w[8] - 70.0 * SHADOW_BLUR_RAMP).abs() < 1e-6);
        let with_behind = calculate_visibility_polygon_new(&input(80.5, 80.5, 0.0, &[&behind]));
        assert_eq!(
            with_behind.len(),
            base,
            "behind the player is already in the view shadow"
        );
    }

    #[test]
    fn standing_in_a_tree_shadows_the_whole_window() {
        let none: Vec<&ChunkLevelData> = Vec::new();
        let mut inp = input(80.5, 80.5, 0.0, &none);
        inp.inside_tree = true;
        let v = calculate_visibility_polygon_new(&inp);
        assert_eq!(v.len(), 18);
        assert_eq!(&v[0..3], &[0.0, 0.0, 0.0]);
        assert_eq!(&v[6..9], &[160.0, 160.0, 0.0]);
    }
}
