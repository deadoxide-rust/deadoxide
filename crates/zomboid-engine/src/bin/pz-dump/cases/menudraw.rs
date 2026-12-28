//! pz-dump menudraw, menudraw-ready: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{MenuFrame, luaload_after};

/// MenuDrawProbe on the port: luagame's startup, cut and boot events, then UIManager.update's list moves and one
/// UIManager.render, and the sprites it queued (the UI state's list, then the main one). `ready` (menudraw-ready, no
/// Java side): as with a renderer, the textures asked for so far are loaded before the frame
/// (Textures::finish_loading, the fonts' CharDef images), and each line ends with the texture's file.
pub fn menudraw(
    root: &Path,
    cache_dir: &str,
    dirs: &[String],
    ready: bool,
) -> Result<String, String> {
    use zomboid_engine::zombie::game_window::ClientStartup;
    let startup = ClientStartup::init(root).map_err(|e| format!("startup: {e}"))?;
    luaload_after(
        root,
        cache_dir,
        dirs,
        true,
        Some(std::rc::Rc::new(startup)),
        Some(MenuFrame::Draw { ready }),
    )
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("menudraw") if a.len() >= 4 => menudraw(Path::new(&a[2]), &a[3], &a[4..], false),
        Some("menudraw-ready") if a.len() >= 4 => menudraw(Path::new(&a[2]), &a[3], &a[4..], true),
        _ => return None,
    })
}
