//! A world the session writes (`--persist-worldgen`, what a new game runs with): a door opened in it is open and the loot
//! of its containers is the same when the world is loaded again, and a chunk that was read from the save changes and is
//! written again too (`continued_world.rs` has the saves of the original).
//!
//! Needs the game install and the save `2026-11-28_18-31-51` in `profile/Saves/Sandbox` (its top files are copied to a
//! temporary folder, without its chunks: every chunk is new there); skipped without it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::inventory::item_container::ItemContainer;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;
use zomboid_engine::zombie::sandbox_options::SandboxOptions;
use zomboid_scene::async_stream::{AsyncWorldStreamer, Completion, NewWorld};
use zomboid_scene::new_chunk_loot::NewChunkLoot;
use zomboid_scene::scene::{self, DoorOutcome, DoorTarget, Scene};

const PLAYER: (f32, f32) = (8303.5, 11689.5);

fn load(root: &Path, save: &Path) -> Scene {
    scene::load_streaming_with_metadata(root, Some(save), PLAYER.0, PLAYER.1, 2, true, None, None)
        .expect("world")
}

/// A closed door near the player that opens.
fn closed_door(scene: &Scene) -> Option<DoorTarget> {
    for x in 8288..8318 {
        for y in 11674..11704 {
            for dir in [IsoDirections::N, IsoDirections::W] {
                if let Ok(Some(t)) = scene.door_in_direction((x, y, 0), dir) {
                    if !t.open && t.outcome == DoorOutcome::Toggle {
                        return Some(t);
                    }
                }
            }
        }
    }
    None
}

/// The game folder and a new world's folder; `None` without the install or the save.
fn new_world(name: &str) -> Option<(PathBuf, PathBuf)> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.join("../../..");
    let source = manifest.join("../../profile/Saves/Sandbox/2026-11-28_18-31-51");
    if !root.join("media").is_dir() || !source.is_dir() {
        eprintln!("skipped: no game install or save");
        return None;
    }
    let save = std::env::temp_dir().join(format!("zomboid-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&save).expect("temporary save");
    for e in std::fs::read_dir(&source).expect("save").flatten() {
        if e.path().is_file() {
            std::fs::copy(e.path(), save.join(e.file_name())).expect("copy");
        }
    }
    Some((root, save))
}

/// Another program (an antivirus) can hold a folder that was just deleted: not a failure of what is tested here.
fn remove(save: &Path) {
    if let Err(e) = std::fs::remove_dir_all(save) {
        eprintln!("left behind: {}: {e}", save.display());
    }
}

/// Whether the door of a target is open.
fn is_open(scene: &Scene, door: DoorTarget) -> bool {
    let state = scene.state.as_ref().expect("state");
    let (x, y, z) = door.square;
    let square = state
        .chunks
        .iter()
        .flat_map(|c| c.get_squares_for_level(z).iter().flatten())
        .find(|q| (q.x, q.y) == (x, y))
        .expect("door square");
    match &square.objects[door.object_index].kind {
        zomboid_engine::zombie::iso::iso_object::ObjectKind::IsoDoor(d) => d.open,
        zomboid_engine::zombie::iso::iso_object::ObjectKind::IsoThumpable(d) => d.open,
        other => panic!("not a door: {}", other.class_name()),
    }
}

#[test]
fn a_door_opened_in_a_new_world_is_saved() {
    let Some((root, save)) = new_world("persist-doors") else {
        return;
    };
    let mut scene = load(&root, &save);
    let door = closed_door(&scene).expect("a closed door near the player");
    assert_eq!(scene.toggle_door(door), Ok(true));
    assert!(scene.save_changed_chunks(true).expect("save") > 0);
    assert_eq!(scene.save_changed_chunks(true).expect("save"), 0);
    drop(scene);

    let mut again = load(&root, &save);
    let open = is_open(&again, door);
    assert!(open, "the door is closed again after the load");
    let now = again.door_in_direction(door.approach(), door.direction);
    let now = now.expect("a chunk of the save").expect("the door");
    assert_eq!(again.toggle_door(now), Ok(true));
    assert_eq!(again.save_changed_chunks(true).expect("save"), 1);
    drop(again);
    assert!(!is_open(&load(&root, &save), door));
    remove(&save);
}

/// Every square of the loaded chunks -> its room id and vision matrix.
fn squares(scene: &Scene) -> BTreeMap<(i32, i32, i32), (i64, i32)> {
    let state = scene.state.as_ref().expect("state");
    let chunks = state.chunks.iter();
    chunks
        .flat_map(|c| {
            (c.get_min_level()..=c.get_max_level()).flat_map(|z| c.get_squares_for_level(z))
        })
        .flatten()
        .map(|q| ((q.x, q.y, q.z), (q.room_id, q.vision_matrix)))
        .collect()
}

/// A save leaves out the empty squares: the load makes them again, or the upper floors are dark.
#[test]
fn a_loaded_world_has_the_squares_of_the_new_one() {
    let Some((root, save)) = new_world("persist-squares") else {
        return;
    };
    let scene = load(&root, &save);
    let made = squares(&scene);
    assert!(made.keys().any(|k| k.2 > 0));
    drop(scene);
    let loaded = squares(&load(&root, &save));
    let differ: Vec<_> = made
        .iter()
        .filter(|(k, v)| loaded.get(k) != Some(v))
        .collect();
    assert!(
        differ.is_empty(),
        "{} differ: {:?}",
        differ.len(),
        &differ[..differ.len().min(5)]
    );
    remove(&save);
}

/// Every container in the loaded chunks: (square, object, container) -> its saved bytes.
fn containers(scene: &Scene) -> BTreeMap<(i32, i32, i32, usize, usize), Vec<u8>> {
    let mut found = BTreeMap::new();
    for c in &scene.state.as_ref().expect("state").chunks {
        for z in c.get_min_level()..=c.get_max_level() {
            for q in c.get_squares_for_level(z).iter().flatten() {
                for (i, o) in q.objects.iter().enumerate() {
                    for (n, k) in o.save.iter().flat_map(|s| &s.containers).enumerate() {
                        found.insert((q.x, q.y, q.z, i, n), k.raw.clone());
                    }
                }
            }
        }
    }
    found
}

#[test]
fn the_loot_of_a_new_world_is_saved() {
    let Some((root, save)) = new_world("persist-loot") else {
        return;
    };
    let mut scene = load(&root, &save);
    let clock = GameTime::default();
    let start = std::time::Instant::now();
    let cache = save.to_string_lossy().into_owned();
    let mut loot =
        NewChunkLoot::load(&root, &cache, SandboxOptions::new(), None).expect("distributions");
    let tables = start.elapsed();
    // a 5x5 window: the 9 chunks in the middle have all their neighbours
    assert_eq!(
        scene
            .fill_new_chunks(&mut loot, &clock, PLAYER)
            .expect("fill"),
        9
    );
    eprintln!("tables {tables:?}, fill {:?}", start.elapsed() - tables);
    eprintln!("left out: {:?}", loot.skipped);
    eprintln!("stories not run: {:?}", loot.stories.not_run);
    assert_eq!(
        scene
            .fill_new_chunks(&mut loot, &clock, PLAYER)
            .expect("fill"),
        0
    );
    let made = containers(&scene);
    let items = |c: &ItemContainer| c.items.len();
    let filled: usize = scene
        .state
        .iter()
        .flat_map(|s| &s.chunks)
        .flat_map(|c| {
            (c.get_min_level()..=c.get_max_level()).flat_map(|z| c.get_squares_for_level(z))
        })
        .flatten()
        .flat_map(|q| &q.objects)
        .flat_map(|o| o.save.iter().flat_map(|s| &s.containers))
        .map(items)
        .sum();
    eprintln!("{} containers, {filled} items", made.len());
    assert!(made.len() > 10 && filled > 20);
    // the player next to one of them sees it
    let seen = made.keys().any(|k| {
        let at = (k.0, k.1, k.2);
        !scene
            .reachable_world_containers_with_keys(at, &[], true)
            .is_empty()
    });
    assert!(seen);
    assert_eq!(scene.save_changed_chunks(true).expect("save"), 9);
    drop(scene);
    assert_eq!(containers(&load(&root, &save)), made);
    remove(&save);
}

/// A new chunk is written as soon as its eight neighbours are here, not once the whole window is: a player who drives
/// never has the whole window. What a later neighbour changes in it is written again.
#[test]
fn a_new_chunk_is_saved_before_the_window_is_full() {
    let Some((root, save)) = new_world("persist-early") else {
        return;
    };
    let mut scene = load(&root, &save);
    let keys = |scene: &Scene| -> std::collections::BTreeSet<(i32, i32)> {
        let chunks = &scene.state.as_ref().expect("state").chunks;
        chunks.iter().map(|c| (c.wx, c.wy)).collect()
    };
    let old = keys(&scene);
    let file = |&(wx, wy): &(i32, i32)| {
        let folder = save.join("map").join(wx.to_string());
        folder.join(format!("{wy}.bin")).is_file()
    };
    let (x, y) = (PLAYER.0 + 40.0, PLAYER.1);
    let mut early = 0;
    while let Some(_step) = scene
        .stream_around_budget_unrebuilt(x, y, 4)
        .expect("the drive")
    {
        let here = keys(&scene);
        for k in here.difference(&old) {
            let around = (0..9).map(|i| (k.0 + i % 3 - 1, k.1 + i / 3 - 1));
            let ready = around.clone().all(|n| here.contains(&n));
            assert!(!ready || file(k), "{k:?} waits for its file");
            early += usize::from(ready && here.len() < old.len());
        }
    }
    assert!(early > 0, "nothing was saved before the window was full");
    scene.save_changed_chunks(true).expect("save");
    let objects = |scene: &Scene| -> BTreeMap<(i32, i32, i32), (i64, Vec<String>)> {
        let state = scene.state.as_ref().expect("state");
        let mut found = BTreeMap::new();
        for c in &state.chunks {
            let levels = c.get_min_level()..=c.get_max_level();
            for q in levels.flat_map(|z| c.get_squares_for_level(z)).flatten() {
                let sprites = q.objects.iter().filter_map(|o| o.sprite);
                let names = sprites.map(|s| format!("{:?}", state.world.sprites.sprite(s).name));
                found.insert((q.x, q.y, q.z), (q.room_id, names.collect()));
            }
        }
        found
    };
    let made = objects(&scene);
    drop(scene);
    let again = scene::load_streaming_with_metadata(&root, Some(&save), x, y, 2, true, None, None)
        .expect("world");
    let loaded = objects(&again);
    let differ = made
        .iter()
        .filter(|(k, v)| loaded.get(k) != Some(v))
        .count();
    assert_eq!(differ, 0);
    remove(&save);
}

/// The chunks at the edge of the map are saved unfilled. A later session that goes there fills them, once: what the
/// first one filled stays as it was, and an empty container it left is not filled again.
#[test]
fn a_continued_game_fills_the_edge_of_the_last_one() {
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;
    let Some((root, save)) = new_world("persist-edge") else {
        return;
    };
    let cache = save.to_string_lossy().into_owned();
    let tables = || NewChunkLoot::load(&root, &cache, SandboxOptions::new(), None).expect("tables");
    let clock = GameTime::default();
    // (square, object, container) -> explored, how many items
    let state = |scene: &Scene| -> BTreeMap<_, (bool, usize)> {
        let chunks = &scene.state.as_ref().expect("state").chunks;
        let squares = chunks.iter().flat_map(|c| {
            (c.get_min_level()..=c.get_max_level()).flat_map(|z| c.get_squares_for_level(z))
        });
        let mut found = BTreeMap::new();
        for q in squares.flatten() {
            for (i, o) in q.objects.iter().enumerate() {
                for (n, c) in o.save.iter().flat_map(|s| &s.containers).enumerate() {
                    found.insert((q.x, q.y, q.z, i, n), (c.explored, c.items.len()));
                }
            }
        }
        found
    };
    let mut scene = load(&root, &save);
    scene
        .fill_new_chunks(&mut tables(), &clock, PLAYER)
        .expect("fill");
    // the player empties one
    let (key, _) = (state(&scene).into_iter())
        .find(|(k, c)| k.4 == 0 && c.0 && c.1 > 0)
        .expect("a full container");
    let square = scene.square((key.0, key.1, key.2)).expect("its square");
    let mut container = square.objects[key.3]
        .save
        .as_ref()
        .expect("save")
        .containers[0]
        .clone();
    container.items.clear();
    let mut raw = zomboid_engine::java_nio::ByteBufferWriter::new();
    container.save_plain_items(&mut raw).expect("empty");
    container.raw = raw.bytes().to_vec();
    let emptied = WorldRequest::Container {
        at: (key.0, key.1, key.2),
        index: key.3,
        number: 0,
        container: Box::new(container),
    };
    scene.set_object_unrebuilt(&emptied).expect("emptied");
    let first = containers(&scene);
    let edge: Vec<_> = (state(&scene).into_iter())
        .filter(|(k, c)| k.4 == 0 && !c.0)
        .map(|(k, _)| k)
        .collect();
    assert!(edge.len() > 10, "{} at the edge", edge.len());
    scene.save_changed_chunks(true).expect("save");
    drop(scene);

    // the next session walks two chunks east
    let mut loot = tables();
    let mut scene = load(&root, &save);
    assert_eq!(containers(&scene), first);
    assert_eq!(
        scene
            .fill_new_chunks(&mut loot, &clock, PLAYER)
            .expect("fill"),
        0
    );
    assert_eq!(containers(&scene), first);
    let east = (PLAYER.0 + 16.0, PLAYER.1);
    scene
        .stream_around_budget_unrebuilt(east.0, east.1, usize::MAX)
        .expect("the walk");
    assert!(
        scene
            .fill_new_chunks(&mut loot, &clock, east)
            .expect("fill")
            > 0
    );
    let now = state(&scene);
    let filled = edge.iter().filter_map(|k| now.get(k)).filter(|c| c.0);
    let items: usize = filled.clone().map(|c| c.1).sum();
    assert!(filled.count() > 0 && items > 0, "{items} items");
    for (k, bytes) in containers(&scene) {
        let was = first.get(&k).filter(|_| !edge.contains(&k) && k.4 == 0);
        assert!(was.is_none_or(|was| *was == bytes), "{k:?} filled again");
    }
    let walked = containers(&scene);
    assert!(scene.save_changed_chunks(true).expect("save") > 0);
    drop(scene);
    let again = containers(&load(&root, &save));
    for (k, bytes) in &walked {
        assert!(again.get(k).is_none_or(|b| b == bytes), "{k:?}");
    }
    // the save for `PZ_RESAVE_SAVE=<folder> sh tools/oracle.sh chunkresave`
    if let Some(out) = std::env::var_os("PZ_EDGE_OUT") {
        std::fs::rename(&save, out).expect("the kept save");
        return;
    }
    remove(&save);
}

/// The desktop's way: a worker makes and owns the world, the scene the player sees takes it from the snapshots.
#[test]
fn the_worker_of_a_new_world_fills_and_saves_it() {
    let Some((root, save)) = new_world("persist-worker") else {
        return;
    };
    let mut worker = AsyncWorldStreamer::spawn_new_world(
        root.clone(),
        save.clone(),
        PLAYER,
        2,
        true,
        None,
        None,
        None,
        NewWorld {
            sandbox: SandboxOptions::new(),
            clock: GameTime::default(),
            cache_dir: save.to_string_lossy().into_owned(),
        },
    )
    .expect("worker");
    let (x, y) = PLAYER;
    let mut scene =
        scene::load_streaming_mirror(&root, Some(&save), x, y, 2, true, None, None, None)
            .expect("mirror");
    // the player chooses in the worker's world: the desktop shows it from the first snapshot on
    let mut door = None;
    let mut answer = None;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while answer.is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "no answer from the worker"
        );
        for c in worker.poll() {
            match c {
                Completion::Prepared(s) => {
                    scene.accept_stream_snapshot(s).expect("snapshot");
                    if door.is_none() {
                        assert!(!containers(&scene).is_empty(), "full from the start");
                        door = closed_door(&scene);
                        let t = door.expect("a closed door near the player");
                        worker.toggle_door_target(t).expect("door command");
                    }
                }
                Completion::DoorResult { result, .. } => answer = Some(result),
                Completion::Failed(e) => panic!("{e}"),
                _ => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // a garden's plants change together: a few snapshots show them all, before the answer to the door
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;
    for i in 0..60 {
        let at = (x as i32 + i % 8, y as i32 + i / 8, 0);
        let change = worker.set_object(WorldRequest::DisableErosion { at });
        change.expect("a change of a square");
    }
    let again = closed_door(&scene).expect("another closed door");
    worker.toggle_door_target(again).expect("door command");
    let (mut snapshots, mut answered) = (0, false);
    while !answered {
        assert!(std::time::Instant::now() < deadline, "no second answer");
        for c in worker.poll() {
            match c {
                Completion::Prepared(s) => {
                    scene.accept_stream_snapshot(s).expect("snapshot");
                    snapshots += 1;
                }
                Completion::DoorResult { .. } => answered = true,
                Completion::Failed(e) => panic!("{e}"),
                _ => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!((2..20).contains(&snapshots), "{snapshots} snapshots");
    assert_eq!(answer, Some(Ok(true)));
    let door = door.expect("door");
    assert!(is_open(&scene, door));
    worker.save_changed_chunks().expect("save");
    let made = containers(&scene);
    drop(worker);
    let again = load(&root, &save);
    assert!(is_open(&again, door));
    assert_eq!(containers(&again), made);
    remove(&save);
}

/// A zombie dressed as a policeman, dead at the player's feet and not looked into yet; each `i` another one.
fn dead(i: usize) -> IsoDeadBody {
    use zomboid_engine::zombie::iso::iso_moving_object::IsoMovingObject;
    IsoDeadBody {
        moving: IsoMovingObject::at(PLAYER.0, PLAYER.1, 0.0),
        female: i.is_multiple_of(2),
        was_zombie: true,
        object_id: (-1, 4),
        server: false,
        persistent_outfit_id: 0,
        outfit: Some("Police".into()),
        desc: None,
        zombie_rot_stage_at_death: 1,
        human_visual: Default::default(),
        container: None,
        worn_items: Vec::new(),
        attached_items: Vec::new(),
        death_time: 1.0,
        reanimate_time: 0.0,
        fall_on_front: true,
        killed_by_fall: false,
        was_skeleton: false,
        angle: i as f32 * 0.25,
        animal_rot_stage_at_death: 0,
        rotten_texture: None,
        skel_inv_icon: None,
        crawling: false,
        fake_dead: false,
        ragdoll_fall: false,
        died_bone_transforms: Vec::new(),
        animal: None,
    }
}

/// A corpse's loot is rolled once, what Lua takes from it leaves it, and the save keeps both.
#[test]
fn a_looted_corpse_is_saved() {
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;
    let Some((root, save)) = new_world("persist-corpse") else {
        return;
    };
    let mut scene = load(&root, &save);
    let cache = save.to_string_lossy().into_owned();
    let mut loot =
        NewChunkLoot::load(&root, &cache, SandboxOptions::new(), None).expect("distributions");
    let clock = GameTime::default();
    let square = (PLAYER.0 as i32, PLAYER.1 as i32, 0);
    let chunk = (square.0.div_euclid(8), square.1.div_euclid(8));
    for i in 0..8 {
        let drop = scene::corpses::CorpseDrop {
            deposited: false,
            at: square,
            body: dead(i),
            garments: Vec::new(),
            carried: Vec::new(),
            seed: 1,
        };
        scene.add_corpse_unrebuilt(&drop).expect("a corpse");
    }
    let ids = |scene: &Scene| -> Vec<(bool, Vec<i32>)> {
        let items = |b: &IsoDeadBody| {
            let c = b.container.as_ref().expect("its container");
            (c.explored, c.items.iter().map(|i| i.id).collect())
        };
        scene.corpses(chunk).map(items).collect()
    };
    assert_eq!(ids(&scene), vec![(false, Vec::new()); 8]);
    let bodies: Vec<_> = scene.corpses(chunk).cloned().collect();
    for b in &bodies {
        scene
            .fill_corpse(square, b.place(), &mut loot, &clock)
            .expect("loot");
    }
    let filled = ids(&scene);
    assert!(filled.iter().all(|(explored, _)| *explored));
    let of = filled.iter().position(|(_, i)| i.len() > 1);
    let of = of.expect("a policeman with two things on him");
    // a second look rolls nothing
    let place = bodies[of].place();
    scene
        .fill_corpse(square, place, &mut loot, &clock)
        .expect("again");
    assert_eq!(ids(&scene), filled);

    // the session tells what is left in it: here, what another one has
    let other = filled.iter().position(|(_, i)| *i != filled[of].1);
    let other = other.expect("one with other things");
    let mut now = scene.corpses(chunk).nth(of).expect("the corpse").clone();
    let from = scene.corpses(chunk).nth(other).expect("the other");
    now.container.clone_from(&from.container);
    let body = Box::new(now);
    let request = WorldRequest::Corpse { at: square, body };
    scene.set_object_unrebuilt(&request).expect("the change");
    let mut left = filled;
    left[of] = left[other].clone();
    assert_eq!(ids(&scene), left);
    assert!(scene.save_changed_chunks(true).expect("save") > 0);
    drop(scene);
    assert_eq!(ids(&load(&root, &save)), left);
    remove(&save);
}

/// What a script builds stands on its square, on one that did not exist too, and the save keeps it with its state; what
/// it takes away is gone from the save.
#[test]
fn a_built_object_is_saved() {
    use zomboid_engine::zombie::iso::chunk_save::ObjectSave;
    use zomboid_engine::zombie::iso::iso_object::{IsoObject, IsoThumpable, ObjectKind};
    use zomboid_engine::zombie::lua::building::PlacedObject;
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
    let Some((root, save)) = new_world("persist-built") else {
        return;
    };
    let mut scene = load(&root, &save);
    let name = "carpentry_01_19";
    let crate_of = |health: i32| {
        let kind = ObjectKind::IsoThumpable(Box::new(IsoThumpable {
            is_thumpable: true,
            health,
            max_health: 500,
            ..IsoThumpable::default()
        }));
        let mut object = IsoObject::new(kind, None);
        object.special = true;
        object.save = Some(Box::new(ObjectSave {
            containers: vec![ItemContainer {
                r#type: "crate".into(),
                capacity: 50,
                explored: true,
                ..ItemContainer::default()
            }],
            ..ObjectSave::default()
        }));
        Box::new(PlacedObject {
            object,
            sprite: Some(name.into()),
            // a thumpable's closed and open sprites are resolved by their own handles, none here
            others: Vec::new(),
        })
    };
    let ground = (PLAYER.0 as i32, PLAYER.1 as i32, 0);
    // above the houses: no square there yet
    let air = (ground.0, ground.1, 5);
    assert!(scene.square(air).is_none());
    let before = scene.square(ground).expect("the ground").objects.len();
    for (at, index) in [(ground, before), (ground, before + 1), (air, 0)] {
        let object = crate_of(100);
        let add = R::AddObject { at, index, object };
        scene.set_object_unrebuilt(&add).expect("added");
    }
    let (at, index) = (ground, before);
    let object = crate_of(321);
    let set = R::SetObject { at, index, object };
    scene.set_object_unrebuilt(&set).expect("changed");
    let index = before + 1;
    scene
        .set_object_unrebuilt(&R::RemoveObject { at, index })
        .expect("taken away");
    assert!(scene.save_changed_chunks(true).expect("save") > 0);
    let state = |scene: &Scene, at| {
        let all = &scene.square(at).expect("the square").objects;
        let of = |o: &IsoObject| match &o.kind {
            ObjectKind::IsoThumpable(t) => {
                let c = &o.save.as_ref().expect("its save").containers;
                Some((t.health, t.max_health, o.special, c.len(), c[0].capacity))
            }
            _ => None,
        };
        all.iter().filter_map(of).collect::<Vec<_>>()
    };
    for scene in [scene, load(&root, &save)] {
        assert_eq!(state(&scene, ground), [(321, 500, true, 1, 50)]);
        assert_eq!(state(&scene, air), [(100, 500, true, 1, 50)]);
        assert_eq!(scene.square(ground).expect("it").objects.len(), before + 1);
    }
    remove(&save);
}

/// A continued game's worker fills no chunk, but the corpses there have their loot when they are looked into.
#[test]
fn a_continued_game_gives_a_corpse_its_loot() {
    use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;
    let Some((root, save)) = new_world("continued-corpse") else {
        return;
    };
    let new_world = NewWorld {
        sandbox: SandboxOptions::new(),
        clock: GameTime::default(),
        cache_dir: save.to_string_lossy().into_owned(),
    };
    let (own, at) = (save.clone(), PLAYER);
    let mut worker = AsyncWorldStreamer::spawn_new_world(
        root.clone(),
        own,
        at,
        2,
        false,
        None,
        None,
        None,
        new_world,
    )
    .expect("worker");
    let square = (at.0 as i32, at.1 as i32, 0);
    let chunk = (square.0.div_euclid(8), square.1.div_euclid(8));
    for i in 0..8 {
        let body = dead(i);
        let place = body.place();
        worker
            .add_corpse(scene::corpses::CorpseDrop {
                deposited: false,
                at: square,
                body,
                garments: Vec::new(),
                carried: Vec::new(),
                seed: 1,
            })
            .expect("a corpse");
        let look = WorldRequest::FillCorpse { at: square, place };
        worker.set_object(look).expect("a look into it");
    }
    let mut scene =
        scene::load_streaming_mirror(&root, Some(&save), at.0, at.1, 2, false, None, None, None)
            .expect("mirror");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let explored = |scene: &Scene| {
        let all = scene.corpses(chunk).filter_map(|b| b.container.as_ref());
        let all: Vec<_> = all.filter(|c| c.explored).map(|c| c.items.len()).collect();
        all
    };
    while explored(&scene).len() < 8 {
        assert!(std::time::Instant::now() < deadline, "no answer");
        for c in worker.poll() {
            match c {
                Completion::Prepared(s) => drop(scene.accept_stream_snapshot(s).expect("snapshot")),
                Completion::Failed(e) => panic!("{e}"),
                _ => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(explored(&scene).iter().sum::<usize>() > 0, "all are empty");
    assert!(containers(&scene).is_empty(), "its chunks are left alone");
    drop(worker);
    remove(&save);
}
