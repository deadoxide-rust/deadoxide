//! The objects the client scene loads around the save's player (8036.52 11561.73 z0) are the ones the ORIGINAL
//! `IsoChunk.LoadChunk` reads from the same save: the expected sprite names below are copied from the `chunkload` oracle
//! output (`sh tools/oracle.sh chunkload`, `target/oracle/chunkload.java.txt`, the `O` lines under each `Q x y 0`), not
//! computed here. The scene path (`load_region_from_save`, what the desktop client draws) is not the one `pz-dump` prints,
//! so this pins that the client draws the save's chunk objects, not the lots.
//!
//! Needs the game install and the save `2026-11-28_18-31-51` in `profile/Saves/Sandbox`; skipped without it.

use std::path::{Path, PathBuf};

use zomboid_scene::scene;

/// (x, y, sprite names of the square's objects in order), from `chunkload.java.txt`
const SQUARES: [(i32, i32, &[&str]); 6] = [
    // the kitchen: the player's square and the fridge against the north wall
    (8036, 11561, &["floors_interior_tilesandwood_01_32"]),
    (
        8035,
        11559,
        &[
            "floors_interior_tilesandwood_01_32",
            "walls_interior_house_03_21",
            "appliances_refrigeration_01_8",
        ],
    ),
    (
        8034,
        11561,
        &[
            "floors_interior_tilesandwood_01_32",
            "walls_interior_house_03_20",
            "appliances_cooking_01_12",
            "appliances_cooking_01_68",
        ],
    ),
    // the living room east of it: the sofa and the north wall
    (
        8038,
        11562,
        &[
            "floors_interior_carpet_01_14",
            "furniture_seating_indoor_03_68",
        ],
    ),
    (
        8036,
        11557,
        &["floors_interior_carpet_01_14", "walls_interior_house_04_5"],
    ),
    // the south exterior wall with its door
    (
        8037,
        11564,
        &[
            "blends_street_01_48",
            "walls_exterior_house_01_59",
            "fixtures_doors_frames_01_9",
            "fixtures_doors_02_5",
        ],
    ),
];

fn paths() -> (PathBuf, PathBuf) {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    (
        manifest.join("../../.."),
        manifest.join("../../profile/Saves/Sandbox/2026-11-28_18-31-51"),
    )
}

#[test]
fn scene_objects_at_the_save_player_equal_the_chunkload_oracle() {
    let (root, save) = paths();
    if !save.join("map_ver.bin").is_file() || !root.join("media").is_dir() {
        eprintln!("skipped: no game install or save");
        return;
    }
    let scene = scene::load_region_from_save(&root, Some(&save), 31, 45, 31, 45).expect("scene");
    let st = scene.state.as_ref().expect("scene state");
    let sm = &st.world.sprites;
    for (x, y, want) in SQUARES {
        let square = st
            .chunks
            .iter()
            .flat_map(|c| c.get_squares_for_level(0).iter().flatten())
            .find(|q| q.x == x && q.y == y)
            .unwrap_or_else(|| panic!("square {x} {y} not loaded"));
        let got: Vec<&str> = square
            .objects
            .iter()
            .map(|o| {
                o.sprite
                    .and_then(|s| sm.sprite(s).name.as_deref())
                    .unwrap_or("")
            })
            .collect();
        assert_eq!(got, want, "square {x} {y}");
        // every drawn sprite resolves to a texture of the mounted packs
        for name in want {
            assert!(
                scene.atlas.sprites.contains_key(*name),
                "{name} not in the atlas"
            );
        }
    }
}
