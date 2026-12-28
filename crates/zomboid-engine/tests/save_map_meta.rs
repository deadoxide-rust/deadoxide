//! A continued game's GameWindow.save over a copy of a save the ORIGINAL wrote: what is in its `map_meta.bin` stays.
use std::path::{Path, PathBuf};
use zomboid_engine::java_nio::{read_string, ByteBuffer};
use zomboid_engine::zombie::iso::map_meta::world_lists_start;
use zomboid_engine::zombie::lua::client_boot::MenuSession;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("folder");
    for e in std::fs::read_dir(from).expect("folder") {
        let e = e.expect("entry");
        let dest = to.join(e.file_name());
        if e.path().is_dir() {
            copy(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).expect("copy");
        }
    }
}

/// Continue the copy at `<cache>/Saves/Sandbox/T` and save it; its `map_meta.bin` afterwards. `visit`: the world scene
/// wrote meanwhile that the player entered the building of the first possible stash.
fn resave(root: &Path, cache: &Path, visit: bool) -> Vec<u8> {
    std::fs::write(cache.join("latestSave.ini"), "T\nSandbox\n").expect("latestSave.ini");
    let mut s = MenuSession::boot(root, &cache.to_string_lossy(), 0, true).expect("boot");
    {
        let mut game = s.lm.statics.state.game.borrow_mut();
        game.game_mode = "Sandbox".into();
        game.game_save_world = "T".into();
    }
    s.start_loading();
    for _ in 0..4 {
        s.frame(false).expect("loading");
    }
    assert!(s.world_load.map_meta.is_some(), "map_meta.bin was read");
    let file = cache.join("Saves/Sandbox/T/map_meta.bin");
    if visit {
        let stash = s.lm.statics.state.world_state.borrow().stash.saved();
        let first = stash.expect("stashes").possible_stashes[0].clone();
        s.take_meta_grid();
        let grid = s.world_load.meta_grid.as_mut().expect("grid");
        let (x, y) = (first.building_x, first.building_y);
        let building = (grid.building_defs.iter())
            .position(|d| x > d.x && x < d.x2 && y > d.y && y < d.y2)
            .expect("the stash's building");
        grid.building_defs[building].has_been_visited = true;
        let existing = std::fs::read(&file).expect("map_meta.bin");
        let scene = grid.save_keeping_world_lists(Some(&existing));
        std::fs::write(&file, scene).expect("map_meta.bin");
        grid.building_defs[building].has_been_visited = false;
    }
    let errors = s.save_game();
    assert!(errors.is_empty(), "{errors:?}");
    std::fs::read(file).expect("map_meta.bin")
}

#[test]
fn a_continued_game_keeps_the_worlds_lists() {
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    );
    let save = std::env::var_os("PZ_SAVE").map_or_else(
        || {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../profile/Saves/Sandbox/2026-11-28_18-31-51")
        },
        PathBuf::from,
    );
    if !root.join("media/lua").is_dir() || !save.join("map_meta.bin").is_file() {
        eprintln!("skipped: no game install or original save");
        return;
    }
    let cache = Path::new(env!("CARGO_TARGET_TMPDIR")).join("save-map-meta");
    let _ = std::fs::remove_dir_all(&cache);
    let copied = cache.join("Saves/Sandbox/T");
    copy(&save, &copied);

    // The save is of an older map, so its rooms and buildings change once, in the original too (oracle mapmetasave);
    // the ones it does not know keep what they drew.
    let old = std::fs::read(save.join("map_meta.bin")).expect("map_meta.bin");
    let (_, old_start) = world_lists_start(&old).expect("map_meta.bin");
    let original = resave(&root, &cache, false);
    let (_, start) = world_lists_start(&original).expect("map_meta.bin");
    assert!(original[start..] == old[old_start..], "the world's lists");
    assert!(
        resave(&root, &cache, false) == original,
        "a second continued game"
    );

    // the port's own files of before 2026-12-24: empty lists and no stash block
    let mut broken = original[..start].to_vec();
    broken.extend([0; 20]);
    std::fs::write(copied.join("map_meta.bin"), broken).expect("map_meta.bin");
    let healed = resave(&root, &cache, false);
    assert!(healed[..start] == original[..start], "rooms and buildings");
    let mut lists = ByteBuffer::wrap(&healed[start..]);
    for list in ["safehouses", "non-PvP zones", "factions", "zones"] {
        assert_eq!(lists.get_int().expect(list), 0, "{list}");
    }
    // StashSystem.init: one possible stash per entry of the Lua's StashDescriptions
    let possible = lists.get_int().expect("possibleStashes");
    assert!(possible > 0);
    for _ in 0..possible {
        assert!(!read_string(&mut lists).expect("stashName").is_empty());
        lists.get_long().expect("buildingX, buildingY");
    }
    for list in ["buildingsToDo", "alreadyReadMap", "uniqueRDSSpawned"] {
        assert_eq!(lists.get_int().expect(list), 0, "{list}");
    }
    assert_eq!(lists.remaining(), 0);

    // StashSystem.visitedBuilding
    let visited = resave(&root, &cache, true);
    let left = i32::from_be_bytes(visited[start + 16..start + 20].try_into().expect("count"));
    assert!(left < possible, "{left} of {possible} stashes left");
    let _ = std::fs::remove_dir_all(&cache);
}
