//! zombie.vehicles.BaseVehicle.update and what it reaches: position from the physics, crashes, the objects a vehicle
//! drives through, impulses. NOT PORTED: the animals, the heavy items a trailer drops, the crops,
//! `surroundVehicle`, the ambience sounds.
use std::rc::Rc;

use super::engine::EngineState;
use super::object_hits::ObjectHit;
use super::sounds::play_world_sound;
use super::vehicle::{place_character, VehicleObject};
use super::{BulletCall, Cx, HitObject};
use crate::org::joml::vector3f::Vector3f;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::lua::exposed_global_objects::farming_plant;
use crate::zombie::lua::exposed_player::square_object;
use crate::zombie::lua::exposer::Fail;

pub(super) fn dot(a: Vector3f, b: Vector3f) -> f32 {
    a.x * b.x + a.y * b.y + a.z * b.z
}
pub(super) fn length(a: Vector3f) -> f32 {
    f64::from(dot(a, a)).sqrt() as f32
}
pub(super) fn scaled(a: Vector3f, by: f32) -> Vector3f {
    Vector3f::new(a.x * by, a.y * by, a.z * by)
}
pub(super) fn plus(a: Vector3f, b: Vector3f) -> Vector3f {
    Vector3f::new(a.x + b.x, a.y + b.y, a.z + b.z)
}
pub(super) fn cross(a: Vector3f, b: Vector3f) -> Vector3f {
    Vector3f::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}
pub(super) fn normalized(a: Vector3f) -> Vector3f {
    scaled(a, 1.0 / length(a))
}

impl VehicleObject {
    /// zombie.vehicles.BaseVehicle.update
    pub fn update(&self, cx: &mut Cx) -> Result<(), Fail> {
        if self.removed_from_world.get() {
            return Ok(());
        }
        // `chunk.refs.isEmpty()`: the scene no longer has the chunk
        if let Some(c) = self.chunk.get() {
            if !cx.world().chunks.borrow().contains(&c) {
                self.chunk.set(None);
            }
        }
        if self.chunk.get().is_none() && !self.is_player_inside() {
            return self.remove_from_world(cx);
        }
        if self.get_driver().is_none() && self.is_engine_running() {
            let idle = f64::from(self.need_script()?.engine_idle_speed);
            let now = self.engine.speed.get();
            let step = 20.0 * f64::from(cx.multiplier()) / 0.8;
            if now > idle {
                self.engine.speed.set(idle.max(now - step));
            } else if now < idle {
                self.engine.speed.set(idle.min(now + step));
            }
        }
        if self.is_waiting_to_reattach_towing_partner() && self.should_abandon_reattaching(cx) {
            self.vehicle_towing_id.set(-1);
            self.vehicle_towed_by_id.set(-1);
        } else {
            self.abandon_reattach_seconds.set(0.0);
        }
        self.drop_from_trailer(cx)?;
        if self.physics.get() {
            self.try_reconnect_to_towed_vehicle(cx)?;
        }
        let by = self.towed_by.borrow().upgrade();
        let towing = self.towing.borrow().upgrade();
        let (mut towed, mut tows) = (false, false);
        if let Some(by) = by.as_ref().filter(|b| b.physics.get()) {
            towed = by.physics_enable.get();
            tows = towing.is_some_and(|t| t.get_driver().is_some());
        }
        if self.physics.get() {
            self.update_physics_state(cx, towed, tows)?;
        }
        self.update_sounds(cx)?;
        self.sounds.hitting_plant.set(false);
        self.breaking_objects(cx);
        self.update_scrape_past_plant_sound(cx);
        self.update_world_lights(cx)?;
        for seat in 0..self.get_max_passengers() {
            let passenger = self.passenger(seat);
            if let Some((chr, offset)) = passenger.and_then(|p| Some((p.character?, p.offset))) {
                let at = self.get_passenger_position_world_pos(cx, offset)?;
                place_character(cx, &chr, [at.x, at.y, at.z])?;
            }
        }
        if self
            .part("lightbar")
            .is_some_and(|p| p.condition.get() == 0)
        {
            if self.lightbar_lights_mode.get() > 0 {
                self.lightbar_lights_mode.set(0);
            }
            if self.lightbar_siren_mode.get() > 0 {
                self.set_lightbar_siren_mode(0);
            }
        }
        let alarm = self.is_alarm_active(cx)?;
        if !self.need_parts_update.get() && !self.mechanic_ui_open.get() && !alarm {
            self.drain_battery_update_hack(cx)?;
        } else {
            self.update_parts(cx)?;
        }
        if self.engine.state.get() == EngineState::Running || towed {
            self.update_bullet_stats(cx)?;
        }
        if let Some(tank) = self.part("GasTank") {
            let capacity = tank.get_container_capacity()?;
            if tank.get_container_content_amount() > capacity as f32 {
                tank.set_container_content_amount(cx, capacity as f32, false, false)?;
            }
        }
        if !self.need_script()?.not_kill_crops {
            let (x, y, z) = self.square_at();
            for (dx, dy) in [(-1, -1), (-1, 0), (0, -1), (0, 0)] {
                self.check_for_intersecting_crops(cx, x + dx, y + dy, z)?;
            }
        }
        if self.physics.get() {
            let mass = self.get_fudged_mass();
            cx.world()
                .call(BulletCall::SetMass(self.vehicle_id.get(), mass));
        }
        self.update_velocity_multiplier(cx);
        self.check_trailer_vertical_alignment(cx);
        self.check_trailer_attach_time(cx);
        Ok(())
    }

    /// zombie.iso.IsoGridSquare.checkForIntersectingCrops, destroyFarmingPlant and
    /// zombie.globalObjects.GlobalObject.destroyThisObject (farming)
    fn check_for_intersecting_crops(
        &self,
        cx: &mut Cx,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<(), Fail> {
        let Some(plant) = farming_plant(cx.s, x, y, z) else {
            return Ok(());
        };
        if !self.is_intersecting_square(cx, x, y, z) {
            return Ok(());
        }
        let state = KahluaTableImpl::rawget(&plant, &Object::str("state")).map_err(Fail::Lua)?;
        if state.key_eq(&Object::str("destroyed")) {
            return Ok(());
        }
        let at = [x as f32 + 0.5, y as f32 + 0.5, z as f32];
        play_world_sound(cx, "RemovePlant", at, None);
        let square: Object = Object::Userdata(square_object(&cx.s.state, x, y, z));
        cx.call_void("SFarmingSystem.destroyPlant", &[square])
    }

    /// The `physics != null` part of update
    fn update_physics_state(&self, cx: &mut Cx, towed: bool, tows: bool) -> Result<(), Fail> {
        let moves = self.get_driver().is_some() || towed || tows || !self.is_at_rest(cx);
        let now = cx.world().now_ms.get();
        let check = &self.physic_active_check;
        if self.constraint_changed_time.get() != -1 {
            if !self.physics_enable.get() {
                self.constraint_changed_time.set(now);
            }
            if self.constraint_changed_time.get() + 3500 < now {
                self.constraint_changed_time.set(-1);
                if !moves && check.get() < now {
                    self.set_physics_active(cx, false);
                }
            }
        } else {
            if check.get() != -1 && (moves || !self.physics_enable.get()) {
                check.set(-1);
            }
            if !moves && self.physics_enable.get() && check.get() != -1 && check.get() < now {
                check.set(-1);
                self.set_physics_active(cx, false);
            }
        }
        let is_towed = self.towed_by.borrow().upgrade().is_some();
        if is_towed && !self.need_script()?.wheels.is_empty() {
            self.update_trailer(cx)?;
        } else if self.get_driver().is_none() {
            self.check_should_be_active(cx);
        }
        self.update_alarm(cx)?;
        if self.engine_part().is_some() {
            self.update_engine(cx)?;
        }
        if self.get_driver().is_none() && !towed {
            self.park(cx);
        }
        self.position_from_physics(cx);
        // the crash: `limitCrash` is an UpdateLimit(600)
        let velocity = self.jni_linear_velocity.get();
        if self.jni_is_collide.get() && now >= self.crash_at.get() + 600 {
            self.jni_is_collide.set(false);
            self.crash_at.set(now);
            let last = self.last_linear_velocity.get();
            let mut change = plus(velocity, scaled(last, -1.0));
            change.y = 0.0;
            let mut delta = length(change);
            if dot(velocity, velocity) > dot(last, last) && delta > 6.0 {
                delta = 6.0;
            }
            if delta > 1.0 {
                if length(last) < 6.0 {
                    delta /= 3.0;
                }
                let front = dot(change, self.get_forward_vector()) < 0.0;
                self.crash(cx, delta * 3.0, front)?;
                self.damage_objects(cx, delta * 30.0);
            }
        }
        self.last_linear_velocity.set(velocity);
        Ok(())
    }

    /// The position, the square and the chunk from `jniTransform`
    fn position_from_physics(&self, cx: &mut Cx) {
        let offset = cx.world().offset.get();
        let t = self.jni_transform.get();
        let (mut x, mut y) = (t.origin.x + offset[0], t.origin.z + offset[1]);
        let zi = pz_math::fastfloor(t.origin.y / 2.44949 + 0.05);
        let (sx, sy) = (pz_math::fastfloor(x), pz_math::fastfloor(y));
        let floor = |cx: &Cx, z: i32| cx.square(sx, sy, z).map(|s| s.has_floor);
        let mut z = 0.0f32;
        if let Some(own) = floor(cx, zi) {
            if own || floor(cx, zi - 1) == Some(true) {
                z = zi as f32;
            }
        }
        let missing = cx.square(sx, sy, pz_math::fastfloor(z)).is_none();
        if let Some((wx, wy)) = self
            .chunk
            .get()
            .filter(|_| missing && cx.ground().is_some())
        {
            let d = 5.0e-4f32;
            let (min_x, min_y) = ((wx * 8) as f32, (wy * 8) as f32);
            x = x.max(min_x + d).min(min_x + 8.0 - d);
            y = y.max(min_y + d).min(min_y + 8.0 - d);
            z = 0.2;
            let mut moved = t;
            moved.origin = Vector3f::new(x - offset[0], z, y - offset[1]);
            self.set_world_transform(cx, moved);
        }
        self.set_xyz(x, y, z);
        let chunk = (
            pz_math::fastfloor(x).div_euclid(8),
            pz_math::fastfloor(y).div_euclid(8),
        );
        if self.chunk.get() != Some(chunk) && cx.world().chunks.borrow().contains(&chunk) {
            self.chunk.set(Some(chunk));
        }
    }

    /// zombie.vehicles.BaseVehicle.getFudgedMass
    pub fn get_fudged_mass(&self) -> f32 {
        let by = self.towed_by.borrow().upgrade();
        let trailer = self.script_name.borrow().contains("Trailer");
        if trailer && by.as_ref().is_some_and(|b| b.is_attaching_trailer()) {
            return self.get_mass() * 0.2;
        }
        if self.is_burnt() && !trailer {
            if let Some(a) = by.filter(|a| a.get_driver().is_some() && a.is_engine_running()) {
                let mut mass = 250.0f32.max(a.get_mass() / 3.7);
                if self.script().is_some_and(|s| s.wheels.is_empty()) {
                    mass = mass.min(200.0);
                }
                return mass;
            }
        }
        self.get_mass()
    }

    /// zombie.vehicles.BaseVehicle.updateVelocityMultiplier
    fn update_velocity_multiplier(&self, cx: &Cx) {
        let Some(script) = self.script().filter(|_| self.physics.get()) else {
            return;
        };
        let mut v = self.jni_linear_velocity.get();
        v.y = 0.0;
        let speed = length(v);
        let (mut max_speed, mut multiplier) = (100_000.0f32, 1.0f32);
        let top = 34.0 - self.breaking_slow_factor.get();
        if !script.wheels.is_empty() {
            if speed > 0.0 && speed > top {
                max_speed = top;
                multiplier = top / speed;
            }
        } else if self.towed_by.borrow().upgrade().is_none() {
            max_speed = 0.0;
            multiplier = 0.1;
        }
        let id = self.vehicle_id.get();
        cx.world()
            .call(BulletCall::SetVelocityMultiplier(id, max_speed, multiplier));
    }

    // ---- impulses ----

    fn add_impulse(&self, cx: &Cx, impulse: Vector3f, at: Vector3f) {
        self.impulses.borrow_mut().push([impulse, at]);
        self.set_physics_active(cx, true);
    }
    /// zombie.vehicles.BaseVehicle.applyImpulseFromHitObject; `at`: getObjectX, getObjectY
    pub fn apply_impulse_from_hit_object(&self, cx: &Cx, at: [f32; 2], mul: f32) {
        let (x, y, _) = self.xyz();
        let away = normalized(Vector3f::new(x - at[0], 0.0, y - at[1]));
        self.add_impulse(
            cx,
            scaled(away, mul),
            Vector3f::new(at[0] - x, 0.0, at[1] - y),
        );
    }
    /// zombie.vehicles.BaseVehicle.applyImpulseFromHitPlant
    fn apply_impulse_from_hit_plant(&self, cx: &Cx, at: [f32; 2], mul: f32) {
        let (x, y, _) = self.xyz();
        let v = scaled(
            self.jni_linear_velocity.get(),
            -mul * self.get_fudged_mass(),
        );
        self.add_impulse(cx, v, Vector3f::new(at[0] - x, 0.0, at[1] - y));
    }
    /// zombie.vehicles.BaseVehicle.applyAccumulatedImpulsesFromHitObjectsToPhysics
    pub fn apply_accumulated_impulses(&self, cx: &Cx) {
        let all = std::mem::take(&mut *self.impulses.borrow_mut());
        if all.is_empty() {
            return;
        }
        let zero = Vector3f::new(0.0, 0.0, 0.0);
        let (mut force, mut torque) = (zero, zero);
        for [impulse, at] in all {
            force = plus(force, impulse);
            torque = plus(torque, cross(at, impulse));
        }
        let limit = 1500.0 * self.get_fudged_mass();
        if dot(force, force) > limit * limit {
            let by = limit / length(force);
            force = scaled(force, by);
            torque = scaled(torque, by);
        }
        let (w, id) = (cx.world(), self.vehicle_id.get());
        let out = |v: Vector3f| [v.x * 30.0, v.y * 30.0, v.z * 30.0];
        w.call(BulletCall::CentralForce(id, out(force)));
        w.call(BulletCall::Torque(id, out(torque)));
    }
    /// zombie.vehicles.BaseVehicle.checkSurroundingChunks
    pub fn check_surrounding_chunks(&self, cx: &Cx) {
        if !self.physics.get() {
            return;
        }
        let missing = self.chunks_around(cx).is_none();
        if missing != self.no_chunks_around.get() {
            self.no_chunks_around.set(missing);
            self.set_physics_active(cx, self.desire_physics_active.get());
        }
    }

    // ---- the objects around ----

    /// zombie.vehicles.BaseVehicle.testCollisionWithObject
    pub fn test_collision_with_object(&self, cx: &Cx, at: [f32; 2], r: f32) -> Option<Vector2> {
        if !self.physics.get() {
            return None;
        }
        let script = self.script()?;
        let ext = script.extents;
        let self_radius = (ext.x / 2.0).max(ext.z / 2.0) + r + 1.0;
        let (x, y, _) = self.xyz();
        let (dx, dy) = (at[0] - x, at[1] - y);
        if dx * dx + dy * dy > self_radius * self_radius {
            return None;
        }
        self.body(cx)?.circle_against_box(at, r)
    }

    /// The squares breakingObjects and damageObjects look at, with their objects
    fn objects_around(&self, cx: &Cx) -> Vec<HitObject> {
        let (Some(g), Some(script)) = (cx.ground(), self.script()) else {
            return Vec::new();
        };
        let ext = script.extents;
        let radius = f64::from((ext.x / 2.0).max(ext.z / 2.0) + 0.3 + 1.0).ceil() as i32;
        let (x, y, z) = self.xyz();
        let mut out = Vec::new();
        for yy in -radius..radius {
            for xx in -radius..radius {
                let at = (
                    pz_math::fastfloor(x + xx as f32),
                    pz_math::fastfloor(y + yy as f32),
                    pz_math::fastfloor(z),
                );
                g.hit_objects(at, &mut out);
            }
        }
        out
    }

    /// zombie.vehicles.BaseVehicle.shouldCollideWithObjects
    pub(super) fn should_collide_with_objects(&self) -> bool {
        let by = self.towed_by.borrow().upgrade();
        by.map_or_else(|| self.is_engine_running(), |b| b.is_engine_running())
    }

    /// zombie.vehicles.BaseVehicle.breakingObjects: the objects (the zombies and corpses: `breaking_characters`)
    fn breaking_objects(&self, cx: &mut Cx) {
        let with_objects = self.should_collide_with_objects();
        if !with_objects && !self.should_collide_with_characters() {
            return;
        }
        let list = &self.breaking_list;
        let around = if with_objects {
            self.objects_around(cx)
        } else {
            Vec::new()
        };
        for o in around {
            let at = o.center();
            let known = list.borrow().iter().any(|b| b.same(&o));
            if !known {
                let mut hit = false;
                if o.car_slow_factor.is_some()
                    && self.test_collision_with_object(cx, at, 0.3).is_some()
                {
                    list.borrow_mut().push(o.clone());
                    self.collision(cx, &o);
                    hit = true;
                }
                if o.hit_by_car {
                    hit = self.test_collision_with_object(cx, at, 0.3).is_some();
                }
                if hit {
                    self.collision(cx, &o);
                }
                self.check_collision_with_plant(cx, &o);
            }
        }
        let mut slow = -999.0f32;
        // the original's index goes on after a removal, so the object after a removed one waits for the next frame
        let mut i = 0;
        while i < list.borrow().len() {
            let o = list.borrow()[i].clone();
            let there = cx.ground().is_some_and(|g| {
                let mut now = Vec::new();
                g.hit_objects(o.square, &mut now);
                now.iter().any(|n| n.same(&o))
            });
            if !there
                || self
                    .test_collision_with_object(cx, o.center(), 1.0)
                    .is_none()
            {
                list.borrow_mut().remove(i);
            } else {
                // GetVehicleSlowFactor
                let factor = o.car_slow_factor.map_or(0.0, |f| 33.0 - (10 - f) as f32);
                slow = slow.max(factor);
            }
            i += 1;
        }
        self.breaking_slow_factor.set(if slow != -999.0 {
            pz_math::clamp(slow, 0.0, 34.0)
        } else {
            0.0
        });
    }

    /// zombie.iso.IsoObject.Collision(Vector2, IsoObject) with this vehicle. The damage (HitByVehicle and the fences
    /// that bend or break) waits for `object_hits`.
    fn collision(&self, cx: &Cx, o: &HitObject) {
        let force = self.get_fudged_mass() * self.get_current_speed_km_hour();
        let at = o.center();
        if let Some(f) = o.car_slow_factor {
            self.apply_impulse_from_hit_object(cx, at, (force * f as f32 / 100.0).abs());
        }
        if !o.hit_by_car {
            return;
        }
        if self.get_current_speed_km_hour().abs() > o.minimum_car_speed_dmg as f32 {
            let mut hits = cx.world().object_hits.borrow_mut();
            hits.push(ObjectHit {
                object: o.clone(),
                damage: force.abs() / 300.0,
                from: [self.xyz().0, self.xyz().1],
                speed: self.get_current_speed_km_hour(),
                collision: true,
                driver: self.get_driver_regardless_of_tow().is_some(),
            });
        } else if !o.square_collides {
            self.apply_impulse_from_hit_object(cx, at, (force * 10.0 / 200.0).abs());
            if self.get_current_speed_km_hour() > 3.0 {
                self.apply_impulse_from_hit_object(cx, at, (force * 10.0 / 150.0).abs());
            }
            self.jni_speed.set(0.0);
        }
    }

    /// zombie.vehicles.BaseVehicle.checkCollisionWithPlant
    fn check_collision_with_plant(&self, cx: &Cx, o: &HitObject) {
        if o.tree_size.is_none() && !o.bush && !o.plant {
            return;
        }
        let speed = self.get_current_absolute_speed_km_hour();
        if speed <= 1.0 {
            return;
        }
        let Some(c) = self.test_collision_with_object(cx, o.center(), 0.3) else {
            return;
        };
        let impulse = |by: f32| self.apply_impulse_from_hit_plant(cx, o.center(), by);
        if o.tree_size == Some(1) {
            impulse(0.025);
        } else {
            if o.bush {
                self.play_hit_hedge(cx);
            }
            let slow = self.is_position_on_left_or_right(cx, c.x, c.y) || speed < 10.0;
            if !o.plant {
                impulse(if slow { 0.025 } else { 0.1 });
            }
        }
        self.play_scrape_past_plant(cx, o.square);
    }

    /// zombie.vehicles.BaseVehicle.damageObjects. NOT PORTED: the shudder of the trees, the light switches.
    fn damage_objects(&self, cx: &mut Cx, damage: f32) {
        if !self.is_engine_running() {
            return;
        }
        for o in self.objects_around(cx) {
            let breaks = o.window || o.hit_by_car || o.car_slow_factor.is_some();
            let r = if o.tree_size.is_some() { 2.0 } else { 1.0 };
            if (breaks || o.tree_size.is_some())
                && self.test_collision_with_object(cx, o.center(), r).is_some()
            {
                let (x, y, _) = self.xyz();
                cx.world().object_hits.borrow_mut().push(ObjectHit {
                    object: o,
                    damage,
                    from: [x, y],
                    speed: self.get_current_speed_km_hour(),
                    collision: false,
                    driver: self.get_driver_regardless_of_tow().is_some(),
                });
            }
        }
    }
}

/// zombie.iso.IsoCell.update as far as the vehicles go: each vehicle's update, then the zombies they meet.
/// `seconds`: GameTime.getPhysicsSecondsSinceLastUpdate.
pub fn update_vehicles(cx: &mut Cx, seconds: f32) {
    let added = std::mem::take(&mut *cx.world().add_vehicles.borrow_mut());
    cx.world().vehicles.borrow_mut().extend(added);
    let all: Vec<Rc<VehicleObject>> = cx.world().vehicles.borrow().clone();
    let mut tested = Vec::new();
    for v in all {
        *v.squished.borrow_mut() = Default::default();
        if let Err(e) = v.update(cx) {
            let line = format!("BaseVehicle.update {}: {e:?}", v.vehicle_id.get());
            cx.world().log.borrow_mut().push(line);
        }
        if !v.removed_from_world.get() {
            v.breaking_characters(cx, &mut tested);
        }
    }
    super::object_hits::apply_object_hits(cx);
    super::pedestrians::hit_pedestrians(cx, &tested, seconds);
}
