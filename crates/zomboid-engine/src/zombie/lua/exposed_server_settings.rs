//! zombie.network.ServerSettingsManager (its `instance`, what `getServerSettingsManager()` returns) as a Lua value:
//! the server settings folder `<cache>/Server` and the list of the settings files in it. A settings file found by
//! readAllSettings would make a ServerSettings (FileName.sanitize, ProfanityFilter): not ported. Same conventions as
//! `exposed_methods`.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_methods::{
    hash, int_arg, ret, ret_bool, ret_int, ret_str, string_arg, string_arg_nn, ud, want_args,
    with_this, ArrayListObject,
};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};

const SERVER_SETTINGS_MANAGER: &str = "zombie.network.ServerSettingsManager";

/// ServerSettingsManager.LONGEST_SUFFIX_LENGTH: `"_spawnregions.lua".length()`
const LONGEST_SUFFIX_LENGTH: usize = 17;
const MAX_FILENAME_LENGTH: usize = 255;
const MAX_PATH_LENGTH: usize = 260;
const SEPARATOR_LENGTH: usize = 1;

/// zombie.network.ServerSettingsManager as a Lua value.
#[derive(Default)]
pub struct ServerSettingsManagerObject {
    /// `settings` (no ServerSettings is made: see the module doc), so always empty here.
    settings: RefCell<Vec<Object>>,
    /// `suffixes`, the list getSuffixes fills on first use and returns.
    suffixes: Rc<ArrayListObject>,
}

impl Userdata for ServerSettingsManagerObject {
    fn class(&self) -> &'static JavaClass {
        class_named(SERVER_SETTINGS_MANAGER)
    }
    fn java_to_string(&self) -> String {
        format!("{SERVER_SETTINGS_MANAGER}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The singletons this module makes (`ServerSettingsManager.instance`).
pub fn make_singleton(class: &str) -> Option<Object> {
    (class == SERVER_SETTINGS_MANAGER).then(|| ud(Rc::new(ServerSettingsManagerObject::default())))
}

fn instance(s: &Rc<JavaStatics>) -> Object {
    super::exposed_methods::singleton(s, class_named(SERVER_SETTINGS_MANAGER))
}

/// zombie.network.ServerSettingsManager.getSettingsFolder: `cacheDir + File.separator + "Server"`, with getCacheDir's
/// string (setCacheDir's `dir.replace("/", File.separator)`: backslashes on Windows).
fn settings_folder(s: &Rc<JavaStatics>) -> Result<String, Fail> {
    let sep = std::path::MAIN_SEPARATOR;
    Ok(format!(
        "{}{sep}Server",
        s.cache_dir()?.replace('/', &sep.to_string())
    ))
}

/// String.length (UTF-16 units)
fn jlen(s: &str) -> usize {
    s.encode_utf16().count()
}

/// zombie.network.ServerSettingsManager.isValidName: non-empty, none of `/ \ : ; " .`, no "_zombies".
fn is_valid_name(name: Option<&str>) -> bool {
    match name {
        None | Some("") => false,
        Some(n) => {
            !(n.contains('/')
                || n.contains('\\')
                || n.contains(':')
                || n.contains(';')
                || n.contains('"')
                || n.contains('.'))
                && !n.contains("_zombies")
        }
    }
}

/// The global functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // LuaManager.GlobalObject.getServerSettingsManager: `ServerSettingsManager.instance`
        "getServerSettingsManager" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, instance(s))
        },
        _ => return None,
    })
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != SERVER_SETTINGS_MANAGER {
        return None;
    }
    Some(match name {
        // zombie.network.ServerSettingsManager.getSettingsFolder
        "getSettingsFolder" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&settings_folder(s)?))
        },
        // getNameInSettingsFolder: `getSettingsFolder() + File.separator + name`
        "getNameInSettingsFolder" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?.unwrap_or_else(|| "null".into());
            let p = format!("{}{}{name}", settings_folder(s)?, std::path::MAIN_SEPARATOR);
            ret_str(cf, Some(&p))
        },
        // settingsFolderPathValidLength: `folder.length() + 1 + filename.length() + LONGEST_SUFFIX_LENGTH < 260`
        "settingsFolderPathValidLength" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let f = string_arg_nn(cf, 1)?;
            let ok =
                jlen(&settings_folder(s)?) + SEPARATOR_LENGTH + jlen(&f) + LONGEST_SUFFIX_LENGTH
                    < MAX_PATH_LENGTH;
            ret_bool(cf, ok)
        },
        // settingsFolderNameValidLength: `filename.length() + LONGEST_SUFFIX_LENGTH < 255`
        "settingsFolderNameValidLength" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let f = string_arg_nn(cf, 1)?;
            ret_bool(cf, jlen(&f) + LONGEST_SUFFIX_LENGTH < MAX_FILENAME_LENGTH)
        },
        // settingsFolderValidLengthChecks: both of the above
        "settingsFolderValidLengthChecks" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let f = string_arg_nn(cf, 1)?;
            let ok =
                jlen(&settings_folder(s)?) + SEPARATOR_LENGTH + jlen(&f) + LONGEST_SUFFIX_LENGTH
                    < MAX_PATH_LENGTH
                    && jlen(&f) + LONGEST_SUFFIX_LENGTH < MAX_FILENAME_LENGTH;
            ret_bool(cf, ok)
        },
        // isValidName
        "isValidName" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?;
            ret_bool(cf, is_valid_name(name.as_deref()))
        },
        // readAllSettings: `settings.clear()`; a missing folder is made (mkdirs); else every non-directory
        // `<name>.ini` (not `_zombies.ini`, a valid name) becomes a ServerSettings: not ported
        "readAllSettings" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let dir = std::path::PathBuf::from(settings_folder(s)?);
            with_this!(
                cf,
                ServerSettingsManagerObject,
                m,
                m.settings.borrow_mut().clear()
            );
            if !dir.exists() {
                let _ = std::fs::create_dir_all(&dir);
                return Ok(0);
            }
            // a listing that fails is logged (ExceptionLogger) and leaves the list empty
            let Ok(entries) = std::fs::read_dir(&dir) else {
                return Ok(0);
            };
            for e in entries.flatten() {
                let file_name = e.file_name().to_string_lossy().into_owned();
                if !e.path().is_dir()
                    && file_name.ends_with(".ini")
                    && !file_name.ends_with("_zombies.ini")
                    && is_valid_name(Some(&file_name.replace(".ini", "")))
                {
                    return Err(Fail::Lua(Throwable::runtime(format!(
                        "not ported: ServerSettings({})",
                        file_name.replace(".ini", "")
                    ))));
                }
            }
            Ok(0)
        },
        // getSettingsCount
        "getSettingsCount" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let c = with_this!(
                cf,
                ServerSettingsManagerObject,
                m,
                m.settings.borrow().len()
            );
            ret_int(cf, c as i32)
        },
        // getSettingsByIndex: null out of range
        "getSettingsByIndex" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let o = with_this!(cf, ServerSettingsManagerObject, m, {
                usize::try_from(i)
                    .ok()
                    .and_then(|i| m.settings.borrow().get(i).cloned())
                    .unwrap_or(Object::Nil)
            });
            ret(cf, o)
        },
        // getSuffixes: filled on first use with the five settings file suffixes
        "getSuffixes" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let list = with_this!(cf, ServerSettingsManagerObject, m, m.suffixes.clone());
            if list.0.borrow().is_empty() {
                for x in [
                    ".ini",
                    "_SandboxVars.lua",
                    "_spawnpoints.lua",
                    "_spawnregions.lua",
                    "_zombies.ini",
                ] {
                    list.0.borrow_mut().push(Object::str(x));
                }
            }
            ret(cf, ud(list))
        },
        _ => return None,
    })
}
