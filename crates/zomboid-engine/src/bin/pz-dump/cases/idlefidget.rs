//! Paired with IdleFidgetProbe.java: IsoPlayer.onIdlePerformFidgets.
use std::fmt::Write;
use zomboid_engine::java::Random;
use zomboid_engine::zombie::characters::body_damage::body_damage::BodyDamage;
use zomboid_engine::zombie::characters::moodles::moodles::Moodles;
use zomboid_engine::zombie::characters::player_fidget::on_idle_perform_fidgets;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::scripting::objects::moodle_type::MoodleType;

fn idlefidget() -> Result<String, String> {
    let kinds = [
        MoodleType::Hypothermia,
        MoodleType::Hyperthermia,
        MoodleType::Sick,
        MoodleType::Endurance,
        MoodleType::Tired,
    ];
    let mut out = String::new();
    for c in 0..42usize {
        let mut moodles = Moodles::new();
        for (i, kind) in kinds.into_iter().enumerate() {
            moodles.moodles[kind as usize].level = if c == i + 1 || c == 41 { 3 } else { 0 };
        }
        let mut body = BodyDamage::new(false);
        for (i, part) in body.body_parts.iter_mut().enumerate().take(17) {
            let bleeds = c == 23 + i || c == 41;
            part.scratched = c == 6 + i || bleeds;
            part.bleeding_time = if bleeds { 5.0 } else { 0.0 };
        }
        for sit in 0..2 {
            for seed in 0..300 {
                let mut rand = RandAbstract::new(Random::new(seed));
                let parts = &body.body_parts;
                let ext = on_idle_perform_fidgets(&moodles, parts, sit == 1, c != 40, &mut rand);
                let next = rand.next(1_000_000);
                let _ = writeln!(out, "FIDGET {c} {sit} {seed} {ext} {next}");
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    (a.get(1).map(String::as_str) == Some("idlefidget")).then(idlefidget)
}
