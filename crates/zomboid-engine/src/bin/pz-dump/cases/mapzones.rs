//! pz-dump mapzones: what the OnLoadMapZones handlers register in a client session (pairs with MapZonesProbe.java).

use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use zomboid_engine::se::krka::kahlua::vm::object::Object;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid;
use zomboid_engine::zombie::iso::zones::vehicle_zone::VehicleZone;
use zomboid_engine::zombie::iso::zones::zone::Zone;
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::lua::exposed_map_zones::MapZones;

use crate::common::mix;

const EMIT: &str = "mapzonesOut = {} function emit(s) table.insert(mapzonesOut, s) end";

fn null(s: &Option<String>) -> &str {
    s.as_deref().unwrap_or("null")
}

fn dir(d: Option<IsoDirections>) -> &'static str {
    d.map_or("null", |d| d.name())
}

fn zone(z: &Zone) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for &v in &z.points {
        mix(&mut h, v);
    }
    format!(
        "{} {} {} {} {} {} {} {} {} {} {} {h:x}",
        null(&z.type_),
        null(&z.name),
        null(&z.original_name),
        z.x,
        z.y,
        z.z,
        z.w,
        z.h,
        z.geometry_type.name(),
        z.polyline_width,
        z.points.len()
    )
}

fn vehicle(z: &VehicleZone) -> String {
    format!("{} {} {}", zone(&z.zone), dir(z.dir), z.flags)
}

fn dump(m: &MapZones, sb: &mut String) -> Result<(), String> {
    let g = m.grid.as_ref().ok_or("no meta grid")?;
    let _ = writeln!(
        sb,
        "GRID {} {} {} {} zones={} vehicles={}",
        g.min_x,
        g.min_y,
        g.max_x,
        g.max_y,
        g.zones.len(),
        g.vehicles_zones.len()
    );
    for z in &g.zones {
        let _ = writeln!(sb, "Z {}", zone(z));
    }
    for r in &g.vehicles_zones {
        let _ = writeln!(sb, "VG {}", vehicle(&g.vehicle_zones[r.0 as usize]));
    }
    for x in g.min_x..=g.max_x {
        for y in g.min_y..=g.max_y {
            let Some(cell) = g.get_cell_data(x, y) else {
                continue;
            };
            let mut chunks = 0;
            let mut h: u64 = 0xcbf29ce484222325;
            for i in 0..1024 {
                let Some(c) = cell.chunk(i).filter(|c| c.get_zones_size() != 0) else {
                    continue;
                };
                chunks += 1;
                mix(&mut h, i as i32);
                mix(&mut h, c.get_zones_size() as i32);
                for zr in c.zones() {
                    mix(&mut h, zr.0 as i32);
                }
            }
            if chunks > 0 {
                let _ = writeln!(sb, "ZC {x} {y} {chunks} {h:x}");
            }
            for r in &cell.vehicle_zones {
                let _ = writeln!(sb, "V {x} {y} {}", vehicle(&g.vehicle_zones[r.0 as usize]));
            }
            for r in &cell.mannequin_zones {
                let z = &g.mannequin_zones[r.0 as usize];
                let _ = writeln!(
                    sb,
                    "M {x} {y} {} {} {} {} {} {} {}",
                    zone(&z.zone),
                    z.female,
                    dir(z.dir),
                    null(&z.mannequin_script),
                    null(&z.pose),
                    null(&z.skin),
                    null(&z.outfit)
                );
            }
            for r in &cell.animal_zones {
                let z = &g.animal_zones[r.0 as usize];
                let _ = writeln!(
                    sb,
                    "A {x} {y} {} {} {} {}",
                    zone(&z.zone),
                    null(&z.action),
                    null(&z.animal_type),
                    u8::from(z.spawn_animal)
                );
            }
            if let Some(zones) = &cell.world_gen_zones {
                let _ = writeln!(sb, "W {x} {y} {}", zones.len());
                for r in zones {
                    let z = &g.world_gen_zones[r.0 as usize];
                    let _ = writeln!(sb, "W {x} {y} {} {}", zone(&z.zone), u8::from(z.rocks));
                }
            }
            for t in &cell.room_tones {
                let _ = writeln!(
                    sb,
                    "T {x} {y} {} {} {} {} {}",
                    t.x,
                    t.y,
                    t.z,
                    null(&t.enum_value),
                    u8::from(t.entire_building)
                );
            }
        }
    }
    for p in &m.water_flow.points {
        let child = |c: Option<usize>| c.map_or("null".to_string(), |i| i.to_string());
        let _ = writeln!(
            sb,
            "F {} {} {} {} {} {}",
            p.x,
            p.y,
            p.radians.to_bits() as i32,
            p.speed.to_bits() as i32,
            child(p.kd_left),
            child(p.kd_right)
        );
    }
    for z in &m.water_flow.zones {
        let z: Vec<String> = z.iter().map(|v| (v.to_bits() as i32).to_string()).collect();
        let _ = writeln!(sb, "S {}", z.join(" "));
    }
    for [x, y, w, h] in &m.spawn_origins {
        let _ = writeln!(sb, "O {x} {y} {w} {h}");
    }
    let mut maps: Vec<_> = m.basements.iter().collect();
    maps.sort_by(|a, b| a.map_id.cmp(&b.map_id));
    for p in maps {
        let _ = writeln!(sb, "B {}", p.map_id);
        for (tag, list) in [
            ("BD", &p.basement_definitions),
            ("BA", &p.basement_access_definitions),
        ] {
            for d in list {
                let _ = writeln!(
                    sb,
                    "{tag} {} {} {} {} {} {}",
                    d.name,
                    d.width,
                    d.height,
                    d.stairx,
                    d.stairy,
                    u8::from(d.north)
                );
            }
        }
        for l in &p.basement_spawn_locations {
            let _ = writeln!(
                sb,
                "BL {} {} {} {} {} {} {} {} {} {}",
                l.x,
                l.y,
                l.z,
                l.w,
                l.h,
                l.stair_x,
                l.stair_y,
                u8::from(l.north),
                l.specific_basement
                    .as_ref()
                    .map_or("null".to_string(), |v| format!("[{}]", v.join(", "))),
                null(&l.access)
            );
        }
    }
    Ok(())
}

fn mapzones(root: &Path, scratch: &str, script: &Path) -> Result<String, String> {
    let script = std::fs::read_to_string(script).map_err(|e| e.to_string())?;
    let mut s = MenuSession::boot(root, scratch, 0, true)?;
    s.lm.load_dir_base("server")
        .map_err(|e| format!("LoadDirBase server: {e:?}"))?;
    s.lm.statics.state.game.borrow_mut().game_map = "Muldraugh, KY".into();
    let media = root.join("media");
    let mut g = IsoMetaGrid::default();
    let dirs = IsoMetaGrid::lot_directories(&media, "Muldraugh, KY");
    g.create_step1(&media, &dirs, (-250, -250, 250, 250))?;
    for e in g.load_all_cells(&mut |_| 1, &mut |_, _| Vec::new()) {
        eprintln!("{e}");
    }
    *s.lm.statics.state.map_zones.borrow_mut() = MapZones {
        grid: Some(g),
        ..Default::default()
    };
    let mut out = String::new();
    for _ in 0..2 {
        s.boot_errors.clear();
        s.fire("OnLoadMapZones", &[])?;
        for e in &s.boot_errors {
            eprintln!("{e}");
        }
        let _ = writeln!(out, "FIRED failed={}", s.boot_errors.len());
        dump(&s.lm.statics.state.map_zones.borrow(), &mut out)?;
    }
    s.run_lua(EMIT)?;
    let result = s.run_lua(&script);
    let table = KahluaTableImpl::rawget(&s.lm.env, &Object::str("mapzonesOut"));
    let Ok(Object::Table(t)) = table else {
        return Err("no output table".into());
    };
    let mut i = 1.0;
    while let Ok(o @ Object::String(_)) = KahluaTableImpl::rawget(&t, &Object::Number(i)) {
        let _ = writeln!(out, "{}", o.java_to_string());
        i += 1.0;
    }
    if let Err(e) = result {
        let _ = writeln!(out, "ERROR {e}");
    }
    let m = s.lm.statics.state.map_zones.borrow();
    for l in &m.log {
        eprintln!("{l}");
    }
    dump(&m, &mut out)?;
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, script] if case == "mapzones" => {
            Some(mapzones(Path::new(root), scratch, Path::new(script)))
        }
        _ => None,
    }
}
