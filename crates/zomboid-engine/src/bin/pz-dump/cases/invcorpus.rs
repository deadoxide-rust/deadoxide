//! pz-dump invcorpus: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::fmt::Write as _;
use std::path::Path;
use crate::common::{chunksave, save_dump};

/// Every chunk of a save loaded through the port of IsoChunk.LoadFromDiskOrBuffer, in the world the oracle server
/// runs (seeded basements merged into the meta grid); pairs with ChunkSaveProbe.java.
/// The cases of oracle `invbytes`: every container and item of the chunks, vehicles and players of a save, as the bytes the
/// game wrote (`raw` of the loaded structures), once each, with `reset` lines first. `rawcont`/`rawitem` of
/// `tests/original_probe/InventoryProbe.java`.
pub fn invcorpus(root: &Path, save: &Path) -> Result<String, String> {
    save_dump::corpus_begin();
    let r = chunksave(root, save);
    let ranges = save_dump::corpus_take();
    r?;
    let dir: String = save
        .to_string_lossy()
        .bytes()
        .map(|b| format!("{b:02x}"))
        .collect();
    let mut out = format!("reset 1 tod=7.5,nights=1000\nrecordedmedia {dir}\n");
    let mut seen = std::collections::HashSet::new();
    for (n, (kind, hex)) in ranges.into_iter().enumerate() {
        if seen.insert((kind, hex.clone())) {
            let cmd = if kind == "CONT" { "rawcont" } else { "rawitem" };
            // Each block is a separate snapshot. Unsupported records can consume a different
            // number of draws before SKIPPED, so give every snapshot its own reproducible seed.
            let _ = writeln!(out, "{cmd} s{n} {hex} {n}");
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        // the item and container byte ranges of a save, as the cases of `invbytes` (tools/oracle.sh)
        Some("invcorpus") if a.len() == 4 => invcorpus(Path::new(&a[2]), Path::new(&a[3])),
        _ => return None,
    })
}
