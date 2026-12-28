//! `pz-dump modellights <root> <save> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY> <walk file>
//! <scenario file>`: what tests/original_probe/ModelLightsProbe.java prints for the original
//! `ModelInstance.PlayerData.updateLights`, from `zombie::core::skinnedmodel::model::model_instance` over the same squares
//! of the save's window (outside flag, room, the square above) and the scripted vertex colours and result lights of
//! tests/model_lights_scenarios.txt.
use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::zombie::core::math::pz_math::fastfloor;
use zomboid_engine::zombie::core::skinnedmodel::model::model_instance::{
    LightsCharacter, PlayerData, ResultLight, SquareLights,
};
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use zomboid_engine::zombie::iso::vector2::Vector2;

use super::chunkload as chunkload_dump;
use crate::common::ChunkGrid;

fn h(f: f32) -> String {
    format!("{:x}", f.to_bits())
}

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

pub fn modellights(root: &Path, save: &Path, args: &[String]) -> Result<String, String> {
    let walk = read_walk(Path::new(&args[7]))?;
    let scenarios = std::fs::read_to_string(&args[8]).map_err(|e| format!("{}: {e}", args[8]))?;
    let n: Vec<i32> = args[..7]
        .iter()
        .map(|s| s.parse::<i32>().map_err(|e| format!("{s}: {e}")))
        .collect::<Result<_, _>>()?;
    let (xa, ya, width) = (n[0], n[1], n[2]);
    let built = chunkload_dump::build(root, save, &args[..7])?;
    let (wx0, wy0) = (fastfloor(xa as f32 / 8.0), fastfloor(ya as f32 / 8.0));
    let mut all = Vec::new();
    for c in built.placed.iter().filter(|c| {
        let x = c.wx - wx0 + width / 2;
        let y = c.wy - wy0 + width / 2;
        x >= 0 && y >= 0 && x < width && y < width
    }) {
        for z in c.get_min_level()..=c.get_max_level() {
            for s in c.get_squares_for_level(z).iter().flatten() {
                all.push(&**s);
            }
        }
    }
    let grid = ChunkGrid(all.iter().map(|s| ((s.x, s.y, s.z), *s)).collect());
    let mut out = String::new();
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
        let fl = |s: &str| s.parse::<f32>().map_err(|e| format!("{line}: {e}"));
        let int = |s: &str| s.parse::<i32>().map_err(|e| format!("{line}: {e}"));
        let x = pos.x + fl(w[2])?;
        let y = pos.y + fl(w[3])?;
        let z = pos.z + fl(w[4])?;
        let torch = fl(w[5])?;
        let time = GameTime {
            multiplier: fl(w[6])?,
            ..Default::default()
        };
        let multiplier = time.get_multiplier();
        // IsoGameCharacter.setForwardDirection normalizes the vector
        let mut forward = Vector2::new(pos.fx, pos.fy);
        forward.normalize();
        let sq = grid
            .get_grid_square(fastfloor(x), fastfloor(y), fastfloor(z))
            .ok_or_else(|| format!("{line}: no square"))?;
        let above_sq = grid.get_grid_square(fastfloor(x), fastfloor(y), fastfloor(z) + 1);
        let mut here = SquareLights {
            outside: sq.has(IsoFlagType::exterior),
            room: sq.room.is_some().then(Vec::new),
            ..Default::default()
        };
        let mut up = SquareLights::default();
        let _ = writeln!(
            out,
            "S\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            w[0],
            i32::from(here.outside),
            i32::from(here.room.is_some()),
            i32::from(above_sq.is_some()),
            h(x),
            h(y),
            h(z),
            h(forward.x),
            h(forward.y),
            h(multiplier),
            h(torch)
        );
        let mut data: Option<PlayerData> = None;
        let mut phase = -1i32;
        let mut frames = 0;
        let mut lights = Vec::new();
        let (mut hv, mut uv) = ([0i32; 4], [0i32; 4]);
        let (mut run_hv, mut run_uv) = ([0i32; 4], [0i32; 4]);
        for i in 1..=parts.len() {
            let l: Vec<&str> = match parts.get(i) {
                Some(p) => p.split_whitespace().collect(),
                None => vec!["P", "0"],
            };
            match l[0] {
                "V" | "U" => {
                    let v = if l[0] == "V" { &mut hv } else { &mut uv };
                    for k in 0..4 {
                        v[k] = int(l[k + 1])?;
                    }
                }
                "RL" => {
                    if let Some(ids) = here.room.as_mut() {
                        ids.push(int(l[1])?);
                    }
                }
                "L" => lights.push(ResultLight {
                    id: int(l[1])?,
                    x: int(l[2])?,
                    y: int(l[3])?,
                    z: int(l[4])?,
                    radius: int(l[5])?,
                    r: fl(l[6])?,
                    g: fl(l[7])?,
                    b: fl(l[8])?,
                    flags: int(l[9])?,
                }),
                "P" => {
                    if phase >= 0 {
                        here.lights.clone_from(&lights);
                        here.verts = run_hv;
                        up.verts = run_uv;
                        let character = LightsCharacter {
                            x,
                            y,
                            z,
                            forward_x: forward.x,
                            forward_y: forward.y,
                            torch_strength: torch,
                            player_index: Some(0),
                            square: Some(&here),
                            above: above_sq.map(|_| &up),
                        };
                        for f in 0..frames {
                            let never_done = data.is_none();
                            let d = data.get_or_insert_with(PlayerData::default);
                            d.update_lights(&character, never_done, multiplier);
                            let [ax, ay, az] = d.current_ambient;
                            let _ = write!(
                                out,
                                "F\t{}\t{phase}\t{f}\t{}\t{}\t{}\t|",
                                w[0],
                                h(ax),
                                h(ay),
                                h(az)
                            );
                            for e in &d.effect_lights_main {
                                let _ = write!(
                                    out,
                                    "\t{} {} {} {} {} {} {}",
                                    h(e.x),
                                    h(e.y),
                                    h(e.z),
                                    h(e.r),
                                    h(e.g),
                                    h(e.b),
                                    e.radius
                                );
                            }
                            out.push('\n');
                        }
                    }
                    phase += 1;
                    frames = int(l[1])?;
                    run_hv = hv;
                    run_uv = uv;
                    lights.clear();
                }
                _ => return Err(format!("{line}: unknown entry {}", l[0])),
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("modellights") if a.len() == 13 => {
            modellights(Path::new(&a[2]), Path::new(&a[3]), &a[4..])
        }
        _ => return None,
    })
}
