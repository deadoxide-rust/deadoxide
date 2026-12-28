//! The atlas whose pages are decoded ahead on threads is the one made page by page, on the game's own packs.
use std::collections::HashSet;
use std::path::Path;
use zomboid_content::atlas::{build_atlas_and_catalog_from_shared, SharedDecodedPages};
use zomboid_content::pack::PackFile;

#[test]
fn pages_decoded_ahead_give_the_same_atlas() {
    let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../media/texturepacks");
    let name = "Tiles2x.pack";
    if !packs.join(name).is_file() {
        eprintln!("no game folder: skipped");
        return;
    }
    let open = || PackFile::open(&packs.join(name)).map_err(|e| e.to_string());
    // every fortieth sprite of the pack: many pages
    let mut file = open().expect("the pack");
    let pages = file.pages().expect("its pages");
    assert!(
        pages.len() > 12,
        "{} pages: none is decoded ahead",
        pages.len()
    );
    let entries = pages.into_iter().flat_map(|p| p.entries);
    let wanted: HashSet<String> = entries.step_by(40).map(|e| e.name.to_string()).collect();
    let build = |shared| {
        let mut one = std::iter::once(open().map(|f| (name.to_owned(), f)));
        build_atlas_and_catalog_from_shared(&mut one, &wanted, 8192, 8192, &packs, shared)
            .expect("the atlas")
            .0
    };
    let alone = build(None);
    assert!(alone.sprites.len() > 100);
    // with a small budget some pages decoded ahead are pushed out before their use
    for budget in [16 << 20, 128 << 20] {
        let ahead = build(Some(SharedDecodedPages::new(budget)));
        assert_eq!(
            (alone.width, alone.height, alone.layers),
            (ahead.width, ahead.height, ahead.layers)
        );
        assert!(alone.rgba == ahead.rgba, "budget {budget}: other pixels");
    }
}
