//! What the loaded mods add to the game folder, for the readers that take the game folder and not a
//! `ZomboidFileSystem`: the original asks its one `ZomboidFileSystem.instance` (`getModIDs`, `getString`,
//! `getAbsolutePath`), here every Lua state, model loader and world scene has its own, on several threads. The client's
//! startup publishes what `loadMods` left (`publish`); with no mod loaded there is nothing here and every reader works
//! from the game folder alone. The mods' folders are listed once, by `loadMod`.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::zombie::core::translator::Translator;
use crate::zombie::game_states::choose_game_info::ChooseGameInfo;
use crate::zombie::zomboid_file_system::{canonical_path, SharedFiles, ZomboidFileSystem};

/// The files one `loadMod` found in one folder of a mod (its common or its version folder), in the order listed.
#[derive(Clone, Debug, PartialEq)]
pub struct ModFolderFiles {
    pub mod_id: String,
    /// lower-case path relative to the folder ("media/lua/shared/foo.lua") and absolute path
    pub files: Vec<(String, String)>,
}

/// A loaded mod that `ChooseGameInfo.getAvailableModDetails` finds.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedMod {
    pub id: String,
    pub name: String,
    pub common_dir: String,
    pub version_dir: String,
}

/// The mods of the last `publish`.
#[derive(Default)]
pub struct LoadedMods {
    /// `getModIDs`' available ones, in load order
    pub mods: Vec<LoadedMod>,
    /// `getModIDs`
    pub ids: Vec<String>,
    /// `loadModPackFiles`: (pack name, file), in load order, each file once
    pub packs: Vec<(String, PathBuf)>,
    /// `loadModTileDefs`: (file, file number)
    pub tile_defs: Vec<(String, i32)>,
    /// The packs and tile files a mod names that are not there, for the log
    pub log: Vec<String>,
    folders: Arc<Vec<ModFolderFiles>>,
    /// relative path -> (index in `folders`, index in its `files`) of the last mod that has it
    owners: HashMap<String, (usize, usize)>,
    shared: Option<SharedFiles>,
}

/// The game folder (canonical, '/'-separated), the way a reader last wrote it, and its loaded mods; None: no mod is
/// loaded.
static LOADED: Mutex<Option<(String, PathBuf, Arc<LoadedMods>)>> = Mutex::new(None);

/// The mods loaded over a game folder (none: an empty value).
pub fn of(game_root: &Path) -> Arc<LoadedMods> {
    let mut held = LOADED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((base, seen, mods)) = held.as_mut() {
        // the disk is asked once for each way of writing the folder, not once a file
        if seen == game_root {
            return mods.clone();
        }
        if canonical_path(&game_root.to_string_lossy()).is_some_and(|c| c == *base) {
            *seen = game_root.to_path_buf();
            return mods.clone();
        }
    }
    Arc::default()
}

/// `path` for a reader that has the game's `media` folder: `relative` is under it.
pub fn media_path(media: &Path, relative: &str) -> PathBuf {
    let mods = media.parent().map(of).unwrap_or_default();
    match mods.file(&format!("media/{relative}")) {
        Some(p) => PathBuf::from(p),
        None => media.join(relative),
    }
}

/// zombie.ZomboidFileSystem.getDirectoryString("media/maps/<map>/"): the folder of the last loaded mod that has that
/// map, else the game's.
pub fn map_folder(media: &Path, map: &str) -> PathBuf {
    media_path(media, &format!("maps/{map}/"))
}

/// The file the game reads for `relative` ("media/..."): the last loaded mod's that has it, else the game folder's.
pub fn path(game_root: &Path, relative: &str) -> PathBuf {
    of(game_root).path(game_root, relative)
}

/// zombie.ZomboidFileSystem.loadModPackFiles up to the packs' loading (`GameWindow.LoadTexturePack` is the readers'), and
/// the state every other reader of the mods needs: called once `fs.load_mods` ran, before anything reads the game's
/// files through `of`.
pub fn publish(
    fs: &mut ZomboidFileSystem,
    cgi: &mut ChooseGameInfo,
    tr: &mut Translator,
) -> Arc<LoadedMods> {
    let ids = fs.get_mod_ids().to_vec();
    if ids.is_empty() {
        *LOADED.lock().unwrap_or_else(|p| p.into_inner()) = None;
        return Arc::default();
    }
    let folders = fs.mod_folder_files().clone();
    let mut owners = HashMap::new();
    for (i, folder) in folders.iter().enumerate() {
        for (j, (rel, _)) in folder.files.iter().enumerate() {
            owners.insert(rel.clone(), (i, j));
        }
    }
    let mut out = LoadedMods {
        ids: ids.clone(),
        folders,
        owners,
        ..LoadedMods::default()
    };
    for id in &ids {
        let Some(m) = cgi.get_available_mod_details(fs, tr, id) else {
            continue;
        };
        let info = fs.mod_info(m);
        for pack in info.get_packs() {
            let rel = format!("media/texturepacks/{}.pack", pack.name);
            let Some(file) = fs.get_absolute_path(&rel.to_lowercase()) else {
                out.log.push(format!(
                    "pack file \"{}\" needed by {id} not found",
                    pack.name
                ));
                continue;
            };
            let file = PathBuf::from(file);
            if !out.packs.iter().any(|(_, p)| *p == file) {
                out.packs.push((pack.name.clone(), file));
            }
        }
        out.mods.push(LoadedMod {
            id: id.clone(),
            name: info.get_name().to_string(),
            common_dir: info.get_common_dir().to_string(),
            version_dir: info.get_version_dir().to_string(),
        });
    }
    let mut log = Vec::new();
    out.tile_defs = fs.mod_tile_defs(cgi, tr, &mut log);
    out.log.extend(log);
    out.shared = Some(fs.shared_files());
    let out = Arc::new(out);
    let base = fs.base().to_string_lossy().into_owned();
    *LOADED.lock().unwrap_or_else(|p| p.into_inner()) =
        Some((base.clone(), PathBuf::from(base), out.clone()));
    out
}

impl LoadedMods {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    fn owner(&self, relative: &str) -> Option<(usize, usize)> {
        if self.owners.is_empty() {
            return None;
        }
        let key = relative.replace('\\', "/").to_lowercase();
        self.owners.get(&key).copied()
    }

    /// The absolute path of the last loaded mod's file of that relative path (any letter case).
    pub fn file(&self, relative: &str) -> Option<&str> {
        let (i, j) = self.owner(relative)?;
        Some(&self.folders[i].files[j].1)
    }

    /// `file`, or the game folder's of that path.
    pub fn path(&self, game_root: &Path, relative: &str) -> PathBuf {
        match self.file(relative) {
            Some(p) => PathBuf::from(p),
            None => game_root.join(relative),
        }
    }

    /// The mods' texture packs, in load order.
    pub fn pack_files(&self) -> Vec<PathBuf> {
        self.packs.iter().map(|(_, p)| p.clone()).collect()
    }

    /// The id of the mod whose file `file` gives.
    pub fn file_mod(&self, relative: &str) -> Option<&str> {
        let (i, _) = self.owner(relative)?;
        Some(&self.folders[i].mod_id)
    }

    /// The name of a loaded mod.
    pub fn name(&self, id: &str) -> Option<&str> {
        self.mods
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.name.as_str())
    }

    /// For each loaded mod in order, the relative paths under `folder` ("media/lua/shared/") that end in `suffix`, of
    /// its common folder, then of its version folder: what `searchFolders` lists there.
    pub fn files_by_mod(&self, folder: &str, suffix: &str) -> Vec<Vec<&str>> {
        let mut out: Vec<(&str, Vec<&str>)> = Vec::new();
        for f in self.folders.iter() {
            // a loaded mod ChooseGameInfo does not find available is left out, as in the original's loops
            if !self.mods.iter().any(|m| m.id == f.mod_id) {
                continue;
            }
            if out.last().map(|l| l.0) != Some(f.mod_id.as_str()) {
                out.push((&f.mod_id, Vec::new()));
            }
            if let Some((_, list)) = out.last_mut() {
                list.extend(
                    f.files
                        .iter()
                        .map(|(rel, _)| rel.as_str())
                        .filter(|r| r.starts_with(folder) && r.ends_with(suffix)),
                );
            }
        }
        out.into_iter().map(|(_, l)| l).collect()
    }

    /// The file `relative` of each loaded mod as the clothing and hair readers look for it: the version folder's when
    /// `read` gets something from it, else the common folder's.
    pub fn each_version_or_common<T>(
        &self,
        relative: &str,
        mut read: impl FnMut(&str, &Path) -> Option<T>,
    ) -> Vec<T> {
        let mut out = Vec::new();
        for m in &self.mods {
            let mut from = |dir: &str| read(&m.id, &Path::new(dir).join(relative));
            out.extend(from(&m.version_dir).or_else(|| from(&m.common_dir)));
        }
        out
    }

    /// The mods' folders, in load order, the common one before the version's, that have translations to `language`.
    pub fn translate_roots(&self, language: &str) -> Vec<&str> {
        let of_language = format!("media/lua/shared/Translate/{language}");
        (self.mods.iter())
            .flat_map(|m| [m.common_dir.as_str(), m.version_dir.as_str()])
            .filter(|dir| Path::new(dir).join(&of_language).is_dir())
            .collect()
    }

    /// The file system of these mods, for `ZomboidFileSystem.init_again`.
    pub(crate) fn shared_files(&self) -> Option<&SharedFiles> {
        self.shared.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: &str, files: &[(&str, &str)]) -> ModFolderFiles {
        ModFolderFiles {
            mod_id: id.into(),
            files: files
                .iter()
                .map(|(r, a)| (r.to_string(), a.to_string()))
                .collect(),
        }
    }

    /// Two mods with a file of the same path: the later one's is read, each mod still lists its own
    #[test]
    fn a_later_mod_wins_a_path() {
        let folders = vec![
            folder("a", &[("media/lua/client/x.lua", "/a/common/x.lua")]),
            folder("a", &[("media/scripts/a.txt", "/a/42/a.txt")]),
            folder("b", &[("media/lua/client/x.lua", "/b/common/X.lua")]),
        ];
        let mut owners = HashMap::new();
        for (i, f) in folders.iter().enumerate() {
            for (j, (rel, _)) in f.files.iter().enumerate() {
                owners.insert(rel.clone(), (i, j));
            }
        }
        let known = |id: &str| LoadedMod {
            id: id.into(),
            name: id.to_uppercase(),
            common_dir: String::new(),
            version_dir: String::new(),
        };
        let m = LoadedMods {
            ids: vec!["a".into(), "b".into()],
            mods: vec![known("a"), known("b")],
            folders: Arc::new(folders),
            owners,
            ..LoadedMods::default()
        };
        assert_eq!(m.file("media/lua/client/X.lua"), Some("/b/common/X.lua"));
        assert_eq!(m.file_mod("media\\lua\\client\\x.lua"), Some("b"));
        assert_eq!(m.file_mod("media/scripts/a.txt"), Some("a"));
        assert_eq!(m.file("media/scripts/b.txt"), None);
        assert_eq!(
            m.files_by_mod("media/lua/client/", ".lua"),
            [["media/lua/client/x.lua"], ["media/lua/client/x.lua"]]
        );
        assert_eq!(m.name("b"), Some("B"));
    }
}
