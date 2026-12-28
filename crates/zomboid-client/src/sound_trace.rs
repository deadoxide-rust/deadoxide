//! `--sound-trace`: a headless run that opens and closes a door, sets a house alarm off, makes thunder and lets the power
//! grid fail, so that `--sound-log` / `--sound-wav` show the sounds of each. A diagnostic of the wiring; what is played
//! when is proven by the oracle cases `soundemitter` and `metasounds`.

use std::path::Path;
use std::time::Duration;

use zomboid_engine::zombie::iso::weather::thunder_storm::ThunderEvent;
use zomboid_scene::scene::{DoorTarget, Scene};
use zomboid_scene::sim::{GameClock, World};

use crate::desktop_player::{player_sound, DesktopPlayer};

fn run(
    p: &mut DesktopPlayer,
    scene: &mut Scene,
    world: &mut World,
    ticks: u32,
) -> Result<(), String> {
    for _ in 0..ticks {
        p.tick_with_combat(
            scene,
            [false; 4],
            false,
            false,
            false,
            None,
            false,
            false,
            world.clock.as_ref(),
            &mut world.zombies,
            |_, _| {},
        )?;
        p.disarm_buildings(scene);
        std::thread::sleep(Duration::from_millis(33));
    }
    Ok(())
}

/// The nearest door that opens, and its building
fn door(scene: &Scene, at: (i32, i32, i32)) -> Option<DoorTarget> {
    let mut squares: Vec<_> = (-30..=30)
        .flat_map(|x| (-30..=30).map(move |y| (x, y)))
        .collect();
    squares.sort_by_key(|(x, y)| x * x + y * y);
    squares.into_iter().find_map(|(x, y)| {
        (0..12).find_map(|i| {
            scene
                .context_door_approaches((at.0 + x, at.1 + y, at.2), i, &[])
                .into_iter()
                .find(|t| t.sounds() == ["Open"])
        })
    })
}

pub fn sound_trace(
    root: &Path,
    scene: &mut Scene,
    world: &mut World,
    save: Option<&Path>,
) -> Result<(), String> {
    let mut p = DesktopPlayer::new(root, scene, world.player, world.clock.as_ref())?;
    p.init_live_zombies(scene, &mut world.zombies, world.clock.as_ref(), save)?;
    run(&mut p, scene, world, 30)?;
    let at = (
        world.player.x.floor() as i32,
        world.player.y.floor() as i32,
        world.player.z,
    );

    let target = door(scene, at).ok_or("no door that opens near the player")?;
    for _ in 0..2 {
        let target = scene
            .context_door_approaches(target.square, target.object_index, &[])
            .into_iter()
            .next()
            .ok_or("the door is gone")?;
        println!("SOUND door {:?} {:?}", target.square, target.sounds());
        let result = scene.toggle_door(target);
        player_sound::door(scene, target, &result);
        result?;
        run(&mut p, scene, world, 30)?;
    }

    let st = scene.state.as_mut().ok_or("no world")?;
    let grid = &mut st.world.meta_grid;
    let building = grid
        .get_associated_building_at(target.square.0, target.square.1)
        .ok_or("the door has no building")?;
    let def = &mut grid.building_defs[building.0 as usize];
    (def.alarmed, def.alarm_decay) = (true, 0);
    let room = *def.rooms.first().ok_or("the building has no room")?;
    println!("SOUND alarm of the building at {} {}", def.x, def.y);
    p.set_alarm_off(room);
    run(&mut p, scene, world, 60)?;
    let st = scene.state.as_ref().ok_or("no world")?;
    if st.world.meta_grid.building(building).alarmed {
        return Err("the alarm did not go off".into());
    }

    println!("SOUND thunder");
    p.thunder(ThunderEvent {
        event_x: at.0 + 200,
        event_y: at.1,
        do_lightning: true,
        do_rumble: true,
        do_strike: true,
    })?;
    run(&mut p, scene, world, 90)?;

    println!("SOUND power cut");
    let clock: &mut GameClock = world.clock.as_mut().ok_or("no clock")?;
    clock.nights_survived += 1000;
    run(&mut p, scene, world, 60)
}
