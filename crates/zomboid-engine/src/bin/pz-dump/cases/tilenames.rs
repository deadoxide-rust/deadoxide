//! pz-dump tilenames: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::java;
use crate::common::{load_all_headers, vanilla_sprite_manager};

/// Pairs with TileNamesProbe.java: every distinct tile name of the map's lot headers, sorted as Java's TreeSet sorts
/// them, with 1 if IsoSpriteManager.namedMap has it (IsoCell.PlaceLot places it) and 0 if not ("Missing tile
/// definition"), then the totals.
fn tilenames(root: &Path, dir: &str) -> Result<String, String> {
    let (sm, _) = vanilla_sprite_manager(root)?;
    let mut used = std::collections::HashSet::new();
    let mut headers = 0;
    load_all_headers(root, dir, |g, x, y, _, _| {
        if let Some(h) = g.map_files[0].get_lot_header(x, y) {
            used.extend(h.tiles_used.iter().cloned());
        }
        headers += 1;
    })?;
    let mut used: Vec<std::sync::Arc<str>> = used.into_iter().collect();
    used.sort_by(|a, b| java::string_compare_to(a, b));
    let mut sb = String::new();
    let mut found = 0;
    for t in &used {
        let f = sm.named_map.contains_key(&**t);
        if f {
            found += 1;
        }
        let _ = writeln!(sb, "{} {t}", if f { 1 } else { 0 });
    }
    let _ = writeln!(
        sb,
        "headers {headers} distinct {} found {found} missing {} sprites {}",
        used.len(),
        used.len() - found,
        sm.named_map.len()
    );
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("tilenames") if a.len() == 4 => tilenames(Path::new(&a[2]), &a[3]),
        _ => return None,
    })
}
