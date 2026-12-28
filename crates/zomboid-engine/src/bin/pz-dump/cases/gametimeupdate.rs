//! pz-dump gametimeupdate: GameTimeUpdateProbe on the port (zombie::game_time::update).
use std::fmt::Write;

use zomboid_engine::java::Random;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use zomboid_engine::zombie::erosion::erosion_main::{ErosionMain, ErosionOptions};
use zomboid_engine::zombie::game_time::{update, GameTime, GameTimeHost};
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;

struct Host {
    time: GameTime,
    meta_event: i32,
    helicopter: i32,
    rand: RandAbstract<Random>,
    fps: i32,
    speed: i32,
    dead: bool,
    hours: f64,
    chopper: bool,
    erosion: ErosionMain,
    trace: Vec<String>,
}

impl GameTimeHost for Host {
    fn time<R>(&mut self, f: impl FnOnce(&mut GameTime) -> R) -> R {
        f(&mut self.time)
    }
    fn meta_event(&mut self) -> i32 {
        self.meta_event
    }
    fn helicopter_option(&mut self) -> i32 {
        self.helicopter
    }
    fn rand_next(&mut self, max: i32) -> i32 {
        self.rand.next(max)
    }
    fn rand_next_range(&mut self, min: i32, max: i32) -> i32 {
        self.rand.next_range(min, max)
    }
    fn lock_fps(&mut self) -> i32 {
        self.fps
    }
    fn is_game_paused(&mut self) -> bool {
        self.speed == 0
    }
    fn all_players_asleep(&mut self) -> bool {
        false
    }
    fn add_random_ambient(&mut self) {
        self.trace.push("ambient".into());
    }
    fn do_gun_event(&mut self) {
        self.trace.push("gun".into());
    }
    fn is_helicopter_active(&mut self) -> bool {
        self.chopper
    }
    /// zombie.iso.Helicopter.pickRandomTarget with one player
    fn helicopter_pick_random_target(&mut self) {
        self.chopper = !self.dead;
        if !self.dead {
            self.rand.next(1);
        }
    }
    fn players_step(&mut self, time: f32) {
        if !self.dead {
            self.hours += f64::from(time);
        }
    }
    fn dirty_recalc_grid_stack(&mut self) {}
    fn erosion_every_ten_minutes(&mut self) {
        self.erosion.main_timer_clock(&self.time);
        self.erosion.main_timer_write();
    }
    fn climate_every_ten_mins(&mut self) {}
    fn radio_update_scripts(&mut self, _hour: i32, _minutes: i32) {}
    fn trigger_event(&mut self, name: &str) {
        self.trace.push(name.into());
    }
}

fn dump(frames: usize) -> String {
    let mut out = String::new();
    let mut lcg = 42i64;
    let mut rnd = |k: i32| {
        lcg = lcg
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (((lcg as u64) >> 33) % k as u64) as i32
    };
    let (mut hours, mut dead, mut chopper) = (0.0, false, false);
    for run in 0..4usize {
        let mut t = GameTime {
            year: 1993,
            month: if run == 1 { 1 } else { 11 },
            day: 26,
            minutes_per_day: [60.0, 90.0, 30.0, 1440.0][run],
            time_of_day: 9.0,
            last_time_of_day: 9.0,
            ..GameTime::default()
        };
        t.fps_multiplier = 1.0;
        let options = ErosionOptions {
            erosion_days: [0, -1, 10, 1][run],
            ..Default::default()
        };
        let mut sm = IsoSpriteManager::default();
        let erosion = ErosionMain::new(
            options,
            None,
            &t,
            &mut sm,
            &TilePropertyAliasMap::default(),
            vec![0; 64],
        );
        let mut h = Host {
            time: t,
            meta_event: 2,
            helicopter: 2,
            rand: RandAbstract::new(Random::new(7 + run as i64)),
            fps: 60,
            speed: 1,
            dead,
            hours,
            chopper,
            erosion,
            trace: Vec::new(),
        };
        for n in 0..frames {
            match rnd(40) {
                0 => h.time.time_of_day = rnd(24000) as f32 / 1000.0,
                1 => h.time.time_of_day = 6.99,
                2 => h.time.time_of_day = 23.99,
                3 => h.fps = [30, 60, 144][rnd(3) as usize],
                4 => {
                    h.time.fps_multiplier = ((60.0 / f64::from(10 + rnd(150))) as f32).min(5.0);
                }
                5 => h.time.multiplier = [1.0, 5.0, 20.0, 40.0][rnd(4) as usize],
                6 => h.speed = i32::from(rnd(4) != 0),
                7 => h.meta_event = 1 + rnd(3),
                8 => h.helicopter = 1 + rnd(4),
                9 => {
                    let t = &mut h.time;
                    t.helicopter_day1 = t.nights_survived;
                    t.helicopter_time1_start = t.time_of_day as i32 - 1;
                    t.helicopter_time1_end = t.time_of_day as i32 + 3;
                    h.chopper = false;
                }
                10 => h.dead = rnd(4) == 0,
                11 => h.time.multiplier = 1.0,
                _ => {}
            }
            h.trace.clear();
            let was = h.chopper;
            h.time.last_last_time_of_day = h.time.last_time_of_day;
            h.time.last_time_of_day = h.time.time_of_day;
            update(&mut h);
            if !was && h.chopper {
                h.trace.push("chopper".into());
            }
            let (t, e) = (&h.time, &h.erosion);
            let _ = writeln!(
                out,
                "{n} {:08x} {}-{}-{} n{} s{} m{} a{:08x} g{}:{:08x} r{} c{}:{}:{} h{:016x} e{}:{}:{} d{} x{:08x} {}",
                t.time_of_day.to_bits(),
                t.year,
                t.month,
                t.day,
                t.nights_survived,
                t.minutes_stamp,
                t.minutes_mod,
                t.ambient.to_bits(),
                t.gun_fire_event_today,
                t.gun_fire_times[0].to_bits(),
                t.random_ambient_today,
                t.helicopter_day1,
                t.helicopter_time1_start,
                t.helicopter_time1_end,
                h.hours.to_bits(),
                e.ticks,
                e.e_ticks,
                e.epoch,
                h.rand.id(),
                t.get_multiplier().to_bits(),
                h.trace.join(",")
            );
        }
        (hours, dead, chopper) = (h.hours, h.dead, h.chopper);
    }
    out
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a.get(1).map(String::as_str) {
        Some("gametimeupdate") if a.len() >= 5 => Some(
            a[4].parse()
                .map(dump)
                .map_err(|e| format!("{}: {e}", a[4])),
        ),
        _ => None,
    }
}
