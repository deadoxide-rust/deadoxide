//! Dumps engine state in the exact text format of the Java probes in `tests/original_probe`, for byte-for-byte diffs.
//!   pz-dump tiledefs <game root>                  (pairs with TileDefsProbe.java)
//!   pz-dump fonts <game root> <scratch>           (pairs with FontsProbe.java)
//!   pz-dump lotheaders <game root> <map folder>   (pairs with LotHeadersProbe.java)
//!   pz-dump lotpack <game root> <map folder> x1 y1 x2 y2   (pairs with LotPackProbe.java)
//!   pz-dump mapmeta <game root> <save dir>    (pairs with MapMetaProbe.java)
//!   pz-dump mapzone <game root> <save dir>    (pairs with MapZoneProbe.java)
//!   pz-dump animalzones <game root> <save dir>   (pairs with AnimalZonesProbe.java)
//!   pz-dump zoneoutlines <game root> <save dir> outlines   (MapZoneProbe.java ... outlines)
//!   pz-dump zonetriangles <game root> <save dir> triangles (MapZoneProbe.java ... triangles)
//!   pz-dump translator <game root> <scratch, unused> <command file>   (TranslatorProbe.java)
//!   pz-dump recipes <game root>               (pairs with RecipesProbe.java)
//!   pz-dump animsets <game root> <scratch dir>   (pairs with AnimSetsProbe.java)
//!   pz-dump sounds <game root> [<command file> <scratch dir>]   (pairs with SoundsProbe.java)
//!   pz-dump fmodbanks <game root> <scratch, unused> banks   (pairs with FmodBanksProbe.java)
//!   pz-dump msrender <game root> <scratch, unused>   (pairs with MsRenderProbe.java)
//!   pz-dump options <game root> <scratch base dir> <cases dir>   (pairs with OptionsProbe.java)

#[path = "pz-dump/cases/mod.rs"]
mod cases;
#[path = "pz-dump/common.rs"]
mod common;
#[path = "pz-dump/save_area.rs"]
mod save_area;

use std::io::Write as _;

fn main() {
    // the probes' JVM runs with -Dline.separator=\n on every OS (tools/oracle.sh, JENV): the same input here
    zomboid_engine::java::set_line_separator("\n");
    let a: Vec<String> = std::env::args().collect();
    let r = cases::route(&a).unwrap_or_else(|| Err("usage: see the header of pz-dump.rs".into()));
    match r {
        Ok(text) => {
            if let Err(e) = std::io::stdout().lock().write_all(text.as_bytes()) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
