//! pz-dump sleepingevent: SleepingEventProbe on the port.

use std::fmt::Write as _;
use std::path::Path;

use crate::common::zomboid_globals;
use zomboid_engine::java::Random;
use zomboid_engine::zombie::ai::sadistic_ai_director::sleeping_event::{
    set_player_fall_asleep, wake_up, FallAsleep, SleepingEventData,
};
use zomboid_engine::zombie::characters::body_damage::body_part_type::NECK;
use zomboid_engine::zombie::characters::body_damage::body_sim::{BodyWorld, PlayerBody};
use zomboid_engine::zombie::characters::stats::CharacterStat;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::iso::weather::climate_manager::ClimateManager;
use zomboid_engine::zombie::sandbox_options::SandboxOptions;
use zomboid_engine::zombie::scripting::objects::moodle_type::MoodleType;

const BEDS: [&str; 8] = [
    "goodBed",
    "goodBedPillow",
    "averageBed",
    "averageBedPillow",
    "badBed",
    "badBedPillow",
    "floor",
    "floorPillow",
];
const WHO: [&str; 7] = [
    "none",
    "base:insomniac",
    "base:nightowl",
    "base:desensitized",
    "pain",
    "stress",
    "pills",
];

fn sleepingevent(root: &Path) -> Result<String, String> {
    let globals = zomboid_globals(root)?;
    let mut sb = String::new();
    for (bed, bed_type) in BEDS.into_iter().enumerate() {
        for (who, w) in WHO.into_iter().enumerate() {
            for seed in 0..12i32 {
                let world = BodyWorld::new(
                    GameTime::default(),
                    SandboxOptions::new(),
                    globals.clone(),
                    ClimateManager::default(),
                    0,
                );
                let mut pl = PlayerBody::new(world);
                if w == "pain" {
                    pl.stats.set(CharacterStat::Pain, 60.0);
                }
                if w == "stress" {
                    pl.stats.set(CharacterStat::Stress, 0.8);
                }
                pl.update_moodles()?;
                pl.stats.set(CharacterStat::Fatigue, 0.5);
                let hours = seed % 6 + 2;
                let seeded = i64::from(seed) * 1000 + bed as i64 * 10 + who as i64;
                let mut rand = RandAbstract::new(Random::new(seeded));
                let mut data = SleepingEventData::default();
                let chr = FallAsleep {
                    insomniac: w == "base:insomniac",
                    night_owl: w == "base:nightowl",
                    desensitized: w == "base:desensitized",
                    pain: pl.moodles.get_moodle_level(MoodleType::Pain),
                    stress: pl.moodles.get_moodle_level(MoodleType::Stress),
                    bed_type,
                    sleeping_tablet_effect: if w == "pills" { 2000.0 } else { 0.0 },
                    time_of_day: 22.5,
                    ..FallAsleep::default()
                };
                let (at, delay) = set_player_fall_asleep(&mut data, &chr, hours, false, &mut rand);
                let _ = writeln!(
                    sb,
                    "SLEEP {bed_type} {w} seed={seed} hours={hours} pain={} stress={} at={:x} delay={:x} night={} draws={}",
                    chr.pain,
                    chr.stress,
                    at.to_bits(),
                    delay.to_bits(),
                    data.nightmare_wake_up,
                    rand.id()
                );
                let neck = &mut pl.body.body_parts[NECK];
                wake_up(&mut data, bed_type, &mut pl.stats, neck, &mut rand);
                let _ = writeln!(
                    sb,
                    "WAKE fatigue={:x} neck={:x} pain={:x} time={:x} draws={}",
                    pl.stats.get(CharacterStat::Fatigue).to_bits(),
                    neck.health.to_bits(),
                    neck.get_additional_pain(false).to_bits(),
                    data.sleeping_time.to_bits(),
                    rand.id()
                );
            }
        }
    }
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("sleepingevent") if a.len() == 3 => sleepingevent(Path::new(&a[2])),
        _ => return None,
    })
}
