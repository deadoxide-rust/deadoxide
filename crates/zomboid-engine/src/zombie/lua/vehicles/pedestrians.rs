//! The zombies and corpses a vehicle meets: zombie.vehicles.BaseVehicle.hitCharacter, testCollisionWithCharacter,
//! testCollisionWithProneCharacter and VehiclePedestrianContactTracking. The zombie's side is
//! `characters/iso_zombie_vehicle.rs`; the host carries the hits there. NOT PORTED: other players and animals on
//! foot, a corpse's `corpseLength`/`corpseSize` (large animals), the music.
use std::rc::Rc;

use super::geometry::polys_of;
use super::update::{dot, length, normalized, scaled};
use super::vehicle::{VehicleObject, WheelInfo};
use super::{BulletCall, Cx};
use crate::org::joml::vector3f::Vector3f;
use crate::zombie::characters::iso_zombie_ragdoll::RagdollContact;
use crate::zombie::characters::iso_zombie_vehicle::VehicleHit;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::physics::transform::Transform;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::pathfind::collide_with_obstacles::CollidingVehicle;
use crate::zombie::scripting::objects::vehicle_script::VehicleScript;
use crate::zombie::vehicles::spawned_vehicle::get_world_pos;

/// A zombie of the scene as the vehicles meet it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pedestrian {
    /// The host's id of it
    pub id: usize,
    pub at: [f32; 3],
    /// getNextX, getNextY
    pub next: [f32; 2],
    /// getAnimAngleRadians
    pub angle: f32,
    pub prone: bool,
    pub alive: bool,
    /// isRagdoll
    pub ragdoll: bool,
    /// getOutfitName
    pub outfit: Option<String>,
}

/// IsoDeadBody of the scene: its place and `getAngle`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CorpseAt {
    pub at: [f32; 3],
    pub angle: f32,
}

/// zombie.vehicles.VehiclePedestrianContactTracking
#[derive(Debug, Default)]
pub struct Contacts {
    /// hitsThisFrame: who, and whether it hurts the vehicle (`causesDamageToVehicleWhenHit`: not when prone)
    this_frame: Vec<(Pedestrian, bool)>,
    /// persistentContacts: who, and when it was hit last
    persistent: Vec<(usize, f32)>,
    time_now: f32,
}

impl Contacts {
    /// zombie.vehicles.VehiclePedestrianContactTracking.isPersistentContact
    pub fn is_persistent(&self, id: usize) -> bool {
        self.persistent.iter().any(|(k, _)| *k == id)
    }
    /// zombie.vehicles.VehiclePedestrianContactTracking.onCharacterHit
    pub fn on_hit(&mut self, who: Pedestrian) {
        if !self.this_frame.iter().any(|(k, _)| k.id == who.id) {
            let standing = !who.prone;
            self.this_frame.push((who, standing));
        }
    }
    /// zombie.vehicles.VehiclePedestrianContactTracking.postUpdate: gives the hits that cause damage
    pub fn post_update(&mut self, seconds: f32) -> Vec<Pedestrian> {
        self.time_now += seconds;
        let mut damaging = Vec::new();
        for (who, hurts) in &self.this_frame {
            if *hurts && !self.is_persistent(who.id) {
                damaging.push(who.clone());
            }
        }
        let now = self.time_now;
        for (who, _) in std::mem::take(&mut self.this_frame) {
            match self.persistent.iter_mut().find(|(k, _)| *k == who.id) {
                Some((_, at)) => *at = now,
                None => self.persistent.push((who.id, now)),
            }
        }
        self.persistent.retain(|(_, at)| now - at <= 3.5);
        damaging
    }
}

/// How near the line from the feet to the head of a body that lies at (`x`, `y`) comes to a point, squared
fn distance_sq_to_body([x, y]: [f32; 2], angle: f32, px: f32, py: f32) -> f32 {
    let (dx, dy) = (
        f64::from(angle).cos() as f32 * 0.65,
        f64::from(angle).sin() as f32 * 0.65,
    );
    let (head, feet) = ((x + dx, y + dy), (x - dx, y - dy));
    let u = f64::from((px - feet.0) * (head.0 - feet.0) + (py - feet.1) * (head.1 - feet.1))
        / (f64::from(head.0 - feet.0).powi(2) + f64::from(head.1 - feet.1).powi(2));
    let near = if u <= 0.0 {
        feet
    } else if u >= 1.0 {
        head
    } else {
        let u = u as f32;
        (
            feet.0 + (head.0 - feet.0) * u,
            feet.1 + (head.1 - feet.1) * u,
        )
    };
    (px - near.0) * (px - near.0) + (py - near.1) * (py - near.1)
}

/// The parts of zombie.vehicles.BaseVehicle that say where it touches a character
pub struct CarBody {
    pub script: Rc<VehicleScript>,
    /// getX, getY, getZ
    pub at: [f32; 3],
    /// jniTransform, and WorldSimulation.instance.offsetX, offsetY
    pub transform: Transform,
    pub offset: [f32; 2],
    pub wheels: [WheelInfo; 4],
    /// getCurrentAbsoluteSpeedKmHour
    pub abs_speed_km_hour: f32,
}

impl CarBody {
    /// The vehicle outdoors, as a character on foot meets it
    pub fn colliding(&self) -> CollidingVehicle {
        let p = polys_of(
            &self.transform,
            &self.script,
            self.offset,
            false,
            self.at[2],
        );
        let [x, y, z] = self.at.map(pz_math::fastfloor);
        CollidingVehicle {
            chunk: (x.div_euclid(8), y.div_euclid(8)),
            square: (x, y, z),
            z: self.at[2],
            poly: p.poly,
            plus_radius: p.plus_radius,
            shadow: p.shadow,
        }
    }

    fn dist_to_proper(&self, at: [f32; 3]) -> f32 {
        let (dx, dy) = (self.at[0] - at[0], self.at[1] - at[1]);
        f64::from(dx * dx + dy * dy).sqrt() as f32
    }
    fn reach(&self, r: f32) -> f32 {
        let ext = self.script.extents;
        (ext.x / 2.0).max(ext.z / 2.0) + r + 1.0
    }

    /// zombie.vehicles.BaseVehicle.testCollisionWithCharacter of a vehicle with physics
    pub fn test_collision_with_character(
        &self,
        at: [f32; 3],
        next: [f32; 2],
        radius: f32,
    ) -> Option<Vector2> {
        if self.dist_to_proper(at) > self.reach(radius) {
            return None;
        }
        self.circle_against_box(next, radius)
    }

    /// The shared end of testCollisionWithObject and testCollisionWithCharacter: where a circle that touches the
    /// vehicle's box is pushed to
    pub fn circle_against_box(&self, at: [f32; 2], r: f32) -> Option<Vector2> {
        let (ext, com) = (self.script.extents, self.script.center_of_mass_offset);
        let [x, y, _] = self.at;
        // getLocalPos
        let to = Vector3f::new(at[0] - self.offset[0], 0.0, at[1] - self.offset[1]);
        let c = self.transform.inverse().transform(&to);
        let (x_min, x_max) = (com.x - ext.x / 2.0, com.x + ext.x / 2.0);
        let (y_min, y_max) = (com.z - ext.z / 2.0, com.z + ext.z / 2.0);
        let out = |v: Vector3f| {
            let v = self.transform.basis.transform(&v);
            Some(Vector2::new(v.x + x, v.z + y))
        };
        if c.x > x_min && c.x < x_max && c.z > y_min && c.z < y_max {
            let (dw, de, dn, ds) = (c.x - x_min, x_max - c.x, c.z - y_min, y_max - c.z);
            let v = if dw < de && dw < dn && dw < ds {
                Vector3f::new(x_min - r - 0.015, 0.0, c.z)
            } else if de < dw && de < dn && de < ds {
                Vector3f::new(x_max + r + 0.015, 0.0, c.z)
            } else if dn < dw && dn < de && dn < ds {
                Vector3f::new(c.x, 0.0, y_min - r - 0.015)
            } else if ds < dw && ds < de && ds < dn {
                Vector3f::new(c.x, 0.0, y_max + r + 0.015)
            } else {
                Vector3f::new(0.0, 0.0, 0.0)
            };
            return out(v);
        }
        let near = (c.x.clamp(x_min, x_max), c.z.clamp(y_min, y_max));
        let (dx, dy) = (c.x - near.0, c.z - near.1);
        if dx * dx + dy * dy < r * r {
            if dx == 0.0 && dy == 0.0 {
                return Some(Vector2::new(-1.0, -1.0));
            }
            let mut v = scaled(normalized(Vector3f::new(dx, 0.0, dy)), r + 0.015);
            v.x += near.0;
            v.z += near.1;
            return out(v);
        }
        None
    }

    /// The wheels testCollisionWithProneCharacter finds on a body that lies at `at`, and their places
    pub fn wheels_on(&self, at: [f32; 3], angle: f32) -> Vec<(usize, Vector3f)> {
        let mut on = Vec::new();
        if self.dist_to_proper(at) > self.reach(0.3) || self.abs_speed_km_hour < 3.0 {
            return on;
        }
        for (i, wheel) in self.script.wheels.iter().enumerate() {
            let o = wheel.offset;
            // shortcut: every wheel counts as shown; a wheel without a model is on the ground in the original
            let length = self.wheels.get(i).map_or(0.0, |w| w.suspension_length);
            let low = Vector3f::new(o.x, o.y - length, o.z);
            if get_world_pos(&self.transform, low, self.offset).z > wheel.radius + 0.05 {
                continue;
            }
            let p = get_world_pos(&self.transform, o, self.offset);
            if distance_sq_to_body([at[0], at[1]], angle, p.x, p.y) > wheel.radius * wheel.radius {
                continue;
            }
            on.push((i, p));
        }
        on
    }
}

/// zombie.vehicles.BaseVehicle.hitCharacter: what `chr.onHitByVehicle` gets from a vehicle at `from` with this linear
/// velocity; `at` is where it touches the character that stands at `chr`. `physics.clientForce` is 0 without a server.
pub fn hit_of(
    from: [f32; 3],
    mut velocity: Vector3f,
    chr: [f32; 3],
    at: Vector2,
    first_impact: bool,
    driver: bool,
) -> VehicleHit {
    let mut hit = VehicleHit {
        speed: None,
        dir: Vector2::default(),
        at,
        first_impact,
        driver,
    };
    if (chr[0] - from[0]).abs() < 0.01 || (chr[1] - from[1]).abs() < 0.01 {
        return hit;
    }
    // getImpactVelocity
    velocity.y = 0.0;
    let speed = length(velocity).min(15.0);
    if speed < 0.05 {
        return hit;
    }
    let away = normalized(Vector3f::new(from[0] - chr[0], 0.0, from[1] - chr[1]));
    let away = scaled(normalized(away), 3.0 * speed / 15.0);
    hit.speed = Some(speed);
    hit.dir = Vector2::new(-away.x, -away.z);
    hit
}

impl VehicleObject {
    /// The vehicle's body; None without a script
    pub(super) fn body(&self, cx: &Cx) -> Option<CarBody> {
        let (x, y, z) = self.xyz();
        Some(CarBody {
            script: self.script()?,
            at: [x, y, z],
            transform: self.jni_transform.get(),
            offset: cx.world().offset.get(),
            wheels: self.wheel_info.get(),
            abs_speed_km_hour: self.get_current_absolute_speed_km_hour(),
        })
    }

    /// zombie.vehicles.BaseVehicle.shouldCollideWithCharacters
    pub(super) fn should_collide_with_characters(&self) -> bool {
        let by = self.towed_by.borrow().upgrade();
        if let Some(by) = by.filter(|b| !std::ptr::eq(&**b, self)) {
            return by.should_collide_with_characters();
        }
        let speed = self.get_speed_2d();
        if self.is_engine_running() {
            speed > 0.05
        } else {
            speed > 1.0
        }
    }

    /// Whether a point's square is one breakingObjects looks at
    fn square_is_around(&self, at: [f32; 3]) -> bool {
        let Some(script) = self.script() else {
            return false;
        };
        let ext = script.extents;
        let r = f64::from((ext.x / 2.0).max(ext.z / 2.0) + 0.3 + 1.0).ceil() as i32;
        let (x, y, z) = self.xyz();
        let on = |at: f32, from: f32| {
            let at = pz_math::fastfloor(at);
            (pz_math::fastfloor(from - r as f32)..=pz_math::fastfloor(from + (r - 1) as f32))
                .contains(&at)
        };
        on(at[0], x) && on(at[1], y) && pz_math::fastfloor(at[2]) == pz_math::fastfloor(z)
    }

    /// zombie.vehicles.BaseVehicle.testCollisionWithCharacter
    fn test_collision_with_character(
        &self,
        cx: &Cx,
        chr: &Pedestrian,
        radius: f32,
    ) -> Option<Vector2> {
        if !self.physics.get() {
            return None;
        }
        self.body(cx)?
            .test_collision_with_character(chr.at, chr.next, radius)
    }

    /// zombie.vehicles.BaseVehicle.testCollisionWithProneCharacter: how many wheels are on the body, and the place of
    /// the last one.
    fn test_collision_with_prone(
        &self,
        cx: &Cx,
        at: [f32; 3],
        angle: f32,
        do_sound: bool,
    ) -> (i32, Vector2) {
        let mut hit = (0, Vector2::default());
        let Some(body) = self.body(cx).filter(|_| self.physics.get()) else {
            return hit;
        };
        let speed = body.abs_speed_km_hour;
        let (x, y, _) = self.xyz();
        for (i, p) in body.wheels_on(at, angle) {
            if do_sound && speed > 10.0 {
                self.play_sound_run_over(cx, i, at);
            }
            if i < 4 {
                let by = 0.065 * self.get_fudged_mass() * (speed.max(10.0) / 10.0);
                let mut squished = self.squished.borrow_mut();
                squished[i] = Some([
                    Vector3f::new(0.0, by, 0.0),
                    Vector3f::new(p.x - x, 0.0, p.y - y),
                ]);
                hit = (hit.0 + 1, Vector2::new(p.x, p.y));
            }
        }
        hit
    }

    /// zombie.vehicles.BaseVehicle.applyAllImpulsesFromProneCharacters
    pub(super) fn apply_squished_impulses(&self, cx: &Cx) {
        let all = std::mem::take(&mut *self.squished.borrow_mut());
        let zero = Vector3f::new(0.0, 0.0, 0.0);
        let (mut force, mut torque) = (zero, zero);
        for [impulse, at] in all.into_iter().flatten() {
            force = super::update::plus(force, impulse);
            torque = super::update::plus(torque, super::update::cross(at, impulse));
        }
        if dot(force, force) > 0.0 {
            let limit = self.get_fudged_mass() * 0.15;
            if dot(force, force) > limit * limit {
                force = scaled(force, limit / length(force));
            }
            let (w, id) = (cx.world(), self.vehicle_id.get());
            let out = |v: Vector3f| [v.x * 30.0, v.y * 30.0, v.z * 30.0];
            w.call(BulletCall::CentralForce(id, out(force)));
            w.call(BulletCall::Torque(id, out(torque)));
        }
    }

    /// The zombies and the corpses of zombie.vehicles.BaseVehicle.breakingObjects: `tested` gets this vehicle as the
    /// `vehicle4testCollision` of those around it.
    pub(super) fn breaking_characters(
        self: &Rc<Self>,
        cx: &Cx,
        tested: &mut Vec<(usize, Rc<VehicleObject>)>,
    ) {
        let w = cx.world();
        if self.should_collide_with_characters() {
            for p in w.pedestrians.borrow().iter() {
                if !self.square_is_around(p.at) {
                    continue;
                }
                if p.prone {
                    self.test_collision_with_prone(cx, p.at, p.angle, false);
                }
                tested.retain(|(id, _)| *id != p.id);
                tested.push((p.id, self.clone()));
            }
        }
        if self.should_collide_with_objects() {
            for c in w.corpses.borrow().iter() {
                if self.square_is_around(c.at) {
                    self.test_collision_with_prone(cx, c.at, c.angle, true);
                }
            }
        }
    }

    /// zombie.characters.IsoGameCharacter.testCollideWithVehicles of a zombie: None when they do not touch
    fn collide_with(&self, cx: &Cx, p: &Pedestrian) -> Option<VehicleHit> {
        if !p.alive && p.prone {
            return None;
        }
        let at = if p.prone {
            // getDriverRegardlessOfTow
            let by = self.towed_by.borrow().upgrade();
            let driven =
                self.get_driver().is_some() || by.is_some_and(|b| b.get_driver().is_some());
            if !driven || !self.is_engine_running() {
                return None;
            }
            let (wheels, at) = self.test_collision_with_prone(cx, p.at, p.angle, true);
            (wheels > 0).then_some(at)?
        } else {
            if !self.should_collide_with_characters() {
                return None;
            }
            self.test_collision_with_character(cx, p, 0.3)?
        };
        Some(self.hit_character(cx, p, at))
    }

    /// zombie.vehicles.BaseVehicle.hitCharacter up to `chr.onHitByVehicle`. `physics.clientForce` is 0 without a server.
    fn hit_character(&self, cx: &Cx, p: &Pedestrian, at: Vector2) -> VehicleHit {
        let first = !self.contacts.borrow().is_persistent(p.id);
        let driver = self.get_driver().is_some();
        let (x, y, z) = self.xyz();
        let hit = hit_of(
            [x, y, z],
            self.jni_linear_velocity.get(),
            p.at,
            at,
            first,
            driver,
        );
        if hit.speed.is_none() {
            return hit;
        }
        self.apply_impulse_from_hit_pedestrian(p);
        if !p.prone && hit.first_impact {
            self.play_sound_hit_character(cx, p.id, p.at);
        }
        // triggerMusicIntensityEventVehicleHitCharacter
        if self.get_driver_regardless_of_tow().is_some() {
            cx.world().music.borrow_mut().push("VehicleHitCharacter");
        }
        self.contacts.borrow_mut().on_hit(p.clone());
        hit
    }

    /// zombie.vehicles.BaseVehicle.applyImpulseFromHitPedestrian
    fn apply_impulse_from_hit_pedestrian(&self, p: &Pedestrian) {
        let mut v = self.jni_linear_velocity.get();
        v.y = 0.0;
        let speed = length(v);
        if speed < 1.0e-5 {
            return;
        }
        let v = scaled(v, 1.0 / speed);
        let (x, y, _) = self.xyz();
        let (dx, dy) = (p.at[0] - x, p.at[1] - y);
        let len_sq = dx * dx + dy * dy;
        if len_sq.abs() < 1.0e-5 {
            return;
        }
        let len = f64::from(len_sq).sqrt() as f32;
        let to = Vector3f::new(-dx / len, 0.0, -dy / len);
        let along = dot(v, to);
        if along > 0.0 {
            return;
        }
        // IsoGameCharacter.getMass
        let strength = -along * 100.0 * if p.prone { 0.2 } else { 0.8 } * speed;
        let impulse = [scaled(to, strength), Vector3f::new(dx, 0.0, dy)];
        self.impulses.borrow_mut().push(impulse);
    }

    /// The pedestrians' part of zombie.vehicles.BaseVehicle.postupdate (applyDamageFromHitCharacters)
    fn post_update_contacts(&self, cx: &mut Cx, seconds: f32) -> Result<(), Fail> {
        let hits = self.contacts.borrow_mut().post_update(seconds);
        let (mut front, mut back) = (0, 0);
        for p in hits {
            // calculateDamageWithCharacter
            let speed = self.get_current_absolute_speed_km_hour();
            let damage = if speed < 5.0 {
                0
            } else {
                let alpha = pz_math::clamp((speed - 5.0) / 155.0, 0.0, 1.0);
                // PZMath.roundToInt of a positive number
                let damage = 60.0 * pz_math::lerp_func_ease_out_quad(alpha);
                ((damage + 0.5).floor() + 1.0e-4) as i32
            };
            // isCharacterInFront
            if self.get_local_pos(cx, p.at[0], p.at[1]).z > 0.0 {
                front += damage;
            } else {
                back += damage;
            }
        }
        self.damage_from_hit_chr(cx, front, back)
    }

    /// zombie.vehicles.BaseVehicle.damageFromHitChr
    pub fn damage_from_hit_chr(&self, cx: &mut Cx, front: i32, back: i32) -> Result<(), Fail> {
        if front > 0 {
            self.add_damage_front_hit_a_chr(cx, front)?;
        }
        if back > 0 {
            self.add_damage_rear_hit_a_chr(cx, back)?;
        }
        Ok(())
    }
}

/// What zombie.core.physics.RagdollController.vehicleCollision asks of the vehicles
fn ragdoll_contacts(cx: &Cx, all: &[Pedestrian], tested: &[(usize, Rc<VehicleObject>)]) {
    let w = cx.world();
    let mut last = w.ragdoll_vehicles.borrow_mut();
    last.retain(|id, _| all.iter().any(|p| p.id == *id && p.ragdoll));
    for p in all.iter().filter(|p| p.ragdoll) {
        if let Some((_, v)) = tested.iter().find(|(id, _)| *id == p.id) {
            last.insert(p.id, v.clone());
        }
        let Some(v) = last.get(&p.id) else {
            continue;
        };
        // BaseVehicle.isCollided
        let hit = v.test_collision_with_character(cx, p, 0.20000002);
        let (x, y, z) = v.xyz();
        let contact = RagdollContact {
            collided: hit.is_some_and(|at| at.x != -1.0),
            at: [x, y, z],
        };
        w.ragdoll_contacts.borrow_mut().push((p.id, contact));
    }
}

/// The zombies' `vehicle4testCollision` after the vehicles' update, then BaseVehicle.postupdate; the hits go to
/// `VehicleWorld.pedestrian_hits`.
pub(super) fn hit_pedestrians(cx: &mut Cx, tested: &[(usize, Rc<VehicleObject>)], seconds: f32) {
    let all = cx.world().pedestrians.borrow().clone();
    for (id, v) in tested {
        let hit = all.iter().find(|p| p.id == *id);
        if let Some(hit) = hit.and_then(|p| v.collide_with(cx, p)) {
            cx.world().pedestrian_hits.borrow_mut().push((*id, hit));
        }
    }
    ragdoll_contacts(cx, &all, tested);
    let vehicles = cx.world().vehicles.borrow().clone();
    for v in vehicles {
        if let Err(e) = v.post_update_contacts(cx, seconds) {
            let line = format!("BaseVehicle.damageFromHitChr {}: {e:?}", v.vehicle_id.get());
            cx.world().log.borrow_mut().push(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A contact hurts the vehicle once, then again only after 3.5 seconds without a touch.
    #[test]
    fn a_pushed_zombie_hurts_the_vehicle_once() {
        let zombie = |prone| Pedestrian {
            id: 7,
            at: [0.0; 3],
            next: [0.0; 2],
            angle: 0.0,
            prone,
            alive: true,
            ragdoll: false,
            outfit: None,
        };
        let mut c = Contacts::default();
        c.on_hit(zombie(true));
        assert!(
            c.post_update(0.0).is_empty(),
            "a body on the ground does not hurt"
        );
        let mut c = Contacts::default();
        c.on_hit(zombie(false));
        c.on_hit(zombie(false));
        assert_eq!(c.post_update(0.1).len(), 1);
        c.on_hit(zombie(false));
        assert!(c.post_update(3.0).is_empty(), "still pushed");
        assert!(c.post_update(3.0).is_empty() && c.is_persistent(7));
        assert!(c.post_update(1.0).is_empty() && !c.is_persistent(7));
        c.on_hit(zombie(false));
        assert_eq!(c.post_update(0.1).len(), 1);
    }

    #[test]
    fn a_body_reaches_from_the_feet_to_the_head() {
        assert_eq!(distance_sq_to_body([1.0, 1.0], 0.0, 1.0, 1.5), 0.25);
        let past_the_head = distance_sq_to_body([1.0, 1.0], 0.0, 2.65, 1.0);
        assert!((past_the_head - 1.0).abs() < 1.0e-5);
    }
}
