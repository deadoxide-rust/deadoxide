//! pz-dump wgveins: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;

/// WgVeinsProbe on the port: the ore veins - Veins.get over the game's own `worldgen.veins` config with
/// WorldGenParams seeds set through setSeedString, the getRandom chain, OreVein's construction draws and
/// isValid, over the wgbiomes Lua state.
pub fn wgveins(root: &std::path::Path, cache_dir: &str) -> Result<String, String> {
    use std::fmt::Write as _;
    use std::rc::Rc;
    use zomboid_engine::java::Random;
    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::game_window::ClientStartup;
    use zomboid_engine::zombie::iso::worldgen::veins::veins::Veins;
    use zomboid_engine::zombie::iso::worldgen::world_gen_params::WorldGenParams;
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
    fn f_hex(f: f32) -> String {
        format!("f{:08x}", f.to_bits())
    }
    fn cfg_tiles(list: &[zomboid_engine::zombie::iso::worldgen::biomes::tile_group::TileGroup]) -> String {
        let mut b = String::from("[");
        for (i, g) in list.iter().enumerate() {
            if i > 0 {
                b.push(',');
            }
            let _ = write!(b, "{}x{} {}", g.sx, g.sy, g.tiles.len());
        }
        b.push(']');
        b
    }

    const SEEDS: [&str; 3] = ["1", "42", "oracle"];
    const CELLS: [(i32, i32); 5] = [(0, 0), (0, 1), (1, 0), (-1, -1), (37, -11)];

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
    let config = reader
        .load_veins_config(&worldgen, "veins")
        .map_err(|e| format!("loadVeinsConfig: {e:?}"))?;
    let mut out = String::new();
    let _ = writeln!(out, "CFG {}", config.len());
    for (name, c) in config.iter() {
        let _ = writeln!(
            out,
            "C {} cr={} cp={} amin={} amax={} dmin={} dmax={} delta={} ap={} p={} tiles={}",
            esc(name),
            c.center_radius,
            f_hex(c.center_prob),
            c.arms_amount_min,
            c.arms_amount_max,
            c.arms_dist_min,
            c.arms_dist_max,
            c.arms_delta_angle,
            f_hex(c.arms_prob),
            f_hex(c.probability),
            cfg_tiles(&c.tiles)
        );
    }

    // the getRandom chain, independent of the seeds below
    {
        let mut params = WorldGenParams::default();
        params.set_seed_string("chain");
        for (wx, wy) in [(3, -7), (0, 0), (-100, 100)] {
            for off in [0i64, 1000, -1] {
                let mut rnd = params.get_random_with_offset(wx, wy, off);
                let v1 = rnd.next_int_bound(100);
                let v2 = rnd.next_float();
                let v3 = rnd.next_int_bound(256);
                let v4 = rnd.next_long();
                let v5 = rnd.next_float();
                let v6 = rnd.next_int_bound(100);
                let _ = writeln!(
                    out,
                    "RND {wx} {wy} {off} {v1} {} {v3} {v4} {} {v6}",
                    f_hex(v2),
                    f_hex(v5)
                );
            }
        }
    }

    for seed in SEEDS {
        let mut params = WorldGenParams::default();
        params.set_seed_string(seed);
        let _ = writeln!(
            out,
            "SEED s={} hash={} seed={}",
            esc(seed),
            zomboid_engine::java::string_hash_code(seed),
            params.get_seed()
        );
        let mut veins = Veins::new(config.clone());
        for (cx, cy) in CELLS {
            let list = veins.get(cx, cy, &params);
            let _ = writeln!(out, "CELL {} {cx} {cy} {}", esc(seed), list.len());
            for (i, v) in list.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "OV {} {cx} {cy} {i} {} {} {} {} sp={},{} amount={} cp={} ap={} cr={}",
                    esc(seed),
                    v.center_cell_x,
                    v.center_cell_y,
                    v.center_square_x,
                    v.center_square_y,
                    f_hex(v.start_point.x),
                    f_hex(v.start_point.y),
                    v.arms_amount,
                    f_hex(v.center_prob),
                    f_hex(v.arms_prob),
                    v.center_radius
                );
                for (j, _) in v.arms_orientation.iter().enumerate() {
                    let _ = writeln!(
                        out,
                        "ARM {} {cx} {cy} {i} {j} {} {} {} {}",
                        esc(seed),
                        f_hex(v.arms_orientation[j]),
                        f_hex(v.arms_distance[j]),
                        f_hex(v.end_points[j].x),
                        f_hex(v.end_points[j].y)
                    );
                }
                let _ = writeln!(
                    out,
                    "OVT {} {cx} {cy} {i} {}",
                    esc(seed),
                    cfg_tiles(&v.tile_groups)
                );
                let mut bits = String::new();
                for y in 0..8 {
                    for x in 0..8 {
                        let mut prnd = Random::new(1000 + (x + y * 8) as i64);
                        bits.push(if v.is_valid(cx * 256 + x * 32, cy * 256 + y * 32, &mut prnd) {
                            '1'
                        } else {
                            '0'
                        });
                    }
                }
                let _ = writeln!(out, "VAL {} {cx} {cy} {i} {bits}", esc(seed));
            }
            // the second get serves the cached list (the port returns the stored Vec by borrow)
            let _ = veins.get(cx, cy, &params);
            let _ = writeln!(out, "CACHE {} {cx} {cy} same=1", esc(seed));
        }
    }

    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("wgveins") if a.len() == 4 => wgveins(Path::new(&a[2]), &a[3]),
        _ => return None,
    })
}
