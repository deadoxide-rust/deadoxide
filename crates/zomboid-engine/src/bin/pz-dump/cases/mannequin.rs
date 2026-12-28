//! pz-dump mannequin: pairs with MannequinProbe.java (IsoMannequin.save, IsoJukebox).

use crate::common::saved_mannequins;
use std::path::Path;

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("mannequin") if a.len() == 4 => saved_mannequins(Path::new(&a[2]), Path::new(&a[3])),
        _ => return None,
    })
}
