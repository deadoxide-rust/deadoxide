//! zombie.core.physics.CarController: what the driver's keys do to the engine, the gears, the brakes and the wheels.
//! NOT PORTED: the gamepad, and `control_Forward` (the original never calls it).
use std::cell::Cell;

use super::engine::{adjust_for_framerate, EngineState};
use super::geometry::is_left;
use super::vehicle::VehicleObject;
use super::{BulletCall, Cx};
use crate::org::joml::vector3f::Vector3f;
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::lua::exposed_doors::as_player;
use crate::zombie::lua::exposed_game_time::set_current_game_speed;
use crate::zombie::lua::exposed_player::has_trait;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::scripting::objects::vehicle_script::VehicleScript;

/// The fields of a CarController (`vehicle.physics`), and its ClientControls.
#[derive(Default)]
pub struct ControllerState {
    pub engine_force: Cell<f32>,
    pub braking_force: Cell<f32>,
    pub vehicle_steering: Cell<f32>,
    pub is_gas: Cell<bool>,
    pub is_gas_r: Cell<bool>,
    pub is_break: Cell<bool>,
    at_rest_timer: Cell<f32>,
    regulator_timer: Cell<f32>,
    pub speed: Cell<f32>,
    engine_starting_from_keyboard: Cell<bool>,
    drunk_delay_command_timer: Cell<f32>,
    was_breaking: Cell<bool>,
    was_gas: Cell<bool>,
    was_gas_r: Cell<bool>,
    was_steering: Cell<bool>,
    // zombie.core.physics.CarController.ClientControls
    pub steering: Cell<f32>,
    pub forward: Cell<bool>,
    pub backward: Cell<bool>,
    pub brake: Cell<bool>,
    pub shift: Cell<bool>,
    pub was_using_parking_brakes: Cell<bool>,
    pub force_brake: Cell<i64>,
}

/// The driving keys that are down (GameKeyboard.isKeyDown of LEFT, RIGHT, FORWARD, BACKWARD, BRAKE, CRUISE_CONTROL).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrivingKeys {
    pub left: bool,
    pub right: bool,
    pub forward: bool,
    pub backward: bool,
    pub brake: bool,
    pub cruise_control: bool,
}

impl ControllerState {
    /// A new CarController's fields
    pub fn reset(&self) {
        self.engine_force.set(0.0);
        self.braking_force.set(0.0);
        self.vehicle_steering.set(0.0);
        self.at_rest_timer.set(-1.0);
        self.regulator_timer.set(0.0);
        self.speed.set(0.0);
        self.engine_starting_from_keyboard.set(false);
        self.drunk_delay_command_timer.set(0.0);
        for b in [
            &self.is_gas,
            &self.is_gas_r,
            &self.is_break,
            &self.was_breaking,
            &self.was_gas,
            &self.was_gas_r,
            &self.was_steering,
        ] {
            b.set(false);
        }
        self.reset_controls();
    }
    /// zombie.core.physics.CarController.ClientControls.reset
    pub fn reset_controls(&self) {
        self.steering.set(0.0);
        self.forward.set(false);
        self.backward.set(false);
        self.brake.set(false);
        self.shift.set(false);
        self.was_using_parking_brakes.set(false);
        self.force_brake.set(0);
    }
    pub fn is_gas_pedal_pressed(&self) -> bool {
        self.is_gas.get() || self.is_gas_r.get()
    }
    fn pedals(&self, gas: bool, gas_r: bool, brake: bool) {
        self.is_gas.set(gas);
        self.is_gas_r.set(gas_r);
        self.is_break.set(brake);
    }
}

/// zombie.scripting.objects.VehicleScript.getSteeringClamp
fn steering_clamp(script: &VehicleScript, speed: f32) -> f32 {
    let mut delta = speed.abs() / script.max_speed;
    if delta > 1.0 {
        delta = 1.0;
    }
    delta = 1.0 - delta;
    (0.9 - script.steering_clamp) * delta + script.steering_clamp
}

impl VehicleObject {
    pub fn add_engine_speed(&self, by: f64) {
        self.engine.speed.set(self.engine.speed.get() + by);
    }
    fn drunk_level(&self) -> i32 {
        use crate::zombie::scripting::objects::moodle_type::MoodleType;
        let driver = self.get_driver();
        let Some(p) = driver.as_ref().and_then(|d| as_player(d).ok()) else {
            return 0;
        };
        let moodles = p.moodles.borrow();
        moodles
            .as_ref()
            .map_or(0, |m| m.get_moodle_level(MoodleType::Drunk))
    }
    /// (SPEED_DEMON, SUNDAY_DRIVER) of the driver
    fn driver_traits(&self) -> (bool, bool) {
        let driver = self.get_driver();
        let Some(p) = driver.as_ref().and_then(|d| as_player(d).ok()) else {
            return (false, false);
        };
        (
            has_trait(p, &["base:speeddemon"]),
            has_trait(p, &["base:sundaydriver"]),
        )
    }

    /// zombie.vehicles.BaseVehicle.updateControls, CarController.updateControls
    pub fn update_controls(&self, cx: &mut Cx) -> Result<(), Fail> {
        if !self.physics.get() || !self.is_operational(cx)? {
            return Ok(());
        }
        if let Some(d) = self.get_driver() {
            if cx.is_block_movement(&d)? {
                return Ok(());
            }
        }
        let c = &self.controller;
        // isKeyboardControlled: the first player drives and nothing tows the vehicle
        if self.get_driver().is_some() && self.towed_by.borrow().upgrade().is_none() {
            let k = cx.world().keys.get();
            let mut steering = 0.0;
            if k.left {
                steering -= 1.0;
            }
            if k.right {
                steering += 1.0;
            }
            c.steering.set(steering);
            c.forward.set(k.forward);
            c.backward.set(k.backward);
            c.brake.set(k.brake);
            c.shift.set(k.cruise_control);
            if k.brake {
                c.was_using_parking_brakes.set(true);
            }
        }
        if c.force_brake.get() != 0 {
            let dt = cx.world().now_ms.get() - c.force_brake.get();
            if dt > 0 && dt < 1000 {
                c.brake.set(true);
                c.shift.set(false);
            }
        }
        Ok(())
    }

    /// zombie.core.physics.CarController.delayCommandWhileDrunk: whether the command goes through now
    fn delay_command_while_drunk(&self, cx: &Cx) -> bool {
        let timer = self.controller.drunk_delay_command_timer.get() + cx.multiplier();
        let go = (adjust_for_framerate(cx, 4 * self.drunk_level()) as f32) < timer;
        self.controller
            .drunk_delay_command_timer
            .set(if go { 0.0 } else { timer });
        go
    }

    /// zombie.core.physics.CarController.update
    pub fn update_controller(&self, cx: &mut Cx) -> Result<(), Fail> {
        if self.towed_by.borrow().upgrade().is_some() {
            return Ok(());
        }
        let script = self.need_script()?;
        let c = &self.controller;
        c.speed.set(self.get_current_speed_km_hour());
        let drunk = self.drunk_level() > 1;
        let mut dot = 0.0f32;
        let mut v = self.jni_linear_velocity.get();
        v.y = 0.0;
        let length = (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
        if f64::from(length) > 0.5 {
            // Vector3f.normalize: by the inverse of the length
            let inv = 1.0 / length;
            let f = self.get_forward_vector();
            dot = v.x * inv * f.x + v.y * inv * f.y + v.z * inv * f.z;
        }
        let limit_mod = 1.0f32;
        let speed_limited = self.get_current_speed_km_hour() * limit_mod;
        c.pedals(false, false, false);
        if c.forward.get() {
            c.pedals(dot >= 0.0, false, dot < 0.0);
        }
        if c.backward.get() {
            c.pedals(
                false,
                c.is_gas_r.get() || dot <= 0.0,
                c.is_break.get() || dot > 0.0,
            );
        }
        if c.brake.get() || c.forward.get() && c.backward.get() {
            c.pedals(false, false, true);
        }
        if drunk && self.engine.state.get() != EngineState::Idle {
            if c.is_break.get() && !c.was_breaking.get() {
                c.is_break.set(self.delay_command_while_drunk(cx));
            }
            if c.is_gas.get() && !c.was_gas.get() {
                c.is_gas.set(self.delay_command_while_drunk(cx));
            }
            if c.is_gas_r.get() && !c.was_gas_r.get() {
                c.is_gas_r.set(self.delay_command_while_drunk(cx));
            }
            if c.steering.get() != 0.0
                && !c.was_steering.get()
                && !self.delay_command_while_drunk(cx)
            {
                c.steering.set(0.0);
            }
        }
        self.update_regulator(cx);
        c.was_breaking.set(c.is_break.get());
        c.was_gas.set(c.is_gas.get());
        c.was_gas_r.set(c.is_gas_r.get());
        c.was_steering.set(c.steering.get() != 0.0);
        if !c.is_gas_r.get() && self.is_invalid_chunk_ahead(cx)
            || !c.is_gas.get() && self.is_invalid_chunk_behind(cx)
        {
            c.pedals(false, false, true);
        }
        if c.shift.get() {
            c.pedals(false, false, false);
            c.was_using_parking_brakes.set(false);
        }
        let mut throttle = self.throttle.get();
        let step = cx.multiplier() / 30.0;
        if c.is_gas_pedal_pressed() {
            throttle += step;
        } else {
            throttle -= step;
        }
        throttle = throttle.clamp(0.0, 1.0);
        if self.regulator.get() && !c.is_gas_pedal_pressed() {
            throttle = 0.5;
            if speed_limited < self.regulator_speed.get() {
                c.is_gas.set(true);
            }
        }
        self.throttle.set(throttle);
        let fps_mod = cx.multiplier() / 0.8;
        // ControlState: Braking, Forward, Reverse, NoControl
        let (gas, gas_r, brake) = (c.is_gas.get(), c.is_gas_r.get(), c.is_break.get());
        if brake || gas != gas_r {
            // UIManager.speedControls.SetCurrentGameSpeed(1)
            set_current_game_speed(cx.s, 1);
        }
        if brake {
            self.update_back_signal();
            self.control_braking(cx, &script)?;
        } else if gas && !gas_r {
            self.control_forward_new(cx, &script, speed_limited)?;
            self.update_back_signal();
        } else if !gas && gas_r {
            self.control_reverse(cx, &script, speed_limited);
            self.update_back_signal();
        } else {
            self.control_no_control(cx, &script);
            self.update_back_signal();
        }
        // updateBrakeLights
        self.stoplights_on.set(brake);
        self.update_ramming_sound(cx, &script, speed_limited)?;

        let mut steering = c.vehicle_steering.get();
        if c.steering.get().abs() > 0.1 {
            let mut delta = 1.0 - c.speed.get() / self.max_speed.get();
            if delta < 0.1 {
                delta = 0.1;
            }
            steering -= (c.steering.get() + steering) * 0.06 * fps_mod * delta;
        } else if f64::from(steering.abs()) <= 0.04 {
            steering = 0.0;
        } else if steering > 0.0 {
            steering -= 0.04 * fps_mod;
            steering = steering.max(0.0);
        } else {
            steering += 0.04 * fps_mod;
            steering = steering.min(0.0);
        }
        let clamp = steering_clamp(&script, c.speed.get());
        steering = pz_math::clamp(steering, -clamp, clamp);
        c.vehicle_steering.set(steering);
        self.check_tire();
        if self.is_doing_offroad(cx) {
            let mut gear = self.transmission_number.get();
            if gear <= 0 {
                gear = 1;
            }
            let towing = self.towing.borrow().upgrade().is_some();
            let mult = if towing { 0.8f32 } else { 0.6 };
            let alpha = 1.0 - pz_math::clamp_i32(gear - 1, 0, 7) as f32 / 15.0;
            let limit = pz_math::lerp(0.0, 1.0, alpha) * mult * script.offroad_efficiency;
            c.engine_force.set(c.engine_force.get() * limit);
        }
        self.current_steering.set(steering);
        self.set_braking(brake);
        self.check_should_be_active(cx);
        self.control_vehicle(cx, c.engine_force.get());
        if c.engine_force.get() > 0.0
            && self.engine.state.get() == EngineState::Idle
            && !c.engine_starting_from_keyboard.get()
        {
            c.engine_starting_from_keyboard.set(true);
            let have_key = match self.get_driver() {
                Some(d) => self.find_key(cx, &d)?.is_some(),
                None => return Err(crate::zombie::lua::exposed_methods::npe()),
            };
            self.try_start_engine(cx, have_key)?;
        }
        if c.engine_starting_from_keyboard.get() && c.engine_force.get() == 0.0 {
            c.engine_starting_from_keyboard.set(false);
        }
        if self.engine.state.get() != EngineState::Running {
            if self.get_current_speed_km_hour() > 5.0 && !script.wheels.is_empty() {
                self.control_vehicle(cx, 0.0);
            } else {
                self.park(cx);
            }
        }
        Ok(())
    }

    /// Bullet.controlVehicle with the controller's brake and steering
    fn control_vehicle(&self, cx: &Cx, engine: f32) {
        cx.world().call(BulletCall::Control {
            id: self.vehicle_id.get(),
            engine,
            brake: self.controller.braking_force.get(),
            steering: self.controller.vehicle_steering.get(),
        });
    }
    /// zombie.vehicles.BaseVehicle.setBraking
    fn set_braking(&self, braking: bool) {
        self.is_braking.set(braking);
        if braking && self.brake_between_updates_speed.get() == 0.0 {
            self.brake_between_updates_speed
                .set(self.get_current_absolute_speed_km_hour());
        }
    }

    /// zombie.core.physics.CarController.updateRegulator
    fn update_regulator(&self, cx: &Cx) {
        let c = &self.controller;
        if c.regulator_timer.get() > 0.0 {
            // GameTime.getThirtyFPSMultiplier
            let t = c.regulator_timer.get() - cx.multiplier() / 1.6;
            c.regulator_timer.set(t);
        }
        if !c.shift.get() {
            if c.is_gas_r.get() || c.is_break.get() {
                self.regulator.set(false);
            }
            return;
        }
        let speed = self.regulator_speed.get();
        let may = !self.regulator.get() && speed == 0.0 || self.regulator.get();
        if c.forward.get() && c.regulator_timer.get() <= 0.0 {
            if speed < self.max_speed.get() + 20.0 && may {
                let now = self.get_current_speed_for_regulator();
                self.regulator_speed.set(if speed == 0.0 && now != speed {
                    now
                } else {
                    speed + 5.0
                });
            }
            self.regulator.set(true);
            c.regulator_timer.set(20.0);
        } else if c.backward.get() && c.regulator_timer.get() <= 0.0 {
            c.regulator_timer.set(20.0);
            if speed >= 5.0 && may {
                self.regulator_speed.set(speed - 5.0);
            }
            self.regulator.set(true);
            if self.regulator_speed.get() <= 0.0 {
                self.regulator_speed.set(0.0);
                self.regulator.set(false);
            }
        }
    }

    /// zombie.core.physics.CarController.control_NoControl
    fn control_no_control(&self, cx: &Cx, script: &VehicleScript) {
        let c = &self.controller;
        c.engine_force.set(0.0);
        if self.engine_part().is_none() {
            self.transmission_number.set(0);
            c.braking_force.set(10.0);
            return;
        }
        let fps = cx.multiplier() / 0.8;
        if !self.is_engine_running() {
            let speed = self.engine.speed.get();
            if speed > 0.0 {
                self.engine
                    .speed
                    .set((speed - f64::from(50.0 * fps)).max(0.0));
            }
        } else if self.engine.speed.get() > f64::from(script.engine_idle_speed) {
            if !self.regulator.get() {
                self.add_engine_speed(f64::from(-20.0 * fps));
            }
        } else {
            self.add_engine_speed(f64::from(20.0 * fps));
        }
        if !self.regulator.get() {
            self.transmission_number.set(0);
        }
        let fast = self.engine.speed.get() > 1000.0;
        c.braking_force.set(if fast { 15.0 } else { 10.0 });
    }

    /// zombie.core.physics.CarController.control_Braking
    fn control_braking(&self, cx: &mut Cx, script: &VehicleScript) -> Result<(), Fail> {
        let fps = cx.multiplier() / 0.8;
        if self.engine.speed.get() > f64::from(script.engine_idle_speed) {
            let r = cx.rand(|r| r.next_range(10, 30))?;
            self.add_engine_speed(f64::from(-r as f32 * fps));
        } else {
            let r = cx.rand(|r| r.next(20))?;
            self.add_engine_speed(f64::from(r as f32 * fps));
        }
        self.transmission_number.set(0);
        let c = &self.controller;
        c.engine_force.set(0.0);
        let mut brake = self.braking_force.get();
        if c.brake.get() {
            brake *= 13.0;
        }
        c.braking_force.set(brake);
        Ok(())
    }

    /// zombie.core.physics.CarController.control_ForwardNew
    fn control_forward_new(
        &self,
        cx: &mut Cx,
        script: &VehicleScript,
        speed: f32,
    ) -> Result<(), Fail> {
        let fps = cx.multiplier() / 0.8;
        let (fast_driver, slow_driver) = self.driver_traits();
        let gears = script.gear_ratio_count;
        let rpm = cx.engine_rpm(script)?;
        let data = |gear: i32| {
            let i = usize::try_from(gear - 1).ok();
            let d = i.and_then(|i| rpm.rpm_data.get(i).cloned().flatten());
            d.ok_or_else(crate::zombie::lua::exposed_methods::npe)
        };
        let max_speed = self.max_speed.get();
        let speed_per_gear = max_speed / gears as f32;
        let clamped = pz_math::clamp(speed, 0.0, max_speed);
        let gear = ((clamped / speed_per_gear).floor() as i32 + 1).min(gears);
        let engine_speed_calc = data(gear)?.gear_change;
        // targetTransmissionNumber: Speed1 outside 1..=8
        let target = if (1..=8).contains(&gear) { gear } else { 1 };
        let now = self.transmission_number.get();
        if now == 0 {
            self.transmission_number.set(target);
        } else if now >= 1
            && now < target
            && self.engine.speed.get() >= f64::from(data(now)?.gear_change)
            && speed >= speed_per_gear * now as f32
        {
            self.transmission_number.set(target);
            self.engine
                .speed
                .set(f64::from(data(target)?.after_gear_change));
        }
        let now = self.transmission_number.get();
        if now < gears && now >= 1 {
            let top = f64::from(data(now)?.gear_change + 100.0);
            self.engine.speed.set(self.engine.speed.get().min(top));
        }
        let es = self.engine.speed.get();
        if es > f64::from(engine_speed_calc) {
            let down = (0.5 * (es - f64::from(engine_speed_calc))).min(10.0);
            self.add_engine_speed(-down * f64::from(fps));
        } else {
            let up = match now {
                1 => 10.0f32,
                2 => 8.0,
                3 => 7.0,
                4 => 6.0,
                5 => 5.0,
                _ => 4.0,
            };
            self.add_engine_speed(f64::from(up * fps));
        }
        let mut power = self.engine.power.get() as f32;
        power *= if now == 1 { 1.5 } else { 1.0 };
        let es = self.engine.speed.get();
        let mut force = (f64::from(power) * (f64::from(0.3f32) + es / 30000.0)) as f32;
        force -= force * (speed / 200.0);
        let towed = self.towing.borrow().upgrade();
        if let Some(towed) = towed.filter(|t| speed < 15.0 && t.is_burnt()) {
            force *= 1.2f32.min(towed.get_mass() / 500.0);
            force *= 2.0;
        }
        if es > 6000.0 {
            force *= (7000.0 - es as f32) / 1000.0;
        }
        if slow_driver {
            force *= 0.75;
            if speed > max_speed * 0.6 {
                force *= (max_speed * 0.75 + 20.0 - speed) / 20.0;
            }
        }
        if fast_driver {
            if speed > max_speed * 1.15 {
                force *= (max_speed * 1.15 + 20.0 - speed) / 20.0;
            }
        } else if speed > max_speed {
            force *= (max_speed + 20.0 - speed) / 20.0;
        }
        let c = &self.controller;
        c.braking_force.set(0.0);
        if c.was_using_parking_brakes.get() {
            c.was_using_parking_brakes.set(false);
            force *= 8.0;
        }
        c.engine_force.set(force);
        Ok(())
    }

    /// zombie.core.physics.CarController.control_Reverse
    fn control_reverse(&self, cx: &Cx, script: &VehicleScript, mut speed: f32) {
        let fps = f64::from(cx.multiplier() / 0.8);
        speed *= 1.5;
        let (fast_driver, slow_driver) = self.driver_traits();
        self.transmission_number.set(-1);
        let engine_speed_calc = 1000.0 * speed / 30.0;
        let es = self.engine.speed.get();
        self.add_engine_speed(-(0.5 * (es - f64::from(engine_speed_calc))).min(100.0) * fps);
        let es = self.engine.speed.get();
        let k = if fast_driver { 0.06 } else { 0.02 };
        self.add_engine_speed(-(k * (es - 7000.0)).min(f64::from(30.0 - speed)) * fps);
        let es = self.engine.speed.get();
        let power = -(self.engine.power.get() as f32);
        let mut force = (f64::from(power) * (0.75 + es / 24000.0)) as f32;
        if es > 6000.0 {
            force = (f64::from(force) * ((7000.0 - es) / 1000.0)) as f32;
        }
        if slow_driver {
            force *= 0.7;
            if speed < -5.0 {
                force *= (15.0 + speed) / 10.0;
            }
        }
        if speed < -script.max_speed_reverse {
            force = 0.0;
        }
        self.controller.engine_force.set(force);
        self.controller.braking_force.set(0.0);
    }

    /// zombie.core.physics.CarController.updateRammingSound
    fn update_ramming_sound(
        &self,
        cx: &mut Cx,
        script: &VehicleScript,
        speed: f32,
    ) -> Result<(), Fail> {
        let (force, idle) = (self.controller.engine_force.get(), script.engine_idle_speed);
        let rams = speed < 1.0 && force > idle * 2.0 || speed > -0.5 && force < idle * -2.0;
        let (ram, time) = (&self.sounds.ram, &self.sounds.ram_time);
        let now = cx.world().now_ms.get();
        let rams = self.is_engine_running() && rams;
        if rams && ram.get() == 0 {
            // without sound the handle stays 0, and the number is drawn again each time, as in the original
            ram.set(self.play_sound(cx, "VehicleSkid"));
            let r = cx.rand(|r| r.next(2000))?;
            time.set(now + 1000 + i64::from(r));
        }
        if ram.get() != 0 && (!rams || time.get() < now) {
            self.stop_sound(cx, ram.get());
            ram.set(0);
        }
        Ok(())
    }

    /// zombie.core.physics.CarController.updateBackSignal
    fn update_back_signal(&self) {
        let back = self.controller.is_gas_r.get();
        let has = self.script().is_some_and(|s| s.sound.back_signal_enable);
        if back && self.is_engine_running() && has {
            self.sound_back_move_on.set(true);
        }
        if !back {
            self.sound_back_move_on.set(false);
        }
    }

    /// zombie.core.physics.CarController.checkTire
    fn check_tire(&self) {
        let c = &self.controller;
        for (id, by) in [
            ("TireFrontLeft", 1.2f64),
            ("TireFrontRight", 1.2),
            ("TireRearLeft", 1.3),
            ("TireRearRight", 1.3),
        ] {
            if self
                .part(id)
                .is_none_or(|p| p.get_inventory_item().is_none())
            {
                let brake = f64::from(c.braking_force.get()) / by;
                c.braking_force.set(brake as f32);
                let engine = f64::from(c.engine_force.get()) / by;
                c.engine_force.set(engine as f32);
            }
        }
    }

    /// zombie.core.physics.CarController.park
    pub fn park(&self, cx: &Cx) {
        if self.script().is_some_and(|s| !s.wheels.is_empty()) {
            cx.world().call(BulletCall::Control {
                id: self.vehicle_id.get(),
                engine: 0.0,
                brake: self.braking_force.get(),
                steering: 0.0,
            });
        }
        let c = &self.controller;
        c.is_gas.set(false);
        c.was_gas.set(false);
        c.is_gas_r.set(false);
        c.was_gas_r.set(false);
        c.reset_controls();
        self.transmission_number.set(0);
        let towed = self.towing.borrow().upgrade();
        if let Some(towed) = towed {
            towed.park(cx);
        }
    }

    /// zombie.core.physics.CarController.shouldBeActive
    pub fn should_be_active(&self, cx: &Cx) -> bool {
        if self.is_waiting_to_reattach_towing_partner() {
            return false;
        }
        if self.physic_active_check.get() != -1
            || !self.is_at_rest(cx)
            || self.is_attaching_trailer()
            || self.is_player_driven_vehicle_nearby(cx)
        {
            return true;
        }
        match self.towed_by.borrow().upgrade() {
            None => {
                let running = self.is_engine_running();
                let force = if running {
                    self.controller.engine_force.get()
                } else {
                    0.0
                };
                force.abs() > 0.01
            }
            Some(by) if !by.physics.get() => false,
            Some(by) => by.is_attaching_trailer() || by.should_be_active(cx),
        }
    }

    /// zombie.core.physics.CarController.checkShouldBeActive
    pub fn check_should_be_active(&self, cx: &Cx) {
        let timer = &self.controller.at_rest_timer;
        if self.should_be_active(cx) {
            if !self.physics_enable.get() {
                self.set_physics_active(cx, true);
            }
            timer.set(1.0);
        } else if self.physics_enable.get() && self.is_at_rest(cx) {
            if timer.get() > 0.0 {
                timer.set(timer.get() - cx.time_delta());
            }
            if timer.get() <= 0.0 {
                self.set_physics_active(cx, false);
            }
        }
    }

    /// zombie.core.physics.CarController.isPlayerDrivenVehicleNearby
    fn is_player_driven_vehicle_nearby(&self, cx: &Cx) -> bool {
        let (x, y, _) = self.square_at();
        let (wx, wy) = (x.div_euclid(8), y.div_euclid(8));
        let all = cx.world().vehicles.borrow();
        all.iter().any(|v| {
            !std::ptr::eq(&**v, self)
                && v.get_driver().is_some()
                && v.chunk
                    .get()
                    .is_some_and(|(cx, cy)| (cx - wx).abs() <= 1 && (cy - wy).abs() <= 1)
                && self.distance_sq_to_poly(cx, v) < 9.0
        })
    }

    /// zombie.core.physics.CarController.updateTrailer
    pub fn update_trailer(&self, cx: &mut Cx) -> Result<(), Fail> {
        let Some(by) = self.towed_by.borrow().upgrade() else {
            return Ok(());
        };
        let c = &self.controller;
        c.speed.set(self.get_current_speed_km_hour());
        c.pedals(false, false, false);
        c.was_gas.set(false);
        c.was_gas_r.set(false);
        c.was_breaking.set(false);
        self.throttle.set(0.0);
        if by.get_driver().is_none() && self.get_driver().is_some() {
            let a = self.tow_attachment_self.borrow().clone();
            let b = by.tow_attachment_self.borrow().clone();
            return self.add_point_constraint(cx, &by, a.as_deref(), b.as_deref());
        }
        self.check_should_be_active(cx);
        let pulled = by.physics.get() && by.controller.engine_force.get() > 0.0;
        c.engine_force.set(if pulled { 1.0e-4 } else { 0.0 });
        c.braking_force.set(0.0);
        c.vehicle_steering.set(0.0);
        if !self.is_burnt() && self.part("Engine").is_some() {
            self.steer_in_direction_of_towing(cx, &by)?;
        }
        self.current_steering.set(c.vehicle_steering.get());
        if !self.script_name.borrow().contains("Trailer") {
            c.braking_force.set(10.0);
        }
        self.control_vehicle(cx, c.engine_force.get());
        Ok(())
    }

    /// zombie.core.physics.CarController.steerInDirectionOfTowing
    fn steer_in_direction_of_towing(&self, cx: &Cx, by: &VehicleObject) -> Result<(), Fail> {
        let own = self.tow_attachment_self.borrow().clone();
        let at = self.get_attachment_world_pos(cx, own.as_deref());
        let at: Vector3f = at.ok_or_else(crate::zombie::lua::exposed_methods::npe)?;
        let (bx, by_y, _) = by.xyz();
        let mut to = Vector2::new(bx - at.x, by_y - at.y);
        to.normalize();
        let f = self.get_forward_vector();
        let mut forward = Vector2::new(f.x, f.z);
        if self.is_being_towed_backwards() {
            forward = Vector2::new(-forward.x, -forward.y);
        }
        // Vector2.angleBetween
        let dot = (to.x * forward.x + to.y * forward.y) / (to.get_length() * forward.get_length());
        let mut angle =
            f64::from(dot.clamp(-1.0, 1.0)).acos() as f32 * (180.0 / std::f32::consts::PI);
        angle = pz_math::clamp(angle / 2.0, 0.0, 45.0) / 45.0;
        let (x, y, _) = self.xyz();
        if is_left(x, y, x + f.x, y + f.z, bx, by_y) > 0.0 {
            angle *= -1.0;
        }
        self.controller.vehicle_steering.set(angle);
        Ok(())
    }

    // ---- chunks ----

    /// zombie.vehicles.BaseVehicle.isNullChunk
    fn is_null_chunk(&self, cx: &Cx, wx: i32, wy: i32) -> bool {
        cx.ground().is_some_and(|g| g.is_valid_chunk(wx, wy))
            && !cx.world().chunks.borrow().contains(&(wx, wy))
    }
    /// zombie.vehicles.BaseVehicle.isInvalidChunkAhead
    pub fn is_invalid_chunk_ahead(&self, cx: &Cx) -> bool {
        let a = self.get_forward_vector();
        self.is_invalid_chunk_around(cx, [a.x < -0.5, a.x > 0.5, a.z < -0.5, a.z > 0.5])
    }
    /// zombie.vehicles.BaseVehicle.isInvalidChunkBehind
    pub fn is_invalid_chunk_behind(&self, cx: &Cx) -> bool {
        let a = self.get_forward_vector();
        self.is_invalid_chunk_around(cx, [a.x > 0.5, a.x < -0.5, a.z > 0.5, a.z < -0.5])
    }
    /// zombie.vehicles.BaseVehicle.isInvalidChunkAround()
    pub fn is_invalid_chunk_around_velocity(&self, cx: &Cx) -> bool {
        let v = self.jni_linear_velocity.get();
        let (ax, ay) = (v.x.abs(), v.z.abs());
        let moves = [
            v.x < 0.0 && ax > ay,
            v.x > 0.0 && ax > ay,
            v.z < 0.0 && ay > ax,
            v.z > 0.0 && ay > ax,
        ];
        self.is_invalid_chunk_around(cx, moves)
    }
    /// zombie.vehicles.BaseVehicle.isInvalidChunkAround(moveW, moveE, moveN, moveS)
    fn is_invalid_chunk_around(&self, cx: &Cx, moves: [bool; 4]) -> bool {
        let Some((wx, wy)) = self.chunk.get() else {
            return true;
        };
        let width = cx.world().chunk_grid_width.get();
        let far = if width > 7 {
            2
        } else if width > 4 {
            1
        } else {
            return false;
        };
        let sides = [(-1, 0), (1, 0), (0, -1), (0, 1)];
        moves.iter().zip(sides).any(|(m, (dx, dy))| {
            *m && (1..=far).any(|n| self.is_null_chunk(cx, wx + dx * n, wy + dy * n))
        })
    }
}
