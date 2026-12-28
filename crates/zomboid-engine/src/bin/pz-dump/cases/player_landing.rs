//! Differential partner of PlayerLandingProbe.java. Its callback is only
//! calculateOverallHealth, just like the controlled Java fixture.
use std::fmt::Write;
use zomboid_engine::{
    java::Random,
    zombie::{
        characters::{
            body_damage::body_damage::BodyDamage,
            player_landing::{apply_landing_impact, iso_impact_speed_from_height, FallDamage, LandingInputs},
            player_runtime::{BareHandsIdentity, LocalPlayer, LocalPlayerSpawn},
            stats::CharacterStat,
            survivor_desc::SurvivorDesc,
        },
        core::{
            random::rand_abstract::RandAbstract,
            skinnedmodel::visual::human_visual::HumanVisual,
        },
        scripting::objects::resource_location::ResourceLocation,
    },
};

pub fn playerlanding() -> Result<String, String> {
    let mut out = String::new();
    let mut init = RandAbstract::new(Random::new(42));
    let mut p = LocalPlayer::new(
        &mut init,
        LocalPlayerSpawn {
            x: 8280,
            y: 11670,
            z: 0,
            descriptor: Some(SurvivorDesc::default()),
            last_stand: false,
        },
        &mut 0,
        |r| BareHandsIdentity::create_plain(r, 7, None),
        |_, _| Ok(HumanVisual::default()),
        |_, _| Ok(()),
    )?;
    p.max_weight = 12;
    let heights = [0.0, 0.34, 0.35, 0.49, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0];
    let weights = [0.0, 4.0, 11.0, 12.0, 24.0];
    let traits = ["FastHealer", "SlowHealer", "Obese", "Emaciated", "Overweight", "Very Underweight"];
    for (h, height) in heights.into_iter().enumerate() {
        let speed = iso_impact_speed_from_height(height);
        let fall = FallDamage::from_speed(speed);
        writeln!(out, "THRESHOLD {h} {:x} {:?} {}", speed.to_bits(), fall.severity, u8::from(fall.damaging)).unwrap();
        for i in 0..128 {
            let seed = i * 2654435761_i64;
            for (name, level) in [("Nimble", i % 11), ("Fitness", (i / 3) % 11)] {
                p.xp.perk_list.retain(|(id, _)| id != name);
                p.xp.perk_list.push((name.to_owned(), level as i32));
            }
            for (j, name) in traits.iter().enumerate() {
                p.traits.set(ResourceLocation::of(name)?, i % 7 == j as i64 + 1);
            }
            p.body_damage = BodyDamage::new(true);
            p.base.health = 100.0;
            p.base.human_visual = HumanVisual::default();
            p.stats.set(CharacterStat::Boredom, 50.0);
            if i % 5 == 1 {
                p.body_damage.body_parts[11].fracture_time = 25.0;
            }
            let mut rand = RandAbstract::new(Random::new(seed));
            let impact = apply_landing_impact(
                &mut p, fall,
                LandingInputs {
                    natural_floor: i % 2 == 1,
                    capacity_weight: weights[(i % 5) as usize],
                    max_weight: 12.0,
                    bone_fracture: i % 4 != 1,
                    injury_severity: (i % 3 + 1) as i32,
                },
                &mut rand,
                |p, _| {
                    p.body_damage.refresh_local_injury_health();
                    Ok(())
                },
            )?;
            write!(out, "LAND {h} {i} {seed} {:x} {:x} {:x} {} {}",
                impact.health_reduction.to_bits(),
                p.body_damage.overall_body_health.to_bits(),
                p.stats.get(CharacterStat::Boredom).to_bits(),
                u8::from(impact.killed_by_fall), impact.blood_splats.len()).unwrap();
            for (index, part) in p.body_damage.body_parts.iter().enumerate() {
                let v = &p.base.human_visual;
                let f = |b: i8| ((b as u8 as f32) / 255.0).to_bits();
                write!(out, " {:x} {:x} {:x} {:x} {:x} {:x} {} {} {:x} {:x} {:x}",
                    part.health.to_bits(), part.scratch_time.to_bits(), part.deep_wound_time.to_bits(),
                    part.bleeding_time.to_bits(), part.fracture_time.to_bits(), part.stiffness.to_bits(),
                    u8::from(part.scratched), u8::from(part.deep_wounded),
                    f(v.holes[index]), f(v.blood[index]), f(v.dirt[index])).unwrap();
            }
            let draws = rand.id();
            let next = rand.next(1000000);
            writeln!(out, " {draws} {next}").unwrap();
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerlanding") if a.len() == 3 => playerlanding(),
        _ => return None,
    })
}
