//! Headless traversal through actual resident map objects. No world mutation.
use crate::desktop_player::DesktopPlayer;
use anyhow::{anyhow, ensure, Result};
use std::path::Path;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_scene::{
    scene::{Mover, RopeTransition, Scene},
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

fn spawn(
    root: &Path,
    scene: &Scene,
    clock: Option<&GameClock>,
    pos: Mover,
    dir: IsoDirections,
) -> Result<DesktopPlayer> {
    let mut p = DesktopPlayer::new(
        root,
        scene,
        Player {
            x: pos.x,
            y: pos.y,
            z: pos.z as i32,
        },
        clock,
    )
    .map_err(anyhow::Error::msg)?;
    p.controller
        .player
        .base
        .set_forward_iso_direction(dir)
        .map_err(anyhow::Error::msg)?;
    for _ in 0..60 {
        p.tick(scene, [false; 4], false, false, clock, |_, _| {})
            .map_err(anyhow::Error::msg)?;
    }
    Ok(p)
}

pub fn run(root: &Path, scene: &Scene, clock: Option<&GameClock>) -> Result<()> {
    let (pos, dir, (start, end)) = scene
        .find_tall_wall_fixture()
        .ok_or_else(|| anyhow!("no supported resident tall wall"))?;
    let mut p = spawn(root, scene, clock, pos, dir)?;
    println!("WALL FIXTURE {start:?} -> {end:?}");
    p.update_context_key(scene, true, true)
        .map_err(anyhow::Error::msg)?;
    p.update_context_key(scene, false, true)
        .map_err(anyhow::Error::msg)?;
    let success = p
        .controller
        .tall_wall_success()
        .ok_or_else(|| anyhow!("context did not initiate tall wall"))?;
    let mut clips = std::collections::BTreeSet::new();
    let mut reached_end = false;
    for tick in 0..600 {
        p.tick(scene, [false; 4], false, false, clock, |_, _| {})
            .map_err(|e| anyhow!("wall tick {tick}: {e}"))?;
        clips.extend(p.controller.active_root_animations());
        reached_end |= p.collision.square() == Some(end);
        // The authored successful root motion can continue beyond the
        // destination square. Only collision *exemption* must stay within the
        // start/end span; movement beyond it uses ordinary scene collision.
        ensure!(
            reached_end || p.collision.square() == Some(start),
            "wall skipped destination tick={tick} pos={:?} square={:?}",
            p.position(),
            p.collision.square()
        );
        if let Some(ignore) = p.controller.collision_ignore_span() {
            ensure!(
                ignore == (start, end),
                "wall collision exemption escaped span: {ignore:?}"
            );
        }
        if !p.controller.fence_climb_pending_or_active() {
            break;
        }
    }
    ensure!(
        clips.contains("Bob_ClimbFence_Start")
            && clips.contains(if success {
                "Bob_ClimbFence_Success"
            } else {
                "Bob_ClimbFence_Fail"
            }),
        "wall outcome animation missing {clips:?}"
    );
    ensure!(
        !p.controller.fence_climb_pending_or_active()
            && p.controller.collision_ignore_span().is_none()
            && if success {
                reached_end && p.collision.square().is_some()
            } else {
                p.collision.square() == Some(start)
            },
        "wall outcome mismatch: success={success}, reached_end={reached_end}, final={:?}",
        p.position()
    );
    ensure!(
        !p.controller.player.ignore_movement,
        "wall finished but movement remained disabled"
    );
    let recovered = p.position();
    for tick in 0..15 {
        p.tick(
            scene,
            if success { keys_for(dir) } else { [false; 4] },
            false,
            false,
            clock,
            |_, _| {},
        )
        .map_err(|e| anyhow!("wall recovery tick {tick}: {e}"))?;
    }
    if success {
        let after = p.position();
        ensure!(
            (after.x - recovered.x).abs() + (after.y - recovered.y).abs() > 0.02,
            "wall recovered idle but movement remained stuck: {recovered:?} -> {after:?}"
        );
    }
    println!(
        "WALL TRACE OK success={success} {:?} {clips:?}",
        p.position()
    );

    let (pos, dir, (start, end)) = scene
        .find_low_fence_fixture()
        .ok_or_else(|| anyhow!("no supported resident low fence"))?;
    for sprint in [false, true] {
        let mut p = spawn(root, scene, clock, pos, dir)?;
        let mut active = false;
        let mut reached = false;
        let mut clips = std::collections::BTreeSet::new();
        for tick in 0..500 {
            p.tick(
                scene,
                if active { [false; 4] } else { keys_for(dir) },
                !active,
                !active && sprint,
                clock,
                |_, _| {},
            )
            .map_err(|e| anyhow!("vault sprint={sprint} tick {tick}: {e}"))?;
            active |= p.controller.fence_climb_pending_or_active();
            clips.extend(p.controller.active_root_animations());
            reached |= p.collision.square() == Some(end);
            // Root motion may continue beyond the destination after crossing;
            // only the state-owned collision exception must remain bounded.
            if let Some(span) = p.controller.collision_ignore_span() {
                ensure!(
                    span == (start, end),
                    "unexpected vault collision exception {span:?}"
                );
            }
            ensure!(
                reached || matches!(p.collision.square(),Some(s) if s==start),
                "vault skipped destination: {:?}",
                p.position()
            );
            if active
                && !p.controller.fence_climb_pending_or_active()
                && p.controller.action_state() == "idle"
            {
                break;
            }
        }
        let (ok, fail) = if sprint {
            ("Bob_ValultOver_Sprint", "Bob_ValultOver_SprintFail")
        } else {
            ("Bob_ValultOver_Run", "Bob_ValultOver_RunFail")
        };
        ensure!(
            active && (clips.contains(ok) || clips.contains(fail)),
            "vault did not start: {clips:?}"
        );
        ensure!(
            reached
                && !p.controller.fence_climb_pending_or_active()
                && p.controller.collision_ignore_span().is_none(),
            "vault did not finish"
        );
        println!(
            "VAULT TRACE OK sprint={sprint} {start:?} -> {end:?} {:?} {clips:?}",
            p.position()
        );
    }
    if let Some(target) = scene.find_rope_fixture() {
        let b = target.bottom;
        let mut p = spawn(
            root,
            scene,
            clock,
            Mover {
                x: b.0 as f32 + 0.5,
                y: b.1 as f32 + 0.5,
                z: b.2 as f32,
            },
            target.direction,
        )?;
        p.update_context_key(scene, true, true)
            .map_err(anyhow::Error::msg)?;
        p.update_context_key(scene, false, true)
            .map_err(anyhow::Error::msg)?;
        ensure!(
            p.controller.rope_pending_or_active(),
            "context did not initiate rope"
        );
        let span = scene
            .rope_transition_span(target, target.exit)
            .map_err(anyhow::Error::msg)?;
        let mut clips = std::collections::BTreeSet::new();
        for tick in 0..3000 {
            p.tick(scene, [false; 4], false, false, clock, |_, _| {})
                .map_err(|e| anyhow!("rope tick {tick}: {e}"))?;
            clips.extend(p.controller.active_root_animations());
            if !p.controller.rope_pending_or_active()
                && !p.controller.fence_climb_pending_or_active()
                && !p.controller.window_action_pending_or_active()
            {
                break;
            }
        }
        ensure!(
            clips.contains("Bob_ClimbRope") && p.collision.square() == Some(span.1),
            "rope ascent did not complete"
        );
        println!("ROPE ASCENT TRACE OK {target:?}");
        if matches!(
            target.exit,
            RopeTransition::Fence(_) | RopeTransition::Window(_)
        ) {
            p.controller
                .player
                .base
                .set_forward_iso_direction(target.direction.rot180())
                .map_err(anyhow::Error::msg)?;
            for _ in 0..60 {
                p.tick(scene, [false; 4], false, false, clock, |_, _| {})
                    .map_err(anyhow::Error::msg)?;
            }
            for _ in 0..40 {
                p.update_context_key(scene, true, true)
                    .map_err(anyhow::Error::msg)?;
            }
            p.update_context_key(scene, false, true)
                .map_err(anyhow::Error::msg)?;
            ensure!(
                p.controller.rope_pending_or_active(),
                "context did not initiate descent"
            );
            for tick in 0..3000 {
                p.tick(scene, [false; 4], false, false, clock, |_, _| {})
                    .map_err(|e| anyhow!("rope descent tick {tick}: {e}"))?;
                if !p.controller.rope_pending_or_active()
                    && !p.controller.fence_climb_pending_or_active()
                {
                    break;
                }
            }
            ensure!(
                p.collision.square() == Some(b),
                "rope descent did not complete"
            );
            println!("ROPE DESCENT TRACE OK {target:?}");
        }
    } else {
        println!("ROPE MAP TRACE SKIPPED: no admitted resident sheet-rope column");
    }
    println!("CLIMB TRACE OK");
    Ok(())
}
