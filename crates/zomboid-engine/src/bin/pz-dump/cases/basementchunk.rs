//! `pz-dump basementchunk <root>`: Basements.onNewChunkLoaded over the chunks of the first placement of every layout;
//! pairs with BasementChunkProbe.java (run inside the booted original).
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::java;
use zomboid_engine::zombie::basements::Basements;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::cell_loader::{self, LoadContext};
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_meta_grid::{AlarmSettings, IsoMetaGrid};
use zomboid_engine::zombie::iso::new_map_binary_file;

use super::chunkobjects;
use crate::common::load_tile_definitions;

pub fn basementchunk(root: &Path) -> Result<String, String> {
    let media = root.join("media");
    let (mut sm, alias, mut defs) = load_tile_definitions(root)?;
    sm.add_sprite("media/ui/missing-tile.png");
    defs.loaded_tile_definitions(&mut sm, &alias, &|_| false)?;
    let mut g = IsoMetaGrid::default();
    let dirs = IsoMetaGrid::lot_directories(&media, "Muldraugh, KY");
    g.create_step1(&media, &dirs, (-250, -250, 250, 250))?;
    for e in g.load_all_cells(&mut |_| 1, &mut |_, _| Vec::new()) {
        eprintln!("{e}");
    }
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: 1,
        alarm_decay: 1,
    };
    g.create_step2(&alarm, &mut |_| 1, &mut |a, _| a);
    let seed = java::string_hash_code("DeadOxideOracle") as i64;
    let placements =
        Basements::before_load_meta_grid(&media, &mut g, &dirs, seed)?.basement_placements;
    let mut rand = RandAbstract::new(java::Random::new(12345));
    let mut ctx = LoadContext {
        sprites: &mut sm,
        alias: &alias,
        glass_removed_window_sprite_map: &defs.glass_removed_window_sprite_map,
        smashed_window_sprite_map: &defs.smashed_window_sprite_map,
        meta_grid: &mut g,
        rand: &mut rand,
        locked_houses: 6,
        missing_tiles: Vec::new(),
        lotpack_cache: None,
    };
    let mut sb = String::new();
    let (mut seen, mut done) = (HashSet::new(), HashSet::new());
    for p in &placements {
        if !seen.insert(p.name.clone()) {
            continue;
        }
        let _ = writeln!(sb, "P {} {} {} {} {} {}", p.name, p.x, p.y, p.z, p.w, p.h);
        for wx in p.x / 8..=(p.x + p.w) / 8 {
            for wy in p.y / 8..=(p.y + p.h) / 8 {
                // the second: a water dispenser, see the probe
                if !done.insert((wx, wy)) || (wx, wy) == (1038, 1445) {
                    continue;
                }
                *ctx.rand = RandAbstract::new(java::Random::new(12345));
                let mut ch = IsoChunk::new(wx, wy);
                let mut errors = Vec::new();
                let ok =
                    cell_loader::load_cell_binary_chunk(&mut ctx, wx, wy, &mut ch, &mut errors);
                errors.extend(new_map_binary_file::on_new_chunk_loaded(
                    &mut ctx,
                    &media,
                    &placements,
                    &mut ch,
                ));
                for e in errors {
                    eprintln!("chunk {wx},{wy}: {e}");
                }
                chunkobjects::dump(&mut sb, &mut ctx, &ch, ok);
            }
        }
    }
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("basementchunk") if a.len() == 3 => basementchunk(Path::new(&a[2])),
        _ => return None,
    })
}
