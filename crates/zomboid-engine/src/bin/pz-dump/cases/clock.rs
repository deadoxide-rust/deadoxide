//! pz-dump clock: ClockDrawProbe on the port (zomboid::ui::clock::Clock, see common.rs `clock_scenarios`).

use std::path::Path;
use crate::common::{MenuFrame, luaload_after};

pub fn clock(root: &Path, cache_dir: &str, dirs: &[String]) -> Result<String, String> {
    use zomboid_engine::zombie::game_window::ClientStartup;
    let startup = ClientStartup::init(root).map_err(|e| format!("startup: {e}"))?;
    luaload_after(
        root,
        cache_dir,
        dirs,
        true,
        Some(std::rc::Rc::new(startup)),
        Some(MenuFrame::Clock),
    )
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("clock") if a.len() >= 4 => clock(Path::new(&a[2]), &a[3], &a[4..]),
        _ => return None,
    })
}
