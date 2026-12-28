//! A continued game (`--persist-worldgen` over a save the original wrote): what the player builds, loots, takes away and
//! drops is there when the world is loaded again, the chunks nothing changed keep their files, and so does a chunk the
//! port cannot write back whole, which then refuses changes.
//!
//! Needs the game install and the save `2026-11-28_18-31-51` in `profile/Saves/Sandbox`; skipped without it. Only a copy
//! of it is written: in a temporary folder, or in the new folder `PZ_CONTINUED_OUT` names, which stays for the oracle
//! case `continuedsave`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use zomboid_engine::zombie::inventory::item_container::ItemContainer;
use zomboid_engine::zombie::iso::chunk_save::{ClassSave, ObjectSave, WorldInventorySave};
use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
use zomboid_engine::zombie::iso::iso_object::{IsoObject, IsoThumpable, ObjectKind};
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::SpriteRef;
use zomboid_engine::zombie::lua::building::PlacedObject;
use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
use zomboid_engine::zombie::radio::media::recorded_media::RecordedMedia;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
use zomboid_scene::scene::{self, Scene};

/// The save's player, in the kitchen of a house.
const PLAYER: (i32, i32, i32) = (8036, 11561, 0);
type At = (i32, i32, i32);

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("folder");
    for e in std::fs::read_dir(from).expect("save").flatten() {
        let (from, to) = (e.path(), to.join(e.file_name()));
        if from.is_dir() {
            copy(&from, &to);
        } else {
            std::fs::copy(from, to).expect("copy");
        }
    }
}

/// The game folder and a copy of the save at `to`; `None` without the install or the save.
fn continued(to: &Path) -> Option<PathBuf> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.join("../../..");
    let source = manifest.join("../../profile/Saves/Sandbox/2026-11-28_18-31-51");
    if !root.join("media").is_dir() || !source.is_dir() {
        eprintln!("skipped: no game install or save");
        return None;
    }
    assert!(!to.exists(), "{} is there already", to.display());
    copy(&source, to);
    Some(root)
}

fn temporary(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("zomboid-{name}-{}", std::process::id()))
}

fn load(root: &Path, save: &Path) -> Scene {
    let (x, y) = (PLAYER.0 as f32 + 0.5, PLAYER.1 as f32 + 0.5);
    scene::load_streaming_with_metadata(root, Some(save), x, y, 2, true, None, None).expect("world")
}

fn chunk_of(at: At) -> (i32, i32) {
    (at.0.div_euclid(8), at.1.div_euclid(8))
}

fn chunk_file(save: &Path, (wx, wy): (i32, i32)) -> PathBuf {
    save.join(format!("map/{wx}/{wy}.bin"))
}

/// Every file under `map` with its bytes.
fn chunk_files(save: &Path) -> BTreeMap<(i32, i32), Vec<u8>> {
    let mut found = BTreeMap::new();
    let number = |p: &Path| -> i32 {
        let stem = p.file_stem().and_then(|n| n.to_str()).expect("name");
        stem.parse().expect("number")
    };
    for x in std::fs::read_dir(save.join("map")).expect("map").flatten() {
        for y in std::fs::read_dir(x.path()).expect("column").flatten() {
            let bytes = std::fs::read(y.path()).expect("chunk");
            found.insert((number(&x.path()), number(&y.path())), bytes);
        }
    }
    found
}

fn squares(scene: &Scene) -> impl Iterator<Item = &IsoGridSquare> {
    let chunks = &scene.state.as_ref().expect("state").chunks;
    chunks.iter().flat_map(|c| {
        (c.get_min_level()..=c.get_max_level())
            .flat_map(|z| c.get_squares_for_level(z).iter().flatten().map(|q| &**q))
    })
}

/// (square, object, container) -> the ids of what is in it, over the loaded chunks.
fn containers(scene: &Scene) -> BTreeMap<(At, usize, usize), Vec<i32>> {
    let mut found = BTreeMap::new();
    for q in squares(scene) {
        for (i, o) in q.objects.iter().enumerate() {
            for (n, c) in o.save.iter().flat_map(|s| &s.containers).enumerate() {
                let ids = c.items.iter().map(|i| i.id).collect();
                found.insert(((q.x, q.y, q.z), i, n), ids);
            }
        }
    }
    found
}

/// The class of every object of the loaded chunks, by square.
fn objects(scene: &Scene) -> BTreeMap<At, Vec<&'static str>> {
    squares(scene)
        .filter(|q| !q.objects.is_empty())
        .map(|q| {
            let names = q.objects.iter().map(|o| o.kind.class_name()).collect();
            ((q.x, q.y, q.z), names)
        })
        .collect()
}

fn floor_items(scene: &Scene, at: At) -> Vec<(i32, String)> {
    let square = scene.square(at).expect("the square");
    let item = |o: &IsoObject| match &o.save.as_ref()?.class {
        ClassSave::WorldInventory(w) => w.item.as_ref().map(|i| (i.id, i.full_type.clone())),
        _ => None,
    };
    square.objects.iter().filter_map(item).collect()
}

fn built_crate() -> Box<PlacedObject> {
    let name = "carpentry_01_19";
    let kind = ObjectKind::IsoThumpable(Box::new(IsoThumpable {
        is_thumpable: true,
        health: 321,
        max_health: 500,
        // the place of the closed sprite, found by its name in `others`
        closed_sprite: Some(SpriteRef(0)),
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
        others: vec![Some(name.into())],
    })
}

#[test]
fn what_the_player_changes_in_a_continued_game_is_saved() {
    let out = std::env::var_os("PZ_CONTINUED_OUT").map(PathBuf::from);
    let save = out.clone().unwrap_or_else(|| temporary("continued"));
    let Some(root) = continued(&save) else {
        return;
    };
    let read = |p: PathBuf| std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let dictionary = DictionaryData::load_from_byte_buffer(&read(save.join("WorldDictionary.bin")))
        .expect("dictionary");
    let scripts = ScriptManager::load(&root).expect("scripts");
    let media = RecordedMedia::load(&read(save.join("recorded_media.bin"))).expect("media");
    let lua = read(root.join("media/lua/shared/RecordedMedia/recorded_media.lua"));
    let lua = String::from_utf8_lossy(&lua);
    let factory = InventoryItemFactory::new(&dictionary, &scripts, media, &lua);

    let files = chunk_files(&save);
    let mut scene = load(&root, &save);
    let resident: Vec<_> = squares(&scene).map(|q| chunk_of((q.x, q.y, q.z))).collect();
    assert!(resident.iter().all(|c| files.contains_key(c)), "all saved");

    // loot: the first thing of the fullest container goes to the ground at the player's feet
    let (at, index, number) = containers(&scene)
        .into_iter()
        .max_by_key(|(_, items)| items.len())
        .expect("a container")
        .0;
    let object = &scene.square(at).expect("its square").objects[index];
    let mut container = object.save.as_ref().expect("its save").containers[number].clone();
    assert!(container.items.len() > 2, "nothing to loot");
    let item = container.items.remove(0);
    let left: Vec<i32> = container.items.iter().map(|i| i.id).collect();
    let mut not_written = Vec::new();
    let (raw, _) = container
        .save_items(&factory, &mut not_written)
        .expect("container");
    assert!(not_written.is_empty(), "{not_written:?}");
    container.raw = raw;
    let taken = (item.id, item.full_type.clone());
    let container = Box::new(container);
    scene
        .set_object_unrebuilt(&R::Container {
            at,
            index,
            number,
            container,
        })
        .expect("looted");
    let dropped = ObjectSave {
        class: ClassSave::WorldInventory(Box::new(WorldInventorySave {
            xoff: 0.25,
            yoff: 0.75,
            zoff: 0.0,
            offset_x: 0.0,
            offset_y: 0.0,
            raw_item: item.raw.clone(),
            item: Some(item),
            drop_time: 12.5,
            ignore_remove_sandbox: false,
            extended_placement: false,
        })),
        ..ObjectSave::default()
    };
    scene
        .set_object_unrebuilt(&R::AddFloorItem {
            at: PLAYER,
            save: Box::new(dropped),
        })
        .expect("dropped");

    // building: a crate in the garden south of the house, and one over the houses, where no square was
    let garden = (PLAYER.0, PLAYER.1 + 6, 0);
    let air = (PLAYER.0, PLAYER.1, 5);
    assert!(scene.square(air).is_none());
    for at in [garden, air] {
        let index = scene.square(at).map_or(0, |q| q.objects.len());
        let object = built_crate();
        scene
            .set_object_unrebuilt(&R::AddObject { at, index, object })
            .expect("built");
    }
    // taking apart: the sofa of the living room
    let sofa = (8038, 11562, 0);
    let index = scene.square(sofa).expect("living room").objects.len() - 1;
    scene
        .set_object_unrebuilt(&R::RemoveObject { at: sofa, index })
        .expect("taken away");

    let (now_in, now_there) = (containers(&scene), objects(&scene));
    assert!(scene.save_changed_chunks(true).expect("save") > 0);
    assert_eq!(scene.save_changed_chunks(true).expect("save"), 0);
    drop(scene);

    let changed = [at, PLAYER, garden, air, sofa].map(chunk_of);
    let after = chunk_files(&save);
    assert!(after.keys().eq(files.keys()));
    for (chunk, bytes) in &after {
        let same = files[chunk] == *bytes;
        assert_eq!(same, !changed.contains(chunk), "{chunk:?}");
    }

    let again = load(&root, &save);
    assert_eq!(
        containers(&again)[&(at, index_of(&now_in, at), number)],
        left
    );
    assert_eq!(containers(&again), now_in);
    assert_eq!(objects(&again), now_there);
    assert!(floor_items(&again, PLAYER).contains(&taken));
    for at in [garden, air] {
        let last = scene_last(&again, at);
        let ObjectKind::IsoThumpable(t) = &last.kind else {
            panic!("not the crate: {}", last.kind.class_name());
        };
        assert_eq!((t.health, t.max_health), (321, 500));
        assert_eq!(last.save.as_ref().expect("save").containers[0].capacity, 50);
    }
    if out.is_none() {
        remove(&save);
    }
}

/// A crate built is in the save after the save made while the game runs, with nothing left for the one that ends it.
#[test]
fn a_change_is_saved_while_the_game_runs() {
    let save = temporary("hot");
    let Some(root) = continued(&save) else {
        return;
    };
    let files = chunk_files(&save);
    let mut scene = load(&root, &save);
    assert_eq!(scene.hot_save_chunks().expect("save"), 0);
    let at = (PLAYER.0, PLAYER.1 + 6, 0);
    let index = scene.square(at).map_or(0, |q| q.objects.len());
    let object = built_crate();
    scene
        .set_object_unrebuilt(&R::AddObject { at, index, object })
        .expect("built");
    assert_eq!(scene.hot_save_chunks().expect("save"), 1);
    assert_eq!(scene.hot_save_chunks().expect("save"), 0);
    drop(scene);
    for (chunk, bytes) in &chunk_files(&save) {
        assert_eq!(files[chunk] == *bytes, *chunk != chunk_of(at), "{chunk:?}");
    }
    let again = load(&root, &save);
    assert!(matches!(
        scene_last(&again, at).kind,
        ObjectKind::IsoThumpable(_)
    ));
    remove(&save);
}

/// The picture on the screen of the kitchen's television is loaded for the scene and writes no file
/// (IsoTelevision.load forgets it); that of a television out of the window waits for its chunk.
#[test]
fn a_television_shows_its_picture_and_writes_nothing() {
    let save = temporary("tv");
    let Some(root) = continued(&save) else {
        return;
    };
    let mut scene = load(&root, &save);
    assert_eq!(scene.hot_save_chunks().expect("save"), 0);
    let at = (PLAYER.0 + 1, PLAYER.1 - 2, 0);
    let square = scene.square(at).expect("kitchen");
    let is_tv = |o: &IsoObject| matches!(o.kind, ObjectKind::IsoTelevision);
    let index = square.objects.iter().position(is_tv).expect("television");
    let name = "appliances_television_01_24";
    let shows = |at, index| R::Overlay {
        at,
        index,
        name: Some(name.into()),
    };
    assert!(!scene.atlas.sprites.contains_key(name));
    scene
        .set_object_unrebuilt(&shows(at, index))
        .expect("the picture");
    assert!(scene.atlas.sprites.contains_key(name));
    let save_of = scene.square(at).expect("kitchen").objects[index]
        .save
        .as_ref();
    assert!(save_of.expect("save").overlay_sprite.is_some());
    assert_eq!(scene.hot_save_chunks().expect("save"), 0);
    let far = (PLAYER.0 + 300, PLAYER.1, 0);
    scene.set_object_unrebuilt(&shows(far, 0)).expect("waits");
    remove(&save);
}

/// A wall built in the garden: `isoregiondata` as the original wrote it for the same wall on the same save, captured in its
/// window (42.23, 2026-12-25: `IsoThumpable.new(cell, square, "carpentry_02_101", true, {})`, `AddSpecialObject`). Its
/// sha256 is over each file's name, a line feed and its bytes, in the names' order.
#[test]
fn a_built_wall_writes_the_regions_the_original_writes() {
    use sha2::{Digest, Sha256};
    let save = temporary("regions");
    let Some(root) = continued(&save) else {
        return;
    };
    let regions = save.join("isoregiondata");
    let _ = std::fs::remove_dir_all(&regions);
    let (x, y) = (PLAYER.0 as f32 + 0.5, PLAYER.1 as f32 + 0.5);
    let mut scene =
        scene::load_streaming_with_metadata(&root, Some(&save), x, y, 4, true, None, None)
            .expect("world");
    let at = (8030, 11554, 0);
    let name = "carpentry_02_101";
    let mut object = built_crate();
    object.sprite = Some(name.into());
    object.others = vec![Some(name.into())];
    let index = scene.square(at).expect("garden").objects.len();
    scene
        .set_object_unrebuilt(&R::AddObject { at, index, object })
        .expect("built");
    assert_eq!(scene.hot_save_chunks().expect("save"), 1);
    let mut names: Vec<_> = std::fs::read_dir(&regions)
        .expect("isoregiondata")
        .flatten()
        .map(|e| e.file_name().into_string().expect("name"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 50);
    let mut hash = Sha256::new();
    for name in &names {
        hash.update(name.as_bytes());
        hash.update(b"\n");
        hash.update(std::fs::read(regions.join(name)).expect("file"));
    }
    if let Ok(out) = std::env::var("PZ_REGIONS_OUT") {
        copy(&regions, Path::new(&out));
    }
    let golden = include_str!("../../../tests/golden/engine/isoregionwrite.windows.sha256");
    assert_eq!(format!("{:x}", hash.finalize()), golden.trim());
    remove(&save);
}

/// The object of the looted container: nothing before it on its square was taken away.
fn index_of(all: &BTreeMap<(At, usize, usize), Vec<i32>>, at: At) -> usize {
    all.keys().find(|k| k.0 == at).expect("the container").1
}

fn scene_last(scene: &Scene, at: At) -> &IsoObject {
    let square = scene.square(at).expect("the square");
    square.objects.last().expect("an object")
}

/// Another program (an antivirus) can hold a folder that was just deleted: not a failure of what is tested here.
fn remove(save: &Path) {
    if let Err(e) = std::fs::remove_dir_all(save) {
        eprintln!("left behind: {}: {e}", save.display());
    }
}

/// A chunk of an older version, a damaged one and one the port does not read stay as they are, byte for byte.
#[test]
fn a_chunk_the_port_cannot_write_back_keeps_its_file() {
    let save = temporary("kept");
    let Some(root) = continued(&save) else {
        return;
    };
    let own = chunk_of(PLAYER);
    let older = (own.0 - 1, own.1);
    let damaged = (own.0 + 1, own.1);
    let unknown = (own.0, own.1 - 1);
    let change = |chunk, edit: &dyn Fn(&mut Vec<u8>)| {
        let path = chunk_file(&save, chunk);
        let mut bytes = std::fs::read(&path).expect("chunk");
        edit(&mut bytes);
        std::fs::write(&path, bytes).expect("chunk");
    };
    // the version is the int after the debug flag
    change(older, &|b| b[1..5].copy_from_slice(&248_i32.to_be_bytes()));
    change(damaged, &|b| b.push(0));
    change(unknown, &|b| {
        b[1..5].copy_from_slice(&9999_i32.to_be_bytes())
    });
    let files = chunk_files(&save);

    let mut scene = load(&root, &save);
    let add = |(wx, wy): (i32, i32)| {
        let object = built_crate();
        let at = (wx * 8 + 4, wy * 8 + 4, 0);
        let index = 1;
        R::AddObject { at, index, object }
    };
    for chunk in [older, damaged, unknown] {
        let refused = scene.set_object_unrebuilt(&add(chunk));
        assert!(refused.is_err(), "{chunk:?}");
    }
    scene.set_object_unrebuilt(&add(own)).expect("built");
    assert!(scene.save_changed_chunks(true).expect("save") > 0);
    drop(scene);
    let after = chunk_files(&save);
    let differ: Vec<_> = after
        .iter()
        .filter(|(k, v)| files.get(k) != Some(v))
        .collect();
    assert_eq!(differ.iter().map(|d| *d.0).collect::<Vec<_>>(), [own]);
    remove(&save);
}

/// The session's Lua names the plants of farms that are further away than the scene's chunks.
#[test]
fn a_change_of_a_far_object_waits_for_its_chunk() {
    let save = temporary("waits");
    let Some(root) = continued(&save) else {
        return;
    };
    let mut scene = load(&root, &save);
    let near = (PLAYER.0 as f32 + 0.5, PLAYER.1 as f32 + 0.5);
    let far = (near.0 + 48.0, near.1);
    fn go(scene: &mut Scene, (x, y): (f32, f32)) {
        while scene.stream_around(x, y).expect("streamed").is_some() {}
    }
    go(&mut scene, far);
    let wanted = chunk_of((far.0 as i32, far.1 as i32, 0));
    let sprites = &scene.state.as_ref().expect("state").world.sprites;
    let (at, object) = squares(&scene)
        .filter(|q| chunk_of((q.x, q.y, q.z)) == wanted)
        .find_map(|q| {
            let o = q.objects.first()?;
            let mut o = o.clone();
            o.name = Some("a plant".into());
            let sprite = sprites.sprite(o.sprite?).name.clone();
            let object = PlacedObject {
                object: o,
                sprite,
                others: Vec::new(),
            };
            Some(((q.x, q.y, q.z), object))
        })
        .expect("an object");
    go(&mut scene, near);
    let change = R::SetObject {
        at,
        index: 0,
        object: Box::new(object),
    };
    scene.set_object(&change).expect("kept for later");
    let named = |scene: &Scene| {
        let mut all = squares(scene);
        all.any(|q| (q.x, q.y, q.z) == at && q.objects[0].name.as_deref() == Some("a plant"))
    };
    assert!(!named(&scene));
    go(&mut scene, far);
    assert!(named(&scene));
    drop(scene);
    std::fs::remove_dir_all(&save).expect("removed");
}
