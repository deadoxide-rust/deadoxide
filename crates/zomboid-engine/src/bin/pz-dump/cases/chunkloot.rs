//! pz-dump chunkloot: pairs with ChunkLootProbe.java (the loot of the map's containers when a chunk joins the world).

use super::chunkcontainers::{chunk_range, plain_meta_grid};
use crate::common::load_tile_definitions;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::java;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::inventory::item_picker_roll::tables::LootTables;
use zomboid_engine::zombie::inventory::item_picker_roll::{LootContainer, LootRoller, StashInfo};
use zomboid_engine::zombie::iso::cell_loader::{self, LoadContext};
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::zones::zone::Zone;
use zomboid_engine::zombie::load_gridsquare_performance_workaround::LoadGridsquare;

fn media_lines(prefix: &str, c: &LootContainer, out: &mut String) {
    for (n, i) in c.items.iter().enumerate() {
        let path = if prefix.is_empty() {
            n.to_string()
        } else {
            format!("{prefix}.{n}")
        };
        if let Some(m) = i.media_index {
            let _ = writeln!(out, "MEDIA {path} {m}");
        }
        if let Some(inner) = &i.inner {
            media_lines(&path, inner, out);
        }
    }
}

/// A radio's channel as `rch=?`.
fn mask_channels(lines: &str) -> String {
    let mut parts = lines.split(" rch=");
    let mut out = parts.next().unwrap_or("").to_string();
    for p in parts {
        out.push_str(" rch=?");
        out.push_str(p.trim_start_matches(|c: char| c == '-' || c.is_ascii_digit()));
    }
    out
}

pub fn parse_zone(s: &str) -> Result<Zone, String> {
    let p: Vec<&str> = s.split(',').collect();
    let n = |i: usize| {
        let v = p.get(i).and_then(|v| v.parse::<i32>().ok());
        v.ok_or_else(|| format!("bad zone {s}"))
    };
    Ok(Zone::new(p[1], p[0], n(2)?, n(3)?, 0, n(4)?, n(5)?))
}

fn chunkloot(root: &Path, scratch: &str, args: &[String]) -> Result<String, String> {
    let r = chunk_range(&args[..4])?;
    let seed: i64 = args[4].parse().map_err(|_| "seed")?;
    let lua = LootTables::load(root, scratch, None)?;
    let (mut sm, alias, mut defs) = load_tile_definitions(root)?;
    sm.add_sprite("media/ui/missing-tile.png");
    defs.loaded_tile_definitions(&mut sm, &alias, &|_| false)?;
    let mut g = plain_meta_grid(root)?;
    for z in &args[5..] {
        let mut log = Vec::new();
        if g.register_zone(parse_zone(z)?, &mut log).is_none() {
            return Err(format!("zone {z}: {log:?}"));
        }
    }
    for (i, b) in g.buildings.clone().into_iter().enumerate() {
        g.building_defs[b.0 as usize].key_id = 1000 + i as i32;
    }

    let mut world: HashMap<(i32, i32), IsoChunk> = HashMap::new();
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
    let mut order = Vec::new();
    for wx in r[0]..=r[2] {
        for wy in r[1]..=r[3] {
            *ctx.rand = RandAbstract::new(java::Random::new(12345));
            let mut ch = IsoChunk::new(wx, wy);
            let mut errors = Vec::new();
            cell_loader::load_cell_binary_chunk(&mut ctx, wx, wy, &mut ch, &mut errors);
            for e in errors {
                eprintln!("chunk {wx},{wy}: {e}");
            }
            for z in ch.get_min_level()..=ch.get_max_level() {
                for i in 0..64 {
                    if let Some(sq) = ch.get_grid_square_mut(i / 8, i % 8, z) {
                        let at = (sq.x, sq.y, sq.z);
                        for o in &mut sq.objects {
                            o.create_containers_from_sprite_properties(ctx.sprites, &alias, at)?;
                        }
                    }
                }
            }
            world.insert((wx, wy), ch);
            order.push((wx, wy));
        }
    }

    let sandbox = lua.sandbox.0.borrow();
    let no_stash = StashInfo {
        possible: 0,
        ..lua.stash.clone()
    };
    let first = RandAbstract::new(java::Random::new(seed));
    let mut roller = LootRoller::new(&lua.startup, &lua.picker, &sandbox, &no_stash, first);
    roller.world.media = lua.media.clone();
    roller.world.survivor_names = lua.survivor_names;
    roller.world.set_moveable_sprites(&sm, &alias);
    let channels: [(&str, &[i32]); 5] = [
        ("Emergency", &[95000]),
        ("Radio", &[91200, 93200, 98000, 101200]),
        ("Television", &[200, 203]),
        ("Amateur", &[12000, 100400]),
        ("Military", &[105000]),
    ];
    roller.world.radio_channels = channels
        .iter()
        .map(|(c, f)| (c.to_string(), f.to_vec()))
        .collect();
    let mut buildings = HashMap::new();
    let mut load = LoadGridsquare {
        sprites: &sm,
        alias: &alias,
        meta_grid: &mut g,
        buildings: &mut buildings,
        player: None,
    };
    let mut out = String::new();
    for (n, at) in order.into_iter().enumerate() {
        roller.rand = RandAbstract::new(java::Random::new(seed + n as i64));
        let (min, max) = {
            let ch = &world[&at];
            (ch.get_min_level(), ch.get_max_level())
        };
        let mut sb = String::new();
        let mut total = 0;
        for z in min..=max {
            for i in 0..64 {
                let sq_at = (at.0 * 8 + i / 8, at.1 * 8 + i % 8, z);
                let has_objects = world[&at]
                    .get_grid_square(i / 8, i % 8, z)
                    .is_some_and(|s| !s.objects.is_empty());
                if !has_objects {
                    continue;
                }
                let before = roller.rand.id();
                let mut notes = Vec::new();
                load.load_gridsquare(&mut roller, &mut world, sq_at, &mut notes);
                let draws = (roller.rand.id() - before + 10000) % 10000;
                total += draws;
                let Some(sq) = world[&at].get_grid_square(i / 8, i % 8, z) else {
                    continue;
                };
                if draws == 0 && sq.objects.iter().all(|o| o.containers.is_empty()) {
                    continue;
                }
                let _ = write!(sb, "S {} {} {} {draws}", sq.x, sq.y, sq.z);
                for n in notes {
                    let _ = write!(sb, " NOTE {n}");
                }
                sb.push('\n');
                for (i, o) in sq.objects.iter().enumerate() {
                    let Some(c) = o.containers.first() else {
                        continue;
                    };
                    let _ = writeln!(
                        sb,
                        "K {i} {} explored={} n={}",
                        c.type_name,
                        c.explored,
                        c.items.len()
                    );
                    let mut lines = String::new();
                    roller.item_lines("", c, &mut lines)?;
                    media_lines("", c, &mut lines);
                    sb.push_str(&mask_channels(&lines));
                }
            }
        }
        let _ = writeln!(out, "C {} {} {total}", at.0, at.1);
        out.push_str(&sb);
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("chunkloot") if a.len() >= 8 => {
            let scratch = std::env::temp_dir();
            chunkloot(Path::new(&a[2]), &scratch.to_string_lossy(), &a[3..])
        }
        _ => return None,
    })
}
