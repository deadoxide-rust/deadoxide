//! Differential partner of PlayerWindowInjuryProbe.java.
use std::fmt::Write;
use zomboid_engine::{
    java::Random,
    zombie::{
        characters::body_damage::body_damage::BodyDamage,
        core::random::rand_abstract::RandAbstract,
    },
};

pub fn playerwindowinjury() -> Result<String, String> {
    let mut out = String::new();
    let mut n = 0;
    for severity in 1..=3 {
        for trait_id in 0..3 {
            for i in 0..64 {
                let seed = i * 2654435761_i64;
                let mut body = BodyDamage::new(true);
                let mut rand = RandAbstract::new(Random::new(seed));
                let index = body.set_scratched_window(
                    &mut rand, trait_id == 1, trait_id == 2, severity,
                )?;
                let part = &body.body_parts[index];
                let count = body.body_parts.iter().filter(|p| p.health < 100.0).count();
                let draws = rand.id();
                let next = rand.next(1000000);
                let following = rand.next_float(0.0, 1.0);
                writeln!(out,
                    "INJURY {n} {severity} {trait_id} {seed} {index} {count} {:x} {} {} {} {} {} {} {} {:x} {:x} {:x} {:x} {draws} {next} {:x}",
                    part.health.to_bits(), u8::from(part.scratched), u8::from(part.deep_wounded),
                    u8::from(part.have_glass), u8::from(part.bleeding), u8::from(part.bandaged),
                    u8::from(part.stitched), u8::from(part.is_infected), part.scratch_time.to_bits(),
                    part.deep_wound_time.to_bits(), part.bleeding_time.to_bits(),
                    part.get_pain(severity).to_bits(), following.to_bits(),
                ).map_err(|e| e.to_string())?;
                n += 1;
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerwindowinjury") if a.len() == 3 => playerwindowinjury(),
        _ => return None,
    })
}
