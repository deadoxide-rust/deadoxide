//! pz-dump translator: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{translator};



pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("translator") if a.len() == 5 => translator(Path::new(&a[2]), Path::new(&a[4])),
        _ => return None,
    })
}
