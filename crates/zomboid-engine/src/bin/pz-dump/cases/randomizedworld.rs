//! `pz-dump randomizedworld <root> <scenario file>`: what tests/original_probe/RandomizedWorldProbe.java prints for the
//! original zombie.randomizedWorld stories, from `zomboid_engine::zombie::randomized_world`: IsoWorld.init's story lists
//! (`world_init::randomized_story_classes` through `RandomizedWorldRegistry::add`, as IsoWorldInit fills them), every
//! story object's fields, isTimeValid / getChance / getMinZoneWidth+Height, initAllRBMapChance and the zone story pick
//! of tests/randomized_world_scenarios.txt.
use std::fmt::Write as _;

use zomboid_engine::java::Random;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::iso::world_init::randomized_story_classes;
use zomboid_engine::zombie::iso::zones::zone::Zone;
use zomboid_engine::zombie::randomized_world::registry::{
    KB_BUILDING_X, KB_BUILDING_Y, MAXIMUM_ROOM_COUNT, RVS_BASE_CHANCE, RZS_BASE_CHANCE, ZONE_STORY,
};
use zomboid_engine::zombie::randomized_world::zone_story::{is_valid_for_story, ZoneStoryWorld};
use zomboid_engine::zombie::randomized_world::{
    JavaValue, RandomizedStory, RandomizedWorldRegistry,
};
use zomboid_engine::zombie::sandbox_options::SandboxOptions;

fn fmt(v: &JavaValue) -> String {
    match v {
        JavaValue::Null => "null".to_string(),
        JavaValue::Str(s) => format!("\"{s}\""),
        JavaValue::Int(i) => i.to_string(),
        JavaValue::Bool(b) => b.to_string(),
        JavaValue::Float(f) => format!("f:{:x}", f.to_bits()),
        JavaValue::Story(s) => format!("<{}>", s.class_name()),
        JavaValue::Object(class) => format!("?{class}"),
        JavaValue::List(l) => format!("[{}]", l.iter().map(fmt).collect::<Vec<_>>().join(", ")),
        JavaValue::Map(m) => {
            let mut parts: Vec<String> = m
                .iter()
                .map(|(k, v)| format!("{}={}", fmt(k), fmt(v)))
                .collect();
            parts.sort();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn dump(o: &mut String, list: &str, i: usize, s: &RandomizedStory) {
    let _ = writeln!(o, "story {list} {i} {}", s.class_name());
    let fields = s.fields();
    for class in s.chain {
        let mut own: Vec<_> = fields.iter().filter(|f| f.0 == *class).collect();
        own.sort_by(|a, b| a.1.cmp(b.1));
        for (c, name, v) in own {
            let _ = writeln!(o, "  {c}.{name}={}", fmt(v));
        }
    }
}

/// GameTime.getWorldAgeDaysSinceBegin over GameTime's nights and time of day and the TimeSinceApo option.
fn world_age_days(nights: i32, tod: f32, apo: i32) -> f64 {
    let gt = GameTime {
        nights_survived: nights,
        time_of_day: tod,
        ..GameTime::default()
    };
    gt.get_world_age_hours() / 24.0 + f64::from((apo - 1) * 30)
}

/// The probe's world: a cell without chunks (no square, no loaded chunk), the scenario's day and sandbox value.
struct NoChunks {
    days: f64,
    zone_story_chance: i32,
}

impl ZoneStoryWorld for NoChunks {
    fn water_square(&mut self, _x: i32, _y: i32, _z: i32) -> Option<bool> {
        None
    }
    fn chunk_loaded(&mut self, _cx: i32, _cy: i32) -> bool {
        false
    }
    fn world_age_days_since_begin(&self) -> f64 {
        self.days
    }
    fn zone_story_chance(&self) -> i32 {
        self.zone_story_chance
    }
    fn randomize_zone_story(
        &mut self,
        _reg: &RandomizedWorldRegistry,
        _story: usize,
        _zone: &mut Zone,
    ) -> Result<(), String> {
        Err(
            "not ported: randomizeZoneStory (no chunk is loaded here, so it is never reached)"
                .to_string(),
        )
    }
}

fn names(l: &[RandomizedStory]) -> String {
    l.iter()
        .map(RandomizedStory::class_name)
        .collect::<Vec<_>>()
        .join(",")
}

fn map_text(reg_list: &[RandomizedStory], map: &[(usize, i32)]) -> String {
    let mut parts: Vec<String> = map
        .iter()
        .map(|(i, w)| format!("{}={w}", reg_list[*i].class_name()))
        .collect();
    parts.sort();
    parts.join(",")
}

fn parse<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("bad number {s}"))
}

fn randomizedworld(scenarios: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(scenarios).map_err(|e| format!("{scenarios}: {e}"))?;
    let mut o = String::new();
    let mut reg = RandomizedWorldRegistry::new();
    for (list, classes) in randomized_story_classes() {
        for c in classes {
            reg.add(list, c)?;
        }
    }
    let _ = writeln!(o, "# IsoWorld.init");
    let _ = writeln!(
        o,
        "randomizedBuildingList {}",
        names(&reg.randomized_building_list)
    );
    let _ = writeln!(
        o,
        "randomizedVehicleStoryList {}",
        names(&reg.randomized_vehicle_story_list)
    );
    let _ = writeln!(o, "randomizedZoneList {}", names(&reg.randomized_zone_list));
    let _ = writeln!(
        o,
        "rbBasic {} randomizedWorldBase {}",
        reg.rb_basic.class_name(),
        reg.randomized_world_base.class_name()
    );
    let _ = writeln!(
        o,
        "boot rbTotalChance={} rzsTotalChance={}",
        reg.rb_total_chance, reg.rzs_total_chance
    );

    let _ = writeln!(o, "# objects");
    for (i, s) in reg.randomized_building_list.iter().enumerate() {
        dump(&mut o, "building", i, s);
    }
    for (i, s) in reg.randomized_vehicle_story_list.iter().enumerate() {
        dump(&mut o, "vehicle", i, s);
    }
    for (i, s) in reg.randomized_zone_list.iter().enumerate() {
        dump(&mut o, "zone", i, s);
    }
    dump(&mut o, "rbBasic", 0, &reg.rb_basic);
    dump(&mut o, "randomizedWorldBase", 0, &reg.randomized_world_base);
    let rds: Vec<RandomizedStory> = reg
        .rb_basic
        .survivor_stories()
        .into_iter()
        .cloned()
        .collect();
    for (i, s) in rds.iter().enumerate() {
        dump(&mut o, "rds", i, s);
    }

    let _ = writeln!(o, "# statics");
    let _ = writeln!(o, "maximumRoomCount={MAXIMUM_ROOM_COUNT}");
    let _ = writeln!(o, "KBBuilding={KB_BUILDING_X},{KB_BUILDING_Y}");
    let _ = writeln!(o, "rvs.baseChance={RVS_BASE_CHANCE}");
    let _ = writeln!(o, "rzs.baseChance={RZS_BASE_CHANCE} zoneStory={ZONE_STORY}");
    for v in &reg.randomized_vehicle_story_list {
        let _ = writeln!(
            o,
            "minZone {} {} {}",
            v.class_name(),
            v.get_min_zone_width(),
            v.get_min_zone_height()
        );
    }

    let all: Vec<RandomizedStory> = reg
        .randomized_building_list
        .iter()
        .chain(&reg.randomized_vehicle_story_list)
        .chain(&reg.randomized_zone_list)
        .chain([&reg.rb_basic, &reg.randomized_world_base])
        .cloned()
        .chain(rds.iter().cloned())
        .collect();
    let mut sandbox = SandboxOptions::new();

    let _ = writeln!(o, "# scenarios");
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let p: Vec<&str> = line.split(' ').collect();
        let _ = writeln!(o, "> {line}");
        match p[0] {
            "time" => {
                let days = world_age_days(parse(p[1])?, parse(p[2])?, parse(p[3])?);
                let rat = sandbox.get_current_rat_index(days);
                let looted = sandbox.get_current_looted_chance(days);
                let _ = writeln!(o, "rat={rat} looted={looted}");
                let bits: String = all
                    .iter()
                    .map(|s| {
                        if s.is_time_valid(false, days) {
                            '1'
                        } else {
                            '0'
                        }
                    })
                    .collect();
                let _ = writeln!(o, "timeValid {bits}");
                let ch: Vec<String> = all
                    .iter()
                    .map(|s| {
                        if s.building().is_some() || s.vehicle().is_some() || s.zone().is_some() {
                            s.get_chance(rat, looted).to_string()
                        } else {
                            "-".to_string()
                        }
                    })
                    .collect();
                let _ = writeln!(o, "chance {}", ch.join(","));
            }
            "rbmap" => {
                let days = world_age_days(parse(p[1])?, parse(p[2])?, 1);
                reg.init_all_rb_map_chance(&sandbox, days);
                let _ = writeln!(
                    o,
                    "totalChance={} map={}",
                    reg.rb_total_chance,
                    map_text(&reg.randomized_building_list, &reg.rb_map)
                );
            }
            "zone" => zone(&mut o, &mut reg, &p)?,
            "sandbox" => {
                let i = sandbox
                    .get_option_by_name(p[1])
                    .ok_or_else(|| format!("no sandbox option {}", p[1]))?;
                sandbox.parse(i, p[2]);
                let _ = writeln!(o, "{}={}", p[1], sandbox.value_as_string(i));
            }
            _ => return Err(format!("unknown scenario {line}")),
        }
    }
    Ok(o)
}

fn zone(o: &mut String, reg: &mut RandomizedWorldRegistry, p: &[&str]) -> Result<(), String> {
    let mut rand = RandAbstract::new(Random::new(parse(p[1])?));
    let mut world = NoChunks {
        days: world_age_days(parse(p[3])?, 9.0, 1),
        zone_story_chance: parse(p[2])?,
    };
    let mut zone = Zone::new(
        p[4],
        p[5],
        parse(p[6])?,
        parse(p[7])?,
        parse(p[8])?,
        parse(p[9])?,
        parse(p[10])?,
    );
    zone.hour_last_seen = parse(p[11])?;
    zone.have_construction = p[12] == "true";
    let force = p[13] == "true";
    let calls: i32 = parse(p[14])?;
    for c in 0..calls {
        let res = is_valid_for_story(reg, &mut world, &mut rand, &mut zone, force)?;
        let spot = match zone.picked_rz_story {
            None => format!(
                "picked=null x={} y={}",
                zone.picked_x_for_zone_story, zone.picked_y_for_zone_story
            ),
            Some(i) if reg.randomized_zone_list[i].is_always_do() || reg.rzs_map.len() == 1 => {
                format!(
                    "picked={} x={} y={}",
                    reg.randomized_zone_list[i].get_name().unwrap_or("null"),
                    zone.picked_x_for_zone_story,
                    zone.picked_y_for_zone_story
                )
            }
            Some(_) => "picked=?".to_string(),
        };
        let _ = writeln!(
            o,
            "call {c} result={res} hourLastSeen={} {spot} draws={} total={} map={}",
            zone.hour_last_seen,
            rand.id(),
            reg.rzs_total_chance,
            map_text(&reg.randomized_zone_list, &reg.rzs_map)
        );
    }
    Ok(())
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("randomizedworld") if a.len() == 4 => randomizedworld(&a[3]),
        _ => return None,
    })
}
