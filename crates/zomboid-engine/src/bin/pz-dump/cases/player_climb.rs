//! Differential partner of PlayerClimbProbe.java. The fixture supplies
//! controlled glove and current-square zombie facts to the real runtime.
use std::fmt::Write;
use zomboid_engine::{
    java::Random,
    zombie::{
        characters::{
            player_rope::{rope_climb_speed, RopeDirection},
            player_runtime::{BareHandsIdentity, LocalPlayer, LocalPlayerSpawn},
            player_wall_climb::{climbing_fail_chance, WallClimb, WallClimbGloves, WallClimbInputs},
            survivor_desc::SurvivorDesc,
        },
        core::{random::rand_abstract::RandAbstract, skinnedmodel::visual::human_visual::HumanVisual},
        iso::iso_directions::IsoDirections,
        scripting::objects::{moodle_type::MoodleType, resource_location::ResourceLocation},
    },
};

pub fn playerclimb() -> Result<String, String> {
    let mut out = String::new();
    let mut init = RandAbstract::new(Random::new(42));
    let mut p = LocalPlayer::new(
        &mut init,
        LocalPlayerSpawn { x: 8280, y: 11670, z: 0, descriptor: Some(SurvivorDesc::default()), last_stand: false },
        &mut 0,
        |r| BareHandsIdentity::create_plain(r, 7, None),
        |_, _| Ok(HumanVisual::default()),
        |_, _| Ok(()),
    )?;
    let traits = ["Obese", "Overweight", "Clumsy", "AllThumbs", "Dextrous", "Burglar", "Gymnast"];
    let moodles = [MoodleType::Endurance, MoodleType::Drunk, MoodleType::HeavyLoad, MoodleType::Pain];
    let dirs = [(IsoDirections::N, 0, -1), (IsoDirections::S, 0, 1), (IsoDirections::W, -1, 0), (IsoDirections::E, 1, 0)];
    let penalties = [0.0, 7.0, 25.0, 32.0, 57.0];
    let start = (8280, 11670, 0);
    for n in 0..256 {
        let strength = n % 11;
        let fitness = if n < 11 { n } else { (n / 3) % 11 };
        let nimble = if n < 11 { 0 } else { (n / 7) % 11 };
        let mask = if n < 11 { 0 } else { (n * 37) % 128 };
        let gloves = match if n < 11 { 0 } else { (n / 5) % 3 } {
            0 => WallClimbGloves::None,
            1 => WallClimbGloves::Ordinary,
            _ => WallClimbGloves::Awkward,
        };
        let penalty = if n < 11 { 0 } else { (n / 11) % 5 };
        let levels = if n < 11 { [0; 4] } else { [n % 5, (n / 3) % 5, (n / 7) % 5, (n / 13) % 5] };
        for (name, level) in [("Strength", strength), ("Fitness", fitness), ("Nimble", nimble)] {
            p.xp.perk_list.retain(|(id, _)| id != name);
            p.xp.perk_list.push((name.to_owned(), level));
        }
        for (i, name) in traits.iter().enumerate() {
            p.traits.set(ResourceLocation::of(name)?, mask & (1 << i) != 0);
        }
        for (moodle, level) in moodles.into_iter().zip(levels) {
            p.moodles.moodles[moodle as usize].level = level;
        }
        let mut facts = WallClimbInputs { easy_climbing: false, nearby_zombie_penalty: penalties[penalty as usize], gloves };
        let chance = climbing_fail_chance(&p, facts);
        writeln!(out, "CHANCE {n} {:x} {chance} {:x} {:x}", (chance as f32).to_bits(),
            rope_climb_speed(&p, RopeDirection::Up, gloves).to_bits(),
            rope_climb_speed(&p, RopeDirection::Down, gloves).to_bits()).unwrap();
        for mode in 0..4 {
            facts.easy_climbing = mode & 2 != 0;
            p.tutorial = mode & 1 != 0;
            let (_, dx, dy) = dirs[((n + mode) % 4) as usize];
            let end = (start.0 + dx, start.1 + dy, start.2);
            let seed = (i64::from(n) * 4 + i64::from(mode)) * 2654435761_i64;
            let mut rand = RandAbstract::new(Random::new(seed));
            let wall = WallClimb::new(start, end, &p, facts, &mut rand)?;
            let draws = rand.id();
            let next = rand.next(1000000);
            writeln!(out, "WALL {n} {mode} {seed} {} {} {} {} {} {} {} {} {} {} {draws} {next}",
                wall.start.0, wall.start.1, wall.start.2, wall.end.0, wall.end.1, wall.dir.name(),
                u8::from(wall.success), u8::from(wall.initial_struggle),
                u8::from(wall.success), u8::from(wall.initial_struggle)).unwrap();
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerclimb") if a.len() == 3 => playerclimb(),
        _ => return None,
    })
}
