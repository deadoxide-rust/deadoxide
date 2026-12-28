//! The scene over the menu session's world load (`MenuSession::world_for_scene`, `scene::MenuWorld`) against the
//! scene that makes its own (`IsoWorld.init`): the same chunks, the same building keys, and the room flags the save's
//! `map_meta.bin` holds (read here byte by byte, independently of `IsoMetaGrid.load`).
//!
//! Needs the game install and a save the real game wrote in `profile/Saves/Sandbox` (a copy is loaded, never the
//! save itself). About a minute in release: `cargo test --release -p zomboid-scene --test menu_world -- --ignored`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_scene::scene::{self, MenuWorld, Scene};

fn root() -> PathBuf {
    std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    )
}

/// The first save (by name) the real game wrote in the isolated profile.
fn real_save(root: &Path) -> Option<PathBuf> {
    let dir = root.join("project_zomboid_rust/profile/Saves/Sandbox");
    let mut saves: Vec<_> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("map_ver.bin").is_file() && p.join("players.db").is_file())
        .collect();
    saves.sort();
    saves.into_iter().next()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("dir");
    for e in std::fs::read_dir(from).expect("read dir").flatten() {
        let target = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), &target).expect("copy");
        }
    }
}

/// Every square's object sprite names, by chunk and square.
fn objects(scene: &Scene) -> HashMap<(i32, i32, i32), Vec<Option<String>>> {
    let st = scene.state.as_ref().expect("scene state");
    let mut out = HashMap::new();
    for ch in &st.chunks {
        for z in ch.get_min_level()..=ch.get_max_level() {
            for y in 0..8 {
                for x in 0..8 {
                    if let Some(sq) = ch.get_grid_square(x, y, z) {
                        let names = sq
                            .objects
                            .iter()
                            .map(|o| {
                                o.sprite
                                    .and_then(|r| st.world.sprites.sprite(r).name.clone())
                            })
                            .collect();
                        out.insert((sq.x, sq.y, sq.z), names);
                    }
                }
            }
        }
    }
    out
}

/// map_meta.bin's rooms: (cell x, cell y, room meta id) -> flags (1 explored, 2 lights active, 4 done spawn, 8 roof
/// fixed), and its buildings: (cell x, cell y, building meta id) -> key id. The layout of IsoMetaGrid.save.
type MapMeta = (HashMap<(i32, i32, i64), i16>, HashMap<(i32, i32, i64), i32>);

fn read_map_meta(data: &[u8]) -> MapMeta {
    let mut p = 0usize;
    let mut take = |n: usize| {
        let s = &data[p..p + n];
        p += n;
        s
    };
    let int = |b: &[u8]| i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let long = |b: &[u8]| i64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
    assert_eq!(take(4), b"META");
    let version = int(take(4));
    assert!((201..=249).contains(&version), "map_meta version {version}");
    let (x1, y1, x2, y2) = (int(take(4)), int(take(4)), int(take(4)), int(take(4)));
    let (mut rooms, mut buildings) = (HashMap::new(), HashMap::new());
    for x in x1..=x2 {
        for y in y1..=y2 {
            for _ in 0..int(take(4)) {
                let id = long(take(8));
                let f = take(2);
                rooms.insert((x, y, id), i16::from_be_bytes([f[0], f[1]]));
            }
            for _ in 0..int(take(4)) {
                let id = long(take(8));
                take(1); // alarmed
                let key = int(take(4));
                take(10); // seen, visited, loot respawn hour, alarm decay
                buildings.insert((x, y, id), key);
            }
        }
    }
    (rooms, buildings)
}

fn grid(sc: &Scene) -> &zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid {
    &sc.state.as_ref().expect("state").world.meta_grid
}

#[test]
#[ignore = "loads a real save twice (about a minute in release)"]
fn the_scene_over_the_menu_world_holds_the_same_chunks_and_the_save_s_room_flags() {
    let root = root();
    let Some(real) = real_save(&root).filter(|_| root.join("media/lua").is_dir()) else {
        eprintln!("skipped: no game install or no save of the real game in profile/Saves/Sandbox");
        return;
    };
    let cache = std::env::temp_dir().join(format!("pz-menu-world-{}", std::process::id()));
    let save = cache.join("Saves/Sandbox/R");
    copy_dir(&real, &save);
    std::fs::write(cache.join("latestSave.ini"), "R\nSandbox\n").expect("latestSave.ini");

    // the menu: Continue on the copy, the loading screen, its click
    let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
    {
        let mut game = s.lm.statics.state.game.borrow_mut();
        game.game_mode = "Sandbox".into();
        game.game_save_world = "R".into();
    }
    s.start_loading();
    for _ in 0..4 {
        s.frame(false).expect("queue, then loading");
    }
    for _ in 0..2100 {
        s.frame(false).expect("loading screen");
    }
    s.mouse(
        0,
        0,
        [true, false, false, false, false, false, false, false],
        100,
    );
    s.frame(false).expect("click");
    let start = s.world_start.clone().expect("world start");
    let (scripts, meta_grid) = s.world_for_scene().expect("the menu's world");

    let t = Instant::now();
    let own = scene::load_streaming_with_menu(
        &root,
        Some(&save),
        start.x,
        start.y,
        4,
        false,
        None,
        None,
        None,
        None,
    )
    .expect("the scene's own world");
    let own_time = t.elapsed();
    let t = Instant::now();
    let reused = scene::load_streaming_with_menu(
        &root,
        Some(&save),
        start.x,
        start.y,
        4,
        false,
        None,
        None,
        Some(MenuWorld {
            scripts: Some(scripts),
            meta_grid,
        }),
        None,
    )
    .expect("the scene over the menu's world");
    let reused_time = t.elapsed();
    eprintln!(
        "scene load: {:.2}s on its own world, {:.2}s over the menu's",
        own_time.as_secs_f64(),
        reused_time.as_secs_f64()
    );

    // the same squares with the same objects
    let (a, b) = (objects(&own), objects(&reused));
    assert!(!a.is_empty());
    assert_eq!(a.len(), b.len(), "squares");
    for (k, v) in &a {
        assert_eq!(Some(v), b.get(k), "square {k:?}");
    }

    let (rooms, buildings) =
        read_map_meta(&std::fs::read(save.join("map_meta.bin")).expect("map_meta.bin"));
    let (og, rg) = (grid(&own), grid(&reused));
    // the building keys: both read the save's
    assert_eq!(og.building_defs.len(), rg.building_defs.len(), "buildings");
    let mut keyed = 0;
    for (o, r) in og.building_defs.iter().zip(&rg.building_defs) {
        assert_eq!((o.meta_id, o.key_id), (r.meta_id, r.key_id), "building");
        keyed += usize::from(buildings.values().any(|&k| k == r.key_id));
    }
    assert!(keyed > 0);
    // the room flags: the menu's grid holds the save's, the scene's own draws lightsActive with Random(1)
    let mut count: HashMap<i64, usize> = HashMap::new();
    for r in &rg.room_defs {
        *count.entry(r.meta_id).or_default() += 1;
    }
    let mut saved: HashMap<i64, usize> = HashMap::new();
    for (_, _, id) in rooms.keys() {
        *saved.entry(*id).or_default() += 1;
    }
    let (mut checked, mut own_differs) = (0usize, 0usize);
    for ((_, _, id), flags) in &rooms {
        if count.get(id) != Some(&1) || saved[id] != 1 {
            continue; // a meta id of two cells, or a room map_meta.bin names that no cell has
        }
        let i = rg
            .room_defs
            .iter()
            .position(|r| r.meta_id == *id)
            .expect("room");
        let r = &rg.room_defs[i];
        assert_eq!(
            (r.explored, r.lights_active, r.done_spawn, r.roof_fixed),
            (
                flags & 1 != 0,
                flags & 2 != 0,
                flags & 4 != 0,
                flags & 8 != 0
            ),
            "room {id}"
        );
        checked += 1;
        own_differs += usize::from(og.room_defs[i].lights_active != r.lights_active);
    }
    eprintln!(
        "{checked} rooms of map_meta.bin match the menu's grid; the scene's own grid has lightsActive wrong in {own_differs}"
    );
    assert!(checked > 0);
    let _ = std::fs::remove_dir_all(&cache);
}
