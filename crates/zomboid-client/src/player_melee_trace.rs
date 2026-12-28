//! Real installed-map and weapon-script combat integration regression.
use crate::desktop_player::DesktopPlayer;
use std::path::Path;
use zomboid_engine::zombie::{
    characters::{stats::CharacterStat, worn_items::body_locations::BodyLocationGroup},
    iso::{iso_directions::IsoDirections, vector2::Vector2},
    lua::inventory_ui::EquipmentAction,
};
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
                    let x = p.x + dir.dx() as f32 * 0.95 * sign;
                    let y = p.y + dir.dy() as f32 * 0.95 * sign;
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
    let (spawn, dir) = fixture.ok_or_else(|| anyhow::anyhow!("no clear standing melee fixture"))?;
    let mut p = DesktopPlayer::new(root, scene, spawn, clock).map_err(anyhow::Error::msg)?;
    p.seed_equipment_demo(scene, clock)
        .map_err(anyhow::Error::msg)?;
    let group = BodyLocationGroup::new("Human").map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let aim = Vector2::new(dir.dx() as f32, dir.dy() as f32);
    p.controller
        .player
        .base
        .set_forward_iso_direction(dir)
        .map_err(anyhow::Error::msg)?;
    let mut zombies = [-1.0, 1.0].map(|sign| {
        Zombie::new(
            spawn.x + aim.x * 0.95 * sign,
            spawn.y + aim.y * 0.95 * sign,
            0,
            0.0,
        )
    });
    for z in &mut zombies {
        z.pending_move = Some([0.0, 0.0]);
    }
    for (name, equip) in [
        ("Base.Hammer", EquipmentAction::Primary),
        ("Base.Crowbar", EquipmentAction::Both),
    ] {
        let inv = &p.controller.player.inventory;
        let handle = inv.containers()[inv.root]
            .items
            .iter()
            .copied()
            .find(|&i| inv.items()[i].full_type == name)
            .ok_or_else(|| anyhow::anyhow!("no {name}"))?;
        p.complete_equipment(scene, clock, &group, handle, equip)
            .map_err(anyhow::Error::msg)?;
        let before = zombies[1].combat_health;
        let endurance = p.controller.player.stats.get(CharacterStat::Endurance);
        let mut clips = std::collections::BTreeSet::new();
        let mut contacted = false;
        for tick in 0..200 {
            p.tick_with_combat(
                scene,
                [false; 4],
                false,
                false,
                false,
                Some(aim),
                false,
                tick == 45,
                clock,
                &mut zombies,
                |_, _| {},
            )
            .map_err(|e| anyhow::anyhow!("{name} tick {tick}: {e}"))?;
            clips.extend(p.controller.active_melee_animations());
            contacted |= zombies[1].combat_health != before;
            if contacted && !p.controller.melee_active() && !zombies[1].combat_reacting {
                break;
            }
            for z in &mut zombies {
                z.pending_move = Some([0.0, 0.0]);
            }
        }
        anyhow::ensure!(contacted, "{name} did not hit: {clips:?}");
        anyhow::ensure!(zombies[0].combat_health.is_none(), "rear target hit");
        anyhow::ensure!(
            !clips.is_empty() && !p.controller.melee_active(),
            "missing attack or recovery {clips:?}"
        );
        let after = zombies[1].combat_health.unwrap();
        anyhow::ensure!(after < before.unwrap_or(2.1), "health did not decrease");
        println!("MELEE OK {name}: {before:?} -> {after}, clips={clips:?}, prone={}, dead={}, endurance={endurance} -> {}",zombies[1].combat_prone,zombies[1].combat_dead,p.controller.player.stats.get(CharacterStat::Endurance));
    }
    // Repeated live attacks against one persistent native actor. Reposition
    // the diagnostic marker only between attacks, not during a native reaction.
    let mut saw_prone = false;
    let mut attacks = 0;
    for tick in 0..3600 {
        if !zombies[1].combat_dead
            && !zombies[1].combat_reacting
            && !p.controller.melee_active()
            && p.controller.melee_delay() == 0.0
        {
            let pos = p.position();
            zombies[1].x = pos.x + aim.x * 0.95;
            zombies[1].y = pos.y + aim.y * 0.95;
        }
        let before = zombies[1].combat_health;
        p.tick_with_combat(
            scene,
            [false; 4],
            false,
            false,
            false,
            Some(aim),
            false,
            !zombies[1].combat_dead,
            clock,
            &mut zombies,
            |_, _| {},
        )
        .map_err(|e| anyhow::anyhow!("repeated melee tick {tick}: {e}"))?;
        saw_prone |= zombies[1].combat_prone;
        if zombies[1].combat_health != before {
            attacks += 1;
        }
        if zombies[1].combat_dead && !zombies[1].combat_reacting {
            break;
        }
        for z in &mut zombies {
            z.pending_move = Some([0.0, 0.0]);
        }
    }
    anyhow::ensure!(
        zombies[1].combat_dead && !zombies[1].combat_reacting && attacks > 0,
        "native death or recovery not completed"
    );
    anyhow::ensure!(
        zombies[0].combat_health.is_none(),
        "rear target was hit by repeated swing"
    );
    println!(
        "MELEE DEATH OK {attacks} contacts, knockdown observed={saw_prone}, health={:?}",
        zombies[1].combat_health
    );
    // Isolated new stock cutting inventory and moving strike fixture. Keep
    // the previous seeded hammer/crowbar regression unchanged.
    for name in ["Base.HuntingKnife", "Base.MeatCleaver", "Base.Machete"] {
        let mut p = DesktopPlayer::new(root, scene, spawn, clock).map_err(anyhow::Error::msg)?;
        p.seed_cutting_demo(scene, clock)
            .map_err(anyhow::Error::msg)?;
        let inv = &p.controller.player.inventory;
        let handle = inv.containers()[inv.root]
            .items
            .iter()
            .copied()
            .find(|&i| inv.items()[i].full_type == name)
            .ok_or_else(|| anyhow::anyhow!("missing cutting weapon {name}"))?;
        p.complete_equipment(scene, clock, &group, handle, EquipmentAction::Primary)
            .map_err(anyhow::Error::msg)?;
        let pos = p.position();
        let mut targets = [Zombie::new(
            pos.x + aim.x * 0.79,
            pos.y + aim.y * 0.79,
            0,
            0.0,
        )];
        let approach = match dir {
            IsoDirections::N => [true, false, false, true],
            IsoDirections::S => [false, true, true, false],
            IsoDirections::E => [false, true, false, true],
            _ => [true, false, true, false],
        };
        let mut clips = std::collections::BTreeSet::new();
        let mut motion = 0.0;
        for tick in 0..200 {
            targets[0].pending_move = Some([0.0, 0.0]);
            let before = p.position();
            let active = p.controller.melee_active();
            let keys = if name == "Base.HuntingKnife" && (45..53).contains(&tick) {
                approach
            } else {
                [false; 4]
            };
            let mut aim_now = Vector2::new(targets[0].x - before.x, targets[0].y - before.y);
            aim_now.normalize();
            p.tick_with_combat(
                scene,
                keys,
                false,
                false,
                false,
                Some(aim_now),
                false,
                tick == 45,
                clock,
                &mut targets,
                |_, _| {},
            )
            .map_err(|e| anyhow::anyhow!("{name} cutting tick {tick}: {e}"))?;
            let after = p.position();
            if active {
                motion += ((after.x - before.x).powi(2) + (after.y - before.y).powi(2)).sqrt();
            }
            clips.extend(p.controller.active_melee_animations());
            if targets[0].combat_health.is_some() && !p.controller.melee_active() {
                break;
            }
        }
        anyhow::ensure!(
            targets[0].combat_health.is_some() && !clips.is_empty(),
            "{name} did not hit: {clips:?}, motion={motion}, pos=({},{}), target=({},{})",
            p.position().x,
            p.position().y,
            targets[0].x,
            targets[0].y
        );
        if name == "Base.HuntingKnife" {
            anyhow::ensure!(motion > 0.0, "moving stab had no resolved displacement");
        }
        println!(
            "CUTTING OK {name}: health={:?}, motion={motion}, clips={clips:?}",
            targets[0].combat_health
        );
    }
    DesktopPlayer::trace_stomp(root, scene, spawn, dir, clock).map_err(anyhow::Error::msg)?;
    Ok(())
}
