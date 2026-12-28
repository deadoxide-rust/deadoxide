//! The objects under the cursor, for the session's IsoObjectPicker: zombie.iso.fboRenderChunk.FBORenderObjectPicker.
//! getClickObjects, from the same sprites, cutaway and opacity the frame was drawn with.
//! NOT PORTED: the water shader's squares, corpses, the Vegetation layer (such objects sort with MinusFloor).
use zomboid_engine::zombie::iso::iso_object_picker::{squares_at, ClickObject, ClickObjects};

use super::*;
use crate::cutaway_view::CutawayFrame;

impl Scene {
    /// The list at `cursor` (scene pixels, `iso()`'s), with the squares of it seen so far.
    pub fn objects_under_cursor(
        &self,
        flags: &StaticRenderFlags,
        frame: &CutawayFrame,
        cursor: [f32; 2],
        player_z: i32,
    ) -> (ClickObjects, Vec<(i32, i32, i32)>) {
        let mut out = ClickObjects {
            cursor: (cursor[0], cursor[1]),
            objects: Vec::new(),
        };
        let mut seen = Vec::new();
        let Some(st) = self.state.as_ref() else {
            return (out, seen);
        };
        // IsoUtils.XToIso / YToIso on the pixel the cursor is on
        let (px, py) = (cursor[0].floor(), cursor[1].floor());
        let levels = if player_z < 0 { -32..0 } else { 0..32 };
        for z in levels {
            let wx = (px + 2.0 * py) / 128.0 + 3.0 * z as f32;
            let wy = (px - 2.0 * py) / -128.0 + 3.0 * z as f32;
            for at in squares_at(wx, wy, z) {
                let Some(sq) = st.get_grid_square(at.0, at.1, at.2) else {
                    continue;
                };
                if frame.hidden.contains(&at) {
                    continue;
                }
                if sq.save.as_ref().is_some_and(|s| s.vis & 1 != 0) {
                    seen.push(at);
                }
                for index in 0..sq.objects.len() {
                    out.objects
                        .extend(self.click_object(st, flags, frame, at, index, cursor));
                }
            }
        }
        out.sort();
        (out, seen)
    }

    /// One object's ClickObject; None when it is not drawn or its rectangle does not hold the cursor.
    fn click_object(
        &self,
        st: &SceneState,
        flags: &StaticRenderFlags,
        frame: &CutawayFrame,
        at: (i32, i32, i32),
        index: usize,
        cursor: [f32; 2],
    ) -> Option<ClickObject> {
        let sq = st.get_grid_square(at.0, at.1, at.2)?;
        let object = &sq.objects[index];
        let key = (at.0, at.1, at.2, index as u32);
        // shouldIgnoreCutawayWall: a cut wall is not clicked; a door is, and a frame or player-built window without glass
        let door = matches!(object.kind, ObjectKind::IsoDoor(_));
        let frame_without_window = match &object.kind {
            ObjectKind::IsoWindowFrame { north } => !sq.objects.iter().any(
                |o| matches!(&o.kind, ObjectKind::IsoWindow(w) if o.special && w.north == *north),
            ),
            _ => false,
        };
        if frame.hidden_objects.contains(&key)
            || (frame.objects.contains_key(&key) && !door && !frame_without_window)
        {
            return None;
        }
        let sprite_of = |r: SpriteRef| {
            let name = st.world.sprites.sprite(r).name.as_ref()?;
            self.atlas.sprites.get(name)
        };
        let sprite = sprite_of(object.sprite?)?;
        let pos = iso(at.0 as f32, at.1 as f32, at.2);
        let x = (pos[0] - (sprite.orig_w / 2) as f32) as i32;
        let y =
            (pos[1] + TILE_H as f32 - sprite.orig_h as f32 - object.render_y_offset * 2.0) as i32;
        let (u, v) = (cursor[0] - x as f32, cursor[1] - y as f32);
        if u < 0.0 || v < 0.0 || u > sprite.orig_w as f32 || v > sprite.orig_h as f32 {
            return None;
        }
        let info = self.fbo_object_info(at, index, flags)?;
        use StaticRenderLayer as L;
        let layer = match info.layer {
            L::Floor | L::TranslucentFloor => 0,
            L::MinusFloor | L::Translucent => 3,
            L::WorldItem => 4,
            L::MinusFloorSE | L::TranslucentSE => 5,
        };
        let (u, v) = (u as i32, v as i32);
        let hit = |s: &zomboid_content::atlas::Sprite, u: i32, v: i32| {
            let (u, v) = (u - s.off_x, v - s.off_y);
            u >= 0
                && v >= 0
                && u < s.w
                && v < s.h
                && self.atlas_alpha_hit(s.layer, s.ax + u as u32, s.ay + v as u32)
        };
        let overlay = overlay_sprite(object).and_then(sprite_of);
        let clicked = |v: i32| overlay.is_some_and(|o| hit(o, u, v)) || hit(sprite, u, v);
        let mask = clicked(v);
        let column = !mask
            && matches!(
                object.kind,
                ObjectKind::IsoWindow(_)
                    | ObjectKind::IsoWindowFrame { .. }
                    | ObjectKind::IsoThumpable(_)
            )
            && (0..=v).rev().any(clicked)
            && (v..sprite.orig_h).any(clicked);
        Some(ClickObject {
            at,
            index,
            x,
            y,
            width: sprite.orig_w,
            height: sprite.orig_h,
            texture_y: sprite.off_y,
            texture_height: sprite.h,
            layer,
            target_alpha: frame.alphas.get(&key).copied().unwrap_or(info.alpha),
            mask,
            column,
        })
    }

    /// The window at `objects[index]` of `square` as a character standing at `start` works it: the edge between them.
    pub fn window_worked_from(
        &self,
        start: (i32, i32, i32),
        square: (i32, i32, i32),
        index: usize,
    ) -> std::result::Result<WindowTarget, String> {
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let object = st
            .get_grid_square(square.0, square.1, square.2)
            .and_then(|q| q.objects.get(index));
        let Some(ObjectKind::IsoWindow(w)) = object.map(|o| &o.kind) else {
            return Err("not a window".into());
        };
        let dir = match (start == square, w.north) {
            (true, true) => IsoDirections::N,
            (true, false) => IsoDirections::W,
            (false, true) => IsoDirections::S,
            (false, false) => IsoDirections::E,
        };
        checked_window(st, start, dir, square, index)
    }

    /// ClimbThroughWindowState through a window's empty frame, or a thumpable with a window, seen from `start`: the
    /// script's canClimbThrough said yes. NOT PORTED: the fall where there is no floor, and furniture behind it.
    pub fn frame_climb_span(
        &self,
        start: (i32, i32, i32),
        (x, y, z): (i32, i32, i32),
        index: usize,
    ) -> std::result::Result<TraversalSpan, String> {
        use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let object = st
            .get_grid_square(x, y, z)
            .and_then(|q| q.objects.get(index));
        let north = match object.map(|o| &o.kind) {
            Some(ObjectKind::IsoWindowFrame { north }) => *north,
            Some(ObjectKind::IsoThumpable(t)) => t.north,
            _ => return Err("not a window's frame".into()),
        };
        let other = if north { (x, y - 1, z) } else { (x - 1, y, z) };
        let end = if start == (x, y, z) {
            other
        } else if start == other {
            (x, y, z)
        } else {
            return Err("the player is not beside the frame".into());
        };
        let to = st
            .get_grid_square(end.0, end.1, end.2)
            .ok_or("the other side is not resident")?;
        let blocked = [F::solid, F::solidtrans, F::water];
        if blocked.iter().any(|f| to.has(*f))
            || !to.treat_as_solid_floor(&st.world.alias)
            || to.has_stairs()
            || to.get_sloped_surface_direction(&st.world.alias).is_some()
        {
            return Err("no plain floor behind the frame".into());
        }
        Ok((start, end))
    }

    /// zombie.iso.objects.IsoLightSwitch.switchLight of a script's request: the switch, and the room's light with its
    /// other switches.
    pub fn switch_light(
        &mut self,
        at: (i32, i32, i32),
        index: usize,
        active: bool,
    ) -> std::result::Result<(), String> {
        use zomboid_engine::zombie::iso::chunk_save::ClassSave;
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        if !can_change_chunks(st, at, 0) {
            return Err("a chunk that is not written back".into());
        }
        let sq = st
            .get_grid_square(at.0, at.1, at.2)
            .ok_or("square not resident")?;
        let object = sq.objects.get(index).ok_or("object removed")?;
        if !matches!(object.kind, ObjectKind::IsoLightSwitch) {
            return Err("object replaced".into());
        }
        let light_room = match object.save.as_ref().map(|s| &s.class) {
            Some(ClassSave::LightSwitch(l)) => l.light_room,
            _ => true,
        };
        let room = sq.room.filter(|_| light_room);
        if let Some(room) = room {
            let def = st.world.meta_grid.iso_rooms[room].def;
            st.world.meta_grid.room_mut(def).lights_active = active;
        }
        for chunk in &mut st.chunks {
            let key = (chunk.wx, chunk.wy);
            let mut changed = false;
            for z in chunk.get_min_level()..=chunk.get_max_level() {
                for i in 0..64 {
                    let Some(sq) = chunk.get_grid_square_mut(i % 8, i / 8, z) else {
                        continue;
                    };
                    let here = (sq.x, sq.y, sq.z) == at;
                    let in_room = room.is_some() && sq.room == room;
                    for (n, o) in sq.objects.iter_mut().enumerate() {
                        if !(in_room || here && n == index) {
                            continue;
                        }
                        if let Some(ClassSave::LightSwitch(l)) =
                            o.save.as_mut().map(|s| &mut s.class)
                        {
                            l.activated = active;
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                if let Some(stream) = st.stream.as_mut() {
                    stream.dirty.insert(key);
                }
                self.stream_touched.insert(key);
            }
        }
        Ok(())
    }
}
