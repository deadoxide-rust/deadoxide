//! pz-dump luagame: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::luaload_after;

/// LuaGameProbe on the port: the client's startup (zombie::game_window), then luaboot's LoadDirBase, boot events and
/// report, then the UI the scripts built.
pub fn luagame(root: &Path, cache_dir: &str, dirs: &[String]) -> Result<String, String> {
    use zomboid_engine::zombie::game_window::ClientStartup;
    let startup = ClientStartup::init(root).map_err(|e| format!("startup: {e}"))?;
    luaload_after(
        root,
        cache_dir,
        dirs,
        true,
        Some(std::rc::Rc::new(startup)),
        None,
    )
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("luagame") if a.len() >= 4 => luagame(Path::new(&a[2]), &a[3], &a[4..]),
        _ => return None,
    })
}
