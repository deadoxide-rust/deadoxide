//! Standalone local climate bridge. The desktop clock remains authoritative;
//! only the original ClimateManager computes daylight, ambient, fog and view
//! distance. Square RGB lighting is a separate caller responsibility.
use super::{
    climate_main_lua::apply_climate_main,
    climate_manager::{
        ClimateEnv, ClimateManager, FLOAT_AMBIENT, FLOAT_DAYLIGHT_STRENGTH, FLOAT_FOG_INTENSITY,
        FLOAT_VIEW_DISTANCE,
    },
};
use crate::{
    java::JavaRandom,
    zombie::{
        core::random::rand_abstract::RandAbstract,
        erosion::season::erosion_season::erosion_main_season,
        game_time::{CorePoisonous, GameTime},
        iso::map_meta::MetaSide,
        lua::ingame_time::WorldTime,
    },
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClimateSight {
    pub daylight: f32,
    pub ambient: f32,
    pub rain: f32,
    pub fog: f32,
    pub view_dist: f32,
    pub view_dist_max: f32,
}

pub struct LiveClimate {
    pub game_time: GameTime,
    pub manager: ClimateManager,
    pub env: ClimateEnv,
    pub load_log: Vec<String>,
    /// The session's frame `follow` last took
    followed: u64,
}

impl LiveClimate {
    /// Original order: construct manager (Rand offsets), execute installed
    /// ClimateMain.lua, load optional map_t.bin, initialize ErosionSeason and
    /// ClimateManager, then first update. Bounds are meta-cell minX/maxX/minY/maxY.
    #[allow(clippy::too_many_arguments)]
    pub fn new<R: JavaRandom>(
        mut game_time: GameTime,
        env: ClimateEnv,
        temperature_modifier: i32,
        meta_bounds: [i32; 4],
        game_mode: &str,
        climate_main_lua: &str,
        save_time: Option<&[u8]>,
        rand: &mut RandAbstract<R>,
    ) -> Result<Self, String> {
        if env.client || env.server {
            return Err("LiveClimate is local single-player only".into());
        }
        let mut manager = ClimateManager::new(rand);
        apply_climate_main(&mut manager, climate_main_lua)?;
        let mut load_log = Vec::new();
        if let Some(bytes) = save_time {
            game_time.load(
                bytes,
                -1,
                MetaSide::SinglePlayer,
                &mut CorePoisonous::default(),
                &mut manager,
                &mut load_log,
            )?;
        }
        game_time.set_minutes_stamp();
        let mut season = erosion_main_season(temperature_modifier, env.day_night_cycle);
        season.set_day(game_time.day, game_time.month, game_time.year);
        manager.init(
            season,
            meta_bounds[0],
            meta_bounds[1],
            meta_bounds[2],
            meta_bounds[3],
            game_mode,
            &game_time,
            &env,
        );
        manager.update(&mut game_time, &env, rand);
        Ok(Self {
            game_time,
            manager,
            env,
            load_log,
            followed: 0,
        })
    }

    /// Takes the clock and the climate of the session's frame `serial`, once. The clock's multiplier stays the scene's
    /// own (`sync_clock`): its steps are of 1/30 s at every speed.
    pub fn follow(&mut self, serial: u64, time: &WorldTime) -> ClimateSight {
        if self.followed != serial {
            self.followed = serial;
            let fps_multiplier = self.game_time.fps_multiplier;
            self.game_time = time.game_time.clone();
            self.game_time.multiplier = 1.0;
            self.game_time.fps_multiplier = fps_multiplier;
            self.manager.clone_from(&*time.climate);
            // the scene hears of them apart
            self.manager.thunder_storm.local_thunder_events.clear();
        }
        self.sight()
    }

    /// Mirror the already-advanced live GameClock, without advancing it a
    /// second time. The caller calls only on unpaused simulation ticks.
    /// Date month/day are zero-based, effective_multiplier is getMultiplier().
    #[allow(clippy::too_many_arguments)]
    pub fn sync_clock<R: JavaRandom>(
        &mut self,
        time: f32,
        year: i32,
        month: i32,
        day: i32,
        nights: i32,
        minutes_per_day: f32,
        effective_multiplier: f32,
        rand: &mut RandAbstract<R>,
    ) -> ClimateSight {
        let gt = &mut self.game_time;
        let previous_ten = gt.get_minutes() / 10;
        gt.last_time_of_day = gt.time_of_day;
        gt.time_of_day = time;
        gt.year = year;
        gt.month = month;
        gt.day = day;
        gt.nights_survived = nights;
        gt.minutes_per_day = minutes_per_day;
        // Preserve getMultiplier()'s 0.8 base and use the caller's full
        // effective multiplier; no additional clock speed factor.
        gt.multiplier = 1.0;
        gt.multiplier_bias = 1.0;
        gt.per_object_multiplier = 1.0;
        gt.fps_multiplier = effective_multiplier / 0.8;
        gt.set_minutes_stamp();
        if gt.get_minutes() / 10 != previous_ten {
            self.manager.update_every_ten_mins();
        }
        self.manager.update(gt, &self.env, rand);
        self.sight()
    }

    /// These are final climate values, not synthesized square lighting.
    pub fn sight(&self) -> ClimateSight {
        let cm = &self.manager;
        ClimateSight {
            daylight: cm
                .get_climate_float(FLOAT_DAYLIGHT_STRENGTH)
                .get_final_value(),
            ambient: cm.get_climate_float(FLOAT_AMBIENT).get_final_value(),
            rain: cm.get_rain_intensity(),
            fog: cm.get_climate_float(FLOAT_FOG_INTENSITY).get_final_value(),
            view_dist: cm.get_climate_float(FLOAT_VIEW_DISTANCE).get_final_value(),
            view_dist_max: self.game_time.view_dist_max,
        }
    }
}
