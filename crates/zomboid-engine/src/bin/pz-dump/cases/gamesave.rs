//! pz-dump gamesave: the files GameWindow.save writes from a loaded save, as they came and changed (pairs with
//! GameSaveProbe.java).

use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::zombie::game_states::game_loading_state::GameLoadingHost;
use zomboid_engine::zombie::game_states::ingame_state::IngameHost;
use zomboid_engine::zombie::iso::instance_tracker::{CONTAINERS, ITEMS};
use zomboid_engine::zombie::iso::meta_tracker::{Alarm, Helicopter, HelicopterState};
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::statistics::{Statistic, StatisticCategory, StatisticType};

use super::luaitems::session;

const FILES: [&str; 8] = [
    "map_zone.bin",
    "map_worldgen.bin",
    "iTrack.bin",
    "metadata.bin",
    "statistics.bin",
    "reanimated.bin",
    "global_mod_data.bin",
    "map_symbols.bin",
];

fn save(s: &mut MenuSession, label: &str, out: &mut String) -> Result<(), String> {
    let file = |s: &MenuSession, name: &str| GameLoadingHost::file_in_current_save(s, name);
    for name in FILES {
        let path = file(s, name);
        if path.exists() {
            std::fs::remove_file(path).map_err(|e| e.to_string())?;
        }
    }
    IngameHost::call(s, "GameWindow.save(true)")?;
    if !s.world_load.logged.is_empty() {
        return Err(s.world_load.logged.join("\n"));
    }
    for name in FILES {
        let data = std::fs::read(file(s, name)).map_err(|e| format!("{name}: {e}"))?;
        let _ = write!(out, "{label} {name} ");
        for b in data {
            let _ = write!(out, "{b:02x}");
        }
        out.push('\n');
    }
    let log = Path::new(&GameLoadingHost::cache_dir(s)).join("ItemTracker.log");
    let log = std::fs::read_to_string(log).map_err(|e| e.to_string())?;
    let _ = write!(out, "{label} ItemTracker.log\n{log}");
    Ok(())
}

fn gamesave(root: &Path, scratch: &str, from: &Path, script: &Path) -> Result<String, String> {
    let mut s = session(root, scratch, from)?;
    s.take_meta_grid();
    let mut out = String::from("== save\n");
    // the tables as the file has them, before the Lua's OnInitGlobalModData handlers
    let data = std::fs::read(from.join("global_mod_data.bin")).ok();
    let state = s.lm.statics.clone();
    {
        let mut w = state.state.world_state.borrow_mut();
        w.mod_data = Default::default();
        w.mod_data.load_live(data.as_deref())?;
    }
    for tracker in [
        "iso.IsoMetaGrid.load(map_zone.bin, _)",
        "iso.InstanceTracker.load",
        "statistics.StatisticsManager.load",
    ] {
        s.world_init_call(tracker)?;
    }
    // the loads log what they read too
    s.world_load.logged.clear();
    save(&mut s, "loaded", &mut out)?;

    let l = &mut s.world_load;
    l.world_gen.set_seed_string("gamesave é");
    for i in 0..90 {
        (l.instance_tracker).adj(ITEMS, &format!("Base.Item{}", i * 37 % 91), i - 4);
        (l.instance_tracker).set(&format!("group{}", i % 15), &format!("key {i}"), i);
    }
    l.instance_tracker.inc(CONTAINERS, "crate");
    l.helicopter = Helicopter {
        active: false,
        state: Some(HelicopterState::Searching),
        x: 8303.5,
        y: -11689.25,
        ..Default::default()
    };
    for (x, y, end_game_time) in [(8300, 11690, 12.5), (-5, i32::MAX, -1.0)] {
        l.alarms.push(Alarm {
            x,
            y,
            end_game_time,
        });
    }
    let types = ["Player", "Zombie", "World", "Server", "Undefined"];
    let categories = [
        "General",
        "Combat",
        "Exploration",
        "Health",
        "Wellness",
        "Skill",
        "Perks",
        "Traits",
        "Travel",
        "Items",
        "Survival",
        "Vehicle",
    ];
    for i in 0..20usize {
        l.statistics.statistics.push(Statistic {
            name: format!("Statistic {}", i * i),
            statistic_type: StatisticType::value_of(types[i % 5])?,
            statistic_category: StatisticCategory::value_of(categories[i % 12])?,
            value: i as f32 / 7.0,
        });
    }
    let script = std::fs::read_to_string(script).map_err(|e| e.to_string())?;
    s.run_lua(&script)?;
    save(&mut s, "changed", &mut out)?;
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, save, script] if case == "gamesave" => Some(gamesave(
            Path::new(root),
            scratch,
            Path::new(save),
            Path::new(script),
        )),
        _ => None,
    }
}
