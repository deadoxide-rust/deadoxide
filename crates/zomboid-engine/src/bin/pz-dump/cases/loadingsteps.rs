//! pz-dump loadingsteps: the ported loading steps that keep a state (pairs with LoadingStepsProbe.java, same lines).

use std::fmt::Write as _;
use std::path::Path;
use std::rc::Rc;

use zomboid_engine::java::float_to_string as f;
use zomboid_engine::zombie::core::color::Color;
use zomboid_engine::zombie::core::frame_buffers::FrameBuffers;
use zomboid_engine::zombie::core::textures::multi_texture_fbo2::MultiTextureFbo2;
use zomboid_engine::zombie::core::textures::texture::{TextureRef, Textures};
use zomboid_engine::zombie::iso::iso_puddles::IsoPuddles;
use zomboid_engine::zombie::iso::iso_water::IsoWater;
use zomboid_engine::zombie::iso::los_util::LosUtil;
use zomboid_engine::zombie::iso::sprite::sky_box::SkyBox;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::ui::tutorial_manager::TutorialManager;
use zomboid_engine::zombie::vehicles::base_vehicle::load_vehicle_textures;
use zomboid_engine::zombie::vehicles::vehicles_db2::VehiclesDb2;
use zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem;

/// The schema, the journal mode and the rows, as LoadingStepsProbe.dump reads them on the store's own connection.
fn dump(out: &mut String, conn: &rusqlite::Connection) {
    for sql in [
        "SELECT type || ' ' || name || ' ' || sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name",
        "PRAGMA journal_mode",
        "SELECT id || ' ' || quote(wx) || ' ' || quote(wy) || ' ' || quote(inMeta) || ' ' || typeof(x) || ' ' || typeof(y) || ' ' || quote(data) FROM vehicles ORDER BY id",
    ] {
        let rows = conn.prepare(sql).and_then(|mut st| {
            st.query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
        });
        match rows {
            Ok(rows) => rows.iter().for_each(|r| {
                let _ = writeln!(out, "row {r}");
            }),
            Err(_) => out.push_str("row error\n"),
        }
    }
}

fn database(out: &mut String, saves: &Path, name: &str) -> Result<(), String> {
    for pass in 1..=2 {
        let mut log = Vec::new();
        let db = VehiclesDb2::init(Some(&saves.join(name)), &mut log)?;
        let _ = writeln!(out, "db {name} init {pass}");
        for line in log.iter().filter(|l| l.starts_with("vehicle ")) {
            let _ = writeln!(out, "log {line}");
        }
        let exception = log.iter().any(|l| l.starts_with("java.sql.SQLException"));
        let _ = writeln!(out, "exception {exception}");
        let _ = writeln!(out, "used {:?}", db.used_ids.iter().collect::<Vec<_>>());
        let _ = writeln!(out, "seen {:?}", db.seen_chunks.iter().collect::<Vec<_>>());
        dump(out, &db.store.ok_or("no store")?.conn);
    }
    Ok(())
}

fn databases(out: &mut String, saves: &Path, sql: &str) -> Result<(), String> {
    database(out, saves, "absent")?;
    let mut made: Vec<(&str, rusqlite::Connection)> = Vec::new();
    for line in sql.lines().filter(|l| !l.trim().is_empty()) {
        if let Some(name) = line.strip_prefix("-- ") {
            let dir = saves.join(name.trim());
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let conn =
                rusqlite::Connection::open(dir.join("vehicles.db")).map_err(|e| e.to_string())?;
            made.push((name.trim(), conn));
        } else {
            let (_, conn) = made.last().ok_or("a statement before the first name")?;
            conn.execute_batch(line).map_err(|e| e.to_string())?;
        }
    }
    let names: Vec<&str> = made.into_iter().map(|(name, _)| name).collect();
    names.into_iter().try_for_each(|n| database(out, saves, n))
}

fn fbos(out: &mut String) {
    for i in 0..8 {
        let mut buffer = MultiTextureFbo2::default();
        buffer.zoom_enabled = i & 1 != 0;
        let mut b = FrameBuffers {
            safe_mode: i & 2 != 0,
            supports_fbo: i & 4 != 0,
            safe_mode_forced: false,
        };
        let r = b.supports_fbo(&mut buffer, true);
        let _ = writeln!(
            out,
            "supportsFBO {i} {r} {} {} {}",
            buffer.zoom_enabled, b.safe_mode, b.supports_fbo
        );
    }
    for i in 0..4 {
        let mut buffer = MultiTextureFbo2::default();
        let mut b = FrameBuffers {
            safe_mode: i & 2 != 0,
            supports_fbo: true,
            safe_mode_forced: true,
        };
        let line = b.init_fbos(&mut buffer, i & 1 != 0, true);
        let _ = writeln!(
            out,
            "initFBOs forced {i} {} {} {line}",
            buffer.zoom_enabled, b.safe_mode
        );
    }
}

/// The textures a constructor asks for, first askings only (the original's shared table answers the next ones).
struct Asked<'a> {
    fs: &'a ZomboidFileSystem,
    textures: &'a mut Textures,
    names: Vec<String>,
    given: Vec<(TextureRef, String)>,
}

impl Asked<'_> {
    fn get(&mut self, name: &str) -> Option<TextureRef> {
        if !self.names.iter().any(|n| n == name) {
            self.names.push(name.to_string());
        }
        let t = self.textures.get_shared_texture(self.fs, Some(name))?;
        self.given.push((t.clone(), name.to_string()));
        Some(t)
    }
    fn name(&self, t: &Option<TextureRef>) -> String {
        t.as_ref()
            .and_then(|t| self.given.iter().find(|(g, _)| Rc::ptr_eq(g, t)))
            .map_or_else(|| "null".into(), |(_, n)| n.clone())
    }
}

fn asked<'a>(fs: &'a ZomboidFileSystem, textures: &'a mut Textures) -> Asked<'a> {
    Asked {
        fs,
        textures,
        names: Vec::new(),
        given: Vec::new(),
    }
}

fn surfaces(out: &mut String, fs: &ZomboidFileSystem, textures: &mut Textures) {
    let color = |c: &Color| format!("[{}, {}, {}, {}]", f(c.r), f(c.g), f(c.b), f(c.a));
    let v3 = |v: &[f32; 3]| format!("[{}, {}, {}]", f(v[0]), f(v[1]), f(v[2]));
    let v2 = |v: (f32, f32)| format!("[{}, {}]", f(v.0), f(v.1));
    for q in 0..4 {
        let mut a = asked(fs, textures);
        let w = IsoWater::new(&mut |n| a.get(n), q);
        let _ = writeln!(
            out,
            "IsoWater {q} [{}] {}\nisShaderEnable {}\nwaterParamWindInt {}",
            a.names.join(", "),
            a.name(&w.tex_bottom),
            w.is_shader_enable,
            v2(w.water_param_wind_int)
        );
    }
    for p in 0..4 {
        for q in 0..3 {
            let mut a = asked(fs, textures);
            let w = IsoPuddles::new(&mut |n| a.get(n), &str::to_string, p, q);
            let _ = writeln!(
                out,
                "IsoPuddles {p} {q} [{}] {}\nisShaderEnable {}\nleakingPuddlesInTheRoom {}\npuddlesParamWindInt {}",
                a.names.join(", "),
                a.name(&w.tex_hm),
                w.is_shader_enable,
                w.leaking_puddles_in_the_room,
                v2(w.puddles_param_wind_int)
            );
            for c in &w.climate_floats {
                let _ = writeln!(
                    out,
                    "float {} {} {} {} {}",
                    c.id,
                    c.name,
                    f(c.final_value),
                    c.is_admin_override,
                    f(c.admin_value)
                );
            }
        }
    }
    let mut a = asked(fs, textures);
    let s = SkyBox::new(&mut |n| a.get(n), 1);
    let _ = writeln!(
        out,
        "SkyBox [{}] {} {}",
        a.names.join(", "),
        a.name(&s.tex_am),
        a.name(&s.tex_pm)
    );
    for (name, value) in [
        ("skyBoxTime", s.sky_box_time.to_string()),
        ("skyBoxParamSunLight", v3(&s.param_sun_light)),
        ("skyBoxParamSunColor", color(&s.param_sun_color)),
        ("skyBoxParamSkyHColour", color(&s.param_sky_h_colour)),
        ("skyBoxParamSkyLColour", color(&s.param_sky_l_colour)),
        ("skyBoxParamCloudLight", f(s.param_cloud_light)),
        ("skyBoxParamCloudCount", f(s.param_cloud_count)),
        ("skyBoxParamCloudSize", f(s.param_cloud_size)),
        ("skyBoxParamFog", f(s.param_fog)),
        ("skyBoxParamStars", f(s.param_stars)),
        ("skyBoxParamWind", v3(&s.param_wind)),
        ("skyBoxParamWindInt", v3(&s.param_wind_int)),
    ] {
        let _ = writeln!(out, "{name} {value}");
    }
}

fn vehicles(out: &mut String, root: &Path) -> Result<(), String> {
    let manager = ScriptManager::load(root)?;
    let mut scripts: Vec<_> = manager.vehicles.iter().collect();
    scripts.sort_by_key(|s| s.get_full_name());
    let _ = writeln!(out, "scripts {}", scripts.len());
    for script in scripts {
        let mut asked: Vec<String> = Vec::new();
        let skins = load_vehicle_textures(script, false, &mut |name, _flags| {
            if !asked.iter().any(|a| a == name) {
                asked.push(name.to_string());
            }
            Some(name.to_string())
        });
        let _ = writeln!(out, "script {}", script.get_full_name());
        for a in &asked {
            let _ = writeln!(out, "asked {a}");
        }
        for s in &skins {
            out.push_str("skin");
            for t in [
                &s.data,
                &s.mask,
                &s.damage1_overlay,
                &s.damage1_shell,
                &s.damage2_overlay,
                &s.damage2_shell,
                &s.lights,
                &s.rust,
                &s.shadow,
            ] {
                let _ = write!(out, " {}", t.as_deref().unwrap_or("null"));
            }
            out.push('\n');
        }
    }
    Ok(())
}

fn loadingsteps(root: &Path, scratch: &str, sql: &str) -> Result<String, String> {
    let saves = Path::new(scratch).join("rust/Saves/Sandbox");
    if saves.exists() {
        std::fs::remove_dir_all(&saves).map_err(|e| e.to_string())?;
    }
    let sql = std::fs::read_to_string(sql).map_err(|e| e.to_string())?;
    let mut out = String::new();
    databases(&mut out, &saves, &sql)?;

    let mut los = LosUtil::default();
    let sizes = |out: &mut String, l: &LosUtil| {
        let _ = writeln!(
            out,
            "sizeX {}\nsizeY {}\nsizeZ {}",
            l.size_x, l.size_y, l.size_z
        );
    };
    sizes(&mut out, &los);
    for (w, h) in [(104, 104), (199, 201), (200, 1000), (0, -8)] {
        los.init(w, h);
        let _ = writeln!(out, "LosUtil {w} {h}");
        sizes(&mut out, &los);
    }

    let t = TutorialManager::default();
    for (name, value) in [
        ("active", t.active.to_string()),
        ("activeControlZombies", t.active_control_zombies.to_string()),
        ("targetZombies", f(t.target_zombies)),
        ("stage", t.stage.to_string()),
        ("doorsLocked", t.doors_locked.to_string()),
        ("barricadeCount", t.barricade_count.to_string()),
        ("stealControl", t.steal_control.to_string()),
        ("alarmTime", t.alarm_time.to_string()),
        ("profanityFilter", t.profanity_filter.to_string()),
        ("timer", t.timer.to_string()),
        ("alarmTickTime", t.alarm_tick_time.to_string()),
        ("doneFirstSleep", t.done_first_sleep.to_string()),
        ("wifeKilledByEarl", t.wife_killed_by_earl.to_string()),
        ("warnedHammer", t.warned_hammer.to_string()),
        ("triggerFire", t.trigger_fire.to_string()),
        ("canDragWife", t.can_drag_wife.to_string()),
        ("allowSleep", t.allow_sleep.to_string()),
        ("skipped", t.skipped.to_string()),
        ("doGunnutDeadTalk", t.do_gunnut_dead_talk.to_string()),
        ("millingTune", t.milling_tune.clone()),
    ] {
        let _ = writeln!(out, "{name} {value}");
    }
    fbos(&mut out);
    let fs = ZomboidFileSystem::init(root)?;
    let mut textures = Textures::new(root);
    surfaces(&mut out, &fs, &mut textures);
    vehicles(&mut out, root)?;
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, sql] if case == "loadingsteps" => {
            Some(loadingsteps(Path::new(root), scratch, sql))
        }
        _ => None,
    }
}
