//! pz-dump wgroads: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::iso_meta_grid::AlarmSettings;
use zomboid_engine::zombie::iso::iso_world::IsoWorld;

/// WgRoadsProbe on the port: the road network generator - RoadGenerator over the game's own `worldgen.roads`
/// config, the meta grid bounds of `IsoWorld::init` and WorldGenParams seeds set through setSeedString, with
/// getRoads over the fixed sample chunks. The Lua state is wgbiomes' (the dedicated server the probe runs in
/// loads the same media/lua/server/WorldGen/*.lua).
pub fn wgroads(root: &std::path::Path) -> Result<String, String> {
    use std::fmt::Write as _;
    use std::rc::Rc;
    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::game_window::ClientStartup;
    use zomboid_engine::zombie::iso::worldgen::roads::road_generator::RoadGenerator;
    use zomboid_engine::zombie::iso::worldgen::world_gen_params::WorldGenParams;
    use zomboid_engine::zombie::iso::worldgen::world_gen_reader::WorldGenReader;
    use zomboid_engine::zombie::lua::exposed_game;
    use zomboid_engine::zombie::lua::exposed_methods::sandbox_options_instance;
    use zomboid_engine::zombie::lua::lua_manager::LuaManager;
    // IsoWorld, AlarmSettings and RandAbstract come from the file's top-level imports.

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
    fn pt(x: f64, y: f64) -> String {
        format!("({} {})", d_hex(x), d_hex(y))
    }
    /// java.lang.Double.compare: the probe's Comparator.comparingDouble.
    fn jcmp(a: f64, b: f64) -> std::cmp::Ordering {
        match (a.is_nan(), b.is_nan()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            (false, false) => a.partial_cmp(&b).unwrap_or({
                if a == 0.0 && b == 0.0 && a.is_sign_negative() != b.is_sign_negative() {
                    if a.is_sign_negative() {
                        std::cmp::Ordering::Less
                    } else {
                        std::cmp::Ordering::Greater
                    }
                } else {
                    std::cmp::Ordering::Equal
                }
            }),
        }
    }

    // the meta grid of the real map, the way a dedicated server builds it (top-level imports for
    // IsoWorld/AlarmSettings/RandAbstract)
    let mut rand = RandAbstract::new(zomboid_engine::java::Random::new(12345));
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: 1,
        alarm_decay: 1,
    };
    let world = IsoWorld::init(root, "Muldraugh, KY", &|_| false, &alarm, None, &mut rand)
        .map_err(|e| format!("IsoWorld.init: {e}"))?;
    let (meta_min_x, meta_max_x, meta_min_y, meta_max_y) = (
        world.meta_grid.min_x,
        world.meta_grid.max_x,
        world.meta_grid.min_y,
        world.meta_grid.max_y,
    );
    drop(world);

    // the Lua state the server's own worldgen Lua fills
    let startup = ClientStartup::init(root).map_err(|e| format!("startup: {e}"))?;
    let mut lm =
        LuaManager::init_after(root, Some(Rc::new(startup))).map_err(|e| format!("init: {e:?}"))?;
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
        .load_road_config(&worldgen, "roads")
        .map_err(|e| format!("loadRoadConfig: {e:?}"))?;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "META {meta_min_x} {meta_max_x} {meta_min_y} {meta_max_y}"
    );
    let _ = writeln!(out, "CFG {}", config.len());
    for (name, c) in config.iter() {
        let _ = writeln!(
            out,
            "C {} proba={} p={} filter={}",
            esc(name),
            d_hex(c.proba_roads),
            d_hex(c.probability),
            d_hex(c.filter)
        );
    }

    let sample_chunks: [i32; 5] = [0, 30, 1574, -1, 1236];
    for seed in ["1", "42", "DeadOxideOracle"] {
        let mut params = WorldGenParams::default();
        params.set_seed_string(seed);
        let mut offset: i64 = 1000;
        let entries: Vec<(String, _)> = config
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        for (name, road_config) in entries {
            match RoadGenerator::new(
                params.get_seed(),
                road_config,
                offset,
                meta_min_x,
                meta_max_x,
                meta_min_y,
                meta_max_y,
                &params,
            ) {
                Err(e) => {
                    let message = e
                        .strip_prefix("java.lang.RuntimeException: ")
                        .unwrap_or(&e)
                        .to_string();
                    let _ = writeln!(
                        out,
                        "RG {} {offset} {} NEE {}",
                        esc(seed),
                        esc(&name),
                        esc(&message)
                    );
                }
                Ok(gen) => {
                    let mut pts: Vec<(f64, f64, usize)> = gen
                        .road_delaunay_points
                        .iter()
                        .enumerate()
                        .map(|(i, p)| (p.x, p.y, i))
                        .collect();
                    pts.sort_by(|a, b| {
                        jcmp(a.0, b.0).then_with(|| jcmp(a.1, b.1))
                    });
                    let mut fe: Vec<_> = gen.road_delaunay_edges_filtered.iter().collect();
                    fe.sort_by(|a, b| {
                        jcmp(a.a.x, b.a.x)
                            .then_with(|| jcmp(a.a.y, b.a.y))
                            .then_with(|| jcmp(a.b.x, b.b.x))
                            .then_with(|| jcmp(a.b.y, b.b.y))
                    });
                    let _ = writeln!(
                        out,
                        "RG {} {offset} {} pts={} edges={} filtered={} nexus={}",
                        esc(seed),
                        esc(&name),
                        gen.road_delaunay_points.len(),
                        gen.road_delaunay_edges.len(),
                        gen.road_delaunay_edges_filtered.len(),
                        gen.road_nexus.len()
                    );
                    for (x, y, _) in &pts {
                        let _ = writeln!(out, "PT {}", pt(*x, *y));
                    }
                    for e in &fe {
                        let _ = writeln!(
                            out,
                            "FE {} {} {}",
                            pt(e.a.x, e.a.y),
                            pt(e.b.x, e.b.y),
                            d_hex(e.mag_sqrt())
                        );
                    }
                    for (_, _, index) in &pts {
                        let n = &gen.road_nexus[*index];
                        let mut remotes: Vec<_> = n.delaunay_remotes.iter().collect();
                        remotes.sort_by_key(|r| (r.x, r.y));
                        let remotes_str = format!(
                            "[{}]",
                            remotes
                                .iter()
                                .map(|r| format!("({} {})", r.x, r.y))
                                .collect::<Vec<_>>()
                                .join(",")
                        );
                        let _ = writeln!(
                            out,
                            "NX {} {} remotes={}",
                            n.delaunay_point.x, n.delaunay_point.y, remotes_str
                        );
                    }
                    for cx in sample_chunks {
                        for cy in sample_chunks {
                            let mut roads: Vec<_> = gen.get_roads(cx, cy);
                            roads.sort_by(|a, b| {
                                (a.a.x, a.a.y, a.b.x, a.b.y).cmp(&(b.a.x, b.a.y, b.b.x, b.b.y))
                            });
                            for rd in roads {
                                let _ = writeln!(
                                    out,
                                    "RD {cx} {cy} ({} {})-({} {}) {} {} {} {} {}",
                                    rd.a.x,
                                    rd.a.y,
                                    rd.b.x,
                                    rd.b.y,
                                    rd.direction.name(),
                                    rd.ca.x,
                                    rd.ca.y,
                                    rd.cb.x,
                                    rd.cb.y
                                );
                            }
                        }
                    }
                }
            }
            offset += 1000;
        }
    }

    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("wgroads") if a.len() == 3 => wgroads(Path::new(&a[2])),
        _ => return None,
    })
}
