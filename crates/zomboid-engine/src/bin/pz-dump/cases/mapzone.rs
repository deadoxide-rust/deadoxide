//! pz-dump mapzone, zoneoutlines, zonetriangles: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid;
use crate::common::{mix, uuid_string};

/// The save's zones (pairs with MapZoneProbe.java): the meta grid's cells from `IsoMetaGrid.Create`, then
/// `IsoMetaGrid.loadZone` of the save's `map_zone.bin`; every registered zone, the outline of each wide polyline
/// (its points in the native order; only with `outlines`), with `triangles` every zone's `Zone.getTotalArea` and the
/// triangles and triangle areas behind it, the zones of every meta chunk per cell, and the
/// spawned-zombie zones.
pub fn mapzone(
    root: &Path,
    save: &Path,
    outlines: bool,
    triangles: bool,
) -> Result<String, String> {
    use zomboid_engine::java_nio::ByteBuffer;
    let media = root.join("media");
    let mut g = IsoMetaGrid::default();
    let dirs = IsoMetaGrid::lot_directories(&media, "Muldraugh, KY");
    g.create_step1(&media, &dirs, (-250, -250, 250, 250))?;
    for e in g.load_all_cells(&mut |_| 1, &mut |_, _| Vec::new()) {
        eprintln!("{e}");
    }
    let p = save.join("map_zone.bin");
    let data = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut bb = ByteBuffer::wrap(&data);
    let mut sb = String::new();
    let wv = data
        .get(4..8)
        .map_or(0, |s| i32::from_be_bytes([s[0], s[1], s[2], s[3]]));
    let _ = writeln!(
        sb,
        "MZ {wv} {} {} {} {}",
        g.min_x, g.min_y, g.max_x, g.max_y
    );
    let m = g.load_zone(&mut bb, -1)?;
    for l in &m.log {
        eprintln!("{l}");
    }
    let _ = writeln!(sb, "REST {}", bb.remaining());
    let _ = writeln!(sb, "ZN {}", g.zones.len());
    let null = |s: &Option<String>| s.clone().unwrap_or_else(|| "null".to_string());
    for (i, z) in g.zones.iter().enumerate() {
        let mut h: u64 = 0xcbf29ce484222325;
        for &v in &z.points {
            mix(&mut h, v);
        }
        let _ = writeln!(
            sb,
            "Z {i} {} {} {} {} {} {} {} {} {} {} {h:x} {} {} {} {} {} {}",
            null(&z.type_),
            null(&z.name),
            z.x,
            z.y,
            z.z,
            z.w,
            z.h,
            z.geometry_type.name(),
            z.polyline_width,
            z.points.len(),
            z.hour_last_seen,
            u8::from(z.have_construction),
            z.last_action_timestamp,
            null(&z.original_name),
            z.id.map_or_else(|| "random".to_string(), uuid_string),
            u8::from(z.is_preferred_zone_for_square)
        );
        if let Some(o) = z.polyline_outline_points.as_ref().filter(|_| outlines) {
            let n = o.len() / 2;
            let _ = write!(sb, "O {i} {n}");
            for p in o.as_chunks::<2>().0 {
                let _ = write!(sb, " {},{}", p[0].to_bits() as i32, p[1].to_bits() as i32);
            }
            sb.push('\n');
        }
    }
    if triangles {
        // Zone.clipper, shared by every zone
        let mut clipper = zomboid_engine::zombie::vehicles::clipper::Clipper::new();
        for (i, z) in g.zones.iter_mut().enumerate() {
            let area = match z.get_total_area(&mut clipper) {
                Ok(a) => a,
                Err(e) => {
                    let _ = writeln!(sb, "AX {i} {}", e.0.replace('/', "."));
                    continue;
                }
            };
            let _ = writeln!(sb, "A {i} {}", area.to_bits() as i32);
            let Some(t) = &z.triangles else {
                continue;
            };
            let _ = write!(sb, "T {i} {}", t.len());
            for v in t {
                let _ = write!(sb, " {}", v.to_bits() as i32);
            }
            let areas = z.triangle_areas.as_deref().unwrap_or(&[]);
            let _ = write!(sb, "\nTA {i} {}", areas.len());
            for v in areas {
                let _ = write!(sb, " {}", v.to_bits() as i32);
            }
            sb.push('\n');
        }
    }
    let mut total = 0;
    for x in g.min_x..=g.max_x {
        for y in g.min_y..=g.max_y {
            let Some(cell) = g.get_cell_data(x, y) else {
                continue;
            };
            let mut chunks = 0;
            let mut h: u64 = 0xcbf29ce484222325;
            for i in 0..1024 {
                let Some(c) = cell.chunk(i) else {
                    continue;
                };
                if c.get_zones_size() == 0 {
                    continue;
                }
                chunks += 1;
                mix(&mut h, i as i32);
                mix(&mut h, c.get_zones_size() as i32);
                for zr in c.zones() {
                    mix(&mut h, zr.0 as i32);
                }
                total += c.get_zones_size();
            }
            if chunks > 0 {
                let _ = writeln!(
                    sb,
                    "ZC {x} {y} {} {chunks} {h:x}",
                    u8::from(cell.info_priority.is_some())
                );
            }
        }
    }
    let _ = writeln!(sb, "ZT {total}");
    let _ = writeln!(sb, "SZ {}", m.spawned_zombie_zone.len());
    for (k, ids) in &m.spawned_zombie_zone {
        let ids: Vec<String> = ids
            .iter()
            .map(|id| id.map_or_else(|| "random".to_string(), uuid_string))
            .collect();
        let _ = writeln!(sb, "S {k} [{}]", ids.join(", "));
    }
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("mapzone") if a.len() == 4 => {
            mapzone(Path::new(&a[2]), Path::new(&a[3]), false, false)
        }
        Some("zonetriangles") if a.len() == 5 && a[4] == "triangles" => {
            mapzone(Path::new(&a[2]), Path::new(&a[3]), true, true)
        }
        Some("zoneoutlines") if a.len() == 5 && a[4] == "outlines" => {
            mapzone(Path::new(&a[2]), Path::new(&a[3]), true, false)
        }
        _ => return None,
    })
}
