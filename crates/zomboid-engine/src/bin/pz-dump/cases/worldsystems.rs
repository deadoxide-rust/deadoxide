//! pz-dump worldsystems: the global object systems, the spawn points and the fish of a client session that continued a
//! save (pairs with WorldSystemsProbe.java).

use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::java::double_to_string;
use zomboid_engine::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use zomboid_engine::se::krka::kahlua::vm::object::Object;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::fish_school_manager::{FishSchoolManager, FishingWorld};
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::lua::exposed_game_time::with_game_time;
use zomboid_engine::zombie::lua::exposed_global_objects::single_player_update;

use super::luaitems::{run_script, session};

fn hex(data: &[u8]) -> String {
    data.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn systems(s: &mut MenuSession, script: &Path, out: &mut String) -> Result<(), String> {
    let mut lines = String::new();
    for phase in 1..=3 {
        s.run_lua(&format!("phase = {phase}"))?;
        lines = run_script(s, script)?;
        if let Some((_, e)) = lines.rsplit_once("ERROR ") {
            return Err(format!("phase {phase}: {e}"));
        }
        let statics = s.lm.statics.clone();
        single_player_update(&statics, &mut s.lm.thread)?;
    }
    out.push_str(&lines);
    let g = s.lm.statics.state.global_objects.borrow();
    for system in &g.server.systems {
        let _ = writeln!(out, "SAVED {} {}", system.name, hex(&system.save()));
    }
    Ok(())
}

fn spawn_points(s: &MenuSession, out: &mut String) -> Result<(), String> {
    let points = &s.world_load.systems.spawn_points;
    for (x, y, z) in &points.spawn_points {
        let _ = writeln!(out, "SPAWN {x},{y},{z}");
    }
    let grid = s.world_load.meta_grid.as_ref().ok_or("no meta grid")?;
    for b in &points.spawn_buildings {
        let d = grid.building(*b);
        let _ = writeln!(out, "BUILDING {},{}", d.x2, d.y2);
    }
    Ok(())
}

/// The Lua table `Fishing.NoFishZones`, the entries 0 to size - 1
fn no_fish_zones(s: &MenuSession) -> Option<Vec<[i32; 4]>> {
    let get = |t: &Object, k: &Object| match t {
        Object::Table(t) => KahluaTableImpl::rawget(t, k).ok(),
        _ => None,
    };
    let fishing = get(&Object::Table(s.lm.env.clone()), &Object::str("Fishing"))?;
    let zones = get(&fishing, &Object::str("NoFishZones"))?;
    let Object::Table(t) = &zones else {
        return None;
    };
    let size = t.borrow().size();
    let entries = (0..size).filter_map(|i| get(&zones, &Object::Number(f64::from(i))));
    let zone = |z: Object| {
        let n = |k| match get(&z, &Object::str(k)) {
            Some(Object::Number(d)) => Some(d as i32),
            _ => None,
        };
        Some([n("x1")?, n("y1")?, n("x2")?, n("y2")?])
    };
    Some(entries.filter_map(zone).collect())
}

fn abundance(out: &mut String, name: &str, f: &mut FishSchoolManager, w: &mut FishingWorld) {
    let _ = write!(out, "ABUNDANCE {name}");
    for y in (9000..9060).step_by(4) {
        for x in (6400..6460).step_by(4) {
            let fish = double_to_string(f.get_fish_abundance(x, y, w));
            let trash = double_to_string(f.get_trash_abundance(x, y));
            let _ = write!(out, " {fish}/{trash}");
        }
    }
    out.push('\n');
}

fn fishing(s: &mut MenuSession, save: &Path, out: &mut String) -> Result<(), String> {
    let mut clock = None;
    with_game_time(&s.lm.statics, |g| clock = Some((g.year, g.month, g.day)));
    let (year, month, day) = clock.ok_or("no game time")?;
    // the days from 1970 to 1993-07-01, and GameTime.day as the day of the month: the calendar the probe reads in UTC
    if (year, month) != (1993, 6) {
        return Err(format!("the save is not of July 1993: {year} {month}"));
    }
    let minutes = |hour: f32| (8581 + day) * 1440 + (hour * 60.0) as i32;
    let _ = writeln!(out, "MINUTES {year} {month} {day} {}", minutes(9.0));
    let zones = no_fish_zones(s);
    let options = s.lm.statics.state.sandbox_options.borrow().clone();
    let options = options.ok_or("no sandbox options")?;
    let fish_abundance = options.0.borrow().get_int("FishAbundance").unwrap_or(3);
    let mut w = FishingWorld {
        meta_grid: s.world_load.meta_grid.as_mut().ok_or("no meta grid")?,
        minutes: minutes(9.0),
        fish_abundance,
        no_fish_zones: zones.as_deref(),
    };
    let mut rand = RandAbstract::new(CellularAutomatonRng::new([0, 0, 0, 7]));
    let mut rand = |n| rand.next(n);
    let mut f = FishSchoolManager::default();
    let data = std::fs::read(save.join("fishingData.bin")).ok();
    f.init(data.as_deref(), &mut rand)?;
    let _ = writeln!(out, "FISH {}", hex(&f.save()));
    abundance(out, "loaded", &mut f, &mut w);
    f.init(None, &mut rand)?;
    let _ = writeln!(out, "FISH {}", hex(&f.save()));
    f.update_seed(&mut rand);
    let _ = writeln!(out, "FISH {}", hex(&f.save()));
    abundance(out, "new", &mut f, &mut w);
    f.add_sound_noise(6420, 9020, 9, &w);
    f.add_chum(6440, 9040, 60, w.minutes);
    f.add_chum(6404, 9008, 200, w.minutes);
    abundance(out, "noise and chum", &mut f, &mut w);
    for i in 0..9 {
        f.catch_fish(6430 + i, 9030, &mut w)?;
    }
    abundance(out, "caught", &mut f, &mut w);
    for hour in [10.5f32, 11.75, 12.1, 15.0] {
        w.minutes = minutes(hour);
        f.update_fishing_data(&mut w);
        abundance(out, &format!("at {hour:?}"), &mut f, &mut w);
        let _ = writeln!(out, "FISH {}", hex(&f.save()));
    }
    for r in w.meta_grid.get_zones_at(6430, 9030, 0) {
        let z = &w.meta_grid.zones[r.0 as usize];
        if z.type_.as_deref() == Some("Fishing") {
            let _ = writeln!(
                out,
                "ZONE {} {} {},{} {}x{} {}",
                z.name.as_deref().unwrap_or("null"),
                z.original_name.as_deref().unwrap_or("null"),
                z.x,
                z.y,
                z.w,
                z.h,
                z.last_action_timestamp
            );
        }
    }
    Ok(())
}

fn worldsystems(root: &Path, scratch: &str, save: &Path, script: &Path) -> Result<String, String> {
    let mut s = session(root, scratch, save)?;
    let mut out = String::from("== systems\n");
    systems(&mut s, script, &mut out)?;
    s.take_meta_grid();
    spawn_points(&s, &mut out)?;
    fishing(&mut s, save, &mut out)?;
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, save, script] if case == "worldsystems" => Some(worldsystems(
            Path::new(root),
            scratch,
            Path::new(save),
            Path::new(script),
        )),
        _ => None,
    }
}
