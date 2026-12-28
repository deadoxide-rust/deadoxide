//! pz-dump zombie: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{zombie};



pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("zombie") if a.len() >= 4 => zombie(Path::new(&a[2]), &a[3..]),
        _ => return None,
    })
}
