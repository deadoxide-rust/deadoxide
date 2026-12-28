//! zombie.vehicles.VehicleEngine, zombie.vehicles.VehicleAlarm and BaseVehicle's answers to their changes.
use std::cell::Cell;

use super::vehicle::VehicleObject;
use super::Cx;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::core::math::pz_math;
use crate::zombie::lua::exposed_methods::npe;
use crate::zombie::lua::exposed_player::IsoPlayerObject;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::item_uses::{current_uses_float, set_used_delta};
use crate::zombie::vehicles::vehicle_part as saved;

/// zombie.vehicles.BaseVehicle.engineStateTypes
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EngineState {
    #[default]
    Idle,
    Starting,
    RetryingStarting,
    StartingSuccess,
    StartingFailed,
    Running,
    Stalling,
    ShuttingDown,
}

/// zombie.vehicles.VehicleEngineStateChangeReason
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    TurnedOff,
    NoPower,
    OutOfFuel,
    EngineNotWorking,
    EngineConditionLow,
    EngineQualityLow,
    ScriptReloaded,
}

/// zombie.vehicles.VehicleEngine
#[derive(Default)]
pub struct VehicleEngine {
    pub state: Cell<EngineState>,
    pub speed: Cell<f64>,
    pub quality: Cell<i32>,
    pub loudness: Cell<i32>,
    pub power: Cell<i32>,
    check_time: Cell<i64>,
    update_state_time: Cell<i64>,
    pub reason: Cell<Option<Reason>>,
}

impl VehicleEngine {
    /// zombie.vehicles.VehicleEngine.setFeatures
    pub fn set_features(&self, quality: i32, loudness: i32, power: i32) {
        self.quality.set(pz_math::clamp_i32(quality, 0, 100));
        self.loudness.set((loudness as f32 * 0.37037036) as i32);
        self.power.set(power);
    }
    /// zombie.vehicles.VehicleEngine.load
    pub fn load(&self, running: bool, loudness: i32, quality: i32, power: i32) {
        if running {
            self.state.set(EngineState::Running);
        }
        self.loudness.set(loudness);
        self.quality.set(quality);
        self.power.set(power);
    }
    pub fn saved(&self) -> saved::VehicleEngine {
        saved::VehicleEngine {
            running: self.state.get() == EngineState::Running,
            quality: self.quality.get(),
            loudness: self.loudness.get(),
            power: self.power.get(),
        }
    }
    pub fn is_starting(&self) -> bool {
        use EngineState::{Starting, StartingFailed, StartingSuccess};
        matches!(
            self.state.get(),
            Starting | StartingFailed | StartingSuccess
        )
    }
    pub fn is_started(&self) -> bool {
        self.is_starting() || self.state.get() == EngineState::RetryingStarting
    }
}

/// zombie.core.random.Rand.AdjustForFramerate
pub fn adjust_for_framerate(cx: &Cx, chance: i32) -> i32 {
    (chance as f32 * (cx.lock_fps() as f32 / 30.0)) as i32
}

impl VehicleObject {
    pub fn is_engine_running(&self) -> bool {
        self.engine_part().is_some() && self.engine.state.get() == EngineState::Running
    }

    fn set_state(&self, cx: &Cx, state: EngineState) {
        self.engine.state.set(state);
        let now = cx.world().now_ms.get();
        self.engine.update_state_time.set(now);
    }
    pub fn engine_do_idle(&self, cx: &Cx) {
        self.set_state(cx, EngineState::Idle);
    }
    pub fn engine_do(
        &self,
        cx: &mut Cx,
        state: EngineState,
        reason: Option<Reason>,
    ) -> Result<(), Fail> {
        self.set_state(cx, state);
        if reason.is_some() {
            self.engine.reason.set(reason);
        }
        self.on_engine_state_changed(cx, state, reason)
    }
    pub fn engine_do_running(&self, cx: &mut Cx) -> Result<(), Fail> {
        self.engine_do(cx, EngineState::Running, None)
    }
    pub fn engine_do_starting(&self, cx: &mut Cx) -> Result<(), Fail> {
        self.engine_do(cx, EngineState::Starting, None)
    }
    pub fn engine_do_starting_failed(&self, cx: &mut Cx, reason: Reason) -> Result<(), Fail> {
        self.engine_do(cx, EngineState::StartingFailed, Some(reason))
    }
    pub fn engine_do_shutting_down(&self, cx: &mut Cx, reason: Reason) -> Result<(), Fail> {
        self.engine_do(cx, EngineState::ShuttingDown, Some(reason))
    }
    /// zombie.vehicles.VehicleEngine.shutOff
    pub fn shut_off(&self, cx: &mut Cx, reason: Reason) -> Result<(), Fail> {
        if self.has_enough_gas_to_run() {
            self.engine_do_shutting_down(cx, reason)
        } else {
            self.engine_do(cx, EngineState::Stalling, None)
        }
    }

    /// zombie.vehicles.VehiclePartOwner.hasEnoughGasToRun
    pub fn has_enough_gas_to_run(&self) -> bool {
        let tank = self.part("GasTank");
        tank.is_some_and(|t| {
            let gas = f64::from(t.get_container_content_amount());
            crate::se::krka::kahlua::stdlib::string_lib::round_to_precision(gas, 3) > 0.0
        })
    }
    /// zombie.vehicles.VehiclePartOwner.windowsOpen
    pub fn windows_open(&self) -> i32 {
        let mut result = 0;
        for part in &self.parts.borrow().parts {
            if part.window.borrow().as_ref().is_some_and(|w| w.open.get()) {
                result += 1;
            }
        }
        result
    }
    /// zombie.vehicleSound.VehicleSoundOwner.sirenShutoffTimeExpired
    pub fn siren_shutoff_time_expired(&self, cx: &mut Cx) -> Result<bool, Fail> {
        let hours = cx.sandbox_double("SirenShutoffHours")?;
        if hours <= 0.0 {
            return Ok(false);
        }
        let age = cx.world_age_hours();
        self.siren_start_time
            .set(self.siren_start_time.get().min(age));
        Ok(self.siren_start_time.get() + hours < age)
    }
    pub fn get_remaining_fuel_percentage(&self) -> Result<f32, Fail> {
        let Some(tank) = self.part("GasTank") else {
            return Ok(0.0);
        };
        Ok(tank.get_container_content_amount() / tank.get_container_capacity()? as f32 * 100.0)
    }

    /// zombie.vehicles.VehicleEngine.update
    pub fn update_engine(&self, cx: &mut Cx) -> Result<(), Fail> {
        use EngineState as S;
        let now = cx.world().now_ms.get();
        let e = &self.engine;
        if now - e.check_time.get() > 1000 {
            e.check_time.set(now);
            if e.state.get() == S::Running && !self.is_engine_working(cx)? {
                let reason = if self.has_enough_gas_to_run() {
                    Reason::EngineNotWorking
                } else {
                    Reason::OutOfFuel
                };
                self.shut_off(cx, reason)?;
            }
        }
        if e.state.get() == S::Starting {
            self.update_starting(cx)?;
        }
        let late = |ms| now - e.update_state_time.get() > ms;
        if e.state.get() == S::RetryingStarting && late(2000) {
            self.engine_do_starting(cx)?;
        }
        if e.state.get() == S::StartingSuccess && late(1500) {
            self.engine_do_running(cx)?;
        }
        if e.state.get() == S::StartingFailed && late(1500) {
            self.engine_do_idle(cx);
        }
        if e.state.get() == S::Stalling && late(3000) {
            self.engine_do_idle(cx);
        }
        if e.state.get() == S::ShuttingDown && late(2000) {
            self.engine_do_idle(cx);
        }
        if e.state.get() != S::Idle {
            self.update_engine_world_sounds(cx)?;
        }
        // shouldAutoStall
        let condition = self.engine_part().map_or(0, |p| p.condition.get());
        let chance = adjust_for_framerate(cx, condition * 12);
        if e.state.get() == S::Running && condition < 50 && cx.rand(|r| r.next(chance))? == 0 {
            self.shut_off(cx, Reason::EngineConditionLow)?;
        }
        Ok(())
    }

    /// zombie.vehicles.VehicleEngine.updateWorldSounds
    fn update_engine_world_sounds(&self, cx: &mut Cx) -> Result<(), Fail> {
        let speed = self.engine.speed.get();
        let mut loudness = (f64::from(self.engine.loudness.get()) * speed / 2500.0) as i32;
        loudness = loudness.wrapping_mul((1.0 + speed.min(2000.0) / 4000.0) as i32);
        let inv = {
            let m = cx.multiplier();
            f64::from(1.0 / m)
        };
        let (x, y, z) = self.square_at();
        let base = 120.0f64;
        for (less, divisor) in [(0.0, 1), (85.0, 2), (110.0, 4)] {
            if cx.rand(|r| r.next(((base - less) * inv) as i32))? == 0 {
                let radius = (loudness / divisor).max(8);
                cx.world()
                    .add_world_sound([x, y, z], radius, (loudness / 3).max(6));
            }
        }
        let w = cx.world();
        w.add_world_sound([x, y, z], (loudness / 6).max(8), (loudness / 3).max(6));
        // emitAnimalFleeingWorldSound: only animals hear it (flag 1), NOT PORTED
        Ok(())
    }

    /// zombie.vehicles.VehicleEngine.updateStarting
    fn update_starting(&self, cx: &mut Cx) -> Result<(), Fail> {
        if self.get_battery_charge(cx)? < 0.1 {
            return self.engine_do_starting_failed(cx, Reason::NoPower);
        }
        if !self.has_enough_gas_to_run() {
            return self.engine_do_starting_failed(cx, Reason::EngineNotWorking);
        }
        if self.should_fail_to_start_due_to_cold(cx)? {
            return self.engine_do_starting_failed(cx, Reason::EngineQualityLow);
        }
        let quality = self.engine.quality.get();
        if cx.rand(|r| r.next(quality))? != 0 {
            self.engine_do(cx, EngineState::StartingSuccess, None)
        } else {
            self.engine_do(cx, EngineState::RetryingStarting, None)
        }
    }
    /// zombie.vehicles.BaseVehicle.resumeRunningAfterLoad
    pub fn resume_running_after_load(&self, cx: &mut Cx) -> Result<(), Fail> {
        if self.is_engine_working(cx)? {
            self.engine_do(cx, EngineState::StartingSuccess, None)?;
        }
        Ok(())
    }
    /// zombie.vehicles.VehicleEngine.shouldFailToStartDueToCold
    fn should_fail_to_start_due_to_cold(&self, cx: &mut Cx) -> Result<bool, Fail> {
        let quality = self.engine.quality.get();
        if cx.sandbox_bool("VehicleEasyUse")? || quality >= 100 {
            return Ok(false);
        }
        let temp = cx.air_temperature(self.square_at())?;
        let mut weather = 0;
        if quality < 65 && temp <= 2.0 {
            weather = ((2.0 - temp) * 2.0).min(30.0) as i32;
        }
        Ok(cx.rand(|r| r.next(quality + 50 - weather))? <= 30)
    }

    /// zombie.vehicles.BaseVehicle.onEngineStateChanged (not on a server)
    fn on_engine_state_changed(
        &self,
        cx: &mut Cx,
        state: EngineState,
        reason: Option<Reason>,
    ) -> Result<(), Fail> {
        let failure = || "VehicleEngineFailureDamage".to_string();
        let no_gas = || "VehicleRunningOutOfGas".to_string();
        match state {
            EngineState::Idle => {}
            EngineState::Starting => {
                self.set_keys_in_ignition(cx, true)?;
                self.previously_moved.set(true);
            }
            EngineState::RetryingStarting => {
                let name = self.ignition_fail_sound();
                self.stop_sound_by_name(cx, &name);
                self.play_sound(cx, &name);
                self.check_music_zombies_targeting(cx, "VehicleFailsToStartWithZombiesTargeting");
            }
            EngineState::StartingSuccess => {
                self.stop_sound_by_name(cx, &self.ignition_fail_sound());
                let start = self.engine_start_sound();
                if !self.is_combined_with_engine_sound(&start) {
                    self.play_sound(cx, &start);
                }
                self.set_keys_in_ignition(cx, true)?;
                self.check_music_zombies_targeting(cx, "VehicleStartsWithZombiesTargeting");
            }
            EngineState::StartingFailed => {
                let name = match reason {
                    Some(Reason::EngineConditionLow | Reason::EngineQualityLow) => failure(),
                    Some(Reason::NoPower) => self.ignition_fail_no_power_sound(),
                    Some(Reason::OutOfFuel) => no_gas(),
                    _ => self.ignition_fail_sound(),
                };
                self.stop_sound_by_name(cx, &name);
                self.play_sound(cx, &name);
                self.check_music_zombies_targeting(cx, "VehicleFailsToStartWithZombiesTargeting");
            }
            EngineState::Running => self.need_parts_update.set(true),
            EngineState::Stalling => {
                self.play_sound(cx, &no_gas());
                if !cx.leave_key_in_ignition() {
                    self.set_keys_in_ignition(cx, false)?;
                }
            }
            EngineState::ShuttingDown => {
                let name = match reason {
                    Some(Reason::EngineConditionLow | Reason::EngineNotWorking) => failure(),
                    Some(Reason::OutOfFuel) => no_gas(),
                    _ => self.engine_turn_off_sound(),
                };
                if !self.is_combined_with_engine_sound(&name) {
                    self.play_sound(cx, &name);
                }
                if !cx.leave_key_in_ignition() {
                    self.set_keys_in_ignition(cx, false)?;
                }
                if let Some(heater) = self.part("Heater") {
                    let t = heater.get_mod_data();
                    KahluaTableImpl::rawset(&t, Object::str("active"), Object::Boolean(false));
                }
            }
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.tryStartEngine
    pub fn try_start_engine(&self, cx: &mut Cx, have_key: bool) -> Result<(), Fail> {
        let Some(driver) = self.get_driver() else {
            // `getDriver() instanceof IsoPlayer` fails: the original goes on without a driver
            return self.try_start_engine_with(cx, have_key);
        };
        if cx.is_block_movement(&driver)? {
            return Ok(());
        }
        self.try_start_engine_with(cx, have_key)
    }
    fn try_start_engine_with(&self, cx: &mut Cx, have_key: bool) -> Result<(), Fail> {
        let Some(part) = self.part("Engine") else {
            return Ok(());
        };
        let allowed = cx.sandbox_bool("VehicleEasyUse")?
            || self.is_keys_in_ignition()
            || have_key
            || self.hotwired.get();
        if part.condition.get() > 0 && self.engine.quality.get() > 0 {
            if self.engine.state.get() != EngineState::Idle {
                return Ok(());
            }
            let Some(item) = self.battery().ok_or_else(npe)?.get_inventory_item() else {
                return Ok(());
            };
            let charge = current_uses_float(cx.s, &item)?;
            set_used_delta(cx.s, &item, pz_math::clamp(charge - 0.025, 0.0, 1.0))?;
            if charge <= 0.1 {
                return self.engine_do_starting_failed(cx, Reason::NoPower);
            }
            if allowed {
                return self.engine_do_starting(cx);
            }
            // the driver says " [img=media/ui/CarKey_none.png]" (SayDebug: only in debug)
            return Ok(());
        }
        if allowed {
            let reason = if part.condition.get() <= 0 {
                Reason::EngineConditionLow
            } else {
                Reason::EngineQualityLow
            };
            return self.engine_do_starting_failed(cx, reason);
        }
        Ok(())
    }

    // ---- alarm, horn, lights ----

    pub fn has_alarm(&self) -> bool {
        self.script().is_some_and(|s| s.sound.alarm_enable)
    }
    pub fn is_alarm_active(&self, _cx: &Cx) -> Result<bool, Fail> {
        Ok(self.alarm_start_time.get() > 0.0)
    }
    /// zombie.vehicles.VehicleAlarm.isChosenSoundLooping
    fn is_chosen_sound_looping(&self, cx: &mut Cx) -> Result<bool, Fail> {
        let Some(script) = self.script() else {
            return Ok(false);
        };
        self.choose_alarm_sound(cx)?;
        let chosen = self.alarm_sound.borrow();
        Ok(chosen
            .as_ref()
            .is_some_and(|c| script.sound.alarm_loop.contains(c)))
    }
    /// zombie.vehicles.BaseVehicle.triggerAlarm, VehicleAlarm.trigger
    pub fn trigger_alarm(&self, cx: &mut Cx) -> Result<(), Fail> {
        let go = self.alarmed.get() && !self.previously_entered.get();
        self.alarmed.set(false);
        if go {
            self.alarm_start_time.set(cx.world_age_hours());
            self.alarm_accumulator.set(0.0);
            if self.is_chosen_sound_looping(cx)? {
                self.on_alarm_start(cx);
            }
        }
        Ok(())
    }
    /// zombie.vehicles.VehicleAlarm.onAlarmStart
    pub fn on_alarm_start(&self, cx: &Cx) {
        self.alarm_sound_on.set(true);
        // BaseVehicle.onVehicleAlarmEvent(ACTIVATED)
        if self.script().is_some_and(|s| s.sound.alarm_enable) && self.get_driver().is_some() {
            cx.world().music.borrow_mut().push("VehicleHorn");
        }
        if self.has_alarm() {
            let (x, y, z) = self.square_at();
            cx.world().add_world_sound([x, y, z], 150, 150);
        }
    }
    pub fn on_alarm_stop(&self) {
        self.alarm_sound_on.set(false);
    }
    /// zombie.vehicles.BaseVehicle.updateWorldSounds: the siren, for the zombies (each second, `worldSoundUpdateLimit`)
    pub fn update_world_sounds(&self, cx: &mut Cx) -> Result<(), Fail> {
        let now = cx.world().now_ms.get();
        if now < self.world_sound_at.get() + 1000 {
            return Ok(());
        }
        self.world_sound_at.set(now);
        let sounds = self.lightbar_siren_mode.get() > 0 && self.get_battery_charge(cx)? > 0.0;
        if sounds && cx.sandbox_bool("SirenEffectsZombies")? {
            let (x, y, z) = self.square_at();
            cx.world().add_world_sound([x, y, z], 100, 60);
        }
        Ok(())
    }
    /// zombie.vehicles.VehicleAlarm.update
    pub fn update_alarm(&self, cx: &mut Cx) -> Result<(), Fail> {
        if self.alarm_start_time.get() <= 0.0 {
            return Ok(());
        }
        if self.get_battery_charge(cx)? <= 0.0 {
            if self.alarm_sound_on.get() {
                self.on_alarm_stop();
            }
            self.alarm_start_time.set(0.0);
            return Ok(());
        }
        let age = cx.world_age_hours();
        // GameTime.minHours: the earlier of the two
        let start = self.alarm_start_time.get().min(age);
        self.alarm_start_time.set(start);
        let mut minutes = 0.0f64;
        crate::zombie::lua::exposed_game_time::with_game_time(cx.s, |g| {
            minutes = f64::from(g.get_delta_minutes_per_day())
        });
        if age >= start + 0.66 * minutes {
            self.on_alarm_stop();
            self.set_alarm_lights(cx, false);
            self.alarm_start_time.set(0.0);
            return Ok(());
        }
        self.check_music_alarm_nearby(cx);
        let looping = self.is_chosen_sound_looping(cx)?;
        if looping && !self.alarm_sound_on.get() {
            self.on_alarm_start(cx);
        }
        let acc = self.alarm_accumulator.get() + cx.multiplier() / 1.6;
        self.alarm_accumulator.set(acc);
        let t = acc as i32 / 24;
        if !self.alarm_lights_on.get() && t % 2 == 0 {
            if !looping {
                self.on_alarm_start(cx);
            }
            self.set_alarm_lights(cx, true);
        }
        if self.alarm_lights_on.get() && t % 2 == 1 {
            if !looping {
                self.on_alarm_stop();
            }
            self.set_alarm_lights(cx, false);
        }
        let now = cx.world().now_ms.get();
        if self.alarm_sound_on.get()
            && self.is_chosen_sound_looping(cx)?
            && now - self.alarm_world_sound_at.get() > 1000
        {
            self.alarm_world_sound_at.set(now);
            let (x, y, z) = self.square_at();
            cx.world().add_world_sound([x, y, z], 150, 150);
        }
        Ok(())
    }
    /// zombie.vehicles.BaseVehicle.checkMusicIntensityEvent_AlarmNearby: every update while the alarm is active
    fn check_music_alarm_nearby(&self, cx: &Cx) {
        let (x, y, _) = self.xyz();
        let near = crate::zombie::lua::object_picker::with_player(cx.s, |p| {
            if crate::zombie::lua::exposed_player::has_trait(p, &["deaf"])
                || crate::zombie::lua::ingame_time::is_dead(p)
            {
                return false;
            }
            let Ok(player) = p.player.try_borrow() else {
                return false;
            };
            let at = &player.character.moving;
            let (dx, dy) = (at.x - x, at.y - y);
            dx * dx + dy * dy <= 2500.0
        });
        if matches!(near, Ok(true)) {
            cx.world().music.borrow_mut().push("AlarmNearby");
        }
    }
    /// zombie.vehicles.BaseVehicle.checkVehicleFailsToStartWithZombiesTargeting and
    /// checkVehicleStartsWithZombiesTargeting
    fn check_music_zombies_targeting(&self, cx: &Cx, event: &'static str) {
        for seat in 0..self.get_max_passengers() {
            let Some(chr) = self.get_character(seat) else {
                continue;
            };
            let Some(p) = chr.as_any().downcast_ref::<IsoPlayerObject>() else {
                continue;
            };
            let Ok(player) = p.player.try_borrow() else {
                continue;
            };
            let stats = &player.character.stats;
            if stats.music_zombies_targeting_nearby_moving
                + stats.music_zombies_targeting_nearby_not_moving
                > 0
            {
                cx.world().music.borrow_mut().push(event);
            }
        }
    }
    fn set_alarm_lights(&self, cx: &Cx, on: bool) {
        self.alarm_lights_on.set(on);
        self.set_headlights_on(cx, on, true);
    }
    /// zombie.vehicles.BaseVehicle.setHeadlightsOn
    pub fn set_headlights_on(&self, cx: &Cx, on: bool, sound: bool) {
        if self.headlights_on.get() != on {
            self.headlights_on.set(on);
            if !sound {
                return;
            }
            self.play_sound(
                cx,
                if on {
                    "VehicleHeadlightsOn"
                } else {
                    "VehicleHeadlightsOff"
                },
            );
        }
    }
    /// zombie.vehicles.BaseVehicle.getHeadlightCanEmmitLight
    pub fn get_headlight_can_emit_light(&self, cx: &mut Cx) -> Result<bool, Fail> {
        if self.get_battery_charge(cx)? <= 0.0 {
            return Ok(false);
        }
        let has = |id| {
            self.part(id)
                .is_some_and(|p| p.get_inventory_item().is_some())
        };
        Ok(has("HeadlightLeft") || has("HeadlightRight"))
    }
    /// zombie.vehicles.BaseVehicle.onHornStart
    pub fn on_horn_start(&self, cx: &Cx) {
        self.sound_horn_on.set(true);
        if self.script().is_some_and(|s| s.sound.horn_enable) {
            let (x, y, z) = self.square_at();
            cx.world().add_world_sound([x, y, z], 150, 150);
            if self.get_driver().is_some() {
                cx.world().music.borrow_mut().push("VehicleHorn");
            }
        }
    }
    pub fn set_lightbar_siren_mode(&self, mode: i32) {
        self.lightbar_siren_mode.set(mode);
    }
    pub fn set_engine_feature(&self, quality: i32, loudness: i32, power: i32) {
        self.engine.set_features(quality, loudness, power);
    }
    /// zombie.vehicles.VehicleWindow.damage's last lines: the broken window heard and seen
    pub fn window_smashed(&self, cx: &mut Cx) -> Result<(), Fail> {
        self.play_sound(cx, "VehicleWindowSmash");
        // IsoGridSquare.addBrokenGlass: NOT PORTED for a vehicle
        let (x, y, z) = self.square_at();
        cx.world().add_world_sound([x, y, z], 10, 20);
        Ok(())
    }
}
