//! pz-dump choosegameinfo: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{choose_game_info};



pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("choosegameinfo") if a.len() == 5 => {
            choose_game_info(Path::new(&a[2]), Path::new(&a[3]), Path::new(&a[4]))
        }
        _ => return None,
    })
}
