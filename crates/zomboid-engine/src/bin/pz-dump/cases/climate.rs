//! pz-dump climate: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{climate};



pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("climate") if a.len() >= 4 => climate(Path::new(&a[2]), &a[3..]),
        _ => return None,
    })
}
