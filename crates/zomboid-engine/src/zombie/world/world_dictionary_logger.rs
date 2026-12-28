//! zombie.world.logger.WorldDictionaryLogger and zombie.world.logger.Log: what `WorldDictionary.init` does to a world's
//! dictionary, appended to the save folder's `WorldDictionaryLog.lua`.
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

use super::dictionary_data::{DictionaryInfo, DictionaryScriptInfo};

/// WorldDictionary.init's separator comment, the first log line.
const SEPARATOR: &str = "-------------------------------------------------------";

/// `WorldDictionaryLogger._logItems`, each as the text it will be saved as. `Log.Info` is not among them: its mods are
/// known only when the log is saved, and it is always the third (`text`).
#[derive(Default)]
pub struct WorldDictionaryLogger {
    entries: Vec<String>,
    /// An entry that is not `ignoreSaveCheck` (the comments and `Log.Info` are).
    changes: bool,
}

/// zombie.world.logger.Log.Info
pub struct Info<'a> {
    pub time_stamp: &'a str,
    pub save_world: &'a str,
    pub world_version: i32,
    pub has_errored: bool,
    pub mods: Vec<String>,
}

impl WorldDictionaryLogger {
    fn log(&mut self, entry: String) {
        self.entries.push(entry);
        self.changes = true;
    }

    /// WorldDictionaryLogger.log(String), a Log.Comment.
    pub fn comment(&mut self, msg: &str) {
        self.entries.push(format!("-- {msg}"));
    }

    /// Log.BaseItemLog's line: `kind` with the type tag, what comes before the item's own text, the text.
    fn item(&mut self, kind: &str, more: &str, info: &DictionaryInfo, item: bool) {
        let tag = if item { "item" } else { "entity" };
        self.log(format!(
            "{{ type = \"{kind}_{tag}\", {more}fulltype = \"{}\", registeryID = {}, existsVanilla = {}, isModded = {}, modID = \"{}\", obsolete = {}, removed = {}, isLoaded = {} }}",
            info.full_type,
            info.registry_id,
            info.exists_as_vanilla,
            info.is_modded,
            info.mod_id,
            info.obsolete,
            info.removed,
            info.is_loaded
        ));
    }

    /// zombie.world.logger.Log.RegisterItem
    pub fn register_item(&mut self, info: &DictionaryInfo, item: bool) {
        self.item("reg", "", info, item);
    }

    /// zombie.world.logger.Log.ReinstateItem
    pub fn reinstate_item(&mut self, info: &DictionaryInfo, item: bool) {
        self.item("reinstate", "", info, item);
    }

    /// zombie.world.logger.Log.ModIDChangedItem
    pub fn mod_id_changed_item(&mut self, info: &DictionaryInfo, item: bool, old_mod_id: &str) {
        self.item(
            "modchange",
            &format!("oldModID = \"{old_mod_id}\", "),
            info,
            item,
        );
    }

    /// zombie.world.logger.Log.ObsoleteItem
    pub fn obsolete_item(&mut self, info: &DictionaryInfo, item: bool) {
        self.item("obsolete", "", info, item);
    }

    /// zombie.world.logger.Log.RemovedItem
    pub fn removed_item(&mut self, info: &DictionaryInfo, item: bool, script_missing: bool) {
        self.item(
            "removed",
            &format!("scriptMissing = {script_missing}, "),
            info,
            item,
        );
    }

    /// zombie.world.logger.Log.RegisterObject
    pub fn register_object(&mut self, object_name: &str, id: i8) {
        self.log(format!(
            "{{ type = \"reg_obj\", id = {id}, obj = \"{object_name}\" }}"
        ));
    }

    /// zombie.world.logger.Log.RegisterString
    pub fn register_string(&mut self, register: &str, string: &str, id: i16) {
        self.log(format!(
            "{{ type = \"reg_str\", register = {register}, id = {id}, value = \"{string}\" }}"
        ));
    }

    /// zombie.world.logger.Log.RegisterScript
    pub fn register_script(&mut self, info: &DictionaryScriptInfo) {
        self.log(format!(
            "{{ type = \"reg_script\", {} }}",
            script_string(info)
        ));
    }

    /// zombie.world.logger.Log.VersionChangedScript
    pub fn version_changed_script(&mut self, info: &DictionaryScriptInfo, old_version: i64) {
        self.log(format!(
            "{{ type = \"script_version\", old_version = {old_version},{} }}",
            script_string(info)
        ));
    }

    /// What WorldDictionaryLogger.saveLog writes: `log = log or {}; table.insert(log, { ... })` with the two comments
    /// WorldDictionary.init starts with, the Info record (None: the init failed before it), then the entries. None:
    /// nothing changed, nothing is written.
    pub fn text(&self, time: &str, info: Option<&Info>) -> Option<String> {
        if !self.changes {
            return None;
        }
        let eol = crate::java::line_separator();
        let mut out = String::new();
        let _ = write!(out, "log = log or {{}};{eol}table.insert(log, {{{eol}");
        let _ = write!(out, "\t-- {SEPARATOR}{eol}\t-- Time: {time}{eol}");
        if let Some(info) = info {
            let _ = write!(out, "\t{{{eol}\t\ttype = \"info\",{eol}");
            let _ = write!(out, "\t\ttimeStamp = \"{}\",{eol}", info.time_stamp);
            let _ = write!(out, "\t\tsaveWorld = \"{}\",{eol}", info.save_world);
            let _ = write!(out, "\t\tworldVersion = {},{eol}", info.world_version);
            let _ = write!(out, "\t\thasErrored = {},{eol}", info.has_errored);
            let _ = write!(out, "\t\titemMods = {{{eol}");
            for m in &info.mods {
                let _ = write!(out, "\t\t\t\"{m}\",{eol}");
            }
            let _ = write!(out, "\t\t}},{eol}\t}},{eol}");
        }
        for entry in &self.entries {
            let _ = write!(out, "\t{entry}{eol}");
        }
        let _ = write!(out, "}};{eol}");
        Some(out)
    }
}

/// Log.BaseScriptLog.getScriptString
fn script_string(info: &DictionaryScriptInfo) -> String {
    format!(
        "name = \"{}\", registeryID = {}, version = {}, isLoaded = {}",
        info.name, info.registry_id, info.version, info.is_loaded
    )
}

/// zombie.world.logger.WorldDictionaryLogger.saveLog: `new FileWriter(f, true)`, so the text is appended.
pub fn append_log(path: &Path, text: &str) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())
}
