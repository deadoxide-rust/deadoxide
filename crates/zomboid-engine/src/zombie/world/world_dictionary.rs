//! zombie.world.WorldDictionary: a world's registry, made or read, over the loaded scripts.

use std::path::Path;

use super::dictionary_data::{DictionaryData, LoadInfo};
use super::version_hash::VersionHash;
use super::world_dictionary_logger::{self, Info, WorldDictionaryLogger};
use crate::zombie::erosion::erosion_regions::ErosionRegions;
use crate::zombie::erosion::season::erosion_ice_queen::ErosionIceQueen;
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::scripting::script_manager::ScriptManager;

/// zombie.world.WorldDictionary.collectObjectNames: visit ErosionRegions.regions and each
/// category's `getObjectNames` in region and category order, retaining the first occurrence.
pub fn collect_erosion_object_names() -> Vec<String> {
    let mut sprites = IsoSpriteManager::new();
    let mut ice_queen = ErosionIceQueen::default();
    let mut erosion = ErosionRegions::default();
    erosion.init(&mut sprites, &mut ice_queen);
    let mut names = Vec::new();
    for region in &erosion.regions {
        for category in &region.categories {
            for name in category.object_names() {
                if !names.iter().any(|known| known == name) {
                    names.push(name.to_string());
                }
            }
        }
    }
    names
}

fn write_bin(save_dir: &Path, data: &DictionaryData) -> Result<(), String> {
    std::fs::create_dir_all(save_dir).map_err(|e| e.to_string())?;
    let temp = save_dir.join("WorldDictionary.tmp");
    std::fs::write(&temp, data.save_to_byte_buffer()?).map_err(|e| e.to_string())?;
    std::fs::copy(&temp, save_dir.join("WorldDictionary.bin")).map_err(|e| e.to_string())?;
    std::fs::remove_file(&temp).map_err(|e| e.to_string())
}

/// zombie.world.WorldDictionary.init without the StringDictionary and ScriptsDictionary registers: the item and entity
/// load lists and ErosionRegions' object names, saved as `WorldDictionary.bin`. The dictionaryscripts oracle's
/// partial (115,385-byte) measurement; `init` is the whole one.
pub fn init_new_game_scripts(
    save_dir: &Path,
    scripts: &ScriptManager,
) -> Result<DictionaryData, String> {
    let mut data = DictionaryData::new_empty();
    register_vanilla_items(&mut data, scripts)?;
    data.register_entity_load_list(&scripts.entity_parse_order)?;
    data.register_object_name_load_list(&collect_erosion_object_names());
    write_bin(save_dir, &data)?;
    Ok(data)
}

/// A script register's entries: (full type, version hash).
type ScriptVersions = Vec<(String, i64)>;

/// zombie.scripting.entity.components.spriteconfig.SpriteConfigScript.OnScriptsLoaded and SpriteOverlayConfigScript.
/// OnScriptsLoaded (`ScriptsDictionary.registerScript`) for every loaded entity script in `getAllGameEntities` order,
/// then `ScriptRegister.getVersionHash` of each: (SpriteConfigs, SpriteOverlayConfigs) as (full type, version).
fn script_register_lists(scripts: &ScriptManager) -> (ScriptVersions, ScriptVersions) {
    let mut sprite_configs = Vec::new();
    let mut overlay_configs = Vec::new();
    for entity in &scripts.entities {
        let full_type = format!("{}.{}", entity.module, entity.name);
        if let Some(config) = &entity.sprite_config {
            let mut hash = VersionHash::default();
            config.get_version(&entity.name, &mut hash);
            sprite_configs.push((full_type.clone(), hash.get_hash()));
        }
        if let Some(config) = &entity.sprite_overlay_config {
            let mut hash = VersionHash::default();
            config.get_version(&entity.name, &mut hash);
            overlay_configs.push((full_type, hash.get_hash()));
        }
    }
    (sprite_configs, overlay_configs)
}

/// The world WorldDictionary.init runs for, and the clock it reads (parameters: the simulation core has none).
pub struct InitWorld<'a> {
    pub save_dir: &'a Path,
    /// Core.gameSaveWorld
    pub save_world: &'a str,
    /// `yyyy/MM/dd HH:mm:ss`
    pub time: &'a str,
    /// Instant.now().getEpochSecond(), the name of a backup
    pub epoch_second: i64,
}

/// zombie.world.WorldDictionary.init: the save's `WorldDictionary.bin`, or a blank one, over the loaded scripts: what they
/// have and it has not gets the next ids, what it has and they have not is marked removed and keeps its id. The result
/// is written back (`WorldDictionaryReadable.lua`, `WorldDictionary.bin`) and what changed appended to
/// `WorldDictionaryLog.lua`. While it works the save has a copy of the file it came with; an error leaves that and the
/// other files in `WD_ERROR_<time>` and the world does not load.
/// NOT PORTED: the original refuses a loaded world without the file; here it gets a new one.
/// PLACEHOLDER: the `Generic` string register is filled by XuiManager.GetAllLayouts and FluidFilterScript, neither of
/// which is ported; the original's own full init, run over the installed scripts, leaves it empty (measured by the
/// dictionaryscripts oracle). The `ContextMenuConfigs` register is empty there too, as no script registers into it.
pub fn init(world: &InitWorld, scripts: &ScriptManager) -> Result<DictionaryData, String> {
    let save_dir = world.save_dir;
    std::fs::create_dir_all(save_dir).map_err(|e| e.to_string())?;
    let object_names = collect_erosion_object_names();
    let mut log = WorldDictionaryLogger::default();
    let mut backup = None;
    let mut info = None;
    let mut run = || -> Result<DictionaryData, String> {
        let file = save_dir.join("WorldDictionary.bin");
        // backupCurrentDataSet
        if file.exists() {
            let path = save_dir.join(format!("WorldDictionary_{}.bak", world.epoch_second));
            std::fs::copy(&file, &path).map_err(|e| e.to_string())?;
            backup = Some(path);
        }
        // load
        let mut data = if file.exists() {
            let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
            DictionaryData::load_from_byte_buffer(&bytes)
                .map_err(|e| format!("Error loading WorldDictionary. {e}"))?
        } else {
            DictionaryData::new_empty()
        };
        let info = info.insert(Info {
            time_stamp: world.time,
            save_world: world.save_world,
            world_version: 253,
            has_errored: false,
            mods: Vec::new(),
        });
        let mods = [script_mods(scripts, true), script_mods(scripts, false)];
        let load_list = |names, i: usize| load_list(names, &mods[i]);
        data.parse_info_load_list(true, &load_list(&scripts.item_parse_order, 0), &mut log)?;
        data.parse_info_load_list(false, &load_list(&scripts.entity_parse_order, 1), &mut log)?;
        let (items, entities) = (scripts.item_index(), scripts.entity_index());
        let find_script = |item: bool, full_type: &str| {
            let index = if item { &items } else { &entities };
            scripts.specific_script(index, full_type)
        };
        data.parse_current_info_set(&find_script, &mut log)?;
        data.parse_object_name_load_list(&object_names, &mut log);
        // StringDictionary.parseRegisters, ScriptsDictionary.parseRegisters
        data.parse_string_load_list("Generic", &[], &mut log)?;
        let (sprite_configs, overlay_configs) = script_register_lists(scripts);
        data.parse_script_load_list("SpriteConfigs", &sprite_configs, &mut log)?;
        data.parse_script_load_list("SpriteOverlayConfigs", &overlay_configs, &mut log)?;
        data.parse_script_load_list("ContextMenuConfigs", &[], &mut log)?;
        info.mods = data.get_dictionary_mods();
        std::fs::write(
            save_dir.join("WorldDictionaryReadable.lua"),
            data.save_as_text(),
        )
        .map_err(|e| format!("Error saving WorldDictionary as text. {e}"))?;
        write_bin(save_dir, &data).map_err(|e| format!("Error saving WorldDictionary. {e}"))?;
        Ok(data)
    };
    let result = run();
    match (&result, &backup) {
        // deleteBackupCurrentDataSet: File.delete, whose failure is not looked at
        (Ok(_), Some(path)) => drop(std::fs::remove_file(path)),
        (Ok(_), None) => {}
        (Err(_), _) => {
            if let Some(info) = &mut info {
                info.has_errored = true;
            }
            create_error_backups(world, backup.as_deref());
        }
    }
    let text = log.text(world.time, info.as_ref());
    if let Some(text) = text {
        let file = save_dir.join("WorldDictionaryLog.lua");
        // the original prints this one's exception and goes on
        if let Err(e) = world_dictionary_logger::append_log(&file, &text) {
            eprintln!("WorldDictionaryLogger.saveLog: {e}");
        }
    }
    result.map_err(|e| {
        format!("WorldDictionary: Cannot load world due to WorldDictionary error. {e}")
    })
}

/// zombie.world.DictionaryData.createErrorBackups: `WD_ERROR_<time>` with the copy made before the init and the three
/// files as the error left them. A copy that fails ends it, as the original's exception does.
fn create_error_backups(world: &InitWorld, backup: Option<&Path>) {
    let folder = world
        .save_dir
        .join(format!("WD_ERROR_{}", world.epoch_second));
    if !folder.exists() && std::fs::create_dir(&folder).is_err() {
        return;
    }
    let file = |name: &str| (world.save_dir.join(name), folder.join(name));
    let mut copies = Vec::new();
    copies.extend(backup.map(|b| (b.to_path_buf(), folder.join("WorldDictionary_backup.bin"))));
    copies.push(file("WorldDictionaryLog.lua"));
    copies.push(file("WorldDictionaryReadable.lua"));
    copies.push(file("WorldDictionary.bin"));
    for (from, to) in copies {
        if from.exists() && std::fs::copy(from, to).is_err() {
            return;
        }
    }
}

/// zombie.world.WorldDictionary.init: initialize a new dictionary with empty script, object-name and XUI load lists,
/// then use DictionaryData.save's temporary-file, copy and delete sequence. This entry point covers the headless
/// empty-input probe only; the installed script and erosion lists are handled by `init_new_game_scripts`.
pub fn init_new_game_empty(save_dir: &Path) -> Result<DictionaryData, String> {
    std::fs::create_dir_all(save_dir).map_err(|e| e.to_string())?;
    let data = DictionaryData::new_empty();
    std::fs::write(
        save_dir.join("WorldDictionaryReadable.lua"),
        empty_readable_text(),
    )
    .map_err(|e| e.to_string())?;
    let bytes = data.save_to_byte_buffer()?;
    let temp = save_dir.join("WorldDictionary.tmp");
    let final_path = save_dir.join("WorldDictionary.bin");
    std::fs::write(&temp, bytes).map_err(|e| e.to_string())?;
    std::fs::copy(&temp, &final_path).map_err(|e| e.to_string())?;
    std::fs::remove_file(&temp).map_err(|e| e.to_string())?;
    Ok(data)
}

/// zombie.world.DictionaryData.saveAsText with empty maps, followed by StringDictionary.saveAsText and
/// ScriptsDictionary.saveAsText with their empty registers.
fn empty_readable_text() -> String {
    let eol = crate::java::line_separator();
    [
        "--[[ ---- ITEMS ---- --]]",
        "items = {",
        "}",
        "",
        "--[[ ---- ENTITIES ---- --]]",
        "entities = {",
        "}",
        "",
        "--[[ ---- OBJECTS ---- --]]",
        "objects = {",
        "}",
        "",
        "--[[ ---- SPRITES ---- --]]",
        "sprites = {",
        "}",
        "",
        "--[[ ---- STRINGS ---- --]]",
        "strings = {",
        "\tGeneric = {",
        "\t},",
        "}",
        "",
        "}",
        "--[[ ---- SCRIPTS ---- --]]",
        "scripts = {",
        "\tSpriteConfigs = {",
        "\t},",
        "\tSpriteOverlayConfigs = {",
        "\t},",
        "\tContextMenuConfigs = {",
        "\t},",
        "}",
        "",
    ]
    .join(eol)
}

/// The items' half of WorldDictionary.init, unlogged: ScriptManager.Load's item load list over `data`.
pub fn register_vanilla_items(
    data: &mut DictionaryData,
    scripts: &ScriptManager,
) -> Result<(), String> {
    let mods = script_mods(scripts, true);
    let entries = load_list(&scripts.item_parse_order, &mods);
    data.parse_info_load_list(true, &entries, &mut Default::default())
}

/// The scripts a loaded mod has a body of, by full type: the mod of the last one, whether one is the game's own, and the
/// ids that went before (`info.modOverrides`). Empty with no mod loaded.
type ScriptMods = std::collections::HashMap<String, (String, bool, Vec<String>)>;

/// zombie.world.WorldDictionary.onLoadItem / onLoadEntity for the item or entity scripts with a mod's body, run once per
/// body found.
fn script_mods(scripts: &ScriptManager, item: bool) -> ScriptMods {
    let tag = if item { "item" } else { "entity" };
    let mut out = ScriptMods::new();
    for module in &scripts.module_list {
        for ((_, name), ids) in module.body_mods.iter().filter(|(k, _)| k.0 == tag) {
            let mut overrides: Vec<String> = Vec::new();
            for two in ids.windows(2) {
                if two[0] != two[1] && !overrides.contains(&two[0]) {
                    overrides.push(two[0].clone());
                }
            }
            if let Some(last) = ids.last() {
                let vanilla = ids.iter().any(|id| id == "pz-vanilla");
                let full_type = format!("{}.{name}", module.name);
                out.insert(full_type, (last.clone(), vanilla, overrides));
            }
        }
    }
    out
}

/// WorldDictionary's load list after ScriptManager.Load, of the scripts in `names`.
fn load_list<'a>(names: &'a [String], mods: &'a ScriptMods) -> Vec<LoadInfo<'a>> {
    (names.iter())
        .map(|name| match mods.get(name) {
            None => LoadInfo::vanilla(name),
            Some((id, vanilla, overrides)) => LoadInfo {
                full_type: name,
                mod_id: id,
                obsolete: false,
                exists_as_vanilla: *vanilla,
                overrides,
            },
        })
        .collect()
}
