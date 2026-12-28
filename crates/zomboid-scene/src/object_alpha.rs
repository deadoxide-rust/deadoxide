//! The opacity of the objects near the player: `FBORenderCell.calculateObjectTargetAlpha` (a door or a window in a
//! cutaway wall, what stands against that wall in another room, the furniture in front of the character) and the squares
//! it reads, `calculateObjectsObscuringPlayer`. Ported from the Java text; no oracle case covers it yet.
//! PLACEHOLDER: an object takes its target at once (the original fades `alpha` to it, `fadingInSquares`); the character
//! never sits on a chair or lies on a bed; an open door outside a cut wall keeps the alpha `fbo_render_info` gives it.
use std::collections::BTreeMap;

use zomboid_content::atlas::Atlas;
use zomboid_engine::zombie::core::math::pz_math::fastfloor;
use zomboid_engine::zombie::iso::fbo_render_chunk::fbo_render_cutaways::{
    Env, FboRenderCutaways, Sq,
};
use zomboid_engine::zombie::iso::fbo_render_chunk::fbo_render_levels::{x_to_screen, y_to_screen};
use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
use zomboid_engine::zombie::iso::iso_object::{IsoObject, ObjectKind};
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use zomboid_engine::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;

use crate::cutaway_view::{has_flag, is_window_or_window_frame, tile_type, LightMap, TILE_SCALE};

/// (x, y, z, object index in the square) -> its target alpha, where that is below 1. The renderer reads it for the
/// objects of the MinusFloor and Translucent layers only, as the original does.
pub type ObjectAlphas = BTreeMap<(i32, i32, i32, u32), f32>;

/// What the frame's alphas are computed from.
pub(crate) struct AlphaFrame<'a, 'e> {
    pub e: &'a Env<'e>,
    pub cut: &'a FboRenderCutaways,
    pub light: Option<&'a LightMap>,
    pub atlas: &'a Atlas,
    /// `frameState.camCharacterX/Y/Z`
    pub player: (f32, f32, f32),
}

fn is_stairs_north(t: T) -> bool {
    matches!(t, T::stairsTN | T::stairsMN | T::stairsBN)
}

fn is_stairs_west(t: T) -> bool {
    matches!(t, T::stairsTW | T::stairsMW | T::stairsBW)
}

/// `BarricadeAble.isNorth` of an object that is one.
fn barricadeable_north(o: &IsoObject) -> Option<bool> {
    match &o.kind {
        ObjectKind::IsoDoor(d) => Some(d.north),
        ObjectKind::IsoWindow(w) => Some(w.north),
        ObjectKind::IsoWindowFrame { north } => Some(*north),
        _ => None,
    }
}

impl AlphaFrame<'_, '_> {
    fn camera_square(&self) -> Option<&IsoGridSquare> {
        let (x, y, z) = self.player;
        self.e.sq(fastfloor(x), fastfloor(y), fastfloor(z))
    }

    /// FBORenderCell.isPotentiallyObscuringObject
    fn is_potentially_obscuring(&self, square: &IsoGridSquare, o: &IsoObject) -> bool {
        if matches!(o.kind, ObjectKind::IsoWorldInventoryObject) {
            return false;
        }
        let Some(sprite) = o.sprite.map(|s| self.e.sm.sprite(s)) else {
            return false;
        };
        let p = &sprite.properties;
        if p.has(F::water) {
            return false;
        }
        if p.has(F::attachedSurface) && (square.has(F::solid) || square.has(F::solidtrans)) {
            return true;
        }
        if p.has(F::attachedE) || p.has(F::attachedS) || p.has(F::attachedCeiling) {
            return true;
        }
        if !o.containers.is_empty() || o.save.as_ref().is_some_and(|s| !s.containers.is_empty()) {
            return true;
        }
        let on_stairs = || {
            self.camera_square().is_some_and(|s| {
                s.objects.iter().any(|o| {
                    let t = tile_type(self.e, o);
                    is_stairs_north(t) || is_stairs_west(t)
                })
            })
        };
        if is_stairs_north(sprite.tile_type) {
            return !on_stairs() && square.x > fastfloor(self.player.0);
        }
        if is_stairs_west(sprite.tile_type) {
            return !on_stairs() && square.y > fastfloor(self.player.1);
        }
        sprite.solid || sprite.solid_trans
    }

    /// FBORenderCell.isSquareObscuringPlayer(int, IsoGridSquare), with PerPlayerData.isObjectObscuringPlayer over the
    /// character's box (calculatePlayerRenderBounds)
    fn square_obscures(&self, square: &IsoGridSquare) -> bool {
        let (px, py, pz) = self.player;
        let bounds_x = x_to_screen(px, py, TILE_SCALE) - 64.0;
        let bounds_y = y_to_screen(px, py, pz, 0, TILE_SCALE) - 224.0;
        let (x, y) = (square.x as f32, square.y as f32);
        let screen_x = x_to_screen(x, y, TILE_SCALE);
        let screen_y = y_to_screen(x, y, square.z as f32, 0, TILE_SCALE);
        square.objects.iter().any(|o| {
            if !self.is_potentially_obscuring(square, o) {
                return false;
            }
            let name = o.sprite.and_then(|s| self.e.sm.sprite(s).name.as_deref());
            let Some(t) = name.and_then(|n| self.atlas.sprites.get(n)) else {
                return false;
            };
            // IsoObject.offsetX = 32 * tileScale, offsetY = 96 * tileScale
            let offset_y = 96.0 * TILE_SCALE as f32 + o.render_y_offset * 2.0;
            let tx = screen_x - 32.0 * TILE_SCALE as f32 + t.off_x as f32;
            let ty = screen_y - offset_y + t.off_y as f32;
            tx < bounds_x + 128.0
                && tx + t.w as f32 > bounds_x
                && ty < bounds_y + 256.0
                && ty + t.h as f32 > bounds_y
        })
    }

    /// FBORenderCell.calculateObjectsObscuringPlayer (with testSquareObscuringPlayer, addObscuringStairObjects and the
    /// other tiles of a sprite grid)
    fn squares_obscuring_player(&self) -> Vec<Sq> {
        let mut out: Vec<Sq> = Vec::new();
        let Some((x, y, z)) = self.camera_square().map(|s| (s.x, s.y, s.z)) else {
            return out;
        };
        let mut tested = vec![(x, y)];
        for i in 1..=3 {
            tested.extend([
                (x + i, y + i),
                (x - 1 + i, y + i),
                (x + i, y - 1 + i),
                (x - 1 + i, y + 1 + i),
                (x + 1 + i, y - 1 + i),
            ]);
        }
        for (x, y) in tested {
            if let Some(s) = self.e.sq(x, y, z) {
                if !out.contains(&(x, y, z)) && self.square_obscures(s) {
                    out.push((x, y, z));
                }
            }
        }
        let mut i = 0;
        while i < out.len() {
            let (x, y, z) = out[i];
            i += 1;
            let Some(square) = self.e.sq(x, y, z) else {
                continue;
            };
            let mut more: Vec<Sq> = Vec::new();
            for o in &square.objects {
                if !self.is_potentially_obscuring(square, o) {
                    continue;
                }
                let along = match tile_type(self.e, o) {
                    T::stairsTN | T::stairsTW => 0..=2,
                    T::stairsMN | T::stairsMW => -1..=1,
                    T::stairsBN | T::stairsBW => -2..=0,
                    _ => 0..=0, // itself, already in the list
                };
                let north = is_stairs_north(tile_type(self.e, o));
                more.extend(along.map(|d| if north { (x, y + d, z) } else { (x + d, y, z) }));
                let Some(r) = o.sprite else { continue };
                if let Some(grid) = self.e.sm.sprite(r).sprite_grid {
                    let g = self.e.sm.grid(grid);
                    let at = (
                        g.get_sprite_grid_pos_x(r),
                        g.get_sprite_grid_pos_y(r),
                        g.get_sprite_grid_pos_z(r),
                    );
                    for gz in 0..g.get_levels() {
                        for gy in 0..g.get_height() {
                            for gx in 0..g.get_width() {
                                // the original asks getSprite(x, y): level 0
                                if g.get_sprite(gx, gy, 0).is_some() {
                                    more.push((x - at.0 + gx, y - at.1 + gy, z - at.2 + gz));
                                }
                            }
                        }
                    }
                }
            }
            for s in more {
                if !out.contains(&s) && self.e.sq(s.0, s.1, s.2).is_some() {
                    out.push(s);
                }
            }
        }
        out
    }

    /// IsoGridSquare.calculateWallAlphaCommon for a door, open or not, in a cut wall: 0.4, or 0 when
    /// FBORenderCell.renderMinusFloor_DoorOrWall has not seen it (bHasSeenDoorN / bHasSeenDoorW: the first window or door
    /// of that side on the square is a door, and the player could see the square or the one behind the wall).
    fn cut_door_alpha(&self, square: &IsoGridSquare, o: &IsoObject, flags: i32) -> Option<f32> {
        let sprite = self.e.sm.sprite(o.sprite?);
        if sprite.cut_w && sprite.cut_n {
            return None;
        }
        let west = match sprite.tile_type {
            T::doorFrW | T::doorW => true,
            T::doorFrN | T::doorN if !sprite.cut_w => false,
            _ => return None,
        };
        if flags & if west { 2 } else { 1 } == 0 {
            return None;
        }
        let door = |o: &IsoObject| {
            let wall = if west { F::DoorWallW } else { F::DoorWallN };
            match tile_type(self.e, o) {
                T::doorFrW | T::doorW if west => true,
                T::doorFrN | T::doorN if !west => true,
                _ => has_flag(self.e, o, wall),
            }
        };
        let window = |o: &IsoObject| is_window_or_window_frame(self.e, o, !west);
        let first = square.objects.iter().find(|o| window(o) || door(o));
        let (x, y, z) = (square.x, square.y, square.z);
        let behind = if west { (x - 1, y) } else { (x, y - 1) };
        let could_see = |x, y| self.e.vis.is_could_see(0, x, y, z);
        let seen = first.is_some_and(|o| !window(o))
            && (could_see(x, y)
                || self.e.sq(behind.0, behind.1, z).is_some() && could_see(behind.0, behind.1));
        Some(if seen { 0.4 } else { 0.0 })
    }

    /// FBORenderCell.calculateObjectTargetAlpha for an object that is not an open door.
    fn target_alpha(&self, square: &IsoGridSquare, i: usize, flags: i32, obscuring: bool) -> f32 {
        let o = &square.objects[i];
        let Some(sprite) = o.sprite.map(|s| self.e.sm.sprite(s)) else {
            return 1.0;
        };
        let t = sprite.tile_type;
        let west = matches!(t, T::doorFrW | T::doorW) || sprite.cut_w;
        let north = matches!(t, T::doorFrN | T::doorN) || sprite.cut_n;
        if west || north {
            // calculateObjectTargetAlpha_DoorOrWall (a fascia that hides is `CutawayFrame::hidden_objects`)
            if sprite.cut_w && sprite.cut_n {
                return 1.0;
            }
            if let Some(alpha) = self.cut_door_alpha(square, o, flags) {
                return alpha;
            }
            let bit = if west { 2 } else { 1 };
            if !matches!(o.kind, ObjectKind::IsoWindow(_)) || flags & bit == 0 {
                return 1.0;
            }
            // hasSeenWindowW/N
            let seen_window = || {
                let mut all = square.objects.iter();
                all.any(|o| is_window_or_window_frame(self.e, o, !west))
            };
            return if seen_window() { 0.4 } else { 0.0 };
        }
        self.not_door_or_wall(square, o, i, flags, obscuring)
    }

    /// FBORenderCell.calculateObjectTargetAlpha_NotDoorOrWall
    fn not_door_or_wall(
        &self,
        square: &IsoGridSquare,
        o: &IsoObject,
        i: usize,
        flags: i32,
        obscuring: bool,
    ) -> f32 {
        let has = |f| has_flag(self.e, o, f);
        let t = tile_type(self.e, o);
        if matches!(o.kind, ObjectKind::IsoCurtain(_)) {
            if let Some((s, k)) = self.curtain_attached_to(square, i, t) {
                let dark = |s: &IsoGridSquare| {
                    let l = self.light.and_then(|m| m.get(&(s.x, s.y, s.z)));
                    l.map_or(0.0, |l| l.target_dark_multi)
                };
                if dark(square) <= dark(s) {
                    let flags = s.get_player_cutaway_flag(0, self.e.current_time_millis, true);
                    return self.not_door_or_wall(s, &s.objects[k], k, flags, obscuring);
                }
            }
        }
        // NOT PORTED: an IsoBarricade takes the alpha of the object it bars
        if let ObjectKind::IsoWindow(_) | ObjectKind::IsoWindowFrame { .. } = o.kind {
            return self.window_alpha(square, barricadeable_north(o) == Some(true), flags);
        }
        let camera = self.camera_square();
        let roof = matches!(t, T::WestRoofB | T::WestRoofM | T::WestRoofT);
        let at = (square.x, square.y, square.z);
        if roof
            && fastfloor(self.player.2) == square.z
            && square.room.is_none()
            && self.cut.can_building_square_occlude_player(self.e, at, 0)
        {
            return 0.05;
        }
        if camera.is_none_or(|c| c.room != square.room) {
            let (cut_n, cut_w) = (square.has(F::cutN), square.has(F::cutW));
            let cutaway = cut_n && flags & 1 != 0 || cut_w && flags & 2 != 0;
            if cutaway {
                let seen = self.e.vis.is_can_see(0, square.x, square.y, square.z);
                return if seen { 0.25 } else { 0.0 };
            }
        }
        if !obscuring {
            return 1.0;
        }
        let table_top = o
            .sprite
            .is_some_and(|s| self.e.sm.sprite(s).properties.is_table_top(self.e.alias));
        if table_top {
            0.66
        } else if !self.is_potentially_obscuring(square, o) {
            1.0
        } else if has(F::attachedCeiling) {
            0.25
        } else if is_stairs_north(t) || is_stairs_west(t) {
            0.5
        } else {
            0.66
        }
    }

    /// FBORenderCell.calculateWindowTargetAlpha. The branch for a target alpha of 0 is unreachable here: this never
    /// gives a window less than 0.1.
    fn window_alpha(&self, square: &IsoGridSquare, north: bool, flags: i32) -> f32 {
        if !(flags & 1 != 0 && north || flags & 2 != 0 && !north) {
            return 1.0;
        }
        let dx = self.player.0 - (square.x as f32 + 0.5);
        let dy = self.player.1 - (square.y as f32 + 0.5);
        let distance_squared = (dx * dx + dy * dy).min(25.0);
        let fade: f32 = 0.1 + (0.75 - 0.1) * (1.0 - distance_squared / 25.0);
        // shortcut: in steps of 0.05, as every change makes the chunk again; the original recomputes it only when
        // something else invalidates the chunk
        (fade.max(0.1) * 20.0).round() / 20.0
    }

    /// IsoCurtain.getObjectAttachedTo: the square and the index of the window or door the curtain hangs on.
    fn curtain_attached_to<'s>(
        &'s self,
        square: &'s IsoGridSquare,
        index: usize,
        t: T,
    ) -> Option<(&'s IsoGridSquare, usize)> {
        let (s, end, north) = match t {
            T::curtainW => (square, index, false),
            T::curtainN => (square, index, true),
            T::curtainE => (
                self.e.sq(square.x + 1, square.y, square.z)?,
                usize::MAX,
                false,
            ),
            T::curtainS => (
                self.e.sq(square.x, square.y + 1, square.z)?,
                usize::MAX,
                true,
            ),
            _ => return None,
        };
        let end = end.min(s.objects.len());
        let k = (0..end)
            .rev()
            .find(|&k| barricadeable_north(&s.objects[k]) == Some(north))?;
        Some((s, k))
    }

    /// The alphas below 1 of the squares whose flag is not 0, of the squares with a curtain on one of them, of those in
    /// front of the character and of the `roofs` over the camera's level.
    pub(crate) fn run(&self, flagged: &BTreeMap<Sq, i32>, roofs: &[Sq]) -> ObjectAlphas {
        let obscuring = self.squares_obscuring_player();
        let mut squares: Vec<Sq> = flagged.keys().copied().collect();
        squares.extend(
            flagged
                .keys()
                .flat_map(|&(x, y, z)| [(x - 1, y, z), (x, y - 1, z)]),
        );
        squares.extend(&obscuring);
        squares.extend(roofs);
        squares.sort_unstable();
        squares.dedup();
        let mut out = ObjectAlphas::new();
        for s in squares {
            let Some(square) = self.e.sq(s.0, s.1, s.2) else {
                continue;
            };
            let flags = flagged.get(&s).copied().unwrap_or(0);
            let obscures = obscuring.contains(&s);
            for (i, o) in square.objects.iter().enumerate() {
                if matches!(&o.kind, ObjectKind::IsoDoor(d) if d.open) {
                    if let Some(alpha) = self.cut_door_alpha(square, o, flags) {
                        out.insert((s.0, s.1, s.2, i as u32), alpha);
                    }
                    continue;
                }
                let alpha = self.target_alpha(square, i, flags, obscures);
                if alpha < 1.0 {
                    out.insert((s.0, s.1, s.2, i as u32), alpha);
                }
            }
        }
        out
    }
}
