//! pz-dump radio: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;
use crate::common::{radio};



pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("radio") if a.len() == 5 || a.len() == 6 => radio(
            Path::new(&a[2]),
            Path::new(&a[3]),
            Path::new(&a[4]),
            a.get(5).map(Path::new),
        ),
        _ => return None,
    })
}
