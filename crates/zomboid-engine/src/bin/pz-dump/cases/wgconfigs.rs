//! pz-dump wgconfigs: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;

/// WgConfigsProbe on the port: the WorldGenReader loaders wgbiomes left out - loadStaticModules (with the
/// inline loadBiome and loadPrefab), loadVeinsConfig, loadRoadConfig, loadAnimalsPath, loadBiomeMapConfig -
/// and the zombie_voronoi entries, over the same Lua state as wgbiomes.
pub fn wgconfigs(root: &std::path::Path, cache_dir: &str) -> Result<String, String> {
    use std::fmt::Write as _;
    use std::rc::Rc;
    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::game_window::ClientStartup;
    use zomboid_engine::zombie::iso::worldgen::maps::biome_map_entry::BiomeMapEntry;
    use zomboid_engine::zombie::iso::worldgen::world_gen_reader::WorldGenReader;
    use zomboid_engine::zombie::lua::exposed_game;
    use zomboid_engine::zombie::lua::exposed_methods::sandbox_options_instance;
    use zomboid_engine::zombie::lua::lua_manager::LuaManager;

    fn esc(s: &str) -> String {
        let mut b = String::from("\"");
        for c in s.encode_utf16() {
            if (0x20..0x7f).contains(&c) && c != u16::from(b'"') && c != u16::from(b'\\') {
                b.push(char::from(c as u8));
            } else {
                let _ = write!(b, "\\u{c:04x}");
            }
        }
        b.push('"');
        b
    }
    fn d_hex(d: f64) -> String {
        format!("d{:016x}", d.to_bits())
    }
    fn f_hex(f: f32) -> String {
        format!("f{:08x}", f.to_bits())
    }
    fn names(list: &[String]) -> String {
        format!(
            "[{}]",
            list.iter().map(|s| esc(s)).collect::<Vec<_>>().join(",")
        )
    }
    fn tiles(list: &[zomboid_engine::zombie::iso::worldgen::biomes::tile_group::TileGroup]) -> String {
        let mut b = String::from("[");
        for (i, g) in list.iter().enumerate() {
            if i > 0 {
                b.push(',');
            }
            let _ = write!(b, "{}x{} {}", g.sx, g.sy, names(&g.tiles));
        }
        b.push(']');
        b
    }
    fn ints(list: &[i32]) -> String {
        format!("[{}]", list.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","))
    }
    fn rows(rows: &[Vec<i32>]) -> String {
        format!(
            "[{}]",
            rows.iter().map(|r| ints(r)).collect::<Vec<_>>().join(",")
        )
    }
    fn rawget_is_nil(table: &zomboid_engine::se::krka::kahlua::vm::object::TableRef, key: &str) -> Result<bool, String> {
        Ok(KahluaTableImpl::rawget(table, &Object::str(key))
            .map_err(|e| format!("{e:?}"))?
            .is_nil())
    }
    fn env_table(
        lm: &LuaManager,
        key: &str,
    ) -> Option<zomboid_engine::se::krka::kahlua::vm::object::TableRef> {
        match KahluaTableImpl::rawget(&lm.env, &Object::str(key)) {
            Ok(Object::Table(t)) => Some(t),
            _ => None,
        }
    }
    /// The KEYS line's check: the original prints "table" for any non-null rawget (it only checks `== null`).
    fn env_is_nil(lm: &LuaManager, key: &str) -> Result<bool, String> {
        Ok(KahluaTableImpl::rawget(&lm.env, &Object::str(key))
            .map_err(|e| format!("{e:?}"))?
            .is_nil())
    }

    let startup = ClientStartup::init(root).map_err(|e| format!("startup: {e}"))?;
    let mut lm =
        LuaManager::init_after(root, Some(Rc::new(startup))).map_err(|e| format!("init: {e:?}"))?;
    *lm.statics.cache_dir.borrow_mut() = Some(cache_dir.to_string());
    exposed_game::init_shared(&lm.statics).map_err(|e| format!("initShared: {e}"))?;
    for dir in ["shared", "server"] {
        lm.load_dir_base(dir)
            .map_err(|e| format!("LoadDirBase {dir}: {e:?}"))?;
    }
    let worldgen = match KahluaTableImpl::rawget(&lm.env, &Object::str("worldgen"))
        .map_err(|e| format!("worldgen: {e:?}"))?
    {
        Object::Table(t) => t,
        _ => return Err("worldgen table missing from the Lua environment".into()),
    };
    let so = sandbox_options_instance(&lm.statics, &mut lm.thread)
        .map_err(|e| format!("SandboxOptions.instance: {e:?}"))?;
    let so_borrowed = so.0.borrow();
    let reader = WorldGenReader {
        sandbox: &so_borrowed,
    };
    let mut out = String::new();

    let key = |nil: bool| -> &'static str {
        if nil {
            "nil"
        } else {
            "table"
        }
    };
    let _ = writeln!(
        out,
        "KEYS static_modules={} veins={} roads={} animals={} biome_map={} zombie_voronoi={}",
        key(rawget_is_nil(&worldgen, "static_modules")?),
        key(rawget_is_nil(&worldgen, "veins")?),
        key(rawget_is_nil(&worldgen, "roads")?),
        key(env_is_nil(&lm, "animals_path_config")?),
        key(env_is_nil(&lm, "biome_map_config")?),
        key(env_is_nil(&lm, "zombie_voronoi")?)
    );

    // static modules
    let modules = reader
        .load_static_modules(&worldgen, "static_modules")
        .map_err(|e| format!("loadStaticModules: {e:?}"))?;
    let _ = writeln!(out, "STATIC {}", modules.len());
    for (i, m) in modules.iter().enumerate() {
        let _ = writeln!(out, "SM {} {} {} {} {}", i + 1, m.xmin, m.xmax, m.ymin, m.ymax);
        match &m.biome {
            None => {
                let _ = writeln!(out, "SM {} BIOME nil", i + 1);
            }
            Some(b) => {
                let _ = writeln!(
                    out,
                    "SM {} BIOME parent={} gen={} zombies={}",
                    i + 1,
                    match &b.parent {
                        Some(p) => esc(p),
                        None => "nil".to_string(),
                    },
                    i32::from(b.generate),
                    f_hex(b.zombies)
                );
            }
        }
        match &m.prefab {
            None => {
                let _ = writeln!(out, "SM {} PREFAB nil", i + 1);
            }
            Some(p) => {
                let _ = writeln!(
                    out,
                    "SM {} PREFAB {}x{} tiles={} zombies={} cats=[{}]",
                    i + 1,
                    p.get_x(),
                    p.get_y(),
                    p.tiles_len(),
                    f_hex(p.get_zombies()),
                    p.get_categories().join(", ")
                );
                for (j, tile) in p.tiles_iter().enumerate() {
                    let _ = writeln!(out, "PT {} {} {}", i + 1, j + 1, esc(tile));
                }
                for (category, schematic_rows) in p.schematic_iter() {
                    let _ = writeln!(out, "PF {} {} {}", i + 1, esc(category), rows(schematic_rows));
                }
            }
        }
    }

    // veins
    let veins = reader
        .load_veins_config(&worldgen, "veins")
        .map_err(|e| format!("loadVeinsConfig: {e:?}"))?;
    let _ = writeln!(out, "VEINS {}", veins.len());
    for (name, c) in veins.iter() {
        let _ = writeln!(
            out,
            "V {} cr={} cp={} amin={} amax={} dmin={} dmax={} delta={} ap={} p={}",
            esc(name),
            c.center_radius,
            f_hex(c.center_prob),
            c.arms_amount_min,
            c.arms_amount_max,
            c.arms_dist_min,
            c.arms_dist_max,
            c.arms_delta_angle,
            f_hex(c.arms_prob),
            f_hex(c.probability)
        );
        let _ = writeln!(out, "VT {} {}", esc(name), tiles(&c.tiles));
    }

    // roads
    let roads = reader
        .load_road_config(&worldgen, "roads")
        .map_err(|e| format!("loadRoadConfig: {e:?}"))?;
    let _ = writeln!(out, "ROADS {}", roads.len());
    for (name, c) in roads.iter() {
        let _ = writeln!(
            out,
            "R {} proba={} p={} filter={}",
            esc(name),
            d_hex(c.proba_roads),
            d_hex(c.probability),
            d_hex(c.filter)
        );
        let _ = writeln!(out, "RT {} {}", esc(name), tiles(&c.tiles));
    }

    // animals paths
    match env_table(&lm, "animals_path_config") {
        None => {
            let _ = writeln!(out, "ANIMALS nil");
        }
        Some(table) => {
            let animals = reader
                .load_animals_path(&table)
                .map_err(|e| format!("loadAnimalsPath: {e:?}"))?;
            let _ = writeln!(out, "ANIMALS {}", animals.len());
            for (i, c) in animals.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "A {} {} count={} chance={} points={} radius={} extension={} extchance={} hash={}",
                    i + 1,
                    esc(&c.animal_type),
                    c.count,
                    f_hex(c.chance),
                    ints(&c.points),
                    ints(&c.radius),
                    ints(&c.extension),
                    f_hex(c.extension_chance),
                    c.get_name_hash()
                );
            }
        }
    }

    // biome map
    match env_table(&lm, "biome_map_config") {
        None => {
            let _ = writeln!(out, "BIOME_MAP nil");
        }
        Some(table) => {
            let biome_map: zomboid_engine::java::JavaIntHashMap<BiomeMapEntry> = reader
                .load_biome_map_config(&table)
                .map_err(|e| format!("loadBiomeMapConfig: {e:?}"))?;
            let _ = writeln!(out, "BIOME_MAP {}", biome_map.len());
            for (pixel, m) in biome_map.iter() {
                let _ = writeln!(
                    out,
                    "M {} {} {} {}",
                    pixel,
                    m.biome.as_deref().map(esc).unwrap_or("nil".into()),
                    m.ore.as_deref().map(esc).unwrap_or("nil".into()),
                    m.zone.as_deref().map(esc).unwrap_or("nil".into())
                );
            }
        }
    }

    // zombie voronoi
    match env_table(&lm, "zombie_voronoi") {
        None => {
            let _ = writeln!(out, "ZVORONOI nil");
        }
        Some(table) => {
            let entries = zomboid_engine::zombie::iso::worldgen::zombie::zombie_voronoi_reader::get_entries(&table)
                .map_err(|e| format!("getEntries: {e:?}"))?;
            let _ = writeln!(out, "ZVORONOI {}", entries.len());
            for (i, e) in entries.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "Z {} points={} closest={} scale={} cutoff={}",
                    i + 1,
                    e.number_points,
                    e.closest_point.name(),
                    d_hex(e.scale),
                    d_hex(e.cutoff)
                );
            }
        }
    }

    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("wgconfigs") if a.len() == 4 => wgconfigs(Path::new(&a[2]), &a[3]),
        _ => return None,
    })
}
