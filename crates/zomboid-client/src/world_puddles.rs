//! The puddles, painted into the picture of their chunk: `IsoPuddles.renderToChunkTexture` with `puddles_lq`, the original's
//! "low" quality.
//!
//! PLACEHOLDER: the option Puddles at "high" and "medium" shades the water in every frame, with the wind, the drops and the
//! sky's reflection. That is a price a weak computer should not pay, so every quality is drawn as "low" is.
use super::world_ground::GroundQuad;
use std::path::Path;
use std::time::{Duration, Instant};
use zomboid_engine::zombie::iso::iso_puddles::PuddlesNow;
use zomboid_scene::cutaway_view::{CutawayFrame, LightMap};
use zomboid_scene::scene::puddles::{self, PuddleSquare, HEIGHTS_SIDE};
use zomboid_scene::scene::{iso, SceneState};

/// The shader reads the picture of the heights at half of 8.0E-4 a pixel
const UV_PER_PIXEL: f64 = 8.0e-4;
/// What of the shader's uniforms and varyings a puddle's quad takes with it
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Puddle {
    /// the north, west, south and east corner, in pixels from the quad's rect
    pub x: [f32; 4],
    pub y: [f32; 4],
    /// `puddlesDirNE`, `puddlesDirNW` and `pnon` of the corners, four bits each
    pub dirs: u32,
    /// `puddlesSize`, `wetLand` and `muddyPuddles` in 1/65535
    pub size: u32,
    pub wet: u32,
    pub mud: u32,
}

/// puddles_hm.png as RGBA; its heights stay in memory for the sound of the steps too
pub(super) fn load_heights(root: &Path) -> Result<Vec<u8>, String> {
    let path = root.join("media/textures/puddles_hm.png");
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (rgba, w, h) = zomboid_content::atlas::decode_png(&bytes)?;
    if (w, h) != (HEIGHTS_SIDE, HEIGHTS_SIDE) {
        return Err(format!("{}: unexpected size {w}x{h}", path.display()));
    }
    puddles::set_heights(&rgba);
    Ok(rgba)
}

/// What the painted chunks show of the puddles
#[derive(Default)]
pub(super) struct Painted {
    now: PuddlesNow,
    since: Option<Instant>,
}

impl Painted {
    /// FBORenderCell.renderInternal: whether every chunk is to be painted again.
    ///
    /// shortcut: the original repaints the whole screen up to once a second, for each 1/500 of the size or the wetness. Here
    /// it is 1/100 and two seconds, for the ground dries for many minutes after a rain.
    pub(super) fn follow(&mut self, now: PuddlesNow, snow_target: i32) -> bool {
        let step = |v: f32| (v * 100.0).ceil() / 100.0;
        let new = if puddles::shown(now, snow_target) {
            PuddlesNow {
                wet_ground: step(now.wet_ground),
                size: step(now.size),
                muddy: step(now.muddy),
                perf: now.perf,
            }
        } else {
            PuddlesNow::default()
        };
        // the mud alone paints nothing again, as in the original
        let same = (new.wet_ground, new.size, new.perf)
            == (self.now.wet_ground, self.now.size, self.now.perf);
        if same
            || self
                .since
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return false;
        }
        self.now = new;
        self.since = Some(Instant::now());
        true
    }

    pub(super) fn any(&self) -> bool {
        puddles::shown(self.now, 0)
    }

    /// `IsoPuddles.renderToChunkTexture` of a chunk's level
    pub(super) fn quads(
        &self,
        state: &SceneState,
        (wx, wy): (i32, i32),
        level: i32,
        cut: &CutawayFrame,
        light: Option<&LightMap>,
        out: &mut Vec<GroundQuad>,
    ) {
        let part = |v: f32| (v.clamp(0.0, 1.0) * 65535.0) as u32;
        for (at, square) in state.puddle_squares((wx, wy), level, self.now.perf) {
            if cut.hidden.contains(&at) {
                continue;
            }
            // IsoPuddlesGeometry.updateLighting: the vertex lights 0, 3, 2 and 1
            let col = light.and_then(|l| l.get(&at)).map_or([u32::MAX; 4], |l| {
                [0, 3, 2, 1].map(|i| l.verts[i] | 255 << 24)
            });
            let top = iso(at.0 as f32, at.1 as f32, level);
            // the west corner of the tile's box; one pixel to the left, as in IsoPuddlesGeometry.init
            let rect = [top[0] - 65.0, top[1], 128.0, 64.0];
            for (x, y) in strips(at.0, at.1).into_iter().flatten() {
                out.push(GroundQuad {
                    rect,
                    uv: heights_uv(rect, level),
                    square: [wx * 8, wy * 8, level],
                    col,
                    alpha: 1.0,
                    diamond: false,
                    puddle: Some(Puddle {
                        x,
                        y,
                        dirs: dirs(&square),
                        size: part(self.now.size),
                        wet: part(self.now.wet_ground),
                        mud: part(self.now.muddy),
                    }),
                });
            }
        }
    }
}

fn dirs(p: &PuddleSquare) -> u32 {
    let bits = |v: [bool; 4]| (0..4).fold(0, |m, i| m | u32::from(v[i]) << i);
    bits(p.ne) | bits(p.nw) << 4 | bits(p.none) << 8
}

type Corners = ([f32; 4], [f32; 4]);

/// RenderData.addSquare: the tile, and over the seam with the next chunk to the east and to the south a strip of it
fn strips(x: i32, y: i32) -> [Option<Corners>; 3] {
    let (mut cx, mut cy) = ([64.0, 0.0, 64.0, 128.0], [0.0, 32.0, 64.0, 32.0]);
    if x.rem_euclid(8) == 0 {
        for i in [0, 1] {
            cx[i] -= 2.0;
            cy[i] -= 1.0;
        }
    }
    let moved = |by: [(f32, f32); 4]| {
        let x: [f32; 4] = std::array::from_fn(|i| cx[i] + by[i].0);
        let y: [f32; 4] = std::array::from_fn(|i| cy[i] + by[i].1);
        (x, y)
    };
    let (far, near) = ((64.0, 32.0), (6.0, 3.0));
    let east = (x.rem_euclid(8) == 7).then(|| moved([far, far, near, near]));
    let left = |(x, y): (f32, f32)| (-x, y);
    let south =
        (y.rem_euclid(8) == 7).then(|| moved([left(far), left(near), left(near), left(far)]));
    [Some((cx, cy)), east, south]
}

/// Where the shader (`mainImage_LQ` with WOffset and WViewport of the chunk's picture, 1024 pixels wide) reads the heights
/// at the rect's corner, and how far it goes a pixel: to the right, and up. It repeats every whole number.
fn heights_uv(rect: [f32; 4], level: i32) -> [f32; 4] {
    let z = f64::from(level) * 7.0;
    let u = (f64::from(rect[0]) + 512.0 - 90000.0) * UV_PER_PIXEL + z;
    let v = (512.0 - f64::from(rect[1]) - 640000.0) * UV_PER_PIXEL + z;
    let whole = |v: f64| (v * 0.5).rem_euclid(1.0) as f32;
    let by = (UV_PER_PIXEL * 0.5) as f32;
    [whole(u), whole(v), by, -by]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// two tiles side by side read on from each other
    #[test]
    fn the_heights_go_on_from_tile_to_tile() {
        let a = heights_uv([1000.0, 2000.0, 128.0, 64.0], 0);
        let b = heights_uv([1064.0, 2032.0, 128.0, 64.0], 0);
        let near = |x: f32, y: f32| {
            let d = (x - y).rem_euclid(1.0);
            d.min(1.0 - d) < 1.0e-5
        };
        assert!(near(a[0] + 64.0 * a[2], b[0]), "{a:?} {b:?}");
        assert!(near(a[1] + 32.0 * a[3], b[1]), "{a:?} {b:?}");
    }

    #[test]
    fn strips_at_the_edges_of_a_chunk() {
        let count = |x, y| strips(x, y).iter().flatten().count();
        assert_eq!((count(3, 3), count(7, 3), count(-1, 15)), (1, 2, 3));
        // the east strip begins where the tile ends: its north corner is the tile's east one
        let [tile, east, _] = strips(7, 3);
        let (tile, east) = (tile.expect("tile"), east.expect("strip"));
        assert_eq!((east.0[0], east.1[0]), (tile.0[3], tile.1[3]));
    }

    #[test]
    fn painted_again_only_when_it_shows() {
        let mut p = Painted::default();
        let wet = PuddlesNow {
            wet_ground: 0.5,
            ..Default::default()
        };
        assert!(!p.follow(PuddlesNow::default(), 0));
        assert!(!p.follow(wet, 20));
        assert!(p.follow(wet, 0) && p.any());
        assert!(!p.follow(wet, 0));
    }
}
