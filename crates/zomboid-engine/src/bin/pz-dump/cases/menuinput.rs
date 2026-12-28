//! pz-dump menuinput: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{MenuFrame, luaload_after};

/// MenuInputProbe.SCRIPT: x, y, left button (UI pixels), the one key held (LWJGL code, 0: none), one frame each.
const MENUINPUT_SCRIPT: [(i32, i32, bool, usize, bool); 14] = [
    (0, 0, false, 0, false),
    (609, 506, false, 0, false),
    (609, 506, true, 0, false),
    (609, 506, false, 0, false),
    (609, 506, false, 0, false),
    (170, 381, false, 0, false),
    (170, 381, false, 0, false),
    (182, 655, false, 0, false),
    (182, 655, true, 0, false),
    (182, 655, false, 0, false),
    (182, 655, false, 0, false),
    (182, 655, false, 1, false),
    (182, 655, false, 0, false),
    (182, 655, false, 0, false),
];

/// MenuInputProbe on the port: luagame's startup, cut and boot events, then MENUINPUT_SCRIPT through
/// GameKeyboard.update and UIManager.update (with its 100 ms tick, the probe's frames being 1100 ms apart), prePopulating and UIManager.render,
/// System.currentTimeMillis moving on 1100 ms a frame; the sprite counts per frame and the last frame's sprites.
pub fn menuinput(root: &Path, cache_dir: &str, dirs: &[String]) -> Result<String, String> {
    use zomboid_engine::zombie::game_window::ClientStartup;
    let startup = ClientStartup::init(root).map_err(|e| format!("startup: {e}"))?;
    luaload_after(
        root,
        cache_dir,
        dirs,
        true,
        Some(std::rc::Rc::new(startup)),
        Some(MenuFrame::Input { script: &MENUINPUT_SCRIPT, last_dump: true }),
    )
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("menuinput") if a.len() >= 4 => menuinput(Path::new(&a[2]), &a[3], &a[4..]),
        _ => return None,
    })
}
