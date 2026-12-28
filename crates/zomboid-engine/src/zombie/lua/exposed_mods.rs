//! What the mod screens (ModSelector, MainScreen's save checks) call: `getModInfo`, `getModInfoByID`, the
//! `ChooseGameInfo.Mod` they return, and the `ActiveMods` methods. The original keeps the mods' data in statics; here the
//! session has them in `ModLookup`, made at the first question: a session with no mod never reads a mod folder.
//! Not ported: the setters of `ChooseGameInfo.Mod`, `addPack`, `addTileDef`, `getPacks`, `getTileDefs`, `getTexture`,
//! which no Lua of the game calls.
use std::cell::{Cell, RefCell, RefMut};
use std::rc::Rc;

use super::exposed_client::static_args;
use super::exposed_methods::{
    bool_arg, int_arg, ret, ret_bool, ret_int, ret_str, string_arg_nn, ud, want_args, with_this,
    ArrayListObject,
};
use super::exposed_savefile::{mods_arg, mods_error, read_mods, ActiveModsObject, ModsRef};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use crate::se::krka::kahlua::vm::object::{rstr, JavaClass, Object, Throwable, Userdata};
use crate::zombie::core::game_version::GameVersion;
use crate::zombie::core::translator::Translator;
use crate::zombie::game_states::choose_game_info::{ChooseGameInfo, Mod};
use crate::zombie::modding::active_mods::{ActiveMods, ActiveModsState};
use crate::zombie::zomboid_file_system::ZomboidFileSystem;

/// ChooseGameInfo's statics and the file system whose mod folders they read.
pub struct ModLookup {
    pub fs: ZomboidFileSystem,
    pub cgi: ChooseGameInfo,
}

/// `f` over the session's mod data.
pub fn with_lookup<T>(
    s: &Rc<JavaStatics>,
    f: impl FnOnce(&mut ModLookup, &mut Translator) -> T,
) -> Result<T, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(|| {
        Fail::Lua(Throwable::runtime(
            "not ported: the mods without a client startup",
        ))
    })?;
    let mut held = client.mods.borrow_mut();
    let lookup = match &mut *held {
        Some(l) => l,
        none => {
            let mut fs = ZomboidFileSystem::init_again(&client.root)
                .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
            fs.set_cache_dir(&s.cache_dir()?);
            none.insert(ModLookup {
                fs,
                cgi: ChooseGameInfo::new(),
            })
        }
    };
    let r = f(lookup, &mut client.translator.borrow_mut());
    Ok(r)
}

/// zombie.gameStates.ChooseGameInfo.Mod as a Lua value: its handle in `ModLookup.fs`.
pub struct ModObject(usize);

impl Userdata for ModObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.gameStates.ChooseGameInfo$Mod")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.gameStates.ChooseGameInfo$Mod@{:x}",
            super::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.core.GameVersion as a Lua value.
pub struct GameVersionObject(GameVersion);

impl Userdata for GameVersionObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.GameVersion")
    }
    fn java_to_string(&self) -> String {
        self.0.to_string()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The mod's Lua value, the same one each time.
fn mod_object(s: &Rc<JavaStatics>, handle: Option<usize>) -> Object {
    let Some(handle) = handle else {
        return Object::Nil;
    };
    let object = s
        .state
        .mod_objects
        .borrow_mut()
        .entry(handle)
        .or_insert_with(|| Rc::new(ModObject(handle)))
        .clone();
    ud(object)
}

/// A list of ids, null when the mod names none.
fn ids(v: Option<&[String]>) -> Object {
    v.map_or(Object::Nil, list)
}

fn list(items: &[String]) -> Object {
    ud(Rc::new(ArrayListObject(RefCell::new(
        items.iter().map(|m| Object::str(m)).collect(),
    ))))
}

/// The Lua lists `getMods` and `getMapOrder` handed out for one ActiveMods: the scripts change them in place
/// (`modArray:clear()`, `:add(id)`), so they are read back before the ActiveMods is used.
#[derive(Default)]
pub struct ModsViews {
    mods: RefCell<Option<Rc<ArrayListObject>>>,
    map_order: RefCell<Option<Rc<ArrayListObject>>>,
    /// Either was handed out
    any: Cell<bool>,
}

impl ModsViews {
    /// The lists as the scripts left them, into `to`.
    pub(super) fn read_back(&self, to: &mut ActiveMods) {
        if !self.any.get() {
            return;
        }
        let read = |view: &RefCell<Option<Rc<ArrayListObject>>>, to: &mut Vec<String>| {
            if let Some(v) = view.borrow().as_ref() {
                to.clear();
                to.extend(v.0.borrow().iter().filter_map(|o| match o {
                    Object::String(s) => Some(rstr(s)),
                    _ => None,
                }));
            }
        };
        read(&self.mods, to.get_mods_mut());
        read(&self.map_order, to.get_map_order_mut());
    }

    /// `from` into the lists handed out, after a change of its own.
    pub(super) fn write(&self, from: &ActiveMods) {
        for (view, from) in [
            (&self.mods, from.get_mods()),
            (&self.map_order, from.get_map_order()),
        ] {
            if let Some(v) = view.borrow().as_ref() {
                *v.0.borrow_mut() = from.iter().map(|m| Object::str(m)).collect();
            }
        }
    }

    fn view(&self, mods: bool, now: &ActiveMods) -> Object {
        self.any.set(true);
        let (slot, items) = if mods {
            (&self.mods, now.get_mods())
        } else {
            (&self.map_order, now.get_map_order())
        };
        let made = slot
            .borrow_mut()
            .get_or_insert_with(|| {
                Rc::new(ArrayListObject(RefCell::new(
                    items.iter().map(|m| Object::str(m)).collect(),
                )))
            })
            .clone();
        ud(made)
    }
}

/// zombie.modding.ActiveMods' statics, with what the scripts did to the lists they hold.
pub fn active_mods(s: &JavaStatics) -> RefMut<'_, ActiveModsState> {
    let mut state = s.state.active_mods.borrow_mut();
    for (i, o) in s.state.active_mods_objects.borrow().iter() {
        if *i < state.count() {
            o.1.read_back(state.get_mut(*i));
        }
    }
    state
}

/// A change to the list `this` stands for.
pub(super) fn change(
    s: &Rc<JavaStatics>,
    this: &ActiveModsObject,
    f: impl FnOnce(&mut ActiveMods),
) {
    match &mut *this.0.borrow_mut() {
        ModsRef::Listed(i) => {
            let mut state = active_mods(s);
            let list = state.get_mut(*i);
            f(list);
            this.1.write(list);
        }
        ModsRef::Own(a) => {
            this.1.read_back(a);
            f(a);
            this.1.write(a);
        }
    }
}

/// zombie.modding.ActiveMods.checkMissingMods, then checkMissingMaps when `maps`, of a list.
pub(super) fn check_missing(
    s: &Rc<JavaStatics>,
    list: &mut ActiveMods,
    maps: bool,
) -> Result<(), Fail> {
    if !maps && !list.get_mods().is_empty() {
        with_lookup(s, |l, tr| {
            let ModLookup { fs, cgi } = l;
            list.get_mods_mut()
                .retain(|id| cgi.get_available_mod_details(fs, tr, id).is_some());
        })?;
    }
    if maps && !list.get_map_order().is_empty() {
        with_lookup(s, |l, tr| {
            l.fs.check_missing_maps(&mut l.cgi, tr, list);
        })?;
    }
    Ok(())
}

/// The folders of a list's available mods, for MapGroups.createGroups.
pub(super) fn mod_dirs(
    s: &Rc<JavaStatics>,
    list: &ActiveMods,
) -> Result<Vec<crate::zombie::map_groups::ModDirs>, Fail> {
    if list.get_mods().is_empty() {
        return Ok(Vec::new());
    }
    with_lookup(s, |l, tr| l.fs.mod_dirs(&mut l.cgi, tr, list.get_mods()))
}

/// LuaManager.GlobalObject's functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // getModInfoByID(modID): ChooseGameInfo.getModDetails
        "getModInfoByID" => |s, _, cf, n| {
            static_args(n, 1)?;
            let id = string_arg_nn(cf, 0)?;
            let m = with_lookup(s, |l, tr| l.cgi.get_mod_details(&mut l.fs, tr, &id))?;
            ret(cf, mod_object(s, m))
        },
        // getModInfo(modDir): ChooseGameInfo.readModInfo
        "getModInfo" => |s, _, cf, n| {
            static_args(n, 1)?;
            let dir = super::exposed_methods::string_arg(cf, 0)?;
            let m = with_lookup(s, |l, tr| {
                l.cgi.read_mod_info(&mut l.fs, tr, dir.as_deref())
            })?;
            ret(cf, mod_object(s, m))
        },
        // getActivatedMods: ZomboidFileSystem.getModIDs, the ids that are loaded
        "getActivatedMods" => |s, _, cf, n| {
            static_args(n, 0)?;
            let client = s.state.client.borrow().clone();
            ret(
                cf,
                list(client.as_ref().map_or(&[][..], |c| c.fs.get_mod_ids())),
            )
        },
        _ => return None,
    })
}

/// A getter of ChooseGameInfo.Mod.
macro_rules! getter {
    ($f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let m = with_this!(cf, ModObject, m, m.0);
            let f: fn(&Mod) -> Object = $f;
            let v = with_lookup(s, |l, _| f(l.fs.mod_info(m)))?;
            ret(cf, v)
        }
    };
}

fn version(v: Option<&GameVersion>) -> Object {
    v.map_or(Object::Nil, |v| ud(Rc::new(GameVersionObject(v.clone()))))
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.gameStates.ChooseGameInfo$Mod", name) => match name {
            "getName" => getter!(|m| Object::str(m.get_name())),
            "getId" => getter!(|m| Object::str(m.get_id())),
            "getDir" => getter!(|m| Object::str(m.get_dir())),
            "getCommonDir" => getter!(|m| Object::str(m.get_common_dir())),
            "getVersionDir" => getter!(|m| Object::str(m.get_version_dir())),
            "getDescription" => getter!(|m| Object::str(m.get_description())),
            "getUrl" => getter!(|m| Object::str(m.get_url())),
            "getAuthor" => getter!(|m| Object::str(m.get_author())),
            "getModVersion" => getter!(|m| Object::str(m.get_mod_version())),
            "getIcon" => getter!(|m| Object::str(m.get_icon())),
            "getCategory" => getter!(|m| Object::str(m.get_category())),
            "getSource" => getter!(|m| Object::str(m.get_source())),
            "getWorkshopID" => getter!(|m| Object::str(m.get_workshop_id())),
            "getRequire" => getter!(|m| ids(m.get_require())),
            "getIncompatible" => getter!(|m| ids(m.get_incompatible())),
            "getLoadAfter" => getter!(|m| ids(m.get_load_after())),
            "getLoadBefore" => getter!(|m| ids(m.get_load_before())),
            "getVersionMin" => getter!(|m| version(m.get_version_min())),
            "getVersionMax" => getter!(|m| version(m.get_version_max())),
            "getPosterCount" => getter!(|m| Object::Number(f64::from(m.get_poster_count()))),
            "getPoster" => |s, _, cf, n| {
                want_args(n, true, 1)?;
                let i = int_arg(cf, 1)?;
                let m = with_this!(cf, ModObject, m, m.0);
                let poster =
                    with_lookup(s, |l, _| l.fs.mod_info(m).get_poster(i).map(str::to_string))?;
                ret_str(cf, poster.as_deref())
            },
            "isAvailable" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                let m = with_this!(cf, ModObject, m, m.0);
                let v = with_lookup(s, |l, tr| l.cgi.is_available(&mut l.fs, tr, m))?;
                ret_bool(cf, v)
            },
            "isAvailableSelf" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                let m = with_this!(cf, ModObject, m, m.0);
                let v = with_lookup(s, |l, _| l.fs.mod_info(m).is_available_self())?;
                ret_bool(cf, v)
            },
            // deprecated: does nothing
            "setAvailable" => |_, _, _, n| {
                want_args(n, true, 1)?;
                Ok(0)
            },
            _ => return None,
        },
        ("zombie.core.GameVersion", name) => match name {
            "toString" => |_, _, cf, n| {
                want_args(n, true, 0)?;
                let v = with_this!(cf, GameVersionObject, v, v.0.to_string());
                ret_str(cf, Some(&v))
            },
            "getMajor" => |_, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, GameVersionObject, v, ret_int(cf, v.0.get_major()))
            },
            "getMinor" => |_, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, GameVersionObject, v, ret_int(cf, v.0.get_minor()))
            },
            "getInt" => |_, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, GameVersionObject, v, ret_int(cf, v.0.get_int()))
            },
            _ => return None,
        },
        ("zombie.modding.ActiveMods", name) => match name {
            "clear" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(
                    cf,
                    ActiveModsObject,
                    this,
                    change(s, this, ActiveMods::clear)
                );
                Ok(0)
            },
            "copyFrom" => |s, _, cf, n| {
                want_args(n, true, 1)?;
                let other = mods_arg(s, cf, 1)?;
                with_this!(
                    cf,
                    ActiveModsObject,
                    this,
                    change(s, this, |a| a.copy_from(&other))
                );
                Ok(0)
            },
            "setModActive" => |s, _, cf, n| {
                want_args(n, true, 2)?;
                let (id, active) = (string_arg_nn(cf, 1)?, bool_arg(cf, 2)?);
                with_this!(
                    cf,
                    ActiveModsObject,
                    this,
                    change(s, this, |a| a.set_mod_active(&id, active))
                );
                Ok(0)
            },
            "removeMod" => |s, _, cf, n| {
                want_args(n, true, 1)?;
                let id = string_arg_nn(cf, 1)?;
                with_this!(
                    cf,
                    ActiveModsObject,
                    this,
                    change(s, this, |a| a.remove_mod(&id))
                );
                Ok(0)
            },
            "removeMapOrder" => |s, _, cf, n| {
                want_args(n, true, 1)?;
                let folder = string_arg_nn(cf, 1)?;
                with_this!(
                    cf,
                    ActiveModsObject,
                    this,
                    change(s, this, |a| a.remove_map_order(&folder))
                );
                Ok(0)
            },
            "isModActive" => |s, _, cf, n| {
                want_args(n, true, 1)?;
                let id = string_arg_nn(cf, 1)?;
                let mods = with_this!(cf, ActiveModsObject, this, read_mods(s, this));
                ret_bool(cf, mods.is_mod_active(&id))
            },
            // each mod ChooseGameInfo.getAvailableModDetails does not find is removed
            "checkMissingMods" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, ActiveModsObject, this, {
                    let mut mods = read_mods(s, this);
                    check_missing(s, &mut mods, false)?;
                    change(s, this, |a| a.copy_from(&mods));
                });
                Ok(0)
            },
            // the map order pruned over MapGroups.createGroups(this, false) and checkMapConflicts
            "checkMissingMaps" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, ActiveModsObject, this, {
                    let mut mods = read_mods(s, this);
                    check_missing(s, &mut mods, true)?;
                    change(s, this, |a| a.copy_from(&mods));
                });
                Ok(0)
            },
            "getMods" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                let v = with_this!(cf, ActiveModsObject, this, {
                    let now = read_mods(s, this);
                    this.1.view(true, &now)
                });
                ret(cf, v)
            },
            "getMapOrder" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                let v = with_this!(cf, ActiveModsObject, this, {
                    let now = read_mods(s, this);
                    this.1.view(false, &now)
                });
                ret(cf, v)
            },
            _ => return None,
        },
        _ => return None,
    })
}

/// zombie.modding.ActiveMods.getById("currentGame") after checkMissingMods and checkMissingMaps
/// (GameLoadingState.exit's).
pub fn check_current_game(s: &Rc<JavaStatics>, maps: bool) {
    let Ok(mut list) = current_game(s) else {
        return;
    };
    if check_missing(s, &mut list, maps).is_ok() {
        let index = active_mods(s).get_by_id("currentGame");
        if let Ok(i) = index {
            active_mods(s).get_mut(i).copy_from(&list);
            if let Some(o) = s.state.active_mods_objects.borrow().get(&i) {
                o.1.write(&list);
            }
        }
    }
}

/// A copy of the "currentGame" list.
pub fn current_game(s: &JavaStatics) -> Result<ActiveMods, Fail> {
    let mut all = active_mods(s);
    let i = all.get_by_id("currentGame").map_err(mods_error)?;
    Ok(all.get(i).clone())
}
