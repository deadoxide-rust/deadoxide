//! zombie.vehicles.BaseVehicle: attachments, trailers and the towing constraint. The id of a constraint is this port's
//! own (`VehicleWorld::next_constraint`): the physics library gives its own when `WorldSimulation` runs the call.
use std::rc::{Rc, Weak};

use super::sounds::play_world_sound;
use super::stats::get_weight;
use super::vehicle::VehicleObject;
use super::{BulletCall, Cx};
use crate::org::joml::vector3f::Vector3f;
use crate::se::krka::kahlua::vm::object::Userdata;
use crate::zombie::core::math::pz_math;
use crate::zombie::lua::crafting::item_ops::{conditions, set_condition};
use crate::zombie::lua::exposed_methods::npe;
use crate::zombie::lua::exposed_player::square_object;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::floor_items::add_world_inventory_item;
use crate::zombie::lua::item_place::{do_remove_item, not_ported, read_item, values_of};
use crate::zombie::lua::new_game_player::{client, shared};
use crate::zombie::scripting::objects::model_attachment::ModelAttachment;

fn add(a: Vector3f, b: Vector3f) -> Vector3f {
    Vector3f::new(a.x + b.x, a.y + b.y, a.z + b.z)
}

impl VehicleObject {
    /// VehicleScript.getAttachmentById
    pub fn attachment(&self, id: Option<&str>) -> Option<ModelAttachment> {
        let (script, id) = (self.script()?, id?);
        script.attachments.iter().find(|a| a.id == id).cloned()
    }
    /// zombie.vehicles.BaseVehicle.getAttachmentLocalPos
    pub fn get_attachment_local_pos(&self, id: Option<&str>) -> Option<Vector3f> {
        let v = self.attachment(id)?.offset;
        let script = self.script()?;
        Some(script.models.first().map_or(v, |m| add(v, m.offset)))
    }
    pub fn get_attachment_world_pos(&self, cx: &Cx, id: Option<&str>) -> Option<Vector3f> {
        Some(self.get_world_pos(cx, self.get_attachment_local_pos(id)?))
    }
    /// zombie.vehicles.BaseVehicle.getPlayerTrailerLocalPos
    fn get_player_trailer_local_pos(&self, id: Option<&str>, left: bool) -> Option<Vector3f> {
        let attach = self.attachment(id)?;
        let script = self.script()?;
        let (ext, com) = (script.extents, script.center_of_mass_offset);
        let mut x = com.x + ext.x / 2.0 + 0.3 + 0.05;
        if !left {
            x *= -1.0;
        }
        Some(if attach.offset.z > 0.0 {
            Vector3f::new(x, 0.0, com.z + ext.z / 2.0 + 0.3 + 0.05)
        } else {
            Vector3f::new(x, 0.0, com.z - (ext.z / 2.0 + 0.3 + 0.05))
        })
    }
    /// zombie.vehicles.BaseVehicle.getPlayerTrailerWorldPos
    pub fn get_player_trailer_world_pos(
        &self,
        cx: &mut Cx,
        id: Option<&str>,
        left: bool,
    ) -> Result<Option<Vector3f>, Fail> {
        let Some(local) = self.get_player_trailer_local_pos(id, left) else {
            return Ok(None);
        };
        let mut v = self.get_world_pos(cx, local);
        let z = pz_math::fastfloor(self.xyz().2);
        v.z = z as f32;
        let Some(to) = self.get_attachment_world_pos(cx, id) else {
            return Ok(None);
        };
        let blocked = cx.line_clear_collide([v.x, v.y], [to.x, to.y], z, self, false, false)?;
        Ok((!blocked).then_some(v))
    }
    pub fn is_waiting_to_reattach_towing_partner(&self) -> bool {
        (self.vehicle_towing_id.get() != -1 || self.vehicle_towed_by_id.get() != -1)
            && self.constraint_towing.get() == -1
    }
    pub fn is_being_towed_backwards(&self) -> bool {
        if self.towed_by.borrow().upgrade().is_none() {
            return false;
        }
        let own = self.tow_attachment_self.borrow().clone();
        self.get_attachment_local_pos(own.as_deref())
            .is_some_and(|p| p.z < 0.0)
    }
    pub fn get_towing_partner(&self) -> Option<Rc<VehicleObject>> {
        let towing = self.towing.borrow().upgrade();
        towing.or_else(|| self.towed_by.borrow().upgrade())
    }

    /// zombie.vehicles.BaseVehicle.setVehicleTowing (`towing`) / setVehicleTowedBy
    fn set_vehicle(
        &self,
        other: &Rc<VehicleObject>,
        own: Option<&str>,
        its: Option<&str>,
        towing: bool,
    ) {
        if std::ptr::eq(&**other, self) {
            return;
        }
        let (link, id) = if towing {
            (&self.towing, &self.vehicle_towing_id)
        } else {
            (&self.towed_by, &self.vehicle_towed_by_id)
        };
        *link.borrow_mut() = Rc::downgrade(other);
        id.set(other.sql_id.get());
        *self.tow_attachment_self.borrow_mut() = own.map(Into::into);
        *self.tow_attachment_other.borrow_mut() = its.map(Into::into);
        self.row_constraint_z_offset.set(0.0);
    }

    /// zombie.vehicles.BaseVehicle.addPointConstraint
    pub fn add_point_constraint(
        &self,
        cx: &mut Cx,
        other: &Rc<VehicleObject>,
        attachment_a: Option<&str>,
        attachment_b: Option<&str>,
    ) -> Result<(), Fail> {
        if std::ptr::eq(&**other, self) {
            return Ok(());
        }
        self.previously_moved.set(true);
        self.break_constraint(cx, true);
        other.break_constraint(cx, true);
        let v1 = self.get_attachment_local_pos(attachment_a);
        let v2 = other.get_attachment_local_pos(attachment_b);
        let (Some(v1), Some(v2)) = (v1, v2) else {
            return Ok(());
        };
        let w = cx.world();
        let handle = w.next_constraint.get();
        w.next_constraint.set(handle + 1);
        let trailer = self.script_name.borrow().contains("Trailer")
            || other.script_name.borrow().contains("Trailer");
        w.call(BulletCall::AddConstraint {
            handle,
            a: self.vehicle_id.get(),
            b: other.vehicle_id.get(),
            points: [v1.x, v1.y, v1.z, v2.x, v2.y, v2.z],
            rope: !trailer,
        });
        self.constraint_towing.set(handle);
        self.begin_attach_trailer_ms.set(w.now_ms.get());
        w.call(BulletCall::SetConstraintErp(handle, 0.02));
        other.constraint_towing.set(handle);
        let me = self
            .me
            .upgrade()
            .ok_or_else(crate::zombie::lua::exposed_methods::npe)?;
        self.set_vehicle(other, attachment_a, attachment_b, true);
        other.set_vehicle(&me, attachment_b, attachment_a, false);
        self.constraint_changed(cx);
        other.constraint_changed(cx);
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.constraintChanged
    pub fn constraint_changed(&self, cx: &Cx) {
        let active = self.physics.get() && self.should_be_active(cx);
        self.set_physics_active(cx, active);
        self.constraint_changed_time.set(cx.world().now_ms.get());
    }

    /// zombie.vehicles.BaseVehicle.breakConstraint
    pub fn break_constraint(&self, cx: &Cx, forget_id: bool) {
        let handle = self.constraint_towing.get();
        if handle == -1 {
            return;
        }
        cx.world().call(BulletCall::RemoveConstraint(handle));
        let other = self.get_towing_partner();
        self.constraint_towing.set(-1);
        let towing = std::mem::replace(&mut *self.towing.borrow_mut(), Weak::new()).upgrade();
        if let Some(t) = towing {
            *t.towed_by.borrow_mut() = Weak::new();
            t.constraint_towing.set(-1);
            if forget_id {
                self.vehicle_towing_id.set(-1);
                t.vehicle_towed_by_id.set(-1);
            }
        }
        let by = std::mem::replace(&mut *self.towed_by.borrow_mut(), Weak::new()).upgrade();
        if let Some(t) = by {
            *t.towing.borrow_mut() = Weak::new();
            t.constraint_towing.set(-1);
            if forget_id {
                t.vehicle_towing_id.set(-1);
                self.vehicle_towed_by_id.set(-1);
            }
        }
        if let Some(o) = other {
            o.constraint_changed(cx);
        }
        self.constraint_changed(cx);
    }

    /// The part of zombie.vehicles.BaseVehicle.update where a worn trailer drops a heavy item. The steering is this
    /// frame's, where the original reads what its sounds last saw; the item leaves the trailer before it is on the
    /// ground, not after.
    pub fn drop_from_trailer(&self, cx: &mut Cx) -> Result<(), Fail> {
        let towed = self.towing.borrow().upgrade();
        let Some(towed) = towed.filter(|_| self.get_driver().is_some()) else {
            return Ok(());
        };
        if *towed.script_name.borrow() != "Base.Trailer" {
            return Ok(());
        }
        let trailer = towed.part("TrailerTrunk").ok_or_else(npe)?;
        let condition = trailer.condition.get();
        if self.get_current_speed_km_hour() <= 30.0 || condition >= 50 {
            return Ok(());
        }
        let container: Rc<dyn Userdata> = trailer.get_item_container().ok_or_else(npe)?;
        let client = client(cx.s)?;
        let scripts = &shared(&client)?.scripts;
        let mut heavy = Vec::new();
        for item in values_of(&container)? {
            let weight = read_item(&item, |i| {
                get_weight(scripts, i).map_err(|e| not_ported(&e))
            })?;
            if weight >= 3.5 {
                heavy.push(item);
            }
        }
        if heavy.is_empty() {
            return Ok(());
        }
        let (mut suspension, mut wheels) = (0i32, 0i32);
        for p in towed.part_list() {
            let id = p.get_id().filter(|_| p.item.borrow().is_some());
            let id = id.unwrap_or_default();
            if id.contains("Suspension") {
                suspension += p.condition.get();
            } else if id.contains("Tire") {
                wheels += p.condition.get();
            }
        }
        let worn = |condition: i32| f64::from(1.0 + (100 - condition / 2) as f32 * 0.005);
        let chance = f64::from(100 - condition * 2).powi(2)
            * f64::from(0.3f32)
            * worn(suspension)
            * worn(wheels)
            * f64::from(1.0 + self.steer_parameter(cx) / 3.0);
        let chance = chance as i32;
        if cx.rand(|r| r.next_range(0, (10000 - chance).max(1)))? != 0 {
            return Ok(());
        }
        let count = heavy.len() as i32;
        let item = heavy.swap_remove(cx.rand(|r| r.next_range(0, count))? as usize);
        let (now, max) = conditions(&item)?;
        set_condition(cx.s, cx.t, &item, now - max / 10, false)?;
        let (x, y, z) = towed.square_at();
        let offset = (
            cx.rand(|r| r.next_float(0.0, 0.5))?,
            cx.rand(|r| r.next_float(0.0, 0.5))?,
            0.0,
        );
        do_remove_item(&container, &item)?;
        let q = square_object(&cx.s.state, x, y, z);
        add_world_inventory_item(cx.s, &q, &item, offset)?;
        let place = [x as f32 + 0.5, y as f32 + 0.5, z as f32];
        play_world_sound(cx, "thumpa2", place, None);
        Ok(())
    }
    /// zombie.vehicles.BaseVehicle.checkTrailerVerticalAlignment
    pub fn check_trailer_vertical_alignment(&self, cx: &Cx) {
        if self.constraint_towing.get() != -1 && self.get_up_vector_dot() < 0.8 {
            self.play_sound(cx, "BreakMetalItem");
            self.break_constraint(cx, true);
        }
    }
    /// zombie.vehicles.BaseVehicle.checkTrailerAttachTime
    pub fn check_trailer_attach_time(&self, cx: &Cx) {
        let handle = self.constraint_towing.get();
        if handle == -1 {
            return;
        }
        let begin = self.begin_attach_trailer_ms.get();
        if begin <= 0 {
            self.begin_attach_trailer_ms.set(0);
            return;
        }
        let w = cx.world();
        let now = w.now_ms.get();
        let towed = self.towing.borrow().upgrade();
        if self.physics_enable.get() && towed.is_some_and(|t| t.physics_enable.get()) {
            if begin + 2000 <= now {
                w.call(BulletCall::SetConstraintErp(handle, 0.2));
                self.begin_attach_trailer_ms.set(0);
            }
        } else {
            self.begin_attach_trailer_ms.set(now);
        }
    }
    pub fn is_attaching_trailer(&self) -> bool {
        self.begin_attach_trailer_ms.get() != 0
    }

    /// zombie.vehicles.BaseVehicle.canAttachTrailer
    pub fn can_attach_trailer(
        &self,
        cx: &Cx,
        other: &VehicleObject,
        a: Option<&str>,
        b: Option<&str>,
        reconnect: bool,
    ) -> bool {
        let free = |v: &VehicleObject| v.physics.get() && v.constraint_towing.get() == -1;
        if std::ptr::eq(other, self) || !free(self) || !free(other) {
            return false;
        }
        let v1 = self.get_attachment_world_pos(cx, a);
        let v2 = other.get_attachment_world_pos(cx, b);
        let (Some(v1), Some(v2)) = (v1, v2) else {
            return false;
        };
        let (dx, dy) = (v2.x - v1.x, v2.y - v1.y);
        let dist_sq = dx * dx + dy * dy;
        let refuses = |v: &VehicleObject, own: Option<&str>, its: Option<&str>| {
            let list = v.attachment(own).and_then(|a| a.can_attach);
            list.is_some_and(|l| !l.iter().any(|x| Some(x.as_str()) == its))
        };
        if refuses(self, a, b) || refuses(other, b, a) {
            return false;
        }
        let dot = |a: Vector3f, b: Vector3f| a.x * b.x + a.y * b.y + a.z * b.z;
        let forward = dot(self.get_forward_vector(), other.get_forward_vector());
        if forward.abs() < if reconnect { 0.0 } else { 0.6 } {
            return false;
        }
        let up = |v: &VehicleObject| v.jni_transform.get().basis.get_column(1);
        if dot(up(self), up(other)) < 0.8 {
            return false;
        }
        let trailer = self.script_name.borrow().contains("Trailer")
            || other.script_name.borrow().contains("Trailer");
        dist_sq
            < if reconnect {
                10.0
            } else if trailer {
                1.0
            } else {
                4.0
            }
    }

    /// zombie.vehicles.BaseVehicle.tryReconnectToTowedVehicle
    pub fn try_reconnect_to_towed_vehicle(&self, cx: &mut Cx) -> Result<(), Fail> {
        let id = self.vehicle_towing_id.get();
        if self.towing.borrow().upgrade().is_some() || id == -1 {
            return Ok(());
        }
        let all = cx.world().vehicles.borrow().clone();
        let Some(other) = all.into_iter().find(|v| v.sql_id.get() == id) else {
            return Ok(());
        };
        if std::ptr::eq(&*other, self)
            || self.no_chunks_around.get()
            || other.no_chunks_around.get()
        {
            return Ok(());
        }
        let a = self.tow_attachment_self.borrow().clone();
        let b = self.tow_attachment_other.borrow().clone();
        if self.can_attach_trailer(cx, &other, a.as_deref(), b.as_deref(), true) {
            self.add_point_constraint(cx, &other, a.as_deref(), b.as_deref())?;
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.shouldAbandonReattachingTowingPartner
    pub fn should_abandon_reattaching(&self, cx: &Cx) -> bool {
        let towing = self.vehicle_towing_id.get();
        let partner = if towing == -1 {
            self.vehicle_towed_by_id.get()
        } else {
            towing
        };
        let Some(near) = self.chunks_around(cx) else {
            return false;
        };
        let w = cx.world();
        let here = |v: &Rc<VehicleObject>| {
            v.sql_id.get() == partner && v.chunk.get().is_some_and(|c| near.contains(&c))
        };
        if w.vehicles.borrow().iter().any(here) {
            return false;
        }
        let seconds = self.abandon_reattach_seconds.get() + cx.real_seconds();
        self.abandon_reattach_seconds.set(seconds);
        seconds >= 5.0
    }

    /// The 3x3 valid chunks around the physics position; None when one of them is not loaded (hasChunksAllAround).
    pub fn chunks_around(&self, cx: &Cx) -> Option<Vec<(i32, i32)>> {
        let w = cx.world();
        let (o, t) = (w.offset.get(), self.jni_transform.get().origin);
        let wx = pz_math::fastfloor(t.x + o[0]) / 8;
        let wy = pz_math::fastfloor(t.z + o[1]) / 8;
        let loaded = w.chunks.borrow();
        let mut out = Vec::new();
        for dy in -1..=1 {
            for dx in -1..=1 {
                let at = (wx + dx, wy + dy);
                if cx.ground().is_some_and(|g| g.is_valid_chunk(at.0, at.1)) {
                    // IsoCell.getChunk has none outside the chunk map
                    let outside = |m: [i32; 3]| !super::host::inside(m, at);
                    if !loaded.contains(&at) || w.chunk_map.get().is_some_and(outside) {
                        return None;
                    }
                    out.push(at);
                }
            }
        }
        Some(out)
    }
}
