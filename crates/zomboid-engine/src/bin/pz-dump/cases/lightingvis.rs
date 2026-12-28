//! `pz-dump lightingvis <root> <save> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY> <walk file>`:
//! what tests/original_probe/LightingVisProbe.java prints for the ORIGINAL `Lighting64.dll` driven by the original
//! `LightingJNI`, from the port (`lighting_jni` feed + `lighting_native` vision pass): the visibility flags (seen 1,
//! canSee 2, couldSee 4) of the squares around a player walking tests/cutaway_walk.txt, over the chunk window of
//! `chunkload`. The saved `vis` bytes are the squares' seen state (the probe loads the chunks like a client).
use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::java::float_to_string as f2s;
use zomboid_engine::zombie::characters::moodles::moodles::Moodles;
use zomboid_engine::zombie::characters::stats::{CharacterStat, Stats};
use zomboid_engine::zombie::characters::traits::character_traits::CharacterTraits;
use zomboid_engine::zombie::core::math::pz_math::fastfloor;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
use zomboid_engine::zombie::iso::lighting_jni::{
    calculate_vision_cone, feed_square, get_detection_range, get_effective_fatigue, update_player, PlayerVisionFacts,
    VisionLerp,
};
use zomboid_engine::zombie::iso::vector2::Vector2;
use zomboid_engine::zombie::scripting::objects::moodle_type::MoodleType;
use zomboid_engine::zombie::scripting::objects::resource_location::ResourceLocation;
use zomboid_engine::zombie::iso::lighting_native::{LightingState, LEVEL_OFFSET};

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

/// One line of tests/lighting_vis_players.txt.
struct Scenario {
    name: String,
    pos: String,
    fatigue: f32,
    intoxication: f32,
    drunk: i32,
    panic: i32,
    traits: Vec<String>,
    day: f32,
    here: [f32; 3],
    ahead: [f32; 3],
}

fn read_scenarios(file: &Path) -> Result<Vec<Scenario>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut l = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let w: Vec<&str> = line.split_whitespace().collect();
        let f = |s: &str| s.parse::<f32>().map_err(|e| format!("{line}: {e}"));
        let rgb = |s: &str| -> Result<[f32; 3], String> {
            let v: Vec<f32> = s.split(',').map(f).collect::<Result<_, _>>()?;
            Ok([v[0], v[1], v[2]])
        };
        l.push(Scenario {
            name: w[0].to_string(),
            pos: w[1].to_string(),
            fatigue: f(w[2])?,
            intoxication: f(w[3])?,
            drunk: w[4].parse().map_err(|e| format!("{line}: {e}"))?,
            panic: w[5].parse().map_err(|e| format!("{line}: {e}"))?,
            traits: w[6].split(',').map(str::to_string).collect(),
            day: f(w[7])?,
            here: rgb(w[8])?,
            ahead: rgb(w[9])?,
        });
    }
    Ok(l)
}

pub fn lightingvis(root: &Path, save: &Path, args: &[String]) -> Result<String, String> {
    let walk = read_walk(Path::new(&args[7]))?;
    let scenarios = read_scenarios(Path::new(&args[8]))?;
    let n: Vec<i32> = args[..7]
        .iter()
        .map(|s| s.parse::<i32>().map_err(|e| format!("{s}: {e}")))
        .collect::<Result<_, _>>()?;
    let (xa, ya, width) = (n[0], n[1], n[2]);
    let built = chunkload_dump::build(root, save, &args[..7])?;
    let (wx0, wy0) = (fastfloor(xa as f32 / 8.0), fastfloor(ya as f32 / 8.0));
    // the chunks of the window (IsoChunkMap.chunksSwap placement of the probe): the ones the cell can see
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
    // LightingJNI.updateChunk of every loaded chunk, in placement order: levels ascending, y then x
    for c in &loaded {
        for z in c.get_min_level()..=c.get_max_level() {
            for s in c.get_squares_for_level(z).iter().flatten() {
                st.set_square(feed_square(&built.sprites, &built.alias, &grid, s, player));
            }
        }
    }
    let seen_fed = all.iter().filter(|s| s.save.as_ref().is_some_and(|v| v.vis & 1 != 0)).count();
    let mut out = String::new();
    let _ = writeln!(out, "H\t{}\t{wx0}\t{wy0}\t{seen_fed}\t{}", built.placed.len(), all.len());
    let radius = 12;
    for pos in &walk {
        let len = ((pos.fx * pos.fx + pos.fy * pos.fy) as f64).sqrt() as f32;
        let (lx, ly) = if len == 0.0 { (0.0, 0.0) } else { (pos.fx / len, pos.fy / len) };
        let p = &mut st.player;
        p.x = pos.x;
        p.y = pos.y;
        p.z = pos.z + LEVEL_OFFSET as f32;
        p.look_x = lx;
        p.look_y = ly;
        p.see_all = false;
        p.reanimated = false;
        p.fatigue = 0.0;
        p.perception_distance = 3.5;
        p.cone = (144.0f32 - 180.0) / 180.0;
        st.update(true);
        let _ = writeln!(out, "P\t{}\t{:?}\t{:?}\t{:?}\t{:?}\t{:?}", pos.name, pos.x, pos.y, pos.z, pos.fx, pos.fy);
        let (px, py) = (fastfloor(pos.x), fastfloor(pos.y));
        for z in 0..=3 {
            for y in py - radius..=py + radius {
                for x in px - radius..=px + radius {
                    if grid.get_grid_square(x, y, z).is_none() {
                        continue;
                    }
                    let Some(f) = st.vis_flags(x, y, z + LEVEL_OFFSET) else {
                        continue;
                    };
                    let _ = writeln!(out, "Q\t{x}\t{y}\t{z}\t{}\t{}{}{}", f & 7, f & 1, (f >> 1) & 1, (f >> 2) & 1);
                }
            }
        }
    }
    // second half: LightingJNI.updatePlayer over player state (the probe's `S` lines and the squares around)
    let mut lerp = VisionLerp::default();
    for sc in &scenarios {
        let Some(pos) = walk.iter().rev().find(|q| q.name == sc.pos) else {
            return Err(format!("{}: no walk position {}", sc.name, sc.pos));
        };
        let mut stats = Stats::default();
        stats.set(CharacterStat::Fatigue, sc.fatigue);
        stats.set(CharacterStat::Intoxication, sc.intoxication);
        let mut moodles = Moodles::new();
        moodles.moodles[MoodleType::Drunk as usize].level = sc.drunk;
        moodles.moodles[MoodleType::Panic as usize].level = sc.panic;
        let mut traits = CharacterTraits::default();
        for t in sc.traits.iter().filter(|t| *t != "-") {
            traits.set(ResourceLocation::of(t)?, true);
        }
        let dir = IsoDirections::from_angle_xy(pos.fx, pos.fy);
        let (px, py, pz) = (fastfloor(pos.x), fastfloor(pos.y), fastfloor(pos.z));
        let here = grid.get_grid_square(px, py, pz);
        let ahead = here.and_then(|_| grid.get_grid_square(px + dir.dx(), py + dir.dy(), pz));
        let facts = PlayerVisionFacts {
            x: pos.x,
            y: pos.y,
            z: pos.z,
            look_angle: Vector2::new(pos.fx, pos.fy).get_direction(),
            stats: &stats,
            moodles: &moodles,
            traits: &traits,
            day_light_strength: sc.day,
            worn_vision_multiplier: 1.0,
            worn_hearing_multiplier: 1.0,
            vehicle: None,
            in_a_room: here.is_some_and(|s| s.room.is_some()),
            light_here: here.map(|_| sc.here),
            light_ahead: ahead.map(|_| sc.ahead),
            reanimated: false,
            ghost: false,
        };
        for _ in 0..120 {
            calculate_vision_cone(&facts, &mut lerp);
        }
        for pass in 0..3 {
            st.player = update_player(&facts, &mut lerp).player;
            st.update(pass == 0);
        }
        let look = {
            let mut v = Vector2::default();
            v.set_length_and_direction(facts.look_angle, 1.0);
            v
        };
        let cone = (lerp.vision_cone_lerp - 180.0) / 180.0;
        let _ = writeln!(
            out,
            "S\t{}\t{}\t{}\t{}\t{}\t{}\t{}\tnull\tfalse\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            sc.name,
            pos.name,
            f2s(pos.x),
            f2s(pos.y),
            f2s(pos.z + 32.0),
            f2s(look.x),
            f2s(look.y),
            sc.traits.iter().any(|t| t == "ShortSighted"),
            f2s(get_effective_fatigue(&stats)),
            f2s(get_detection_range(&stats, &traits, 1.0)),
            f2s(cone),
            dir.ordinal(),
            here.is_some(),
            ahead.is_some(),
            facts.in_a_room
        );
        for z in 0..=1 {
            for y in py - 6..=py + 6 {
                for x in px - 6..=px + 6 {
                    if grid.get_grid_square(x, y, z).is_none() {
                        continue;
                    }
                    let Some(f) = st.vis_flags(x, y, z + LEVEL_OFFSET) else {
                        continue;
                    };
                    let _ = writeln!(out, "Q\t{x}\t{y}\t{z}\t{}", f & 7);
                }
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("lightingvis") if a.len() == 13 => lightingvis(Path::new(&a[2]), Path::new(&a[3]), &a[4..]),
        _ => return None,
    })
}
