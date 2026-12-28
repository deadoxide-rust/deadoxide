//! MenuSession's MainScreenState over the player's install: enter, update and exit through the GameStateMachine.
#[path = "support/fmod_recorder.rs"]
mod fmod_recorder;
use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::fmod::fmod::fmod_manager::FmodManager;
use zomboid_engine::fmod::fmod::fmod_sound_emitter::AudioPlayer;
use zomboid_engine::fmod::fmod::fmod_sound_emitter::FmodTables;
use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use zomboid_engine::se::krka::kahlua::vm::object::Object;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use zomboid_engine::zombie::iso::chunk_save::{ClassSave, SaveLoadContext};
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid;
use zomboid_engine::zombie::iso::iso_world::IsoWorld;
use zomboid_engine::zombie::lua::client_boot::{MenuSession, MenuState};
use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;
use zomboid_engine::zombie::lua::exposed_ui::ui_manager;
use zomboid_engine::zombie::radio::media::recorded_media::RecordedMedia;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;

/// UIManager.getUI() is empty.
fn super_ui_is_empty(s: &MenuSession) -> bool {
    zomboid_engine::zombie::lua::exposed_ui::ui_manager(&s.lm.statics)
        .borrow()
        .ui
        .is_empty()
}

#[test]
fn main_screen_enters_updates_and_exits_through_the_machine() {
    // the game folder as tools/oracle.sh finds it: PZ_ROOT, else the parent of the repo
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    if !root.join("media/lua").is_dir() {
        eprintln!("skipped: no game install above the repo");
        return;
    }
    let cache = std::env::temp_dir().join(format!("pz-menu-session-{}", std::process::id()));
    std::fs::create_dir_all(&cache).expect("cache dir");
    let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
    s.states.states = vec![MenuState::MainScreen];
    s.states.loop_to_state = 0;
    s.frame(false).expect("enter and update");
    let logo = s.main_screen_state.logo.expect("PZ_Logo element");
    assert!(s.main_screen_state.elements[logo].tex_width > 0);
    // enter sets 100, the frame's update counts one down
    assert_eq!(s.main_screen_state.restart_debounce_click_timer, 99);

    s.states.force_next_state(Some(MenuState::TermsOfService));
    s.frame(false).expect("exit");
    assert_eq!(s.main_screen_state.fade_alpha, 1.0);
    assert!(s.main_screen_state.video_tex.is_none());
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn start_loading_reaches_the_loading_screen_and_waits_for_the_click() {
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    if !root.join("media/lua").is_dir() {
        eprintln!("skipped: no game install above the repo");
        return;
    }
    let cache = std::env::temp_dir().join(format!("pz-loading-session-{}", std::process::id()));
    std::fs::create_dir_all(&cache).expect("cache dir");
    let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
    s.start_loading();
    for _ in 0..4 {
        s.frame(false).expect("queue, then loading");
    }
    assert_eq!(s.states.current, Some(MenuState::GameLoading));
    assert!(!s.loading.game.unexpected_error);
    // the loading thread ran to its end over the stubs
    assert!(s.loading.game.done && s.loading.game.player_created);
    // IsoWorld.init ran on a save folder with no files: no world version, and on through the cell load to the
    // chunks' data, which is not ported; with no map/ folder every chunk would be brand new
    assert_eq!(s.world_load.world.saved_world_version, -1);
    assert!(!s
        .loading
        .not_ported
        .contains("iso.CellLoader.LoadCellBinaryChunk"));
    assert!(s.loading.not_ported.contains("iso.IsoChunk.LoadChunk"));
    assert!(s.world_load.chunk_loads.iter().all(|&(_, _, disk)| !disk));
    // the loading screen queues the black quad and text
    assert!(s.sprites().num_sprites > 1);

    // a new game: click to skip comes after the 33 seconds of intro, 1/60 s a frame
    for _ in 0..2100 {
        s.frame(false).expect("intro");
    }
    assert!(s.loading.game.showed_click_to_skip);
    assert!(s.ingame.is_none());
    s.mouse(
        0,
        0,
        [true, false, false, false, false, false, false, false],
        100,
    );
    s.frame(false).expect("click");
    // the click: GameLoadingState.exit, then the IngameState (redirectState) made and entered
    assert_eq!(s.states.current, Some(MenuState::Ingame));
    assert!(s.ingame.as_ref().is_some_and(|i| !i.loading));
    // UIManager.init cleared the loading screen's UI; nothing in the port re-adds an element without a player
    assert!(super_ui_is_empty(&s));
    // a new game: no player was read, so IngameState.render draws no player's world
    s.frame(false).expect("ingame");
    assert_eq!(s.ingame_frame.updates, 1);
    assert_eq!(s.ingame_frame.renders, 2);
    assert!(s.ingame_frame.world_render.is_empty());
    assert!(s.world_start.is_none());
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn clicking_continue_reaches_the_loading_screen() {
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    if !root.join("media/lua").is_dir() {
        eprintln!("skipped: no game install above the repo");
        return;
    }
    // a save the menu offers as the latest one: world version 249, no mods, its player alive
    let cache = std::env::temp_dir().join(format!("pz-continue-session-{}", std::process::id()));
    let save = cache.join("Saves/Sandbox/T");
    std::fs::create_dir_all(&save).expect("save dir");
    let mut map_ver = 249i32.to_be_bytes().to_vec();
    map_ver.extend(13i32.to_be_bytes());
    map_ver.extend("Muldraugh, KY".encode_utf16().flat_map(u16::to_be_bytes));
    std::fs::write(save.join("map_ver.bin"), map_ver).expect("map_ver.bin");
    std::fs::write(save.join("mods.txt"), "VERSION = 1,\nmods\n{\n}\n").expect("mods.txt");
    // map_worldgen.bin as WorldGenParams.save writes it: "WGEN", version 249, the seed (StringUTF: an empty one is a
    // zero short), then the generated world's cells 10..20 on both axes, inside the authored map
    let mut worldgen = b"WGEN".to_vec();
    worldgen.extend(249i32.to_be_bytes());
    worldgen.extend(0i16.to_be_bytes());
    for v in [10i32, 10, 20, 20] {
        worldgen.extend(v.to_be_bytes());
    }
    std::fs::write(save.join("map_worldgen.bin"), worldgen).expect("map_worldgen.bin");
    rusqlite::Connection::open(save.join("players.db"))
        .and_then(|db| {
            db.execute_batch(
                "CREATE TABLE localPlayers(id INTEGER PRIMARY KEY, name TEXT, isDead BOOLEAN);
                 INSERT INTO localPlayers VALUES(1, 'Bob', 0)",
            )
        })
        .expect("players.db");
    std::fs::write(cache.join("latestSave.ini"), "T\nSandbox\n").expect("latestSave.ini");

    let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
    s.states.states = vec![MenuState::MainScreen];
    s.states.loop_to_state = 0;
    // the menu ignores clicks until its `delay` has run out
    for i in 0..60 {
        s.mouse(0, 0, [false; 8], i * 100);
        s.frame(true).expect("menu");
    }
    // where the Lua put the "Continue" label, handed out through an error message
    let label = s
        .run_lua(
            "local o = MainScreen.instance.latestSaveOption assert(o:isReallyVisible()) \
             error('@' .. math.floor(o:getAbsoluteX() + o:getWidth() / 2) .. ' ' \
             .. math.floor(o:getAbsoluteY() + o:getHeight() / 2) .. '@')",
        )
        .expect_err("the position");
    let mut at = label.split('@').nth(1).expect("position").split(' ');
    let mut next = || -> i32 { at.next().and_then(|v| v.parse().ok()).expect("number") };
    let (x, y) = (next(), next());

    let down = [true, false, false, false, false, false, false, false];
    for (i, buttons) in [[false; 8], [false; 8], down, [false; 8]]
        .into_iter()
        .enumerate()
    {
        s.mouse(x, y, buttons, 6000 + 100 * i as i64);
        s.frame(true).expect("click");
    }
    // 42.23 requests confirmation when continuing a version 249 world.
    s.run_lua(
        "local m = assert(MainScreen.instance.checkSavefileModal) assert(m.yes) m:onClick(m.yes)",
    )
    .expect("accept conversion in the isolated test save");
    for _ in 0..4 {
        s.frame(false).expect("queue, then loading");
    }
    assert_eq!(s.states.current, Some(MenuState::GameLoading));
    assert!(!s.loading.game.unexpected_error);

    s.take_meta_grid();
    // IsoWorld.init read the save: its version and map, and built the meta grid of that map. The grid's bounds are the
    // lowest and highest cell named by the map's lot headers (`<x>_<y>.lotheader`), read here straight from the folder,
    // widened by the saved world generator's cells (IsoMetaGrid.CreateStep1); those lie inside the map here.
    let w = &s.world_load;
    assert_eq!(w.world.saved_world_version, 249);
    assert_eq!(s.lm.statics.state.game.borrow().game_map, "Muldraugh, KY");
    let (mut min, mut max) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
    for e in std::fs::read_dir(root.join("media/maps/Muldraugh, KY")).expect("map folder") {
        let name = e.expect("entry").file_name().to_string_lossy().into_owned();
        let Some(xy) = name.strip_suffix(".lotheader") else {
            continue;
        };
        let (x, y) = xy.split_once('_').expect("x_y");
        let (x, y): (i32, i32) = (x.parse().expect("x"), y.parse().expect("y"));
        (min, max) = ((min.0.min(x), min.1.min(y)), (max.0.max(x), max.1.max(y)));
    }
    let g = w
        .meta_grid
        .as_ref()
        .expect("CreateStep1 and CreateStep2 ran");
    assert_eq!((w.world_gen.min_x_cell, w.world_gen.max_y_cell), (10, 20));
    assert_eq!(((g.min_x, g.min_y), (g.max_x, g.max_y)), (min, max));
    assert!(!g.buildings.is_empty());
    // a live player, but this made-up players.db has no position columns: LoadPlayerForInfo's query fails, is
    // logged, and the load stops there
    assert!(w.player.is_none());
    assert!(
        w.logged.iter().any(|e| e.contains("worldversion")),
        "{:?}",
        w.logged
    );
    let _ = std::fs::remove_dir_all(&cache);
}

/// The first save the real game wrote into the isolated profile (`profile/Saves/Sandbox/<name>`), if there is one.
fn real_save(root: &Path) -> Option<std::path::PathBuf> {
    let dir = root.join("project_zomboid_rust/profile/Saves/Sandbox");
    let mut saves: Vec<_> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("map_ver.bin").is_file() && p.join("players.db").is_file())
        .collect();
    saves.sort();
    saves.into_iter().next()
}

/// A copy of the files the load reads (the real save is never touched) in `cache/Saves/Sandbox/R`, and the
/// `latestSave.ini` that names it.
fn copy_real_save(real: &Path, cache: &Path) {
    let save = cache.join("Saves/Sandbox/R");
    std::fs::create_dir_all(&save).expect("save dir");
    for name in [
        "map_ver.bin",
        "map_sand.bin",
        "map_t.bin",
        "map_worldgen.bin",
        "map_meta.bin",
        "map_basements.bin",
        "map_zone.bin",
        "map_animals.bin",
        "players.db",
        "mods.txt",
        "WorldDictionary.bin",
        "recorded_media.bin",
        "vehicles.db",
    ] {
        if real.join(name).is_file() {
            std::fs::copy(real.join(name), save.join(name)).expect("copy");
        }
    }
    if let Ok(cells) = std::fs::read_dir(real.join("metagrid")) {
        std::fs::create_dir_all(save.join("metagrid")).expect("metagrid dir");
        for e in cells.flatten() {
            std::fs::copy(e.path(), save.join("metagrid").join(e.file_name())).expect("copy cell");
        }
    }
    // the chunk files (map/<wx>/<wy>.bin): the cell load asks for them
    if let Ok(columns) = std::fs::read_dir(real.join("map")) {
        for col in columns.flatten() {
            let to = save.join("map").join(col.file_name());
            std::fs::create_dir_all(&to).expect("map dir");
            for e in std::fs::read_dir(col.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                std::fs::copy(e.path(), to.join(e.file_name())).expect("copy chunk");
            }
        }
    }
    std::fs::write(cache.join("latestSave.ini"), "R\nSandbox\n").expect("latestSave.ini");
}

#[test]
fn continue_reads_a_save_the_game_wrote() {
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    let Some(real) = real_save(&root).filter(|_| root.join("media/lua").is_dir()) else {
        eprintln!("skipped: no game install or no save of the real game in profile/Saves/Sandbox");
        return;
    };
    // a copy of the files the load reads, so the real save is never touched
    let cache = std::env::temp_dir().join(format!("pz-real-save-{}", std::process::id()));
    copy_real_save(&real, &cache);
    let save = cache.join("Saves/Sandbox/R");

    let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
    // what the menu's Continue sets before it starts the load (Core.gameMode, Core.gameSaveWorld)
    {
        let mut game = s.lm.statics.state.game.borrow_mut();
        game.game_mode = "Sandbox".into();
        game.game_save_world = "R".into();
    }
    s.start_loading();
    for _ in 0..4 {
        s.frame(false).expect("queue, then loading");
    }
    assert!(!s.loading.game.unexpected_error);
    s.take_meta_grid();
    let w = &s.world_load;
    assert_eq!(w.world.saved_world_version, 249);
    // 42.23, Windows save version 249. MapMetaProbe on the installed jar reports the following
    // ordered diagnostics. Hash all invalid room/building lines (LF-joined, no trailing LF).
    if real.ends_with("2026-11-28_18-31-51") {
        use sha2::{Digest, Sha256};
        // what OnLoadMapZones' registrations log comes before them
        let (zones, logged): (Vec<_>, Vec<_>) = w.logged.iter().cloned().partition(|l| {
            l.starts_with("111ERROR: not adding suspicious zone")
                || l.starts_with("checkVehiclesZones: ")
        });
        assert_eq!(zones.len(), 4, "{zones:?}");
        assert_eq!(logged.len(), 530);
        assert_eq!(
            logged[0],
            "duplicate RoomDef.metaID for room at 10707,9484,0"
        );
        let diagnostics = logged[1..528].join("\n");
        assert_eq!(
            format!("{:x}", Sha256::digest(diagnostics.as_bytes())),
            "095d5e39b007afc0c429763cd40cb4278af012e49d73481890e160df9f962e8e"
        );
        assert_eq!(logged[528], "loading 5632 zones from map_zone.bin");
        assert_eq!(logged[529], "loading 121 zones from map_animals.bin");
    }

    // SandboxOptions.save in 42.23 writes version 253 even when loading a 249 save.
    let mut sand = std::fs::read(save.join("map_sand.bin")).expect("map_sand.bin");
    assert_eq!(&sand[..4], b"SAND");
    sand[4..8].copy_from_slice(&253i32.to_be_bytes());
    let options =
        s.lm.statics
            .state
            .sandbox_options
            .borrow()
            .clone()
            .expect("SandboxOptions.instance");
    assert_eq!(options.0.borrow().save(), sand);

    // map_meta.bin, map_zone.bin and map_animals.bin were read
    assert!(w.map_meta.is_some());
    assert!(w.map_zone.is_some());
    assert!(w.map_animals.is_some());
    assert!(!w.meta_grid.as_ref().expect("meta grid").zones.is_empty());

    // the player's position, from players.db as the game stored it: IsoChunkMap.worldXa/Ya/Za are the floored
    // squares, IsoWorld.worldX/worldY the chunk (8 squares)
    let (x, y, z): (f64, f64, f64) = rusqlite::Connection::open(save.join("players.db"))
        .and_then(|db| {
            db.query_row("SELECT x, y, z FROM localPlayers WHERE id = 1", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
        })
        .expect("player 1");
    assert_eq!(w.chunk_map.get("worldXa"), Some(&(x.floor() as i32)));
    assert_eq!(w.chunk_map.get("worldYa"), Some(&(y.floor() as i32)));
    assert_eq!(w.chunk_map.get("worldZa"), Some(&(z.floor() as i32)));
    assert_eq!(
        (w.world.world_x, w.world.world_y),
        ((x / 8.0).floor() as i32, (y / 8.0).floor() as i32)
    );
    assert!(!s
        .loading
        .not_ported
        .contains("iso.IsoWorld.LoadPlayerForInfo"));

    // IsoCell.LoadPlayer (PlayerDB.loadLocalPlayer(1)) made IsoPlayer.players[0] from the row's data: where it stands
    // and who it is, against the row's own columns (x, y, z, name) as the game wrote them
    assert!(!s.loading.not_ported.contains("iso.IsoCell.LoadPlayer"));
    let name: String = rusqlite::Connection::open(save.join("players.db"))
        .and_then(|db| {
            db.query_row("SELECT name FROM localPlayers WHERE id = 1", [], |r| {
                r.get(0)
            })
        })
        .expect("player 1 name");
    {
        let p = w
            .player0
            .as_ref()
            .expect("IsoPlayer.players[0]")
            .player
            .borrow();
        let m = &p.character.moving;
        assert_eq!((m.x, m.y, m.z), (x as f32, y as f32, z as f32));
        let desc = p.character.descriptor.as_ref().expect("descriptor");
        assert_eq!(format!("{} {}", desc.forename, desc.surname), name);
    }

    // CellLoader.LoadCellBinaryChunk made the cell around the player's chunk: chunkGridWidth from CalcChunkWidth on
    // the session's 1280x720 screen is 13 (13 * 1280/1920 * 1.5), every chunk of the 13x13 window around the player
    // went through the World Streamer once and into chunk map 0's slot (the save's corner is far from the map's edge)
    assert!(!s
        .loading
        .not_ported
        .contains("iso.CellLoader.LoadCellBinaryChunk"));
    assert!(!s
        .loading
        .not_ported
        .contains("iso.IsoChunkMap.CalcChunkWidth"));
    let g = w.grid.borrow();
    let cell = g.cell.as_ref().expect("IsoWorld.currentCell");
    assert_eq!((cell.width, cell.height), (256, 256));
    let (wx, wy) = (w.world.world_x, w.world.world_y);
    assert_eq!(g.chunks.chunk_grid_width, 13);
    let mut asked: Vec<(i32, i32)> = w.chunk_loads.iter().map(|&(x, y, _)| (x, y)).collect();
    asked.sort();
    let window: Vec<(i32, i32)> = (wx - 6..=wx + 6)
        .flat_map(|x| (wy - 6..=wy + 6).map(move |y| (x, y)))
        .collect();
    assert_eq!(asked, window);
    // each chunk the save holds is read from its map/<wx>/<wy>.bin
    for &(x, y, disk) in &w.chunk_loads {
        assert_eq!(
            disk,
            real.join(format!("map/{x}/{y}.bin")).is_file(),
            "{x},{y}"
        );
    }
    if real.ends_with("2026-11-28_18-31-51") {
        // that save holds the 19x19 chunks the game loaded around its player on a 1920x1080 screen
        assert!(w.chunk_loads.iter().all(|&(_, _, disk)| disk));
    }
    let map0 = &cell.chunk_map[0];
    assert_eq!((map0.world_x, map0.world_y), (wx, wy));
    for (i, slot) in map0.chunks_swap_a.iter().enumerate() {
        let c = &g.chunks.chunks[slot.expect("every slot filled")];
        assert_eq!(
            (c.wx - wx + 6, c.wy - wy + 6),
            ((i % 13) as i32, (i / 13) as i32)
        );
        assert!(c.loaded);
    }

    // IsoChunk.LoadChunk filled each chunk of the window from its map/<wx>/<wy>.bin: every square the file holds is
    // in the session's chunk with the same objects (sprite names, in order). Expected values from an independent read
    // of the same files through the chunk-save reader (the `chunksave` oracle's), with its own sprite manager, item
    // factory and Rand, and no meta grid. loadInWorldStreamerThread may only add squares (around objects, level 0).
    assert!(!s.loading.not_ported.contains("iso.IsoChunk.LoadChunk"));
    assert!(!s
        .loading
        .not_ported
        .contains("iso.IsoChunk.loadInWorldStreamerThread"));
    let tables_ref = w.chunk_tables.borrow();
    let tables = match tables_ref.as_ref().expect("chunk tables loaded") {
        Ok(t) => t,
        Err(e) => panic!("chunk tables: {e}"),
    };
    let scripts = ScriptManager::load(&root).expect("scripts");
    let (mut sm, alias) = IsoWorld::load_tile_sprites(&root, &scripts).expect("tile sprites");
    let dictionary = DictionaryData::load_from_byte_buffer(
        &std::fs::read(real.join("WorldDictionary.bin")).expect("dict"),
    )
    .expect("WorldDictionary.bin");
    let recorded =
        RecordedMedia::load(&std::fs::read(real.join("recorded_media.bin")).expect("media"))
            .expect("recorded_media.bin");
    let lua =
        std::fs::read_to_string(root.join("media/lua/shared/RecordedMedia/recorded_media.lua"))
            .expect("recorded_media.lua");
    let factory = InventoryItemFactory::new(&dictionary, &scripts, recorded, &lua);
    let mut grid = IsoMetaGrid::default();
    let mut rand = RandAbstract::new(zomboid_engine::java::Random::new(0));
    let mut compared = 0;
    let mut unread = Vec::new();
    let mut objects = 0;
    let mut kinds = std::collections::BTreeMap::<String, usize>::new();
    let (mut written, mut refused) = (0, std::collections::BTreeSet::new());
    for slot in map0.chunks_swap_a.iter().flatten() {
        let c = &g.chunks.chunks[*slot];
        let file = real.join(format!("map/{}/{}.bin", c.wx, c.wy));
        let Ok(data) = std::fs::read(&file) else {
            continue;
        };
        let mut ctx = SaveLoadContext {
            sprites: &mut sm,
            alias: &alias,
            dictionary: &dictionary,
            items: &factory,
            meta_grid: &mut grid,
            rand: &mut rand,
            has_lot_header: false,
        };
        let expected = match IsoChunk::load_from_disk_or_buffer(&data, c.wx, c.wy, &mut ctx) {
            Ok(ch) => ch,
            Err(e) => {
                // a gap of the reader: the session met the same one and made the chunk brand new
                assert!(e.contains("not ported"), "{e}");
                unread.push(format!("Error loading chunk {},{}: {e}", c.wx, c.wy));
                continue;
            }
        };
        for z in expected.get_min_level()..=expected.get_max_level() {
            for y in 0..8 {
                for x in 0..8 {
                    let Some(e) = expected.get_grid_square(x, y, z) else {
                        continue;
                    };
                    let got = c
                        .get_grid_square(x, y, z)
                        .unwrap_or_else(|| panic!("square {x},{y},{z} of chunk {},{}", c.wx, c.wy));
                    let names = |objs: &[zomboid_engine::zombie::iso::iso_object::IsoObject],
                                 sm: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager| {
                        objs.iter()
                            .map(|o| o.sprite.and_then(|r| sm.sprite(r).name.clone()))
                            .collect::<Vec<_>>()
                    };
                    assert_eq!(
                        names(&got.objects, &tables.sprites),
                        names(&e.objects, &sm),
                        "square {},{},{}",
                        e.x,
                        e.y,
                        e.z
                    );
                    objects += e.objects.len();
                    let containers = e.objects.iter().filter_map(|o| o.save.as_ref());
                    for item in containers
                        .flat_map(|v| &v.containers)
                        .flat_map(|c| &c.items)
                    {
                        // `save_changed` against the bytes the game wrote, then with a change of the base part
                        // (identical items share the first one's bytes: theirs differ by the id)
                        let mut own = item.raw.clone();
                        own[7..11].copy_from_slice(&item.id.to_be_bytes());
                        let mut same = item.save_changed(&factory).expect("as read");
                        if same != own && !own.windows(10).any(|w| w == b"customName") {
                            // InventoryItem.load's setCustomName gives every item the mod data, which an item the game
                            // wrote before ever loading it has not: only that entry may be new
                            use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue;
                            let added = LuaValue::String("customName".into());
                            let mut plain = item.clone();
                            if let Some(t) = &mut plain.table {
                                t.entries.retain(|(k, _)| *k != added);
                            }
                            same = plain.save_changed(&factory).expect("as read");
                        }
                        if [item.color_red, item.color_green, item.color_blue] != [1.0; 3]
                            && same.len() == own.len() + 4
                        {
                            // InventoryItem.load makes a rolled colour a custom one: the next save has its 4 bytes too
                            own[11] |= 16;
                            let size = i32::from_be_bytes([own[0], own[1], own[2], own[3]]) + 4;
                            own[..4].copy_from_slice(&size.to_be_bytes());
                            let at = (0..own.len())
                                .find(|&i| same[i] != own[i])
                                .unwrap_or(own.len());
                            same.drain(at..at + 4);
                        }
                        assert_eq!(same, own);
                        // what each class writes, against the end of the bytes the game wrote
                        let mut end = zomboid_engine::java_nio::ByteBufferWriter::new();
                        item.kind
                            .save(&mut end, &factory, &mut Vec::new())
                            .expect("a writer");
                        assert!(
                            item.raw.ends_with(end.bytes()),
                            "{}: {:?}",
                            item.full_type,
                            item.kind
                        );
                        let kind = format!("{:?}", item.item_type);
                        *kinds.entry(kind).or_insert(0) += 1;
                        use zomboid_engine::zombie::inventory::inventory_item::ItemKind;
                        let mut turned = item.clone();
                        (turned.favorite, turned.world_z_rotation) = (true, 90.0);
                        if matches!(item.kind, ItemKind::Key(_)) {
                            // Key.setKeyId, as BaseVehicle.createVehicleKey does
                            turned.key_id = 7341;
                        }
                        match turned.save_changed(&factory) {
                            Ok(raw) => {
                                let mut b = zomboid_engine::java_nio::ByteBuffer::wrap(&raw);
                                let mut back = zomboid_engine::zombie::inventory::inventory_item::InventoryItem::load_item(
                                    &mut b,
                                    zomboid_engine::zombie::iso::chunk_save::WORLD_VERSION,
                                    &factory,
                                )
                                .expect("reads back")
                                .expect("an item");
                                back.raw.clone_from(&turned.raw);
                                if let ItemKind::Key(k) = &mut turned.kind {
                                    k.key_id = Some(turned.key_id);
                                }
                                assert_eq!(back, turned);
                                written += 1;
                            }
                            Err(e) => {
                                assert!(e.contains("not ported"), "{e}");
                                refused.insert(item.full_type.clone());
                            }
                        }
                    }
                }
            }
        }
        compared += 1;
    }
    eprintln!("written by class: {kinds:?}");
    eprintln!("items written after a change: {written}, refused types: {refused:?}");
    assert!(written > 0);
    unread.sort();
    let mut gaps = w.chunk_gaps.clone();
    gaps.sort();
    assert_eq!(gaps, unread);
    if real.ends_with("2026-11-28_18-31-51") {
        // every chunk of the 13x13 window is in that save, and the reader loads all of them (two hold an IsoCompost)
        assert_eq!(compared, 169);
        assert!(unread.is_empty());
    }

    // the World Streamer's other calls: IsoChunk.setCache and updateBuildings (no effect in 42.21.0),
    // VehiclesDB2.loadChunk over the save's vehicles.db, and IsoWorld.init's calculateZExtentsForChunkMap
    for m in [
        "iso.IsoChunk.setCache",
        "iso.IsoChunk.updateBuildings",
        "vehicles.VehiclesDB2.loadChunk",
        "iso.IsoChunkMap.calculateZExtentsForChunkMap",
    ] {
        assert!(!s.loading.not_ported.contains(m), "{m}");
    }
    // the vehicle rows taken are those of vehicles.db in the window's chunks (an independent query of the file)
    if real.join("vehicles.db").is_file() {
        let db = rusqlite::Connection::open(real.join("vehicles.db")).expect("vehicles.db");
        let mut q = db
            .prepare("SELECT id, wx, wy FROM vehicles WHERE wx >= ?1 AND wx <= ?2 AND wy >= ?3 AND wy <= ?4")
            .expect("query");
        let mut expected: Vec<(i32, i32, i32)> = q
            .query_map([wx - 6, wx + 6, wy - 6, wy + 6], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .expect("rows")
            .map(|r| r.expect("row"))
            .collect();
        expected.sort();
        let mut got: Vec<(i32, i32, i32)> = w
            .vehicles_loaded
            .iter()
            .map(|&(id, cx, cy, _, _)| (id, cx, cy))
            .collect();
        got.sort();
        assert_eq!(got, expected);
    }
    assert!(
        compared > 0 && objects > 0,
        "{compared} chunks, {objects} objects"
    );
    drop(g);
    drop(tables_ref);

    // no world start before the loading screen is clicked through
    assert!(s.world_start.is_none());
    for _ in 0..2100 {
        s.frame(false).expect("loading screen");
    }
    assert!(s.loading.game.showed_click_to_skip);
    s.mouse(
        0,
        0,
        [true, false, false, false, false, false, false, false],
        100,
    );
    s.frame(false).expect("click");
    // the window client's world scene starts on this save at the player's position from players.db
    let start = s.world_start.clone().expect("world start");
    assert_eq!(start.save_dir, save);
    assert_eq!((start.x, start.y, start.z), (x as f32, y as f32, z as f32));

    // the IngameState: entered on the loaded world, with players[0] taken as the player read
    assert_eq!(s.states.current, Some(MenuState::Ingame));
    // IsoChunkMap.processAllLoadGridSquare polled every chunk IsoWorld.init had copied out of loadGridSquare
    assert!(s
        .world_load
        .grid
        .borrow()
        .chunks
        .load_grid_square
        .is_empty());
    assert!(!s
        .loading
        .not_ported
        .contains("iso.IsoChunkMap.processAllLoadGridSquare"));
    for _ in 0..3 {
        s.frame(false).expect("ingame");
    }
    assert_eq!(s.ingame_frame.updates, 3);
    // each render asked for player 0's world (the window client draws it) under the UI
    assert_eq!(s.ingame_frame.world_render, vec![0]);
    // the chunk maps of the loaded cell still hold the 13x13 window around the player
    let held = {
        let g = s.world_load.grid.borrow();
        let cell = g.cell.as_ref().expect("cell");
        cell.chunk_map[0].chunks_swap_a.iter().flatten().count()
    };
    assert_eq!(held, 169);
    // players[0]'s Stats as the HUD's Lua reads them: one object, the save's values inside each stat's range
    // (CharacterStat: Panic 0..100, Temperature 20..40), set clamping to the range, reset back to the default
    s.run_lua(
        "local p = getSpecificPlayer(0) local st = p:getStats() assert(st == p:getStats()) \
         local t = st:get(CharacterStat.TEMPERATURE) assert(t >= 20 and t <= 40, t) \
         assert(st:set(CharacterStat.PANIC, 150) and st:get(CharacterStat.PANIC) == 100) \
         assert(st:isAtMaximum(CharacterStat.PANIC) and not st:set(CharacterStat.PANIC, 120)) \
         st:reset(CharacterStat.PANIC) assert(st:get(CharacterStat.PANIC) == 0) \
         assert(CharacterStat.PANIC:getId() == 'Panic' and CharacterStat.ENDURANCE:getDefaultValue() == 1)",
    )
    .expect("stats from Lua");
    // the inventory page's floor container (ItemContainer: id -1, capacity 50, a "floor" type ignores traits), the
    // player's inventory weighed by the character's maxWeight (8 before any BodyDamage update), and triggerEvent
    // handing its parameters to the event's callbacks
    s.run_lua(
        "local f = ItemContainer.new('floor', nil, nil) assert(not f:isExplored()) f:setExplored(true) \
         assert(f:isExplored() and f:getType() == 'floor') local p = getSpecificPlayer(0) \
         assert(f:getEffectiveCapacity(p) == 50 and f:getMaxWeight() == 50) \
         assert(p:getInventory():getMaxWeight() == 8) \
         local got Events.OnRefreshInventoryWindowContainers.Add(function(a, b) got = tostring(a) .. b end) \
         triggerEvent('OnRefreshInventoryWindowContainers', 'page', 'begin') assert(got == 'pagebegin', got)",
    )
    .expect("containers from Lua");
    // the inventory page's loop over the save's items (6 worn clothes, belt included, as the original IsoPlayer.load
    // gives them in the chunksave oracle's PLY line; an ID card; a key ring): getItems is one list,
    // worn clothes are equipped Clothing, the key ring is an unequipped InventoryContainer tagged KeyRing whose one
    // inner container holds at most 50 (an item's container)
    s.run_lua(
        "local p = getSpecificPlayer(0) local inv = p:getInventory() local it = inv:getItems() \
         assert(it == inv:getItems()) local worn, ring = 0, nil \
         for i = 0, it:size() - 1 do local x = it:get(i) \
           if x:getCategory() == 'Clothing' then assert(p:isEquipped(x)) worn = worn + 1 end \
           if x:hasTag(ItemTag.KEY_RING) then ring = x end end \
         assert(worn == 6, worn) assert(ring and ring:getCategory() == 'Container' and not p:isEquipped(ring)) \
         assert(ring:isItemType(ItemType.CONTAINER) and not ring:isItemType(ItemType.FOOD)) \
         local c = ring:getInventory() assert(c == ring:getInventory() and c:getCapacity() <= 50) \
         assert(c:getMaxWeight() == c:getCapacity() and c:getEffectiveCapacity(nil) == c:getCapacity())",
    )
    .expect("items from Lua");
    // the key ring's button: its name is the one the real game saved when it named the starting key ring after the
    // character (written with the game in Portuguese: "Porta-chaves <name>", not the script's "Key Ring"), its
    // texture the Item_KeyRing one getTexture finds (one object), and it has no visual
    s.run_lua(
        "local it = getSpecificPlayer(0):getInventory():getItems() local ring \
         for i = 0, it:size() - 1 do if it:get(i):getFullType() == 'Base.KeyRing' then ring = it:get(i) end end \
         assert(ring:getName():sub(1, 13) == 'Porta-chaves ', ring:getName()) \
         assert(ring:getTex() ~= nil and ring:getTex() == getTexture('Item_KeyRing')) \
         assert(ring:getVisual() == nil and ring:getClothingItem() == nil)",
    )
    .expect("key ring button from Lua");
    // the inventory pane's refreshContainer: wornItems lists the 6 worn clothes as the same objects getItems holds (it
    // keys a table by them), hand items are equipped, the inventory contains its own items and not the bag's, the
    // bag's inner container belongs to the ring, getItemsFromCategory("Container") finds the ring, and drawDirty is
    // false: the page's own refreshContainer cleared it while OnCreatePlayer built the page
    s.run_lua(
        "local p = getSpecificPlayer(0) local inv = p:getInventory() local it = inv:getItems() local mine = {} \
         for i = 0, it:size() - 1 do mine[it:get(i)] = true assert(not it:get(i):isHidden()) \
           assert(type(it:get(i):getName(p)) == 'string') end \
         local w = p:getWornItems() assert(w == p:getWornItems() and w:size() == 6) \
         for i = 0, w:size() - 1 do local x = w:get(i):getItem() \
           assert(mine[x] and x:getCategory() == 'Clothing' and p:isEquipped(x)) end \
         for _, h in ipairs({p:getPrimaryHandItem(), p:getSecondaryHandItem()}) do assert(mine[h] and p:isEquipped(h)) end \
         local rings = inv:getItemsFromCategory('Container') assert(rings:size() == 1) local ring = rings:get(0) \
         assert(inv:contains(ring) and not ring:getInventory():contains(ring)) \
         assert(ring:getInventory():getContainingItem() == ring and inv:getContainingItem() == nil) \
         assert(not inv:isDrawDirty()) inv:setDrawDirty(true) assert(inv:isDrawDirty()) inv:setDrawDirty(false)",
    )
    .expect("inventory pane from Lua");
    // the items inside the key ring: one list for its inner container, each item in it and not in the inventory, and
    // the page's recursive count (luautils.countItemsRecursive) is the inventory's items plus the ring's
    s.run_lua(
        "local inv = getSpecificPlayer(0):getInventory() local ring = inv:getItemsFromCategory('Container'):get(0) \
         local c = ring:getInventory() local inner = c:getItems() assert(inner == c:getItems()) \
         for i = 0, inner:size() - 1 do local x = inner:get(i) \
           assert(c:contains(x) and not inv:contains(x) and type(x:getFullType()) == 'string') end \
         assert(c:getItemsFromCategory('Container'):size() == 0) \
         local n = luautils.countItemsRecursive({inv}) \
         assert(n == inv:getItems():size() + inner:size(), n)",
    )
    .expect("key ring contents from Lua");
    // the loot page's first reads: the player's facing is one of the IsoDirections constants (the same objects, as
    // the page compares them with ==), getCell is the player's cell, and a floor container clears to drawDirty
    s.run_lua(
        "local p = getSpecificPlayer(0) local d = p:getDir() local found = false \
         for _, k in ipairs({'N', 'NW', 'W', 'SW', 'S', 'SE', 'E', 'NE'}) do found = found or d == IsoDirections[k] end \
         assert(found) assert(getCell() ~= nil and getCell() == p:getCell()) \
         local c = ItemContainer.new('floor', nil, nil) c:setDrawDirty(false) c:removeItemsFromProcessItems() c:clear() \
         assert(c:isDrawDirty())",
    )
    .expect("loot page reads from Lua");
    // the squares around the player: one object per square (the player's current square among them), nil outside
    // the loaded chunk map, canReachTo true for the same square and false two tiles away or on another level
    s.run_lua(
        "local p = getSpecificPlayer(0) local sq = p:getCurrentSquare() \
         local x, y, z = p:getX(), p:getY(), p:getZ() local c = getCell() \
         assert(sq ~= nil and c:getGridSquare(x, y, z) == sq and c:getGridSquare(x, y, z) == c:getGridSquare(x, y, z)) \
         assert(c:getGridSquare(0, 0, 0) == nil) assert(sq:canReachTo(sq)) \
         local far = c:getGridSquare(x + 2, y, z) assert(far ~= nil and not sq:canReachTo(far)) \
         local up = c:getGridSquare(x + 1, y, z + 1) assert(up == nil or not sq:canReachTo(up)) \
         assert(sq:getObjects() == sq:getObjects() and sq:getObjects():size() > 0) \
         assert(sq:getWorldObjects():size() == 0 and sq:getStaticMovingObjects():size() == 0)",
    )
    .expect("squares from Lua");
    // both inventory pages were built by OnCreatePlayer (before UIManager.setPlayerInventory): the
    // character's lists the inventory and the key ring, the loot page only the floor (the save's 3x3 squares around
    // the player hold no container, no item on the floor and no corpse)
    s.run_lua(
        "local d = getPlayerData(0) local inv, loot = d.playerInventory, d.lootInventory \
         assert(#inv.backpacks == 2, #inv.backpacks) \
         assert(inv.backpacks[1].inventory == getSpecificPlayer(0):getInventory()) \
         assert(#loot.backpacks == 1, #loot.backpacks) local f = loot.backpacks[1].inventory \
         assert(f:getType() == 'floor' and f:isEmpty() and f:getItems() == f:getItems()) \
         assert(loot.inventoryPane.inventory == f and f:getParent() == nil and f:getOutermostContainer() == f)",
    )
    .expect("inventory pages from Lua");
    // ISPlayerDataObject.createInventoryInterface handed player 0's two pages to UIManager.setPlayerInventory
    // (setUIName "inventory0" and "loot0"); another player's index leaves them, nil clears them (ISPlayerData:24)
    let page_names = |s: &MenuSession| {
        let m = zomboid_engine::zombie::lua::exposed_ui::ui_manager(&s.lm.statics);
        let m = m.borrow();
        let name = |u: &Option<
            std::rc::Rc<dyn zomboid_engine::se::krka::kahlua::vm::object::Userdata>,
        >| {
            u.as_ref().map(|u| {
                zomboid_engine::zombie::ui::ui_element::ui_element(u)
                    .map(|e| e.0.borrow().uiname.clone())
                    .unwrap_or_default()
            })
        };
        (name(&m.player_inventory_ui), name(&m.player_loot_ui))
    };
    let pages = (Some("inventory0".to_string()), Some("loot0".to_string()));
    assert_eq!(page_names(&s), pages);
    s.run_lua("UIManager.setPlayerInventory(1, nil, nil)")
        .expect("setPlayerInventory(1)");
    assert_eq!(page_names(&s), pages);
    s.run_lua("UIManager.setPlayerInventory(0, nil, nil)")
        .expect("setPlayerInventory(0)");
    assert_eq!(page_names(&s), (None, None));
    let _ = std::fs::remove_dir_all(&cache);
}

/// The real menu scripts must route the profession's NEXT to a visible preview and update its draw data.
#[test]
fn profession_next_queues_avatar_and_appearance_controls_update_it() {
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    if !root.join("media/lua").is_dir() {
        eprintln!("skipped: no game install; set PZ_ROOT");
        return;
    }
    let cache = std::env::temp_dir().join(format!("pz-character-menu-{}", std::process::id()));
    std::fs::create_dir_all(&cache).expect("cache dir");
    let mut session = MenuSession::boot(&root, &cache.to_string_lossy(), 0, false).expect("boot");
    session.enable_avatar_previews();
    session.states.states = vec![MenuState::MainScreen];
    session.states.loop_to_state = 0;
    for frame in 0..60 {
        session.mouse(0, 0, [false; 8], frame * 100);
        session.frame(true).expect("main-menu frame");
    }

    session
        .run_lua("MainScreen.instance.charCreationProfession:setVisible(true)")
        .expect("show the profession screen");
    let mut now = 6000;
    for pressed in [false, true, false, false] {
        let mut buttons = [false; 8];
        buttons[0] = pressed;
        // NEXT, as measured in the 1280Ãƒâ€”720 MenuScreensProbe, after the profession screen is visible.
        session.mouse(1228, 698, buttons, now);
        session.frame(true).expect("profession NEXT input");
        now += 1100;
    }
    let before = session.menu_avatars().pop().unwrap_or_else(|| {
        let visible = session.run_lua(
            "local m=MainScreen.instance
             error('screens: ' .. tostring(m.charCreationProfession:isReallyVisible()) ..
                   ' / ' .. tostring(m.charCreationMain:isReallyVisible()))",
        );
        let log = &session.lm.statics.loader.borrow().log;
        panic!(
            "no visible preview after NEXT: {visible:?}; boot={:?}; recent Lua log={:?}",
            session.boot_errors,
            &log[log.len().saturating_sub(15)..],
        );
    });

    // Invoke the actual picker's callback with a different index, so this stays independent of the default skin.
    session
        .run_lua(
            "local screen = CharacterCreationMain.instance
         local oldIndex = MainScreen.instance.desc:getHumanVisual():getSkinTextureIndex()
         screen.colorPickerSkin.index = (oldIndex + 1) % 5 + 1
         screen:onSkinColorPicked({r=1, g=1, b=1}, true)",
        )
        .expect("skin picker callback");
    session.mouse(0, 0, [false; 8], now);
    session.frame(true).expect("preview after skin selection");
    let after = session.menu_avatars().pop().expect("avatar stays visible");
    assert_eq!(before.rect, after.rect);
    assert_ne!(before.skin_texture, after.skin_texture);

    session
        .run_lua(
            "local avatar = CharacterCreationMain.instance.avatarPanel
             avatar:onTurnChar(avatar.turnRightButton, 0, 0)",
        )
        .expect("turn-right callback");
    session.frame(true).expect("rotated preview");
    let rotated = session.menu_avatars().pop().expect("avatar stays visible");
    assert_ne!(after.direction, rotated.direction);
    if before.clothing.is_empty() {
        let outfit = session.run_lua("CharacterCreationMain.instance:randomGenericOutfit()");
        panic!("NEXT did not fill the initial worn outfit: {outfit:?}");
    }

    session
        .run_lua(
            "local screen = CharacterCreationMain.instance
         local options = false
         for _, _ in pairs(screen.clothingCombo) do options = true break end
         assert(options, 'initial clothing controls')
         screen.genderCombo.selected = 2
         screen:onGenderSelected(screen.genderCombo)",
        )
        .expect("body selection and its default outfit");
    session.frame(true).expect("male avatar");
    let male = session.menu_avatars().pop().expect("male avatar");
    assert!(!male.female);

    session.run_lua(
        "local screen = CharacterCreationMain.instance
         local visual = MainScreen.instance.desc:getHumanVisual()
         local function selectOther(combo, old, first, second, apply)
             local replacement = old == first and second or first
             for i = 1, #combo.options do
                 if combo:getOptionData(i) == replacement then
                     combo.selected = i
                     apply(screen, combo)
                     return
                 end
             end
             error('missing appearance option: ' .. replacement)
         end
         selectOther(screen.hairTypeCombo, visual:getHairModel(), 'CrewCut', 'Picard', screen.onHairTypeSelected)
         selectOther(screen.beardTypeCombo, visual:getBeardModel(), 'Chops', 'Moustache', screen.onBeardTypeSelected)
         screen:onHairColorPicked({r=1, g=0, b=0}, true)",
    ).expect("haircut, beard and color controls");
    session.frame(true).expect("hair and beard preview");
    let styled = session.menu_avatars().pop().expect("styled avatar");
    let hair = styled.hair.as_ref().expect("visible hair style");
    let beard = styled.beard.as_ref().expect("visible beard style");
    assert_ne!(
        male.hair.as_ref().map(|style| &style.model),
        Some(&hair.model)
    );
    assert_ne!(
        male.beard.as_ref().map(|style| &style.model),
        Some(&beard.model)
    );
    assert_eq!(hair.tint, [255, 0, 0]);
    assert_eq!(beard.tint, [255, 0, 0]);

    session
        .run_lua(
            "local screen = CharacterCreationMain.instance
         for slot, combo in pairs(screen.clothingCombo) do
             if combo.selected > 1 then
                 combo.selected = 1
                 screen:onClothingComboSelected(combo, slot)
                 return
             end
         end
         error('no worn garment in clothing controls')",
        )
        .expect("remove a selected garment");
    session
        .frame(true)
        .expect("outfit preview after removing garment");
    let undressed = session.menu_avatars().pop().expect("avatar stays visible");
    assert_eq!(styled.clothing.len(), undressed.clothing.len() + 1);
}

/// WornItems.setItem: the installed BodyLocations.lua makes LongSkirt exclusive with Pants, so wearing a long skirt
/// through the descriptor (as CharacterCreationMain's clothing combos do) takes the trousers off; the same location
/// replaces its item.
#[test]
fn a_long_skirt_takes_the_trousers_off_the_descriptor() {
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    if !root.join("media/lua").is_dir() {
        eprintln!("skipped: no game install; set PZ_ROOT");
        return;
    }
    let cache = std::env::temp_dir().join(format!("pz-worn-exclusive-{}", std::process::id()));
    std::fs::create_dir_all(&cache).expect("cache dir");
    let mut session = MenuSession::boot(&root, &cache.to_string_lossy(), 0, false).expect("boot");
    session.states.states = vec![MenuState::MainScreen];
    session.states.loop_to_state = 0;
    for frame in 0..60 {
        session.mouse(0, 0, [false; 8], frame * 100);
        session.frame(true).expect("main-menu frame");
    }
    session
        .run_lua(
            "local desc = MainScreen.instance.desc
             local function loc(id) return ItemBodyLocation.get(ResourceLocation.of(id)) end
             desc:setWornItem(loc('base:pants'), instanceItem('Base.Trousers_Denim'))
             assert(desc:getWornItem(loc('base:pants')) ~= nil, 'trousers worn')
             desc:setWornItem(loc('base:longskirt'), instanceItem('Base.Skirt_Long'))
             assert(desc:getWornItem(loc('base:pants')) == nil, 'the long skirt left the trousers on')
             assert(desc:getWornItem(loc('base:longskirt')) ~= nil, 'skirt worn')
             desc:setWornItem(loc('base:longskirt'), nil)
             assert(desc:getWornItem(loc('base:longskirt')) == nil, 'skirt removed')",
        )
        .expect("worn items follow BodyLocations.lua's exclusions");
    let _ = std::fs::remove_dir_all(&cache);
}

/// A stock single-player start runs the installed region and character screens and enters its selected world.
#[test]
fn new_game_enters_rosewood_with_the_customized_character() {
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    if !root.join("media/lua").is_dir() {
        eprintln!("skipped: no game install; set PZ_ROOT");
        return;
    }
    let cache = std::env::temp_dir().join(format!("pz-rosewood-new-game-{}", std::process::id()));
    std::fs::create_dir_all(&cache).expect("isolated menu cache");
    let mut session = MenuSession::boot(&root, &cache.to_string_lossy(), 0, false).expect("boot");
    session.enable_avatar_previews();
    session.states.states = vec![MenuState::MainScreen];
    session.states.loop_to_state = 0;
    for frame in 0..60 {
        session.mouse(0, 0, [false; 8], frame * 100);
        session.frame(true).expect("main menu");
    }

    session
        .run_lua(
            "local solo = MainScreen.instance.soloScreen
         solo:setVisible(true)
         solo:onItemClick(solo.panels[1], 0, 0)
         solo:clickPlay()
         assert(MapSpawnSelect.instance:isReallyVisible(), 'spawn screen should be visible')",
        )
        .expect("open the installed spawn screen from a stock preset");
    session.frame(true).expect("spawn screen draws");
    session.run_lua(
        "local screen = MapSpawnSelect.instance
         screen.textEntry:setText('RosewoodRegression')
         for i, row in ipairs(screen.listbox.items) do
             if row.item.region and row.item.region.name == 'Rosewood, KY' then
                 screen.listbox.selected = i
                 screen:onOptionMouseDown(screen.nextButton, 0, 0)
                 assert(MainScreen.instance.charCreationProfession:isReallyVisible(), 'profession screen')
                 return
             end
         end
         error('Rosewood missing from the installed spawn list')",
    ).expect("select Rosewood");
    session.run_lua(
        "local main = MainScreen.instance
         main.desc:setCharacterProfession(CharacterProfession.UNEMPLOYED)
         local profession = main.charCreationProfession
         local slowReader = CharacterTraitDefinition.getCharacterTraitDefinition(CharacterTrait.SLOW_READER)
         profession:addTrait(slowReader)
         profession:onOptionMouseDown(profession.playButton, 0, 0)
         local screen = main.charCreationMain
         screen.forenameEntry:setText('Riley')
         screen.surnameEntry:setText('Rose')
         screen.genderCombo.selected = 2
         screen:onGenderSelected(screen.genderCombo)
         screen.forenameEntry:setText('Riley')
         screen.surnameEntry:setText('Rose')
         local old = main.desc:getHumanVisual():getSkinTextureIndex()
         screen.colorPickerSkin.index = (old + 1) % 5 + 1
         screen:onSkinColorPicked({r=1, g=1, b=1}, true)
         local function selectStyle(combo, style, apply)
             for i = 1, #combo.options do
                 if combo:getOptionData(i) == style then
                     combo.selected = i
                     apply(screen, combo)
                     return
                 end
             end
             error('missing appearance option: ' .. style)
         end
         selectStyle(screen.hairTypeCombo, 'CrewCut', screen.onHairTypeSelected)
         selectStyle(screen.beardTypeCombo, 'Chops', screen.onBeardTypeSelected)",
    ).expect("choose and personalize the character");
    session.frame(true).expect("customized avatar frame");
    let avatar = session.menu_avatars().pop().expect("avatar before Play");
    assert!(!avatar.female && !avatar.clothing.is_empty());
    assert!(avatar.hair.is_some() && avatar.beard.is_some());
    session
        .run_lua(
            "local screen = MainScreen.instance.charCreationMain
         screen:onOptionMouseDown(screen.playButton, 0, 0)",
        )
        .expect("press Play on the customized character");
    for _ in 0..4 {
        session.frame(false).expect("start new game loading");
    }
    assert!(
        !session.loading.game.unexpected_error,
        "{:?}",
        session.boot_errors
    );
    // the loading steps' events ran their Lua handlers, forageSystem.init (OnLoadedMapZones) to its end
    assert!(session.boot_errors.is_empty(), "{:?}", session.boot_errors);
    session
        .run_lua(
            "local zones = 0
         for _ in pairs(forageSystem.lootTable) do zones = zones + 1 end
         if not forageSystem.isInitialised or zones == 0 then error('no loot table') end",
        )
        .expect("forageSystem.init filled the loot table");
    // OnLoadMapZones ran with the meta grid and gave it back: the map's zones and basements are registered
    session.take_meta_grid();
    let zones = |s: &MenuSession| s.world_load.meta_grid.as_ref().map(|g| g.zones.len());
    assert_eq!(zones(&session), Some(5341));
    session.lend_meta_grid();
    assert!(!session
        .lm
        .statics
        .state
        .map_zones
        .borrow()
        .basements
        .is_empty());
    let reported = &session.loading.not_ported;
    assert!(!reported.iter().any(|m| m.contains("OnLoadMapZones")));
    for member in [
        "network.NetChecksum.comparer.beginCompare",
        "scripting.ScriptManager.LoadedAfterLua",
        "core.Core.initFBOs",
        "core.Core.initShaders",
        "iso.sprite.SkyBox.getInstance",
        "iso.IsoPuddles.getInstance",
        "iso.IsoWater.getInstance",
        "iso.LosUtil.init",
        "SoundManager.purge",
        "world.WorldDictionary.setIsNewGame",
        "Lua.LuaEventManager.suppressLuaCallbacks",
        "Lua.LuaEventManager.triggerEvent",
        "vehicles.BaseVehicle.LoadAllVehicleTextures",
        "TutorialManager",
        "GameTime",
        "iso.weather.ClimateManager",
        "iso.IsoWorld",
        "network.BodyDamageSync.instance",
        "vehicles.VehiclesDB2.init",
        // the new game's rules: loot, sandbox, dictionary, recipes and the new character
        "inventory.ItemPickerJava.Parse",
        "inventory.ItemPickerJava.InitSandboxLootSettings",
        "SandboxOptions.getInstance",
        "SandboxOptions.updateFromLua",
        "SandboxOptions.doesPowerGridExist",
        "SandboxOptions.handleOldZombiesFile2",
        "ZomboidGlobals.toLua",
        "inventory.ItemConfigurator.Preprocess",
        "world.WorldDictionary.init",
        "world.WorldDictionary.onWorldLoaded",
        "scripting.ScriptManager.PostTileDefinitions",
        "scripting.ScriptManager.PostWorldDictionaryInit",
        "scripting.ScriptManager.checkAutoLearn",
        "scripting.ScriptManager.checkMetaRecipes",
        "scripting.ScriptManager.VerifyAllCraftRecipesAreLearnable",
        "scripting.ScriptManager.hasLoadErrors",
        "entity.components.spriteconfig.SpriteConfigManager.HasLoadErrors",
        "characters.IsoPlayer.applyTraits",
        "iso.IsoWorld.getLuaTraits",
        "characters.SurvivorDesc.getCharacterProfession",
        "characters.professions.CharacterProfessionDefinition.getCharacterProfessionDefinition",
        "characters.professions.CharacterProfessionDefinition.hasGrantedRecipes",
        "core.Core.initPoisonousBerry",
        "core.Core.initPoisonousMushroom",
        "Lua.LuaEventManager.triggerEvent(OnNewGame)",
        "Lua.LuaEventManager.triggerEvent(OnPostMapLoad)",
    ] {
        assert!(!reported.contains(member), "{member}: {reported:?}");
    }
    // the basements, the breakable fences and the world's own state
    for prefix in [
        "basements.Basements",
        "iso.IsoMetaGrid.processZones",
        "buildingRooms.BuildingRoomsEditor",
        "iso.BrokenFences",
        "iso.BentFences",
        "text.templating.TemplateText.Initialize",
        "world.moddata.GlobalModData.init",
        "iso.InstanceTracker.load",
        "iso.MetaTracker.load",
        "statistics.StatisticsManager",
        "PersistentOutfits.init",
        // the tile definitions and the climate
        "iso.sprite.IsoSpriteManager",
        "ZomboidFileSystem.loadModTileDef",
        "gameStates.GameLoadingState.gameLoadingString",
        "core.textures.Texture.getSharedTexture",
        "iso.weather.ClimateManager.getInstance",
        "iso.weather.ClimateManager.init",
        "iso.weather.ClimateManager.postCellLoadSetSnow",
        "iso.weather.fog.ImprovedFog.init",
        "iso.weather.fx.WeatherFxMask.init",
        "iso.objects.ObjectRenderEffects.init",
        "iso.IsoWorld.LoadTileDefinitions",
        "iso.IsoWorld.SetCustomPropertyValues",
        "iso.IsoWorld.GenerateTilePropertyLookupTables",
        "iso.IsoWorld.registerFakeJumboTree",
        "iso.IsoWorld.loadedTileDefinitions",
        "Lua.LuaEventManager.triggerEvent(OnClimateManagerInit)",
        "vehicles.VehicleIDMap",
        "core.stash.StashSystem",
        "savefile.PlayerDB.setAllow(true)",
        "savefile.PlayerDB.isAllow",
        "globalObjects.",
        "iso.FishSchoolManager.",
        "radio.ZomboidRadio.Init",
        "chat.",
        "GameWindow.save",
        "core.SceneShaderStore.initShaders",
        "iso.PuddlesShader",
        "iso.WaterShader",
        "iso.sprite.SkyBoxShader",
        "characters.animals.AnimalDefinitions.getAnimalDefs",
        "VirtualZombieManager.init",
        "entity.GameEntityManager.Init",
        "core.skinnedmodel.animation.debug.AnimationPlayerRecorder",
        "iso.SpawnPoints.",
        "iso.areas.isoregion.IsoRegions.init",
        "iso.areas.SafeHouse.init",
        "iso.IsoChunk.LoadChunk",
        "iso.IsoChunk.loadInWorldStreamerThread",
        "iso.IsoGridSquare.isFree",
        "iso.IsoObjectPicker.Init",
        "iso.WorldStreamer.create",
        "iso.LightingThread.create",
        "iso.WorldConverter.convert",
        "iso.WorldMarkers.init",
        "pathfind.PolygonalMap2.init",
        "popman.ZombiePopulationManager.playerSpawnedAt",
        "inventory.types.MapItem.LoadWorldMap",
        "ReanimatedPlayers.loadReanimatedPlayers",
        "new vehicles.VehicleManager",
    ] {
        let mut left = reported
            .iter()
            .filter(|m| m.trim_start_matches("flag ").starts_with(prefix));
        assert_eq!(left.next(), None, "{prefix}");
    }
    // drawn for this world, written to its save, and there for the Lua
    let save = session
        .lm
        .statics
        .state
        .game
        .borrow()
        .game_save_world
        .clone();
    let save = cache.join("Saves/Apocalypse").join(save);
    for name in ["map_basements.bin", "z_outfits.bin"] {
        let size = std::fs::metadata(save.join(name)).map_or(0, |m| m.len());
        assert!(size > 1000, "{name}: {size} bytes");
    }
    // GameWindow.save of the new world
    for name in [
        "map_zone.bin",
        "map_worldgen.bin",
        "iTrack.bin",
        "metadata.bin",
        "statistics.bin",
        "reanimated.bin",
        "global_mod_data.bin",
        "map_symbols.bin",
        "map.bin",
        "recorded_media.bin",
        "radio/data/RADIO_SAVE.txt",
        "fishingData.bin",
        "entity_data.bin",
        "gos_farming.bin",
    ] {
        assert!(save.join(name).is_file(), "{name}");
    }
    // IsoBuilding.setAllExplored: no zombies come out of the rooms the character starts in
    let (x, y, z) = session.world_load.spawn_square.expect("spawn square");
    session.take_meta_grid();
    let grid = session.world_load.meta_grid.as_ref().expect("grid");
    let room = grid.get_room_at(x, y, z).expect("spawn room");
    let building = grid.room(room).building.expect("spawn building");
    for &room in &grid.building(building).rooms {
        assert!(grid.room(room).explored, "a room of the spawn building");
    }
    session.lend_meta_grid();
    assert!(!session.world_load.basement_placements.is_empty());
    session
        .run_lua(
            "if not ModData.exists('UniqueVehiclesSpawned') or not ModData.exists('forageData') then error('mod data') end
         if StashSystem.getPossibleStashes():size() == 0 then error('stashes') end
         if not TemplateText.Build('${firstname}'):match('^%a+') then error('template') end",
        )
        .expect("the world's state in Lua");
    let poisonous = &session.world_load.poisonous;
    assert!(poisonous.poisonous_berry.is_some() && poisonous.poisonous_mushroom.is_some());
    // Slow Reader and no profession: Fitness and Strength start at 5, and the starting items are in the inventory
    session
        .run_lua(
            "local player = getPlayer()
         if player:getPerkLevel(Perks.Fitness) ~= 5 or player:getPerkLevel(Perks.Strength) ~= 5 then error('levels') end
         if player:getXp():getXP(Perks.Strength) ~= Perks.Strength:getTotalXpForLevel(5) then error('xp') end
         local ring = player:getInventory():getFirstTypeRecurse('KeyRing')
         if not ring or not ring:getName():contains('Riley Rose') then error('key ring') end
         if not player:getInventory():getFirstTypeRecurse('IDcard') then error('ID card') end",
        )
        .expect("the new character's levels and items");
    for _ in 0..2100 {
        session.frame(false).expect("loading intro");
    }
    assert!(session.loading.game.showed_click_to_skip);
    session.mouse(
        0,
        0,
        [true, false, false, false, false, false, false, false],
        30_000,
    );
    session.frame(false).expect("enter the world");
    assert_eq!(session.states.current, Some(MenuState::Ingame));
    // OnCreatePlayer ran to its end, and the foraging window opens and draws
    assert!(session.boot_errors.is_empty(), "{:?}", session.boot_errors);
    session
        .run_lua(
            "ISSearchWindow.toggleWindow(getPlayer())
         local window = ISSearchWindow.players[getPlayer()]
         if not window or not window:getIsVisible() then error('search window') end
         if #window.searchFocus.options < 2 then error('no focus category') end",
        )
        .expect("open the search window");
    for _ in 0..3 {
        session.frame(false).expect("draw the search window");
    }
    assert!(
        session.ingame_errors.is_empty(),
        "{:?}",
        session.ingame_errors
    );

    let start = session
        .world_start
        .as_ref()
        .expect("handoff for a new game");
    assert!(start.save_dir.ends_with("RosewoodRegression"));
    assert!(start.save_dir.join("map").is_dir());
    let character = start
        .character
        .as_ref()
        .expect("selected character reaches the world");
    assert_eq!(character.descriptor.forename, "Riley");
    assert_eq!(character.descriptor.surname, "Rose");
    assert_eq!(character.descriptor.female, avatar.female);
    assert!(character
        .traits
        .iter()
        .any(|trait_id| trait_id.namespace == "base" && trait_id.path == "slowreader"));
    assert_eq!(character.skin_texture, avatar.skin_texture);
    assert_eq!(character.hair, avatar.hair);
    assert_eq!(character.beard, avatar.beard);
    assert_eq!(character.clothing, avatar.clothing);

    // Assert against the independently installed coordinates, not the table read back from the port's state.
    let fixture = std::fs::read_to_string(root.join("media/maps/Rosewood, KY/spawnpoints.lua"))
        .expect("installed Rosewood points");
    let point = format!(
        "posX = {}, posY = {}, posZ = {}",
        start.x.floor() as i32,
        start.y.floor() as i32,
        start.z as i32
    );
    assert!(
        fixture.lines().any(|line| line.contains(&point)),
        "{point} is not a Rosewood spawn"
    );
    drop(session);
    let _ = std::fs::remove_dir_all(cache);
}

/// The game's one IsoPlayer: after the save loads, the session's players[0] takes over the simulated player's state
/// (`session_player`), and the Lua the HUD runs reads it: position and current square, body health, stats.
/// ESC in a game: the first press closes the survival guide a first game opens, the next opens MainScreen over the
/// paused game, the next returns to it; its quit asks the window to close. (The player of a save without
/// recorded_media.bin, as the port's own new games write, loads too.)
#[test]
fn escape_opens_and_closes_the_pause_menu() {
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    let Some(real) = real_save(&root).filter(|_| root.join("media/lua").is_dir()) else {
        eprintln!("skipped: no game install or no save of the real game in profile/Saves/Sandbox");
        return;
    };
    let cache = std::env::temp_dir().join(format!("pz-esc-save-{}", std::process::id()));
    copy_real_save(&real, &cache);
    let _ = std::fs::remove_file(cache.join("Saves/Sandbox/R/recorded_media.bin"));
    let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
    {
        let mut game = s.lm.statics.state.game.borrow_mut();
        game.game_mode = "Sandbox".into();
        game.game_save_world = "R".into();
    }
    s.start_loading();
    for _ in 0..2104 {
        s.frame(false).expect("loading");
    }
    assert!(s.world_load.player0.is_some(), "players[0] loaded");
    let left = [true, false, false, false, false, false, false, false];
    s.mouse(0, 0, left, 100);
    s.frame(false).expect("click to start");
    let mut t = 200;
    let mut press = |s: &mut MenuSession, keys: &[usize]| {
        for held in [keys, &[]] {
            for i in 0..6 {
                t += 33;
                s.make_speed_controls();
                s.mouse(1, 1, [false; 8], t);
                s.keyboard(held);
                s.frame(i % 3 == 0).expect("in game");
            }
        }
        s.ui_flags()
    };
    press(&mut s, &[]);
    // the survival guide (SurvivalGuide.OnGameStart pauses the game while it shows)
    assert_eq!(press(&mut s, &[1]), (true, false), "the guide closed");
    assert_eq!(press(&mut s, &[1]), (false, true), "the pause menu");
    assert_eq!(press(&mut s, &[1]), (true, false), "back in the game");
    s.run_lua("getCore():quit()").expect("quit");
    assert!(s.lm.statics.state.exiting.get(), "back to the menu");
    assert!(!s.lm.statics.state.close_requested.get(), "not the desktop");
    let _ = std::fs::remove_dir_all(&cache);
}

/// One more frame of a session in the world, with these keys down.
type Step = Box<dyn FnMut(&mut MenuSession, &[usize])>;

/// A session continued from a copy of a save of the real game, past the click to start; None without the game or a save.
fn in_the_real_save(name: &str) -> Option<(MenuSession, std::path::PathBuf, Step)> {
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    let Some(real) = real_save(&root).filter(|_| root.join("media/lua").is_dir()) else {
        eprintln!("skipped: no game install or no save of the real game in profile/Saves/Sandbox");
        return None;
    };
    let cache = std::env::temp_dir().join(format!("pz-{name}-save-{}", std::process::id()));
    copy_real_save(&real, &cache);
    let _ = std::fs::remove_file(cache.join("Saves/Sandbox/R/recorded_media.bin"));
    let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
    {
        let mut game = s.lm.statics.state.game.borrow_mut();
        game.game_mode = "Sandbox".into();
        game.game_save_world = "R".into();
    }
    s.start_loading();
    for _ in 0..2104 {
        s.frame(false).expect("loading");
    }
    s.mouse(
        0,
        0,
        [true, false, false, false, false, false, false, false],
        100,
    );
    s.frame(false).expect("click to start");
    let mut t = 200;
    let mut step: Step = Box::new(move |s, keys| {
        t += 33;
        s.make_speed_controls();
        s.mouse(1, 1, [false; 8], t);
        s.keyboard(keys);
        s.frame(false).expect("in game");
    });
    for keys in [&[1usize][..], &[]] {
        for _ in 0..6 {
            step(&mut s, keys);
        }
    }
    Some((s, cache, step))
}

/// The session's sound, over a recorder.
fn attach_recorder(s: &mut MenuSession, fmod: &fmod_recorder::Recorder) {
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    let tables = FmodTables::new(FmodManager::init(&root).expect("banks"));
    s.attach_audio(Box::new(fmod.clone()), tables)
        .expect("sound");
}

/// The stove and the fridge nearest to the player: a stove that is on heats its container and what lies in it, and cools
/// when it is off; a fridge is cold while there is power, and warm once unplugged. What fries is heard once for all the
/// foods of a stove, and no more once it is off.
#[test]
fn a_stove_heats_and_a_fridge_cools() {
    let Some((mut s, cache, mut step)) = in_the_real_save("stove") else {
        return;
    };
    s.run_lua(
        "local p = getSpecificPlayer(0) \
         for y = -20, 20 do for x = -20, 20 do for z = 0, 1 do \
           local sq = getCell():getGridSquare(p:getX() + x, p:getY() + y, z) \
           for i = 0, sq and sq:getObjects():size() - 1 or -1 do \
             local o = sq:getObjects():get(i) \
             if instanceof(o, 'IsoStove') and not o:isMicrowave() then STOVE = STOVE or o end \
             for c = 0, o:getContainerCount() - 1 do \
               if o:getContainerByIndex(c):getType() == 'fridge' then \
                 FRIDGE = FRIDGE or o COLD = COLD or o:getContainerByIndex(c) \
               end \
             end \
           end \
         end end end \
         POWERED = STOVE ~= nil and FRIDGE ~= nil and STOVE:getContainer():isPowered()",
    )
    .expect("the kitchen");
    if s.run_lua("assert(POWERED)").is_err() {
        eprintln!("skipped: no stove and fridge with power near the player of this save");
        let _ = std::fs::remove_dir_all(&cache);
        return;
    }
    let fmod = fmod_recorder::Recorder::default();
    attach_recorder(&mut s, &fmod);
    s.run_lua(
        "STEAK = STOVE:getContainer():AddItem('Base.Steak') STEAK:setHeat(1) \
         SECOND = STOVE:getContainer():AddItem('Base.Steak') SECOND:setHeat(1) \
         STOVE:Toggle() assert(STOVE:Activated(), 'on') \
         assert(COLD:getTemperature() < 0.21, 'cold') \
         FRIDGE:setIsUnplugged(true) \
         assert(COLD:getTemperature() > 0.21, 'unplugged') \
         FRIDGE:setIsUnplugged(false)",
    )
    .expect("on");
    for _ in 0..450 {
        step(&mut s, &[]);
    }
    s.run_lua(
        "HOT = STOVE:getContainer():getTemperature() \
         assert(HOT > 1, 'the stove') assert(STEAK:getHeat() > 1, 'the steak') \
         assert(HOT > 1.7, 'hot enough to cook: ' .. HOT) \
         STEAK:setHeat(1.7) SECOND:setHeat(1.7)",
    )
    .expect("hot");
    // the game's minute turns
    for _ in 0..120 {
        step(&mut s, &[]);
    }
    s.run_lua("assert(STEAK:getCookingTime() > 0, 'it cooks')")
        .expect("cooks");
    let frying = fmod.playing("FryingFood");
    assert_eq!(frying.len(), 1, "{:?}", fmod.events());
    let state = |v: i32| format!("{} CookingState={v}", frying[0]);
    assert!(fmod.parameters().contains(&state(0)));
    // one of them burns: a group of its own
    s.run_lua("SECOND:setCookingTime(SECOND:getMinutesToCook() + 1)")
        .expect("burning");
    for _ in 0..3 {
        step(&mut s, &[]);
    }
    let both = fmod.playing("FryingFood");
    assert_eq!(both.len(), 2, "{:?}", fmod.events());
    let burning = format!("{} CookingState=1", both[1]);
    assert!(fmod.parameters().contains(&burning));
    s.run_lua("HOT = STOVE:getContainer():getTemperature() STOVE:Toggle() STEAK:setHeat(1) SECOND:setHeat(1)")
        .expect("turned off");
    for _ in 0..60 {
        step(&mut s, &[]);
    }
    assert_eq!(fmod.playing("FryingFood"), [0i64; 0]);
    s.run_lua(
        "assert(not STOVE:Activated()) assert(STOVE:getContainer():getTemperature() < HOT, 'cools')",
    )
    .expect("off");
    let _ = std::fs::remove_dir_all(&cache);
}

/// ISTextEntryBox typed in: a click gives it the keyboard, the keys edit it, Ctrl+A / X / V go through the clipboard, a
/// drag selects, Enter reaches its Lua and a click elsewhere takes the keyboard away
#[test]
fn a_text_box_is_typed_in() {
    use zomboid_engine::zombie::input::game_keyboard::KeyEvent;
    let Some((mut s, _cache, mut step)) = in_the_real_save("typing") else {
        return;
    };
    s.run_lua(
        "BOX = ISTextEntryBox:new('', 300, 300, 200, 24) BOX:initialise() BOX:instantiate() \
         BOX:addToUIManager() ENTERED = 0 LOST = 0 CHANGED = 0 \
         BOX.onCommandEntered = function() ENTERED = ENTERED + 1 end \
         BOX.onLostFocus = function() LOST = LOST + 1 end \
         BOX.onTextChange = function() CHANGED = CHANGED + 1 end",
    )
    .expect("the box");
    let key = |key: i32| KeyEvent {
        key,
        down: true,
        character: 0,
    };
    let typed = |text: &str| -> Vec<KeyEvent> {
        let all = text.encode_utf16().map(|character| KeyEvent {
            character,
            ..key(0)
        });
        all.collect()
    };
    let mut now = 1_000_000;
    let mut frame =
        |s: &mut MenuSession, at: (i32, i32), left: bool, events: Vec<KeyEvent>, held: &[usize]| {
            now += 700;
            let mut down = [false; 8];
            down[0] = left;
            s.mouse(at.0, at.1, down, now);
            s.keyboard(held);
            s.key_events(events);
            s.frame(true).expect("a frame");
        };
    step(&mut s, &[]);
    let inside = (450, 312);
    // not clicked yet: the keyboard is the game's
    frame(&mut s, inside, false, typed("x"), &[]);
    s.run_lua("assert(BOX:getInternalText() == '')")
        .expect("empty");
    frame(&mut s, inside, true, vec![], &[]);
    frame(&mut s, inside, false, typed("ola mundo"), &[]);
    assert!(s.is_typing());
    s.run_lua(
        "assert(BOX:getInternalText() == 'ola mundo', BOX:getInternalText()) assert(CHANGED == 9)",
    )
    .expect("typed");
    // Backspace, Home, Delete; the game's own key reads stay false
    frame(
        &mut s,
        inside,
        false,
        vec![key(14), key(199), key(211)],
        &[14],
    );
    s.run_lua("assert(BOX:getInternalText() == 'la mund') assert(not isKeyDown(14))")
        .expect("edited");
    // Ctrl+A, Ctrl+X, then twice Ctrl+V
    frame(&mut s, inside, false, vec![], &[29]);
    frame(&mut s, inside, false, vec![key(30), key(45)], &[29]);
    s.run_lua("assert(BOX:getInternalText() == '') assert(Clipboard.getClipboard() == 'la mund')")
        .expect("cut");
    frame(&mut s, inside, false, vec![key(47), key(47)], &[29]);
    s.run_lua("assert(BOX:getInternalText() == 'la mundla mund')")
        .expect("pasted");
    // a drag from the end to the left edge selects all of it: the next letter replaces it
    frame(&mut s, inside, false, vec![], &[]);
    frame(&mut s, (900, 700), true, vec![], &[]);
    s.run_lua("assert(LOST == 2, LOST)").expect("left");
    assert!(!s.is_typing());
    frame(&mut s, inside, false, vec![], &[]);
    frame(&mut s, inside, true, vec![], &[]);
    frame(&mut s, (301, 312), true, vec![], &[]);
    frame(&mut s, (301, 312), false, typed("z"), &[]);
    s.run_lua("assert(BOX:getInternalText() == 'z', BOX:getInternalText())")
        .expect("replaced");
    // a text wider than the box scrolls and still draws; Enter; only numbers
    for _ in 0..12 {
        frame(&mut s, inside, false, typed("largo "), &[]);
    }
    frame(&mut s, inside, false, vec![key(28)], &[]);
    s.run_lua("assert(ENTERED == 1) BOX:clear() BOX:setOnlyNumbers(true)")
        .expect("entered");
    frame(&mut s, inside, false, typed("a1-b2.5"), &[]);
    s.run_lua("assert(BOX:getInternalText() == '1-2.5', BOX:getInternalText())")
        .expect("numbers");
}

/// UIElement.StartOutline and EndOutline: only what is drawn between them is under the outline shader
#[test]
fn the_outline_covers_only_its_own_drawing() {
    let Some((mut s, _cache, mut step)) = in_the_real_save("outline") else {
        return;
    };
    s.run_lua(
        "local p = ISPanel:new(10, 10, 300, 300) p:initialise() p:instantiate() p:addToUIManager() \
         local t = getTexture('media/ui/ResizeIcon.png') W, H = t:getWidthOrig(), t:getHeightOrig() \
         p.render = function(self) self:drawTexture(t, 0, 0, 1, 1, 1, 1) \
           self:StartOutline(t, 0.5, 0.25, 0.5, 0.75, 1) self:drawTexture(t, 90, 0, 1, 1, 1, 1) \
           self:EndOutline() self:drawTexture(t, 180, 0, 1, 1, 1, 1) end",
    )
    .expect("the panel");
    let client = s.lm.statics.state.client.borrow().clone();
    let client = client.expect("the client");
    client.textures.borrow_mut().finish_loading();
    step(&mut s, &[]);
    let sprites = s.sprites();
    let first = sprites.sprite[..sprites.num_sprites]
        .iter()
        .position(|d| d.outline.is_some())
        .expect("an outlined sprite");
    let axes: Vec<_> = sprites.sprite[first - 1..first + 2]
        .iter()
        .map(|d| (d.x0, d.outline))
        .collect();
    let [before, (100.0, Some([x, y, color @ ..])), after] = axes[..] else {
        panic!("{axes:?}");
    };
    assert_eq!((before, after), ((10.0, None), (190.0, None)));
    assert_eq!(color, [0.25, 0.5, 0.75, 1.0]);
    drop(sprites);
    s.run_lua(&format!(
        "assert(math.abs(W * {x} - 0.5) < 0.001 and math.abs(H * {y} - 0.5) < 0.001)"
    ))
    .expect("the step");
}

/// ISAnimalUI: the window opens, and its UI3DModel shows the cow in an idle pose that moves
#[test]
fn the_animal_window_shows_the_cow() {
    let Some((mut s, _cache, mut step)) = in_the_real_save("cowui") else {
        return;
    };
    s.enable_avatar_previews();
    s.run_lua(
        "local p = getSpecificPlayer(0) \
         local breed = AnimalDefinitions.getDef('cow'):getBreeds():get(0) \
         COW = addAnimal(getCell(), p:getXi() + 1, p:getYi(), p:getZi(), 'cow', breed) \
         COW:addToWorld() \
         COWUI = ISAnimalUI:new(100, 100, 680, 500, COW, p) \
         COWUI:initialise() COWUI:addToUIManager()",
    )
    .expect("the window");
    let mut shown = |s: &mut MenuSession| {
        for _ in 0..10 {
            step(s, &[]);
        }
        let all = s.menu_avatars();
        all.into_iter().find_map(|a| a.animal).expect("the cow")
    };
    let first = shown(&mut s);
    assert!(!first.0.mesh.is_empty() && !first.0.texture.is_empty());
    assert!(first.0.scale > 0.0);
    assert!(shown(&mut s) != first, "the cow stands still");
    s.run_lua("assert(COWUI.avatarPanel == nil or COWUI:isVisible())")
        .expect("open");
}

/// A cow beside the player: calm, it moos once; stressed, that voice takes the place of the other; its pain is heard over
/// both and waits for nobody.
#[test]
fn a_cow_has_a_voice() {
    let Some((mut s, cache, mut step)) = in_the_real_save("cow") else {
        return;
    };
    let fmod = fmod_recorder::Recorder::default();
    attach_recorder(&mut s, &fmod);
    // what the world window does each frame: where the listener is, and the animals' turn
    {
        let host = s.audio().expect("sound");
        let m = &s.world_load.player0.as_ref().expect("a player").player;
        let m = m.borrow().character.moving.clone();
        let core = &mut host.system.borrow_mut().core;
        core.num_players = 1;
        core.players[0] = Some(AudioPlayer {
            x: m.x,
            y: m.y,
            z: m.z,
            has_square: true,
            deaf: false,
            dead: false,
        });
    }
    let mut frames = |s: &mut MenuSession| {
        for _ in 0..40 {
            step(s, &[]);
            s.tick_animals();
        }
    };
    s.run_lua(
        "local p = getSpecificPlayer(0) \
         local breed = AnimalDefinitions.getDef('cow'):getBreeds():get(0) \
         COW = addAnimal(getCell(), p:getXi() + 1, p:getYi(), p:getZi(), 'cow', breed) \
         COW:addToWorld() COW:setDebugStress(0)",
    )
    .expect("a cow");
    frames(&mut s);
    let playing = |name: &str| fmod.playing(&format!("Cow/Voice/{name}")).len();
    assert_eq!(playing("Idle"), 1, "{:?}", fmod.events());
    s.run_lua("COW:playStressedSound()").expect("stressed");
    frames(&mut s);
    let all = [playing("Idle"), playing("Stressed")];
    assert_eq!(all, [0, 1], "{:?}", fmod.events());
    s.run_lua("assert(COW:playBreedSound('pain') ~= 0)")
        .expect("pain");
    frames(&mut s);
    let all = [playing("Idle"), playing("Stressed"), playing("Pain")];
    assert_eq!(all, [0, 0, 1], "{:?}", fmod.events());
    let _ = std::fs::remove_dir_all(&cache);
}

/// The generator of the game's own item: on the ground, connected and on, it powers its square, burns fuel with the clock
/// and stops when it is turned off.
#[test]
fn a_generator_powers_its_square_and_burns_fuel() {
    let Some((mut s, cache, mut step)) = in_the_real_save("generator") else {
        return;
    };
    s.run_lua(
        "local sq = getSpecificPlayer(0):getCurrentSquare() \
         G = IsoGenerator.new(instanceItem('Base.Generator'), getCell(), sq) \
         assert(sq:getGenerator() == G, 'on its square') \
         assert(not sq:haveElectricity(), 'off') \
         G:setCondition(100) G:setFuel(5) G:setConnected(true) G:setActivated(true)",
    )
    .expect("a generator");
    for _ in 0..5 {
        step(&mut s, &[]);
    }
    s.run_lua(
        "assert(G:isActivated() and G:getFuel() == 5, 'on') \
         assert(getSpecificPlayer(0):getCurrentSquare():haveElectricity(), 'powered') \
         getGameTime():setNightsSurvived(getGameTime():getNightsSurvived() + 1)",
    )
    .expect("it runs");
    for _ in 0..5 {
        step(&mut s, &[]);
    }
    s.run_lua(
        "assert(G:getFuel() < 5, 'a day of fuel') G:setCondition(100) \
         G:setActivated(false)",
    )
    .expect("it burnt fuel");
    for _ in 0..5 {
        step(&mut s, &[]);
    }
    s.run_lua("assert(not getSpecificPlayer(0):getCurrentSquare():haveElectricity(), 'off')")
        .expect("no power");
    let _ = std::fs::remove_dir_all(&cache);
}

/// DrainableComboItem.update: a lit torch in the hand loses one use each ten minutes, out of the hand it goes off, and
/// a lit candle burns wherever it is, on the floor too.
#[test]
fn a_torch_and_a_candle_use_themselves_up() {
    let Some((mut s, cache, mut step)) = in_the_real_save("drain") else {
        return;
    };
    s.run_lua(
        "local inv = getSpecificPlayer(0):getInventory() \
         T = inv:AddItem('Base.HandTorch') T:setActivated(true) TU = T:getCurrentUses() \
         R = inv:AddItem('Base.HandTorch') R:setActivated(false) RU = R:getCurrentUses() \
         C = inv:AddItem('Base.CandleLit') CU = C:getCurrentUses() \
         F = getSpecificPlayer(0):getCurrentSquare():AddWorldInventoryItem('Base.CandleLit', 0, 0, 0) \
         FU = F:getCurrentUses() \
         getSpecificPlayer(0):setPrimaryHandItem(T) getGameTime():setTimeOfDay(12.05)",
    )
    .expect("a torch and candles");
    for hour in ["12.05", "12.2", "12.4"] {
        s.run_lua(&format!("getGameTime():setTimeOfDay({hour})"))
            .expect("the clock");
        for _ in 0..40 {
            step(&mut s, &[]);
        }
    }
    s.run_lua(
        "assert(T:isActivated() and T:getCurrentUses() == TU - 2, 'torch ' .. T:getCurrentUses() .. ' of ' .. TU) \
         assert(R:getCurrentUses() == RU, 'the other is off') \
         assert(C:getCurrentUses() < CU, 'candle ' .. C:getCurrentUses()) \
         assert(F:getCurrentUses() < FU, 'candle on the floor ' .. F:getCurrentUses()) \
         getSpecificPlayer(0):setPrimaryHandItem(nil)",
    )
    .expect("used up");
    step(&mut s, &[]);
    s.run_lua("assert(not T:isActivated(), 'off when not held')")
        .expect("it goes off");
    let _ = std::fs::remove_dir_all(&cache);
}

/// ZoneGenerator.genAnimalsPath over the real map: the two cells the real game generated in this save
/// (`metagrid/metacell_31_44.bin`, `_31_45.bin`) got no path there and get none here, and no cell of the map fails.
/// The hand-made map gives none at all with this seed: each point of a path must lie in a forest chunk without
/// vegetation, town or water zones.
#[test]
fn cells_without_animal_zones_ask_for_paths() {
    let Some((mut s, cache, mut step)) = in_the_real_save("paths") else {
        return;
    };
    for _ in 0..3 {
        step(&mut s, &[]);
        s.tick_animals();
    }
    for cell in [(31, 44), (31, 45)] {
        let [ours, theirs] = s.animal_paths_of(cell).expect("paths");
        assert_eq!(ours, theirs, "cell {cell:?}");
    }
    for cell in (0..80).flat_map(|x| (0..64).map(move |y| (x, y))) {
        s.animal_paths_of(cell).expect("paths");
    }
    let _ = std::fs::remove_dir_all(&cache);
}

/// The bed's menu puts the player to sleep, the clock runs on, and at the hour the player gets up and the game asks for a
/// save.
#[test]
fn the_player_sleeps_and_wakes_up() {
    use zomboid_engine::zombie::characters::stats::CharacterStat;
    let Some((mut s, cache, mut step)) = in_the_real_save("sleep") else {
        return;
    };
    let mut live = simulated(&s);
    live.player_moving = false;
    live.running = false;
    live.stats.set(CharacterStat::Fatigue, 0.7);
    live.stats.set(CharacterStat::Panic, 0.0);
    s.sync_player(&live).expect("sync");
    s.run_lua(
        "local p = getSpecificPlayer(0) p:setVariable('ExerciseEnded', true) \
         ISWorldObjectContextMenu.onSleepWalkToComplete(0, nil) \
         assert(p:isAsleep() and IsoPlayer.allPlayersAsleep(), 'asleep') \
         assert(p:getBedType() == 'floor', p:getBedType()) \
         p:setForceWakeUpTime((getGameTime():getTimeOfDay() + 1) % 24)",
    )
    .expect("to sleep on the ground");
    assert!(s.lm.statics.state.save_requested.replace(false));
    let changes = s
        .player_changes(&live)
        .expect("the simulated player sleeps");
    let (asleep, sleep) = changes.sleep.expect("the sleep");
    assert!(asleep && sleep.bed_type == "floor");
    assert!(sleep.delay_to_actually_sleep >= sleep.time_of_sleep);
    let before = s.world_time().expect("clock").hours_survived;
    let mut frames = 0;
    while s.world_time().expect("clock").asleep {
        step(&mut s, &[]);
        frames += 1;
        assert!(frames < 20_000, "never woke up");
    }
    let slept = s.world_time().expect("clock").hours_survived - before;
    assert!((0.0..1.2).contains(&slept), "{slept} hours");
    assert!(
        s.lm.statics.state.save_requested.get(),
        "GameWindow.save(true)"
    );
    s.run_lua("assert(getSpecificPlayer(0):getForceWakeUpTime() == -1)")
        .expect("awake");
    let _ = std::fs::remove_dir_all(&cache);
}

/// A corpse the world scene tells of is in the game's own loot window, asks for its loot once, and what is taken from it
/// goes back to the scene.
fn loot_a_corpse(
    s: &mut MenuSession,
    frames: &mut impl FnMut(
        &mut MenuSession,
        i32,
        bool,
    ) -> Vec<zomboid_engine::zombie::lua::exposed_doors::WorldRequest>,
) {
    use zomboid_engine::zombie::inventory::item_container::ItemContainer;
    use zomboid_engine::zombie::iso::iso_moving_object::IsoMovingObject;
    use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
    // two items made by the game's factory: one it wears, and one the loot tables will give
    s.run_lua("for _, t in ipairs({'Base.Tshirt_WhiteTINT', 'Base.Apple'}) do p:getInventory():AddItem(t) end")
        .expect("items");
    let player = s.world_load.player0.clone().expect("players[0]");
    let (at, mut items) = {
        let c = &player.player.borrow().character;
        let all = &c.inventory.items;
        (
            (c.moving.x, c.moving.y, c.moving.z),
            all[all.len() - 2..].to_vec(),
        )
    };
    for (i, item) in items.iter_mut().enumerate() {
        item.id = 910_000 + i as i32;
    }
    let loot = items.pop().expect("the apple");
    let mut body = IsoDeadBody {
        moving: IsoMovingObject::at(at.0, at.1, at.2),
        female: false,
        was_zombie: true,
        object_id: (-1, 4),
        server: false,
        persistent_outfit_id: 0,
        outfit: Some("Generic01".into()),
        desc: None,
        zombie_rot_stage_at_death: 1,
        human_visual: Default::default(),
        container: Some(ItemContainer {
            r#type: "inventorymale".into(),
            capacity: 12,
            items,
            ..ItemContainer::default()
        }),
        worn_items: vec![("base:tshirt".into(), 0)],
        attached_items: Vec::new(),
        death_time: 1.0,
        reanimate_time: 0.0,
        fall_on_front: true,
        killed_by_fall: false,
        was_skeleton: false,
        angle: 0.5,
        animal_rot_stage_at_death: 0,
        rotten_texture: None,
        skel_inv_icon: None,
        crawling: false,
        fake_dead: false,
        ragdoll_fall: false,
        died_bone_transforms: Vec::new(),
        animal: None,
    };
    let chunk = ((at.0 / 8.0).floor() as i32, (at.1 / 8.0).floor() as i32);
    s.follow_corpses(vec![(chunk, vec![body.clone()])]);
    s.run_lua(
        "local q = p:getCurrentSquare() dead = q:getDeadBody()
         assert(instanceof(dead, 'IsoDeadBody') and q:getStaticMovingObjects():get(0) == dead)
         assert(dead:getStaticMovingObjectIndex() == 0 and dead:getOutfitName() == 'Generic01' and not dead:isAnimal())
         function shown() for _, b in ipairs(getPlayerLoot(0).backpacks) do
           if b.inventory == dead:getContainer() then return b end end end",
    )
    .expect("the corpse on its square");
    let asked = frames(s, 60, false);
    s.run_lua(
        "assert(shown(), 'not in the loot window') getPlayerLoot(0):selectContainer(shown())",
    )
    .expect("in the loot window");
    let asked: Vec<_> = asked.into_iter().chain(frames(s, 60, false)).collect();
    let fills = asked
        .iter()
        .filter(|r| matches!(r, R::FillCorpse { place, .. } if *place == body.place()));
    assert_eq!(fills.count(), 1, "{asked:?}");
    assert!(
        !asked.iter().any(|r| matches!(r, R::Corpse { .. })),
        "{asked:?}"
    );

    // the scene answers with the loot; the object Lua holds stays the same
    let c = body.container.as_mut().expect("its container");
    c.items.push(loot);
    c.explored = true;
    s.follow_corpses(vec![(chunk, vec![body.clone()])]);
    frames(s, 20, false);
    s.run_lua(
        "assert(p:getCurrentSquare():getDeadBody() == dead and dead:getContainer():getItems():size() == 2)
         before, shirt = count(), dead:getContainer():getItems():get(0)
         ISTimedActionQueue.add(ISInventoryTransferAction:new(p, shirt, dead:getContainer(), p:getInventory()))",
    )
    .expect("the loot");
    let sent = frames(s, 300, false);
    s.run_lua(
        "assert(count() == before + 1 and dead:getContainer():getItems():size() == 1, 'not taken')",
    )
    .expect("the shirt is taken");
    let last = sent.iter().rev().find_map(|r| match r {
        R::Corpse { body, .. } => Some(body),
        _ => None,
    });
    let last = last.expect("the scene is told");
    let left = last.container.as_ref().expect("its container");
    assert_eq!(
        left.items.iter().map(|i| i.id).collect::<Vec<_>>(),
        [910_001]
    );
    assert!(last.worn_items.is_empty(), "the shirt is worn no more");

    // gone from the scene (its chunk left): gone from the square and the window
    s.follow_corpses(vec![(chunk, Vec::new())]);
    s.run_lua("assert(p:getCurrentSquare():getDeadBody() == nil and dead:getStaticMovingObjectIndex() == -1)")
        .expect("gone");
    frames(s, 20, false);
}

/// A crate placed with the mouse on the square beside the player, through the game's own cursor, action and recipe: the
/// materials are used up, the square has it with its container, and the world scene is told of the finished object.
fn build_a_crate(
    s: &mut MenuSession,
    frames: &mut impl FnMut(
        &mut MenuSession,
        i32,
        bool,
    ) -> Vec<zomboid_engine::zombie::lua::exposed_doors::WorldRequest>,
) {
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
    // two free squares side by side: the player goes to the first
    let at = s.run_lua(
        "for d = 0, 30 do for dx = -d, d do for dy = -d, d do
           local a = getCell():getGridSquare(p:getX() + dx, p:getY() + dy, p:getZ())
           local b = getCell():getGridSquare(p:getX() + dx + 1, p:getY() + dy, p:getZ())
           if a and b and a:isFree(true) and b:isFree(true) and a:canReachTo(b) then place = b
             error('GO ' .. a:getX() .. ' ' .. a:getY() .. ' GO') end end end end",
    );
    let at = at.expect_err("the square");
    let at: Vec<f32> = (at.split("GO").nth(1).expect("two free squares"))
        .split_whitespace()
        .map(|v| v.parse().expect("a number"))
        .collect();
    let mut live = simulated(s);
    live.position = (at[0] + 0.5, at[1] + 0.5, live.position.2);
    (live.player_moving, live.running) = (false, false);
    s.sync_player(&live).expect("sync");
    // the world scene's camera, over that player
    let mut camera = zomboid_engine::zombie::iso::player_camera::PlayerCamera::default();
    camera.zoom = 1.0;
    camera.center(live.position, (1280, 720), 1.0);
    s.follow_view(Default::default(), camera);
    s.run_lua(
        "getPlayerInventory(0):setVisible(false) getPlayerLoot(0):setVisible(false)
         p:getInventory():AddItem('Base.Hammer') p:getInventory():AddItem('Base.Saw')
         for i = 1, 6 do p:getInventory():AddItem('Base.Plank') p:getInventory():AddItem('Base.Nails') end
         for i = 1, 6 do p:LevelPerk(Perks.Woodwork) end
         local info = SpriteConfigManager.GetObjectInfo('Wood_Crate_Lvl1')
         drag = ISBuildIsoEntity:new(p, info, 1, ISInventoryPaneContextMenu.getContainers(p))
         objects = place:getObjects():size()
         planks = p:getInventory():getItemCountRecurse('Base.Plank')
         getCell():setDrag(drag, 0)
         MX = isoToScreenX(0, place:getX() + 0.5, place:getY() + 0.5, place:getZ())
         MY = isoToScreenY(0, place:getX() + 0.5, place:getY() + 0.5, place:getZ())",
    )
    .expect("the cursor");
    frames(s, 9, false);
    s.run_lua(
        "local at, q = UIManager.getPickedTile(), drag.square
         assert(q == place, 'the cursor is elsewhere ' .. tostring(MX) .. ' ' .. tostring(MY) .. ' tile ' .. tostring(at and at:getX()) .. ' ' .. tostring(at and at:getY())
           .. ' square ' .. tostring(q and q:getX()) .. ' ' .. tostring(q and q:getY()) .. ' for ' .. place:getX() .. ' ' .. place:getY())
         local l, r = drag.buildPanelLogic, drag.craftRecipe
         assert(drag.canBeBuild, 'it cannot be built here: material ' .. tostring(drag:haveMaterial(place)) .. ' recipe ' .. tostring(l:canPerformCurrentRecipe())
           .. ' skill ' .. tostring(p:getPerkLevel(Perks.Woodwork)) .. ' floor ' .. tostring(place:hasFloor()) .. ' planks ' .. tostring(planks)
           .. ' free ' .. tostring(place:isFree(true)) .. ' tile ' .. tostring(drag:isValidPerSquare(place, drag:getFace():getTileInfo(0, 0, 0), true, false, false)))",
    )
    .expect("the cursor on the square");
    let mut sent = frames(s, 6, true);
    sent.extend(frames(s, 6, false));
    s.run_lua("assert(ISTimedActionQueue.getTimedActionQueue(p).queue[1], 'nothing to do')")
        .expect("the action");
    sent.extend(frames(s, 1500, false));
    s.run_lua(
        "assert(place:getObjects():size() == objects + 1, 'not built')
         local o = place:getObjects():get(objects)
         assert(instanceof(o, 'IsoThumpable') and place:getSpecialObjects():get(place:getSpecialObjects():size() - 1) == o)
         assert(o:getContainer() and o:getHealth() == o:getMaxHealth() and o:getHealth() > 0, 'its state')
         assert(p:getInventory():getItemCountRecurse('Base.Plank') < planks, 'the planks')
         p:getInventory():AddItem('Base.Apple') local a = p:getInventory():getItems():get(p:getInventory():getItems():size() - 1)
         o:getContainer():AddItem(a) assert(o:getContainer():getItems():size() == 1, 'an item in it')",
    )
    .expect("the crate");
    let built: Vec<_> = (sent.iter())
        .filter(|r| matches!(r, R::AddObject { .. } | R::SetObject { .. }))
        .collect();
    let Some(R::AddObject { object, .. }) = built.first() else {
        panic!("the scene is told first of a new object: {sent:?}");
    };
    let text = format!("{object:?}");
    for part in [
        "IsoThumpable",
        "carpentry",
        "components: [(3",
        "special: true",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    // and taken apart again: the menu's Disassemble
    s.run_lua(
        "getCell():setDrag(nil, 0)
         crate = place:getObjects():get(objects)
         assert(crate:hasBuildMaterials() == false or crate:getBuildMaterials())
         assert(p:getSquare():isAdjacentTo(place) and place:isAdjacentTo(place))
         local c = crate:getContainer() c:Remove(c:getItems():get(0))
         local props = ISMoveableSpriteProps.fromObject(crate)
         assert(props:canScrapObject(p).canScrap, 'the crate comes apart')
         ISDisassembleMenu.disassemble(p, { moveProps = props, square = place, object = crate })
         assert(ISTimedActionQueue.getTimedActionQueue(p).queue[1], 'nothing to do')",
    )
    .expect("the disassembly");
    let sent = frames(s, 2500, false);
    s.run_lua(
        "assert(place:getObjects():size() >= objects, 'too much is gone')
         for i = 0, place:getObjects():size() - 1 do assert(place:getObjects():get(i) ~= crate, 'the crate stands') end",
    )
    .expect("the crate is gone");
    assert!(sent.iter().any(|r| matches!(r, R::RemoveObject { .. })));
    s.run_lua("p:setPrimaryHandItem(nil) p:setSecondaryHandItem(nil) getPlayerInventory(0):setVisible(true) getPlayerLoot(0):setVisible(true)")
        .expect("the windows again");
}

/// The state the world scene would hand over for the session's own player.
fn simulated(s: &MenuSession) -> zomboid_engine::zombie::lua::session_player::SimulatedPlayerState {
    use zomboid_engine::zombie::lua::session_player::SimulatedPlayerState;
    let p = s.world_load.player0.clone().expect("players[0]");
    let ip = p.player.borrow();
    let c = &ip.character;
    SimulatedPlayerState {
        action_calories_modifier: None,
        effects: Default::default(),
        sleep: Default::default(),
        worn: Default::default(),
        tissues_used: 0,
        xp_news: Vec::new(),
        combat_news: Vec::new(),
        hands: [None, None],
        stats: c.stats.clone(),
        body_damage: c.body_damage.clone(),
        health: 1.0,
        nutrition: ip.nutrition,
        traits: c.traits.clone(),
        xp: c.xp.clone(),
        moodles: Default::default(),
        position: (c.moving.x, c.moving.y, c.moving.z),
        dir: c.moving.dir,
        forward: (0.0, 1.0),
        asleep: c.asleep,
        max_weight: 12,
        aiming_delay: 0.0,
        attack: (false, false),
        sneaking: c.sneaking,
        player_moving: true,
        just_moved: false,
        has_path: false,
        running: true,
        sprinting: false,
        aiming: false,
        aim_key: false,
        pressed_movement: false,
        walk: None,
        fallen: false,
        car_blows: 0,
        silent_death: false,
    }
}

#[test]
fn the_session_player_follows_the_simulated_player() {
    use zomboid_engine::zombie::characters::stats::CharacterStat;
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    let Some(real) = real_save(&root).filter(|_| root.join("media/lua").is_dir()) else {
        eprintln!("skipped: no game install or no save of the real game in profile/Saves/Sandbox");
        return;
    };
    let cache = std::env::temp_dir().join(format!("pz-sync-save-{}", std::process::id()));
    copy_real_save(&real, &cache);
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
    // the simulated player: the saved one, one tile east, hurt and tired
    let mut live = simulated(&s);
    live.position.0 += 1.0;
    live.body_damage.overall_body_health = 42.0;
    live.stats.set(CharacterStat::Endurance, 0.25);
    let (x, y, z) = live.position;
    s.sync_player(&live).expect("sync");
    s.run_lua(&format!(
        "local p = getSpecificPlayer(0) assert(p:getX() == {:?} and p:getY() == {:?}, p:getX()) \
         assert(p:getBodyDamage():getOverallBodyHealth() == 42 and p:getMaxWeight() == 12) \
         assert(p:getStats():get(CharacterStat.ENDURANCE) == 0.25) \
         assert(p:isPlayerMoving() and p:isRunning() and not p:isSprinting()) \
         local sq = p:getCurrentSquare() assert(sq and sq:getX() == {} and sq:getY() == {} and sq:getZ() == {}, \
         tostring(sq))",
        f64::from(x),
        f64::from(y),
        x.floor() as i32,
        y.floor() as i32,
        z.floor() as i32
    ))
    .expect("the session's IsoPlayer as the Lua reads it");
    // IsoCell.setDrag / getDrag: the previous table's deactivate, the new table's player
    s.run_lua(
        "local off = 0 local a = {deactivate = function() off = off + 1 end} local b = {} \
         local c = getCell() assert(c:getDrag(0) == nil) \
         c:setDrag(a, 0) assert(c:getDrag(0) == a and a.player == 0 and off == 0) \
         c:setDrag(b, 0) assert(c:getDrag(0) == b and off == 1) \
         c:setDrag(nil, 0) assert(c:getDrag(0) == nil and c:getDrag(7) == nil)",
    )
    .expect("the dragged item");
    let _ = std::fs::remove_dir_all(&cache);
}

/// A menu session on MainScreen after 60 frames, with the given empty user folder.
fn main_menu(root: &Path, cache: &Path) -> MenuSession {
    std::fs::create_dir_all(cache).expect("cache dir");
    let mut s = MenuSession::boot(root, &cache.to_string_lossy(), 0, false).expect("boot");
    s.enable_avatar_previews();
    s.states.states = vec![MenuState::MainScreen];
    s.states.loop_to_state = 0;
    for f in 0..60 {
        s.mouse(0, 0, [false; 8], f * 100);
        s.frame(true).expect("menu");
    }
    s
}

/// The customization screen's Random button (CharacterCreationMain:onRandomCharacter) runs to its end and gives
/// other characters.
#[test]
fn the_random_button_makes_other_characters() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    if !root.join("media/lua").is_dir() {
        eprintln!("skipped: no game install");
        return;
    }
    let cache = std::env::temp_dir().join(format!("pz-random-{}", std::process::id()));
    let mut s = main_menu(&root, &cache);
    for lua in [
        "local solo = MainScreen.instance.soloScreen; solo:setVisible(true); solo:onItemClick(solo.panels[1],0,0); solo:clickPlay()",
        "local m=MapSpawnSelect.instance; m.listbox.selected=1; m:onOptionMouseDown(m.nextButton,0,0)",
        "local p=MainScreen.instance.charCreationProfession; p:onOptionMouseDown(p.playButton,0,0)",
    ] {
        s.run_lua(lua).expect(lua);
        s.frame(true).expect("screen");
    }
    let mut looks = std::collections::BTreeSet::new();
    for _ in 0..8 {
        s.run_lua(
            "local c=MainScreen.instance.charCreationMain; c:onOptionMouseDown(c.randomButton,0,0)",
        )
        .expect("random");
        s.frame(true).expect("frame");
        let a = s.menu_avatars().pop().expect("preview");
        looks.insert(format!("{:?} {:?} {:?}", a.female, a.hair, a.skin_texture));
    }
    assert!(looks.len() > 4, "{looks:?}");
    let _ = std::fs::remove_dir_all(&cache);
}

/// The options screen shows the language in use and APPLY changes it, in the translator and in options.ini.
#[test]
fn the_options_screen_changes_the_language() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    if !root.join("media/lua").is_dir() {
        eprintln!("skipped: no game install");
        return;
    }
    let cache = std::env::temp_dir().join(format!("pz-language-{}", std::process::id()));
    let mut s = main_menu(&root, &cache);
    for lua in [
        "MainScreen.instance.mainOptions:toUI()",
        "for _,o in ipairs(MainOptions.instance.gameOptions.options) do if o.name=='language' then TestLanguage=o.control end end",
        "assert(TestLanguage.options[TestLanguage.selected] == 'English')",
        "local l=Translator.getAvailableLanguage(); for i=0,l:size()-1 do if l:get(i):name()=='PTBR' then TestLanguage:select(l:get(i):text()) end end",
        "MainOptions.instance:apply(false)",
        "assert(Translator.getLanguage():name() == 'PTBR')",
        // the original's version text has no note about an integrity report once there is one
        "assert(not string.find(getCore():getVersion(), 'integrity'))",
    ] {
        s.run_lua(lua).expect(lua);
    }
    let ini = std::fs::read_to_string(cache.join("options.ini")).expect("options.ini");
    assert!(ini.lines().any(|l| l == "language=PTBR"), "{ini}");
    let _ = std::fs::remove_dir_all(&cache);
}

/// In a game the inventory window, the loot window and the hotbar draw without an error, and the pause menu dims the
/// world: MainScreen's black rectangle of half opacity over the whole screen.
/// Every tab of the character window (ISCharacterInfoWindow) lays itself out, updates and draws with no Lua error.
#[test]
fn the_character_window_draws_every_tab() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let Some(real) = real_save(&root).filter(|_| root.join("media/lua").is_dir()) else {
        eprintln!("skipped: no game install or no save of the real game in profile/Saves/Sandbox");
        return;
    };
    let cache = std::env::temp_dir().join(format!("pz-tabs-{}", std::process::id()));
    copy_real_save(&real, &cache);
    let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
    {
        let mut game = s.lm.statics.state.game.borrow_mut();
        game.game_mode = "Sandbox".into();
        game.game_save_world = "R".into();
    }
    s.start_loading();
    for _ in 0..2104 {
        s.frame(false).expect("loading");
    }
    s.mouse(
        0,
        0,
        [true, false, false, false, false, false, false, false],
        100,
    );
    s.frame(false).expect("click to start");
    let mut t = 200;
    s.run_lua("Win = getPlayerInfoPanel(0) Win:setVisible(true) Win:addToUIManager()")
        .expect("the window");
    let mut failed = String::new();
    for tab in ["info", "skills", "health", "protection", "clothingIns"] {
        s.run_lua(&format!("Win.panel:activateView(xpSystemText.{tab})"))
            .expect(tab);
        for i in 0..6 {
            t += 33;
            s.make_speed_controls();
            s.mouse(1, 1, [false; 8], t);
            s.frame(i % 3 == 0).expect("in game");
        }
        for call in ["prerender", "render", "update"] {
            let lua =
                format!("local v = Win.panel:getActiveView() if v.{call} then v:{call}() end");
            if let Err(e) = s.run_lua(&lua) {
                let _ = writeln!(failed, "{tab} {call}: {e}");
            }
        }
    }
    assert!(failed.is_empty(), "{failed}");
    // closing the crafting window calls its own prerender, whose stencil level no render takes back: the next frame
    // starts again at 0, or every other window stays cut off
    s.run_lua(
        "ISEntityUI.OpenHandcraftWindow(getPlayer(), nil)
         ISEntityUI.GetWindowInstance(0, 'HandcraftWindow'):close()",
    )
    .expect("the crafting window");
    let level = |s: &MenuSession| ui_manager(&s.lm.statics).borrow().stencil_level;
    assert_eq!(level(&s), 1);
    t += 33;
    s.mouse(1, 1, [false; 8], t);
    s.frame(true).expect("in game");
    assert_eq!(level(&s), 0);
    // the Info tab's figure has the player's own looks (its saved hair model names the style's mesh)
    s.enable_avatar_previews();
    s.run_lua("Win.panel:activateView(xpSystemText.info)")
        .expect("info");
    t += 33;
    s.mouse(1, 1, [false; 8], t);
    s.frame(true).expect("in game");
    let female = s
        .world_load
        .player0
        .as_ref()
        .and_then(|p| Some(p.player.borrow().character.descriptor.as_ref()?.female))
        .expect("the player's descriptor");
    let avatar = s.menu_avatars().pop().expect("the Info tab's figure");
    assert_eq!(avatar.female, female);
    assert_eq!(avatar.rect[2..], [128, 256]);
    assert!(!avatar.isometric && avatar.skin_texture.contains("Body"));
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn inventory_windows_draw_and_the_pause_menu_dims_the_world() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let Some(real) = real_save(&root).filter(|_| root.join("media/lua").is_dir()) else {
        eprintln!("skipped: no game install or no save of the real game in profile/Saves/Sandbox");
        return;
    };
    let cache = std::env::temp_dir().join(format!("pz-windows-{}", std::process::id()));
    copy_real_save(&real, &cache);
    let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
    {
        let mut game = s.lm.statics.state.game.borrow_mut();
        game.game_mode = "Sandbox".into();
        game.game_save_world = "R".into();
    }
    s.start_loading();
    for _ in 0..2104 {
        s.frame(false).expect("loading");
    }
    let left = [true, false, false, false, false, false, false, false];
    s.mouse(0, 0, left, 100);
    s.frame(false).expect("click to start");
    let mut t = 200;
    let mut press = |s: &mut MenuSession, keys: &[usize]| {
        for held in [keys, &[]] {
            for i in 0..6 {
                t += 33;
                s.make_speed_controls();
                s.mouse(1, 1, [false; 8], t);
                s.keyboard(held);
                s.frame(i % 3 == 0).expect("in game");
            }
        }
    };
    press(&mut s, &[]);
    for lua in [
        "assert(getPlayer():getInventory():getItems():size() > 0)",
        "getPlayerInventory(0).isCollapsed=false; getPlayerInventory(0):prerender()",
        "getPlayerInventory(0).inventoryPane:prerender()",
        "getPlayerLoot(0).isCollapsed=false; getPlayerLoot(0):prerender()",
        "getPlayerLoot(0).inventoryPane:prerender()",
        "getPlayerHotbar(0):prerender(); getPlayerHotbar(0):render()",
    ] {
        s.run_lua(lua).expect(lua);
    }
    // the wheel goes to the element under the mouse that takes it, else to the camera's zoom
    s.run_lua(
        "wheel = {}
         wheelBox = ISUIElement:new(0, 0, 50, 50)
         wheelBox:initialise() wheelBox:addToUIManager() wheelBox:bringToTop()
         function wheelBox:onMouseWheel(del) table.insert(wheel, del) return true end",
    )
    .expect("wheel element");
    s.take_world_requests();
    s.mouse_wheel(-2.0);
    press(&mut s, &[]);
    s.run_lua("assert(#wheel == 1 and wheel[1] == 1) wheelBox:removeFromUIManager()")
        .expect("one wheel call");
    assert_eq!(s.take_world_requests(), []);
    s.mouse_wheel(1.0);
    press(&mut s, &[]);
    let zoom = s.take_world_requests();
    assert!(
        matches!(zoom[..], [WorldRequest::Zoom(-1)]),
        "the wheel over no element zooms: {zoom:?}"
    );
    s.run_lua(
        "assert(getWorld():getGameMode():toString() == 'Sandbox')
         assert(getWorld():getGameMode() == GameMode.SANDBOX and getCore():getGameMode() ~= GameMode.MULTIPLAYER)
         assert(getPlayer():getInventory():getContainerPosition() == nil)
         assert(not getPlayer():isRecipeActuallyKnown('Herbalist'))
         getPlayer():nullifyAiming()",
    )
    .expect("game mode, container position, aiming");
    assert_eq!(s.take_world_requests(), [WorldRequest::NullifyAiming]);
    // every item of the inventory lands on the ground and comes back, or is refused and stays; none is lost
    s.run_lua(
        "local p = getPlayer() local inv, q = p:getInventory(), p:getCurrentSquare()
         local floor = ItemContainer.new('floor', nil, nil)
         local all = {} for i = 1, inv:getItems():size() do all[i] = inv:getItems():get(i - 1) end
         local before, down = q:getWorldObjects():size(), 0
         for _, item in ipairs(all) do
           local worn = p:isEquippedClothing(item) and item:getBodyLocation()
           local _, why = pcall(ISTransferAction.transferItem, ISTransferAction, p, item, inv, floor, q)
           local w = item:getWorldItem()
           if w then
             down = down + 1
             assert(w:getItem() == item and w:getSquare() == q and not inv:contains(item))
             assert(q:getWorldObjects():size() == before + 1)
             ISTransferAction:transferItem(p, item, floor, inv, q)
             assert(item:getWorldItem() == nil)
             if worn then p:setWornItem(worn, item) end
           end
           assert(inv:contains(item), 'lost ' .. item:getFullType() .. ': ' .. tostring(why))
           assert(q:getWorldObjects():size() == before)
         end
         print('dropped ' .. down .. ' of ' .. #all) assert(down > 0)",
    )
    .expect("the ground");
    let ground = s.take_world_requests();
    // the icon ItemCodeOnCreate draws for a paper is the item's own, on the ground and back too
    s.run_lua(
        "local p = getPlayer() local inv, q = p:getInventory(), p:getCurrentSquare()
         local floor, seen = ItemContainer.new('floor', nil, nil), {}
         for _ = 1, 12 do
           local item = inv:AddItem('Base.Paperwork') local icon = item:getTexture():getName()
           ISTransferAction:transferItem(p, item, inv, floor, q)
           assert(item:getWorldItem(), 'not on the ground')
           ISTransferAction:transferItem(p, item, floor, inv, q)
           assert(item:getTexture():getName() == icon, icon)
           if not seen[icon] then seen[icon] = true table.insert(seen, icon) end
           inv:Remove(item)
         end
         assert(#seen > 1)",
    )
    .expect("the icon of a paper");
    s.take_world_requests();
    // the blade of a broken machete is saved on the ground with the condition the script gives it after the fall
    s.run_lua(
        "local machete = getPlayer():getInventory():AddItem('Base.Machete')
         machete:setCondition(0) assert(machete:getContainer() == nil)",
    )
    .expect("a machete broken");
    let broken = s.take_world_requests();
    let [WorldRequest::AddFloorItem { save, .. }] = &broken[..] else {
        panic!("{broken:?}");
    };
    let ClassSave::WorldInventory(w) = &save.class else {
        panic!("{save:?}");
    };
    let blade = w.item.as_ref().expect("the blade");
    assert_eq!(blade.full_type, "Base.MacheteBlade_NoTang");
    assert_eq!((blade.condition, blade.condition_max), (0, 13));
    // the search mode's manager was made for the player, which looks its traits up by name
    s.run_lua(
        "assert(CharacterTrait.get(ResourceLocation.of('base:slowreader')) == CharacterTrait.SLOW_READER)
         local search = ISSearchManager.getManager(getPlayer()) search:update() assert(search.radius > 0)
         assert(#getFileSeparator() == 1)",
    )
    .expect("the search manager");
    // what ISInventoryPane does with a berry nobody has identified yet
    s.run_lua(
        "local item = getPlayer():getInventory():getItems():get(0) local name = item:getDisplayName()
         item:setName('Unknown') assert(item:getDisplayName() == 'Unknown') item:setName(name)",
    )
    .expect("an item renamed");
    for pair in ground.chunks(2) {
        let [WorldRequest::AddFloorItem { save, .. }, WorldRequest::RemoveFloorItem { id, .. }] =
            pair
        else {
            panic!("{pair:?}");
        };
        let ClassSave::WorldInventory(w) = &save.class else {
            panic!("{save:?}");
        };
        assert_eq!(w.item.as_ref().map(|i| i.id), Some(*id));
        assert_eq!(w.raw_item[..4], (w.raw_item.len() as i32 - 4).to_be_bytes());
    }
    for l in
        s.lm.thread
            .out
            .lines()
            .filter(|l| l.starts_with("refused") || l.starts_with("dropped"))
    {
        eprintln!("{l}");
    }
    // beside a filled container the loot window opens on it; away from every container only the floor is left. The
    // chunk files are read again on the way (follow_saved_world)
    s.run_lua(
        "local p = getPlayer() local full, bare
         for dx = -12, 12 do for dy = -12, 12 do
           local x, y = p:getX() + dx, p:getY() + dy
           local n, items = 0, 0
           for ax = -1, 1 do for ay = -1, 1 do
             local sq = getCell():getGridSquare(x + ax, y + ay, 0)
             for i = 1, sq and sq:getObjects():size() or 0 do
               local o = sq:getObjects():get(i - 1)
               for c = 1, o:getContainerCount() do
                 n = n + 1
                 if ax == 0 and ay == 0 then items = items + o:getContainerByIndex(c - 1):getItems():size() end
               end
             end
           end end
           if items > 0 then full = full or {x, y} end
           if n == 0 and getCell():getGridSquare(x, y, 0) then bare = bare or {x, y} end
         end end
         print('@' .. full[1] .. ' ' .. full[2] .. ' ' .. bare[1] .. ' ' .. bare[2])",
    )
    .expect("a filled container near the saved player");
    let at: Vec<f32> = {
        let line =
            s.lm.thread
                .out
                .lines()
                .rev()
                .find_map(|l| l.strip_prefix('@'));
        let numbers = line.expect("printed").split(' ');
        numbers.map(|n| n.parse().expect("a number")).collect()
    };
    // a timed action runs to its end in the game's own loop: a worn piece of clothing comes off, and walking stops one.
    // (Which effects each action has: the oracle `luaitems`.)
    let mut live = simulated(&s);
    (live.player_moving, live.running) = (false, false);
    // the simulated player's body wears what the session's does (Thermoregulator.updateClothing)
    s.sync_player(&live).expect("sync");
    let worn = s
        .player_changes(&live)
        .and_then(|c| c.worn)
        .expect("the saved clothes");
    println!("worn: {worn:?}");
    assert!(worn.clothes.iter().any(|w| w.insulation > 0.0));
    // the rain the simulated body stood in wets the session's garment
    live.worn = worn;
    live.worn.clothes[0].wetness = 42.0;
    s.sync_player(&live).expect("sync");
    s.run_lua("assert(getPlayer():getWornItems():getItemByIndex(0):getWetness() == 42)")
        .expect("the wet garment");
    s.run_lua(
        "setGameSpeed(1) local p = getPlayer() Worn = p:getWornItems():getItemByIndex(0) assert(Worn) \
         ISTimedActionQueue.add(ISUnequipAction:new(p, Worn, 20)) assert(not p:getCharacterActions():isEmpty())",
    )
    .expect("the queued action");
    for _ in 0..8 {
        press(&mut s, &[]);
    }
    s.run_lua(
        "local p = getPlayer() assert(not p:isEquippedClothing(Worn)) assert(p:getCharacterActions():isEmpty())",
    )
    .expect("the action ended");
    // taking clothes off changes the layers, if the piece had any, and nothing else
    if let Some(changes) = s.player_changes(&live) {
        live.worn = changes.worn.expect("only the clothes");
    }
    s.sync_player(&live).expect("sync");
    assert_eq!(s.player_changes(&live), None);
    s.run_lua(
        "local p = getPlayer() ISTimedActionQueue.add(ISWearClothing:new(p, Worn)) \
         ISTimedActionQueue.getTimedActionQueue(p).queue[1].action:setTime(100000)",
    )
    .expect("the next action");
    // Nutrition.updateCalories reads `getCharacterActions().getFirst().caloriesModifier`; nothing else has changed
    let changes = s.player_changes(&live).expect("an action runs");
    assert_eq!(changes.action_calories_modifier, Some(1.0));
    assert_eq!(changes.nutrition, [0.0; 4]);
    assert!(changes.stats.iter().chain(&changes.body).all(|v| *v == 0.0));
    press(&mut s, &[]);
    s.run_lua("assert(not getPlayer():getCharacterActions():isEmpty())")
        .expect("still wearing it");
    live.player_moving = true;
    s.sync_player(&live).expect("sync");
    press(&mut s, &[]);
    let walked = "local p = getPlayer() local a = ISWearClothing.isStopOnWalk(Worn) \
        assert(p:getCharacterActions():isEmpty() == a)";
    s.run_lua(walked).expect(walked);
    // the window reads the options the options screen writes
    for on in [true, false] {
        s.run_lua(&format!(
            "getCore():setOptionZoom({on}) getCore():setOptionClock24Hour({on})"
        ))
        .expect("options");
        assert_eq!(s.core_option_bool("optionZoom"), on);
        assert_eq!(s.core_option_bool("optionClock24Hour"), on);
    }
    for (set, field) in [
        ("setToggleToAim", "toggleToAim"),
        ("setToggleToRun", "toggleToRun"),
        ("setToggleToSprint", "toggleToSprint"),
        ("setOptiondblTapJogToSprint", "optionDblTapJogToSprint"),
        (
            "setOptionPanCameraWhileAiming",
            "optionPanCameraWhileAiming",
        ),
    ] {
        s.run_lua(&format!("getCore():{set}(true)")).expect(set);
        assert!(s.core_option_bool(field), "{set}");
    }
    s.run_lua("getCore():addKeyBinding('Forward', 22, 0, false, false, false)")
        .expect("binding");
    assert_eq!(s.key_maps().which_key_down("Forward", |k| k == 22), 22);
    s.run_lua("getCore():setOptionZoomLevels2x('50;150')")
        .expect("levels");
    assert_eq!(s.core_option_text("optionZoomLevels2x"), "50;150");
    // what the session changes in the player goes back to the simulated one
    s.run_lua("getPlayer():getStats():set(CharacterStat.HUNGER, 0.5)")
        .expect("hunger");
    assert!(s.player_changes(&live).is_some());
    // so does a treatment: the bandage and the experience on top of what the simulated player gained meanwhile
    s.sync_player(&live).expect("sync");
    s.run_lua(
        "local p = getPlayer() p:getBodyDamage():getBodyPart(BodyPartType.Hand_L):setBandaged(true, 4, false, 'Base.Bandage') \
         addXpNoMultiplier(p, Perks.Doctor, 5)",
    )
    .expect("a treatment");
    let changes = s.player_changes(&live).expect("the treatment");
    let (i, before, now) = &changes.parts[0];
    assert_eq!((changes.parts.len(), *i, now.bandaged), (1, 0, true));
    let mut part = live.body_damage.body_parts[0].clone();
    part.health = 90.0;
    part.take_changes(before, now);
    assert_eq!((part.bandage_life, part.health), (4.0, 90.0));
    let (before, now) = changes.xp.as_ref().expect("the experience");
    let mut xp = live.xp.clone();
    *xp.xp_map.entry("Doctor".into()).or_insert(0.0) += 2.0;
    xp.take_changes(before, now);
    let doctor = |x: &zomboid_engine::zombie::characters::iso_game_character::Xp| {
        x.xp_map.get("Doctor").copied().unwrap_or(0.0)
    };
    assert_eq!(doctor(&xp), doctor(&live.xp) + 7.0);
    s.sync_player(&live).expect("sync");
    for (x, y, lua) in [
        (
            at[0],
            at[1],
            "local l = getPlayerLoot(0) l:refreshBackpacks() assert(#l.backpacks > 1) \
             assert(l.inventoryPane.inventory:getType() ~= 'floor') local n = 0 \
             for _, b in ipairs(l.backpacks) do n = n + b.inventory:getItems():size() end assert(n > 0)",
        ),
        (
            at[2],
            at[3],
            "local l = getPlayerLoot(0) l:refreshBackpacks() assert(#l.backpacks == 1) \
             assert(l.inventoryPane.inventory:getType() == 'floor')",
        ),
    ] {
        live.position = (x, y, 0.0);
        s.sync_player(&live).expect("sync");
        for _ in 0..80 {
            s.follow_saved_world().expect("the chunk files");
        }
        s.run_lua(lua).expect(lua);
    }
    press(&mut s, &[1]);
    press(&mut s, &[1]);
    assert_eq!(s.ui_flags(), (false, true), "the pause menu");
    let sprites = s.sprites();
    let (w, h) = (1280.0, 720.0);
    assert!(
        sprites.sprite[..sprites.num_sprites].iter().any(|d| {
            d.r#type == zomboid_engine::zombie::core::textures::texture_draw::Type::GlDraw
                && d.tex.is_none()
                && d.x1 - d.x0 == w
                && d.y2 - d.y0 == h
                && d.col0 as u32 == 0x7f00_0000
        }),
        "the dimming rectangle"
    );
    drop(sprites);
    let _ = std::fs::remove_dir_all(&cache);
}

/// The mouse on the world and between the item windows, as a player uses it in a save of the real game: a click opens
/// and closes a door, an item dragged from the inventory goes into a container, back, on the ground and back. Then an
/// exercise from its window, with the animation's loops counted.
#[test]
fn the_mouse_opens_doors_and_drags_items() {
    use zomboid_engine::zombie::characters::exercise::ExerciseNews;
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;
    let root = std::env::var_os("PZ_ROOT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        std::path::PathBuf::from,
    );
    let Some(real) = real_save(&root).filter(|_| root.join("media/lua").is_dir()) else {
        eprintln!("skipped: no game install or no save of the real game in profile/Saves/Sandbox");
        return;
    };
    let cache = std::env::temp_dir().join(format!("pz-mouse-save-{}", std::process::id()));
    copy_real_save(&real, &cache);
    let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
    {
        let mut game = s.lm.statics.state.game.borrow_mut();
        game.game_mode = "Sandbox".into();
        game.game_save_world = "R".into();
    }
    s.start_loading();
    for _ in 0..2104 {
        s.frame(false).expect("loading");
    }
    s.mouse(
        0,
        0,
        [true, false, false, false, false, false, false, false],
        100,
    );
    s.frame(false).expect("click");
    let mut now = 200;
    let mut state = String::from("idle");
    let mut requests = Vec::new();
    // the animation variables of the timed actions, as the simulated player is told them
    let told = std::cell::RefCell::new(std::collections::BTreeMap::new());
    let hands = std::cell::RefCell::new(None);
    // `n` frames with the mouse at MX, MY of the script
    let mut frames = |s: &mut MenuSession, n: i32, down: bool| {
        let at =
            s.run_lua("error('MM ' .. math.floor(MX or 1) .. ' ' .. math.floor(MY or 1) .. ' MM')");
        let at = at.expect_err("the mouse");
        let at: Vec<i32> = (at.split("MM").nth(1).expect("the mouse"))
            .split_whitespace()
            .map(|v| v.parse().expect("a number"))
            .collect();
        for i in 0..n {
            now += 33;
            s.make_speed_controls();
            let asked = s.take_exercise().unwrap_or_default();
            told.borrow_mut().extend(asked.others);
            if let Some(h) = asked.hands {
                *hands.borrow_mut() = h;
            }
            if asked.start {
                state = "fitness".into();
            }
            if (asked.set.iter()).any(|(n, v)| *n == "FitnessFinished" && v.is_some()) {
                state = "idle".into();
            }
            let looped = state == "fitness" && i % 10 == 0;
            let news = ExerciseNews {
                state: state.clone(),
                events: (looped.then(|| ("ActiveAnimLooped".into(), String::new())))
                    .into_iter()
                    .collect(),
                set: Vec::new(),
                force_stop: false,
                ..Default::default()
            };
            s.follow_exercise(news).expect("the exercise");
            let buttons = [down, false, false, false, false, false, false, false];
            s.mouse(at[0], at[1], buttons, now);
            s.frame(i % 3 == 0).expect("frame");
            requests.extend(s.take_world_requests());
        }
        std::mem::take(&mut requests)
    };
    s.run_lua(
        "UIManager.getSpeedControls():SetCurrentGameSpeed(1)
         p = getPlayer()
         function find(r, f) for d = 0, r do for dx = -d, d do for dy = -d, d do
           local sq = getCell():getGridSquare(p:getX() + dx, p:getY() + dy, p:getZ())
           for i = 0, sq and sq:getObjects():size() - 1 or -1 do local o = sq:getObjects():get(i) if f(o) then return o end end
         end end end end
         function click(o) ISObjectClickHandler.lastClickTime = nil ISObjectClickHandler.onObjectLeftMouseButtonDown(o, 5, 5)
           ISObjectClickHandler.onObjectLeftMouseButtonUp(o, 5, 5) end
         door = find(30, function(o) return instanceof(o, 'IsoDoor') end)
         cont = find(30, function(o) return o:getContainer() ~= nil end)
         function row(pane) MX = pane:getAbsoluteX() + pane.column2 + 20
           MY = pane:getAbsoluteY() + pane.headerHgt + 0.5 * pane.itemHgt + pane:getYScroll() end
         function count() return p:getInventory():getItems():size() end",
    )
    .expect("a door and a container near");
    // next to `o`, as the world scene's player would stand
    let stand = |s: &mut MenuSession, o: &str| {
        let at = s.run_lua(&format!(
            "local q = {o}:getSquare() error('GO ' .. q:getX() .. ' ' .. q:getY() .. ' GO')"
        ));
        let at = at.expect_err("the square");
        let at: Vec<f32> = (at.split("GO").nth(1).expect("the square"))
            .split_whitespace()
            .map(|v| v.parse().expect("a number"))
            .collect();
        let mut live = simulated(s);
        live.position = (at[0] + 0.5, at[1] + 0.5, live.position.2);
        (live.player_moving, live.running) = (false, false);
        s.sync_player(&live).expect("sync");
    };
    stand(&mut s, "door");
    s.run_lua("was = door:IsOpen() click(door)").expect("click");
    frames(&mut s, 40, false);
    s.run_lua("assert(door:IsOpen() ~= was, 'the door did not move') click(door)")
        .expect("the door opens or closes");
    frames(&mut s, 40, false);
    s.run_lua("assert(door:IsOpen() == was, 'the door did not move back')")
        .expect("the door moves back");

    stand(&mut s, "cont");
    s.run_lua("click(cont)").expect("the container");
    s.run_lua(
        "local ui = UIManager.getUI() for i = ui:size() - 1, 0, -1 do local t = ui:get(i):getTable()
           if t and t.Type == 'SurvivalGuide' then t:setVisible(false) t:removeFromUIManager() end end
         for _, w in ipairs({getPlayerInventory(0), getPlayerLoot(0)}) do w.isCollapsed = false w.pin = true
           w:setVisible(true) w:clearMaxDrawHeight() end
         inv, loot = getPlayerInventory(0).inventoryPane, getPlayerLoot(0).inventoryPane",
    )
    .expect("the item windows");
    frames(&mut s, 6, false);
    s.run_lua("mine, theirs, ground = count(), cont:getContainer():getItems():size(), p:getCurrentSquare():getWorldObjects():size()")
        .expect("counts");
    let mut drag = |s: &mut MenuSession, from: &str, to: &str| {
        s.run_lua(&format!("row({from})")).expect("the row");
        frames(s, 2, false);
        frames(s, 2, true);
        s.run_lua("MX = MX + 12").expect("move");
        frames(s, 3, true);
        s.run_lua(to).expect("move");
        frames(s, 3, true);
        frames(s, 200, false)
    };
    let into =
        |pane: &str| format!("MX = {pane}:getAbsoluteX() + 60 MY = {pane}:getAbsoluteY() + 80");
    let sent = drag(&mut s, "inv", &into("loot"));
    assert!(
        sent.iter()
            .any(|r| matches!(r, WorldRequest::Container { .. })),
        "{sent:?}"
    );
    s.run_lua("assert(count() < mine and cont:getContainer():getItems():size() > theirs, 'into the container')")
        .expect("into the container");
    drag(&mut s, "loot", &into("inv"));
    s.run_lua("assert(count() > mine - 1, 'out of the container ' .. count() .. ' ' .. mine) mine = count()")
        .expect("out of the container");
    let sent = drag(&mut s, "inv", "MX = 640 MY = 500");
    assert!(
        sent.iter()
            .any(|r| matches!(r, WorldRequest::AddFloorItem { .. })),
        "{sent:?}"
    );
    s.run_lua(
        "local near = 0 for dx = -1, 1 do for dy = -1, 1 do
           local q = getCell():getGridSquare(p:getX() + dx, p:getY() + dy, p:getZ()) near = near + (q and q:getWorldObjects():size() or 0) end end
         assert(count() < mine and near > 0, 'on the ground ' .. count() .. ' ' .. mine .. ' ' .. near .. ' ' .. ground)
         local w = getPlayerLoot(0)
         for _, b in ipairs(w.backpacks) do if b.inventory:getType() == 'floor' then w:selectContainer(b) end end",
    )
    .expect("on the ground");
    let sent = drag(&mut s, "loot", &into("inv"));
    assert!(
        sent.iter()
            .any(|r| matches!(r, WorldRequest::RemoveFloorItem { .. })),
        "{sent:?}"
    );
    // what is in a bottle goes to the ground with it, and comes back
    s.run_lua(
        "local b = instanceItem('Base.WaterBottle') p:getInventory():AddItem(b)
         local full = b:getFluidContainer():getAmount() assert(full > 0.5)
         local sq = p:getCurrentSquare() sq:AddWorldInventoryItem(b, 0.5, 0.5, 0) local w = b:getWorldItem()
         assert(b:getFluidContainer() == nil and w:getFluidContainer():getAmount() == full, 'on the ground')
         w:getFluidContainer():adjustAmount(0.25)
         sq:transmitRemoveItemFromSquare(w) sq:removeWorldObject(w) b:setWorldItem(nil)
         assert(b:getFluidContainer():getAmount() == 0.25, 'back')",
    )
    .expect("a bottle on the ground");

    loot_a_corpse(&mut s, &mut frames);
    build_a_crate(&mut s, &mut frames);

    s.run_lua(
        "UI = ISFitnessUI:new(100, 100, 600, 350, p, p:getCurrentSquare()) UI:initialise() UI:addToUIManager()
         UI.selectedExe = 'pushups' UI:selectedNewExercise() UI:onClick(UI.ok)
         function first() return ISTimedActionQueue.getTimedActionQueue(p).queue[1] end
         rested, xp = p:getStats():get(CharacterStat.ENDURANCE), p:getXp():getXP(Perks.Strength)",
    )
    .expect("the exercise window");
    frames(&mut s, 60, false);
    s.run_lua(
        "assert(first().Type == 'ISFitnessAction' and first().repnb >= 4, first().Type)
         assert(p:getStats():get(CharacterStat.ENDURANCE) < rested and p:getXp():getXP(Perks.Strength) > xp)
         assert(p:getFitness():getRegularity('pushups') > 0 and UI.cancel.enable)
         UI:onClick(UI.cancel)",
    )
    .expect("push-ups");
    frames(&mut s, 6, false);
    s.run_lua(
        "assert(first() == nil and p:getFitness():getCurrentExe() == nil, 'still exercising')",
    )
    .expect("the exercise stops");
    // a zombie's hit stops it as well (PlayerHitReactionState.enter), without the player asking
    s.run_lua("UI.selectedExe = 'pushups' UI:selectedNewExercise() UI:onClick(UI.ok)")
        .expect("push-ups again");
    frames(&mut s, 20, false);
    s.run_lua("assert(first().Type == 'ISFitnessAction')")
        .expect("exercising again");
    s.follow_exercise(ExerciseNews {
        state: "hitreaction".into(),
        force_stop: true,
        ..Default::default()
    })
    .expect("the hit");
    frames(&mut s, 6, false);
    s.run_lua(
        "assert(first() == nil and p:getFitness():getCurrentExe() == nil, 'still exercising')",
    )
    .expect("the hit stops the exercise");

    // eating: its animation reaches the simulated player, and ends with it
    s.run_lua(
        "local a = instanceItem('Base.Apple') p:getInventory():AddItem(a)
         ISTimedActionQueue.add(ISEatFoodAction:new(p, a, 1))",
    )
    .expect("an apple");
    frames(&mut s, 20, false);
    let text = |k: &str| told.borrow().get(k).map(|v| format!("{v:?}"));
    assert_eq!(
        text("isperforminganaction").as_deref(),
        Some("Bool(true)"),
        "{told:?}"
    );
    assert_eq!(
        text("performingaction").as_deref(),
        Some("String(Some(\"Eat\"))")
    );
    let apple = Some([None, Some("Base.Apple_Ground".to_string())]);
    assert_eq!(*hands.borrow(), apple, "the apple is in the hand");
    s.run_lua("ISTimedActionQueue.clear(p)")
        .expect("stop eating");
    frames(&mut s, 6, false);
    assert_eq!(text("isperforminganaction").as_deref(), Some("Bool(false)"));
    assert_eq!(*hands.borrow(), None, "the hands are the player's again");
    // an item on the back reaches the simulated player once
    s.run_lua("local a = p:getInventory():AddItem('Base.BaseballBat') p:setAttachedItem('Big Weapon On Back', a)")
        .expect("attach");
    let on_back = vec![("BaseballBat".to_string(), "big_w_back".to_string())];
    let told = s.take_exercise().and_then(|r| r.attached);
    assert_eq!(told, Some(on_back));
    assert_eq!(s.take_exercise().and_then(|r| r.attached), None);
    // a gesture and sitting down reach the simulated player, whose state tells the session back
    s.run_lua(
        "p:playEmote('shout') p:reportEvent('EventSitOnGround') assert(not p:isSitOnGround())",
    )
    .expect("emote");
    let asked = s.take_exercise().expect("asked");
    assert_eq!(asked.reported, ["EventEmote", "EventSitOnGround"]);
    // an emote the player's state refused is nothing to cancel, so Escape still opens the menu
    s.run_lua("assert(not p:isDoingActionThatCanBeCancelled())")
        .expect("no emote");
    for emote in [true, false] {
        s.follow_exercise(ExerciseNews {
            emote,
            ..Default::default()
        })
        .expect("news");
        s.run_lua(&format!(
            "assert(p:isDoingActionThatCanBeCancelled() == {emote})"
        ))
        .expect("emote state");
    }
    for sitting in [true, false] {
        let on = sitting.then_some(zomboid_engine::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::SlotValue::Bool(true));
        s.follow_exercise(ExerciseNews {
            others: vec![("sitonground".into(), on)],
            ..Default::default()
        })
        .expect("news");
        s.run_lua(&format!("assert(p:isSitOnGround() == {sitting})"))
            .expect("sitting");
    }
    s.run_lua("p:setSitOnGround(false)").expect("stand");
    let asked = s.take_exercise().expect("asked").others;
    let off = zomboid_engine::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::SlotValue::Bool(false);
    assert!(asked.contains(&("sitonground".into(), off)), "{asked:?}");
    let _ = std::fs::remove_dir_all(&cache);
}

/// In a game: the world map opens and draws, then the player dies. What the hands held is on the ground, the events
/// came once and in the original's order, and the death screen is up.
#[test]
fn the_map_opens_and_a_dead_player_gets_the_death_screen() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let Some(real) = real_save(&root).filter(|_| root.join("media/lua").is_dir()) else {
        eprintln!("skipped: no game install or no save of the real game in profile/Saves/Sandbox");
        return;
    };
    let cache = std::env::temp_dir().join(format!("pz-death-{}", std::process::id()));
    copy_real_save(&real, &cache);
    let mut s = MenuSession::boot(&root, &cache.to_string_lossy(), 0, true).expect("boot");
    {
        let mut game = s.lm.statics.state.game.borrow_mut();
        game.game_mode = "Sandbox".into();
        game.game_save_world = "R".into();
    }
    s.start_loading();
    for _ in 0..2104 {
        s.frame(false).expect("loading");
    }
    let mut click = [false; 8];
    click[0] = true;
    s.mouse(0, 0, click, 100);
    s.frame(false).expect("click to start");
    let mut t = 200;
    let mut frames = |s: &mut MenuSession, n: usize| {
        for i in 0..n {
            t += 33;
            s.make_speed_controls();
            s.mouse(1, 1, [false; 8], t);
            s.frame(i % 3 == 0).expect("in game");
        }
    };
    frames(&mut s, 6);
    s.run_lua("ISWorldMap.ShowWorldMap(0)").expect("the map");
    frames(&mut s, 6);
    s.run_lua("assert(ISWorldMap_instance:isReallyVisible()) ISWorldMap_instance:close()")
        .expect("the map is up");
    s.run_lua(
        "Order = {} local p = getPlayer()
         Events.OnCharacterDeath.Add(function(c) assert(c == p) table.insert(Order, 'character') end)
         Events.onItemFall.Add(function(i) table.insert(Order, i:getType()) end)
         Events.OnPlayerDeath.Add(function(c) assert(c == p) table.insert(Order, 'player') end)
         Bat = p:getInventory():AddItem('Base.BaseballBat') p:setPrimaryHandItem(Bat) p:setSecondaryHandItem(nil)",
    )
    .expect("a bat in the hand");
    let mut live = simulated(&s);
    live.body_damage.overall_body_health = 0.0;
    for _ in 0..3 {
        s.sync_player(&live).expect("sync");
        frames(&mut s, 3);
    }
    s.run_lua(
        "local p = getPlayer() local o = table.concat(Order, ' ')
         assert(o == 'character BaseballBat player', o)
         assert(p:getPrimaryHandItem() == nil and not p:getInventory():contains(Bat), 'still held')
         assert(Bat:getWorldItem() ~= nil, 'not on the ground')
         assert(ISPostDeathUI.instance[0] ~= nil, 'no death screen')",
    )
    .expect("the death");
    assert!(s.take_respawn().expect("asked nothing").is_none());
    assert!(s.take_corpse().is_none(), "a body before the fall ended");
    live.fallen = true;
    s.sync_player(&live).expect("sync");
    let (_, corpse) = s.take_corpse().expect("the body at the end of the fall");
    assert!(!corpse.was_zombie);
    assert!(s.take_corpse().is_none());
    // the skins of a new character's visual, as the client loads them
    s.enable_avatar_previews();
    // ISPostDeathUI's NEW CHARACTER: the creation screens, then setPlayerMouse(nil)
    s.run_lua("ISPostDeathUI.instance[0]:onRespawn()")
        .expect("respawn");
    frames(&mut s, 3);
    s.run_lua(
        "local w = CoopCharacterCreation.instance
         w.mapSpawnSelect:useDefaultSpawnRegion()
         w:accept()
         assert(ISPostDeathUI.instance[0] == nil, 'the death screen stays')",
    )
    .expect("the new character");
    let r = s.take_respawn().expect("respawn").expect("asked");
    assert!(r.start.character.is_some());
    assert!(!s.ingame_errors.iter().any(|e| e.contains("setPlayerMouse")));
    frames(&mut s, 3);
    let _ = std::fs::remove_dir_all(&cache);
}

/// A trap placed by the game's Lua is in the save's `gos_trap.bin` with its bait, which it was not before.
/// Not covered: its object on the square, which the world scene saves with the chunk.
#[test]
fn a_placed_trap_is_saved() {
    let Some((mut s, cache, mut step)) = in_the_real_save("trap") else {
        return;
    };
    let saved = |cache: &Path| {
        let b = std::fs::read(cache.join("Saves/Sandbox/R/gos_trap.bin")).unwrap_or_default();
        let has = |t: &str| b.windows(t.len()).any(|w| w == t.as_bytes());
        [has("Base.TrapSnare"), has("Base.Carrots")]
    };
    let _ = std::fs::remove_file(cache.join("Saves/Sandbox/R/gos_trap.bin"));
    s.run_lua(
        "local p = getSpecificPlayer(0) \
         local bo = TrapBO:new(p, p:getInventory():AddItem('Base.TrapSnare')) \
         local sq = p:getCurrentSquare() \
         bo:create(sq:getX(), sq:getY(), sq:getZ(), false, bo.sprite) \
         local trap = STrapSystem.instance:getLuaObjectOnSquare(sq) \
         trap.trapBait = 'Base.Carrots'",
    )
    .expect("to place the trap");
    for _ in 0..3 {
        step(&mut s, &[]);
    }
    assert_eq!(saved(&cache), [false, false]);
    let errors = s.save_game();
    assert_eq!(saved(&cache), [true, true], "{errors:?}");
    let _ = std::fs::remove_dir_all(cache);
}

/// The game's Lua sends the player through, or at, the first window of a house nearby; the scene gets the order.
/// Not covered: the climb itself (the controller's tests) and a rope, which this save has not.
#[test]
fn a_script_moves_the_player_through_a_window() {
    use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
    use zomboid_engine::zombie::iso::iso_object::ObjectKind;
    use zomboid_engine::zombie::lua::exposed_doors::{PlayerMove, WorldRequest};
    let Some((mut s, cache, _)) = in_the_real_save("moves") else {
        return;
    };
    let mut live = simulated(&s);
    let (px, py) = (live.position.0 as i32, live.position.1 as i32);
    let grid = s.lm.statics.state.world_grid.borrow().clone();
    let grid = grid.expect("the map");
    let mut windows = Vec::new();
    for (x, y) in (-12..12).flat_map(|y| (-12..12).map(move |x| (px + x, py + y))) {
        let grid = grid.borrow();
        let Some(q) = grid.get_grid_square(x, y, 0) else {
            continue;
        };
        let whole = |o: &ObjectKind| matches!(o, ObjectKind::IsoWindow(w) if !w.open && !w.smashed);
        let found = q.objects.iter().position(|o| whole(&o.kind));
        windows.extend(found.map(|i| ((x, y, 0), i)));
    }
    assert!(!windows.is_empty(), "no window near the player");
    let mut moves = |s: &mut MenuSession, at: (i32, i32, i32), index: usize, lua: &str| {
        live.position = (at.0 as f32 + 0.5, at.1 as f32 + 0.5, at.2 as f32);
        s.sync_player(&live).expect("sync");
        s.take_world_requests();
        s.run_lua(&format!(
            "local p = getSpecificPlayer(0) \
             local w = getSquare({}, {}, {}):getObjects():get({index}) {lua}",
            at.0, at.1, at.2
        ))
        .expect(lua);
        let all = s.take_world_requests().into_iter();
        all.filter_map(|r| match r {
            WorldRequest::Move(m) => Some(m),
            _ => None,
        })
        .collect::<Vec<_>>()
    };
    let mut climbed = 0;
    for (at, index) in windows {
        let smash = vec![PlayerMove::Smash { at, index }];
        assert_eq!(moves(&mut s, at, index, "p:smashWindow(w)"), smash);
        // shut: canClimbThrough says no
        assert_eq!(moves(&mut s, at, index, "p:climbThroughWindow(w)"), []);
        // open: the order follows canClimbThrough
        let open = "if not w:IsOpen() then w:ToggleWindow(p) end \
                    CAN = w:IsOpen() and w:canClimbThrough(p) \
                    p:climbThroughWindow(w)";
        let went = moves(&mut s, at, index, open);
        let said = s.run_lua("assert(CAN)").is_ok();
        assert_eq!(went == [PlayerMove::Window { at, index }], said);
        climbed += usize::from(said);
        // no rope and no wall of the kind here: nothing happens, and nothing fails
        let rest = "p:climb() \
                    for _, d in ipairs({'N', 'S', 'W', 'E'}) do \
                    local dir = IsoDirections[d] \
                    if p:hopFence(dir, true) or p:canClimbOverWall(dir) then FENCE = true end \
                    if not p:canClimbOverWall(dir) then assert(not p:climbOverWall(dir)) end end";
        moves(&mut s, at, index, rest);
    }
    assert!(climbed > 0, "no window could be climbed");
    let _ = std::fs::remove_dir_all(cache);
}

/// ISReloadWeaponAction.attackHook, the only script of the game that attacks: what it asks of the world scene with an
/// axe, a loaded pistol and an empty one, and that an attack under way is left alone.
#[test]
fn a_script_attacks() {
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;
    let Some((mut s, cache, _)) = in_the_real_save("attacks") else {
        return;
    };
    let mut live = simulated(&s);
    let mut attack = |s: &mut MenuSession, started: bool, lua: &str| {
        live.attack = (started, false);
        s.sync_player(&live).expect("sync");
        s.take_world_requests();
        s.run_lua(&format!(
            "local p = getSpecificPlayer(0) {lua} \
             p:setPrimaryHandItem(w) ISReloadWeaponAction.attackHook(p, 0, w)"
        ))
        .expect(lua);
        let all = s.take_world_requests().into_iter();
        all.filter(|r| {
            matches!(
                r,
                WorldRequest::Attack
                    | WorldRequest::RangedWeaponEmpty(_)
                    | WorldRequest::WorldSound { .. }
            )
        })
        .collect::<Vec<_>>()
    };
    let axe = "local w = p:getInventory():AddItem('Base.Axe')";
    assert_eq!(attack(&mut s, false, axe), [WorldRequest::Attack]);
    assert_eq!(attack(&mut s, true, axe), []);
    let pistol = "local w = p:getInventory():AddItem('Base.Pistol') w:setRoundChambered(true) \
                  w:setCurrentAmmoCount(5) \
                  NOISE = w:getSoundRadius() * getSandboxOptions():getOptionByName('FirearmNoiseMultiplier'):getValue() \
                  if not p:isOutside() then NOISE = NOISE * 0.5 end VOLUME = w:getSoundVolume()";
    let shot = attack(&mut s, false, pistol);
    let [WorldRequest::WorldSound { radius, volume }, WorldRequest::Attack] = shot[..] else {
        panic!("{shot:?}");
    };
    s.run_lua(&format!(
        "assert(math.floor(NOISE) == {radius} and VOLUME == {volume}, NOISE)"
    ))
    .expect("the noise");
    let empty = "local w = p:getInventory():AddItem('Base.Pistol') w:setRoundChambered(false)";
    assert_eq!(
        attack(&mut s, false, empty),
        [WorldRequest::Attack, WorldRequest::RangedWeaponEmpty(true)]
    );
    s.run_lua(
        "local p = getSpecificPlayer(0) p:startAttackLoopSound('M16FullAuto') \
         assert(p:DoAttack(0) == false and not p:isDoShove() and not p:isAttackStarted())",
    )
    .expect("the rest");

    // the weapon in the hand reaches the simulated player, and what the fight did to it comes back
    use zomboid_engine::zombie::characters::held_items::{CombatEvent, CombatNews};
    let mut live = simulated(&s);
    let mut number = 0;
    let mut fight = |s: &mut MenuSession, events: &[CombatEvent]| {
        let changes = s.player_changes(&live).expect("another weapon");
        live = simulated(s);
        live.hands = changes.hands.expect("what the hands hold");
        let held = live.hands[0].clone().expect("the weapon");
        for event in events {
            number += 1;
            live.combat_news.push(CombatNews {
                number,
                item: held.id,
                event: *event,
            });
        }
        s.take_world_requests();
        s.sync_player(&live).expect("sync");
        // the same news again changes nothing
        s.sync_player(&live).expect("sync");
        live.combat_news.clear();
        (held, s.take_world_requests())
    };
    s.run_lua(&format!(
        "p = getSpecificPlayer(0) {pistol} p:setPrimaryHandItem(w) GUN = w START = w:getCondition()"
    ))
    .expect("the pistol");
    use CombatEvent::*;
    let (held, asked) = fight(&mut s, &[Attack(0.0)]);
    assert_eq!(held.full_type, "Base.Pistol");
    assert_eq!(held.current_ammo_count, 5);
    let weapon = held.weapon.expect("a HandWeapon");
    assert!(weapon.round_chambered && weapon.max_damage > weapon.min_damage);
    assert!(asked.contains(&WorldRequest::Attack));
    // an automatic rifle asks too, while its loop of shots sounds
    s.run_lua(
        "local w = p:getInventory():AddItem('Base.AssaultRifle') w:setContainsClip(true) \
         w:setRoundChambered(true) w:setCurrentAmmoCount(5) \
         p:setPrimaryHandItem(w) p:setSecondaryHandItem(w)",
    )
    .expect("the rifle");
    s.run_lua("local w = p:getPrimaryHandItem() assert(getScriptManager():getGameSound(w:getSwingSound() .. 'FullAuto') ~= nil, w:getSwingSound()) assert(not p:isPlayingAttackLoopSound('x')) ISReloadWeaponAction.attackHook(p, 0, w)").expect("the hook");
    for _ in 0..2 {
        let (held, asked) = fight(&mut s, &[Attack(0.0)]);
        println!("{held:?}");
        assert!(asked.contains(&WorldRequest::Attack), "{asked:?}");
        s.run_lua("p:getPrimaryHandItem():setCurrentAmmoCount(4)")
            .expect("a round less");
    }
    s.run_lua("p:setSecondaryHandItem(nil) p:setPrimaryHandItem(GUN)")
        .expect("the pistol again");
    s.run_lua("GUN:setJammed(false) GUN:setContainsClip(true)")
        .expect("the clip");
    fight(&mut s, &[Swing, HitPoint, Finished]);
    s.run_lua("assert(GUN:getCurrentAmmoCount() == 4, GUN:getCurrentAmmoCount())")
        .expect("one round less");
    let mut wear = vec![FirearmWear; 4000];
    wear.push(Finished);
    fight(&mut s, &wear);
    s.run_lua(
        "assert(GUN:getCondition() < START and p:getPrimaryHandItem() == nil, GUN:getCondition())",
    )
    .expect("the worn pistol left the hand");
    s.run_lua(&format!(
        "{axe} p:setPrimaryHandItem(w) p:setSecondaryHandItem(w) w:setCondition(1)"
    ))
    .expect("the axe");
    let mut wear = vec![MeleeWear; 4000];
    wear.push(Finished);
    let (held, _) = fight(&mut s, &wear);
    assert_eq!((held.condition, held.full_type.as_str()), (1, "Base.Axe"));
    assert!(held.sharpness.is_some() && held.head.is_some());
    // OnBreak's Lua gives its handle to the hand
    s.run_lua(
        "assert(p:getPrimaryHandItem():getType() ~= 'Axe', p:getPrimaryHandItem():getType())",
    )
    .expect("the axe broke");
    let _ = std::fs::remove_dir_all(cache);
}

/// ForceOpenState in the session, with the body's part played by hand (its clips are the controller's tests): the game's
/// own ISForceOpen forces a locked window near the player.
#[test]
fn a_script_forces_a_window_open() {
    use zomboid_engine::zombie::characters::exercise::ExerciseNews;
    let Some((mut s, cache, _)) = in_the_real_save("force") else {
        return;
    };
    let live = simulated(&s);
    s.sync_player(&live).expect("sync");
    s.run_lua(
        "p = getSpecificPlayer(0) local c = p:getCurrentSquare() local n = 0
         for dx = -12, 12 do for dy = -12, 12 do
             local q = getSquare(c:getX() + dx, c:getY() + dy, 0)
             for i = 0, q and q:getObjects():size() - 1 or -1 do
                 local o = q:getObjects():get(i)
                 if not W and instanceof(o, 'IsoWindow') and not o:isNotValidForForcing() then W = o end
             end
         end end
         assert(W, 'no window to force')
         W:setIsLocked(true)
         local a = ISForceOpen:new(p, W)
         p:forceOpenWindowOrDoor(W)
         assert(p:getVariableBoolean('bForceOpenWindow'))",
    )
    .expect("the start");
    let asked = s.take_exercise().expect("the request");
    assert!(asked.reported.contains(&"EventForceOpenWindow".to_string()));
    let news = |s: &mut MenuSession, state: &str, event: &str, parameter: &str| {
        s.follow_exercise(ExerciseNews {
            state: state.into(),
            events: (!event.is_empty())
                .then(|| (event.into(), parameter.into()))
                .into_iter()
                .collect(),
            ..Default::default()
        })
        .expect(event);
    };
    let on = "forceopenwindow";
    news(&mut s, on, "", "");
    news(&mut s, on, "ForceOpenWindowAnimLooped", "start");
    let outcome = |v: &str| {
        format!("local v = p:getVariableString('ForceOpenWindowOutcome') assert(v == '{v}', v)")
    };
    s.run_lua(&outcome("struggle")).expect("locked: a struggle");
    s.run_lua("assert(p:isCurrentState(ForceOpenState.instance())) assert(not W:IsOpen())")
        .expect("in the state");
    s.run_lua("ForceOpenState.instance():forceSucceeded(p)")
        .expect("forceSucceeded");
    news(&mut s, on, "ForceOpenWindowSuccess", "");
    s.run_lua("assert(W:IsOpen() and not W:isLocked())")
        .expect("open");
    news(&mut s, on, "ForceOpenWindowAnimLooped", "success");
    s.run_lua("assert(not p:getVariableBoolean('bForceOpenWindow'))")
        .expect("the end");
    news(&mut s, "idle", "", "");
    s.run_lua(&outcome("")).expect("cleared on exit");
    let _ = std::fs::remove_dir_all(cache);
}

/// The game's own ISRestAction sits the player on a seat of the save (seating.txt), the body's part played by hand.
#[test]
fn a_script_sits_the_player_on_furniture() {
    use zomboid_engine::zombie::characters::exercise::ExerciseNews;
    use zomboid_engine::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::SlotValue;
    let Some((mut s, cache, _)) = in_the_real_save("sit") else {
        return;
    };
    let live = simulated(&s);
    s.sync_player(&live).expect("sync");
    let mut news = ExerciseNews {
        state: "idle".into(),
        seat_steps: Some([[0.0, 0.4]; 3]),
        ..Default::default()
    };
    s.follow_exercise(news.clone()).expect("the clips");
    s.run_lua(
        "p = getSpecificPlayer(0) local c = p:getCurrentSquare() local best = 99
         for dx = -12, 12 do for dy = -12, 12 do
             local q = getSquare(c:getX() + dx, c:getY() + dy, 0)
             for i = 0, q and q:getObjects():size() - 1 or -1 do
                 local o = q:getObjects():get(i)
                 local far = math.abs(dx) + math.abs(dy)
                 if far < best and SeatingManager.getInstance():getTilePositionCount(o) > 0 then W, best = o, far end
             end
         end end
         assert(W, 'no seat near the player')
         local b = p:getPathFindBehavior2()
         b:pathToSitOnFurniture(W, true)
         assert(b:getGoalSitOnFurnitureObject(), 'no goal')
         A = ISRestAction:new(p, W, true)
         local dir, side = A:calculateSitOnFurnitureDirection(p, W)
         print('seat', W:getSprite():getName(), best, dir:name(), side)
         A:waitToStart()
         assert(W:isSatChair() and p:getSitOnFurnitureObject() == W)
         A.action = LuaTimedActionNew.new(A, p)
         A:start()
         assert(p:isSitOnFurnitureObject(W))",
    )
    .expect("the start");
    let asked = s.take_exercise().expect("the request");
    assert!(asked.reported.contains(&"EventSitOnFurniture".to_string()));
    let seat = asked.seat.expect("a seat");
    println!("{seat:?}");
    // some benches of seating.txt are at height 0
    assert!(
        (0.0..0.6).contains(&seat.height) && seat.at.is_some(),
        "{seat:?}"
    );
    news.state = "sitonfurniture".into();
    news.others = vec![("sittingonfurniture".into(), Some(SlotValue::Bool(true)))];
    s.follow_exercise(news.clone()).expect("seated");
    s.run_lua("assert(p:isSittingOnFurniture() and p:getSitOnFurnitureObject())")
        .expect("seated");
    news.state = "idle".into();
    news.others = vec![("sittingonfurniture".into(), None)];
    s.follow_exercise(news).expect("up");
    s.run_lua(
        "for i = 1, 30 do p:isSittingOnFurniture() end
         assert(not p:isSittingOnFurniture() and not p:getSitOnFurnitureObject() and not W:isSatChair())",
    )
    .expect("up");
    let _ = std::fs::remove_dir_all(cache);
}

/// The game's own ISGrabCorpseAction on a man's corpse beside the player: it is found, walked to, asked for, and while it
/// is dragged only the actions that allow it stay.
#[test]
fn a_script_picks_up_a_corpse() {
    use zomboid_engine::zombie::characters::exercise::ExerciseNews;
    use zomboid_engine::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::SlotValue;
    use zomboid_engine::zombie::iso::iso_moving_object::IsoMovingObject;
    use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;
    use zomboid_engine::zombie::lua::exposed_doors::{ThrowTo, WorldRequest as R};
    let Some((mut s, cache, _)) = in_the_real_save("corpse") else {
        return;
    };
    let live = simulated(&s);
    s.sync_player(&live).expect("sync");
    let player = s.world_load.player0.clone().expect("players[0]");
    let at = {
        let m = &player.player.borrow().character.moving;
        (m.x, m.y, m.z)
    };
    let body = IsoDeadBody {
        moving: IsoMovingObject::at(at.0, at.1, at.2),
        female: false,
        was_zombie: true,
        object_id: (-1, 4),
        server: false,
        persistent_outfit_id: 0,
        outfit: None,
        desc: None,
        zombie_rot_stage_at_death: 1,
        human_visual: Default::default(),
        container: None,
        worn_items: Vec::new(),
        attached_items: Vec::new(),
        death_time: 1.0,
        reanimate_time: -1.0,
        fall_on_front: false,
        killed_by_fall: false,
        was_skeleton: false,
        angle: 0.0,
        animal_rot_stage_at_death: 0,
        rotten_texture: None,
        skel_inv_icon: None,
        crawling: false,
        fake_dead: false,
        ragdoll_fall: false,
        died_bone_transforms: Vec::new(),
        animal: None,
    };
    let chunk = ((at.0 / 8.0).floor() as i32, (at.1 / 8.0).floor() as i32);
    s.follow_corpses(vec![(chunk, vec![body.clone()])]);
    s.take_world_requests();
    s.run_lua(
        "p = getSpecificPlayer(0) B = p:findClosestCorpseOnGroundToPickup()
         assert(B == p:getCurrentSquare():getDeadBody() and B:canBeGrabbed())
         assert(B:getItem():getFullType() == 'Base.CorpseMale', B:getItem():getFullType())
         assert(not p:isGrappling() and not p:isDraggingCorpse())
         p:getPathFindBehavior2():pathToGrabCorpse(B)
         A = ISGrabCorpseAction:new(p, B)
         A:complete()",
    )
    .expect("the grab");
    let asked = s.take_world_requests();
    let to = asked.iter().find_map(|r| match r {
        R::WalkToPoint { to, .. } => Some(to.clone()),
        _ => None,
    });
    println!("{to:?}");
    // the head of one lying on its back at angle 0 is 0.9 tiles to the west of its middle, its legs to the east
    for p in to.expect("a walk to the corpse") {
        let (dx, dy) = (p[0] - at.0, p[1] - at.1);
        assert!(dx.abs() < 0.91 && dy.abs() < 0.001, "{dx} {dy}");
    }
    let picked = asked.iter().any(|r| matches!(r, R::PickUpCorpse { place, kind, .. } if *place == body.place() && kind == "BwdDrag"));
    assert!(picked, "{asked:?}");
    let told = |on: bool| ExerciseNews {
        others: ["grapple.on", "grapple.dragging", "grapple.state"]
            .map(|n| (n.to_string(), on.then_some(SlotValue::Bool(true))))
            .into(),
        ..Default::default()
    };
    s.follow_exercise(told(true)).expect("dragging");
    s.run_lua(
        "assert(p:isGrappling() and p:isDraggingCorpse() and not p:findClosestCorpseOnGroundToPickup())
         LuaEventManager.AddEvent('GrapplerLetGo')
         Events.GrapplerLetGo.Add(function(who, how) assert(who == p) HOW = how end)
         ISTimedActionQueue.add(ISReadABook and ISRestAction:new(p, nil, true))
         assert(not ISTimedActionQueue.isPlayerDoingAction(p), 'a rest while dragging')
         p:setDoGrappleLetGo()",
    )
    .expect("while it is dragged");
    assert!(s.take_world_requests().contains(&R::LetGoOfCorpse));
    let mut end = told(false);
    end.events = vec![("GrapplerLetGo".into(), "Dropped".into())];
    s.follow_exercise(end).expect("let go");
    s.run_lua("assert(HOW == 'Dropped' and not p:isDraggingCorpse())")
        .expect("let go");
    // held again and thrown into a container near by, where it becomes an item; then taken out of it
    s.follow_exercise(told(true)).expect("dragging");
    s.run_lua(
        "assert(instanceof(p:getGrapplingTarget(), 'IsoGameCharacter'), 'target ' .. tostring(p:getGrapplingTarget()) .. tostring(p:isGrappling()))
         local q = p:getCurrentSquare()
         for y = -30, 30 do for x = -30, 30 do
           local o = getCell():getGridSquare(q:getX() + x, q:getY() + y, q:getZ())
           for i = 0, o and o:getObjects():size() - 1 or -1 do
             local c = o:getObjects():get(i):getContainer()
             if not C and c and c:canHumanCorpseFit(p) then C, SQ = c, o end
           end
         end end
         assert(C, 'no container for a corpse')
         assert(p:getSuitableContainersToDropCorpseInSquare(SQ):contains(C), 'list ' .. C:getType() .. ' ' .. p:getSuitableContainersToDropCorpseInSquare(SQ):size())
         assert(not C:containsHumanCorpse(), 'one in it')
         p:throwGrappledIntoInventory(C)",
    )
    .expect("the throw");
    let asked = s.take_world_requests();
    let thrown = |r: &R| matches!(r, R::ThrowCorpse(ThrowTo::Container { .. }));
    assert!(asked.iter().any(thrown), "{asked:?}");
    s.follow_exercise(told(false)).expect("let go");
    // the chunk of the container is read again while the corpse flies
    let to = asked.iter().find_map(|r| match r {
        R::ThrowCorpse(ThrowTo::Container { at }) => Some(at.map(|v| v.floor() as i32 >> 3)),
        _ => None,
    });
    let [wx, wy] = to.expect("where it is thrown");
    let read_again = |s: &mut MenuSession| {
        let file = cache.join(format!("Saves/Sandbox/R/map/{wx}/{wy}.bin"));
        let file = std::fs::File::options().write(true).open(file);
        let file = file.expect("the chunk file");
        file.set_modified(std::time::SystemTime::now())
            .expect("its time");
        let left = s.bring_chunks([(wx, wy)].into(), &Default::default());
        assert!(left.expect("the chunk again").is_empty());
    };
    read_again(&mut s);
    s.run_lua(
        "function live() for i = 0, SQ:getObjects():size() - 1 do
           if SQ:getObjects():get(i):getContainer() == C then return true end end end
         assert(live(), 'another container')",
    )
    .expect("the container again");
    assert_eq!(s.deposit_corpse([0.5, 0.5, 0.0, 0.0]), Ok(false));
    assert_eq!(s.deposit_corpse(body.place()), Ok(true));
    let gone = |r: &R| matches!(r, R::RemoveCorpse { place, .. } if *place == body.place());
    let told = |r: &R| matches!(r, R::Container { .. });
    let asked = s.take_world_requests();
    assert!(asked.iter().any(gone) && asked.iter().any(told));
    s.run_lua(
        "assert(C:containsHumanCorpse())
         assert(p:getSuitableContainersWithHumanCorpseInSquare(SQ):contains(C))",
    )
    .expect("the corpse in the container");
    // a file from before the throw is read once the scene was told, and does not take the corpse away
    read_again(&mut s);
    s.run_lua(
        "assert(live() and C:containsHumanCorpse(), 'the file took it')
         p:pickUpCorpseItem(C:findHumanCorpseItem())",
    )
    .expect("the corpse in the container");
    let item = |r: &R| matches!(r, R::PickUpCorpseItem { body, .. } if body.zombie_rot_stage_at_death == 1);
    assert!(s.take_world_requests().iter().any(item));
    let _ = std::fs::remove_dir_all(cache);
}

/// The windows made of atoms (PZAPI.UI): a flyer opens, zooms with the wheel, shows its text page with the button and
/// closes with Escape; the fishing journal opens, changes tab and closes with its cross.
#[test]
fn the_flyer_and_the_fishing_journal_open() {
    let Some((mut s, cache, _)) = in_the_real_save("atoms") else {
        return;
    };
    let mut t = 100_000;
    let mut frame = |s: &mut MenuSession, at: (i32, i32), wheel: i32, down: bool, key: usize| {
        t += 150;
        s.make_speed_controls();
        let mut buttons = [false; 8];
        buttons[0] = down;
        s.mouse(at.0, at.1, buttons, t);
        s.lm.statics.state.mouse.borrow_mut().wheel_delta = wheel;
        s.keyboard(if key == 0 {
            &[]
        } else {
            std::slice::from_ref(&key)
        });
        s.frame(true).expect("in game");
    };
    // the middle of an element on the screen, which Lua leaves in the player's mod data
    let middle = |s: &mut MenuSession, element: &str| {
        s.run_lua(&format!(
            "local o = {element} \
             local p = o.javaObj:getLuaAbsolutePosition(o.javaObj:getWidth() * (0.5 - o.javaObj:getPivotX()), \
                                                       o.javaObj:getHeight() * (0.5 - o.javaObj:getPivotY())) \
             AT = string.format('%d %d', p.x, p.y)"
        ))
        .expect(element);
        let at = KahluaTableImpl::rawget(&s.lm.env, &Object::str("AT")).expect("AT");
        let at = at.java_to_string();
        let (x, y) = at.split_once(' ').expect("two numbers");
        (x.parse().expect("x"), y.parse().expect("y"))
    };
    s.run_lua(
        "local paper = instanceItem('Base.Newspaper_Knews_New') \
         local print = paper:getModData().printMedia \
         assert(print.id == 'knoxknews', print.id) \
         assert(print.title == 'Print_Media_KnoxKnews_July6_title', print.title) \
         assert(paper:getName() == getText(print.title) and paper:getName() ~= print.title, paper:getName()) \
         local item = instanceItem('Base.Flier') \
         print = item:getModData().printMedia \
         assert(PrintMediaDefinitions.MiscDetails[print.id], print.id) \
         assert(string.find(item:getName(), getText(print.title), 1, true), item:getName()) \
         local new = PZAPI.UI.PrintMedia.instantiate \
         PZAPI.UI.PrintMedia.instantiate = function(self) WIN = self return new(self) end \
         ISReadABook.displayPrintMedia({ item = item, playerNum = 0, \
             revealPrintMediaLocationsOnMap = function() end }) \
         assert(WIN.javaObj:isVisible() and WIN.width > 100 and WIN.height > 100, 'the flyer')",
    )
    .expect("the flyer");
    frame(&mut s, (1, 1), 0, false, 0);
    let body = middle(&mut s, "WIN.children.body");
    s.run_lua("SCALE = WIN.children.body.children.printMedia.scaleX")
        .expect("scale");
    frame(&mut s, body, 0, false, 0);
    frame(&mut s, body, 120, false, 0);
    s.run_lua("assert(WIN.children.body.children.printMedia.scaleX > SCALE, 'the wheel zooms in')")
        .expect("zoom");
    let read = "WIN.children.bottomButtons.children.readNewspaper";
    let button = middle(&mut s, read);
    for down in [false, true, false] {
        frame(&mut s, button, 0, down, 0);
    }
    s.run_lua(&format!(
        "assert(not {read}.isClosed, 'the text page') \
         local text = WIN.children.body.children.textNode.children.container.children.text \
         assert(text.javaObj:getTextHeight() > 0 and text.javaObj:getTextWidth() > 0, 'its text')"
    ))
    .expect("the text page");
    let runs = |s: &MenuSession| {
        let sr = s.lm.statics.state.sprite_renderer.borrow();
        let states = [&sr.populating.main, &sr.populating.state_ui];
        states
            .iter()
            .flat_map(|state| &state.sprite[..state.num_sprites])
            .filter(|d| d.drawer.is_some())
            .count()
    };
    assert!(runs(&s) > 0, "the text is drawn");
    frame(&mut s, (1, 1), 0, false, 1);
    frame(&mut s, (1, 1), 0, false, 0);
    frame(&mut s, (1, 1), 0, false, 0);
    let open = |s: &MenuSession| {
        let ui = &ui_manager(&s.lm.statics).borrow().ui;
        ui.iter()
            .filter(|u| u.class().name.contains("AtomUI"))
            .count()
    };
    assert_eq!(open(&s), 0, "Escape closes the flyer");

    s.run_lua(
        "ISWorldObjectContextMenu.openFishWindow() WIN = PZAPI.UI.instances.fishWindow \
         TABS = WIN.children.body.children.tabPanel \
         assert(WIN.javaObj:isVisible(), 'the journal')",
    )
    .expect("the journal");
    for _ in 0..3 {
        frame(&mut s, (1, 1), 0, false, 0);
    }
    assert_eq!(open(&s), 1);
    let close = middle(&mut s, "WIN.children.bar.children.closeButton");
    for down in [false, true, false] {
        frame(&mut s, close, 0, down, 0);
    }
    s.run_lua("assert(not WIN.javaObj:isVisible(), 'the cross hides the journal')")
        .expect("closed");
    let _ = std::fs::remove_dir_all(&cache);
}
