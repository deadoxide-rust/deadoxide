//! pz-dump stairs: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{specialcollide_mode};



pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("stairs") if a.len() == 5 => specialcollide_mode(Path::new(&a[2]), &a[3..], 2),
        _ => return None,
    })
}
