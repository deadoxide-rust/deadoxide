//! pz-dump chunkobjects: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::java;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::cell_loader;
use zomboid_engine::zombie::iso::cell_loader::LoadContext;
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_meta_grid::AlarmSettings;
use zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid;
use zomboid_engine::zombie::iso::iso_object::ObjectKind;
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use crate::common::{load_tile_definitions};

/// ChunkObjectsProbe.dump: the chunk's squares and objects, then the next draw of Rand
pub fn dump(sb: &mut String, ctx: &mut LoadContext<java::Random>, ch: &IsoChunk, ok: bool) {
    let b = |v: bool| if v { 1 } else { 0 };
    let mut taint = false;
    for z in ch.get_min_level()..=ch.get_max_level() {
        for i in 0..64 {
            if let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) {
                taint |= sq.objects.iter().any(|o| {
                    matches!(o.kind, ObjectKind::IsoRadio | ObjectKind::IsoTelevision)
                });
            }
        }
    }
    let _ = writeln!(
        sb,
        "C {} {} {ok} {} {}",
        ch.wx,
        ch.wy,
        ch.get_min_level(),
        ch.get_max_level()
    );
    for z in ch.get_min_level()..=ch.get_max_level() {
        for y in 0..8 {
            for x in 0..8 {
                let Some(sq) = ch.get_grid_square(x, y, z) else {
                    continue;
                };
                let _ = write!(sb, "S {x} {y} {z} {}", sq.room_id);
                let name = |s: Option<_>| {
                    s.and_then(|s| ctx.sprites.sprite(s).name.clone())
                        .unwrap_or_else(|| "null".to_string())
                };
                for o in &sq.objects {
                    let _ = write!(sb, " {}:{}", o.kind.class_name(), name(o.sprite));
                    for at in o.attached_anim_sprite.iter().flatten() {
                        let _ = write!(sb, "+{}", name(Some(*at)));
                    }
                    if o.special {
                        sb.push('*');
                    }
                    if o.render_y_offset != 0.0 {
                        let _ = write!(sb, "@{:x}", o.render_y_offset.to_bits());
                    }
                    match &o.kind {
                        ObjectKind::IsoDoor(d) if taint => {
                            let _ = write!(sb, "{{o{}n{}?}}", b(d.open), b(d.north));
                        }
                        ObjectKind::IsoDoor(d) => {
                            let _ = write!(
                                sb,
                                "{{o{}n{}l{}k{}}}",
                                b(d.open),
                                b(d.north),
                                b(d.locked),
                                b(d.locked_by_key)
                            );
                        }
                        ObjectKind::IsoWindow(w) if taint => {
                            let _ = write!(
                                sb,
                                "{{n{}?p{}s{}}}",
                                b(w.north),
                                b(w.perma_locked),
                                b(w.smashed)
                            );
                        }
                        ObjectKind::IsoWindow(w) => {
                            let _ = write!(
                                sb,
                                "{{n{}l{}p{}s{}}}",
                                b(w.north),
                                b(w.locked),
                                b(w.perma_locked),
                                b(w.smashed)
                            );
                        }
                        ObjectKind::IsoTree(t) => {
                            let _ = write!(sb, "{{s{}}}", t.size);
                        }
                        _ => {}
                    }
                    if o.sprite.is_some_and(|s| {
                        ctx.sprites
                            .sprite(s)
                            .properties
                            .has(IsoFlagType::vegitation)
                    }) {
                        if taint {
                            sb.push_str("{t?}");
                        } else {
                            let _ = write!(
                                sb,
                                "{{t{:x},{:x},{:x}}}",
                                o.tintr.to_bits(),
                                o.tintg.to_bits(),
                                o.tintb.to_bits()
                            );
                        }
                    }
                }
                sb.push('\n');
            }
        }
    }
    if !taint {
        let _ = writeln!(sb, "X {}", ctx.rand.next(1000000));
    }
}

/// Squares and objects of a chunk range through the port of CellLoader.LoadCellBinaryChunk; pairs with
/// ChunkObjectsProbe.java (run inside the booted original).
pub fn chunkobjects(root: &Path, range: &[String]) -> Result<String, String> {
    let r: Vec<i32> = range
        .iter()
        .map(|s| s.parse::<i32>().map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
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
    let mut rand = RandAbstract::new(java::Random::new(12345));
    // LockedHouses is 6 in the dedicated server's default sandbox preset, which the probe runs under.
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
    let _ = writeln!(sb, "O lockedHouses={}", ctx.locked_houses);
    for wx in r[0]..=r[2] {
        for wy in r[1]..=r[3] {
            *ctx.rand = RandAbstract::new(java::Random::new(12345));
            let mut ch = IsoChunk::new(wx, wy);
            let mut errors = Vec::new();
            let ok = cell_loader::load_cell_binary_chunk(&mut ctx, wx, wy, &mut ch, &mut errors);
            for e in errors {
                eprintln!("chunk {wx},{wy}: {e}");
            }
            dump(&mut sb, &mut ctx, &ch, ok);
        }
    }
    for t in &ctx.missing_tiles {
        eprintln!("Missing tile definition: {t}");
    }
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("chunkobjects") if a.len() == 7 => chunkobjects(Path::new(&a[2]), &a[3..7]),
        _ => return None,
    })
}
