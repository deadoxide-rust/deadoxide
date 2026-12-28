//! Every vehicle row the real game wrote, loaded and saved again, is the same row.
use std::path::Path;
use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use zomboid_engine::zombie::iso::chunk_save::WORLD_VERSION;
use zomboid_engine::zombie::radio::media::recorded_media::RecordedMedia;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::vehicles::vehicles_db2::SqlStore;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;

#[test]
fn a_loaded_vehicle_saves_back_to_the_same_bytes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let saves = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profile/Saves253");
    let mut checked = 0;
    let modes = std::fs::read_dir(&saves).into_iter().flatten().flatten();
    for save in modes.flat_map(|m| std::fs::read_dir(m.path()).into_iter().flatten().flatten()) {
        let dir = save.path();
        if !dir.join("vehicles.db").exists() {
            continue;
        }
        let store = SqlStore::open(&dir.join("vehicles.db")).expect("vehicles.db");
        let scripts = ScriptManager::load(&root).expect("scripts");
        let dictionary = DictionaryData::load_from_byte_buffer(
            &std::fs::read(dir.join("WorldDictionary.bin")).expect("dictionary"),
        )
        .expect("dictionary");
        let media = std::fs::read(dir.join("recorded_media.bin")).expect("media");
        let lua = root.join("media/lua/shared/RecordedMedia/recorded_media.lua");
        let factory = InventoryItemFactory::new(
            &dictionary,
            &scripts,
            RecordedMedia::load(&media).expect("media"),
            &std::fs::read_to_string(lua).expect("media lua"),
        );
        for (wx, wy) in store.chunks().expect("chunks") {
            for row in store.load_chunk(wx, wy).expect("rows") {
                if row.world_version != WORLD_VERSION {
                    continue;
                }
                let vehicle = row.load_vehicle(&factory).expect("vehicle");
                let mut not_written = Vec::new();
                let bytes = vehicle.save(&factory, &mut not_written).expect("saved");
                assert_eq!(not_written, Vec::<String>::new(), "row {}", row.id);
                let at =
                    (0..bytes.len().max(row.bb.len())).find(|&i| bytes.get(i) != row.bb.get(i));
                let part = |b: &[u8], i: usize| {
                    let near = &b[i.saturating_sub(60).min(b.len())..(i + 60).min(b.len())];
                    near.escape_ascii().to_string()
                };
                if let Some(i) = at {
                    let (ours, original) = (part(&bytes, i), part(&row.bb, i));
                    panic!(
                        "row {} of {} at {i}:\n{ours}\n{original}",
                        row.id,
                        dir.display()
                    );
                }
                checked += 1;
            }
        }
    }
    println!("{checked} vehicles");
    if checked == 0 {
        eprintln!("skipped: no save of this version in profile/Saves253 (<mode>/<save>, written by 42.23)");
    }
}
