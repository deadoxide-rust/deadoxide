//! zombie.iso.IsoPuddlesGeometry of the scene's squares, and how deep the puddle of one is
//! (`IsoGridSquare.getPuddlesInGround`).
//!
//! PLACEHOLDER: the picture of "low" quality is the only one drawn, whatever the option Puddles says, so the depth is
//! always the one of that picture too: what is heard is what is seen.
use super::SceneState;
use std::sync::OnceLock;
use zomboid_engine::zombie::iso::iso_grid_square::{GetSquare as _, IsoGridSquare};
use zomboid_engine::zombie::iso::iso_puddles::PuddlesNow;
use zomboid_engine::zombie::iso::iso_puddles_compute::{compute_puddle, Puddle};
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;

/// The side of media/textures/puddles_hm.png
pub const HEIGHTS_SIDE: u32 = 1024;
/// puddles_hm.png: red, green and blue
static HEIGHTS: OnceLock<Vec<[u8; 3]>> = OnceLock::new();

/// The heights of puddles_hm.png, read once by whoever draws it.
pub fn set_heights(rgba: &[u8]) {
    HEIGHTS.get_or_init(|| {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2]])
            .collect()
    });
}

/// The puddle of a square: at its north, west, south and east corner whether the ruts of a road lead north-east or
/// north-west, whether there is none (`pda`), and where water does not reach (`pnon`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PuddleSquare {
    pub ne: [bool; 4],
    pub nw: [bool; 4],
    pub all: [bool; 4],
    pub none: [bool; 4],
}

impl PuddleSquare {
    /// IsoPuddlesGeometry.setFlags
    fn set_flags(&mut self, i: usize, flags: u8) {
        self.ne[i] = flags & 2 != 0;
        self.nw[i] = flags & 4 != 0;
        self.all[i] = flags & 8 != 0;
        self.none[i] = false;
    }

    /// The values are 0 or 1: a sum over 0 is any of them.
    fn any(&self) -> bool {
        (0..4).any(|i| self.ne[i] || self.nw[i] || self.all[i] || self.none[i])
    }
}

/// zombie.iso.IsoPuddles.shouldRenderPuddles, and `!FBORenderSnow.isSnowAnywhere()`
pub fn shown(now: PuddlesNow, snow_target: i32) -> bool {
    snow_target <= 0 && now.perf != 3 && (now.wet_ground != 0.0 || now.size != 0.0)
}

impl SceneState {
    /// `isInARoom`. NOT PORTED: the rooms the player built (`IsoWorldRegion.isPlayerRoom`).
    fn in_a_room(sq: &IsoGridSquare) -> bool {
        sq.room_id != -1
    }

    /// zombie.iso.IsoGridSquare.getPuddlesDir: 2 and 4 for the two directions a road's painted lines show
    fn puddles_dir(&self, sq: &IsoGridSquare) -> u8 {
        if Self::in_a_room(sq) {
            return 1;
        }
        let mut dir = 8;
        let attached = sq
            .objects
            .iter()
            .filter_map(|o| o.attached_anim_sprite.as_ref());
        for &sprite in attached.flatten() {
            let Some(name) = self.world.sprites.sprite(sprite).name.as_deref() else {
                continue;
            };
            match name.strip_prefix("street_trafficlines_01_") {
                Some("2" | "6" | "22" | "32") => dir = 4,
                Some("4" | "0" | "16") => dir = 2,
                _ => {}
            }
        }
        dir
    }

    /// zombie.iso.IsoPuddlesGeometry.init and shouldRender: None where there is no puddle.
    ///
    /// The original asks an inner square twice and has water on it the second time, with `pnon` 1 at every corner: that
    /// puddle has no colour at all, so it is none here.
    pub fn puddle_square(&self, sq: &IsoGridSquare, perf: i32) -> Option<PuddleSquare> {
        if sq.has(F::water) {
            return None;
        }
        let at = |dx, dy| self.get_grid_square(sq.x + dx, sq.y + dy, sq.z);
        let mut p = PuddleSquare::default();
        if sq.has(F::exterior) && !sq.has_sloped_surface(&self.world.alias) {
            p.all = [true; 4];
            if perf <= 1 {
                let around = [
                    at(-1, 0),
                    at(-1, -1),
                    at(0, -1),
                    at(-1, 1),
                    at(0, 1),
                    at(1, 1),
                    at(1, 0),
                    at(1, -1),
                ];
                if let [Some(w), Some(nw), Some(n), Some(sw), Some(s), Some(se), Some(e), Some(ne)] =
                    around
                {
                    let [w, nw, n, sw, s, se, e, ne] =
                        [w, nw, n, sw, s, se, e, ne].map(|q| self.puddles_dir(q));
                    p.set_flags(0, w | nw | n);
                    p.set_flags(1, w | sw | s);
                    p.set_flags(2, s | se | e);
                    p.set_flags(3, e | ne | n);
                }
            }
        }
        if p.any() {
            return Some(p);
        }
        // IsoPuddles.leakingPuddlesInTheRoom
        if perf != 0 {
            return None;
        }
        let (w, nw, n, sw) = (at(-1, 0)?, at(-1, -1)?, at(0, -1)?, at(-1, 1)?);
        let (s, se, e, ne) = (at(0, 1)?, at(1, 1)?, at(1, 0)?, at(1, -1)?);
        if ![w, n, s, e].iter().any(|q| q.has(F::exterior)) {
            return None;
        }
        p.none = [true; 4];
        let mut open = |wall: bool, side: &IsoGridSquare, a: usize, b: usize| {
            if !wall && side.has(F::exterior) {
                p.none[a] = false;
                p.none[b] = false;
                p.all = [true; 4];
            }
        };
        open(sq.has(F::collideW), w, 0, 1);
        open(s.has(F::collideN), s, 1, 2);
        open(e.has(F::collideW), e, 2, 3);
        open(sq.has(F::collideN), n, 3, 0);
        for (wall, corner, i) in [
            (n.has(F::collideW), nw, 0),
            (s.has(F::collideW), sw, 1),
            (sw.has(F::collideN), sw, 1),
            (se.has(F::collideN), se, 2),
            (se.has(F::collideW), se, 2),
            (ne.has(F::collideW), ne, 3),
            (e.has(F::collideN), ne, 3),
            (w.has(F::collideN), nw, 0),
        ] {
            if wall || !corner.has(F::exterior) {
                p.none[i] = true;
                p.all = [true; 4];
            }
        }
        Some(p)
    }

    /// The squares of a chunk's level with a puddle on their floor (`FBORenderCell.renderPuddlesToChunkTexture`)
    pub fn puddle_squares(
        &self,
        (wx, wy): (i32, i32),
        level: i32,
        perf: i32,
    ) -> Vec<((i32, i32, i32), PuddleSquare)> {
        let mut out = Vec::new();
        if level > 0 && perf > 0 {
            return out;
        }
        for y in wy * 8..wy * 8 + 8 {
            for x in wx * 8..wx * 8 + 8 {
                let Some(sq) = self.get_grid_square(x, y, level) else {
                    continue;
                };
                let floor = sq.get_floor(&self.world.sprites);
                let sprite = floor.and_then(|i| sq.objects.get(i)?.sprite);
                // ObjectRenderLayer.TranslucentFloor. NOT PORTED: the puddles over such a floor
                let covered = sprite.is_some_and(|s| {
                    let properties = &self.world.sprites.sprite(s).properties;
                    !properties.has(F::transparentFloor)
                });
                if !covered {
                    continue;
                }
                if let Some(p) = self.puddle_square(sq, perf) {
                    out.push(((x, y, level), p));
                }
            }
        }
        out
    }

    /// zombie.iso.IsoGridSquare.getPuddlesInGround. Worked out at each step instead of kept in the square.
    pub fn puddles_in_ground(&self, at: (i32, i32, i32)) -> f32 {
        let Some(sq) = self.get_grid_square(at.0, at.1, at.2) else {
            return -1.0;
        };
        if Self::in_a_room(sq) {
            return -1.0;
        }
        let now = self.puddles;
        if now.size <= 0.0 || now.perf == 3 {
            return -0.1;
        }
        let p = self.puddle_square(sq, now.perf).unwrap_or_default();
        let half = |v: [bool; 4]| (f32::from(v[0]) + f32::from(v[2])) * 0.5;
        let puddle = Puddle {
            at,
            use_shaders: true,
            perf_puddles: now.perf,
            perf_puddles_on_load: now.perf,
            puddles_size: now.size,
            // the camera's place and size cancel each other in the original
            shader_offset: [0.0, 0.0, 1.0, 1.0],
            camera: (0.0, 0.0, 1, 1),
            dirs: (half(p.ne), half(p.nw), half(p.all)),
        };
        let side = HEIGHTS_SIDE as usize;
        let pixel = |u: f32, v: f32| {
            let x = ((u * side as f32) as usize).min(side - 1);
            let y = ((v * side as f32) as usize).min(side - 1);
            HEIGHTS.get()?.get(y * side + x).copied()
        };
        compute_puddle(&puddle, true, &pixel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_of_a_corner() {
        let mut p = PuddleSquare::default();
        assert!(!p.any());
        // a neighbour in a room says 1, which is no direction
        p.set_flags(0, 1);
        assert!(!p.any());
        p.set_flags(1, 1 | 2 | 8);
        assert_eq!((p.ne[1], p.nw[1], p.all[1]), (true, false, true));
        assert!(p.any());
    }

    #[test]
    fn shown_when_wet_and_without_snow() {
        let wet = PuddlesNow {
            wet_ground: 0.5,
            ..Default::default()
        };
        assert!(shown(wet, 0));
        assert!(!shown(wet, 10));
        assert!(!shown(PuddlesNow { perf: 3, ..wet }, 0));
        assert!(!shown(PuddlesNow::default(), 0));
    }
}
