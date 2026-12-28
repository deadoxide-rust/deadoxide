//! pz-dump mapmetasave: IsoMetaGrid.load and then IsoMetaGrid.save, over a save's own `map_meta.bin` and over made-up
//! files with filled lists (pairs with MapMetaSaveProbe.java).

use std::fmt::Write as _;
use std::path::Path;

use sha2::{Digest, Sha256};
use zomboid_engine::java::Random;
use zomboid_engine::java_nio::{ByteBuffer, ByteBufferWriter};
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::map_meta::{world_lists_start, MapMeta, MetaSide};

use super::mapmeta::saved_grid;

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn lists(meta: &MapMeta) -> String {
    let mut w = ByteBufferWriter::new();
    meta.save_world_lists(&mut w);
    hex(w.bytes())
}

fn mapmetasave(root: &Path, save: &Path, cases: &Path) -> Result<String, String> {
    let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let (mut grid, _) = saved_grid(root, save)?;
    let mut out = String::new();
    let data = read(&save.join("map_meta.bin"))?;
    let rand = &mut RandAbstract::new(Random::new(0));
    let side = MetaSide::SinglePlayer;
    let meta = grid.load(&mut ByteBuffer::wrap(&data), side, rand)?;
    let mut w = ByteBufferWriter::new();
    grid.save_single_player(&meta, &mut w);
    let all = w.bytes();
    let _ = writeln!(out, "save {} {}", all.len(), hex(&Sha256::digest(all)));
    let (_, start) = world_lists_start(all)?;
    let _ = writeln!(out, "save lists {}", hex(&all[start..]));
    // the scene's half of the port's save: the grid over the lists of the file there is
    if grid.save_keeping_world_lists(Some(all)) != all {
        return Err("save_keeping_world_lists changed the file".into());
    }

    // BuildingDef.setHasBeenVisited(true) for every second building of each cell
    let mut stash = meta.stash_system.clone().ok_or("no stash system")?;
    for x in grid.min_x..=grid.max_x {
        for y in grid.min_y..=grid.max_y {
            let cell = grid
                .get_cell_data(x, y)
                .filter(|c| c.info_priority.is_some());
            for &b in cell.into_iter().flat_map(|c| c.buildings.iter().step_by(2)) {
                let def = grid.building(b);
                if !def.has_been_visited {
                    stash.visited_building(def);
                }
            }
        }
    }
    let visited = MapMeta {
        stash_system: Some(stash),
        ..meta
    };
    let _ = writeln!(out, "visited {}", lists(&visited));

    let mut last = MapMeta::default();
    for line in String::from_utf8_lossy(&read(cases)?).lines() {
        let (version, file) = line.split_once(' ').ok_or("bad case line")?;
        let version: i32 = version.parse().map_err(|e| format!("{version}: {e}"))?;
        let file: Vec<u8> = (0..file.len() / 2)
            .map(|i| u8::from_str_radix(&file[2 * i..2 * i + 2], 16).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?;
        let rand = &mut RandAbstract::new(Random::new(i64::from(version)));
        let mut input = ByteBuffer::wrap(&file);
        let mut meta = grid.load(&mut input, side, rand)?;
        let _ = writeln!(out, "case {version} rest {}", input.remaining());
        for f in &meta.factions {
            let [r, g, b] = f.tag_color.map(|c| c.to_bits() as i32);
            let tag = f.tag.as_deref().unwrap_or("null");
            let _ = writeln!(out, "F {tag} {r} {g} {b}");
        }
        let (draws, zones) = (rand.id(), meta.designation_zones.len());
        let _ = writeln!(out, "draws {draws} zones {zones}");
        if version < 223 {
            meta.safehouses.clear();
        }
        let _ = writeln!(out, "saved {}", lists(&meta));
        last = meta;
    }
    last.stash_system = None;
    let _ = writeln!(out, "reset {}", lists(&last));
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, save, cases] if case == "mapmetasave" => Some(mapmetasave(
            Path::new(root),
            Path::new(save),
            Path::new(cases),
        )),
        _ => None,
    }
}
