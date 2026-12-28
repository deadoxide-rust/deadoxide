//! What the main menu's Continue (MainScreen.continueLatestSave) calls: the save's info, the current game
//! (`Core.gameMode`, `gameSaveWorld`, `gameMap`), the mod lists and the change to LoadingQueueState.
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::exposed_client::static_args;
use super::exposed_game::MapGroupsObject;
use super::exposed_methods::SandboxOptionsObject;
use super::exposed_methods::{
    bool_arg, ret, ret_bool, ret_int, ret_str, string_arg_nn, translator_get_text, type_error, ud,
    want_args, with_this,
};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use crate::java;
use crate::java_nio::{read_string_stream, ByteBuffer};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::modding::active_mods::{ActiveMods, ActiveModsError};
use crate::zombie::modding::active_mods_file;
use crate::zombie::savefile::player_db_helper;

/// zombie.iso.IsoWorld.WorldVersion
pub const WORLD_VERSION: i32 = 253;

/// The statics of zombie.core.Core and zombie.iso.IsoWorld that say which game is being played.
#[derive(Clone)]
pub struct CoreGame {
    pub game_mode: String,
    pub game_save_world: String,
    pub game_map: String,
    /// Core.getSelectedMap, set by the stock MapSpawnSelect menu after a region click.
    pub selected_map: Option<String>,
    /// IsoWorld spawn region name, set by the stock MapSpawnSelect menu.
    pub spawn_region: Option<String>,
    pub add_zombie_on_cell_load: bool,
    pub challenge: bool,
    pub last_stand: bool,
    pub challenge_id: Option<String>,
    /// Core.preset (`"Apocalypse"`)
    pub preset: Option<String>,
}

impl Default for CoreGame {
    fn default() -> CoreGame {
        CoreGame {
            game_mode: "Sandbox".into(),
            game_save_world: String::new(),
            preset: Some("Apocalypse".into()),
            game_map: "DEFAULT".into(),
            selected_map: None,
            spawn_region: None,
            add_zombie_on_cell_load: true,
            challenge: false,
            last_stand: false,
            challenge_id: None,
        }
    }
}

impl CoreGame {
    /// zombie.iso.IsoWorld.setGameMode (with zombie.core.Core.setGameMode)
    pub fn set_game_mode(&mut self, mode: &str) {
        self.game_mode = mode.to_string();
        self.add_zombie_on_cell_load = mode != "Tutorial" && mode != "LastStand";
        self.last_stand = mode == "LastStand";
        self.challenge = false;
        self.challenge_id = None;
    }
}

/// What ChooseGameInfo.getMapDetails asks of the textures.
struct MapTextures<'a>(&'a crate::zombie::game_window::ClientStartup);

impl crate::zombie::game_states::choose_game_info::ChooseGameInfoHost for MapTextures<'_> {
    fn shared_texture(
        &mut self,
        fs: &crate::zombie::zomboid_file_system::ZomboidFileSystem,
        name: &str,
    ) -> Option<TextureRef> {
        let mut textures = self.0.textures.borrow_mut();
        textures.get_shared_texture(fs, Some(name))
    }
    fn is_failure(&mut self, _: &TextureRef) -> bool {
        false
    }
    fn white(&mut self) -> Option<TextureRef> {
        None
    }
}

/// The table `getSaveInfo` returns, as values.
#[derive(Default)]
pub struct SaveInfo {
    pub save_dir: String,
    /// (lastPlayed, saveName, gameMode), when the save's folder exists
    pub folder: Option<(String, String, String)>,
    pub world_version: Option<i32>,
    pub map_name: Option<String>,
    pub difficulty: Option<String>,
    /// when `mods.txt` could be read
    pub active_mods: Option<ActiveMods>,
    pub player_alive: bool,
    pub players: Vec<(i32, Option<String>, bool)>,
}

/// `new SimpleDateFormat("dd/MM/yyyy HH:mm").format(new Date(file.lastModified()))`
// ponytail: UTC like the port's calendar; the player's time zone is not ported
fn last_played(path: &Path) -> Result<String, Fail> {
    let millis = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64);
    super::exposed_calendar::format_date("dd/MM/yyyy HH:mm", millis)
}

pub(super) fn mods_error(e: ActiveModsError) -> Fail {
    Fail::Lua(Throwable::runtime(format!("{}: {}", e.class, e.message)))
}

/// zombie.Lua.LuaManager.GlobalObject.getSaveInfo. `saves` is `ZomboidFileSystem.getSaveDir()`; a `save_dir`
/// without a separator is a save of the current game mode.
pub fn save_info(saves: &str, game_mode: &str, save_dir: &str) -> Result<SaveInfo, Fail> {
    let sep = std::path::MAIN_SEPARATOR;
    let save_dir = if save_dir.contains(sep) {
        save_dir.to_string()
    } else {
        format!("{game_mode}{sep}{save_dir}")
    };
    let absolute = format!("{saves}{sep}{save_dir}");
    let folder = Path::new(&absolute);
    let mut info = SaveInfo::default();
    if folder.exists() {
        // String.split drops the trailing empty strings
        let mut parts: Vec<&str> = save_dir.split(sep).collect();
        while parts.last() == Some(&"") {
            parts.pop();
        }
        let Some(mode) = parts.len().checked_sub(2).map(|i| parts[i]) else {
            return Err(Fail::Lua(Throwable::runtime(
                "java.lang.ArrayIndexOutOfBoundsException: Index -1 out of bounds",
            )));
        };
        let name = folder
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        info.folder = Some((last_played(folder)?, name, mode.to_string()));
    }
    // an error leaves what was read so far (the original logs it)
    if let Ok(data) = std::fs::read(folder.join("map_ver.bin")) {
        let mut input = ByteBuffer::wrap(&data);
        if let Ok(version) = input.get_int() {
            info.world_version = Some(version);
            info.map_name = read_string_stream(&mut input).ok().map(|m| {
                if m == "DEFAULT" {
                    "Muldraugh, KY".to_string()
                } else {
                    m
                }
            });
            if version < 244 {
                info.difficulty = read_string_stream(&mut input).ok();
            }
        }
    }
    let mut mods = ActiveMods::new(&save_dir).map_err(mods_error)?;
    let mods_txt = format!("{absolute}{sep}mods.txt");
    if active_mods_file::read(&mods_txt, &mut mods) {
        info.active_mods = Some(mods);
    }
    info.player_alive = player_db_helper::is_player_alive(&absolute, 1);
    info.players = player_db_helper::get_players(&absolute).unwrap_or_default();
    info.save_dir = save_dir;
    Ok(info)
}

/// Which list a Lua ActiveMods value is: one of `s_activeMods`, or its own (getSaveInfo's).
pub enum ModsRef {
    Listed(usize),
    Own(ActiveMods),
}

/// zombie.modding.ActiveMods as a Lua value.
pub struct ActiveModsObject(pub RefCell<ModsRef>, pub super::exposed_mods::ModsViews);

impl Userdata for ActiveModsObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.modding.ActiveMods")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.modding.ActiveMods@{:x}",
            super::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.gameStates.LoadingQueueState as a Lua value (the host owns the state itself).
pub struct LoadingQueueStateObject;

impl Userdata for LoadingQueueStateObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.gameStates.LoadingQueueState")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.gameStates.LoadingQueueState@{:x}",
            super::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The list's Lua value, the same one each time (a Java object has one identity).
fn listed(s: &Rc<JavaStatics>, index: usize) -> Object {
    let object = s
        .state
        .active_mods_objects
        .borrow_mut()
        .entry(index)
        .or_insert_with(|| {
            let of = RefCell::new(ModsRef::Listed(index));
            Rc::new(ActiveModsObject(of, Default::default()))
        })
        .clone();
    ud(object)
}

pub(super) fn mods_arg(s: &Rc<JavaStatics>, cf: &FrameRef, i: i32) -> Result<ActiveMods, Fail> {
    let o = cf.get(i);
    if let Object::Userdata(u) = &o {
        if let Some(m) = u.as_any().downcast_ref::<ActiveModsObject>() {
            return Ok(read_mods(s, m));
        }
    }
    Err(type_error("ActiveMods", &o))
}

/// A copy of the list behind a Lua value.
pub(super) fn read_mods(s: &Rc<JavaStatics>, m: &ActiveModsObject) -> ActiveMods {
    match &*m.0.borrow() {
        ModsRef::Listed(i) => super::exposed_mods::active_mods(s).get(*i).clone(),
        ModsRef::Own(a) => {
            let mut a = a.clone();
            m.1.read_back(&mut a);
            a
        }
    }
}

fn saves_dir(s: &Rc<JavaStatics>) -> Result<String, Fail> {
    Ok(format!(
        "{}{}Saves",
        s.cache_dir()?,
        std::path::MAIN_SEPARATOR
    ))
}

/// zombie.ZomboidFileSystem.isPlainRelativePath: every part is a name that can be a folder's, and none goes up
pub(crate) fn is_plain_relative_path(path: &str) -> bool {
    path.split(['/', '\\']).all(|part| {
        // `C:` passes in the original and then names nothing under Saves; joined to a Rust path it would be the drive
        !part.contains(':')
            && !part.contains("..")
            && crate::zombie::zomboid_file_system::process_string_to_valid_file_name(Some(part))
                .is_some()
    })
}

/// zombie.util.FileRoot.SAVES.resolveOrNull: a path that does not leave the Saves folder
fn inside_saves(s: &Rc<JavaStatics>, path: &str) -> Result<Option<PathBuf>, Fail> {
    use std::path::Component;
    fn normal(p: &Path) -> PathBuf {
        let mut out = PathBuf::new();
        for c in p.components() {
            match c {
                Component::ParentDir => {
                    out.pop();
                }
                Component::CurDir => {}
                c => out.push(c),
            }
        }
        out
    }
    let fold = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let p = Path::new(path);
    let rooted = matches!(
        p.components().next(),
        Some(Component::Prefix(_) | Component::RootDir)
    );
    if rooted && !p.is_absolute() {
        return Ok(None);
    }
    let saves =
        std::path::absolute(saves_dir(s)?).map_err(|e| Throwable::runtime(e.to_string()))?;
    let saves = normal(&saves);
    let found = normal(&saves.join(p));
    Ok(fold(&found).starts_with(fold(&saves)).then_some(found))
}

/// Whether the name is `prefix`, `numbers` whole numbers with `_` between them, and `.bin`
fn numbered_bin(name: &str, prefix: &str, numbers: usize, signed: bool) -> bool {
    let Some(rest) = name.strip_prefix(prefix) else {
        return false;
    };
    let Some(rest) = rest.strip_suffix(".bin") else {
        return false;
    };
    let number = |n: &str| {
        let n = if signed {
            n.strip_prefix('-').unwrap_or(n)
        } else {
            n
        };
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
    };
    let parts: Vec<_> = rest.split('_').collect();
    parts.len() == numbers && parts.into_iter().all(number)
}

/// deleteSavefileFilesMatching: only files, and only straight inside the folder
fn delete_matching(folder: &Path, matches: impl Fn(&str) -> bool) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if file.file_name().to_str().is_some_and(&matches) && file.path().is_file() {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// zombie.Lua.LuaManager.GlobalObject.manipulateSavefile: the load screen's repairs, and `mods.txt`
fn manipulate_savefile(s: &Rc<JavaStatics>, folder: &str, action: &str) -> Result<(), Fail> {
    if java::trim(folder).is_empty() {
        return Ok(());
    }
    let Some(dir) = inside_saves(s, folder)?.filter(|d| d.is_dir()) else {
        return Ok(());
    };
    let one = |name: &'static str| delete_matching(&dir, move |n| n == name);
    match action {
        "DeleteAPopXYBin" => {
            delete_matching(&dir.join("apop"), |n| numbered_bin(n, "apop_", 2, true));
        }
        "DeleteChunkDataXYBin" => delete_matching(&dir.join("chunkdata"), |n| {
            numbered_bin(n, "chunkdata_", 2, true)
        }),
        "DeleteEntityDataBin" => one("entity_data.bin"),
        "DeleteMapXYBin" => {
            for d in std::fs::read_dir(dir.join("map"))
                .into_iter()
                .flatten()
                .flatten()
            {
                if d.path().is_dir() {
                    delete_matching(&d.path(), |n| numbered_bin(n, "", 1, true));
                }
            }
        }
        "DeleteMapAnimalsBin" => one("map_animals.bin"),
        "DeleteMapBasementsBin" => one("map_basements.bin"),
        "DeleteMapMetaBin" => one("map_meta.bin"),
        "DeleteMapTBin" => one("map_t.bin"),
        "DeleteMapZoneBin" => one("map_zone.bin"),
        "DeletePlayersDB" => one("players.db"),
        "DeletePlayerBuildingsBin" => one("player_buildings.bin"),
        "DeleteReanimatedBin" => one("reanimated.bin"),
        "DeleteVehiclesDB" => one("vehicles.db"),
        "DeleteZOutfitsBin" => one("z_outfits.bin"),
        "DeleteZPopVirtualBin" => {
            delete_matching(&dir.join("zpop"), |n| n == "zpop_virtual.bin");
        }
        "DeleteZPopXYBin" => {
            delete_matching(&dir.join("zpop"), |n| numbered_bin(n, "zpop_", 2, false));
        }
        "WriteModsDotTxt" => {
            let mut mods = super::exposed_mods::active_mods(s);
            let i = mods.get_by_id("currentGame").map_err(mods_error)?;
            active_mods_file::write(&dir.join("mods.txt").to_string_lossy(), mods.get(i));
        }
        _ => {
            let e = format!("unknown action \"{action}\"");
            return Err(Throwable::runtime(&e).into());
        }
    }
    Ok(())
}

/// zombie.Lua.LuaManager.GlobalObject.renameSaveFile
fn rename_savefile(s: &Rc<JavaStatics>, mode: &str, old: &str, new: &str) -> Result<bool, Fail> {
    let plain = |n: &str| !n.contains(['/', '\\']) && is_plain_relative_path(n);
    if ![mode, old, new].into_iter().all(plain)
        || super::character_spawn::sanitized_world_name(new) != new
        || new.starts_with('.')
        || new.ends_with('.')
    {
        return Ok(false);
    }
    let dir = Path::new(&saves_dir(s)?).join(mode);
    // Files.move refuses a target that exists; Rust's rename would replace an empty folder on Linux
    if !dir.exists() || dir.join(new).exists() {
        return Ok(false);
    }
    Ok(std::fs::rename(dir.join(old), dir.join(new)).is_ok())
}

/// zombie.Lua.LuaManager.GlobalObject.deleteRecursively: what cannot be deleted stays; a link goes, not its target
fn delete_recursively(path: &Path) {
    let Ok(kind) = std::fs::symlink_metadata(path).map(|m| m.file_type()) else {
        return;
    };
    // a Windows junction is a link to Rust; Java's isSymbolicLink says no and would empty the folder it names
    if kind.is_dir() && !kind.is_symlink() {
        for child in std::fs::read_dir(path).into_iter().flatten().flatten() {
            delete_recursively(&child.path());
        }
        let _ = std::fs::remove_dir(path);
    } else if std::fs::remove_file(path).is_err() {
        let _ = std::fs::remove_dir(path);
    }
}

/// The globals this module owns.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // zombie.Lua.LuaManager.GlobalObject.getTextureFromSaveDir(filename, saveName): null when either holds a
        // relative path; otherwise Texture.getSharedTexture of `<saves>/<saveName>/<filename>` (made with filtering:
        // not observable headless)
        "getTextureFromSaveDir" => |s, _, cf, n| {
            static_args(n, 2)?;
            let filename = string_arg_nn(cf, 0)?;
            let save_name = string_arg_nn(cf, 1)?;
            if super::exposed_io::has_relative_path(s, &filename)
                || super::exposed_io::has_relative_path(s, &save_name)
            {
                return ret(cf, Object::Nil);
            }
            let sep = std::path::MAIN_SEPARATOR;
            let path = format!("{}{sep}{save_name}{sep}{filename}", saves_dir(s)?);
            let Some(client) = s.state.client.borrow().clone() else {
                return ret(cf, Object::Nil);
            };
            let t = client
                .textures
                .borrow_mut()
                .get_shared_texture(&client.fs, Some(&path));
            match t {
                Some(t) => ret(cf, super::exposed_game::texture_object(s, &t)),
                None => ret(cf, Object::Nil),
            }
        },
        // zombie.Lua.LuaManager.GlobalObject.getMapInfo(mapDir): the part before a ';'; ChooseGameInfo.getMapDetails
        // (null: nil); else a table of its description, dir, lots (each lot set at index 1: the original's
        // `rawset(1.0, lot)`), thumb, title, worldmap, spawnSelectImagePyramid, zoomX/Y/S, demoVideo and
        // only_for_game_mode
        "getMapInfo" => |s, _, cf, n| {
            static_args(n, 1)?;
            let mut dir = string_arg_nn(cf, 0)?;
            if dir.contains(';') {
                // only separators: an empty array, whose [0] is an ArrayIndexOutOfBoundsException
                dir = java::split_char(&dir, ';')
                    .first()
                    .map(|d| d.to_string())
                    .ok_or_else(|| {
                        Fail::Java(Throwable::runtime(
                            "java.lang.ArrayIndexOutOfBoundsException",
                        ))
                    })?;
            }
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: getMapInfo without a client startup",
                ))
            })?;
            let cached = s.state.map_details.borrow().get(&dir).cloned();
            let map = match cached {
                Some(m) => m,
                None => {
                    let read = if client.fs.get_mod_ids().is_empty() {
                        crate::zombie::game_states::choose_game_info::read_map_info_no_mods(
                            &client.fs,
                            &mut client.translator.borrow_mut(),
                            &mut MapTextures(&client),
                            &dir,
                        )
                    } else {
                        super::exposed_mods::with_lookup(s, |l, tr| {
                            l.cgi
                                .get_map_details(&mut l.fs, tr, &mut MapTextures(&client), &dir)
                                .cloned()
                        })?
                    };
                    let Some(m) = read else {
                        return ret(cf, Object::Nil);
                    };
                    s.state
                        .map_details
                        .borrow_mut()
                        .insert(dir.clone(), m.clone());
                    m
                }
            };
            let t = s.platform.new_table();
            let put = |k: &str, v: Object| KahluaTableImpl::rawset(&t, Object::str(k), v);
            let opt = |v: Option<&str>| v.map_or(Object::Nil, Object::str);
            let tex = |v: Option<&crate::zombie::core::textures::texture::TextureRef>| {
                v.map_or(Object::Nil, |t| super::exposed_game::texture_object(s, t))
            };
            put("description", opt(map.get_description()));
            put("dir", Object::str(map.get_directory()));
            let lots = s.platform.new_table();
            for lot in map.get_lot_directories() {
                KahluaTableImpl::rawset(&lots, Object::Number(1.0), Object::str(lot));
            }
            put("lots", Object::Table(lots));
            put("thumb", tex(map.get_thumbnail()));
            put("title", Object::str(map.get_title()));
            put("worldmap", tex(map.get_worldmap()));
            put(
                "spawnSelectImagePyramid",
                opt(map.get_spawn_select_image_pyramid()),
            );
            put("zoomX", Object::Number(f64::from(map.get_zoom_x())));
            put("zoomY", Object::Number(f64::from(map.get_zoom_y())));
            put("zoomS", Object::Number(f64::from(map.get_zoom_s())));
            put("demoVideo", opt(map.get_demo_video()));
            put(
                "only_for_game_mode",
                map.get_only_for_game_mode().map_or(Object::Nil, |id| {
                    super::exposed_spawn_select::game_mode_object(s, id)
                }),
            );
            ret(cf, Object::Table(t))
        },
        // zombie.Lua.LuaManager.GlobalObject.doTutorial: configure the menu's tutorial world.
        "doTutorial" => |s, _, cf, n| {
            static_args(n, 1)?;
            let Object::Table(t) = cf.get(0) else {
                return Err(super::exposed_methods::npe());
            };
            let Object::String(world) =
                KahluaTableImpl::rawget(&t, &Object::str("world")).map_err(Fail::Lua)?
            else {
                return Err(super::exposed_methods::npe());
            };
            let mut game = s.state.game.borrow_mut();
            game.set_game_mode("Tutorial");
            game.game_map = crate::se::krka::kahlua::vm::object::rstr(&world);
            Ok(0)
        },
        // zombie.Lua.LuaManager.GlobalObject.doChallenge(challenge): Core.setGameMode(challenge.gameMode) (and
        // addZombieOnCellLoad), Core.challengeId = challenge.id, Core.lastStand, setChallenge(true),
        // IsoWorld.setMap(challenge.world), IsoWorld.setWorld(Integer.toString(Rand.Next(100000000))) (setWorld trims)
        // and doChunkMapUpdate = false (not kept: nothing on the menu path reads it). A missing gameMode or id is the
        // NullPointerException of toString(), a non-string world the ClassCastException of getString
        "doChallenge" => |s, _, cf, n| {
            static_args(n, 1)?;
            let Object::Table(t) = cf.get(0) else {
                return Err(Fail::Java(Throwable::runtime(
                    "java.lang.NullPointerException",
                )));
            };
            let get = |k: &str| KahluaTableImpl::rawget(&t, &Object::str(k)).map_err(Fail::Lua);
            let text = |o: Object| -> Result<String, Fail> {
                match o {
                    Object::String(v) => Ok(crate::se::krka::kahlua::vm::object::rstr(&v)),
                    Object::Nil => Err(Fail::Java(Throwable::runtime(
                        "java.lang.NullPointerException",
                    ))),
                    _ => Err(Fail::Lua(Throwable::runtime(
                        "not ported: doChallenge with a non-string field (Java toString)",
                    ))),
                }
            };
            let mode = text(get("gameMode")?)?;
            let id = text(get("id")?)?;
            let world = match get("world")? {
                Object::String(v) => Some(crate::se::krka::kahlua::vm::object::rstr(&v)),
                Object::Nil => None,
                _ => {
                    return Err(Fail::Java(Throwable::runtime(
                        "java.lang.ClassCastException",
                    )))
                }
            };
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: doChallenge without a client startup",
                ))
            })?;
            {
                let mut g = s.state.game.borrow_mut();
                g.game_mode = mode.clone();
                g.add_zombie_on_cell_load = mode != "Tutorial" && mode != "LastStand";
                g.challenge_id = Some(id);
                g.last_stand = mode == "LastStand";
                g.challenge = true;
                // setMap(null): Core.gameMap null, which the port's String cannot hold
                g.game_map = world.ok_or_else(|| {
                    Fail::Lua(Throwable::runtime(
                        "not ported: doChallenge without a world",
                    ))
                })?;
            }
            let r = client.rand_standard.borrow_mut().next(100000000);
            s.state.game.borrow_mut().game_save_world = java::trim(&r.to_string()).to_string();
            Ok(0)
        },
        "getSaveInfo" => |s, _, cf, n| {
            static_args(n, 1)?;
            let mode = s.state.game.borrow().game_mode.clone();
            let info = save_info(&saves_dir(s)?, &mode, &string_arg_nn(cf, 0)?)?;
            let t = s.platform.new_table();
            let put = |k: &str, v: Object| KahluaTableImpl::rawset(&t, Object::str(k), v);
            if let Some((played, name, mode)) = &info.folder {
                put("lastPlayed", Object::str(played));
                put("saveDir", Object::str(&info.save_dir));
                put("saveName", Object::str(name));
                put("gameMode", Object::str(mode));
            }
            if let Some(v) = info.world_version {
                put("worldVersion", Object::Number(f64::from(v)));
            }
            if let Some(v) = &info.map_name {
                put("mapName", Object::str(v));
            }
            if let Some(v) = &info.difficulty {
                put("difficulty", Object::str(v));
            }
            if let Some(m) = info.active_mods {
                put(
                    "activeMods",
                    ud(Rc::new(ActiveModsObject(
                        RefCell::new(ModsRef::Own(m)),
                        Default::default(),
                    ))),
                );
            }
            put("playerAlive", Object::Boolean(info.player_alive));
            let players = s.platform.new_table();
            for (i, (id, name, dead)) in info.players.iter().enumerate() {
                let p = s.platform.new_table();
                KahluaTableImpl::rawset(&p, Object::str("sqlID"), Object::Number(f64::from(*id)));
                if let Some(name) = name {
                    KahluaTableImpl::rawset(&p, Object::str("name"), Object::str(name));
                }
                KahluaTableImpl::rawset(&p, Object::str("isDead"), Object::Boolean(*dead));
                KahluaTableImpl::rawset(&players, Object::Number((i + 1) as f64), Object::Table(p));
            }
            put("players", Object::Table(players));
            ret(cf, Object::Table(t))
        },
        // zombie.Lua.LuaManager.GlobalObject.getLastPlayedDate
        "getLastPlayedDate" => |s, _, cf, n| {
            static_args(n, 1)?;
            let sep = std::path::MAIN_SEPARATOR;
            let path = format!("{}{sep}{}", saves_dir(s)?, string_arg_nn(cf, 0)?);
            let path = Path::new(&path);
            let date = if path.exists() {
                last_played(path)?
            } else {
                "???".to_string()
            };
            let text = translator_get_text(s, "UI_LastPlayed", &[])? + &date;
            ret_str(cf, Some(&text))
        },
        "manipulateSavefile" => |s, _, cf, n| {
            static_args(n, 2)?;
            if !cf.get(0).is_nil() {
                manipulate_savefile(s, &string_arg_nn(cf, 0)?, &string_arg_nn(cf, 1)?)?;
            }
            Ok(0)
        },
        "renameSavefile" => |s, _, cf, n| {
            static_args(n, 3)?;
            let [mode, old, new] = [0, 1, 2].map(|i| string_arg_nn(cf, i));
            let done = rename_savefile(s, &mode?, &old?, &new?)?;
            ret_bool(cf, done)
        },
        // PlayerDBHelper.setPlayer1; an error is logged
        "setSavefilePlayer1" => |s, _, cf, n| {
            static_args(n, 3)?;
            let sep = std::path::MAIN_SEPARATOR;
            let path = format!("{}{sep}{}", string_arg_nn(cf, 0)?, string_arg_nn(cf, 1)?);
            let id = super::exposed_methods::int_arg(cf, 2)?;
            let dir = inside_saves(s, &path)?
                .ok_or_else(|| Fail::Lua(Throwable::runtime(format!("refused: {path}"))))?;
            if let Err(e) = player_db_helper::set_player1(&dir.to_string_lossy(), id) {
                eprintln!("setSavefilePlayer1: {e}");
            }
            Ok(0)
        },
        "getAbsoluteSaveFolderName" => |s, _, cf, n| {
            static_args(n, 1)?;
            let dir = Path::new(&saves_dir(s)?).join(string_arg_nn(cf, 0)?);
            let dir = std::path::absolute(&dir).unwrap_or(dir);
            ret_str(cf, Some(&dir.to_string_lossy()))
        },
        // zombie.Lua.LuaManager.GlobalObject.showFolderInDesktop: a folder of Saves in the system's file window
        "showFolderInDesktop" => |s, _, cf, n| {
            static_args(n, 1)?;
            let folder = string_arg_nn(cf, 0)?;
            let dir = inside_saves(s, &folder)?
                .ok_or_else(|| Fail::Lua(Throwable::runtime(format!("refused: {folder}"))))?;
            if dir.is_dir() {
                let program = if cfg!(windows) {
                    "explorer.exe"
                } else {
                    "xdg-open"
                };
                if let Err(e) = std::process::Command::new(program).arg(&dir).spawn() {
                    eprintln!("showFolderInDesktop: {e}");
                }
            }
            Ok(0)
        },
        // zombie.Lua.LuaManager.GlobalObject.deleteSave(folder), in the Saves folder
        "deleteSave" => |s, _, cf, n| {
            static_args(n, 1)?;
            if let Object::String(_) = cf.get(0) {
                let folder = string_arg_nn(cf, 0)?;
                if is_plain_relative_path(&folder) {
                    delete_recursively(&Path::new(&saves_dir(s)?).join(folder));
                }
            }
            Ok(0)
        },
        // zombie.Lua.LuaManager.GlobalObject.checkSavePlayerExists (not a network client)
        "checkSavePlayerExists" => |s, _, cf, n| {
            static_args(n, 0)?;
            let sep = std::path::MAIN_SEPARATOR;
            let dir = {
                let game = s.state.game.borrow();
                format!(
                    "{}{sep}{}{sep}{}",
                    saves_dir(s)?,
                    game.game_mode,
                    game.game_save_world
                )
            };
            ret_bool(cf, player_db_helper::is_player_alive(&dir, 1))
        },
        // zombie.Lua.LuaManager.GlobalObject.forceChangeState: GameWindow.states.forceNextState, which the host
        // applies before its next states update; LoadingQueueState is the only state Lua can make here
        "forceChangeState" => |s, _, cf, n| {
            static_args(n, 1)?;
            let o = cf.get(0);
            match &o {
                Object::Userdata(u) if u.as_any().is::<LoadingQueueStateObject>() => {
                    s.state.forced_loading.set(true);
                    Ok(0)
                }
                _ => Err(type_error("GameState", &o)),
            }
        },
        _ => return None,
    })
}

/// The static methods this module owns.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.modding.ActiveMods", "getById") => |s, _, cf, n| {
            static_args(n, 1)?;
            let id = string_arg_nn(cf, 0)?;
            let index = s
                .state
                .active_mods
                .borrow_mut()
                .get_by_id(&id)
                .map_err(mods_error)?;
            ret(cf, listed(s, index))
        },
        ("zombie.modding.ActiveMods", "requiresResetLua") => |s, _, cf, n| {
            static_args(n, 1)?;
            let mods = mods_arg(s, cf, 0)?;
            ret_bool(
                cf,
                s.state.active_mods.borrow().loaded().get_mods() != mods.get_mods(),
            )
        },
        // zombie.iso.IsoWorld.getWorldVersion
        ("zombie.iso.IsoWorld", "getWorldVersion") => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_int(cf, WORLD_VERSION)
        },
        // zombie.gameStates.LoadingQueueState.<init>
        ("zombie.gameStates.LoadingQueueState", "new") => |_, _, cf, n| {
            static_args(n, 0)?;
            ret(cf, ud(Rc::new(LoadingQueueStateObject)))
        },
        _ => return None,
    })
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // zombie.SandboxOptions.loadCurrentGameBinFile: a file that cannot be read is logged, nothing more
        ("zombie.SandboxOptions", "loadCurrentGameBinFile") => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let file = {
                let game = s.state.game.borrow();
                Path::new(&saves_dir(s)?)
                    .join(&game.game_mode)
                    .join(&game.game_save_world)
                    .join("map_sand.bin")
            };
            let Ok(data) = std::fs::read(&file) else {
                return Ok(0);
            };
            let loaded = with_this!(cf, SandboxOptionsObject, o, o.0.borrow_mut().load(&data));
            if loaded.is_ok() {
                let args = [cf.get(0)];
                super::world_object::call(s, t, "zombie.SandboxOptions", "toLua", &args)?;
            }
            Ok(0)
        },
        // zombie.MapGroups.createGroups() / (activeMods, includeVanilla[, includeChallenges])
        ("zombie.MapGroups", "createGroups") => |s, _, cf, n| {
            let (mods, vanilla, challenges) = match n {
                1 => (super::exposed_mods::current_game(s)?, true, false),
                3 | 4 => (
                    mods_arg(s, cf, 1)?,
                    bool_arg(cf, 2)?,
                    n == 4 && bool_arg(cf, 3)?,
                ),
                _ => {
                    return Err(Fail::Lua(Throwable::runtime(
                        "no createGroups with these arguments",
                    )))
                }
            };
            let dirs = super::exposed_mods::mod_dirs(s, &mods)?;
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: zombie.MapGroups.createGroups without a client startup",
                ))
            })?;
            with_this!(cf, MapGroupsObject, g, {
                g.0.borrow_mut().create_groups(
                    &client.fs,
                    &dirs,
                    mods.get_map_order(),
                    vanilla,
                    challenges,
                )
            });
            Ok(0)
        },
        // zombie.MapGroups.checkMapConflicts: every group's lot headers shared by two directories, each one's
        // conflicts the translated `UI_MapConflict`
        ("zombie.MapGroups", "checkMapConflicts") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: zombie.MapGroups.checkMapConflicts without a client startup",
                ))
            })?;
            with_this!(cf, MapGroupsObject, g, {
                let mut translator = client.translator.borrow_mut();
                let v =
                    g.0.borrow_mut()
                        .check_map_conflicts(&mut translator)
                        .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
                ret_bool(cf, v)
            })
        },
        ("zombie.iso.IsoWorld", "setGameMode") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            s.state
                .game
                .borrow_mut()
                .set_game_mode(&super::exposed_methods::mode_arg(cf, 1)?);
            Ok(0)
        },
        ("zombie.iso.IsoWorld", "getGameMode") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.game.borrow().game_mode.clone();
            ret(cf, super::exposed_spawn_select::game_mode_object(s, &v))
        },
        // zombie.iso.IsoWorld.setWorld: Core.gameSaveWorld, trimmed
        ("zombie.iso.IsoWorld", "setWorld") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            s.state.game.borrow_mut().game_save_world =
                java::trim(&string_arg_nn(cf, 1)?).to_string();
            Ok(0)
        },
        ("zombie.iso.IsoWorld", "getWorld") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.game.borrow().game_save_world.clone();
            ret_str(cf, Some(&v))
        },
        // zombie.iso.IsoWorld.setPreset / getPreset: Core.preset
        ("zombie.iso.IsoWorld", "setPreset") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = match cf.get(1) {
                Object::Nil => None,
                _ => Some(string_arg_nn(cf, 1)?),
            };
            s.state.game.borrow_mut().preset = v;
            Ok(0)
        },
        ("zombie.iso.IsoWorld", "getPreset") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.game.borrow().preset.clone();
            ret_str(cf, v.as_deref())
        },
        ("zombie.iso.IsoWorld", "setMap") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            s.state.game.borrow_mut().game_map = string_arg_nn(cf, 1)?;
            Ok(0)
        },
        ("zombie.iso.IsoWorld", "getMap") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.game.borrow().game_map.clone();
            ret_str(cf, Some(&v))
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    /// The repairs' file patterns: signed squares, unsigned ones, and nothing that only looks like them
    #[test]
    fn numbered_files() {
        assert!(super::numbered_bin("apop_-3_12.bin", "apop_", 2, true));
        assert!(!super::numbered_bin("zpop_-3_12.bin", "zpop_", 2, false));
        assert!(!super::numbered_bin("zpop_virtual.bin", "zpop_", 2, false));
        assert!(super::numbered_bin("1204.bin", "", 1, true));
        assert!(!super::numbered_bin("map_t.bin", "", 1, true));
    }

    /// Only a plain path under the folder is deleted, with all it holds; a path that goes up is refused
    #[test]
    fn deletes_only_inside() {
        assert!(super::is_plain_relative_path("Sandbox/01-02-2026"));
        assert!(super::is_plain_relative_path("Sandbox\\demo"));
        for bad in ["", "..", "Sandbox/../..", "/etc", "Sandbox//x", "C:/x"] {
            assert!(!super::is_plain_relative_path(bad), "{bad}");
        }
        let dir = std::env::temp_dir().join(format!("pz-delete-save-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("gone/map/1")).unwrap();
        std::fs::write(dir.join("gone/map/1/2.bin"), b"x").unwrap();
        std::fs::write(dir.join("kept.txt"), b"x").unwrap();
        super::delete_recursively(&dir.join("gone"));
        assert!(!dir.join("gone").exists() && dir.join("kept.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
