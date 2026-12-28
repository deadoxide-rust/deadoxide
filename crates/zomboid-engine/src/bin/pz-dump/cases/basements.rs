//! pz-dump basements: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{basements};



pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("basements") if a.len() == 7 => basements(Path::new(&a[2]), &a[3..7]),
        _ => return None,
    })
}
