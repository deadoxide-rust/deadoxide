//! Walk off a real resident floor edge, using the ordinary player mover,
//! original animation root motion and real lower-floor samples.
use crate::desktop_player::DesktopPlayer;
use std::path::Path;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_scene::{
    scene::Scene,
    sim::{GameClock, Player},
};

fn keys_for(dir: IsoDirections) -> [bool; 4] {
    match dir {
        IsoDirections::N => [true, false, false, true],
        IsoDirections::S => [false, true, true, false],
        IsoDirections::W => [true, false, true, false],
        IsoDirections::E => [false, true, false, true],
        _ => unreachable!("cardinal fixture"),
    }
}

pub fn run(root: &Path, scene: &Scene, clock: Option<&GameClock>) -> anyhow::Result<()> {
    let (start, dir, end, floor) = scene
        .find_fall_fixture()
        .ok_or_else(|| anyhow::anyhow!("no supported resident drop edge"))?;
    println!("FALL FIXTURE {start:?} {dir:?} -> {end:?} {floor:?}");
    let mut player = DesktopPlayer::new(
        root,
        scene,
        Player {
            x: start.x,
            y: start.y,
            z: start.z as i32,
        },
        clock,
    )
    .map_err(anyhow::Error::msg)?;
    player
        .controller
        .player
        .base
        .set_forward_iso_direction(dir)
        .map_err(anyhow::Error::msg)?;
    for _ in 0..45 {
        player
            .tick(scene, [false; 4], false, false, clock, |_, _| {})
            .map_err(anyhow::Error::msg)?;
    }
    let mut crossed = false;
    let mut saw_fall = false;
    let mut land = None;
    let mut clips = std::collections::BTreeSet::new();
    let mut last_z = start.z;
    let mut decreasing = false;
    for tick in 0..600 {
        let keys = if crossed { [false; 4] } else { keys_for(dir) };
        player
            .tick(scene, keys, false, false, clock, |_, _| {})
            .map_err(|e| anyhow::anyhow!("fall tick {tick}: {e}"))?;
        let pos = player.position();
        if !crossed && pos.x.floor() == end.x.floor() && pos.y.floor() == end.y.floor() {
            crossed = true;
            println!("FALL EDGE {tick}: {pos:?}");
        }
        if pos.z < last_z {
            decreasing = true;
        }
        last_z = pos.z;
        let state = player.controller.action_state();
        if state == "falling" && !saw_fall {
            println!(
                "FALL AIRBORNE {tick}: {pos:?}, {:?}",
                player.controller.active_root_animations()
            );
            saw_fall = true;
        }
        clips.extend(player.controller.active_root_animations());
        if let Some(impact) = player.controller.take_landing_impact() {
            println!("FALL LAND {tick}: {pos:?}, {impact:?}");
            land = Some(impact);
        }
        if land.is_some() && !player.controller.height_fall_active() && state == "idle" {
            break;
        }
        if player.controller.player.is_dead() && state == "onground" {
            break;
        }
    }
    anyhow::ensure!(
        crossed && decreasing && saw_fall && land.is_some(),
        "real floor drop did not complete"
    );
    anyhow::ensure!(
        player.position().z == floor.floor_z,
        "incorrect landing height {:?}",
        player.position()
    );
    anyhow::ensure!(
        player.controller.action_state() == "idle"
            || player.controller.player.is_dead() && player.controller.action_state() == "onground",
        "landing recovery incomplete"
    );
    println!(
        "FALL TRACE OK: {:?}, clips {clips:?}, health {}",
        player.position(),
        player.controller.player.body_damage.overall_body_health
    );
    Ok(())
}
