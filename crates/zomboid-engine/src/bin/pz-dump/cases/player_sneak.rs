//! Paired original keyboard edge and isolated sneak movement-rate oracle.
use std::{collections::BTreeMap, fmt::Write};
use zomboid_engine::java::Random;
use zomboid_engine::zombie::{
    characters::{
        player_runtime::{BareHandsIdentity, LocalPlayer, LocalPlayerInput, LocalPlayerSpawn, MovementRateInputs},
        survivor_desc::SurvivorDesc,
    },
    core::{
        random::rand_abstract::RandAbstract,
        skinnedmodel::{advancedanimation::i_animation_variable_source::IAnimationVariableSource, visual::human_visual::HumanVisual},
        tile_property_alias_map::TilePropertyAliasMap,
    },
    iso::{iso_grid_square::{GetSquare, IsoGridSquare}, sprite_details::iso_flag_type::IsoFlagType},
    scripting::objects::moodle_type::MoodleType,
};

fn f(v: f32) -> String { format!("{:x}", v.to_bits()) }
fn b(v: bool) -> u8 { u8::from(v) }

fn square(alias: &TilePropertyAliasMap, x: i32, y: i32, spec: &str) -> Result<Option<IsoGridSquare>, String> {
    if spec == "-" { return Ok(None); }
    let mut sq = IsoGridSquare::new(x, y, 0);
    if spec != "." {
        for token in spec.split(',') {
            if let Some(value) = token.strip_prefix('@') {
                sq.properties.set_str(alias, "CloseSneakBonus", value, true);
                if sq.properties.get(alias, "CloseSneakBonus") != Some(value) {
                    return Err(format!("missing tile alias {value}"));
                }
            } else {
                let flag = IsoFlagType::from_string(token);
                if flag == IsoFlagType::MAX { return Err(format!("unknown flag {token}")); }
                sq.properties.set(flag);
            }
        }
    }
    Ok(Some(sq))
}

struct Grid(Vec<IsoGridSquare>);
impl GetSquare for Grid {
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.0.iter().find(|sq| (sq.x, sq.y, sq.z) == (x, y, z))
    }
}

fn grid(out: &mut String, p: &mut LocalPlayer) -> Result<(), String> {
    // The original boots real tile definitions; these are their actual
    // CloseSneakBonus values. Numeric alias IDs are not observable here.
    let mut alias = TilePropertyAliasMap::default();
    alias.generate(&BTreeMap::from([("CloseSneakBonus".into(), ["150", "200", "250", "400", "500", "1000"].into_iter().map(str::to_owned).collect())]), &[]);
    let modifiers = [".", "solidtrans", "collideN", "collideW", "WindowN", "WindowW", "doorN", "doorW",
        "solid", "solidtrans,collideN", "@250", "@250,collideN", "@1000,solidtrans,doorW"];
    for (n, spec) in modifiers.into_iter().enumerate() {
        let sq = square(&alias, 8280, 11670, spec)?.ok_or("missing modifier square")?;
        let normal = sq.get_grid_sneak_modifier(&alias, false).map_err(|e| format!("MOD {n}: {e}"))?;
        let solid = sq.get_grid_sneak_modifier(&alias, true).map_err(|e| format!("MOD {n}: {e}"))?;
        writeln!(out, "MOD {n} {} {}", f(normal), f(solid)).unwrap();
    }
    let cases = [
        [".",".",".",".","."], [".","collideN",".",".","."],
        [".","@1000",".",".","."], [".","solidtrans,collideN","@1000",".","."],
        [".",".","solidtrans,collideN","@1000","@1000"],
        [".",".","@250,solidtrans,collideN","@1000","@1000"],
        [".",".","solidtrans","@1000","@1000"],
        [".",".",".","@250,solidtrans","@1000"],
        [".",".",".","solidtrans","@1000"],
        [".",".",".",".","@250,solidtrans,doorW"],
        ["@250,collideN",".",".",".","."], ["solidtrans",".",".",".","."],
        ["@1000",".","@250",".","."], [".","-","-","-","-"],
        [".","-","-","-","solidtrans"], ["@1000","solidtrans","@1000",".","."],
        ["@1000","solidtrans","@1000",".","."], ["-","-","-","-","-"]
    ];
    for (n, specs) in cases.into_iter().enumerate() {
        let mut squares = Vec::new();
        for ((dx, dy), spec) in [(0,0),(0,-1),(0,1),(1,0),(-1,0)].into_iter().zip(specs) {
            if let Some(sq) = square(&alias, 8280+dx, 11670+dy, spec)? { squares.push(sq); }
        }
        let grid = Grid(squares);
        p.sneaking = n != 16;
        p.near_wall_crouching = true;
        // Gate the grid-only method exactly as the original character does;
        // the headless Java fixture explicitly verifies no nearby vehicle.
        let bonus = if p.sneaking {
            match grid.get_grid_square(8280,11670,0) {
                Some(center) => center.near_wall_sneak_bonus(&alias, &grid).map_err(|e| format!("GRID {n}: {e}"))?,
                None => 0.0,
            }
        } else { 0.0 };
        p.near_wall_crouching = bonus > 1.0;
        writeln!(out, "GRID {n} {} {} {} {}", b(p.sneaking), f(bonus), b(p.near_wall_crouching), b(p.get_variable_boolean("nearWallCrouching"))).unwrap();
    }
    Ok(())
}

pub fn playersneak() -> Result<String, String> {
    let mut out = String::new();
    let mut rand = RandAbstract::new(Random::new(42));
    let mut p = LocalPlayer::new(
        &mut rand,
        LocalPlayerSpawn { x: 8280, y: 11670, z: 0, descriptor: Some(SurvivorDesc::default()), last_stand: false },
        &mut 0,
        |r| BareHandsIdentity::create_plain(r, 7, None),
        |_, _| Ok(HumanVisual::default()),
        |_, _| Ok(()),
    )?;

    p.sneaking = false;
    for (n, mask) in [0, 1, 1, 0, 3, 3, 0, 1, 5, 9, 0, 1, 0].into_iter().enumerate() {
        let input = LocalPlayerInput {
            crouch_button: mask & 1 != 0,
            run_button: mask & 2 != 0,
            sprint_button: mask & 4 != 0,
            aim_button: mask & 8 != 0,
            ..Default::default()
        };
        let pressed = p.update_sneak_key(input.crouch_button);
        let state = p.sample_input_state(input).map_err(|e| format!("KEY {n}: {e}"))?;
        writeln!(out, "KEY {n} {mask} {} {} {} {} {} {} {}", b(pressed), b(p.sneaking),
            b(p.get_variable_boolean("sneaking")), f(state.movement_rate), b(state.sprinting), b(state.aiming), b(state.charging)).unwrap();
    }

    for n in 0..24 {
        let sneak = if n < 16 { n & 1 != 0 } else { true };
        let wall = if n < 16 { n & 2 != 0 } else { n == 18 || n == 20 };
        let injury = if n < 16 { n & 4 != 0 } else { n != 22 };
        let run = if n < 16 { n & 8 != 0 } else { n == 19 };
        let sprint = matches!(n, 16..=18);
        let endurance = if n == 17 { 2 } else if n == 19 { 3 } else { 0 };
        // Like the original Java probe, isolate calculateWalkSpeed from the
        // world geometry query by injecting the near-wall flag directly.
        p.sneaking = sneak;
        p.near_wall_crouching = wall;
        p.running = run;
        p.sprinting = sprint;
        p.aiming = n == 20 || n == 22;
        p.moodles.moodles[MoodleType::Endurance as usize].level = endurance;
        p.body_damage.body_parts[15].have_bullet = injury;
        p.slow_factor = if n == 23 { 0.1 } else { 0.0 };
        let rates = MovementRateInputs {
            near_wall_crouching: wall,
            run_speed_modifier: if n == 21 { 0.85 } else { 1.0 },
            walk_speed_modifier: if n == 21 { 0.85 } else { 1.0 },
            ..Default::default()
        }.with_body(&p.body_damage).map_err(|e| format!("RATE {n} body: {e}"))?;
        p.update_movement_rates(&rates).map_err(|e| format!("RATE {n}: {e}"))?;
        writeln!(out, "RATE {n} {} {} {} {} {} {} {} {} {} {} {}",
            b(p.get_variable_boolean("sneaking")), b(p.get_variable_boolean("nearWallCrouching")),
            b(p.is_running()), b(p.is_sprinting()), f(p.get_variable_float("WalkSpeed", 0.0)),
            f(p.get_variable_float("RunSpeed", 0.0)), f(p.get_variable_float("WalkInjury", 0.0)),
            f(p.idle_speed), f(p.get_variable_float("sneakLimpSpeedScale", 0.0)),
            f(p.get_variable_float("StrafeSpeed", 0.0)), f(p.full_speed_mod)).unwrap();
    }
    grid(&mut out, &mut p)?;
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playersneak") if a.len() == 3 => playersneak(),
        _ => return None,
    })
}
