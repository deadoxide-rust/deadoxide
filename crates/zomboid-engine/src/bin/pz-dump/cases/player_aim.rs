//! Paired original mouse reticle, strafe vectors and movement rates.
use std::fmt::Write;
use zomboid_engine::java::Random;
use zomboid_engine::zombie::{
    characters::{
        player_aim::mouse_aim_vector,
        player_runtime::{BareHandsIdentity, LocalPlayer, LocalPlayerInput, LocalPlayerSpawn, MovementRateInputs},
        survivor_desc::SurvivorDesc,
    },
    core::{random::rand_abstract::RandAbstract, skinnedmodel::{advancedanimation::i_animation_variable_source::IAnimationVariableSource, visual::human_visual::HumanVisual}},
    iso::{iso_directions::IsoDirections, vector2::Vector2},
    scripting::objects::moodle_type::MoodleType,
};

fn f(v: f32) -> String { format!("{:x}", v.to_bits()) }
fn v(v: Vector2) -> String { format!("{} {}", f(v.x), f(v.y)) }
fn b(v: bool) -> u8 { u8::from(v) }

pub fn playeraim() -> Result<String, String> {
    let mut out = String::new();
    let mut rand = RandAbstract::new(Random::new(42));
    let mut p = LocalPlayer::new(&mut rand,
        LocalPlayerSpawn { x: 8280, y: 11670, z: 0, descriptor: Some(SurvivorDesc::default()), last_stand: false },
        &mut 0, |r| BareHandsIdentity::create_plain(r, 7, None),
        |_, _| Ok(HumanVisual::default()), |_, _| Ok(()))?;

    let xs = [0,0,100,-100,0,0,100,-100,37,0,37,37];
    let ys = [0,0,0,0,100,-100,100,-100,61,0,61,61];
    for n in 0..12 {
        let aim = n != 0;
        let position = [if n == 11 { 8280.25 } else { 8280.0 }, if n == 11 { 11670.75 } else { 11670.0 }, if n >= 9 { 1.0 } else { 0.0 }];
        // Host supplies original effective (integer-truncated) camera offsets.
        let offset = [if n == 10 { -216948.0 } else { -216960.0 }, if n == 10 { 638296.0 } else { 638304.0 }];
        let vec = if aim { mouse_aim_vector([xs[n],ys[n]], offset, position) } else { Vector2::default() };
        writeln!(out, "PROJECT {n} {} {} {} {} {} {} 2 {}", b(aim), f(position[0]), f(position[1]), f(position[2]+0.495), f(offset[0]), f(offset[1]), v(vec)).unwrap();
    }

    let masks = [0,1,2,4,8,5,9,6,10,15,1,1,1,1,0,1,4,0];
    let angles = [0.,0.,0.,0.,0.,0.,0.,0.,0.,0.,-2.,5.,7.,-8.,1.,1.,2.,0.];
    let mx = [100,0,-100,0,100,-100,100,-100];
    let my = [0,100,0,-100,100,-100,-100,100];
    for (n, mask) in masks.into_iter().enumerate() {
        let aim = n != 15 && n != 17;
        let run = n == 16;
        p.aiming = aim;
        p.just_moved = false;
        p.base.set_forward_iso_direction(IsoDirections::W)?;
        p.ip_x = 12.0; p.ip_y = -13.0;
        let input = LocalPlayerInput {
            aim_button: aim, run_button: run,
            aim_vector: if aim { mouse_aim_vector([mx[n%8],my[n%8]],[-216960.0,638304.0],[8280.0,11670.0,0.0]) } else { Vector2::default() },
            move_vector: LocalPlayerInput::keyboard_move_vector(mask&1!=0,mask&2!=0,mask&4!=0,mask&8!=0,run,true),
            rendered_angle: Some(angles[n] + std::f32::consts::FRAC_PI_2),
            ..Default::default()
        };
        let mv = p.movement_from_input(input).map_err(|e| format!("MOVE {n}: {e}"))?;
        writeln!(out, "MOVE {n} {} {} {} {} {} {} {} {} {} {} {} {} {}", b(p.aiming), b(p.get_variable_boolean("isStrafing")), b(p.just_moved), mv.new_facing.name(),
            f(mv.move_x), f(mv.move_y), f(mv.strafe_x), f(mv.strafe_y), v(p.player_move_dir),
            p.base.forward_iso_direction().name(), v(p.base.forward_direction), f(p.get_variable_float("IPX",0.0)), f(p.get_variable_float("IPY",0.0))).unwrap();
    }

    for n in 0..18 {
        p.aiming = n != 17; p.sneaking = n == 15; p.running = n == 14; p.sprinting = false;
        p.xp.perk_list = vec![("Nimble".into(),if n<=10 {n} else {0})];
        p.moodles.moodles[MoodleType::Endurance as usize].level = if n==11 {3} else if n==12 {4} else {0};
        p.slow_factor = if n==13 {0.1} else {0.0};
        p.body_damage.body_parts[15].have_bullet = n==14||n==15;
        let rates = MovementRateInputs { run_speed_modifier: if n==16 {0.85} else {1.0}, walk_speed_modifier: if n==16 {0.85} else {1.0}, ..Default::default() }.with_body(&p.body_damage)?;
        p.update_movement_rates(&rates).map_err(|e| format!("RATE {n}: {e}"))?;
        writeln!(out, "RATE {n} {} {} {} {} {} {} {}", b(p.get_variable_boolean("aim")), b(p.get_variable_boolean("isStrafing")),
            f(p.get_variable_float("WalkSpeed",0.0)), f(p.get_variable_float("RunSpeed",0.0)), f(p.get_variable_float("WalkInjury",0.0)),
            f(p.get_variable_float("StrafeSpeed",0.0)), f(p.get_variable_float("sneakLimpSpeedScale",0.0))).unwrap();
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playeraim") if a.len() == 3 => playeraim(),
        _ => return None,
    })
}
