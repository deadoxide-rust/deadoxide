//! pz-dump msstartup: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;

/// msstartup (MsStartupProbe): MainScreenState's static startup helpers over a scratch cache dir (the probe's, which
/// this clears and redoes) and the fake WMIC outputs in `wmic_dir`; same lines as the probe (console lines with
/// "| ", the stack trace frame lines dropped).
fn msstartup(root: &str, scratch: &str, wmic_dir: &Path) -> Result<String, String> {
    use std::fmt::Write as _;
    use zomboid_engine::zombie::core::core::BULLET_VERSION;
    use zomboid_engine::zombie::core::utils::native_image::NativeImage;
    use zomboid_engine::zombie::game_states::main_screen_state as mss;

    fn console(out: &mut String, c: &mut mss::StartupConsole) {
        for line in c.text.split('\n') {
            if line.is_empty() || line.starts_with("\t\t") {
                continue;
            }
            out.push_str("| ");
            out.push_str(line);
            out.push('\n');
        }
        c.text.clear();
    }
    fn image(im: Option<&NativeImage>) -> String {
        match im {
            None => "null".into(),
            Some(im) => format!("{}x{} {:x}", im.width, im.height, zomboid_engine::java::crc32(&im.pixels)),
        }
    }
    let mkdirs = |p: &str| std::fs::create_dir_all(p).map_err(|e| format!("{p}: {e}"));
    let mut out = String::new();
    let mut c = mss::StartupConsole::default();
    for sub in ["version_ok", "version_blocked", "options_file", "options_missing", "options_emptydir", "options_fulldir"] {
        let p = format!("{scratch}/{sub}");
        if Path::new(&p).exists() {
            std::fs::remove_dir_all(&p).map_err(|e| format!("{p}: {e}"))?;
        }
    }
    writeln!(out, "== bullet {BULLET_VERSION}").map_err(|e| e.to_string())?;

    // writeOutCurrentVersion
    let dir_ok = format!("{scratch}/version_ok");
    mkdirs(&dir_ok)?;
    let cache = mss::java_path(&dir_ok);
    writeln!(out, "== version {cache}").map_err(|e| e.to_string())?;
    mss::write_out_current_version(&mut c, &cache, BULLET_VERSION);
    console(&mut out, &mut c);
    let vf = format!("{dir_ok}/version.txt");
    let v = match std::fs::read(&vf) {
        Ok(b) if Path::new(&vf).is_file() => b.iter().map(|x| format!("{x:02x}")).collect(),
        _ => "missing".to_string(),
    };
    writeln!(out, "version.txt {v}").map_err(|e| e.to_string())?;
    let dir_blocked = format!("{scratch}/version_blocked");
    mkdirs(&format!("{dir_blocked}/version.txt"))?;
    let cache = mss::java_path(&dir_blocked);
    writeln!(out, "== version {cache}").map_err(|e| e.to_string())?;
    mss::write_out_current_version(&mut c, &cache, BULLET_VERSION);
    console(&mut out, &mut c);
    writeln!(out, "version.txt dir {}", Path::new(&format!("{dir_blocked}/version.txt")).is_dir())
        .map_err(|e| e.to_string())?;

    // onExceptionThrown_TryDeleteOptionsFile
    for kind in ["file", "missing", "emptydir", "fulldir"] {
        let dir = format!("{scratch}/options_{kind}");
        mkdirs(&dir)?;
        let opt = format!("{dir}/options2.bin");
        match kind {
            "file" => std::fs::write(&opt, [1u8, 2, 3]).map_err(|e| format!("{opt}: {e}"))?,
            "emptydir" => mkdirs(&opt)?,
            "fulldir" => mkdirs(&format!("{opt}/x"))?,
            _ => {}
        }
        let thrown = mss::JavaThrowable {
            to_string: format!("org.lwjglx.LWJGLException: probe {kind}"),
            top_frame: "RenderThread.init(RenderThread.java:77)".into(),
        };
        let cache = mss::java_path(&dir);
        writeln!(out, "== options {kind} {cache}").map_err(|e| e.to_string())?;
        mss::on_exception_thrown_try_delete_options_file(&mut c, &cache, &thrown);
        console(&mut out, &mut c);
        writeln!(out, "options2.bin exists {}", Path::new(&opt).exists()).map_err(|e| e.to_string())?;
    }

    // loadIcons
    // the probe's working directory (user.dir) is the game folder itself, however the root was spelled here
    let canonical = std::fs::canonicalize(root).map_err(|e| format!("{root}: {e}"))?;
    let canonical = canonical.to_string_lossy();
    let game_dir = mss::java_path(canonical.strip_prefix(r"\\?\").unwrap_or(&canonical));
    let mut statics = mss::WindowIconImages::default();
    for os in ["Windows 11", "Linux", "Mac OS X", "FreeBSD", "Darwin"] {
        let buf = mss::load_icons(&mut c, &game_dir, os, &mut statics)?;
        writeln!(out, "== icons {os}").map_err(|e| e.to_string())?;
        console(&mut out, &mut c);
        writeln!(out, "buffer {}", buf.len()).map_err(|e| e.to_string())?;
        for (k, g) in buf.iter().enumerate() {
            let (w, h, crc) = match g {
                Some(g) => (g.width, g.height, zomboid_engine::java::crc32(&g.pixels)),
                None => (0, 0, zomboid_engine::java::crc32(&[])),
            };
            writeln!(out, "image {k} {w}x{h} {crc:x}").map_err(|e| e.to_string())?;
        }
        writeln!(out, "windowIconImage1 {}", image(statics.image1.as_ref())).map_err(|e| e.to_string())?;
        writeln!(out, "windowIconImage2 {}", image(statics.image2.as_ref())).map_err(|e| e.to_string())?;
    }
    for (name, size) in [("zomboidIcon64.png", 64), ("zomboidIconMissing.png", 16)] {
        writeln!(out, "== resized {name} {size}").map_err(|e| e.to_string())?;
        let r = mss::load_resized_window_icon(&mut c, &game_dir, name, size)?;
        if let Err(ex) = &r {
            writeln!(out, "threw {} at {}", ex.to_string, ex.top_frame).map_err(|e| e.to_string())?;
        }
        console(&mut out, &mut c);
        writeln!(out, "image {}", image(r.as_ref().ok())).map_err(|e| e.to_string())?;
    }

    // wmic (the probe runs it against a fake WMIC.bat that types <wmic_dir>/<component>.txt)
    let calls: [&[&str]; 7] = [
        &["cpu", "Name", "NumberOfCores"],
        &["gpu", "Name", "AdapterRAM"],
        &["bios", "Manufacturer"],
        &["board", "Product", "Manufacturer", "Version"],
        &["empty", "Name"],
        &["spaces", "Name", "Size"],
        &["three", "A", "B"],
    ];
    for call in calls {
        let (component, get) = (call[0], &call[1..]);
        writeln!(out, "== wmic {component} {}", get.join(",")).map_err(|e| e.to_string())?;
        let returns = if cfg!(windows) {
            let text = std::fs::read(wmic_dir.join(format!("{component}.txt"))).unwrap_or_default();
            let (printed, r) = mss::wmic_parse(get, &text);
            c.text.push_str(&printed);
            c.text.push('\n');
            r
        } else {
            mss::WMIC_FAILED.to_string()
        };
        console(&mut out, &mut c);
        writeln!(out, "returns {returns}").map_err(|e| e.to_string())?;
    }

    // printSpecs's format strings over the probe's fixed values
    out.push_str("== specs\n");
    for v in [17179869184i64, 34359738367, 8000000000, 0, 1, 524288, 1572864, 2621440] {
        out.push_str(&mss::specs_ram_line(v));
        out.push_str(&mss::specs_gpu_line(&mss::SpecsGpu {
            name: "G".into(),
            vendor: "V".into(),
            vram: v,
            version_info: "D".into(),
        }));
    }
    for v in [512110190592i64, 1099511627776, 123456789, 0, 5368709, 1073741824 * 3 / 2] {
        out.push_str(&mss::specs_disk_line(v, v / 2, v / 3));
    }
    for max in [i64::MAX, 4294967296, 3221225472, 123456789] {
        out.push_str(&mss::specs_jvm_line(104857600, max, 268435456));
    }
    out.push_str(&mss::specs_cpu_line("Probe CPU", "GenuineProbe", 8, 16));
    out.push_str(&mss::specs_board_line("B", "M"));
    out.push_str(&mss::specs_os_line("Windows 11", "10.0", "amd64", "26300"));
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("msstartup") if a.len() == 5 => msstartup(&a[2], &a[3], Path::new(&a[4])),
        _ => return None,
    })
}
