//! `pz-dump lightingcolor <root> <save> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY> <walk file>
//! <scenario file>`: what tests/original_probe/LightingColorProbe.java prints for the colour half of the ORIGINAL
//! `Lighting64.dll` driven by the original `LightingJNI`, from the port (`lighting_jni` feed + `lighting_native` vision
//! pass + `lighting_colour` colour pass): per scenario, `getSquareLighting` of the squares around the player after three
//! frames (the published bank is the second pass). The scenario lights are `LightingJNI.addLight` calls made before the
//! frames: they reach the lists from the second pass on (stateEndUpdate registers them in frame 1). The torches of
//! `lightingtorch` are `LightingJNI.updateTorch` calls made at the same place.
use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::java::float_to_string as f2s;
use zomboid_engine::zombie::characters::moodles::moodles::Moodles;
use zomboid_engine::zombie::characters::stats::Stats;
use zomboid_engine::zombie::characters::traits::character_traits::CharacterTraits;
use zomboid_engine::zombie::core::math::pz_math::fastfloor;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
use zomboid_engine::zombie::iso::lighting_colour::{colour_pass, GlobalLight, RoomLight, Torch};
use zomboid_engine::zombie::iso::lighting_jni::{
    feed_colour_inputs, feed_square, update_player, PlayerVisionFacts, VisionLerp,
};
use zomboid_engine::zombie::iso::lighting_native::{LightingState, LEVEL_OFFSET};
use zomboid_engine::zombie::iso::vector2::Vector2;

use super::chunkload as chunkload_dump;
use crate::common::ChunkGrid;

struct Pos {
    name: String,
    x: f32,
    y: f32,
    z: f32,
    fx: f32,
    fy: f32,
}

fn read_walk(file: &Path) -> Result<Vec<Pos>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut l = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let w: Vec<&str> = line.split_whitespace().collect();
        let f = |i: usize| w[i].parse::<f32>().map_err(|e| format!("{line}: {e}"));
        l.push(Pos {
            name: w[0].to_string(),
            x: f(1)?,
            y: f(2)?,
            z: f(3)?,
            fx: f(4)?,
            fy: f(5)?,
        });
    }
    Ok(l)
}

pub fn lightingcolor(root: &Path, save: &Path, args: &[String]) -> Result<String, String> {
    let walk = read_walk(Path::new(&args[7]))?;
    let scenarios = std::fs::read_to_string(&args[8]).map_err(|e| format!("{}: {e}", args[8]))?;
    let n: Vec<i32> = args[..7]
        .iter()
        .map(|s| s.parse::<i32>().map_err(|e| format!("{s}: {e}")))
        .collect::<Result<_, _>>()?;
    let (xa, ya, width) = (n[0], n[1], n[2]);
    let built = chunkload_dump::build(root, save, &args[..7])?;
    let (wx0, wy0) = (fastfloor(xa as f32 / 8.0), fastfloor(ya as f32 / 8.0));
    let loaded: Vec<&_> = built
        .placed
        .iter()
        .filter(|c| {
            let x = c.wx - wx0 + width / 2;
            let y = c.wy - wy0 + width / 2;
            x >= 0 && y >= 0 && x < width && y < width
        })
        .collect();
    let mut all = Vec::new();
    for c in &loaded {
        for z in c.get_min_level()..=c.get_max_level() {
            for s in c.get_squares_for_level(z).iter().flatten() {
                all.push(&**s);
            }
        }
    }
    let grid = ChunkGrid(all.iter().map(|s| ((s.x, s.y, s.z), *s)).collect());
    let player = 0usize;
    let mut st = LightingState::new(wx0 - width / 2, wy0 - width / 2, width);
    for c in &loaded {
        for z in c.get_min_level()..=c.get_max_level() {
            for s in c.get_squares_for_level(z).iter().flatten() {
                let mut v = feed_square(&built.sprites, &built.alias, &grid, s, player);
                v.colour = feed_colour_inputs(&built.sprites, &built.alias, &grid, s, 0);
                st.set_square(v);
            }
        }
    }
    let seen_fed = all
        .iter()
        .filter(|s| s.save.as_ref().is_some_and(|v| v.vis & 1 != 0))
        .count();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "H\t{}\t{wx0}\t{wy0}\t{seen_fed}\t{}",
        built.placed.len(),
        all.len()
    );
    let radius = 5;
    let mut lerp = VisionLerp::default();
    // the probe reuses one output array: the DLL writes only the lights that exist, the rest stays from the last call
    let mut arr = [0i32; 43];
    for line in scenarios.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split(';').collect();
        let w: Vec<&str> = parts[0].split_whitespace().collect();
        let pos = walk
            .iter()
            .rev()
            .find(|q| q.name == w[1])
            .ok_or_else(|| format!("no walk position {}", w[1]))?;
        let sky: i32 = w[9].parse().map_err(|e| format!("{line}: {e}"))?;
        let mut lights = Vec::new();
        let mut room_lights = Vec::new();
        let mut torches = Vec::new();
        for (i, p) in parts.iter().enumerate().skip(1) {
            let l: Vec<&str> = p.split_whitespace().collect();
            if l.first() == Some(&"L") {
                let int = |k: usize| l[k].parse::<i32>().map_err(|e| format!("{line}: {e}"));
                let fl = |k: usize| l[k].parse::<f32>().map_err(|e| format!("{line}: {e}"));
                lights.push(GlobalLight {
                    id: 1000 + i as i32,
                    x: int(1)?,
                    y: int(2)?,
                    z: int(3)? + LEVEL_OFFSET,
                    radius: int(4)?,
                    r: fl(5)?,
                    g: fl(6)?,
                    b: fl(7)?,
                    active: true,
                });
            }
            if l.first() == Some(&"T") {
                let fl = |k: usize| l[k].parse::<f32>().map_err(|e| format!("{line}: {e}"));
                torches.push(Torch {
                    id: 1000 + i as i32,
                    x: fl(1)?,
                    y: fl(2)?,
                    z: fl(3)? + LEVEL_OFFSET as f32,
                    r: fl(4)?,
                    g: fl(5)?,
                    b: fl(6)?,
                    angle_x: fl(7)?,
                    angle_y: fl(8)?,
                    dist: fl(9)?,
                    strength: fl(10)?,
                    cone: l[11] == "1",
                    dot: fl(12)?,
                    focusing: l[13].parse().map_err(|e| format!("{line}: {e}"))?,
                });
            }
            if l.first() == Some(&"R") {
                let int = |k: usize| l[k].parse::<i32>().map_err(|e| format!("{line}: {e}"));
                room_lights.push(RoomLight {
                    id: 1000 + i as i32,
                    x: int(1)?,
                    y: int(2)?,
                    z: int(3)? + LEVEL_OFFSET,
                    width: int(4)?,
                    height: int(5)?,
                    active: l[6] == "1",
                });
            }
        }
        let idx = line.find(w[2]).unwrap_or(0);
        let _ = writeln!(out, "S\t{}\t{}\t{}", w[0], pos.name, &line[idx..]);
        let stats = Stats::default();
        let moodles = Moodles::new();
        let traits = CharacterTraits::default();
        let (px, py, pz) = (fastfloor(pos.x), fastfloor(pos.y), fastfloor(pos.z));
        let here = grid.get_grid_square(px, py, pz);
        let facts = PlayerVisionFacts {
            x: pos.x,
            y: pos.y,
            z: pos.z,
            look_angle: Vector2::new(pos.fx, pos.fy).get_direction(),
            stats: &stats,
            moodles: &moodles,
            traits: &traits,
            // the headless probe's ClimateManager day light and the light info of the squares: both 0 (measured: with them
            // the vision of the colour oracle matches)
            day_light_strength: 0.0,
            worn_vision_multiplier: 1.0,
            worn_hearing_multiplier: 1.0,
            vehicle: None,
            in_a_room: here.is_some_and(|s| s.room.is_some()),
            light_here: Some([0.0; 3]),
            light_ahead: Some([0.0; 3]),
            reanimated: false,
            ghost: false,
        };
        for _ in 0..120 {
            zomboid_engine::zombie::iso::lighting_jni::calculate_vision_cone(&facts, &mut lerp);
        }
        let mut published = None;
        for pass in 0..3 {
            st.player = update_player(&facts, &mut lerp).player;
            st.update(pass == 0);
            // the lights are registered by stateEndUpdate of frame 1: pass 0 runs without them
            let active: &[GlobalLight] = if pass == 0 { &[] } else { &lights };
            let rooms: &[RoomLight] = if pass == 0 { &[] } else { &room_lights };
            let lit: &[Torch] = if pass == 0 { &[] } else { &torches };
            let r: std::collections::HashMap<_, _> =
                colour_pass(&st, active, rooms, lit, sky).collect();
            if pass == 1 {
                published = Some(r);
            }
        }
        let Some(published) = published else { continue };
        for z in 0..=1 {
            for y in py - radius..=py + radius {
                for x in px - radius..=px + radius {
                    if grid.get_grid_square(x, y, z).is_none() {
                        continue;
                    }
                    let Some(o) = published.get(&(x, y, z + LEVEL_OFFSET)) else {
                        continue;
                    };
                    let n = (o[13].clamp(0, 5)) as usize;
                    let n = (14 + 6 * n).min(arr.len());
                    arr[..n].copy_from_slice(&o[..n]);
                    let _ = writeln!(out, "A\t{x}\t{y}\t{z}\t{arr:?}");
                }
            }
        }
    }
    let _ = f2s;
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        // the vision-memory oracle: the same probe and code with other poses (tools/oracle.d/1730-lightingmemory.sh)
        // and the torches (tools/oracle.d/7520-lightingtorch.sh)
        Some("lightingcolor" | "lightingmemory" | "lightingtorch") if a.len() == 13 => {
            lightingcolor(Path::new(&a[2]), Path::new(&a[3]), &a[4..])
        }
        _ => return None,
    })
}
