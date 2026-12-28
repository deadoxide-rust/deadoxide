//! Paired with PlayerNeedsProbe.java: raw bits of the awake local-player needs.
use std::{fmt::Write, path::Path};
use zomboid_engine::{
    se::krka::kahlua::vm::object::Object,
    zombie::{
        characters::{
            body_damage::{
                body_damage::BodyDamage,
                body_sim::{update_awake_needs, AwakeNeedsInput},
            },
            moodles::moodles::Moodles,
            stats::{CharacterStat, Stats},
            traits::character_traits::CharacterTraits,
        },
        game_time::GameTime,
        sandbox_options::SandboxOptions,
        scripting::objects::{moodle_type::MoodleType, resource_location::ResourceLocation},
        zomboid_globals::ZomboidGlobals,
    },
};

fn f(v: f32) -> String {
    format!("{:x}", v.to_bits())
}

pub fn playerneeds(root: &Path) -> Result<String, String> {
    let globals = ZomboidGlobals::load_from_game(root)?;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "GLOBALS {:x} {:x} {:x} {:x} {:x}",
        globals.field("thirstIncrease").to_bits(),
        globals.field("fatigueIncrease").to_bits(),
        globals.field("hungerIncrease").to_bits(),
        globals.field("hungerIncreaseWhenWellFed").to_bits(),
        globals.field("hungerIncreaseWhenExercise").to_bits(),
    );
    for n in 0..94 {
        let (mut movement, mut fed, mut mask, mut decrease, mut end_moodle) = (0, 0, 0, 3, 0);
        let (mut multiplier, mut mpd, mut endurance) = (1.0f32, 30.0f32, 0.5f32);
        let (mut hunger, mut thirst, mut fatigue) = (0.4f32, 0.2f32, 0.3f32);
        let (mut fluids, mut thermal_fatigue) = (1.0f64, 1.0f64);
        let mut has_thermo = true;
        match n {
            0..=19 => {
                movement = n / 5;
                fed = n % 5;
            }
            20..=43 => {
                movement = [0, 3, 2][(n - 20) / 8];
                mask = [1, 2, 4, 8, 16, 32, 63, 3][(n - 20) % 8];
                if n >= 36 { fed = 2; }
            }
            44..=53 => {
                decrease = (n - 44) % 5 + 1;
                movement = if n < 49 { 0 } else { 3 };
            }
            54..=61 => {
                endurance = [0., 0.2, 0.6999999, 0.7, 0.7000001, 0.9, 1., 0.3][n - 54];
            }
            62..=69 => {
                mpd = [15., 30., 60., 90., 120., 240., 1440., 17.][n - 62];
                multiplier = if n % 2 == 0 { 0.5 } else { 3.25 };
                movement = 3;
            }
            70..=77 => {
                fluids = [1.25, 4.75, 2.125, 1.03125, 1.7, 3.6, 1., 1.5][n - 70];
                thermal_fatigue = [1.5, 3.25, 1.125, 1.03125, 1.9, 2.8, 3., 1.][n - 70];
                movement = n % 4;
                mask = 21;
            }
            78..=82 => {
                movement = 3;
                end_moodle = n - 78;
                fed = 1;
            }
            83..=88 => {
                hunger = [0., 0.00001, 0.5, 0.99999, 1., 0.9999][n - 83];
                thirst = hunger;
                fatigue = hunger;
                movement = 3;
                multiplier = 30.;
            }
            89 => { has_thermo = false; movement = 3; mask = 42; }
            90 => {
                movement = 3; mask = 63; fed = 4; decrease = 1;
                fluids = 4.75; thermal_fatigue = 3.25; mpd = 15.; multiplier = 3.25;
            }
            91 => { movement = 2; mask = 1; fed = 4; }
            92 => { movement = 0; mask = 1; fed = 4; }
            93 => { movement = 3; mask = 1; fed = 4; }
            _ => unreachable!(),
        }
        let raw_running = movement & 2 != 0;
        let moving = movement & 1 != 0;
        let running = raw_running && end_moodle < 3;
        let mut stats = Stats::default();
        stats.set(CharacterStat::Endurance, endurance);
        stats.set(CharacterStat::Hunger, hunger);
        stats.set(CharacterStat::Thirst, thirst);
        stats.set(CharacterStat::Fatigue, fatigue);
        let mut moodles = Moodles::new();
        moodles.moodles[MoodleType::FoodEaten as usize].level = fed as i32;
        moodles.moodles[MoodleType::Endurance as usize].level = end_moodle as i32;
        let mut traits = CharacterTraits::default();
        for (i, name) in [
            "HeartyAppetite", "LightEater", "HighThirst", "LowThirst",
            "NeedsLessSleep", "NeedsMoreSleep",
        ].iter().enumerate() {
            if mask & (1 << i) != 0 {
                traits.add(ResourceLocation::of(name)?);
            }
        }
        let mut sandbox = SandboxOptions::new();
        if !sandbox.set_by_name("StatsDecrease", &Object::Number(decrease as f64)) {
            return Err("missing StatsDecrease option".into());
        }
        let mut body = BodyDamage::new(true);
        if has_thermo {
            if let Some(thermo) = body.thermoregulator.as_mut() {
                thermo.fluids_multiplier = fluids;
                thermo.fatigue_multiplier = thermal_fatigue;
            }
        } else {
            body.thermoregulator = None;
            fluids = 1.0;
            thermal_fatigue = 1.0;
        }
        let time = GameTime { multiplier, minutes_per_day: mpd, ..GameTime::default() };
        let multiplier = time.get_multiplier();
        let dmpd = time.get_delta_minutes_per_day();
        let input = format!(
            "NEEDS {n} {} {} {} {fed} {mask} {decrease} {end_moodle} {} {} {} {} {} {} {} {:x} {:x}",
            raw_running as u8, moving as u8, running as u8,
            f(multiplier), f(dmpd), f(stats.get(CharacterStat::Endurance)),
            f(stats.get(CharacterStat::Hunger)), f(stats.get(CharacterStat::Thirst)),
            f(stats.get(CharacterStat::Fatigue)), has_thermo as u8,
            fluids.to_bits(), thermal_fatigue.to_bits(),
        );
        update_awake_needs(
            &mut stats, &traits, &moodles, &body, &sandbox, &globals,
            AwakeNeedsInput {
                multiplier,
                delta_minutes_per_day: dmpd,
                is_local_instance: true,
                running,
                player_moving: moving,
                in_swipe_state: false,
                sitting: false,
                resting: false,
            },
        );
        let _ = writeln!(
            out, "{input} {} {} {}",
            f(stats.get(CharacterStat::Hunger)),
            f(stats.get(CharacterStat::Thirst)),
            f(stats.get(CharacterStat::Fatigue)),
        );
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerneeds") if a.len() == 3 => playerneeds(Path::new(&a[2])),
        _ => return None,
    })
}
