//! The sounds of a vehicle: BaseVehicle's own emitter, zombie.vehicleSound.VehicleSounds (alarm, reversing beep, door
//! alarm, engine, horn, siren), zombie.vehicles.VehicleHitCharacterSounds and VehicleRunOverBodySounds. A session
//! without sound has no emitter: what is asked of it does nothing, as with the original's DummySoundEmitter.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::engine::EngineState;
use super::vehicle::VehicleObject;
use super::Cx;
use crate::fmod::fmod::fmod_sound_emitter::{
    AudioPlayer, FmodSoundEmitter, ParameterId, ParameterListId, SoundCore,
};
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::audio::audio_system::EmitterId;
use crate::zombie::core::math::pz_math;
use crate::zombie::lua::exposed_game_time::with_climate;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::item_place::not_ported;
use crate::zombie::lua::sound_host::AudioHost;
use crate::zombie::world_sound_manager::distance_to_squared_3d;

/// The FMOD parameters in the order BaseVehicle adds them.
const OWN: [&str; 10] = [
    "VehicleBrake",
    "VehicleEngineCondition",
    "VehicleGear",
    "VehicleLoad",
    "VehicleRPM",
    "VehicleRoadMaterial",
    "VehicleSkid",
    "VehicleSpeed",
    "VehicleSteer",
    "VehicleTireMissing",
];
/// The order of VehicleSounds.getFMODParameters
const LOOPS: [&str; 10] = [
    "VehicleBrake",
    "VehicleEngineCondition",
    "VehicleGear",
    "VehicleLoad",
    "VehicleRoadMaterial",
    "VehicleRPM",
    "VehicleSkid",
    "VehicleSpeed",
    "VehicleSteer",
    "VehicleTireMissing",
];

/// An emitter with the parameters of its `parameterUpdater`.
#[derive(Clone, Copy, Debug)]
struct Voice {
    emitter: EmitterId,
    list: ParameterListId,
    parameters: [ParameterId; 10],
}

/// VehicleHitCharacterSounds.Slot and VehicleRunOverBodySounds.Slot
#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    character: Option<usize>,
    emitter: Option<EmitterId>,
    time: i64,
}

/// The sound fields of BaseVehicle.
#[derive(Debug)]
pub struct Sounds {
    /// `emitter`
    own: Cell<Option<Voice>>,
    /// `vehicleSounds.emitter`
    loops: Cell<Option<Voice>>,
    /// The `instance` of AlarmSound, BackupBeeperSound, DoorAlarmSound, EngineSound, HornSound, SirenSound
    instances: Cell<[i64; 6]>,
    hand_brake: Cell<i64>,
    hand_brake_active: Cell<bool>,
    /// `soundScrapePastPlant`, -1 for none
    scrape: Cell<i64>,
    pub hitting_plant: Cell<bool>,
    pub ram: Cell<i64>,
    pub ram_time: Cell<i64>,
    hit: RefCell<[Slot; 5]>,
    run_over: RefCell<[Slot; 4]>,
}

impl Default for Sounds {
    fn default() -> Self {
        Sounds {
            own: Cell::default(),
            loops: Cell::default(),
            instances: Cell::default(),
            hand_brake: Cell::default(),
            hand_brake_active: Cell::default(),
            scrape: Cell::new(-1),
            hitting_plant: Cell::default(),
            ram: Cell::default(),
            ram_time: Cell::default(),
            hit: RefCell::default(),
            run_over: RefCell::default(),
        }
    }
}

fn host(cx: &Cx) -> Option<Rc<AudioHost>> {
    cx.s.state.audio.borrow().clone()
}

/// zombie.audio.FMODParameterUtils.getClosestListener with one player
fn closest_listener(cx: &Cx) -> Option<AudioPlayer> {
    let h = host(cx)?;
    let player = h.system.borrow().core.players[0];
    player.filter(|p| p.has_square && !p.deaf)
}

/// SoundManager.PlayWorldSound, or a free emitter's `playSound` at a place with the parameter "VehicleSpeed"
pub fn play_world_sound(cx: &Cx, name: &str, [x, y, z]: [f32; 3], speed: Option<f32>) {
    let Some(h) = host(cx) else {
        return;
    };
    let mut a = h.system.borrow_mut();
    let id = a.get_free_emitter_at(x, y, z);
    let (e, core) = a.emitter(id);
    let sound = e.play_sound(core, name);
    if let Some(speed) = speed {
        e.set_parameter_value_by_name(core, sound, "VehicleSpeed", speed);
    }
}

impl VehicleObject {
    fn voice(&self, cx: &Cx, cell: &Cell<Option<Voice>>, names: [&str; 10]) -> Option<Voice> {
        if let Some(v) = cell.get() {
            return Some(v);
        }
        let h = host(cx)?;
        let mut a = h.system.borrow_mut();
        // shortcut: the parameters of a removed vehicle stay in the list, some hundred bytes each; reuse them if a
        // long game shows it
        let list = a.core.new_parameter_list();
        let parameters = names.map(|name| {
            let p = a.core.new_local_parameter(name);
            a.core.list_add(list, p);
            p
        });
        let emitter = a.new_emitter();
        a.emitter(emitter).0.parameter_updater = Some(list);
        let v = Voice {
            emitter,
            list,
            parameters,
        };
        cell.set(Some(v));
        Some(v)
    }
    fn on<R>(
        &self,
        cx: &Cx,
        voice: Option<Voice>,
        f: impl FnOnce(&mut FmodSoundEmitter, &mut SoundCore) -> R,
    ) -> Option<R> {
        let (h, v) = (host(cx)?, voice?);
        let mut a = h.system.borrow_mut();
        let (e, core) = a.emitter(v.emitter);
        Some(f(e, core))
    }
    /// zombie.vehicles.BaseVehicle.getEmitter
    fn emitter(&self, cx: &Cx) -> Option<Voice> {
        self.voice(cx, &self.sounds.own, OWN)
    }
    /// The same for Lua: None without sound
    pub fn get_emitter(&self, cx: &Cx) -> Option<Object> {
        let (h, v) = (host(cx)?, self.emitter(cx)?);
        Some(h.emitter_object(v.emitter))
    }
    /// zombie.vehicles.BaseVehicle.playSoundImpl, and `getEmitter().playSound`: 0 when nothing plays
    pub fn play_sound(&self, cx: &Cx, name: &str) -> i64 {
        let v = self.emitter(cx);
        self.on(cx, v, |e, core| e.play_sound(core, name))
            .unwrap_or(0)
    }
    /// zombie.vehicles.BaseVehicle.stopSound
    pub fn stop_sound(&self, cx: &Cx, sound: i64) {
        let v = self.emitter(cx);
        self.on(cx, v, |e, core| e.stop_sound(core, sound));
    }
    pub fn stop_sound_by_name(&self, cx: &Cx, name: &str) {
        let v = self.emitter(cx);
        self.on(cx, v, |e, core| e.stop_sound_by_name(core, name));
    }

    // ---- zombie.vehicleSound.VehicleSounds: the names ----

    fn sound_name(
        &self,
        of: fn(&crate::zombie::scripting::objects::vehicle_script::Sounds) -> &Option<String>,
        default: &str,
    ) -> String {
        let script = self.script();
        let name = script.as_ref().and_then(|s| of(&s.sound).clone());
        name.unwrap_or_else(|| default.into())
    }
    fn engine_sound(&self) -> String {
        self.sound_name(|s| &s.engine, "VehicleEngineDefault")
    }
    pub fn engine_start_sound(&self) -> String {
        self.sound_name(|s| &s.engine_start, "VehicleStarted")
    }
    pub fn engine_turn_off_sound(&self) -> String {
        self.sound_name(|s| &s.engine_turn_off, "VehicleTurnedOff")
    }
    fn hand_brake_sound(&self) -> String {
        self.sound_name(|s| &s.hand_brake, "VehicleHandBrake")
    }
    pub fn ignition_fail_sound(&self) -> String {
        self.sound_name(|s| &s.ignition_fail, "VehicleFailingToStart")
    }
    pub fn ignition_fail_no_power_sound(&self) -> String {
        self.sound_name(|s| &s.ignition_fail_no_power, "VehicleIgnitionFailDefault")
    }
    /// zombie.vehicleSound.VehicleSounds.isCombinedWithEngineSound
    pub fn is_combined_with_engine_sound(&self, sound: &str) -> bool {
        !sound.trim().is_empty() && sound == self.engine_sound()
    }

    // ---- what a listener hears of it ----

    /// zombie.audio.FMODParameterUtils.getClosestListenerDistanceSquared
    fn closest_listener_distance_sq(&self, cx: &Cx) -> f32 {
        let (x, y, z) = self.xyz();
        closest_listener(cx).map_or(f32::MAX, |p| {
            distance_to_squared_3d(p.x, p.y, p.z * 3.0, x, y, z * 3.0)
        })
    }
    /// zombie.vehicles.BaseVehicle.isListenerInRange
    fn is_listener_in_range(&self, cx: &Cx, range: f32) -> bool {
        self.closest_listener_distance_sq(cx) < range * range
    }
    /// zombie.vehicles.BaseVehicle.isAnyListenerInside: the one character there is, the local player
    fn is_any_listener_inside(&self, cx: &Cx) -> bool {
        let deaf = host(cx).and_then(|h| h.system.borrow().core.players[0]);
        self.is_player_inside() && !deaf.is_some_and(|p| p.deaf)
    }
    /// zombie.vehicles.BaseVehicle.isEngineSounding
    fn is_engine_sounding(&self, cx: &Cx) -> bool {
        if !self.is_listener_in_range(cx, 200.0) {
            return false;
        }
        let state = self.engine.state.get();
        state == EngineState::StartingSuccess
            && self.is_combined_with_engine_sound(&self.engine_start_sound())
            || state == EngineState::Running
    }
    /// zombie.vehicles.BaseVehicle.isDoorAlarmSounding
    fn is_door_alarm_sounding(&self, cx: &Cx) -> bool {
        self.is_listener_in_range(cx, 50.0)
            && self.is_engine_running()
            && (0..self.get_max_passengers()).any(|seat| {
                self.get_passenger_door(seat).is_some_and(|p| {
                    // isInventoryItemUninstalled: it takes an item and has none
                    !p.is_inventory_item_uninstalled()
                        && p.door.borrow().as_ref().is_some_and(|d| d.open.get())
                })
            })
    }
    /// zombie.vehicles.BaseVehicle.isSirenActive, and LightbarSirenMode.getSoundName
    fn siren(&self, cx: &mut Cx) -> Result<Option<String>, Fail> {
        let mode = self.lightbar_siren_mode.get();
        if !self.is_listener_in_range(cx, 500.0) || mode <= 0 || self.get_battery_charge(cx)? <= 0.0
        {
            return Ok(None);
        }
        let bar = self.need_script()?.lightbar.clone();
        Ok(Some(match mode {
            1 => bar.sound_siren0,
            2 => bar.sound_siren1,
            3 => bar.sound_siren2,
            _ => String::new(),
        }))
    }

    /// The parameters' calculateCurrentValue: zombie.audio.parameters.ParameterVehicle* for the vehicle's own emitter
    /// (`own`), zombie.vehicleSound.parameters.ParameterVehicle* for the loops. `now`: getCurrentValue.
    fn parameter(&self, cx: &Cx, name: &str, own: bool, now: f32) -> f32 {
        let script = self.script();
        let wheels = script.as_ref().map_or(0, |s| s.wheels.len());
        let infos = self.wheel_info.get();
        let infos = &infos[..wheels.min(infos.len())];
        let one = |b: bool| if b { 1.0 } else { 0.0 };
        match name {
            "VehicleBrake" => one(self.physics.get() && self.controller.is_break.get()),
            "VehicleEngineCondition" => {
                let part = self.parts.borrow().engine.clone();
                let without = if own { 100 } else { 0 };
                part.map_or(without, |p| p.condition.get()).clamp(0, 100) as f32
            }
            "VehicleGear" => (self.transmission_number.get() + 1) as f32,
            "VehicleLoad" => {
                let c = &self.controller;
                one(self.physics.get() && (c.is_gas.get() || c.is_gas_r.get()))
            }
            "VehicleRPM" => {
                let rpm1 = pz_math::clamp(self.engine.speed.get() as f32, 0.0, 7000.0);
                let idle = script.as_ref().map_or(0.0, |s| s.engine_idle_speed) * 1.1;
                let rpm2 = if rpm1 < idle {
                    rpm1 / idle * 800.0
                } else {
                    800.0 + (rpm1 - idle) / (7000.0 - idle) * 6200.0
                };
                if own {
                    ((rpm2 + 50.0 - 1.0) / 50.0) as i32 as f32 * 50.0
                } else {
                    (rpm2 / 50.0).ceil() * 50.0
                }
            }
            "VehicleRoadMaterial" => {
                if self.is_engine_running() {
                    let (x, y, z) = self.square_at();
                    cx.ground().map_or(0.0, |g| g.road_material(x, y, z))
                } else if now.is_nan() {
                    0.0
                } else {
                    now
                }
            }
            "VehicleSkid" if own => {
                if script.is_none() {
                    return 0.0;
                }
                // the original starts from 0, so this never tells of a skid
                let least = infos
                    .iter()
                    .fold(0.0f32, |v, w| pz_math::min(v, w.skid_info));
                (100.0 - pz_math::clamp(least, 0.0, 1.0) * 100.0) as i32 as f32 / 100.0
            }
            "VehicleSkid" => {
                let start = if script.is_none() { 0.0 } else { 1.0f32 };
                let least = infos
                    .iter()
                    .fold(start, |v, w| pz_math::min(v, w.skid_info));
                pz_math::round_float(1.0 - pz_math::clamp_01(least), 2)
            }
            "VehicleSpeed" => f64::from(self.get_current_speed_km_hour().abs()).floor() as f32,
            "VehicleSteer" => {
                if !self.is_engine_running() {
                    return 0.0;
                }
                let most = infos
                    .iter()
                    .fold(0.0f32, |v, w| pz_math::max(v, w.steering.abs()));
                (pz_math::clamp(most, 0.0, 1.0) * 100.0) as i32 as f32 / 100.0
            }
            "VehicleTireMissing" => one(script.is_some_and(|s| {
                s.wheels.iter().any(|w| {
                    let id = format!("Tire{}", w.id.as_deref().unwrap_or("null"));
                    let part = self.part(&id);
                    part.is_none_or(|p| p.get_inventory_item().is_none())
                })
            })),
            _ => 0.0,
        }
    }
    /// The value of `parameterVehicleSteer`
    pub fn steer_parameter(&self, cx: &Cx) -> f32 {
        self.parameter(cx, "VehicleSteer", true, 0.0)
    }
    /// `getFMODParameters().update()`, setPos and tick of one emitter
    fn update_voice(&self, cx: &Cx, v: Voice, own: bool, tick: impl FnOnce(bool) -> bool) {
        let names = if own { OWN } else { LOOPS };
        let Some(h) = host(cx) else {
            return;
        };
        let now = {
            let a = h.system.borrow();
            v.parameters
                .map(|p| a.core.parameters[p].get_current_value())
        };
        let (x, y, z) = self.xyz();
        let next: Vec<f32> = names
            .iter()
            .zip(now)
            .map(|(name, now)| self.parameter(cx, name, own, now))
            .collect();
        let mut a = h.system.borrow_mut();
        for (p, value) in v.parameters.iter().zip(next) {
            a.core.parameters[*p].next = value;
        }
        a.core.list_update(v.list);
        let (e, core) = a.emitter(v.emitter);
        e.set_pos(x, y, z);
        if tick(e.is_empty()) {
            e.tick(core);
        }
    }

    // ---- the updates ----

    /// One VehicleSound of VehicleSounds: `name` is what it plays now, None when it is silent. `by_name`: it asks
    /// `isPlaying(name)` and stops the one before; `is_3d`: the value of set3D.
    fn update_loop(
        &self,
        cx: &Cx,
        slot: usize,
        name: Option<String>,
        by_name: bool,
        is_3d: Option<bool>,
    ) {
        const ENGINE: usize = 3;
        let mut all = self.sounds.instances.get();
        if name.is_none() && all[slot] == 0 {
            return;
        }
        let v = self.voice(cx, &self.sounds.loops, LOOPS);
        self.on(cx, v, |e, core| {
            let instance = &mut all[slot];
            let Some(name) = name else {
                if slot == ENGINE && e.has_sustain_points(core, *instance) {
                    e.trigger_cue(core, *instance);
                } else {
                    e.stop_sound(core, *instance);
                }
                *instance = 0;
                return;
            };
            let playing = if by_name {
                e.is_playing_name(&name)
            } else {
                e.is_playing(*instance)
            };
            if !playing {
                if by_name && *instance != 0 {
                    e.stop_sound(core, *instance);
                }
                *instance = e.play_sound(core, &name);
            }
            e.set_volume(*instance, 1.0);
            if let Some(is_3d) = is_3d {
                e.set_3d(core, *instance, is_3d);
            }
        });
        self.sounds.instances.set(all);
    }
    /// zombie.vehicleSound.VehicleSounds.update
    fn update_vehicle_sounds(&self, cx: &mut Cx) -> Result<(), Fail> {
        let script = self.script();
        let sound = script.as_ref().map(|s| &s.sound);
        let outside = Some(!self.is_any_listener_inside(cx));
        let near = |cx: &Cx, range| self.is_listener_in_range(cx, range);
        let alarm = near(cx, 500.0) && self.is_alarm_active(cx)? && self.alarm_sound_on.get();
        let chosen = self.alarm_sound.borrow().clone();
        self.update_loop(cx, 0, chosen.filter(|_| alarm), true, outside);
        let named = |on: bool, name: Option<&Option<String>>| {
            on.then(|| name.cloned().flatten().unwrap_or_default())
        };
        let beeps = near(cx, 150.0) && self.sound_back_move_on.get();
        let beep = sound
            .filter(|s| s.back_signal_enable)
            .map(|s| &s.back_signal);
        self.update_loop(
            cx,
            1,
            named(beeps && beep.is_some(), beep),
            false,
            Some(false),
        );
        let door = self.is_door_alarm_sounding(cx);
        self.update_loop(
            cx,
            2,
            door.then(|| "VehicleDoorAlarm".into()),
            false,
            outside,
        );
        let engine = self.is_engine_sounding(cx);
        self.update_loop(cx, 3, engine.then(|| self.engine_sound()), false, None);
        let horns = near(cx, 500.0) && self.sound_horn_on.get();
        let horn = sound.filter(|s| s.horn_enable).map(|s| &s.horn);
        self.update_loop(cx, 4, named(horns && horn.is_some(), horn), false, outside);
        let siren = self.siren(cx)?;
        self.update_loop(cx, 5, siren, true, outside);
        if let Some(v) = self.sounds.loops.get() {
            let idle = self.engine.state.get() == EngineState::Idle;
            let empty = self.on(cx, Some(v), |e, _| e.is_empty()).unwrap_or(true);
            if !idle || !empty {
                self.update_voice(cx, v, false, |_| true);
            }
        }
        Ok(())
    }
    /// zombie.vehicles.BaseVehicle.updateSounds
    pub fn update_sounds(&self, cx: &mut Cx) -> Result<(), Fail> {
        if host(cx).is_none() {
            return self.update_world_sounds(cx);
        }
        self.update_vehicle_sounds(cx)?;
        self.tick_slots(cx);
        self.update_world_sounds(cx)?;
        let distance_sq = self.closest_listener_distance_sq(cx);
        if distance_sq == f32::MAX {
            if let Some(v) = self.sounds.own.get() {
                self.update_voice(cx, v, true, |empty| !empty);
            }
            return Ok(());
        }
        let rain = with_climate(cx.s, |c| {
            if c.is_raining() {
                c.get_precipitation_intensity()
            } else {
                0.0
            }
        })
        .map_err(|e| not_ported(&e))?;
        let (x, y, z) = self.square_at();
        let inside = cx.square(x, y, z).is_some_and(|s| s.in_room);
        let rain = if inside { 0.0 } else { rain };
        let v = self.emitter(cx);
        self.on(cx, v, |e, core| {
            if e.is_playing_name("VehicleAmbiance") {
                if rain == 0.0 {
                    e.stop_or_trigger_sound_by_name(core, "VehicleAmbiance");
                }
            } else if rain > 0.0 && distance_sq < 400.0 {
                e.play_sound(core, "VehicleAmbiance");
            }
        });
        let Some(v) = v else {
            return Ok(());
        };
        let empty = |cx: &Cx| self.on(cx, Some(v), |e, _| e.is_empty()).unwrap_or(true);
        if distance_sq > 40000.0 {
            if !empty(cx) {
                self.update_voice(cx, v, true, |_| true);
            }
            return Ok(());
        }
        if self.physics.get() {
            self.update_hand_brake_sound(cx);
            if self.engine.state.get() != EngineState::Idle || !empty(cx) {
                self.update_voice(cx, v, true, |_| true);
            }
        }
        Ok(())
    }
    /// zombie.vehicles.BaseVehicle.updateHandBrakeSound
    fn update_hand_brake_sound(&self, cx: &Cx) {
        let play =
            self.is_engine_running() && self.get_driver().is_some() && self.controller.brake.get();
        let s = &self.sounds;
        if play == s.hand_brake_active.get() {
            return;
        }
        s.hand_brake_active.set(play);
        let name = self.hand_brake_sound();
        let sound = s.hand_brake.get();
        let next = self.on(cx, s.own.get(), |e, core| {
            let playing = e.is_playing(sound);
            if play {
                return if playing {
                    sound
                } else {
                    e.play_sound(core, &name)
                };
            }
            if playing {
                e.stop_or_trigger_sound(core, sound);
            }
            0
        });
        s.hand_brake.set(next.unwrap_or(0));
    }
    /// zombie.vehicles.BaseVehicle.removeFromWorld: removeVehicleSounds, the emitter, and both `release`
    pub fn remove_sounds(&self, cx: &Cx) {
        let Some(h) = host(cx) else {
            return;
        };
        let mut a = h.system.borrow_mut();
        let s = &self.sounds;
        for v in [s.loops.take(), s.own.take()].into_iter().flatten() {
            a.drop_emitter(v.emitter);
        }
        s.instances.set([0; 6]);
        let (mut hit, mut run_over) = (s.hit.borrow_mut(), s.run_over.borrow_mut());
        for slot in hit.iter_mut().chain(run_over.iter_mut()) {
            if let Some(id) = slot.emitter.take() {
                let (e, core) = a.emitter(id);
                e.stop_all(core);
                a.return_ownership_of_emitter(id);
                slot.time = 0;
            }
        }
    }

    // ---- plants ----

    /// zombie.vehicles.BaseVehicle.playScrapePastPlantSound
    pub fn play_scrape_past_plant(&self, cx: &Cx, at: (i32, i32, i32)) {
        let s = &self.sounds;
        self.on(cx, s.own.get(), |e, core| {
            if !e.is_playing(s.scrape.get()) {
                e.set_pos(at.0 as f32 + 0.5, at.1 as f32 + 0.5, at.2 as f32);
                s.scrape
                    .set(e.play_sound_impl_square(core, "VehicleScrapePastPlant", at));
            }
        });
        s.hitting_plant.set(true);
    }
    /// The hedge's sound in zombie.vehicles.BaseVehicle.checkCollisionWithPlant
    pub fn play_hit_hedge(&self, cx: &Cx) {
        let s = &self.sounds;
        if s.scrape.get() == -1 {
            self.on(cx, s.own.get(), |e, core| {
                if !e.is_playing_name("VehicleHitHedge") {
                    e.play_sound(core, "VehicleHitHedge");
                }
            });
        }
    }
    /// zombie.vehicles.BaseVehicle.updateScrapPastPlantSound
    pub fn update_scrape_past_plant_sound(&self, cx: &Cx) {
        let s = &self.sounds;
        if s.scrape.get() != -1 && (!self.is_engine_running() || !s.hitting_plant.get()) {
            self.on(cx, s.own.get(), |e, core| {
                e.stop_or_trigger_sound(core, s.scrape.get());
                s.scrape.set(-1);
            });
        }
    }

    // ---- bodies ----

    /// The `update` of both: their emitters' tick
    fn tick_slots(&self, cx: &Cx) {
        let Some(h) = host(cx) else {
            return;
        };
        let mut a = h.system.borrow_mut();
        let (hit, run_over) = (self.sounds.hit.borrow(), self.sounds.run_over.borrow());
        for id in hit.iter().chain(run_over.iter()).filter_map(|s| s.emitter) {
            let (e, core) = a.emitter(id);
            e.tick(core);
        }
    }
    /// zombie.audio.parameters.ParameterVehicleHitLocation.calculateLocation: 0 front, 1 rear, 2 side
    fn hit_location(&self, cx: &Cx, x: f32, y: f32) -> i32 {
        let Some(script) = self.script() else {
            return 0;
        };
        let at = self.get_local_pos(cx, x, y);
        let (ext, com) = (script.extents, script.center_of_mass_offset);
        let min = (com.z - ext.z / 2.0) * 0.9;
        let max = (com.z + ext.z / 2.0) * 0.9;
        if at.z >= min && at.z <= max {
            2
        } else if at.z > 0.0 {
            0
        } else {
            1
        }
    }
    /// Slot.checkEmitter
    fn check_emitter(h: &AudioHost, slot: &mut Slot, [x, y, z]: [f32; 3]) -> EmitterId {
        let mut a = h.system.borrow_mut();
        let id = *slot.emitter.get_or_insert_with(|| {
            let id = a.get_free_emitter_at(x, y, z);
            a.take_ownership_of_emitter(id);
            id
        });
        a.emitter(id).0.set_pos(x, y, z);
        id
    }
    /// zombie.vehicles.BaseVehicle.playSoundVehicleHitCharacter, VehicleHitCharacterSounds.possiblyPlay
    pub fn play_sound_hit_character(&self, cx: &Cx, character: usize, at: [f32; 3]) {
        let Some(h) = host(cx) else {
            return;
        };
        let now = cx.world().now_ms.get();
        let location = self.hit_location(cx, at[0], at[1]);
        let speed = self.get_current_absolute_speed_km_hour();
        let mut slots = self.sounds.hit.borrow_mut();
        let quiet = |s: &Slot| {
            let a = h.system.borrow();
            s.emitter.is_none_or(|e| a.emitter_ref(e).is_empty())
        };
        // getSlotForCharacter, getOldestSlot
        let own = slots.iter().position(|s| s.character == Some(character));
        let own = own.or_else(|| slots.iter().position(quiet));
        let oldest = || (0..slots.len()).min_by_key(|i| slots[*i].time);
        let Some(i) = own.or_else(oldest) else {
            return;
        };
        let slot = &mut slots[i];
        // a slot that never played has time 0, as `now` is the time since 1970 in the original
        if slot.time != 0 && slot.time > now - 500 {
            return;
        }
        let id = Self::check_emitter(&h, slot, at);
        slot.character = Some(character);
        let mut a = h.system.borrow_mut();
        let (e, core) = a.emitter(id);
        e.stop_all(core);
        let sound = e.play_sound(core, "VehicleHitCharacter");
        e.set_parameter_value_by_name(core, sound, "VehicleHitLocation", location as f32);
        e.set_parameter_value_by_name(core, sound, "VehicleSpeed", speed);
        slot.time = now;
    }
    /// zombie.vehicles.VehicleRunOverBodySounds.possiblyPlay
    pub fn play_sound_run_over(&self, cx: &Cx, wheel: usize, at: [f32; 3]) {
        let Some(h) = host(cx) else {
            return;
        };
        let now = cx.world().now_ms.get();
        let mut slots = self.sounds.run_over.borrow_mut();
        let Some(slot) = slots.get_mut(wheel) else {
            return;
        };
        let id = Self::check_emitter(&h, slot, at);
        let mut a = h.system.borrow_mut();
        let (e, core) = a.emitter(id);
        if e.is_empty() || slot.time + 500 < now {
            e.stop_all(core);
            e.play_sound(core, "VehicleRunOverBody");
            slot.time = now;
        }
    }
}
