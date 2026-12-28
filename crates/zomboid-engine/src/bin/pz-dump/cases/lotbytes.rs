//! pz-dump lotbytes: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::fmt::Write as _;
use std::path::Path;
use crate::common::{load_all_headers};

/// Not an oracle case: how many bytes of every lot header of the map the port's LotHeader reader
/// (IsoMetaGrid.MetaGridLoaderThread.loadCell) consumes, per file where it stops short, then the totals.
fn lotbytes(root: &Path, dir: &str) -> Result<String, String> {
    let mut sb = String::new();
    let (mut files, mut read, mut total, mut short) = (0usize, 0usize, 0usize, 0usize);
    load_all_headers(root, dir, |_, x, y, consumed, len| {
        files += 1;
        read += consumed;
        total += len;
        if consumed != len {
            short += 1;
            let _ = writeln!(sb, "short {x}_{y}.lotheader {consumed} of {len}");
        }
    })?;
    let _ = writeln!(
        sb,
        "lotheaders {files} bytes read {read} of {total}; files read to the end {} of {files}",
        files - short
    );
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("lotbytes") if a.len() == 4 => lotbytes(Path::new(&a[2]), &a[3]),
        _ => return None,
    })
}
