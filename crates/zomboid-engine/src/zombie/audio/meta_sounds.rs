//! The sounds of the world beyond the player: zombie.AmbientStreamManager's one-shot ambients (a dog, a scream, gunfire
//! far away), its power cut and its house alarms (zombie.iso.Alarm), the part of zombie.GameTime that decides when they
//! happen, and the thunder of zombie.iso.weather.ThunderStorm.
//!
//! One local player, as everywhere in the port. What these sounds tell the zombies (WorldSoundManager.addSound) is left
//! in `world_sounds`, the music events in `music_events`: the owner of those managers takes them.
//! NOT PORTED: Ambient.trackMouse (a debug tool), `handleThunderEvent` (nothing calls it), the OnAmbientSound and
//! OnElectricityChanged Lua events (no script of the game listens for the first).
use std::cell::RefCell;

use crate::fmod::fmod::fmod_sound_emitter::SoundCore;
use crate::fmod::javafmod::Named;
use crate::java::JavaRandom;
use crate::java_fdlibm;
use crate::zombie::audio::audio_system::{AudioSystem, EmitterId};
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::game_time::{AnimTimer, GameTime};
use crate::zombie::iso::iso_meta_grid::{BuildingRef, IsoMetaGrid, RoomRef, ZoneRef};
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::iso::weather::thunder_storm::ThunderEvent;

/// What the sounds read of the player and the world.
#[derive(Clone, Copy, Debug, Default)]
pub struct MetaFacts {
    pub x: f32,
    pub y: f32,
    /// IsoPlayer.isAlive
    pub alive: bool,
    pub deaf: bool,
    /// `getSquare() != null && !getSquare().isRuralExtraFussy()`
    pub in_city: bool,
    /// `getCurrentSquare() != null && !has(IsoFlagType.exterior)`
    pub indoors: bool,
    /// The building of the player's square
    pub building: Option<BuildingRef>,
    /// GameTime.getWorldAgeDaysSinceBegin
    pub days_since_begin: f64,
    /// SandboxOptions.metaEvent
    pub meta_event: i32,
    /// PerformanceSettings.getLockFPS
    pub lock_fps: i32,
    /// SpeedControls.getCurrentGameSpeed
    pub game_speed: i32,
}

/// One WorldSoundManager.addSound(source, x, y, 0, radius, volume)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldSoundRequest {
    /// The alarm that makes it; None for a null source
    pub alarm: Option<u32>,
    pub x: i32,
    pub y: i32,
    pub radius: i32,
    pub volume: i32,
}

/// zombie.AmbientStreamManager.Ambient (its worldSoundRadius stays 0: nothing calls repeatWorldSounds)
#[derive(Clone, Debug)]
pub struct Ambient {
    pub x: f32,
    pub y: f32,
    pub name: &'static str,
    pub radius: f32,
    pub volume: f32,
    emitter: EmitterId,
}

/// zombie.iso.Alarm
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Alarm {
    pub finished: bool,
    x: i32,
    y: i32,
    volume: f32,
    occlusion: f32,
    end_game_time: f32,
    id: u32,
}

/// zombie.iso.weather.ThunderStorm.ThunderEvent with its sound delay
#[derive(Clone, Debug, Default)]
struct DelayedThunder {
    event: ThunderEvent,
    sound_delay: AnimTimer,
    is_running: bool,
}

/// The state the original keeps in GameTime, AmbientStreamManager, Alarm's statics and ThunderStorm.events.
pub struct MetaSounds {
    // GameTime
    pub gun_fire_event_today: bool,
    pub gun_fire_times: [f32; 5],
    pub num_gun_fire_events: i32,
    pub random_ambient_today: bool,
    // AmbientStreamManager
    pub ambient: Vec<Ambient>,
    pub alarm_list: Vec<Alarm>,
    electricity_shut_off_emitter: Option<EmitterId>,
    electricity_shut_off_event: i64,
    electricity_shut_off_state: i32,
    /// IsoWorld.hydroPowerOn
    pub hydro_power_on: bool,
    /// Alarm.inst
    alarm_inst: i64,
    next_alarm: u32,
    thunder: Vec<DelayedThunder>,
    pub world_sounds: Vec<WorldSoundRequest>,
    pub music_events: Vec<&'static str>,
    /// The rooms `doAlarm` is to be called with (a window was opened or smashed, the player came in)
    pub alarm_rooms: Vec<RoomRef>,
}

impl Default for MetaSounds {
    fn default() -> Self {
        MetaSounds {
            gun_fire_event_today: false,
            gun_fire_times: [0.0; 5],
            num_gun_fire_events: 1,
            random_ambient_today: true,
            ambient: Vec::new(),
            alarm_list: Vec::new(),
            electricity_shut_off_emitter: None,
            electricity_shut_off_event: 0,
            electricity_shut_off_state: -1,
            hydro_power_on: false,
            alarm_inst: 0,
            next_alarm: 0,
            thunder: vec![DelayedThunder::default(); 30],
            world_sounds: Vec::new(),
            music_events: Vec::new(),
            alarm_rooms: Vec::new(),
        }
    }
}

/// `new Vector2(cos(radians), sin(radians)).setLength(length)` with `radians = Rand.Next(-PI, PI)`
fn far_away<R: JavaRandom>(rand: &RefCell<RandAbstract<R>>, length: f32) -> Vector2 {
    let pi = std::f64::consts::PI as f32;
    let radians = f64::from(rand.borrow_mut().next_float(-pi, pi));
    let mut v = Vector2 {
        x: java_fdlibm::cos(radians) as f32,
        y: java_fdlibm::sin(radians) as f32,
    };
    v.set_length(length);
    v
}

/// isRuralExtraFussy's decision: `zone` is the type of the square's zone, `region` its getSquareRegion()
fn is_rural_extra_fussy(zone: Option<&str>, region: Option<&str>) -> bool {
    match zone {
        Some("TownZone" | "TownZones" | "TrailerPark") => false,
        _ => region == Some("General") || region.is_none(),
    }
}

/// zombie.iso.IsoMetaGrid.getZonesAt of a shared grid: `Zone.contains` keeps a polyline's outline, so it is asked on a
/// copy (a meta chunk has a handful of zones).
fn zones_at(grid: &IsoMetaGrid, x: i32, y: i32, z: i32) -> Vec<ZoneRef> {
    let chunk = grid.get_chunk_data_from_tile(x, y);
    let mut zones = chunk.map_or_else(Vec::new, |c| c.zones().to_vec());
    zones.retain(|r| grid.zones[r.0 as usize].clone().contains(x, y, z));
    zones
}

/// zombie.iso.IsoGridSquare.isRuralExtraFussy of a loaded square
pub fn square_is_rural_extra_fussy(grid: &IsoMetaGrid, x: i32, y: i32, z: i32) -> bool {
    let zone = |r: &ZoneRef| &grid.zones[r.0 as usize];
    // getZone: IsoMetaChunk.getZoneAt, the last zone, a preferred one first
    let zones = zones_at(grid, x, y, z);
    let preferred = zones
        .iter()
        .rev()
        .find(|r| zone(r).is_preferred_zone_for_square);
    let own = preferred.or(zones.last());
    // getSquareRegion
    let ground = zones_at(grid, x, y, 0);
    let region = ground
        .iter()
        .find(|r| zone(r).type_.as_deref() == Some("Region"))
        .map_or(Some("General"), |r| zone(r).name.as_deref());
    is_rural_extra_fussy(own.and_then(|r| zone(r).type_.as_deref()), region)
}

/// zombie.iso.IsoGridSquare.isNoPower; `room` is the square's
pub fn is_no_power(grid: &IsoMetaGrid, x: i32, y: i32, room: Option<RoomRef>) -> bool {
    if room.is_some_and(|r| {
        let r = grid.room(r);
        r.user_defined || r.name.to_lowercase().contains("derelict")
    }) {
        return true;
    }
    zones_at(grid, x, y, 0).iter().any(|r| {
        matches!(
            grid.zones[r.0 as usize].type_.as_deref(),
            Some("NoPower" | "NoPowerOrWater")
        )
    })
}

/// zombie.AmbientStreamManager.getNearestBuilding
pub fn get_nearest_building(grid: &IsoMetaGrid, px: f32, py: f32) -> Option<BuildingRef> {
    let cell_x = pz_math::fastfloor(px / 256.0);
    let cell_y = pz_math::fastfloor(py / 256.0);
    let mut closest = None;
    let mut closest_dist = f32::MAX;
    for cy in cell_y - 1..=cell_y + 1 {
        for cx in cell_x - 1..=cell_x + 1 {
            let Some(cell) = grid.get_cell_data(cx, cy) else {
                continue;
            };
            if cell.info_priority.is_none() {
                continue;
            }
            for &b in &cell.buildings {
                let def = grid.building(b);
                let dx = (px - def.x as f32).abs().min((px - def.x2 as f32).abs());
                let dy = (py - def.y as f32).abs().min((py - def.y2 as f32).abs());
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < closest_dist {
                    closest_dist = dist;
                    closest = Some(b);
                }
            }
        }
    }
    closest
}

/// zombie.iso.weather.ThunderStorm.GetDistance
fn get_distance(dx: i32, dy: i32, sx: i32, sy: i32) -> i32 {
    let x = f64::from(dx.wrapping_sub(sx));
    let y = f64::from(dy.wrapping_sub(sy));
    (x * x + y * y).sqrt() as i32
}

impl MetaSounds {
    /// The part of zombie.GameTime.update before the clock moves: a random ambient, and the day's gunfire when the clock
    /// passed its hour (`last_last_time_of_day`: the clock of the frame before). The helicopter is the session's.
    pub fn game_time_update<R: JavaRandom>(
        &mut self,
        a: &mut AudioSystem,
        f: &MetaFacts,
        gt: &GameTime,
        last_last_time_of_day: f32,
        paused: bool,
        rand: &RefCell<RandAbstract<R>>,
    ) {
        let meta_sandbox = match f.meta_event {
            1 => -1,
            3 => 6000,
            _ => 9000,
        };
        // Rand.AdjustForFramerate
        let chance = (meta_sandbox as f32 * (f.lock_fps as f32 / 30.0)) as i32;
        if self.random_ambient_today
            && meta_sandbox != -1
            && rand.borrow_mut().next(chance) == 0
            && !paused
        {
            self.add_random_ambient(a, f, gt, rand);
            self.random_ambient_today = f.meta_event == 3 && rand.borrow_mut().next(3) == 0;
        }
        if self.gun_fire_event_today {
            for n in 0..self.num_gun_fire_events as usize {
                let t = self.gun_fire_times[n];
                if gt.time_of_day > t && last_last_time_of_day < t {
                    self.do_gun_event(a, f, rand);
                }
            }
        }
    }

    /// zombie.GameTime.doMetaEvents, at seven in the morning
    pub fn do_meta_events<R: JavaRandom>(
        &mut self,
        meta_event: i32,
        rand: &RefCell<RandAbstract<R>>,
    ) {
        let mut rand = rand.borrow_mut();
        let meta_sandbox = match meta_event {
            1 => -1,
            3 => 2,
            _ => 3,
        };
        self.gun_fire_event_today = meta_sandbox != -1 && rand.next(meta_sandbox) == 0;
        if self.gun_fire_event_today {
            self.num_gun_fire_events = 1;
            for n in 0..self.num_gun_fire_events as usize {
                self.gun_fire_times[n] = rand.next(18000) as f32 / 1000.0 + 7.0;
            }
        }
        self.random_ambient_today = true;
    }

    /// zombie.AmbientStreamManager.addRandomAmbient() (force is true)
    pub fn add_random_ambient<R: JavaRandom>(
        &mut self,
        a: &mut AudioSystem,
        f: &MetaFacts,
        gt: &GameTime,
        rand: &RefCell<RandAbstract<R>>,
    ) {
        if !f.alive {
            return;
        }
        // `players.get(Rand.Next(players.size()))`
        rand.borrow_mut().next(1);
        let before_wildlife_in_cities = f.in_city && f.days_since_begin < 29.0;
        let hour = gt.get_hour();
        let sound = if hour > 7 && hour < 21 {
            match rand.borrow_mut().next(3) {
                0 => "MetaDogBark",
                1 => "MetaScream",
                _ => "",
            }
        } else {
            match rand.borrow_mut().next(5) {
                0 => "MetaDogBark",
                1 => "MetaScream",
                2 if !before_wildlife_in_cities => "MetaOwl",
                3 if !before_wildlife_in_cities => "MetaWolfHowl",
                _ => "",
            }
        };
        if sound.is_empty() {
            return;
        }
        let v = far_away(rand, 1000.0);
        let volume = rand.borrow_mut().next_float(0.2, 0.5);
        self.add_ambient(a, sound, f.x + v.x, f.y + v.y, 50.0, volume);
    }

    /// zombie.AmbientStreamManager.doGunEvent
    pub fn do_gun_event<R: JavaRandom>(
        &mut self,
        a: &mut AudioSystem,
        f: &MetaFacts,
        rand: &RefCell<RandAbstract<R>>,
    ) {
        if !f.alive {
            return;
        }
        rand.borrow_mut().next(1);
        let weapon_fire = match rand.borrow_mut().next(6) {
            0 => "MetaAssaultRifle1",
            1 => "MetaPistol1",
            2 => "MetaShotgun1",
            3 => "MetaPistol2",
            4 => "MetaPistol3",
            _ => "MetaShotgun1",
        };
        let v = far_away(rand, 500.0);
        let (x, y) = (f.x + v.x, f.y + v.y);
        self.world_sounds.push(WorldSoundRequest {
            alarm: None,
            x: pz_math::fastfloor(x),
            y: pz_math::fastfloor(y),
            radius: 600,
            volume: 600,
        });
        self.add_ambient(a, weapon_fire, x, y, 700.0, 1.0);
    }

    /// `ambient.add(new Ambient(name, x, y, radius, volume))`
    fn add_ambient(
        &mut self,
        a: &mut AudioSystem,
        name: &'static str,
        x: f32,
        y: f32,
        radius: f32,
        volume: f32,
    ) {
        let emitter = a.new_emitter();
        let (e, core) = a.emitter(emitter);
        e.set_pos(x, y, 0.0);
        e.play_sound(core, name);
        e.tick(core);
        self.ambient.push(Ambient {
            x,
            y,
            name,
            radius,
            volume,
            emitter,
        });
    }

    /// zombie.AmbientStreamManager.doOneShotAmbients
    pub fn do_one_shot_ambients(&mut self, a: &mut AudioSystem) {
        self.ambient.retain(|s| {
            let (e, core) = a.emitter(s.emitter);
            if e.is_empty() {
                a.drop_emitter(s.emitter);
                return false;
            }
            e.tick(core);
            true
        });
    }

    /// zombie.AmbientStreamManager.updatePowerSupply. PLACEHOLDER: the original cuts the power at the marker
    /// "ElectricityOff" of the event's timeline (a native callback); here it goes as the event starts.
    pub fn update_power_supply(
        &mut self,
        a: &mut AudioSystem,
        grid: &IsoMetaGrid,
        power_on: bool,
        listener: (f32, f32),
    ) {
        if self.electricity_shut_off_state == -1 {
            self.hydro_power_on = power_on;
        }
        if self.electricity_shut_off_state == 0 && power_on {
            self.hydro_power_on = true;
        }
        if self.electricity_shut_off_state == 1 && !power_on {
            let id = match self.electricity_shut_off_emitter {
                Some(id) => id,
                None => {
                    let id = a.new_emitter();
                    self.electricity_shut_off_emitter = Some(id);
                    id
                }
            };
            let (e, core) = a.emitter(id);
            if !e.is_playing(self.electricity_shut_off_event) {
                match get_nearest_building(grid, listener.0, listener.1) {
                    None => e.set_pos(-1000.0, -1000.0, 0.0),
                    Some(b) => {
                        let mut closest = (0.0, 0.0);
                        grid.building(b).get_closest_point(
                            &grid.room_defs,
                            listener.0,
                            listener.1,
                            &mut closest,
                        );
                        e.set_pos(closest.0, closest.1, 0.0);
                    }
                }
                self.electricity_shut_off_event =
                    e.play_sound(core, "WorldEventElectricityShutdown");
                self.hydro_power_on = false;
            }
        }
        self.electricity_shut_off_state = i32::from(power_on);
        if let Some(id) = self.electricity_shut_off_emitter {
            let (e, core) = a.emitter(id);
            e.tick(core);
        }
    }

    /// zombie.AmbientStreamManager.doAlarm(RoomDef): `grid_power` is `hasGridPower(alarmDecay)` of the square at the
    /// room's corner on the ground floor, None without that square. True when the building stops being alarmed: the
    /// caller owns the grid and does `alarmed = false; setAllExplored(true)`.
    pub fn do_alarm(
        &mut self,
        grid: &IsoMetaGrid,
        room: RoomRef,
        grid_power: Option<bool>,
        gt: &GameTime,
    ) -> bool {
        let room = grid.room(room);
        let Some(building) = room.building.map(|b| grid.building(b)) else {
            return false;
        };
        if !building.alarmed {
            return false;
        }
        if grid_power == Some(true) {
            // `room.x + room.getW() / 2`
            let (w, h) = (room.x2 - room.x, room.y2 - room.y);
            self.add_alarm(room.x + w / 2, room.y + h / 2, gt);
        }
        true
    }

    /// `alarmList.add(new Alarm(x, y))`
    pub fn add_alarm(&mut self, x: i32, y: i32, gt: &GameTime) {
        let current_time_hours = gt.get_world_age_hours() as f32;
        self.next_alarm = self.next_alarm.wrapping_add(1);
        self.alarm_list.push(Alarm {
            finished: false,
            x,
            y,
            volume: 0.0,
            occlusion: 0.0,
            end_game_time: current_time_hours + 0.013611111 * (1440.0 / gt.minutes_per_day),
            id: self.next_alarm,
        });
    }

    /// The alarms in zombie.AmbientStreamManager.update. `building_at` is the building of a square of the ground floor,
    /// None when the square is not loaded.
    pub fn update_alarms(
        &mut self,
        a: &mut AudioSystem,
        f: &MetaFacts,
        gt: &GameTime,
        building_at: &dyn Fn(i32, i32) -> Option<Option<BuildingRef>>,
    ) {
        let mut n = 0;
        while n < self.alarm_list.len() {
            let mut alarm = self.alarm_list[n];
            self.update_alarm(&mut alarm, a, f, gt, building_at);
            if alarm.finished {
                self.alarm_list.remove(n);
            } else {
                self.alarm_list[n] = alarm;
                n += 1;
            }
        }
    }

    /// zombie.iso.Alarm.update
    fn update_alarm(
        &mut self,
        alarm: &mut Alarm,
        a: &mut AudioSystem,
        f: &MetaFacts,
        gt: &GameTime,
        building_at: &dyn Fn(i32, i32) -> Option<Option<BuildingRef>>,
    ) {
        self.world_sounds.push(WorldSoundRequest {
            alarm: Some(alarm.id),
            x: alarm.x,
            y: alarm.y,
            radius: 600,
            volume: 600,
        });
        if a.get_num_listeners() != 0 {
            self.update_alarm_sound(alarm, &mut a.core, f, building_at);
        }
        // checkMusicIntensityEvent
        if !f.deaf && f.alive {
            let dx = f64::from(f.x - alarm.x as f32);
            let dy = f64::from(f.y - alarm.y as f32);
            if (dx * dx + dy * dy) as f32 <= 2500.0 {
                self.music_events.push("AlarmNearby");
            }
        }
        if gt.get_world_age_hours() >= f64::from(alarm.end_game_time) {
            if self.alarm_inst != 0 {
                a.core
                    .fmod
                    .studio_event_instance_stop(self.alarm_inst, false);
                self.alarm_inst = 0;
            }
            alarm.finished = true;
        }
    }

    /// zombie.iso.Alarm.updateSound
    fn update_alarm_sound(
        &mut self,
        alarm: &mut Alarm,
        core: &mut SoundCore,
        f: &MetaFacts,
        building_at: &dyn Fn(i32, i32) -> Option<Option<BuildingRef>>,
    ) {
        const PATH: &str = "event:/Meta/HouseAlarm";
        const PLAYING: i32 = 0;
        const STARTING: i32 = 3;
        const STOPPING: i32 = 4;
        if self.alarm_inst == 0 {
            if let Some(index) = core.tables.event(PATH) {
                let event = Named { index, name: PATH };
                core.fmod.studio_load_event_sample_data(event);
                self.alarm_inst = core.fmod.studio_system_create_event_instance(event);
            }
        }
        let inst = self.alarm_inst;
        if inst <= 0 {
            return;
        }
        let mut volume = 1.0;
        if let Some(g) = core.get_sound("HouseAlarm") {
            volume *= core.sounds.arena[g].get_user_volume(false);
        }
        if volume != alarm.volume {
            core.fmod.studio_event_instance_set_volume(inst, volume);
            alarm.volume = volume;
        }
        core.fmod
            .studio_event_instance_3d(inst, alarm.x as f32, alarm.y as f32, 0.0);
        let state = core.fmod.studio_get_playback_state(inst);
        if state != PLAYING && state != STARTING {
            if state == STOPPING {
                alarm.finished = true;
                return;
            }
            core.fmod.studio_start_event(inst);
        }
        let mut occlusion = 0.0;
        if f.indoors {
            occlusion = 0.2;
            if building_at(alarm.x, alarm.y).is_some_and(|b| b == f.building) {
                occlusion = 0.0;
            }
        }
        if alarm.occlusion != occlusion {
            alarm.occlusion = occlusion;
            core.fmod
                .studio_event_instance_set_parameter_by_name(inst, "Occlusion", occlusion);
        }
    }

    /// zombie.iso.weather.ThunderStorm.enqueueThunderEvent, its sound: the farther, the later. The lightning on the
    /// screen and the OnThunderEvent Lua event are not ported.
    pub fn enqueue_thunder_event(&mut self, event: ThunderEvent, player: (f32, f32)) {
        if !event.do_strike && !event.do_rumble {
            return;
        }
        let dist = get_distance(
            player.0 as i32,
            player.1 as i32,
            event.event_x,
            event.event_y,
        );
        if dist < 10000 {
            if let Some(free) = self.thunder.iter_mut().find(|e| !e.is_running) {
                free.event = event;
                free.is_running = true;
                free.sound_delay.init((dist as f32 / 300.0 * 60.0) as i32);
            }
        }
    }

    /// The thunder sounds in zombie.iso.weather.ThunderStorm.update
    pub fn update_thunder(&mut self, a: &mut AudioSystem, gt: &GameTime, game_speed: i32) {
        for event in &mut self.thunder {
            if !event.is_running {
                continue;
            }
            event.sound_delay.update(gt);
            if !event.sound_delay.finished() {
                continue;
            }
            event.is_running = false;
            // the original's `!bFastForward || !bStrike`: always true at the speeds that play a sound
            if game_speed > 1 || a.get_num_listeners() <= 0 {
                continue;
            }
            let e = event.event;
            if e.do_strike {
                play_thunder(&mut a.core, "Thunder", e, 100.0);
            }
            if e.do_rumble {
                play_thunder(&mut a.core, "RumbleThunder", e, 200.0);
            }
        }
    }
}

/// One clip of `name`, played and let go
fn play_thunder(core: &mut SoundCore, name: &str, at: ThunderEvent, z: f32) {
    let Some(clip) = core.get_sound(name).and_then(|g| core.random_clip(g)) else {
        return;
    };
    let Some(index) = core.clip(clip).event_description else {
        return;
    };
    let volume = core.effective_volume(clip);
    let name = &core.tables.events[index].path;
    let inst = core
        .fmod
        .studio_system_create_event_instance(Named { index, name });
    core.fmod
        .studio_event_instance_3d(inst, at.event_x as f32, at.event_y as f32, z);
    core.fmod.studio_event_instance_set_volume(inst, volume);
    core.fmod.studio_start_event(inst);
    core.fmod.studio_release_event_instance(inst);
}
