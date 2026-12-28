//! `pz-dump cutaway <root> <save> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY> <walk file>`: what
//! tests/original_probe/CutawayProbe.java prints for the original FBORenderCutaways, from the port: the cutaway levels
//! of the chunk window `chunkload` loads (walls, sloped surfaces, orphan structures), then the frames of the player's walk
//! (points of interest, buildings to collapse, cutaway rooms, flagged squares, walls in range, dirty render levels).
//! The window is built the way the probe builds it: the chunks the World Streamer placed go into player 0's chunk map,
//! `checkAdjacentChunks` counts, every level's cutaway data is made, the player stands at each position of the walk, and
//! the visibility is all false (the headless server has no lighting).
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::zombie::core::math::pz_math::fastfloor;
use zomboid_engine::zombie::iso::fbo_render_chunk::fbo_render_cutaways::{
    CutawayWall, Env, FboRenderCutaways, FrameState, NothingVisible, PlayerInRange, PlayerState,
    Sq, MAX_HEIGHT,
};
use zomboid_engine::zombie::iso::fbo_render_chunk::fbo_render_levels::{x_to_screen, y_to_screen};
use zomboid_engine::zombie::iso::iso_cell::IsoCell;
use zomboid_engine::zombie::iso::iso_chunk_map::ChunkStatics;

use super::chunkload as chunkload_dump;

/// IsoCamera's time zero of the walk (CutawayProbe.T0)
const T0: i64 = 1_000_000;

struct Pos {
    name: String,
    x: f32,
    y: f32,
    z: f32,
    fx: f32,
    fy: f32,
    time: i64,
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
            time: T0 + w[6].parse::<i64>().map_err(|e| format!("{line}: {e}"))?,
        });
    }
    Ok(l)
}

fn b(v: bool) -> u8 {
    u8::from(v)
}

fn ids(l: &[i64]) -> String {
    if l.is_empty() {
        "-".into()
    } else {
        l.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
    }
}

fn wall(w: &CutawayWall) -> String {
    format!("{} {} {} {}", w.x1, w.y1, w.x2, w.y2)
}

fn range(r: &[PlayerInRange; 4]) -> String {
    r.iter().map(|p| p.initial()).collect()
}

fn mask(m: &[i32; 4]) -> String {
    format!("{:x},{:x},{:x},{:x}", m[0], m[1], m[2], m[3])
}

pub fn cutaway(root: &Path, save: &Path, args: &[String]) -> Result<String, String> {
    let walk = read_walk(Path::new(&args[7]))?;
    let n: Vec<i32> = args[..7]
        .iter()
        .map(|s| s.parse::<i32>().map_err(|e| format!("{s}: {e}")))
        .collect::<Result<_, _>>()?;
    let (xa, ya, width) = (n[0], n[1], n[2]);
    let built = chunkload_dump::build(root, save, &args[..7])?;
    let sm = &built.sprites;
    let alias = &built.alias;
    let meta = &built.meta;
    let mut st = ChunkStatics {
        chunk_grid_width: width,
        chunk_width_in_tiles: width * 8,
        world_xa: xa,
        world_ya: ya,
        ..ChunkStatics::default()
    };
    st.chunks = built.placed;
    let placed_count = st.chunks.len();
    let mut cell = IsoCell::new(0, 0, &st);
    let (wx0, wy0) = (fastfloor(xa as f32 / 8.0), fastfloor(ya as f32 / 8.0));
    {
        let cm = &mut cell.chunk_map[0];
        cm.ignore = false;
        cm.set_initial_pos(wx0, wy0);
        let mut swap = vec![None; (width * width) as usize];
        cm.chunks_swap_b = vec![None; (width * width) as usize];
        cm.read_buffer_a = true;
        for (i, c) in st.chunks.iter_mut().enumerate() {
            let x = c.wx - wx0 + width / 2;
            let y = c.wy - wy0 + width / 2;
            if x < 0 || y < 0 || x >= width || y >= width {
                continue;
            }
            swap[(width * y + x) as usize] = Some(i);
            c.loaded = true;
        }
        cm.chunks_swap_a = swap;
    }
    for p in cell.player_window_peeking_room_id.iter_mut() {
        *p = -1;
    }
    let vis = NothingVisible;
    let tile_scale = 2;
    let zoom = 1.0f32;
    let mut cut = FboRenderCutaways::new();
    let mut out = String::new();

    macro_rules! env {
        ($frame:expr, $players:expr, $time:expr) => {
            Env {
                st: &mut st,
                cell: &mut cell,
                meta,
                sm,
                alias,
                frame: $frame,
                players: $players,
                vis: &vis,
                current_time_millis: $time,
                fbo_render_chunk: true,
                tile_scale,
            }
        };
    }

    // IsoChunk.checkAdjacentChunks, per chunk in load order, with every chunk already in the map
    for i in 0..placed_count {
        let (wx, wy) = (st.chunks[i].wx, st.chunks[i].wy);
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx != 0 || dy != 0 {
                    let e = env!(FrameState::default(), [None; 4], 0);
                    if let Some(a) = e.chunk_at(0, wx + dx, wy + dy) {
                        st.chunks[a].adjacent_chunk_loaded_counter += 1;
                    }
                }
            }
        }
    }
    // ChunkLevelsData.recreateLevel of every level, in load order
    for i in 0..placed_count {
        let (zmin, zmax) = (st.chunks[i].get_min_level(), st.chunks[i].get_max_level());
        for z in zmin..=zmax {
            let mut e = env!(FrameState::default(), [None; 4], 0);
            cut.recreate_level(&mut e, i, z);
        }
    }

    let _ = writeln!(
        out,
        "H\t{tile_scale}\t{zoom:?}\t{placed_count}\t1\t{MAX_HEIGHT}"
    );

    // Phase A: the cutaway levels around the save's player, as built
    let mut area: Vec<usize> = (0..placed_count)
        .filter(|&i| (st.chunks[i].wx - wx0).abs() <= 2 && (st.chunks[i].wy - wy0).abs() <= 2)
        .collect();
    area.sort_by_key(|&i| (st.chunks[i].wy, st.chunks[i].wx));
    for &i in &area {
        let (wx, wy, zmin, zmax) = {
            let c = &st.chunks[i];
            (c.wx, c.wy, c.get_min_level(), c.get_max_level())
        };
        for z in zmin..=zmax {
            let d = cut.get_data_for_level(i, z).ok_or("level")?.clone();
            let os = &d.orphan_structures;
            let _ = writeln!(
                out,
                "L\t{wx}\t{wy}\t{z}\t{}\t{}\t{}\t{}\t{:x}\t{}\t{}\t{}{}{}{}",
                d.exterior_walls.len(),
                d.all_walls.len(),
                d.sloped_surfaces.len(),
                b(os.has_orphan_structures),
                os.is_orphan_structure_square,
                d.adjacent_chunk_loaded_counter,
                os.adjacent_chunk_loaded_counter,
                b(d.has_cutaway_north_walls_on_west_edge),
                b(d.has_cutaway_north_walls_on_east_edge),
                b(d.has_cutaway_west_walls_on_north_edge),
                b(d.has_cutaway_west_walls_on_south_edge)
            );
            for w in &d.exterior_walls {
                let _ = writeln!(out, "EW\t{}\t{}", wall(w), ids(&w.occluded_room_ids));
            }
            for w in &d.all_walls {
                let _ = writeln!(out, "AW\t{}\t{}", wall(w), ids(&w.occluded_room_ids));
            }
            for s in &d.sloped_surfaces {
                let _ = writeln!(out, "SS\t{}\t{}\t{}\t{}", s.x1, s.y1, s.x2, s.y2);
            }
        }
    }

    // Phase B: the walk
    for pos in &walk {
        let (pcx, pcy) = (fastfloor(pos.x / 8.0), fastfloor(pos.y / 8.0));
        let mut on_screen: Vec<usize> = Vec::new();
        #[allow(clippy::needless_range_loop)] // `i` is also the chunk handle the cutaway state keeps
        for i in 0..placed_count {
            let (wx, wy, zmin, zmax) = {
                let c = &st.chunks[i];
                (c.wx, c.wy, c.get_min_level(), c.get_max_level())
            };
            let near = (wx - pcx).abs() <= 2 && (wy - pcy).abs() <= 2;
            if near {
                on_screen.push(i);
            }
            for z in zmin..=zmax {
                cut.render_levels(i, 0).set_on_screen(z, near);
            }
        }
        on_screen.sort_by_key(|&i| (st.chunks[i].wy, st.chunks[i].wx));
        let (fx, fy, fz) = (fastfloor(pos.x), fastfloor(pos.y), fastfloor(pos.z));
        let sq: Option<Sq> = {
            let e = env!(FrameState::default(), [None; 4], 0);
            e.sq(fx, fy, fz).map(|s| (s.x, s.y, s.z))
        };
        let frame = FrameState {
            player_index: 0,
            cam_character_x: pos.x,
            cam_character_y: pos.y,
            cam_character_z: pos.z,
            cam_character_square: sq,
            off_x: x_to_screen(pos.x, pos.y, tile_scale) - 960.0,
            off_y: y_to_screen(pos.x, pos.y, pos.z, 0, tile_scale) - 540.0,
            offscreen_width: 1920,
            offscreen_height: 1080,
            zoom,
            ..FrameState::default()
        };
        let player = PlayerState {
            x: pos.x,
            y: pos.y,
            z: pos.z,
            forward_x: pos.fx,
            forward_y: pos.fy,
            aiming: false,
            joypad_bind: -1,
            current: sq,
            dirty_recalc_grid_stack: false,
        };
        let mut e = env!(frame, [Some(player), None, None, None], pos.time);
        let room = match sq.and_then(|p| e.sq(p.0, p.1, p.2)) {
            None => "-".to_string(),
            Some(s) => format!("{}/{}", s.room_id, b(e.building_of(s).is_some())),
        };
        let _ = writeln!(
            out,
            "P\t{}\t{:?}\t{:?}\t{:?}\t{:?}\t{:?}\t{}\t{}\t{}",
            pos.name,
            pos.x,
            pos.y,
            pos.z,
            pos.fx,
            pos.fy,
            pos.time,
            room,
            on_screen.len()
        );
        let r = cut.run_frame(&mut e, &on_screen);
        let orphan = e.cell.occluded_by_orphan_structure_flag;
        let _ = writeln!(
            out,
            "R\t{}{}{}{}{}{}{}{}\t{}",
            b(r.buildings_changed),
            b(r.hidden_levels_changed),
            b(r.player_room_changed),
            b(r.cutaway_rooms_changed),
            b(r.exterior_walls_changed),
            b(r.sloped_surfaces_changed),
            b(r.occluded_rooms_changed),
            b(r.force),
            b(orphan)
        );
        let poi: Vec<String> = cut
            .point_of_interest
            .iter()
            .map(|p| format!("{},{},{},{}", p.x, p.y, p.z, b(p.mouse_pointer)))
            .collect();
        let _ = writeln!(out, "POI\t{}\t{}", poi.len(), poi.join(";"));
        let defs: BTreeSet<String> = cut
            .get_collapsed_buildings(0)
            .iter()
            .map(|&d| {
                let d = e.meta.building(d);
                format!("{},{},{},{}", d.x, d.y, d.x2, d.y2)
            })
            .collect();
        let _ = writeln!(
            out,
            "BTC\t{}\t{}",
            cut.get_collapsed_buildings(0).len(),
            defs.into_iter().collect::<Vec<_>>().join(";")
        );
        let _ = writeln!(
            out,
            "CR\t{}\t{}",
            ids(&e.cell.temp_player_cutaway_room_ids[0]),
            cut.per_player_data[0].last_player_room_id
        );
        // squares with a cutaway flag, per on-screen chunk level
        for &i in &on_screen {
            let (zmin, zmax) = (
                e.st.chunks[i].get_min_level(),
                e.st.chunks[i].get_max_level(),
            );
            for z in zmin..=zmax {
                for q in e.st.chunks[i].get_squares_for_level(z).iter().flatten() {
                    let (tf, fl, lk) = (
                        q.target_player_cutaway_flags[0],
                        q.player_cutaway_flags[0],
                        q.player_cutaway_flag_lock_until_times[0],
                    );
                    if tf != 0 || fl != 0 || lk != 0 {
                        let _ = writeln!(
                            out,
                            "S\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                            q.x,
                            q.y,
                            q.z,
                            tf,
                            fl,
                            lk,
                            q.get_player_cutaway_flag(0, 0, true),
                            q.get_player_cutaway_flag(0, T0 + 5_000_000, true)
                        );
                    }
                }
            }
        }
        // walls the player is in range of, the orphan structures and the chunk edge flags
        for &i in &on_screen {
            let (wx, wy, zmin, zmax) = {
                let c = &e.st.chunks[i];
                (c.wx, c.wy, c.get_min_level(), c.get_max_level())
            };
            for z in zmin..=zmax {
                let d = cut.get_data_for_level(i, z).ok_or("level")?.clone();
                let mut w = String::new();
                for cw in &d.exterior_walls {
                    let r = range(&cw.player_in_range);
                    if !r.starts_with('U') {
                        let _ = write!(w, "\nXW\t{wx}\t{wy}\t{z}\t{}\t{r}", wall(cw));
                    }
                }
                for cw in &d.all_walls {
                    let r = range(&cw.player_in_range);
                    if !r.starts_with('U') {
                        let _ = write!(
                            w,
                            "\nQW\t{wx}\t{wy}\t{z}\t{}\t{r}\t{}",
                            wall(cw),
                            mask(&cw.occluded_squares_mask_for_seen_rooms)
                        );
                    }
                }
                for ss in &d.sloped_surfaces {
                    let c = ss.player_in_range[0].initial();
                    if c != 'U' {
                        let _ = write!(
                            w,
                            "\nSW\t{wx}\t{wy}\t{z}\t{} {} {} {}\t{c}",
                            ss.x1, ss.y1, ss.x2, ss.y2
                        );
                    }
                }
                let os = &d.orphan_structures;
                if os.has_orphan_structures {
                    let _ = write!(
                        w,
                        "\nOW\t{wx}\t{wy}\t{z}\t{}",
                        os.player_in_range[0].initial()
                    );
                }
                if d.has_cutaway_north_walls_on_west_edge
                    || d.has_cutaway_north_walls_on_east_edge
                    || d.has_cutaway_west_walls_on_north_edge
                    || d.has_cutaway_west_walls_on_south_edge
                {
                    let _ = write!(
                        w,
                        "\nEE\t{wx}\t{wy}\t{z}\t{}{}{}{}",
                        b(d.has_cutaway_north_walls_on_west_edge),
                        b(d.has_cutaway_north_walls_on_east_edge),
                        b(d.has_cutaway_west_walls_on_north_edge),
                        b(d.has_cutaway_west_walls_on_south_edge)
                    );
                }
                if !w.is_empty() {
                    let _ = writeln!(out, "{}", &w[1..]);
                }
            }
        }
        for &i in &on_screen {
            let (wx, wy, zmin, zmax) = {
                let c = &e.st.chunks[i];
                (c.wx, c.wy, c.get_min_level(), c.get_max_level())
            };
            let rl = cut.render_levels(i, 0);
            let mut parts: Vec<String> = Vec::new();
            for (k, f) in rl.fbos.iter().enumerate() {
                let (f0, f1) = (f.zoom_info[0].dirty_flags, f.zoom_info[1].dirty_flags);
                if f0 != 0 || f1 != 0 {
                    parts.push(format!("{k}:{f0:x}/{f1:x}"));
                }
            }
            if !parts.is_empty() {
                let _ = writeln!(out, "D\t{wx}\t{wy}\t{}", parts.join(" "));
            }
            // the renderer redraws every dirty level it shows and clears it
            for z in zmin..=zmax {
                rl.clear_dirty(z, zoom);
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("cutaway") if a.len() == 12 => cutaway(Path::new(&a[2]), Path::new(&a[3]), &a[4..]),
        _ => return None,
    })
}
