//! pz-dump msmain: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::fmt::Write as _;
use std::path::Path;

/// `pz-dump msmain <game> <cases>`: MainScreenStateMainProbe's output from zombie::game_states::main_screen_state
/// (`main_args` over each `args` line of tests/msmain_cases.txt, `main_listing_property_line` over each
/// `prop` line), in its format.
pub fn msmain(cases: &Path) -> Result<String, String> {
    use std::fmt::Write as _;
    use zomboid_engine::zombie::game_states::main_screen_state::{
        main_args, main_listing_property_line, DEBUG_TYPE_NAMES,
    };
    // "\uXXXX" escapes of the cases file (MainScreenStateMainProbe.unescape)
    fn unescape(s: &str) -> String {
        let u: Vec<u16> = s.encode_utf16().collect();
        let mut out: Vec<u16> = Vec::new();
        let mut i = 0;
        while i < u.len() {
            let hex = |k: usize| -> Option<u16> {
                let h = u.get(k..k + 4)?;
                let t = String::from_utf16(h).ok()?;
                if t.chars().all(|c| c.is_ascii_hexdigit()) {
                    u16::from_str_radix(&t, 16).ok()
                } else {
                    None
                }
            };
            if u[i] == u16::from(b'\\') && i + 1 < u.len() && u[i + 1] == u16::from(b'u') {
                if let Some(c) = hex(i + 2) {
                    out.push(c);
                    i += 6;
                    continue;
                }
            }
            out.push(u[i]);
            i += 1;
        }
        String::from_utf16_lossy(&out)
    }
    fn opt(s: Option<&str>) -> &str {
        s.unwrap_or("null")
    }
    let text = std::fs::read_to_string(cases).map_err(|e| format!("{}: {e}", cases.display()))?;
    let mut sb = String::new();
    let mut case_no = 0;
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f[0] == "prop" {
            let key = unescape(f.get(1).copied().unwrap_or(""));
            let val = unescape(f.get(2).copied().unwrap_or(""));
            let (trace, l) = main_listing_property_line(&key, &val);
            let _ = writeln!(sb, "{} {l}", if trace { "trace" } else { "println" });
            continue;
        }
        let (mut kb, mut debug) = (None, None);
        if f[1] != "-" {
            for kv in f[1].split(';') {
                let (k, v) = kv.split_once('=').ok_or("bad props")?;
                if k == "kb" {
                    kb = Some(unescape(v));
                } else {
                    debug = Some(unescape(v));
                }
            }
        }
        let owned: Vec<Option<String>> = f[2..]
            .iter()
            .map(|a| (*a != "<null>").then(|| unescape(a)))
            .collect();
        let args: Vec<Option<&str>> = owned.iter().map(Option::as_deref).collect();
        let m = main_args(&args, kb.as_deref(), debug.as_deref());
        let _ = writeln!(sb, "case {case_no}");
        case_no += 1;
        if let Some(e) = m.exception {
            let _ = writeln!(sb, "exception {e}");
        }
        let _ = writeln!(
            sb,
            "consoleDotTxtSizeString={} consoleDotTxtSizeKB={}",
            opt(m.console_dot_txt_size_string.as_deref()),
            m.console_dot_txt_size_kb
        );
        let _ = writeln!(sb, "cachedir={}", opt(m.cache_dir.as_deref()));
        let _ = writeln!(
            sb,
            "useTimeStampedLogFileNames={} logFilePrefix={}",
            m.use_time_stamped_log_file_names,
            opt(m.debug_log_file_prefix.as_deref())
        );
        let _ = writeln!(
            sb,
            "safeMode={} safeModeForced={} soundDisabled={} isTestAIMode={} voipDisabled={} antiCheats={} debug={} \
             useViewports={} imGui={} translatorDebug={}",
            m.safe_mode,
            m.safe_mode_forced,
            m.sound_disabled,
            m.is_test_ai_mode,
            m.voip_disabled,
            m.anti_cheats,
            m.debug,
            m.use_viewports,
            m.im_gui,
            m.translator_debug
        );
        for k in [
            "args.server.connect",
            "args.server.password",
            "zomboid.steam",
        ] {
            let _ = writeln!(sb, "property {k}={}", opt(m.system_property(k)));
        }
        match &m.mod_folders_order {
            None => sb.push_str("modFoldersOrder=null\n"),
            Some(v) => {
                let _ = writeln!(sb, "modFoldersOrder=[{}]", v.join(", "));
            }
        }
        // DebugType.values() in order, those main set (the last setLogSeverity wins)
        for (i, name) in DEBUG_TYPE_NAMES.iter().enumerate() {
            if let Some(&(_, on)) = m.debug_log.iter().rev().find(|(t, _)| *t == i) {
                let _ = writeln!(
                    sb,
                    "debugType {name} {}",
                    if on { "General" } else { "Off" }
                );
            }
        }
        let ldc = m.exception.is_none() && m.load_debug_config;
        let _ = writeln!(
            sb,
            "debugcfg={} loadDebugConfig={ldc} attributeInit={ldc}",
            opt(m.debugcfg.as_deref().filter(|_| ldc))
        );
        for l in &m.logged {
            let _ = writeln!(sb, "log {l}");
        }
    }
    limit_size_stream(&mut sb).map_err(|e| format!("LimitSizeFileOutputStream: {e}"))?;
    Ok(sb)
}

/// msmain's last section: main's console.txt stream at 1 KB over a fixed run of write lengths (the file's length and
/// byte sum after each), in the cases' order of MainScreenStateMainProbe.
fn limit_size_stream(sb: &mut String) -> std::io::Result<()> {
    use std::io::Write as _;
    use zomboid_engine::zombie::core::logger::limit_size_file_output_stream::LimitSizeFileOutputStream;
    let path = std::env::temp_dir().join(format!("pz-dump-console-{}.txt", std::process::id()));
    std::fs::write(&path, b"old content is truncated")?;
    let mut out = LimitSizeFileOutputStream::new(&path, 1)?;
    for (i, n) in [1, 600, 423, 1, 1024, 0, 1, 2000, 1, 1023, 1]
        .into_iter()
        .enumerate()
    {
        out.write_all(&vec![b'a' + i as u8; n])?;
        out.flush()?;
        let bytes = std::fs::read(&path)?;
        let sum: u64 = bytes.iter().map(|&b| u64::from(b)).sum();
        let _ = writeln!(sb, "console {n} -> {} {sum}", bytes.len());
    }
    std::fs::remove_file(&path)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("msmain") if a.len() == 4 => msmain(Path::new(&a[3])),
        _ => return None,
    })
}
