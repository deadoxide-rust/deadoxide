//! pz-dump chunkcontainers: pairs with ChunkContainersProbe.java (the containers of the objects CellLoader makes).

use crate::common::load_tile_definitions;
use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::java;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::cell_loader::{self, LoadContext};
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_meta_grid::{AlarmSettings, IsoMetaGrid};
use zomboid_engine::zombie::iso::iso_object::IsoObject;

/// IsoMetaGrid.Create() of the vanilla map, as the probes install it (no basements; no random alarm is drawn).
pub(crate) fn plain_meta_grid(root: &Path) -> Result<IsoMetaGrid, String> {
    let media = root.join("media");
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
    Ok(g)
}

pub(crate) fn chunk_range(range: &[String]) -> Result<[i32; 4], String> {
    let r: Vec<i32> = range
        .iter()
        .map(|s| s.parse::<i32>().map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    r.try_into().map_err(|_| "x1 y1 x2 y2".to_string())
}

fn chunkcontainers(root: &Path, range: &[String]) -> Result<String, String> {
    let r = chunk_range(range)?;
    let (mut sm, alias, mut defs) = load_tile_definitions(root)?;
    sm.add_sprite("media/ui/missing-tile.png");
    defs.loaded_tile_definitions(&mut sm, &alias, &|_| false)?;
    let mut g = plain_meta_grid(root)?;
    let mut rand = RandAbstract::new(java::Random::new(12345));
    let mut ctx = LoadContext {
        sprites: &mut sm,
        alias: &alias,
        glass_removed_window_sprite_map: &defs.glass_removed_window_sprite_map,
        smashed_window_sprite_map: &defs.smashed_window_sprite_map,
        meta_grid: &mut g,
        rand: &mut rand,
        // the dedicated server's default sandbox preset (as in `chunkobjects`)
        locked_houses: 6,
        missing_tiles: Vec::new(),
        lotpack_cache: None,
    };
    let mut sb = String::new();
    for wx in r[0]..=r[2] {
        for wy in r[1]..=r[3] {
            *ctx.rand = RandAbstract::new(java::Random::new(12345));
            let mut ch = IsoChunk::new(wx, wy);
            let mut errors = Vec::new();
            let ok = cell_loader::load_cell_binary_chunk(&mut ctx, wx, wy, &mut ch, &mut errors);
            for e in errors {
                eprintln!("chunk {wx},{wy}: {e}");
            }
            let _ = writeln!(sb, "C {wx} {wy} {ok}");
            let sm = &*ctx.sprites;
            let mut line = |tag: &str, at: (i32, i32, i32), i: usize, o: &IsoObject| {
                let name = o
                    .sprite
                    .and_then(|s| sm.sprite(s).name.as_deref())
                    .unwrap_or("null");
                let _ = write!(
                    sb,
                    "{tag} {} {} {} {i} {} {name} outline={}",
                    at.0,
                    at.1,
                    at.2,
                    o.kind.class_name(),
                    o.outline_on_mouseover
                );
                for c in &o.containers {
                    let null = |s: &Option<String>| s.clone().unwrap_or_else(|| "null".into());
                    let _ = write!(
                        sb,
                        " [{} {} {} {} {} {} true {}]",
                        c.type_name,
                        c.capacity,
                        c.explored,
                        null(&c.container_position),
                        null(&c.freezer_position),
                        c.square.is_some_and(|s| (s.x, s.y, s.z) == at),
                        c.items.len()
                    );
                }
                sb.push('\n');
            };
            for z in ch.get_min_level()..=ch.get_max_level() {
                for i in 0..64 {
                    let Some(sq) = ch.get_grid_square_mut(i / 8, i % 8, z) else {
                        continue;
                    };
                    let at = (sq.x, sq.y, sq.z);
                    for (i, o) in sq.objects.iter_mut().enumerate() {
                        let had = !o.containers.is_empty();
                        if had {
                            line("O", at, i, o);
                        }
                        o.create_containers_from_sprite_properties(sm, &alias, at)?;
                        if !had && !o.containers.is_empty() {
                            line("+", at, i, o);
                        }
                    }
                }
            }
        }
    }
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("chunkcontainers") if a.len() == 7 => chunkcontainers(Path::new(&a[2]), &a[3..7]),
        _ => return None,
    })
}
