//! zombie.vehicles.BaseVehicle: mass, what the parts give the engine, the brakes and the wheels, the loot of a new
//! vehicle, and what a crash does.
use std::rc::Rc;

use super::part::{get_number_by_condition, item_stats, VehiclePartObject};
use super::vehicle::{Chr, VehicleObject};
use super::{BulletCall, Cx};
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::body_damage::body_damage::BodyDamage;
use crate::zombie::characters::body_damage::body_part_type::BODY_PART_TYPES;
use crate::zombie::core::math::pz_math;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::item_picker_roll::{script_actual_weight, script_float, script_str};
use crate::zombie::lua::container_items::with_script_and_all;
use crate::zombie::lua::exposed_doors::as_player;
use crate::zombie::lua::exposed_methods::npe;
use crate::zombie::lua::exposed_player::{
    actual_weight, capacity_weight, has_trait, script_of, IsoPlayerObject,
};
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::item_place::not_ported;
use crate::zombie::lua::timed_action::play_sound;
use crate::zombie::scripting::script_manager::ScriptManager;

/// The loot of a new vehicle, for the host whose loot tables fill it (`BaseVehicle.randomizeContainers`).
pub struct LootRequest {
    pub vehicle: Rc<VehicleObject>,
    /// `scriptType` and `scriptType + skinIndex`: the keys of `VehicleDistributions`
    pub script_type: String,
    pub skin: i32,
    /// `getSpecialLootChance() > 0 ? it : 8`
    pub special_loot_chance: i32,
    /// `specificDistributionId`
    pub specific: Option<String>,
    /// The parts whose container is not explored
    pub parts: Vec<Rc<VehiclePartObject>>,
}

impl LootRequest {
    /// Its containers: the place in `parts`, the type and the capacity
    pub fn containers(&self) -> Vec<(usize, String, i32)> {
        let parts = self.parts.iter().enumerate();
        parts
            .filter_map(|(i, p)| {
                let c = p.get_item_container()?;
                let c = c.c.borrow();
                Some((i, c.r#type.clone(), c.capacity))
            })
            .collect()
    }
}

/// zombie.inventory.InventoryItem.getWeight, with the overrides of Clothing, Food and HandWeapon
pub(super) fn get_weight(scripts: &ScriptManager, item: &InventoryItem) -> Result<f32, String> {
    let script = script_of(scripts, item)?;
    match &item.kind {
        ItemKind::Weapon(_) => return actual_weight(scripts, item),
        ItemKind::Food(_) if script_str(script, "replaceOnUse").is_some() => {
            return actual_weight(scripts, item)
        }
        ItemKind::Clothing(c, _) => {
            let weight = actual_weight(scripts, item)?;
            let mut wet = script_float(script, "weightWet");
            if wet <= 0.0 {
                wet = weight * 1.25;
            }
            return Ok(pz_math::lerp(weight, wet, c.wetness / 100.0));
        }
        _ => {}
    }
    // `weight`: Item.InstanceItem gives it the script's actual weight (1 to a Moveable), a custom weight sets both
    let own = match item.kind {
        ItemKind::Moveable(_) => 1.0,
        _ => script_actual_weight(script),
    };
    Ok(item.custom_weight.unwrap_or(own).max(0.0))
}

/// The character's `bodyDamage`
fn on_body<R>(p: &IsoPlayerObject, f: impl FnOnce(&mut BodyDamage) -> R) -> R {
    f(&mut p.player.borrow_mut().character.body_damage)
}

impl VehicleObject {
    /// zombie.vehicles.BaseVehicle.getMass
    pub fn get_mass(&self) -> f32 {
        let m = self.mass.get();
        if m < 0.0 {
            1.0
        } else {
            m
        }
    }
    /// zombie.vehicles.BaseVehicle.updateTotalMass
    pub fn update_total_mass(&self, cx: &mut Cx) -> Result<(), Fail> {
        // VirtualVehicle.updateTotalMass and updateBulletStats are empty; the library may have given the id away
        if self.removed_from_world.get() {
            return Ok(());
        }
        let mut plus = 0.0f32;
        for part in self.part_list() {
            if let Some(c) = part.get_item_container() {
                let c: Rc<dyn Userdata> = c;
                plus += capacity_weight(cx.s, &c)?;
            }
            if let Some(item) = part.get_inventory_item() {
                let w = with_script_and_all(cx.s, &item, |i, _, all| get_weight(all, i))?;
                plus += w.map_err(|e| not_ported(&e))?;
            }
        }
        let mass = crate::java::math_round_f32(self.initial_mass.get() + plus) as f32;
        self.mass.set(mass);
        if self.physics.get() {
            let id = self.vehicle_id.get();
            cx.world().call(BulletCall::SetMass(id, self.get_mass()));
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.updatePartStats
    pub fn update_part_stats(&self, cx: &mut Cx) -> Result<(), Fail> {
        self.braking_force.set(0.0);
        let Some(script) = self.script() else {
            return Ok(());
        };
        let attraction = cx.sandbox_double("ZombieAttractionMultiplier")?;
        let mut loudness = (f64::from(script.engine_loudness) * attraction / 2.0) as f32;
        let mut muffler = false;
        for part in self.part_list() {
            let Some(item) = part.get_inventory_item() else {
                continue;
            };
            let i = item_stats(cx, &item)?;
            let by = |v: f32, min| get_number_by_condition(v, i.condition as f32, min);
            let skill = part.mechanic_skill_installer.get() as f32;
            if i.brake_force > 0.0 {
                let mut force = by(i.brake_force, 5.0);
                force += force / 50.0 * skill;
                self.braking_force.set(self.braking_force.get() + force);
            }
            if i.wheel_friction > 0.0 {
                part.wheel_friction.set(0.0);
                let mut friction = by(i.wheel_friction, 0.2);
                friction += 0.1 * skill;
                part.wheel_friction.set(2.3f32.min(friction));
            }
            if i.suspension_compression > 0.0 {
                part.suspension_compression
                    .set(by(i.suspension_compression, 0.6));
                part.suspension_damping.set(by(i.suspension_damping, 0.6));
            }
            if i.engine_loudness > 0.0 {
                part.engine_loudness.set(by(i.engine_loudness, 10.0));
                loudness *= 1.0 + (100.0 - part.engine_loudness.get()) / 100.0;
                muffler = true;
            }
            if i.durability > 0.0 {
                part.set_durability(i.durability);
            }
        }
        if self.engine_part().is_some() {
            if !muffler {
                loudness *= 2.0;
            }
            self.engine.loudness.set(loudness as i32);
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.updateBulletStats (SystemDisabler.getdoVehicleLowRider is off)
    pub fn update_bullet_stats(&self, cx: &mut Cx) -> Result<(), Fail> {
        if self.is_burnt() || !cx.world().created.get() || self.removed_from_world.get() {
            return Ok(());
        }
        let Some(script) = self.script() else {
            return Ok(());
        };
        let mut chance_of_bump = 100;
        let mut friction_mul = 1.0f32;
        let speed = self.get_current_absolute_speed_km_hour();
        let offroad = self.is_doing_offroad(cx);
        let susp = if self.is_in_forest(cx) && offroad && speed > 1.0 {
            friction_mul = 0.7;
            chance_of_bump = 15;
            f64::from(cx.rand(|r| r.next_float(0.04, 0.13))?)
        } else if offroad && speed > 1.0 {
            chance_of_bump = 25;
            friction_mul = 0.7;
            f64::from(cx.rand(|r| r.next_float(0.02, 0.1))?)
        } else if speed > 1.0 && cx.rand(|r| r.next(100))? < 10 {
            f64::from(cx.rand(|r| r.next_float(0.01, 0.05))?)
        } else {
            0.0
        };
        if cx.is_raining()? {
            friction_mul -= 0.3;
        }
        let mut data = cx.world().wheel_params.get();
        for (i, wheel) in script.wheels.iter().enumerate().take(4) {
            // updateBulletStatsWheel
            let d = &mut data[i * 6..i * 6 + 6];
            let at = self.get_world_pos(cx, wheel.offset);
            let id = wheel.id.as_deref().unwrap_or("null");
            let part = self.part(&format!("Tire{id}"));
            let suspension = self.part(&format!("Suspension{id}"));
            let installed = |p: &Rc<VehiclePartObject>| p.get_inventory_item().is_some();
            let bumps = match part.filter(installed) {
                Some(part) => {
                    d[0] = 1.0;
                    let room = part.get_container_capacity()? - 10;
                    d[1] = (part.get_container_content_amount() / room as f32).min(1.0);
                    d[2] = friction_mul * part.wheel_friction.get();
                    match suspension.filter(installed) {
                        Some(s) => {
                            d[3] = s.suspension_damping.get();
                            d[4] = s.suspension_compression.get();
                        }
                        None => (d[3], d[4]) = (0.1, 0.1),
                    }
                    chance_of_bump > 0
                }
                None => {
                    d[..5].copy_from_slice(&[0.0, 30.0, 0.0, 2.88, 3.83]);
                    true
                }
            };
            d[5] = if bumps && cx.rand(|r| r.next(chance_of_bump))? == 0 {
                let period = 2.4f64;
                ((period * f64::from(at.x)).sin() * (period * f64::from(at.y)).sin() * susp) as f32
            } else {
                0.0
            };
        }
        let w = cx.world();
        w.wheel_params.set(data);
        let id = self.vehicle_id.get();
        // a vehicle not added yet is -1: the library only warns that there is none
        if id != -1 {
            w.call(BulletCall::SetParams(id, data));
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.randomizeContainers: the draws are the host's, with its loot tables; it answers with
    /// `take_loot`.
    pub fn randomize_containers(&self, cx: &mut Cx) -> Result<(), Fail> {
        let name = self.script_name.borrow().clone();
        let script_type = name.split_once('.').map_or(&*name, |(_, n)| n).to_string();
        let chance = self.script().map_or(0, |s| s.special_loot_chance);
        let mut parts = self.part_list();
        parts.retain(|p| {
            p.get_item_container()
                .is_some_and(|c| !c.c.borrow().explored)
        });
        let request = LootRequest {
            vehicle: self
                .me
                .upgrade()
                .ok_or_else(crate::zombie::lua::exposed_methods::npe)?,
            script_type,
            skin: self.skin_index.get(),
            special_loot_chance: if chance > 0 { chance } else { 8 },
            specific: self.specific_distribution.borrow().clone(),
            parts,
        };
        cx.world().loot.borrow_mut().push(request);
        Ok(())
    }
    /// The end of randomizeContainer and randomizeContainers: OnFillContainer, then the container is explored.
    pub fn loot_filled(&self, cx: &mut Cx, part: &Rc<VehiclePartObject>) -> Result<(), Fail> {
        let Some(c) = part.get_item_container() else {
            return Ok(());
        };
        let name = self.script_name.borrow().clone();
        let script_type = name.split_once('.').map_or(&*name, |(_, n)| n).to_string();
        let r#type = c.c.borrow().r#type.clone();
        let o: Rc<dyn Userdata> = c.clone();
        let args = [
            Object::str(&script_type),
            Object::str(&r#type),
            Object::Userdata(o),
        ];
        cx.trigger("OnFillContainer", &args)?;
        c.c.borrow_mut().explored = true;
        self.update_total_mass(cx)
    }

    /// zombie.vehicles.BaseVehicle.repair
    pub fn repair(&self, cx: &mut Cx) -> Result<(), Fail> {
        for part in self.part_list() {
            part.repair(cx)?;
        }
        self.rust.set(0.0);
        self.blood_intensity.borrow_mut().clear();
        self.do_damage_overlay.set(true);
        Ok(())
    }
    pub fn set_general_part_condition(
        &self,
        cx: &mut Cx,
        base_quality: f32,
        chance_to_spawn_damaged: f32,
    ) -> Result<(), Fail> {
        for part in self.part_list() {
            part.set_general_condition(cx, None, base_quality, chance_to_spawn_damaged)?;
        }
        Ok(())
    }

    pub fn get_blood_intensity(&self, id: &str) -> f32 {
        let all = self.blood_intensity.borrow();
        all.get(id).map_or(0.0, |b| *b as u8 as f32 / 100.0)
    }
    /// zombie.vehicles.BaseVehicle.setBloodIntensity
    pub fn set_blood_intensity(&self, id: &str, intensity: f32) {
        let v = (intensity.clamp(0.0, 1.0) * 100.0) as i32 as i8;
        let mut all = self.blood_intensity.borrow_mut();
        if all.get(id) != Some(&v) {
            all.insert(id.to_string(), v);
            self.do_damage_overlay.set(true);
        }
    }

    // ---- crashes ----

    /// zombie.vehicles.BaseVehicle.crash. NOT PORTED: the statistics.
    pub fn crash(&self, cx: &mut Cx, delta: f32, front: bool) -> Result<(), Fail> {
        let modifier = match cx.sandbox_int("CarDamageOnImpact")? {
            1 => 1.9f32,
            2 => 1.6,
            4 => 1.1,
            5 => 0.9,
            _ => 1.3,
        };
        let delta = delta.abs() / modifier;
        if front {
            self.add_damage_front(cx, delta as i32)?;
        } else {
            self.add_damage_rear(cx, (delta / modifier).abs() as i32)?;
        }
        self.damage_players(cx, delta.abs())?;
        let sound = if delta < 5.0 {
            "VehicleCrash1"
        } else if delta < 30.0 {
            "VehicleCrash2"
        } else {
            "VehicleCrash"
        };
        self.play_sound(cx, sound);
        let towed = self.towing.borrow().upgrade();
        if let Some(towed) = towed {
            towed.crash(cx, delta, front)?;
        }
        crate::zombie::lua::animals::trailer::crash(cx.s, cx.t, self, delta, front)?;
        if self.get_driver_regardless_of_tow().is_some() {
            cx.world().music.borrow_mut().push("VehicleCrash");
        }
        Ok(())
    }

    fn installed(&self, id: &str) -> Option<Rc<VehiclePartObject>> {
        self.part(id).filter(|p| p.get_inventory_item().is_some())
    }
    fn roll(cx: &mut Cx, min: i32, max: i32) -> Result<i32, Fail> {
        cx.rand(|r| r.next_range(min, max))
    }
    /// `part.damage(Rand.Next(Math.max(1, dmg - less), dmg + more))` of an installed part
    fn hurt(&self, cx: &mut Cx, id: &str, dmg: i32, less: i32, more: i32) -> Result<(), Fail> {
        if let Some(p) = self.installed(id) {
            let amount = Self::roll(cx, 1.max(dmg - less), dmg + more)?;
            p.damage(cx, amount)?;
        }
        Ok(())
    }
    /// zombie.vehicles.BaseVehicle.damageHeadlight
    fn damage_headlight(&self, cx: &mut Cx, id: &str, dmg: i32) -> Result<(), Fail> {
        if let Some(p) = self.installed(id) {
            p.damage(cx, dmg)?;
            if p.condition.get() <= 0 {
                p.set_inventory_item(cx, None, 0)?;
            }
        }
        Ok(())
    }
    /// The truck bed's `setCondition(getCondition() - Rand.Next(...))` with its item's stats
    fn hurt_truck_bed(&self, cx: &mut Cx, dmg: i32, less: i32, more: i32) -> Result<(), Fail> {
        if let Some(p) = self.installed("TruckBed") {
            let c = p.condition.get() - Self::roll(cx, 1.max(dmg - less), dmg + more)?;
            p.set_condition(cx, c)?;
            let item = p.get_inventory_item();
            p.do_inventory_item_stats(cx, item.as_ref(), 0)?;
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.addDamageFrontHitAChr
    pub fn add_damage_front_hit_a_chr(&self, cx: &mut Cx, dmg: i32) -> Result<(), Fail> {
        if self.is_driver_god_mode() || dmg < 4 && cx.rand(|r| r.next_bool(7))? {
            return Ok(());
        }
        self.hurt(cx, "EngineDoor", dmg, 10, 3)?;
        let hood = self.part("EngineDoor");
        let open = hood.is_some_and(|p| p.condition.get() <= 0 || p.get_inventory_item().is_none());
        if open && cx.rand(|r| r.next_bool(4))? {
            if let Some(engine) = self.part("Engine") {
                let amount = Self::roll(cx, 2, 4)?;
                engine.damage(cx, amount)?;
            }
        }
        if dmg > 12 {
            self.hurt(cx, "Windshield", dmg, 10, 3)?;
        }
        if cx.rand(|r| r.next(5))? < dmg {
            let left = cx.rand(|r| r.next_bool(2))?;
            let id = if left {
                "TireFrontLeft"
            } else {
                "TireFrontRight"
            };
            if let Some(p) = self.installed(id) {
                let amount = Self::roll(cx, 1, 3)?;
                p.damage(cx, amount)?;
            }
        }
        for id in ["HeadlightLeft", "HeadlightRight"] {
            if cx.rand(|r| r.next(7))? < dmg {
                let amount = Self::roll(cx, 1, 4)?;
                self.damage_headlight(cx, id, amount)?;
            }
        }
        self.set_blood_intensity("Front", self.get_blood_intensity("Front") + 0.01);
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.addDamageRearHitAChr
    pub fn add_damage_rear_hit_a_chr(&self, cx: &mut Cx, dmg: i32) -> Result<(), Fail> {
        if self.is_driver_god_mode() || dmg < 4 && cx.rand(|r| r.next_bool(7))? {
            return Ok(());
        }
        self.hurt_truck_bed(cx, dmg, 10, 3)?;
        self.hurt(cx, "DoorRear", dmg, 10, 3)?;
        self.hurt(cx, "TrunkDoor", dmg, 10, 3)?;
        if dmg > 12 {
            if let Some(p) = self.installed("WindshieldRear") {
                p.damage(cx, dmg)?;
            }
        }
        if cx.rand(|r| r.next(5))? < dmg {
            let left = cx.rand(|r| r.next_bool(2))?;
            let id = if left {
                "TireRearLeft"
            } else {
                "TireRearRight"
            };
            if let Some(p) = self.installed(id) {
                let amount = Self::roll(cx, 1, 3)?;
                p.damage(cx, amount)?;
            }
        }
        for id in ["HeadlightRearLeft", "HeadlightRearRight"] {
            if cx.rand(|r| r.next(7))? < dmg {
                let amount = Self::roll(cx, 1, 4)?;
                self.damage_headlight(cx, id, amount)?;
            }
        }
        if cx.rand(|r| r.next(6))? < dmg {
            if let Some(p) = self.installed("GasTank") {
                let amount = Self::roll(cx, 1, 3)?;
                p.damage(cx, amount)?;
            }
        }
        self.set_blood_intensity("Rear", self.get_blood_intensity("Rear") + 0.01);
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.addDamageFront
    fn add_damage_front(&self, cx: &mut Cx, dmg: i32) -> Result<(), Fail> {
        if self.is_driver_god_mode() {
            return Ok(());
        }
        let left = self.current_front_end_durability.get();
        self.current_front_end_durability
            .set(left.wrapping_sub(dmg));
        self.hurt(cx, "EngineDoor", dmg, 5, 5)?;
        let hood = self.installed("EngineDoor");
        if hood.is_none_or(|p| p.condition.get() < 25) {
            if let Some(engine) = self.part("Engine") {
                let amount = Self::roll(cx, 1.max(dmg - 3), dmg + 3)?;
                engine.damage(cx, amount)?;
            }
        }
        self.hurt(cx, "Windshield", dmg, 5, 5)?;
        for (door, window) in [
            ("DoorFrontLeft", "WindowFrontLeft"),
            ("DoorFrontRight", "WindowFrontRight"),
        ] {
            if cx.rand(|r| r.next(4))? == 0 {
                self.hurt(cx, door, dmg, 5, 5)?;
                self.hurt(cx, window, dmg, 5, 5)?;
            }
        }
        for id in ["HeadlightLeft", "HeadlightRight"] {
            if cx.rand(|r| r.next(20))? < dmg {
                self.damage_headlight(cx, id, dmg)?;
            }
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.addDamageRear
    fn add_damage_rear(&self, cx: &mut Cx, dmg: i32) -> Result<(), Fail> {
        if self.is_driver_god_mode() {
            return Ok(());
        }
        let left = self.current_rear_end_durability.get();
        self.current_rear_end_durability.set(left.wrapping_sub(dmg));
        self.hurt_truck_bed(cx, dmg, 5, 5)?;
        self.hurt(cx, "DoorRear", dmg, 5, 5)?;
        self.hurt(cx, "TrunkDoor", dmg, 5, 5)?;
        if let Some(p) = self.installed("WindshieldRear") {
            p.damage(cx, dmg)?;
        }
        for (door, window) in [
            ("DoorRearLeft", "WindowRearLeft"),
            ("DoorRearRight", "WindowRearRight"),
        ] {
            if cx.rand(|r| r.next(4))? == 0 {
                self.hurt(cx, door, dmg, 5, 5)?;
                self.hurt(cx, window, dmg, 5, 5)?;
            }
        }
        for id in ["HeadlightRearLeft", "HeadlightRearRight"] {
            if cx.rand(|r| r.next(20))? < dmg {
                self.damage_headlight(cx, id, dmg)?;
            }
        }
        if cx.rand(|r| r.next(20))? < dmg {
            self.hurt(cx, "Muffler", dmg, 5, 5)?;
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.damagePlayers
    fn damage_players(&self, cx: &mut Cx, damage: f32) -> Result<(), Fail> {
        if !cx.sandbox_bool("PlayerDamageFromCrash")? {
            return Ok(());
        }
        for seat in 0..self.get_max_passengers() {
            if let Some(chr) = self.get_character(seat) {
                self.add_random_damage_from_crash(cx, &chr, damage)?;
                let args = [
                    Object::Userdata(chr),
                    Object::str("CARCRASHDAMAGE"),
                    Object::Number(f64::from(damage)),
                ];
                cx.trigger("OnPlayerGetDamage", &args)?;
            }
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.addRandomDamageFromCrash
    fn add_random_damage_from_crash(
        &self,
        cx: &mut Cx,
        chr: &Chr,
        damage: f32,
    ) -> Result<(), Fail> {
        let mut parts = 1;
        if damage > 40.0 {
            parts = Self::roll(cx, 1, 3)?;
        }
        if damage > 70.0 {
            parts = Self::roll(cx, 2, 4)?;
        }
        let all = self.part_list();
        let broken =
            |p: &&Rc<VehiclePartObject>| p.window.borrow().is_some() && p.condition.get() < 15;
        let broken_glass = all.iter().filter(broken).count() as i32;
        let severity = cx.sandbox_int("InjurySeverity")?;
        let fractures = cx.sandbox_bool("BoneFracture")?;
        let protection = self.script().ok_or_else(npe)?.player_damage_protection;
        let p = as_player(chr)?;
        let fast = has_trait(p, &["fasthealer"]);
        let slow = has_trait(p, &["slowhealer"]);
        for _ in 0..parts {
            // BodyPartType.Hand_L .. MAX
            let index = Self::roll(cx, 0, 17)? as usize;
            let mut real = cx.rand(|r| r.next_float(damage - 15.0, damage))?.max(5.0);
            if fast {
                real *= 0.8;
            } else if slow {
                real *= 1.2;
            }
            match severity {
                1 => real *= 0.5,
                3 => real *= 1.5,
                _ => {}
            }
            real *= protection;
            real *= 0.9;
            on_body(p, |b| b.body_parts[index].reduce_health(real));
            let deep_wound = |cx: &mut Cx, index: usize| {
                cx.rand(|r| {
                    on_body(p, |b| {
                        b.body_parts[index].generate_deep_wound(r, fast, slow, severity);
                    })
                })
            };
            if real > 40.0 && cx.rand(|r| r.next(12))? == 0 {
                deep_wound(cx, index)?;
            } else if real > 50.0 && cx.rand(|r| r.next(10))? == 0 && fractures {
                if matches!(BODY_PART_TYPES[index].0, "Neck" | "Groin") {
                    deep_wound(cx, index)?;
                } else {
                    let time = cx.rand(|r| {
                        let min = r.next_float(10.0, real + 10.0);
                        let max = r.next_float(real + 20.0, real + 30.0);
                        r.next_float(min, max)
                    })?;
                    // BodyPart.generateFracture
                    let old = on_body(p, |b| b.body_parts[index].fracture_time);
                    if old <= 0.0 && time > 0.0 {
                        play_sound(cx.s, p, "FirstAidFracture".into())?;
                    }
                    on_body(p, |b| b.body_parts[index].fracture_time = time);
                }
            }
            if real > 30.0 && cx.rand(|r| r.next(12 - broken_glass))? == 0 {
                let cut =
                    cx.rand(|r| on_body(p, |b| b.set_scratched_window(r, fast, slow, severity)))?;
                let cut = cut.map_err(|e| not_ported(&e))?;
                if cx.rand(|r| r.next(5))? == 0 {
                    deep_wound(cx, cut)?;
                    on_body(p, |b| b.body_parts[cut].have_glass = true);
                }
            }
        }
        Ok(())
    }
}
