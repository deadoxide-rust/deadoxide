//! pz-dump dictionarysaved: WorldDictionary.init over a save's own dictionary, and over copies of it that the scripts
//! do not match (pairs with DictionarySavedProbe.java).

use std::fmt::Write as _;
use std::path::Path;

use sha2::{Digest, Sha256};
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::world::dictionary_data::{
    DictionaryData, DictionaryInfo, DictionaryStringInfo,
};
use zomboid_engine::zombie::world::world_dictionary::{init, InitWorld};

fn sha(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn older(d: &mut DictionaryData) {
    d.items.retain(|id, _| id % 97 != 5);
    d.entities.retain(|id, _| id % 41 != 7);
    d.object_names.pop_last();
    for r in &mut d.script_registers {
        r.by_id.retain(|id, _| id % 13 != 3);
        for (id, info) in &mut r.by_id {
            if id % 17 == 2 {
                info.version += 1;
            }
        }
    }
}

fn add(d: &mut DictionaryData, item: bool, module: &str, name: &str, mod_id: &str, over: &[&str]) {
    let id = d.next_info_id;
    d.next_info_id += 1;
    let infos = if item { &mut d.items } else { &mut d.entities };
    let info = DictionaryInfo {
        registry_id: id,
        module_name: module.into(),
        name: name.into(),
        full_type: format!("{module}.{name}"),
        mod_id: mod_id.into(),
        is_modded: mod_id != "pz-vanilla",
        exists_as_vanilla: mod_id == "pz-vanilla",
        obsolete: false,
        removed: false,
        mod_overrides: (!over.is_empty()).then(|| over.iter().map(|s| s.to_string()).collect()),
        is_loaded: false,
        has_script: false,
    };
    infos.insert(id, info);
}

fn unknown(d: &mut DictionaryData) {
    for (id, info) in d.items.iter_mut().chain(&mut d.entities) {
        info.removed |= id % 50 == 1;
        info.obsolete |= id % 100 == 1;
        if id % 60 == 4 {
            info.mod_id = "other-mod".into();
            info.is_modded = true;
            info.mod_overrides = Some(vec!["pz-vanilla".into()]);
        }
    }
    add(d, true, "Base", "ZzGone", "pz-vanilla", &[]);
    add(d, true, "Base", "Zz.Gone", "pz-vanilla", &[]);
    add(d, true, "NoModule", "Axe", "my-mod", &["a", "b"]);
    add(d, false, "Base", "ZzGoneEntity", "é", &["my-mod"]);
    d.sprite_names.insert(3, "x".into());
    d.sprite_names.insert(70000, "y_é".into());
    d.next_sprite_name_id = 70001;
    let generic = &mut d.string_registers[0];
    generic.next_id = 1;
    generic.by_id.insert(
        0,
        DictionaryStringInfo {
            registry_id: 0,
            string: "Base.foo".into(),
            is_loaded: true,
        },
    );
}

/// Every file below `dir`, as "folder/name".
fn files(dir: &Path, prefix: &str, out: &mut Vec<String>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let name = format!("{prefix}{}", e.file_name().to_string_lossy());
        if e.path().is_dir() {
            files(&e.path(), &format!("{name}/"), out)?;
        } else {
            out.push(name);
        }
    }
    Ok(())
}

fn dictionarysaved(root: &Path, scratch: &Path, saved: &Path) -> Result<String, String> {
    let io = |e: std::io::Error| e.to_string();
    let scripts = ScriptManager::load(root)?;
    let saved = std::fs::read(saved).map_err(io)?;
    let dir = scratch.join("rust-dictionary-saved");
    let mut out = String::new();
    for name in ["same", "older", "unknown", "twice", "full", "cut"] {
        let mut d = DictionaryData::load_from_byte_buffer(&saved)?;
        if name == "older" || name == "full" {
            older(&mut d);
        }
        if name == "unknown" {
            unknown(&mut d);
        }
        if name == "twice" {
            // Base.Base.Axe finds the script Base.Axe, which has its id already
            add(&mut d, true, "Base", "Base.Axe", "my-mod", &[]);
        }
        if name == "full" {
            d.next_info_id = 32765;
        }
        let mut input = d.save_to_byte_buffer()?;
        if name == "cut" {
            input.truncate(5000);
        }
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(io)?;
        std::fs::write(dir.join("WorldDictionary.bin"), &input).map_err(io)?;
        let world = InitWorld {
            save_dir: &dir,
            save_world: "dictionary-saved",
            time: "T",
            epoch_second: 7,
        };
        let r = init(&world, &scripts);
        if let Err(e) = &r {
            eprintln!("{name}: {e}");
        }
        let (length, hash, threw) = (input.len(), sha(&input), r.is_err());
        let _ = writeln!(out, "case {name} {length} {hash} threw {threw}");
        if let Ok(log) = std::fs::read_to_string(dir.join("WorldDictionaryLog.lua")) {
            out.push_str(&log);
        }
        let mut names = Vec::new();
        files(&dir, "", &mut names).map_err(io)?;
        let mut lines = Vec::new();
        for file in names {
            let data = std::fs::read(dir.join(&file)).map_err(io)?;
            let file = file.replace("_7", "_T");
            lines.push(format!("{file} {} {}", data.len(), sha(&data)));
        }
        lines.sort();
        for line in lines {
            let _ = writeln!(out, "{line}");
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, saved] if case == "dictionarysaved" => Some(dictionarysaved(
            Path::new(root),
            Path::new(scratch),
            Path::new(saved),
        )),
        _ => None,
    }
}
