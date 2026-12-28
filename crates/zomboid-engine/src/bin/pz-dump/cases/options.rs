//! `pz-dump options <game root> <scratch base dir> <cases dir>`: the port's Core.loadOptions over each case file, in
//! the format of tests/original_probe/OptionsProbe.java (see its header).
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use zomboid_engine::zombie::core::core_options::{CoreOptions, LoadState};

fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) -> Result<(), String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in rd {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let r = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let path = entry.path();
        if path.is_dir() {
            out.push(format!("{r}/"));
            walk(&path, &r, out)?;
        } else {
            out.push(r);
        }
    }
    Ok(())
}

pub fn options(base: &Path, cases_dir: &Path) -> Result<String, String> {
    let mut cases: Vec<PathBuf> = std::fs::read_dir(cases_dir)
        .map_err(|e| format!("{}: {e}", cases_dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(".ini"))
        })
        .collect();
    cases.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    let mut out = String::new();
    for case in cases {
        let name = case
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dir = base.join(&name[..name.len() - 4]);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::copy(&case, dir.join("options.ini"))
            .map_err(|e| format!("{}: {e}", case.display()))?;
        if name.ends_with(".saves.ini") {
            let world = dir.join("Sandbox").join("world1");
            std::fs::create_dir_all(&world).map_err(|e| e.to_string())?;
            std::fs::write(world.join("map_ver.bin"), "x").map_err(|e| e.to_string())?;
            std::fs::create_dir_all(dir.join("Survival")).map_err(|e| e.to_string())?;
        }
        let mut core = CoreOptions::new();
        // the probe's JVM runs with user.language=en (tools/oracle.sh JENV)
        let mut st = LoadState::new("en");
        let mut log = Vec::new();
        let r = core.load_options(&mut st, &dir, false, &mut log);
        let _ = writeln!(out, "CASE {name}");
        let _ = writeln!(out, "RETURN {r}");
        for line in &st.stdout {
            let _ = writeln!(out, "OUT {line}");
        }
        let _ = writeln!(
            out,
            "LOADED {} VERSION {} WIDTH {} HEIGHT {}",
            st.loaded_options, st.version, st.width, st.height
        );
        let p = &st.performance;
        let _ = writeln!(
            out,
            "PERF fog {} viewCone {} lock {} uncapped {} water {} puddles {} lighting {}",
            p.fog_quality,
            p.view_cone_opacity,
            p.lock_fps,
            p.uncapped_fps,
            p.water_quality,
            p.puddles_quality,
            p.lighting_fps
        );
        let _ = writeln!(
            out,
            "CORE skybox {} puddles {} reflections {}",
            st.perf_skybox, st.perf_puddles, st.perf_reflections
        );
        let az = st.offscreen_auto_zoom;
        let _ = writeln!(out, "AUTOZOOM {} {} {} {}", az[0], az[1], az[2], az[3]);
        let _ = writeln!(out, "GUIDS {}", st.guids_in_set_order().join("|"));
        let _ = writeln!(out, "TIERED {}", st.tiered_zombie_updates);
        let _ = writeln!(out, "CODEFONT {}", st.current_code_font);
        for o in core.options_then_fake() {
            let _ = writeln!(
                out,
                "O {} {}={}",
                o.get_type(),
                o.name(),
                o.value_as_string()
            );
        }
        let ini = dir.join("options.ini");
        if ini.exists() {
            let bytes = std::fs::read(&ini).map_err(|e| format!("{}: {e}", ini.display()))?;
            let text = String::from_utf8_lossy(&bytes);
            let _ = writeln!(out, "FILE {} chars", text.encode_utf16().count());
            for line in text.split('\n') {
                let _ = writeln!(out, "F {}", line.replace('\r', "\\r"));
            }
        } else {
            let _ = writeln!(out, "FILE none");
        }
        let mut files = Vec::new();
        walk(&dir, "", &mut files)?;
        // String.compareTo over UTF-16; the names here are ASCII
        files.sort();
        for f in files {
            let _ = writeln!(out, "D {f}");
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("options") if a.len() == 5 => options(Path::new(&a[3]), Path::new(&a[4])),
        _ => return None,
    })
}
