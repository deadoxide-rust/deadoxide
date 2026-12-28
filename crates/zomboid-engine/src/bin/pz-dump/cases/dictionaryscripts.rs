//! pz-dump dictionaryscripts: register the original game's loaded vanilla item scripts, then the whole init.

use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
use zomboid_engine::zombie::world::world_dictionary::{
    collect_erosion_object_names, init, init_new_game_scripts, InitWorld,
};

fn dictionaryscripts(root: &Path, scratch: &Path) -> Result<String, String> {
    let scripts = ScriptManager::load(root)?;
    let item_by_name: std::collections::HashMap<_, _> = scripts
        .items
        .iter()
        .map(|item| (item.full_name(), item))
        .collect();
    let entries: Vec<_> = scripts
        .item_parse_order
        .iter()
        .filter_map(|name| {
            item_by_name
                .get(name)
                .map(|_| (name.as_str(), "pz-vanilla", false))
        })
        .collect();
    let mut dictionary = DictionaryData::new_empty();
    dictionary.register_item_load_list(&entries)?;
    let bytes = dictionary.save_to_byte_buffer()?;
    let mut out = format!("dictionary scripts {} {} ", entries.len(), bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    dictionary.register_entity_load_list(&scripts.entity_parse_order)?;
    let bytes = dictionary.save_to_byte_buffer()?;
    let _ = write!(
        out,
        "dictionary entities {} {} ",
        scripts.entity_parse_order.len(),
        bytes.len()
    );
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let names = collect_erosion_object_names();
    let mut object_dictionary = DictionaryData::new_empty();
    object_dictionary.register_object_name_load_list(&names);
    let bytes = object_dictionary.save_to_byte_buffer()?;
    let _ = write!(out, "dictionary objects {} {} ", names.len(), bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let save_dir = scratch.join("rust-dictionary");
    let _ = init_new_game_scripts(&save_dir, &scripts)?;
    let bytes = std::fs::read(save_dir.join("WorldDictionary.bin")).map_err(|e| e.to_string())?;
    let _ = write!(out, "dictionary combined {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    // The whole init: registers, readable text and log. The log's wall-clock times are "T" (the probe normalizes the
    // original's the same way before hashing).
    let full_dir = scratch.join("rust-dictionary-full");
    let world = InitWorld {
        save_dir: &full_dir,
        save_world: "dictionary-scripts",
        time: "T",
        epoch_second: 0,
    };
    // a folder of an earlier run has its dictionary: the init is a new world's
    let _ = std::fs::remove_dir_all(&full_dir);
    let _ = init(&world, &scripts)?;
    let bytes = std::fs::read(full_dir.join("WorldDictionary.bin")).map_err(|e| e.to_string())?;
    let _ = write!(out, "dictionary full {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    for name in ["WorldDictionaryReadable.lua", "WorldDictionaryLog.lua"] {
        let text = std::fs::read(full_dir.join(name)).map_err(|e| e.to_string())?;
        let _ = write!(out, "{name} {} ", text.len());
        for byte in Sha256::digest(&text) {
            let _ = write!(out, "{byte:02x}");
        }
        out.push('\n');
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("dictionaryscripts") if a.len() == 4 => {
            dictionaryscripts(Path::new(&a[2]), Path::new(&a[3]))
        }
        _ => return None,
    })
}
