//! What the world around the player sounds like: the facts AmbientStreamManager, FMODAmbientWalls, ObjectAmbientEmitters,
//! TreeSoundManager and the music statuses of IsoPlayer read, taken from the scene, the climate and the simulation.
use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use zomboid_engine::java::Random;
use zomboid_engine::zombie::audio::ambient_stream_manager::AmbientFacts;
use zomboid_engine::zombie::audio::ambient_walls::AmbientWorld;
use zomboid_engine::zombie::audio::audio_system::AudioSystem;
use zomboid_engine::zombie::audio::flies_sound::{CorpsesOfLevel, FliesListener, FliesSound};
use zomboid_engine::zombie::audio::meta_sounds::{
    is_no_power, square_is_rural_extra_fussy, MetaFacts,
};
use zomboid_engine::zombie::audio::music_status::ThreatFacts;
use zomboid_engine::zombie::audio::object_ambient_emitters::Supplies;
use zomboid_engine::zombie::audio::player_sounds::PlayerSoundState;
use zomboid_engine::zombie::characters::iso_zombie::ZombieState;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
use zomboid_engine::zombie::iso::iso_meta_grid::{BuildingRef, RoomRef};
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use zomboid_engine::zombie::iso::weather::climate_manager::{
    FLOAT_FOG_INTENSITY, FLOAT_NIGHT_STRENGTH, FLOAT_WIND_INTENSITY,
};
use zomboid_engine::zombie::iso::weather::thunder_storm::ThunderEvent;
use zomboid_engine::zombie::lua::ingame_time::MetaSoundRequest;
use zomboid_engine::zombie::lua::sound_host::Ambience;
use zomboid_engine::zombie::scripting::objects::moodle_type::MoodleType;
use zomboid_scene::scene::{Scene, SceneState, WindowTarget};

use super::DesktopPlayer;

/// The state of the ambience between two ticks.
pub(crate) struct AmbienceState {
    /// The choices of ObjectAmbientEmitters: not the simulation's generator
    pick: Random,
    /// IsoPlayer.timeSinceLastStab and what the last update saw (Stats.lastNumVisibleZombies, lastVeryCloseZombies)
    time_since_last_stab: f32,
    last_visible: i32,
    last_very_close: i32,
    /// The draws of the distant sounds (`audio::meta_sounds`), and the clock of the last two ticks. PLACEHOLDER: the
    /// original draws from the one Rand; this generator has a seed of its own.
    meta: Option<(RefCell<RandAbstract<Random>>, f32, f32)>,
    /// The buildings whose alarm was used up here
    disarmed: HashSet<BuildingRef>,
    /// When the corpses were last counted for the flies
    flies_looked: Cell<i64>,
}

impl Default for AmbienceState {
    fn default() -> Self {
        AmbienceState {
            pick: Random::new(zomboid_engine::zombie::core::random::pz_seed_generator::seed(42)),
            time_since_last_stab: 0.0,
            last_visible: 0,
            last_very_close: 0,
            meta: None,
            disarmed: HashSet::new(),
            flies_looked: Cell::new(0),
        }
    }
}

/// The room of a square, and its building
fn room_of(st: &SceneState, at: (i32, i32, i32)) -> Option<(RoomRef, BuildingRef)> {
    let grid = &st.world.meta_grid;
    let room = grid
        .iso_rooms
        .get(st.get_grid_square(at.0, at.1, at.2)?.room?)?;
    Some((room.def, grid.iso_buildings.get(room.building)?.def))
}

/// zombie.iso.objects.IsoWindow.handleAlarm, for a window the player opened or smashed. PLACEHOLDER: a zombie's window
/// (the sandbox option TriggerHouseAlarm) sets no alarm off.
pub(crate) fn window_alarm(scene: &Scene, target: WindowTarget) {
    let (Some(h), Some(st)) = (crate::sound::host(), scene.state.as_ref()) else {
        return;
    };
    // getIndoorSquare
    let (x, y, z) = target.square;
    let other = if target.north {
        (x, y - 1, z)
    } else {
        (x - 1, y, z)
    };
    if let Some((room, _)) = room_of(st, target.square).or_else(|| room_of(st, other)) {
        h.ambience.borrow_mut().meta.alarm_rooms.push(room);
    }
}

/// `IsoPlayer.triggerMusicIntensityEvent(id)` of the local player
pub(crate) fn music_event(id: &str) {
    if let Some(h) = crate::sound::host() {
        h.ambience.borrow_mut().music.trigger(id);
    }
}

impl DesktopPlayer {
    /// The zombies the player sees, as IsoPlayer.updateLOS counts them for the music, and the fright of a zombie seen from
    /// near ("ZombieSurprisedPlayer"). PLACEHOLDER: "sees" is a free line between the squares; the view cone, the light
    /// and the head's square are not read. The volume of the fright is the option's default.
    fn seen_zombies(&mut self, scene: &Scene, s: &PlayerSoundState, scale: f32) -> ThreatFacts {
        let mut t = ThreatFacts {
            panic_level: self
                .controller
                .player
                .moodles
                .get_moodle_level(MoodleType::Panic),
            health: s.health,
            ..ThreatFacts::default()
        };
        let here = scene.current_square(s.x, s.y, s.z);
        let (mut visible, mut close) = (0, 0);
        for (_, z) in self.live_zombie_actors() {
            let m = &z.character.moving;
            let d = (m.x - s.x).hypot(m.y - s.y);
            let (Some(a), Some(b)) = (here, scene.current_square(m.x, m.y, m.z)) else {
                continue;
            };
            if z.is_dead() || d > 40.0 || a.2 != b.2 {
                continue;
            }
            if !scene.line_clear((a.0, a.1), (b.0, b.1), a.2) {
                continue;
            }
            t.zombies_visible += 1;
            visible += i32::from(d < 4.0);
            close += i32::from(d < 3.0);
            if !z.sp.target {
                continue;
            }
            let moving = matches!(
                z.current_state,
                Some(ZombieState::WalkToward | ZombieState::Lunge | ZombieState::PathFind)
            );
            *match (moving, d >= 10.0) {
                (false, true) => &mut t.targeting_distant_not_moving,
                (false, false) => &mut t.targeting_nearby_not_moving,
                (true, true) => &mut t.targeting_distant_moving,
                (true, false) => &mut t.targeting_nearby_moving,
            } += 1;
        }
        let st = &mut self.ambience;
        if !s.dead
            && close > 0
            && st.last_very_close == 0
            && visible > 0
            && st.last_visible == 0
            && st.time_since_last_stab >= 600.0
        {
            st.time_since_last_stab = 0.0;
            crate::sound::play_player("ZombieSurprisedPlayer");
        }
        if visible > 0 {
            st.time_since_last_stab = 0.0;
        }
        if st.time_since_last_stab < 600.0 {
            st.time_since_last_stab += scale;
        }
        st.last_visible = visible;
        st.last_very_close = close;
        t
    }

    /// The climate, the clock and the listener of AmbientStreamManager.update
    fn ambient_facts(&self, scene: &Scene, s: &PlayerSoundState) -> AmbientFacts {
        let mut f = AmbientFacts {
            hydro_power: self.combat.power_grid,
            camera_zoom: crate::sound::camera_zoom(),
            panic: self
                .controller
                .player
                .moodles
                .get_moodle_level(MoodleType::Panic) as f32
                / 4.0,
            hard_of_hearing: self.controller.player.has_trait("HardOfHearing"),
            deaf: s.deaf,
            x: s.x,
            y: s.y,
            z: s.z,
            square: scene.current_square(s.x, s.y, s.z),
            ..AmbientFacts::default()
        };
        if let Some(c) = &self.combat.climate {
            let m = &c.manager;
            let float = |id| m.get_climate_float(id).get_final_value();
            let season = m.get_season();
            f.fog = float(FLOAT_FOG_INTENSITY);
            f.wind = float(FLOAT_WIND_INTENSITY);
            f.rain = m.get_rain_intensity();
            f.snow = m.get_precipitation_intensity() - f.rain;
            f.temperature = m.get_temperature();
            f.season = m
                .current_day
                .is_some()
                .then(|| (season.get_season(), season.get_dawn(), season.get_dusk()));
            f.time_of_day = c.game_time.time_of_day;
            let w = &m.weather_period;
            f.thunder_storm = w.is_running && w.is_thunder_storm;
            f.tropical_storm = w.is_running && w.is_tropical_storm;
            f.blizzard = w.is_running && w.is_blizzard;
            // GameTime.getWorldAgeDaysSinceBegin < SandboxOptions.getWaterShutModifier
            let sandbox = self.assets.inventory_sandbox();
            let since_apo = sandbox.get_int("TimeSinceApo").unwrap_or(1);
            let days = c.game_time.get_world_age_hours() / 24.0 + f64::from((since_apo - 1) * 30);
            f.water_supply = days < f64::from(sandbox.get_int("WaterShutModifier").unwrap_or(14));
        }
        f
    }

    /// GameTime.update's meta events, the thunder of ThunderStorm.update, and in AmbientStreamManager.update the power
    /// supply, the alarms and the one-shot ambients. PLACEHOLDER: they are not kept in the save, as the original's alarms
    /// are.
    fn update_meta_sounds(
        &mut self,
        st: &SceneState,
        s: &PlayerSoundState,
        scale: f32,
        am: &mut Ambience,
        a: &mut AudioSystem,
    ) {
        let Some(c) = self.combat.climate.as_mut() else {
            return;
        };
        let gt = &c.game_time;
        let grid = &st.world.meta_grid;
        let here = (s.x.floor() as i32, s.y.floor() as i32, s.z.floor() as i32);
        let square = st.get_grid_square(here.0, here.1, here.2);
        let room = room_of(st, here);
        let sandbox = self.assets.inventory_sandbox();
        let since_apo = sandbox.get_int("TimeSinceApo").unwrap_or(1);
        let days = gt.get_world_age_hours() / 24.0 + f64::from((since_apo - 1) * 30);
        // SandboxOptions.doesPowerGridExist(offset)
        let elec_shut = sandbox.get_int("ElecShutModifier").unwrap_or(14);
        let power = |offset: i32| days as f32 <= elec_shut.wrapping_add(offset) as f32;
        let session = crate::session_ui::world_time();
        let facts = MetaFacts {
            x: s.x,
            y: s.y,
            alive: !s.dead,
            deaf: s.deaf,
            in_city: square.is_some() && !square_is_rural_extra_fussy(grid, here.0, here.1, here.2),
            indoors: square.is_some_and(|q| !q.has(IsoFlagType::exterior)),
            building: room.map(|r| r.1),
            days_since_begin: days,
            meta_event: sandbox.get_int("MetaEvent").unwrap_or(2),
            // the ticks of the simulation stand for the frames of PerformanceSettings.getLockFPS
            lock_fps: (30.0 / scale).round() as i32,
            game_speed: session.as_ref().map_or(1, |t| t.1.game_speed),
        };
        let now = gt.time_of_day;
        let (rand, last, last_last) = self.ambience.meta.get_or_insert_with(|| {
            let seed = zomboid_engine::zombie::core::random::pz_seed_generator::seed(
                gt.get_world_age_hours().to_bits() as i64,
            );
            (RefCell::new(RandAbstract::new(Random::new(seed))), now, now)
        });
        let m = &mut am.meta;
        let mut thunder = std::mem::take(&mut c.manager.thunder_storm.local_thunder_events);
        if session.is_some() {
            // the session's GameTime.update decided
            let (sounds, storm) = crate::session_ui::take_meta_sounds();
            for sound in sounds {
                match sound {
                    MetaSoundRequest::RandomAmbient => m.add_random_ambient(a, &facts, gt, rand),
                    MetaSoundRequest::GunEvent => m.do_gun_event(a, &facts, rand),
                }
            }
            thunder.extend(storm);
        } else {
            m.game_time_update(a, &facts, gt, *last_last, false, rand);
            if *last <= 7.0 && now > 7.0 {
                m.do_meta_events(facts.meta_event, rand);
            }
        }
        (*last_last, *last) = (*last, now);
        for e in thunder {
            m.enqueue_thunder_event(e, (s.x, s.y));
        }
        m.update_thunder(a, gt, facts.game_speed);
        if square.is_some() {
            m.update_power_supply(a, grid, power(0), (s.x, s.y));
            self.combat.power_grid = m.hydro_power_on;
        }
        // IsoGameCharacter.update: the player in a room of an alarmed building
        m.alarm_rooms.extend(room.map(|r| r.0));
        for room in std::mem::take(&mut m.alarm_rooms) {
            let def = grid.room(room);
            let Some(b) = def.building.filter(|b| !self.ambience.disarmed.contains(b)) else {
                continue;
            };
            let corner = (def.x, def.y, 0);
            let has_power = st.get_grid_square(def.x, def.y, 0).map(|_| {
                let room = room_of(st, corner).map(|r| r.0);
                !is_no_power(grid, def.x, def.y, room) && power(grid.building(b).alarm_decay)
            });
            if m.do_alarm(grid, room, has_power, gt) {
                self.ambience.disarmed.insert(b);
            }
        }
        m.update_alarms(a, &facts, gt, &|x, y| {
            st.get_grid_square(x, y, 0)?;
            Some(room_of(st, (x, y, 0)).map(|r| r.1))
        });
        m.do_one_shot_ambients(a);
        for id in m.music_events.drain(..) {
            am.music.trigger(id);
        }
        let hearing = self.combat.world.as_ref().map(|w| w.lore.hearing);
        for w in m.world_sounds.drain(..) {
            let (true, Some(hearing)) = (self.combat.live, hearing) else {
                continue;
            };
            // the sources of the characters are small numbers
            let source = (1 << 40) + w.alarm.map_or(0, u64::from);
            self.combat
                .sounds
                .add_sound(source, [w.x, w.y, 0], w.radius, w.volume, hearing, false);
        }
    }

    /// `--sound-trace`: what a window of this room does
    pub(crate) fn set_alarm_off(&self, room: RoomRef) {
        if let Some(h) = crate::sound::host() {
            h.ambience.borrow_mut().meta.alarm_rooms.push(room);
        }
    }

    /// `--sound-trace`: ThunderStorm.triggerThunderEvent
    pub(crate) fn thunder(&mut self, event: ThunderEvent) -> Result<(), String> {
        let c = self.combat.climate.as_mut().ok_or("no climate")?;
        c.manager.thunder_storm.local_thunder_events.push(event);
        Ok(())
    }

    /// AmbientStreamManager.doAlarm's `building.alarmed = false; building.setAllExplored(true)` on the scene, which the
    /// sounds only read.
    pub(crate) fn disarm_buildings(&mut self, scene: &mut Scene) {
        let Some(st) = scene.state.as_mut() else {
            return;
        };
        let grid = &mut st.world.meta_grid;
        for b in self.ambience.disarmed.drain() {
            let building = &mut grid.building_defs[b.0 as usize];
            building.alarmed = false;
            for r in &building.rooms {
                grid.room_defs[r.0 as usize].explored = true;
            }
        }
    }

    /// zombie.FliesSound.update. The original looks again when a corpse comes or goes; here it is once a second.
    /// PLACEHOLDER: the sandbox's ZombieHealthImpact, which counts the zombies too, is not read here.
    fn update_flies(
        &self,
        scene: &Scene,
        s: &PlayerSoundState,
        scale: f32,
        now: i64,
        flies: &mut FliesSound,
        a: &mut AudioSystem,
    ) {
        let Some((st, at)) = scene
            .state
            .as_ref()
            .zip(scene.current_square(s.x, s.y, s.z))
        else {
            return;
        };
        if self.assets.corpses_draw_flies(0).is_none() {
            return;
        }
        let building = scene.building_at(at);
        let listener = FliesListener {
            chunk: (at.0.div_euclid(8), at.1.div_euclid(8), at.2),
            building,
            deaf: s.deaf,
        };
        let last = self.ambience.flies_looked.get();
        let force = !(0..1000).contains(&(now - last));
        if force {
            self.ambience.flies_looked.set(now);
        }
        flies.update(a, listener, force, scale, |(wx, wy, z)| {
            let chunk = st.chunk_at(wx, wy)?;
            let count = scene.corpse_count_around((wx, wy, z), building, None);
            // calcSoundPos
            let with_corpses: Vec<_> = (0..64)
                .filter_map(|i| chunk.get_grid_square(i % 8, i / 8, z))
                .filter(|q| {
                    let bodies = q.save.as_ref().map(|v| &v.static_moving_objects);
                    bodies.is_some_and(|b| !b.is_empty())
                })
                .map(|q| (q.x, q.y, q.z))
                .filter(|&q| scene.building_at(q) == building)
                .collect();
            Some(CorpsesOfLevel {
                enough: self.assets.corpses_draw_flies(count) == Some(true),
                sound_square: with_corpses.get(with_corpses.len() / 2).copied(),
            })
        });
        crate::flames::set_flies(flies.squares());
    }

    /// IngameState.updateInternal's ambience, before SoundManager.Update
    pub(super) fn update_ambience(&mut self, scene: &Scene, s: &PlayerSoundState, scale: f32) {
        let (Some(h), Some(st)) = (crate::sound::host(), scene.state.as_ref()) else {
            return;
        };
        let threat = self.seen_zombies(scene, s, scale);
        let facts = self.ambient_facts(scene, s);
        let now = crate::sound::now_ms();
        let world = AmbientWorld {
            squares: st,
            sprites: &st.world.sprites,
            meta: &st.world.meta_grid,
        };
        let mut ambience = h.ambience.borrow_mut();
        let am = &mut *ambience;
        self.update_meta_sounds(st, s, scale, am, &mut h.system.borrow_mut());
        let facts = AmbientFacts {
            hydro_power: self.combat.power_grid,
            ..facts
        };
        // IsoPlayer.updateMusicIntensityEvents: `isInARoom`
        let in_room = facts
            .square
            .and_then(|q| scene.player_terrain(q))
            .is_some_and(|t| t.in_room);
        if in_room {
            am.music.trigger("InsideBuilding");
        }
        am.music.update(now, threat);
        let mut a = h.system.borrow_mut();
        let deaf = s.deaf || facts.square.is_none();
        // FMODParameterUtils.getClosestListenerDistanceSquared
        let distance = |x: f32, y: f32, z: f32| {
            if deaf {
                return f32::MAX;
            }
            let dz = (s.z - z) * 3.0;
            (s.x - x).powi(2) + (s.y - y).powi(2) + dz * dz
        };
        if s.is_player_moving {
            // IsoMovingObject.getGlobalMovementMod: the bushes on the way
            let pos = self.collision.position();
            if let Some(v) = scene.player_vegetation_contact(pos, [0.0, 0.0]) {
                v.current.into_iter().for_each(|q| am.trees.add_square(q));
            }
        }
        am.trees.update(&mut a, now, distance);
        let inside = am.manager.is_parameter_inside_true();
        am.walls.update(
            &mut a,
            &world,
            &mut am.manager.flood_fill,
            inside,
            facts.square,
            distance,
        );
        // GameTime.getNight
        let night = self.combat.climate.as_ref().map_or(0.0, |c| {
            c.manager
                .get_climate_float(FLOAT_NIGHT_STRENGTH)
                .get_final_value()
        });
        let supplies = Supplies {
            grid_power: facts.hydro_power,
            water: facts.water_supply,
            night,
        };
        let pick = &mut self.ambience.pick;
        am.objects.update(
            &mut a,
            &world,
            &st.world.alias,
            supplies,
            (s.x, s.y),
            &mut |n| pick.next_int_bound(n),
            distance,
        );
        // IsoFireManager.Update's sounds
        crate::flames::with(|f| am.fires.update(&mut a, &f.fires, distance));
        self.update_flies(scene, s, scale, now, &mut am.flies, &mut a);
        let values = am.manager.values(&world, &facts);
        am.frame = Some((values, facts));
    }
}
