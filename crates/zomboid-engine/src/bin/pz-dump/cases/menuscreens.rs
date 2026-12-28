//! pz-dump menuload, menuscreens: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{MenuFrame, luaload_after};

/// MenuScreensProbe on the port: menuinput's run over the frames of a script file (`x y left key dump`, `#`
/// comments); a frame with dump 1 prints its sprites under `DUMP <frame>`.
pub fn menuscreens(root: &Path, cache_dir: &str, script: &Path, dirs: &[String]) -> Result<String, String> {
    use zomboid_engine::zombie::game_window::ClientStartup;
    let text = std::fs::read_to_string(script).map_err(|e| format!("{}: {e}", script.display()))?;
    let mut frames = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        // MenuScreensProbe's seeds of the scratch cache: `file <path> <bytes>`, `dir <path>`, `mtime <path> <millis>`
        let w: Vec<&str> = line.split_whitespace().collect();
        let io = |e: std::io::Error| format!("{line}: {e}");
        match w[0] {
            "file" if w.len() == 3 => {
                let path = Path::new(cache_dir).join(w[1]);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(io)?;
                }
                std::fs::write(&path, seed_unescape(w[2])).map_err(io)?;
                continue;
            }
            "dir" if w.len() == 2 => {
                std::fs::create_dir_all(Path::new(cache_dir).join(w[1])).map_err(io)?;
                continue;
            }
            "mtime" if w.len() == 3 => {
                let millis = w[2].parse().map_err(|_| format!("bad mtime: {line}"))?;
                seed_mtime(&Path::new(cache_dir).join(w[1]), millis).map_err(io)?;
                continue;
            }
            _ => {}
        }
        let p: Vec<i64> = w
            .iter()
            .map(|t| t.parse::<i64>().map_err(|e| format!("{line}: {e}")))
            .collect::<Result<_, _>>()?;
        if p.len() != 5 {
            return Err(format!("bad script line: {line}"));
        }
        frames.push((p[0] as i32, p[1] as i32, p[2] != 0, p[3] as usize, p[4] != 0));
    }
    let script: &'static [(i32, i32, bool, usize, bool)] = Box::leak(frames.into_boxed_slice());
    let startup = ClientStartup::init(root).map_err(|e| format!("startup: {e}"))?;
    luaload_after(
        root,
        cache_dir,
        dirs,
        true,
        Some(std::rc::Rc::new(startup)),
        Some(MenuFrame::Input { script, last_dump: false }),
    )
}

/// SaveInfoProbe.unescape: `\n`, `\r`, `\xHH` and `\<c>` in a seed's bytes.
fn seed_unescape(s: &str) -> Vec<u8> {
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

/// java.io.File.setLastModified, for a file or a folder
fn seed_mtime(path: &Path, millis: u64) -> std::io::Result<()> {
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

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("menuscreens" | "menuload" | "menucharacter") if a.len() >= 5 => {
            menuscreens(Path::new(&a[2]), &a[3], Path::new(&a[4]), &a[5..])
        }
        _ => return None,
    })
}
