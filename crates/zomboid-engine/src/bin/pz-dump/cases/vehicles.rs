//! pz-dump vehicles: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{vehicles};



pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("vehicles") if a.len() == 3 => vehicles(Path::new(&a[2])),
        _ => return None,
    })
}
