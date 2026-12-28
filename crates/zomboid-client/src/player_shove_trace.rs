//! Original root shove event on a real resident-map fixture.
use crate::desktop_player::DesktopPlayer;
use std::path::Path;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_scene::{
    scene::{Mover, Scene},
    sim::{GameClock, Player, Zombie},
};

pub fn run(root: &Path, scene: &Scene, clock: Option<&GameClock>) -> anyhow::Result<()> {
    let st = scene
        .state
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("no resident map"))?;
    let mut fixture = None;
    'find: for ch in &st.chunks {
        for i in 0..64 {
            let Some(sq) = ch.get_grid_square(i % 8, i / 8, 0) else {
                continue;
            };
            if sq.get_floor(&st.world.sprites).is_none()
                || sq.has_stairs()
                || scene.collision.blocked(sq.x, sq.y, sq.z)
            {
                continue;
            }
            if !scene
                .player_terrain((sq.x, sq.y, sq.z))
                .is_some_and(|t| !t.in_trees)
            {
                continue;
            }
            let p = Mover {
                x: sq.x as f32 + 0.5,
                y: sq.y as f32 + 0.5,
                z: 0.0,
            };
            for dir in [
                IsoDirections::N,
                IsoDirections::S,
                IsoDirections::E,
                IsoDirections::W,
            ] {
                if [-1.0, 1.0].iter().all(|sign| {
                    let x = p.x + dir.dx() as f32 * 0.85 * sign;
                    let y = p.y + dir.dy() as f32 * 0.85 * sign;
                    !scene
                        .collision
                        .blocked(x.floor() as i32, y.floor() as i32, 0)
                        && scene.ordinary_shove_path(p, Mover { x, y, z: 0.0 })
                }) {
                    fixture = Some((
                        Player {
                            x: p.x,
                            y: p.y,
                            z: 0,
                        },
                        dir,
                    ));
                    break 'find;
                }
            }
        }
    }
    let (p, dir) = fixture.ok_or_else(|| anyhow::anyhow!("no clear standing shove fixture"))?;
    let mut player = DesktopPlayer::new(root, scene, p, clock).map_err(anyhow::Error::msg)?;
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
    let p = player.position();
    let mut zombies = [-1.0, 1.0].map(|sign| {
        let mut z = Zombie::new(
            p.x + dir.dx() as f32 * 0.85 * sign,
            p.y + dir.dy() as f32 * 0.85 * sign,
            0,
            0.0,
        );
        z.pending_move = Some([0.0, 0.0]);
        z
    });
    let endurance_before = player
        .controller
        .player
        .stats
        .get(zomboid_engine::zombie::characters::stats::CharacterStat::Endurance);
    let mut saw_clip = false;
    let mut saw_delay = false;
    for tick in 0..150 {
        player
            .tick_with_melee(
                scene,
                [false; 4],
                false,
                false,
                false,
                None,
                tick == 0,
                clock,
                &mut zombies,
                |_, _| {},
            )
            .map_err(|e| anyhow::anyhow!("shove tick {tick}: {e}"))?;
        saw_clip |= player
            .controller
            .active_root_animations()
            .iter()
            .any(|a| a == "Bob_Shove");
        saw_delay |= player.controller.melee_delay() > 0.0;
    }
    anyhow::ensure!(
        saw_clip && saw_delay && player.controller.action_state() == "idle",
        "shove animation or recovery incomplete"
    );
    anyhow::ensure!(
        zombies[0].last_shove.is_none(),
        "target behind player was hit"
    );
    let hit = zombies[1]
        .last_shove
        .ok_or_else(|| anyhow::anyhow!("no contact on front target"))?;
    anyhow::ensure!(hit.hit_force > 0.0, "zero force on front target");
    println!(
        "SHOVE OK at ({},{}): {:?}, final state {}",
        p.x,
        p.y,
        hit,
        player.controller.action_state()
    );
    // Keep pressing for several complete cycles; the real cooldown must
    // allow repeated attacks. Refresh the marker fixture between cycles so
    // this trace does not pretend to simulate original knockdown recovery.
    let mut noncritical = false;
    let mut contact_count = 0;
    for tick in 0..240 {
        if player.controller.action_state() == "idle" && player.controller.melee_delay() == 0.0 {
            let p = player.position();
            zombies[1] = Zombie::new(
                p.x + dir.dx() as f32 * 0.85,
                p.y + dir.dy() as f32 * 0.85,
                0,
                0.0,
            );
            zombies[1].pending_move = Some([0.0, 0.0]);
        }
        let before = zombies[1].last_shove;
        player
            .tick_with_melee(
                scene,
                [false; 4],
                false,
                false,
                false,
                None,
                true,
                clock,
                &mut zombies,
                |_, _| {},
            )
            .map_err(|e| anyhow::anyhow!("held shove tick {tick}: {e}"))?;
        if before.is_none() {
            if let Some(hit) = zombies[1].last_shove {
                contact_count += 1;
                if !hit.knocked_down {
                    anyhow::ensure!(
                        zombies[1].stagger_delay >= 20.0
                            && zombies[1].pending_move == Some([0.0, 0.0]),
                        "noncritical marker pause not applied"
                    );
                    noncritical = true;
                }
            }
        }
    }
    anyhow::ensure!(
        contact_count >= 2 && noncritical,
        "held-input repeat/noncritical contact not observed"
    );
    let endurance_after = player
        .controller
        .player
        .stats
        .get(zomboid_engine::zombie::characters::stats::CharacterStat::Endurance);
    println!("SHOVE HELD OK {contact_count} contacts, noncritical stagger observed, endurance {endurance_before} -> {endurance_after}");
    Ok(())
}
