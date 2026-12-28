//! pz-dump wgvoronoi: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;

/// `SandboxOptions.instance.<name>.getValue()` for a boolean option, resolved from the Lua state the wg*
/// probes' shared setup leaves (the option at its loaded value). `None`: not a boolean option (or missing).
fn sandbox_option_bool(
    lm: &mut zomboid_engine::zombie::lua::lua_manager::LuaManager,
    name: &str,
) -> Option<bool> {
    use zomboid_engine::zombie::lua::exposed_methods::sandbox_options_instance;
    use zomboid_engine::zombie::sandbox_options::Value;
    let so = sandbox_options_instance(&lm.statics, &mut lm.thread).ok()?;
    let so = so.0.borrow();
    match so.get(name) {
        Some(Value::Boolean(b)) => Some(*b),
        _ => None,
    }
}

/// WgVoronoiProbe on the port: the zombie-density Voronoi noise - getVoronois over the game's own
/// `zombie_voronoi` table, evaluateCellNoise / evaluateCellCutoff for the fixed seeds and cells, the cache,
/// releaseCell and the HashUtil values, over the wgbiomes Lua state.
pub fn wgvoronoi(root: &std::path::Path, cache_dir: &str) -> Result<String, String> {
    use std::fmt::Write as _;
    use std::rc::Rc;
    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::game_window::ClientStartup;
    use zomboid_engine::zombie::iso::worldgen::zombie::hash_util::hash2d;
    use zomboid_engine::zombie::iso::worldgen::zombie::zombie_voronoi::ZombieVoronoi;
    use zomboid_engine::zombie::iso::worldgen::zombie::zombie_voronoi_reader::get_entries;
    use zomboid_engine::zombie::lua::exposed_game;
    use zomboid_engine::zombie::lua::lua_manager::LuaManager;

    fn d_hex(d: f64) -> String {
        format!("d{:016x}", d.to_bits())
    }
    fn row(noise: &[f64], y: usize) -> String {
        let mut b = String::new();
        for x in 0..32 {
            if x > 0 {
                b.push(',');
            }
            let _ = write!(b, "{}", d_hex(noise[x + y * 32]));
        }
        b
    }

    const SEEDS: [i64; 6] = [1, 42, -1, 2147483647, i64::MIN, 0x1234567890ABCDEF];
    const ROWS: [usize; 4] = [0, 10, 21, 31];
    const CELLS: [(i32, i32); 4] = [(0, 0), (1, -1), (31, 32), (-5, 7)];

    let startup = ClientStartup::init(root).map_err(|e| format!("startup: {e}"))?;
    let mut lm =
        LuaManager::init_after(root, Some(Rc::new(startup))).map_err(|e| format!("init: {e:?}"))?;
    *lm.statics.cache_dir.borrow_mut() = Some(cache_dir.to_string());
    exposed_game::init_shared(&lm.statics).map_err(|e| format!("initShared: {e}"))?;
    for dir in ["shared", "server"] {
        lm.load_dir_base(dir)
            .map_err(|e| format!("LoadDirBase {dir}: {e:?}"))?;
    }
    let table = match KahluaTableImpl::rawget(&lm.env, &Object::str("zombie_voronoi"))
        .map_err(|e| format!("zombie_voronoi: {e:?}"))?
    {
        Object::Table(t) => t,
        _ => return Err("zombie_voronoi table missing from the Lua environment".into()),
    };
    // SandboxOptions.instance.zombieVoronoiNoise.getValue() (the option exists in every table; its default
    // is true)
    let noise_option = sandbox_option_bool(&mut lm, "ZombieVoronoiNoise").unwrap_or(true);
    let entries =
        get_entries(&table).map_err(|e| format!("getEntries: {e:?}"))?;
    let mut out = String::new();
    let _ = writeln!(out, "NOISE {}", i32::from(noise_option));
    let _ = writeln!(
        out,
        "ENTRIES {}",
        ZombieVoronoi::get_voronois(0, &table)
            .map_err(|e| format!("getVoronois: {e:?}"))?
            .len()
    );

    for seed in SEEDS {
        let mut voronois = ZombieVoronoi::get_voronois(seed, &table)
            .map_err(|e| format!("getVoronois: {e:?}"))?;
        for (i, v) in voronois.iter_mut().enumerate() {
            let e = &entries[i];
            let _ = writeln!(
                out,
                "ZV {seed} {i} points={} closest={} scale={} cutoff={}",
                e.number_points,
                e.closest_point.name(),
                d_hex(e.scale),
                d_hex(e.cutoff)
            );
            for (cx, cy) in CELLS {
                // the first evaluation is kept as an owned copy - the later calls (releaseCell
                // included) need v mutably again, and the Java probe only reads its values
                let first: Vec<f64> = v
                    .evaluate_cell_noise(cx, cy)
                    .map_err(|e| format!("evaluateCellNoise: {e:?}"))?
                    .to_vec();
                let _ = v
                    .evaluate_cell_noise(cx, cy)
                    .map_err(|e| format!("evaluateCellNoise: {e:?}"))?;
                let _ = writeln!(out, "CELL {seed} {i} {cx} {cy} cached=1");
                for y in ROWS {
                    let _ = writeln!(out, "CN {seed} {i} {cx} {cy} {y} {}", row(&first, y));
                }
                let cutoff = v
                    .evaluate_cell_cutoff(cx, cy, noise_option)
                    .map_err(|e| format!("evaluateCellCutoff: {e:?}"))?;
                let _ = writeln!(
                    out,
                    "CUTOFF {seed} {i} {cx} {cy} 10 {}",
                    row(&cutoff, 10)
                );
                let cutoff_x = v
                    .evaluate_cell_cutoff_with(cx, cy, 0.15)
                    .map_err(|e| format!("evaluateCellCutoff: {e:?}"))?;
                let _ = writeln!(
                    out,
                    "CUTOFFX {seed} {i} {cx} {cy} c={} {}",
                    d_hex(0.15),
                    row(&cutoff_x, 10)
                );
                v.release_cell(cx, cy);
                let third = v
                    .evaluate_cell_noise(cx, cy)
                    .map_err(|e| format!("evaluateCellNoise: {e:?}"))?;
                // released-eq is the Java probe's Arrays.equals(first, third) - content equality
                let _ = writeln!(
                    out,
                    "CELL {seed} {i} {cx} {cy} released-eq={}",
                    i32::from(first[..] == *third)
                );
            }
        }
    }

    // the section hash, directly
    let _ = writeln!(out, "H2D start");
    let hseeds: [i64; 4] = [0, 1, -1, 1234567890123];
    let hxs: [i64; 6] = [0, 1, -1, 255, 1000000, -999999999];
    for hs in hseeds {
        for hx in hxs {
            let _ = writeln!(
                out,
                "H2D {hs} {hx} {} {}",
                hx.wrapping_mul(2),
                hash2d(hs, hx, hx.wrapping_mul(2))
            );
        }
    }
    for hx in hxs {
        let _ = writeln!(
            out,
            "H2D {} {hx} {} {}",
            i64::MIN,
            hx.wrapping_sub(7),
            hash2d(i64::MIN, hx, hx.wrapping_sub(7))
        );
    }

    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("wgvoronoi") if a.len() == 4 => wgvoronoi(Path::new(&a[2]), &a[3]),
        _ => return None,
    })
}
