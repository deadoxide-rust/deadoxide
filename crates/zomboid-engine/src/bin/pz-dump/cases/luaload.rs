//! pz-dump luaboot, luaclient, luaload, luaserver: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{luaload_after};

/// `tests/original_probe/LuaLoadEnvProbe.java` on the port: the game's own Lua loaded by the ported LuaManager.
/// LuaLoadEnvProbe (`boot` false) and LuaBootProbe (`boot` true) on the port.
pub fn luaload(
    root: &Path,
    cache_dir: &str,
    dirs: &[String],
    boot: bool,
) -> Result<String, String> {
    luaload_after(root, cache_dir, dirs, boot, None, None)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("luaload" | "luaserver" | "luaclient") if a.len() >= 4 => {
            luaload(Path::new(&a[2]), &a[3], &a[4..], false)
        }
        Some("luaboot") if a.len() >= 4 => luaload(Path::new(&a[2]), &a[3], &a[4..], true),
        _ => return None,
    })
}
