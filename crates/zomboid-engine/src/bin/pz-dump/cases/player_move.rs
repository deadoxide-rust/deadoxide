//! Differential dump of isolated original local-player input and movement-rate methods.
use std::fmt::Write;
use zomboid_engine::java::Random;
use zomboid_engine::zombie::{
    characters::{
        player_runtime::{
            BareHandsIdentity, LocalPlayer, LocalPlayerInput, LocalPlayerSpawn, MovementRateInputs,
        },
        survivor_desc::SurvivorDesc,
    },
    core::{random::rand_abstract::RandAbstract, skinnedmodel::visual::human_visual::HumanVisual},
    iso::{iso_directions::IsoDirections, vector2::Vector2},
    scripting::objects::{moodle_type::MoodleType, resource_location::ResourceLocation},
};

fn f(v: f32) -> String {
    format!("{:x}", v.to_bits())
}
fn b(v: bool) -> u8 {
    u8::from(v)
}
fn v(v: Vector2) -> String {
    format!("{} {}", f(v.x), f(v.y))
}
fn keys(mask: i32, run: bool, allow: bool) -> Vector2 {
    LocalPlayerInput::keyboard_move_vector(
        mask & 1 != 0,
        mask & 2 != 0,
        mask & 4 != 0,
        mask & 8 != 0,
        run,
        allow,
    )
}
fn moodle(p: &mut LocalPlayer, t: MoodleType, level: i32) {
    p.moodles.moodles[t as usize].level = level;
}

pub fn playermove() -> Result<String, String> {
    let mut out = String::new();
    let mut rand = RandAbstract::new(Random::new(42));
    let mut p = LocalPlayer::new(
        &mut rand,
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
    for allow in [false, true] {
        for run in [false, true] {
            for mask in 0..16 {
                writeln!(
                    out,
                    "KEY {} {} {mask} {}",
                    b(allow),
                    b(run),
                    v(keys(mask, run, allow))
                )
                .unwrap();
            }
        }
    }
    for n in 0..16 {
        p.force_aim = n == 10 || n == 1;
        p.force_run = n == 11;
        p.force_sprint = n == 14;
        let i = LocalPlayerInput {
            gamepad: n >= 12,
            run_button: matches!(n, 1 | 4 | 6 | 8 | 12 | 13 | 14) && n != 13,
            previous_run_button: matches!(n, 5 | 7 | 9),
            sprint_button: matches!(n, 2 | 3 | 12 | 15),
            aim_button: matches!(n, 0..=2) || p.force_aim,
            allow_sprint: n != 3 && n != 14,
            allow_run: n != 13,
            double_tap_jog: (4..=9).contains(&n),
            ..Default::default()
        };
        let s = p.sample_input_state(i)?;
        writeln!(
            out,
            "INPUT {n} {} {} {} {} {} {} {}",
            f(s.movement_rate),
            b(s.sprinting),
            b(s.aiming),
            b(s.charging),
            b(p.force_aim),
            b(p.pressed_run),
            f(p.pressed_run_timer)
        )
        .unwrap();
    }
    p.force_aim = false;
    p.force_run = false;
    p.force_sprint = false;
    for run in [false, true] {
        for mask in 0..16 {
            p.just_moved = false;
            p.aiming = false;
            p.base.set_forward_iso_direction(IsoDirections::W)?;
            let mv = p.movement_from_input(LocalPlayerInput {
                move_vector: keys(mask, run, true),
                run_button: run,
                ..Default::default()
            })?;
            writeln!(
                out,
                "MOVE {} {mask} {} {} {} {} {} {} {} {} {}",
                b(run),
                b(p.just_moved),
                mv.new_facing.name(),
                f(mv.move_x),
                f(mv.move_y),
                f(mv.strafe_x),
                f(mv.strafe_y),
                v(p.player_move_dir),
                p.base.forward_iso_direction().name(),
                v(p.base.forward_direction)
            )
            .unwrap();
        }
    }
    for n in 0..8 {
        p.been_moving_for = match n {
            0 => 0.0,
            1 => 69.9,
            2 => 0.1,
            _ => 12.0,
        };
        p.been_sprinting_for = match n {
            0 => 0.0,
            1 => 99.9,
            _ => 10.0,
        };
        p.just_moved = n != 2 && n != 4;
        p.sprinting = n < 4;
        p.update_moving_timers(0.8);
        writeln!(
            out,
            "TIMER {n} {} {} {}",
            f(0.8),
            f(p.been_moving_for),
            f(p.been_sprinting_for)
        )
        .unwrap();
    }
    for n in 0..18 {
        moodle(&mut p, MoodleType::Endurance, if n < 5 { n } else { 0 });
        moodle(&mut p, MoodleType::HeavyLoad, if n == 5 { 3 } else { 0 });
        moodle(&mut p, MoodleType::Panic, if n == 6 { 4 } else { 0 });
        moodle(&mut p, MoodleType::Hypothermia, if n == 7 { 2 } else { 0 });
        moodle(&mut p, MoodleType::Hyperthermia, if n == 8 { 3 } else { 0 });
        p.traits
            .set(ResourceLocation::of("AdrenalineJunkie")?, n == 6);
        p.xp.perk_list = vec![
            ("Sprinting".into(), if n == 9 { 5 } else { 0 }),
            ("Nimble".into(), if n == 10 { 6 } else { 0 }),
        ];
        p.running = (1..=5).contains(&n) || n == 9;
        p.sprinting = n == 11;
        p.aiming = n == 10;
        p.sneaking = n == 12 || n == 13;
        p.slow_factor = if n == 14 { 0.1 } else { 0.0 };
        p.body_damage.body_parts[6].scratch_time = if n == 16 { 3.0 } else { 0.0 };
        p.body_damage.body_parts[6].bandaged = n == 16;
        p.body_damage.body_parts[11].additional_pain = if n == 17 { 30.0 } else { 0.0 };
        p.body_damage.body_parts[15].have_bullet = n == 12 || n == 17;
        p.body_damage.body_parts[16].fracture_time = if n == 13 { 21.0 } else { 0.0 };
        p.body_damage.body_parts[16].splint_factor = if n == 13 { 3.0 } else { 0.0 };
        let r = MovementRateInputs {
            run_speed_modifier: if n == 15 { 0.85 } else { 1.0 },
            walk_speed_modifier: if n == 15 { 0.85 } else { 1.0 },
            ..Default::default()
        }
        .with_body(&p.body_damage)?;
        p.update_movement_rates(&r)?;
        writeln!(
            out,
            "RATE {n} {} {} {} {} {} {} {} {} {}",
            b(p.is_running()),
            b(p.is_sprinting()),
            f(p.walk_speed),
            f(p.run_speed),
            f(p.walk_injury),
            f(p.idle_speed),
            f(p.sneak_limp_speed_scale),
            f(p.strafe_speed),
            f(p.full_speed_mod)
        )
        .unwrap();
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playermove") if a.len() == 3 => playermove(),
        _ => return None,
    })
}
