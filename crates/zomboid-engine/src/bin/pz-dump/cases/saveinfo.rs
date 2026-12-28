//! pz-dump saveinfo: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::fmt::Write as _;
use std::path::Path;

/// `pz-dump saveinfo <game> <scratch> <cases>`: SaveInfoProbe's saves, made under `<scratch>/rust`, read by
/// zombie::lua::exposed_savefile::save_info and zombie::savefile::player_db_helper.
pub fn save_info_dump(scratch: &Path, cases: &Path) -> Result<String, String> {
    use zomboid_engine::zombie::lua::exposed_savefile::save_info;
    use zomboid_engine::zombie::savefile::player_db_helper;

    fn p(s: Option<&str>) -> String {
        let Some(s) = s else {
            return "nil".into();
        };
        let mut b = String::from("\"");
        for c in s.encode_utf16() {
            if (0x20..0x7f).contains(&c) && c != 0x22 && c != 0x5c {
                b.push(c as u8 as char);
            } else {
                let _ = write!(b, "\\u{c:04x}");
            }
        }
        b.push('"');
        b
    }
    fn list(l: &[String]) -> String {
        let items: Vec<String> = l.iter().map(|s| p(Some(s))).collect();
        format!("[{}]", items.join(", "))
    }
    fn unescape(s: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let mut it = s.bytes();
        while let Some(c) = it.next() {
            if c != b'\\' {
                out.push(c);
                continue;
            }
            match it.next() {
                Some(b'n') => out.push(b'\n'),
                Some(b'r') => out.push(b'\r'),
                Some(b'x') => {
                    let hex: String = it.by_ref().take(2).map(char::from).collect();
                    out.push(u8::from_str_radix(&hex, 16).unwrap_or(0));
                }
                Some(e) => out.push(e),
                None => out.push(c),
            }
        }
        out
    }
    /// java.io.File.setLastModified, for a folder
    fn set_mtime(path: &Path, millis: u64) -> std::io::Result<()> {
        let mut options = std::fs::File::options();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_WRITE_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS: what opening a folder takes
            options.access_mode(0x100).custom_flags(0x0200_0000);
        }
        #[cfg(not(windows))]
        options.read(true);
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_millis(millis);
        options.open(path)?.set_modified(time)
    }

    let cache = scratch.join("rust");
    let _ = std::fs::remove_dir_all(&cache);
    std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    let cache = cache.to_string_lossy().into_owned();
    let saves = format!("{cache}{}Saves", std::path::MAIN_SEPARATOR);
    let text = std::fs::read_to_string(cases).map_err(|e| e.to_string())?;
    let mut sb = String::new();
    for l in text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let f: Vec<&str> = l.split('\t').collect();
        let arg = |i: usize| f.get(i).copied().ok_or_else(|| format!("bad case: {l}"));
        let path = Path::new(&cache).join(arg(1)?);
        let io = |e: std::io::Error| format!("{l}: {e}");
        match f[0] {
            "file" => {
                std::fs::create_dir_all(path.parent().ok_or("no parent")?).map_err(io)?;
                std::fs::write(path, unescape(arg(2)?)).map_err(io)?;
            }
            "dir" => std::fs::create_dir_all(path).map_err(io)?,
            "sql" => rusqlite::Connection::open(path)
                .and_then(|c| c.execute_batch(arg(2).unwrap_or_default()))
                .map_err(|e| format!("{l}: {e}"))?,
            "mtime" => set_mtime(&path, arg(2)?.parse().map_err(|_| l.to_string())?).map_err(io)?,
            "info" => {
                let i = save_info(&saves, "Sandbox", arg(1)?).map_err(|_| l.to_string())?;
                let folder = i.folder.as_ref();
                let _ = writeln!(sb, "info {}", p(Some(arg(1)?)));
                let _ = writeln!(sb, " lastPlayed {}", p(folder.map(|f| f.0.as_str())));
                let _ = writeln!(sb, " saveDir {}", p(folder.map(|_| i.save_dir.as_str())));
                let _ = writeln!(sb, " saveName {}", p(folder.map(|f| f.1.as_str())));
                let _ = writeln!(sb, " gameMode {}", p(folder.map(|f| f.2.as_str())));
                let _ = writeln!(sb, " mapName {}", p(i.map_name.as_deref()));
                let _ = writeln!(sb, " difficulty {}", p(i.difficulty.as_deref()));
                let version = i.world_version.map_or("nil".into(), |v| v.to_string());
                let _ = writeln!(sb, " worldVersion {version}");
                let mods = i.active_mods.as_ref().map_or("nil".into(), |m| {
                    format!("{} {}", list(m.get_mods()), list(m.get_map_order()))
                });
                let _ = writeln!(sb, " activeMods {mods}");
                let _ = writeln!(sb, " playerAlive {}", i.player_alive);
                for (id, name, dead) in &i.players {
                    let _ = writeln!(sb, " player {id} {} {dead}", p(name.as_deref()));
                }
            }
            "alive" => {
                let sep = std::path::MAIN_SEPARATOR;
                let dir = format!("{saves}{sep}{}{sep}{}", arg(1)?, arg(2)?);
                let _ = writeln!(sb, "alive {}", player_db_helper::is_player_alive(&dir, 1));
            }
            other => return Err(format!("unknown case {other}")),
        }
    }
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("saveinfo") if a.len() == 5 => save_info_dump(Path::new(&a[3]), Path::new(&a[4])),
        _ => return None,
    })
}
