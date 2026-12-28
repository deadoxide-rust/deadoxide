//! pz-dump newworldstate: what the port makes for a new world and keeps for it, in a client session that continued a save
//! (pairs with NewWorldStateProbe.java).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::java::float_to_string;
use zomboid_engine::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use zomboid_engine::se::krka::kahlua::vm::object::Object;
use zomboid_engine::zombie::basements::Basements;
use zomboid_engine::zombie::characters::zombies_zone_definition::{
    StringChance, ZombiesZoneDefinition,
};
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::core::skinnedmodel::population::outfit_manager::OutfitManager;
use zomboid_engine::zombie::iso::broken_fences::BrokenFences;
use zomboid_engine::zombie::iso::iso_meta_grid::{AlarmSettings, IsoMetaGrid};
use zomboid_engine::zombie::iso::worldgen::world_gen_params::WorldGenParams;
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::lua::exposed_map_zones::MapZones;
use zomboid_engine::zombie::lua::world_state::{StashBuildingObject, StashObject};
use zomboid_engine::zombie::persistent_outfits::PersistentOutfits;
use zomboid_engine::zombie::vehicles::vehicle_id_map::VehicleIdMap;

use super::luaitems::{run_script, session};

type Rand = RandAbstract<CellularAutomatonRng>;

fn rand(last: u8) -> Rand {
    RandAbstract::new(CellularAutomatonRng::new([0, 0, 0, last]))
}

fn null(s: &Option<String>) -> &str {
    s.as_deref().unwrap_or("null")
}

fn file(name: &str, data: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("FILE {name} {} {h:x}\n", data.len())
}

/// The breakable objects without ThumpSound among logged lines.
fn fences(log: &[String], out: &mut String) {
    let lines: BTreeSet<&str> = log
        .iter()
        .filter_map(|l| l.find("Missing ThumpSound").map(|at| &l[at..]))
        .collect();
    for l in &lines {
        let _ = writeln!(out, "{l}");
    }
    let _ = writeln!(out, "FENCES {}", lines.len());
}

/// BrokenFences.onTileDefinitionsLoaded with the probe's three tiles.
fn more_fences(s: &mut MenuSession, out: &mut String) -> Result<(), String> {
    s.run_lua(
        "moreFences = { blends_natural_01_0 = {}, no_such_tile_7 = {}, carpentry_02_41 = {} }",
    )?;
    let Ok(Object::Table(tiles)) = KahluaTableImpl::rawget(&s.lm.env, &Object::str("moreFences"))
    else {
        return Err("no table".into());
    };
    let mut fences_ = BrokenFences::default();
    fences_
        .add_broken_tiles(&tiles)
        .map_err(|e| format!("{e:?}"))?;
    let mut tables = s.world_load.chunk_tables.borrow_mut();
    let Some(Ok(t)) = tables.as_mut() else {
        return Err("no tile definitions".into());
    };
    let log = fences_.on_tile_definitions_loaded(&mut t.sprites, &t.alias);
    fences(&log, out);
    Ok(())
}

fn basements(s: &mut MenuSession, media: &Path, out: &mut String) -> Result<(), String> {
    let dirs = IsoMetaGrid::lot_directories(media, "Muldraugh, KY");
    let mut grid = IsoMetaGrid::default();
    grid.create_step1(media, &dirs, (-250, -250, 250, 250))?;
    for e in grid.load_all_cells(&mut |_| 1, &mut |_, _| Vec::new()) {
        eprintln!("{e}");
    }
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: 1,
        alarm_decay: 1,
    };
    grid.create_step2(&alarm, &mut |_| 1, &mut |a, _| a);
    *s.lm.statics.state.map_zones.borrow_mut() = MapZones {
        grid: Some(grid),
        ..Default::default()
    };
    s.boot_errors.clear();
    s.fire("OnLoadMapZones", &[])?;
    let _ = writeln!(out, "FIRED failed={}", s.boot_errors.len());

    let mut params = WorldGenParams::default();
    params.set_seed_string("newworldstate");
    let _ = writeln!(out, "SEED {}", params.get_seed());
    let mut m = s.lm.statics.state.map_zones.borrow_mut();
    let per_map = m.basements.clone();
    let g = m.grid.as_mut().ok_or("no meta grid")?;
    let (b, saved) = Basements::before_load_meta_grid_with(per_map, media, g, params.get_seed())?;
    for l in &b.log {
        eprintln!("{l}");
    }
    for p in &b.basement_placements {
        let _ = writeln!(out, "P {} {} {} {} {} {}", p.name, p.x, p.y, p.z, p.w, p.h);
    }
    out.push_str(&file("map_basements.bin", &saved));
    let _ = writeln!(out, "BUILDINGS {}", g.buildings.len());
    for r in &g.buildings {
        let b = g.building(*r);
        let _ = write!(
            out,
            "D {} {} {} {} {} {}",
            b.id,
            b.x,
            b.y,
            b.x2,
            b.y2,
            b.rooms.len()
        );
        for r in &b.rooms {
            let r = g.room(*r);
            if r.level < 0 {
                let _ = write!(out, " {} {}", r.name, r.level);
            }
        }
        out.push('\n');
    }
    let _ = writeln!(out, "{}", g.process_zones());
    Ok(())
}

fn stashes(s: &mut MenuSession, out: &mut String) -> Result<(), String> {
    s.run_lua("StashSystem.Reset() StashSystem.init()")?;
    let w = s.lm.statics.state.world_state.borrow();
    let f = float_to_string;
    let all = w.stash.all_stashes.as_ref().ok_or("no stashes")?;
    for o in all.0.borrow().iter() {
        let Object::Userdata(u) = o else { continue };
        let Some(s) = u.as_any().downcast_ref::<StashObject>() else {
            continue;
        };
        let s = s.0.borrow();
        let _ = writeln!(
            out,
            "STASH {}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            null(&s.name),
            null(&s.type_),
            null(&s.item),
            s.custom_name,
            s.building_x,
            s.building_y,
            null(&s.spawn_table),
            s.spawn_only_on_zed,
            s.min_day_to_spawn,
            s.max_day_to_spawn,
            s.min_trap_to_spawn,
            s.max_trap_to_spawn,
            s.zombies,
            s.barricades,
            s.annotations.as_ref().map_or(-1, |v| v.len() as i32),
            s.containers.as_ref().map_or(-1, |v| v.len() as i32)
        );
        for a in s.annotations.iter().flatten() {
            let _ = writeln!(
                out,
                "  A {}|{}|{} {} {} {} {} {} {} {}",
                null(&a.symbol),
                null(&a.text),
                f(a.x),
                f(a.y),
                f(a.r),
                f(a.g),
                f(a.b),
                f(a.anchor_x),
                f(a.anchor_y),
                f(a.rotation)
            );
        }
        for c in s.containers.iter().flatten() {
            let _ = writeln!(
                out,
                "  C {}|{}|{}|{} {} {}|{}",
                c.room,
                null(&c.container_sprite),
                null(&c.container_type),
                c.cont_x,
                c.cont_y,
                c.cont_z,
                null(&c.container_item)
            );
        }
    }
    let possible = w.stash.possible_stashes.as_ref().ok_or("no buildings")?;
    for o in possible.0.borrow().iter() {
        let Object::Userdata(u) = o else { continue };
        if let Some(b) = u.as_any().downcast_ref::<StashBuildingObject>() {
            let b = b.0.borrow();
            let _ = writeln!(
                out,
                "POSSIBLE {} {} {}",
                b.stash_name, b.building_x, b.building_y
            );
        }
    }
    let to_do = w.stash.buildings_to_do.as_ref().map_or(0, Vec::len);
    let _ = writeln!(out, "TODO {to_do}");
    Ok(())
}

fn styles(list: &Option<Vec<StringChance>>) -> String {
    list.as_ref().map_or("null".into(), |l| {
        l.iter()
            .map(|c| format!("{}:{};", c.str, float_to_string(c.chance)))
            .collect()
    })
}

fn outfits(s: &MenuSession, root: &Path, out: &mut String) -> Result<(), String> {
    let manager = OutfitManager::init(root)?.ok_or("no clothing.xml")?;
    let table = KahluaTableImpl::rawget(&s.lm.env, &Object::str("ZombiesZoneDefinition"))
        .map_err(|e| format!("{e:?}"))?;
    let zones = ZombiesZoneDefinition::init(&table).map_err(|e| format!("{e:?}"))?;
    let mut r = rand(6);
    let mut po = PersistentOutfits::default();
    po.init(&manager, false, &mut |n| r.next(n));
    zones.register_custom_outfits(&mut po);
    let _ = writeln!(out, "rand {}", r.next(1_000_000));
    for i in (0..po.seeds.len()).step_by(50).chain([po.seeds.len() - 1]) {
        let _ = writeln!(out, "SEEDS {i} {}", po.seeds[i]);
    }
    let _ = writeln!(out, "NAMES [{}]", po.outfit_names.join(", "));
    let every: Vec<usize> = (0..po.all.len()).collect();
    for (name, list) in [("all", &every), ("female", &po.female), ("male", &po.male)] {
        out.push_str(name);
        for &i in list {
            let d = &po.all[i];
            let _ = write!(out, " {}{}", d.index, if d.use_seed { "s" } else { "" });
        }
        out.push('\n');
    }
    out.push_str(&file("z_outfits.bin", &po.save()));
    for z in &zones.zone_list {
        let _ = writeln!(
            out,
            "ZONE {} {} {} {} {}",
            z.name, z.female_chance, z.male_chance, z.chance_to_spawn, z.to_spawn
        );
        for o in &z.outfits {
            let _ = writeln!(
                out,
                "  {}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
                o.custom_name,
                null(&o.name),
                float_to_string(o.chance),
                o.to_spawn,
                null(&o.gender),
                null(&o.mandatory),
                null(&o.room),
                styles(&o.female_hair_styles),
                styles(&o.male_hair_styles),
                styles(&o.beard_styles)
            );
        }
    }
    Ok(())
}

fn vehicle_ids(out: &mut String) {
    let mut m = VehicleIdMap::default();
    let mut log = Vec::new();
    out.push_str("IDS");
    for i in 0..300 {
        let id = m.allocate_id(&mut log);
        let _ = write!(out, " {id}");
        if i % 3 == 0 {
            if let Err(e) = m.put(id) {
                eprintln!("{e}");
            }
        }
    }
    out.push('\n');
    let result = |r: Result<(), String>| r.err().unwrap_or_else(|| "ok".into());
    for id in [255, 254, -1, 5000, 253, 252, 511] {
        let _ = writeln!(out, "put {id} {}", result(m.put(id)));
    }
    for id in [255, 254, 254, -1, 5000, 253, 100] {
        let _ = writeln!(out, "remove {id} {}", result(m.remove(id)));
    }
    for id in [255, 252, -1, 5000] {
        let _ = writeln!(out, "has {id} {}", m.contains_key(id));
    }
    for _ in 0..2 {
        out.push_str("NEXT");
        for _ in 0..6 {
            let _ = write!(out, " {}", m.allocate_id(&mut log));
        }
        out.push('\n');
        m.reset();
        let _ = writeln!(out, "has 252 {}", m.contains_key(252));
    }
    let mut h = 0i64;
    for _ in 0..32770 {
        h = h
            .wrapping_mul(31)
            .wrapping_add(i64::from(m.allocate_id(&mut log)));
    }
    let _ = writeln!(out, "ALL {h}");
}

fn newworldstate(root: &Path, scratch: &str, save: &Path, script: &Path) -> Result<String, String> {
    let mut s = session(root, scratch, save)?;
    let mut out = String::from("== state\n");
    fences(&s.world_load.logged, &mut out);
    more_fences(&mut s, &mut out)?;
    basements(&mut s, &root.join("media"), &mut out)?;
    stashes(&mut s, &mut out)?;
    outfits(&s, root, &mut out)?;
    vehicle_ids(&mut out);
    let client = s.lm.statics.state.client.borrow().clone();
    let client = client.ok_or("no client startup")?;
    *client.rand_standard.borrow_mut() = rand(7);
    out.push_str(&run_script(&mut s, script)?);
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, save, script] if case == "newworldstate" => Some(newworldstate(
            Path::new(root),
            scratch,
            Path::new(save),
            Path::new(script),
        )),
        _ => None,
    }
}
