//! `pz-dump metasounds <root> <save> <window of chunkload> <fmodtable> <commands> <x0> <y0> <x1> <y1> <zones>`: the sounds
//! from beyond the player over the FMOD recorder, as tests/original_probe/MetaSoundsProbe.java runs the original's.
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use zomboid_engine::fmod::fmod::fmod_manager::FmodManager;
use zomboid_engine::fmod::fmod::fmod_sound_emitter::{AudioPlayer, FmodTables};
use zomboid_engine::java::{self, float_to_string as f};
use zomboid_engine::zombie::audio::audio_system::AudioSystem;
use zomboid_engine::zombie::audio::meta_sounds::{
    get_nearest_building, is_no_power, square_is_rural_extra_fussy, MetaFacts, MetaSounds,
};
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
use zomboid_engine::zombie::iso::iso_meta_grid::{BuildingRef, IsoMetaGrid, RoomRef};
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use zomboid_engine::zombie::iso::weather::thunder_storm::ThunderEvent;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;

use super::soundemitter::{Out, Recorder, Stub};

pub fn route(args: &[String]) -> Option<Result<String, String>> {
    let [_, name, root, save, rest @ ..] = args else {
        return None;
    };
    (name == "metasounds" && rest.len() >= 13)
        .then(|| metasounds(Path::new(root), Path::new(save), rest))
}

/// The squares of the ground floor
struct Window(Vec<IsoChunk>);

impl Window {
    fn square(&self, x: i32, y: i32) -> Option<&IsoGridSquare> {
        let c = self
            .0
            .iter()
            .find(|c| c.wx == x.div_euclid(8) && c.wy == y.div_euclid(8))?;
        c.get_grid_square(x.rem_euclid(8), y.rem_euclid(8), 0)
    }
}

fn room_of(meta: &IsoMetaGrid, sq: &IsoGridSquare) -> Option<(RoomRef, BuildingRef)> {
    let room = meta.iso_rooms.get(sq.room?)?;
    Some((room.def, meta.iso_buildings.get(room.building)?.def))
}

fn metasounds(root: &Path, save: &Path, args: &[String]) -> Result<String, String> {
    let int = |s: &String| s.parse::<i32>().map_err(|e| format!("{s}: {e}"));
    let commands = int(&args[8])?;
    let bounds: Vec<i32> = args[9..13].iter().map(int).collect::<Result<_, _>>()?;
    let built = super::chunkload::build(root, save, &args[..7])?;
    let mut meta = built.meta;
    for z in &args[13..] {
        let mut log = Vec::new();
        let zone = super::chunkloot::parse_zone(z)?;
        if meta.register_zone(zone, &mut log).is_none() {
            return Err(format!("zone {z}: {log:?}"));
        }
    }
    let squares = Rc::new(Window(built.placed));
    let sm = ScriptManager::load(root)?;
    let stub = Stub(Rc::new(RefCell::new(Recorder::starting_at(100))));
    let mut a = AudioSystem::new(
        Box::new(stub.clone()),
        FmodTables::new(FmodManager::init(root)?),
    );
    a.core.load_scripts(&sm.game_sounds, &sm.sound_timelines);
    // one generator for everything, as Rand
    let rand = Rc::new(RefCell::new(RandAbstract::new(java::Random::new(7))));
    let shared = rand.clone();
    a.core.rand = Rc::new(move |n| shared.borrow_mut().next(n));
    // ParameterOcclusion: no light was computed, so no loaded square is `isCouldSee`
    let loaded = squares.clone();
    a.core.hidden_from =
        Rc::new(move |_, x, y, _| loaded.square(x.floor() as i32, y.floor() as i32).is_some());
    let mut player = AudioPlayer {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        has_square: false,
        deaf: false,
        dead: false,
    };
    a.core.players[0] = Some(player);
    a.core.num_players = 1;
    let mut o = Out::new(stub);
    a.fmod_manager_tick();
    o.line("start", &a.get_num_listeners().to_string());

    let mut m = MetaSounds::default();
    let mut gt = GameTime {
        time_of_day: 9.0,
        nights_survived: 0,
        minutes_per_day: 60.0,
        ..GameTime::default()
    };
    let (mut meta_event, mut elec_shut, mut speed) = (2, 14, 1);
    let (mut px, mut py) = (int(&args[0])? as f32 + 0.5, int(&args[1])? as f32 + 0.5);
    let mut here: Option<(i32, i32)> = None;
    let mut in_city = false;
    for _ in 0..commands {
        let op = o.rnd(46);
        let days = f64::from((gt.get_world_age_hours() / 24.0) as f32);
        let sq = here.and_then(|(x, y)| squares.square(x, y));
        let room = sq.and_then(|s| room_of(&meta, s));
        let mut facts = MetaFacts {
            x: px,
            y: py,
            alive: !player.dead,
            deaf: player.deaf,
            in_city,
            indoors: sq.is_some_and(|s| !s.has(IsoFlagType::exterior)),
            building: room.map(|r| r.1),
            days_since_begin: gt.get_world_age_hours() / 24.0,
            meta_event,
            lock_fps: 60,
            game_speed: speed,
        };
        let cmd;
        let mut r = String::new();
        match op {
            0..=3 => {
                px = (bounds[0] + o.rnd(bounds[2] - bounds[0])) as f32 + o.rnd(4) as f32 / 4.0;
                py = (bounds[1] + o.rnd(bounds[3] - bounds[1])) as f32 + o.rnd(4) as f32 / 4.0;
                let at = (px as i32, py as i32);
                cmd = format!("move {} {}", f(px), f(py));
                here = squares.square(at.0, at.1).map(|_| at);
                in_city = false;
                if here.is_some() {
                    let rural = square_is_rural_extra_fussy(&meta, at.0, at.1, 0);
                    in_city = !rural;
                    r = format!(
                        "{rural} {}",
                        !no_power(&meta, &squares, at) && days <= f64::from(elec_shut + 3)
                    );
                }
                player.has_square = here.is_some();
            }
            4..=8 => {
                let last = gt.time_of_day;
                let mut day = last + o.rnd(100) as f32 / 100.0;
                if day >= 24.0 {
                    day -= 24.0;
                    gt.nights_survived += 1;
                }
                gt.time_of_day = day;
                facts.days_since_begin = gt.get_world_age_hours() / 24.0;
                facts.lock_fps = if o.rnd(4) == 0 { 60 } else { 0 };
                cmd = format!("time {}", f(day));
                m.game_time_update(&mut a, &facts, &gt, last, false, &rand);
                r = m.random_ambient_today.to_string();
            }
            9 => {
                cmd = "meta events".to_string();
                m.do_meta_events(meta_event, &rand);
                r = format!("{} {}", m.gun_fire_event_today, f(m.gun_fire_times[0]));
            }
            10 | 11 => {
                cmd = "ambient".to_string();
                m.add_random_ambient(&mut a, &facts, &gt, &rand);
            }
            12 => {
                cmd = "gun".to_string();
                m.do_gun_event(&mut a, &facts, &rand);
            }
            13..=15 => {
                if o.rnd(3) == 0 {
                    elec_shut = if o.rnd(2) == 0 { -1 } else { 10000 };
                }
                cmd = format!("power {elec_shut}");
                m.update_power_supply(&mut a, &meta, days <= f64::from(elec_shut), (px, py));
                r = m.hydro_power_on.to_string();
            }
            16 | 17 => {
                let mut c = "alarm".to_string();
                if let Some((room, building)) = room {
                    let alarmed = o.rnd(4) != 0;
                    let decay = o.rnd(20) - 10;
                    let b = &mut meta.building_defs[building.0 as usize];
                    b.alarmed = alarmed;
                    b.alarm_decay = decay;
                    let rooms = b.rooms.clone();
                    elec_shut = (gt.nights_survived + o.rnd(10) - 5).max(-1);
                    let (x, y) = (meta.room(room).x, meta.room(room).y);
                    c += &format!(" {x} {y} {alarmed} {decay}");
                    let power = squares.square(x, y).map(|_| ()).map(|()| {
                        !no_power(&meta, &squares, (x, y)) && days <= f64::from(elec_shut + decay)
                    });
                    let done = m.do_alarm(&meta, room, power, &gt);
                    if done {
                        meta.building_defs[building.0 as usize].alarmed = false;
                    }
                    for r in rooms {
                        meta.room_defs[r.0 as usize].explored = done;
                    }
                    r = format!(
                        "{} {} {}",
                        m.alarm_list.len(),
                        meta.building(building).alarmed,
                        meta.room(room).explored
                    );
                }
                cmd = c;
            }
            18..=22 => {
                cmd = "alarms".to_string();
                m.update_alarms(&mut a, &facts, &gt, &|x, y| {
                    let sq = squares.square(x, y)?;
                    Some(room_of(&meta, sq).map(|r| r.1))
                });
                r = m.alarm_list.len().to_string();
            }
            23..=27 => {
                cmd = "one shots".to_string();
                m.do_one_shot_ambients(&mut a);
                r = m.ambient.len().to_string();
            }
            28 | 29 => {
                let range = if o.rnd(2) == 0 { 400 } else { 16000 };
                let event_x = px as i32 + o.rnd(range) - range / 2;
                let event_y = py as i32 + o.rnd(range) - range / 2;
                let do_strike = o.rnd(2) == 0;
                let do_rumble = o.rnd(2) == 0;
                cmd = format!("thunder {event_x} {event_y} {do_strike} {do_rumble}");
                let e = ThunderEvent {
                    event_x,
                    event_y,
                    do_lightning: false,
                    do_rumble,
                    do_strike,
                };
                m.enqueue_thunder_event(e, (px, py));
            }
            30..=35 => {
                gt.fps_multiplier = 1.0 + o.rnd(40) as f32;
                cmd = "storm".to_string();
                m.update_thunder(&mut a, &gt, speed);
            }
            36 => {
                meta_event = 1 + o.rnd(3);
                cmd = format!("meta option {meta_event}");
            }
            37 => {
                speed = 1 + o.rnd(5) / 4;
                cmd = format!("speed {speed}");
            }
            38 => {
                player.dead = o.rnd(4) == 0;
                player.deaf = o.rnd(4) == 0;
                cmd = format!("player {} {}", player.dead, player.deaf);
            }
            39..=42 => {
                let last = o.stub.last();
                let i = 101 + i64::from(o.rnd((last - 99) as i32));
                let v = o.rnd(5);
                cmd = format!("state {i} {v}");
                o.stub.set_state(i, v);
            }
            _ => {
                let x = px + o.rnd(4000) as f32 / 4.0 - 500.0;
                let y = py + o.rnd(4000) as f32 / 4.0 - 500.0;
                cmd = format!("nearest {} {}", f(x), f(y));
                if let Some(b) = get_nearest_building(&meta, x, y) {
                    let b = meta.building(b);
                    let mut c = (0.0, 0.0);
                    let d = b.get_closest_point(&meta.room_defs, x, y, &mut c);
                    r = format!("{} {} {} {} {}", b.x, b.y, f(c.0), f(c.1), f(d));
                }
            }
        }
        (player.x, player.y) = (px, py);
        a.core.players[0] = Some(player);
        for id in m.music_events.drain(..) {
            o.stub.add(format!("music {id}"));
        }
        for w in m.world_sounds.drain(..) {
            o.stub.add(format!(
                "world {} {} {} 0 {} {}",
                w.alarm.is_some(),
                w.x,
                w.y,
                w.radius,
                w.volume
            ));
        }
        o.line(&cmd, &format!("{r} r{}", rand.borrow().id()));
    }
    Ok(o.sb)
}

fn no_power(meta: &IsoMetaGrid, squares: &Window, (x, y): (i32, i32)) -> bool {
    let room = squares.square(x, y).and_then(|s| room_of(meta, s));
    is_no_power(meta, x, y, room.map(|r| r.0))
}
