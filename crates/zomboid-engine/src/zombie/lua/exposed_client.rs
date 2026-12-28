//! The exposed API the game's `media/lua/client` reaches while loading (measured with LuaLoadCallsProbe): the
//! music configuration (MusicIntensityConfig, MusicThreatConfig), the controller bindings (CharacterInputBindingSet,
//! CharacterJoypadButtonBinding, the Joypad* enums, the controller slots), the UI fonts of TextManager, Core's
//! font size, button style and gamepad preset options, the window states, org.joml.Vector3f,
//! DebugType's log calls and a few constant globals. Same conventions as `exposed_methods`.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_methods::{
    arg_count_error, bool_arg, float_arg, int_arg, ret, ret_bool, ret_float, ret_int, ret_str,
    singleton, string_arg, type_error, ud, with_this, CoreObject,
};
use super::exposed_world::{enum_arg, state_object, table_impl_arg};
use super::exposer::{class_named, Fail, Imp, JavaEnum, JavaStatics, Ret};
use crate::org::joml::vector3f::Vector3f;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::audio::music_intensity_config::MusicIntensityConfig;
use crate::zombie::audio::music_threat_config::MusicThreatConfig;
use crate::zombie::characters::character_input_binding_set::CharacterInputBindingSet;
use crate::zombie::characters::character_joypad_axis2d_binding::{
    self, CONSTANTS as AXIS2D_BINDINGS,
};
use crate::zombie::characters::character_joypad_button_binding::{
    self, CONSTANTS as BUTTON_BINDINGS,
};
use crate::zombie::core::input::input;
use crate::zombie::input::{joypad_axis1d, joypad_axis2d, joypad_button};
use crate::zombie::ui::text_manager::TextManager;

state_object!(
    MusicIntensityConfigObject,
    MusicIntensityConfig,
    "zombie.audio.MusicIntensityConfig"
);
state_object!(
    MusicThreatConfigObject,
    MusicThreatConfig,
    "zombie.audio.MusicThreatConfig"
);
state_object!(TextManagerObject, TextManager, "zombie.ui.TextManager");

/// org.joml.Vector3f as a Lua value.
pub struct Vector3fObject(pub RefCell<Vector3f>);

impl Userdata for Vector3fObject {
    fn class(&self) -> &'static JavaClass {
        class_named("org.joml.Vector3f")
    }
    fn java_to_string(&self) -> String {
        self.0.borrow().java_to_string()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The singletons whose state this module keeps; `None` for the others.
pub fn make_singleton(class: &str) -> Option<Object> {
    Some(match class {
        "zombie.audio.MusicIntensityConfig" => ud(Rc::new(MusicIntensityConfigObject::default())),
        "zombie.audio.MusicThreatConfig" => ud(Rc::new(MusicThreatConfigObject::default())),
        "zombie.ui.TextManager" => ud(Rc::new(TextManagerObject::default())),
        _ => return None,
    })
}

fn the(s: &Rc<JavaStatics>, class: &str) -> Object {
    singleton(s, class_named(class))
}

/// The argument count check of LuaJavaInvoker.prepareCall for a static method with `params` parameters: fewer
/// arguments fail, and so do more, except one argument to a method without parameters (a `Class:method()` call
/// of a static method).
pub(super) fn static_args(n: i32, params: i32) -> Result<(), Fail> {
    if n < params || (n != params && !(n == 1 && params == 0)) {
        return Err(arg_count_error(params, n));
    }
    Ok(())
}

/// An enum constant `name` of `class` as the exposer published it (one object per constant); nil for null.
pub(super) fn enum_constant(s: &Rc<JavaStatics>, class: &str, name: Option<&str>) -> Object {
    name.map_or(Object::Nil, |n| s.field(class, n))
}

/// The JavaEnum receiver of an enum's instance method.
fn enum_this(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) if u.as_any().is::<JavaEnum>() => Ok(u),
        o => Err(type_error("Enum", &o)),
    }
}

fn ordinal_of(u: &Rc<dyn Userdata>) -> usize {
    u.as_any()
        .downcast_ref::<JavaEnum>()
        .map_or(0, |e| usize::try_from(e.ordinal).unwrap_or(0))
}

/// The name of an enum argument of class `class` (`simple` is its simple name), or None for nil.
fn enum_name(
    cf: &FrameRef,
    i: i32,
    class: &str,
    simple: &str,
) -> Result<Option<&'static str>, Fail> {
    Ok(enum_arg(cf, i, class, simple)?
        .and_then(|u| u.as_any().downcast_ref::<JavaEnum>().map(|e| e.name)))
}

/// The written ones of LuaManager.GlobalObject's global functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // SteamUtils.isSteamModeEnabled: `steamEnabled`, set by SteamUtils.init (the game's startup, with
        // -Dzomboid.steam=1); false before it.
        "getSteamModeActive" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_bool(cf, false)
        },
        // LuaManager.GlobalObject.isPublicServerListAllowed: `isDebugEnabled()` (Core.debug) gives true, else
        // `SteamUtils.isSteamModeEnabled() ? isSteamServerBrowserEnabled() : true`; Steam mode is off (above)
        "isPublicServerListAllowed" => |s, _, cf, n| {
            static_args(n, 0)?;
            let steam_mode_enabled = false;
            if s.debug {
                return ret_bool(cf, true);
            }
            if steam_mode_enabled {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: LuaManager.GlobalObject.isSteamServerBrowserEnabled",
                )));
            }
            ret_bool(cf, true)
        },
        // LuaManager.GlobalObject.getControllerCount: GameWindow.GameInput.getControllerCount
        "getControllerCount" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_int(cf, input::get_controller_count())
        },
        // LuaManager.GlobalObject.isControllerConnected
        "isControllerConnected" => |_, _, cf, n| {
            static_args(n, 1)?;
            let index = int_arg(cf, 0)?;
            let connected = index >= 0
                && index <= input::get_controller_count()
                && input::get_controller(index).is_some();
            ret_bool(cf, connected)
        },
        // LuaManager.GlobalObject.triggerEvent(String[, Object x 1..4]) -> LuaEventManager.triggerEvent (with
        // parameters through triggerEventGarbage, which only calls triggerEvent): the event's callbacks with the
        // parameters, protected, on this thread (their errors only reach the log). A nil event name and the
        // off-main-thread QueueEvent branch are not ported.
        "triggerEvent" => |s, thread, cf, n| {
            let event = if (1..=5).contains(&n) {
                string_arg(cf, 0)?
            } else {
                None
            };
            let Some(event) = event else {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: LuaManager$GlobalObject.triggerEvent with these arguments",
                )));
            };
            let params: Vec<Object> = (1..n).map(|i| cf.get(i)).collect();
            let env = s.env()?;
            s.events.trigger_event(&event, &env, thread, &params)?;
            Ok(0)
        },
        // SteamUtils.isOverlayEnabled: `steamEnabled && n_IsOverlayEnabled()`; false without Steam.
        "isSteamOverlayEnabled" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_bool(cf, false)
        },
        // LuaManager.GlobalObject.getLatestSave: a new table of the lines of <cache dir>/latestSave.ini (1..n); an
        // empty table when it cannot be opened or read (BufferedReader.readLine: \n, \r or \r\n end a line).
        "getLatestSave" => |s, _, cf, n| {
            static_args(n, 0)?;
            let t = s.platform.new_table();
            let path = std::path::Path::new(&s.cache_dir()?).join("latestSave.ini");
            if let Ok(bytes) = std::fs::read(path) {
                let text = String::from_utf8_lossy(&bytes);
                let mut lines: Vec<&str> = Vec::new();
                let mut rest: &str = &text;
                while !rest.is_empty() {
                    match rest.find(['\n', '\r']) {
                        Some(i) => {
                            lines.push(&rest[..i]);
                            let skip = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
                            rest = &rest[i + skip..];
                        }
                        None => {
                            lines.push(rest);
                            rest = "";
                        }
                    }
                }
                for (i, line) in lines.iter().enumerate() {
                    KahluaTableImpl::rawset(&t, Object::Number((i + 1) as f64), Object::str(line));
                }
            }
            ret(cf, Object::Table(t))
        },
        // LuaManager.GlobalObject.getFullSaveDirectoryTable: `<cache>/Saves` (made when missing), each folder in it but
        // "Multiplayer" gives its sub-folders (getSaveDirectory, which makes a missing folder: it is listed, so it
        // exists); newest first (File.lastModified, a stable sort); the items "<folder>/<save>" at 1..n.
        "getFullSaveDirectoryTable" => |s, _, cf, n| {
            static_args(n, 0)?;
            let t = s.platform.new_table();
            let saves = std::path::Path::new(&s.cache_dir()?).join("Saves");
            // ZomboidFileSystem.getSaveDir: ensureFolderExists(<cache>/Saves)
            if !saves.is_dir() {
                let _ = std::fs::create_dir_all(&saves);
            }
            let Ok(entries) = std::fs::read_dir(&saves) else {
                return ret(cf, Object::Table(t));
            };
            let mut saved_games: Vec<(std::path::PathBuf, i64)> = Vec::new();
            for entry in entries.flatten() {
                let folder = entry.path();
                if folder.is_dir() && entry.file_name() != "Multiplayer" {
                    // getSaveDirectory(folder): validatePrefix passes (the folder is under the cache dir)
                    let Ok(subs) = std::fs::read_dir(&folder) else {
                        // `savedGames.addAll(null)`
                        return Err(Fail::Java(Throwable::Java {
                            class: "java.lang.NullPointerException",
                            message: None,
                        }));
                    };
                    for sub in subs.flatten() {
                        let p = sub.path();
                        if p.is_dir() {
                            // File.lastModified: milliseconds since the epoch, 0 when unreadable
                            let ms = std::fs::metadata(&p)
                                .and_then(|m| m.modified())
                                .ok()
                                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                                .map_or(0, |d| d.as_millis() as i64);
                            saved_games.push((p, ms));
                        }
                    }
                }
            }
            // comparingLong(File::lastModified).reversed(): List.sort is stable
            saved_games.sort_by_key(|g| std::cmp::Reverse(g.1));
            for (i, (file, _)) in saved_games.iter().enumerate() {
                let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
                let parent = file
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned());
                let item = format!(
                    "{}{}{}",
                    parent.unwrap_or_default(),
                    std::path::MAIN_SEPARATOR,
                    name.unwrap_or_default()
                );
                KahluaTableImpl::rawset(&t, Object::Number((i + 1) as f64), Object::str(&item));
            }
            ret(cf, Object::Table(t))
        },
        "isDemo" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_bool(cf, false)
        },
        // BoxedStaticValues.toDouble(256.0) / (8.0)
        "getCellSizeInSquares" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret(cf, Object::Number(256.0))
        },
        "getChunkSizeInSquares" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret(cf, Object::Number(8.0))
        },
        "getMaxActivePlayers" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_int(cf, 4)
        },
        // GameWindow.GameInput.getControllerCount() is the 16 controller slots of zombie.core.input.Input; a slot
        // holds a Controller once GLFW reports one (Input.checkConnectDisconnect, the game loop), so every slot is
        // null here and the count of a slot is 0.
        "getButtonCount" => |_, _, cf, n| {
            static_args(n, 1)?;
            int_arg(cf, 0)?;
            ret_int(cf, 0)
        },
        // JoypadManager.isJoypadConnected: `GameInput.getController(index) != null` for 0 <= index < 16.
        "isJoypadConnected" => |_, _, cf, n| {
            static_args(n, 1)?;
            int_arg(cf, 0)?;
            ret_bool(cf, false)
        },
        _ => return None,
    })
}

/// The static methods this module owns.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.ai.states.CloseWindowState", "instance") => {
            |s, _, cf, _| ret(cf, the(s, "zombie.ai.states.CloseWindowState"))
        }
        ("zombie.ai.states.OpenWindowState", "instance") => {
            |s, _, cf, _| ret(cf, the(s, "zombie.ai.states.OpenWindowState"))
        }
        ("zombie.audio.MusicIntensityConfig", "getInstance") => {
            |s, _, cf, _| ret(cf, the(s, "zombie.audio.MusicIntensityConfig"))
        }
        ("zombie.audio.MusicThreatConfig", "getInstance") => {
            |s, _, cf, _| ret(cf, the(s, "zombie.audio.MusicThreatConfig"))
        }
        // The CharacterInputBindingSet[] becomes a new table 1..n (KahluaArrayConverter).
        ("zombie.characters.CharacterInputBindingSet", "getLoadedBindingSets") => |s, _, cf, n| {
            static_args(n, 0)?;
            let dir = s.cache_dir()?;
            let mut b = s.state.input_bindings.borrow_mut();
            let sets = b.get_loaded_binding_sets(&dir)?;
            ret(cf, binding_sets_table(s, sets))
        },
        ("zombie.characters.CharacterInputBindingSet", "reloadAll") => |s, _, cf, n| {
            static_args(n, 0)?;
            let dir = s.cache_dir()?;
            let mut b = s.state.input_bindings.borrow_mut();
            let sets = b.reload_all(&dir)?;
            ret(cf, binding_sets_table(s, sets))
        },
        ("zombie.characters.CharacterInputBindingSet", "saveAll") => |s, _, cf, n| {
            static_args(n, 0)?;
            let dir = s.cache_dir()?;
            let ok = s.state.input_bindings.borrow_mut().save_all(&dir)?;
            ret(cf, Object::Boolean(ok))
        },
        ("zombie.characters.CharacterInputBindingSet", "resetAllToDefault") => |s, _, _, n| {
            static_args(n, 0)?;
            s.state.input_bindings.borrow_mut().reset_all_to_default();
            Ok(0)
        },
        ("zombie.characters.CharacterJoypadButtonBinding", "setAllToDefault") => |s, _, _, n| {
            static_args(n, 0)?;
            s.state
                .input_bindings
                .borrow_mut()
                .button_bindings
                .set_all_to_default();
            Ok(0)
        },
        ("zombie.characters.CharacterJoypadAxis2dBinding", "setAllToDefault") => |s, _, _, n| {
            static_args(n, 0)?;
            s.state
                .input_bindings
                .borrow_mut()
                .axis2d_bindings
                .set_all_to_default();
            Ok(0)
        },
        // Vector3f() only; the other 11 constructors are not ported.
        ("org.joml.Vector3f", "new") => |_, _, cf, n| {
            if n != 0 {
                return Err(Fail::Lua(Throwable::runtime(format!(
                    "not ported: org.joml.Vector3f.new with {n} arguments"
                ))));
            }
            ret(
                cf,
                ud(Rc::new(Vector3fObject(RefCell::new(Vector3f::default())))),
            )
        },
        // The JoypadButton[] / JoypadAxis1d[] / JoypadAxis2d[] values become a new table 1..n (KahluaArrayConverter).
        ("zombie.input.JoypadButton", "getButtons") => |s, _, cf, n| {
            static_args(n, 0)?;
            let names = crate::zombie::input::joypad_button::get_buttons();
            ret(cf, enum_array(s, "zombie.input.JoypadButton", names))
        },
        ("zombie.input.JoypadAxis1d", "getAxes") => |s, _, cf, n| {
            static_args(n, 0)?;
            let names = crate::zombie::input::joypad_axis1d::get_axes();
            ret(cf, enum_array(s, "zombie.input.JoypadAxis1d", names))
        },
        ("zombie.input.JoypadAxis2d", "getAxes") => |s, _, cf, n| {
            static_args(n, 0)?;
            let names = crate::zombie::input::joypad_axis2d::get_axes();
            ret(cf, enum_array(s, "zombie.input.JoypadAxis2d", names))
        },
        // findBindings(JoypadButton | JoypadAxis1d | JoypadAxis2d) through MultiLuaJavaInvoker, by the argument's
        // class; the CharacterJoypadButtonBinding[] becomes a new table 1..n (KahluaArrayConverter).
        ("zombie.characters.CharacterJoypadButtonBinding", "findBindings") => |s, _, cf, n| {
            static_args(n, 1)?;
            let class = match cf.get(0) {
                Object::Userdata(u) => u.as_any().downcast_ref::<JavaEnum>().map(|e| e.class.name),
                _ => None,
            };
            let b = s.state.input_bindings.borrow();
            let b = &b.button_bindings;
            let found =
                match class {
                    Some(c @ "zombie.input.JoypadButton") => {
                        b.find_bindings_button(enum_name(cf, 0, c, "JoypadButton")?)
                    }
                    Some(c @ "zombie.input.JoypadAxis1d") => {
                        b.find_bindings_axis1d(enum_name(cf, 0, c, "JoypadAxis1d")?)
                    }
                    Some(c @ "zombie.input.JoypadAxis2d") => {
                        b.find_bindings_axis2d(enum_name(cf, 0, c, "JoypadAxis2d")?)
                    }
                    _ => return Err(Fail::Lua(Throwable::runtime(
                        "not ported: CharacterJoypadButtonBinding.findBindings with this argument",
                    ))),
                };
            let names: Vec<&str> = found.iter().map(|&i| BUTTON_BINDINGS[i].0).collect();
            ret(
                cf,
                enum_array(s, "zombie.characters.CharacterJoypadButtonBinding", &names),
            )
        },
        ("zombie.characters.CharacterJoypadAxis2dBinding", "findBindings") => |s, _, cf, n| {
            static_args(n, 1)?;
            let axis = enum_name(cf, 0, "zombie.input.JoypadAxis2d", "JoypadAxis2d")?;
            let found = s
                .state
                .input_bindings
                .borrow()
                .axis2d_bindings
                .find_bindings(axis);
            let names: Vec<&str> = found.iter().map(|&i| AXIS2D_BINDINGS[i].0).collect();
            ret(
                cf,
                enum_array(s, "zombie.characters.CharacterJoypadAxis2dBinding", &names),
            )
        },
        _ => return None,
    })
}

/// KahluaArrayConverter: an array of the enum `class`'s constants as a new table with the elements at 1..n.
fn enum_array(s: &Rc<JavaStatics>, class: &str, names: &[&str]) -> Object {
    let t = s.platform.new_table();
    for (i, name) in (1..).zip(names) {
        KahluaTableImpl::rawset(
            &t,
            Object::Number(f64::from(i)),
            enum_constant(s, class, Some(name)),
        );
    }
    Object::Table(t)
}

/// KahluaArrayConverter: a Java array as a new table with the elements at 1..n. A loaded set has no Lua form yet
/// (none can be loaded, see CharacterInputBindingSet.reloadAll).
fn binding_sets_table(s: &Rc<JavaStatics>, sets: &[CharacterInputBindingSet]) -> Object {
    let t = s.platform.new_table();
    debug_assert!(sets.is_empty());
    Object::Table(t)
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // org.joml.Vector3f.x / y / z
        ("org.joml.Vector3f", "x") => |_, _, cf, n| {
            want_self_args(n, 0)?;
            with_this!(cf, Vector3fObject, o, ret_float(cf, o.0.borrow().x))
        },
        ("org.joml.Vector3f", "y") => |_, _, cf, n| {
            want_self_args(n, 0)?;
            with_this!(cf, Vector3fObject, o, ret_float(cf, o.0.borrow().y))
        },
        ("org.joml.Vector3f", "z") => |_, _, cf, n| {
            want_self_args(n, 0)?;
            with_this!(cf, Vector3fObject, o, ret_float(cf, o.0.borrow().z))
        },
        // ---- MusicIntensityConfig / MusicThreatConfig ----
        ("zombie.audio.MusicIntensityConfig", "initEvents") => |_, _, cf, n| {
            want_self_args(n, 1)?;
            let t = table_impl_arg(cf, 1)?;
            with_this!(cf, MusicIntensityConfigObject, o, {
                let t = t.ok_or_else(npe_java)?;
                o.0.borrow_mut().init_events(&t)?;
                Ok(0)
            })
        },
        ("zombie.audio.MusicThreatConfig", "initStatuses") => |_, _, cf, n| {
            want_self_args(n, 1)?;
            let t = table_impl_arg(cf, 1)?;
            with_this!(cf, MusicThreatConfigObject, o, {
                let t = t.ok_or_else(npe_java)?;
                o.0.borrow_mut().init_statuses(&t)?;
                Ok(0)
            })
        },
        ("zombie.audio.MusicThreatConfig", "getStatusCount") => |_, _, cf, n| {
            want_self_args(n, 0)?;
            with_this!(
                cf,
                MusicThreatConfigObject,
                o,
                ret_int(cf, o.0.borrow().get_status_count())
            )
        },
        ("zombie.audio.MusicThreatConfig", "getStatusIntensity") => |_, _, cf, n| {
            want_self_args(n, 1)?;
            let id = string_arg(cf, 1)?;
            with_this!(cf, MusicThreatConfigObject, o, {
                let v = id.map_or(0.0, |id| o.0.borrow().get_status_intensity(&id));
                ret_float(cf, v)
            })
        },
        ("zombie.audio.MusicThreatConfig", "getStatusIntensityOverride") => |_, _, cf, n| {
            want_self_args(n, 1)?;
            let id = string_arg(cf, 1)?;
            with_this!(cf, MusicThreatConfigObject, o, {
                let v = id.map_or(0.0, |id| o.0.borrow().get_status_intensity_override(&id));
                ret_float(cf, v)
            })
        },
        ("zombie.audio.MusicThreatConfig", "isStatusIntensityOverridden") => |_, _, cf, n| {
            want_self_args(n, 1)?;
            let id = string_arg(cf, 1)?;
            with_this!(cf, MusicThreatConfigObject, o, {
                let v = id.is_some_and(|id| o.0.borrow().is_status_intensity_overridden(&id));
                ret_bool(cf, v)
            })
        },
        ("zombie.audio.MusicThreatConfig", "setStatusIntensityOverride") => |_, _, cf, n| {
            want_self_args(n, 2)?;
            let id = string_arg(cf, 1)?;
            let v = float_arg(cf, 2)?;
            with_this!(cf, MusicThreatConfigObject, o, {
                if let Some(id) = id {
                    o.0.borrow().set_status_intensity_override(&id, v);
                }
                Ok(0)
            })
        },
        // ---- TextManager (no font before TextManager.Init) ----
        ("zombie.ui.TextManager", "getCurrentCodeFont") => |s, _, cf, n| {
            want_self_args(n, 0)?;
            with_this!(cf, TextManagerObject, t, {
                let font = t.0.borrow().get_current_code_font();
                ret(cf, s.field("zombie.ui.UIFont", font.name()))
            })
        },
        ("zombie.ui.TextManager", "isUsingNonEnglishFonts") => |s, _, cf, n| {
            want_self_args(n, 0)?;
            let client = s.state.client.borrow().clone();
            let client = client.ok_or_else(super::exposed_methods::npe)?;
            let lang = client.translator.borrow_mut().get_language().name.clone();
            let v = crate::zombie::ui::text_manager::TextManager::is_using_non_english_fonts(
                &client.fs, &lang,
            );
            ret_bool(cf, v)
        },
        // ---- Core options ----
        ("zombie.core.Core", "getOptionFontSizeReal") => |_, _, cf, n| {
            want_self_args(n, 0)?;
            with_this!(
                cf,
                CoreObject,
                c,
                ret_int(cf, c.get_option_font_size_real())
            )
        },
        ("zombie.core.Core", "getOptionControllerButtonStyleString") => |_, _, cf, n| {
            want_self_args(n, 0)?;
            with_this!(
                cf,
                CoreObject,
                c,
                ret_str(cf, Some(c.get_option_controller_button_style_string()))
            )
        },
        ("zombie.core.Core", "setOptionActiveController") => |_, _, cf, n| {
            want_self_args(n, 2)?;
            let index = int_arg(cf, 1)?;
            let active = bool_arg(cf, 2)?;
            with_this!(cf, CoreObject, _c, {
                crate::zombie::core::core::set_option_active_controller(index, active);
                Ok(0)
            })
        },
        // ---- CharacterJoypadButtonBinding ----
        ("zombie.characters.CharacterJoypadButtonBinding", "setBinding") => {
            |s, _, cf, n| set_binding(s, cf, n)
        }
        ("zombie.characters.CharacterJoypadButtonBinding", "setDefault") => |s, _, cf, n| {
            want_self_args(n, 0)?;
            let o = ordinal_of(&enum_this(cf)?);
            s.state
                .input_bindings
                .borrow_mut()
                .button_bindings
                .set_default(o);
            Ok(0)
        },
        ("zombie.characters.CharacterJoypadButtonBinding", "getJoypadButton") => |s, _, cf, n| {
            want_self_args(n, 0)?;
            let o = ordinal_of(&enum_this(cf)?);
            let b = s
                .state
                .input_bindings
                .borrow()
                .button_bindings
                .get_joypad_button(o);
            ret(cf, enum_constant(s, "zombie.input.JoypadButton", b))
        },
        ("zombie.characters.CharacterJoypadButtonBinding", "getJoypadAxis1d") => |s, _, cf, n| {
            want_self_args(n, 0)?;
            let o = ordinal_of(&enum_this(cf)?);
            let b = s
                .state
                .input_bindings
                .borrow()
                .button_bindings
                .get_joypad_axis1d(o);
            ret(cf, enum_constant(s, "zombie.input.JoypadAxis1d", b))
        },
        ("zombie.characters.CharacterJoypadButtonBinding", "getJoypadAxis2d") => |s, _, cf, n| {
            want_self_args(n, 0)?;
            let o = ordinal_of(&enum_this(cf)?);
            let b = s
                .state
                .input_bindings
                .borrow()
                .button_bindings
                .get_joypad_axis2d(o);
            ret(cf, enum_constant(s, "zombie.input.JoypadAxis2d", b))
        },
        // zombie.input.JoypadButton.isDown(joypadBind): `JoypadManager.is*Pressed(joypadBind)`, which for a negative
        // index asks every joypad (anyJoypad) and otherwise the joypad of that slot (checkJoypad). The port connects
        // no controller (GameWindow.GameInput.getController is null for every slot), so no joypad answers: false.
        ("zombie.input.JoypadButton", "isDown") => |_, _, cf, n| {
            want_self_args(n, 1)?;
            let i = int_arg(cf, 1)?;
            joypad_slot(i, true)?;
            ret_bool(cf, false)
        },
        // zombie.input.JoypadAxis1d.getValue / JoypadAxis2d.getValueX, getValueY: `JoypadManager.getJoypadAxis`,
        // 0.0F without a joypad in that slot (no controller is ever connected in the port).
        ("zombie.input.JoypadAxis1d", "getValue")
        | ("zombie.input.JoypadAxis2d", "getValueX" | "getValueY") => |_, _, cf, n| {
            want_self_args(n, 1)?;
            let i = int_arg(cf, 1)?;
            joypad_slot(i, false)?;
            ret_float(cf, 0.0)
        },
        // zombie.input.JoypadAxis2d.isApplied: `JoypadManager.checkJoypad(joypadBind, is*AxisBeingApplied)`, false
        // without a joypad.
        ("zombie.input.JoypadAxis2d", "isApplied") => |_, _, cf, n| {
            want_self_args(n, 1)?;
            let i = int_arg(cf, 1)?;
            joypad_slot(i, false)?;
            ret_bool(cf, false)
        },
        (
            "zombie.input.JoypadButton"
            | "zombie.input.JoypadAxis1d"
            | "zombie.input.JoypadAxis2d"
            | "zombie.characters.CharacterJoypadButtonBinding"
            | "zombie.characters.CharacterJoypadAxis2dBinding",
            "getNameTranslationKey",
        ) => |_, _, cf, n| {
            want_self_args(n, 0)?;
            let this = enum_this(cf)?;
            let name = this.java_to_string();
            let key = match this.class().name {
                "zombie.input.JoypadButton" => joypad_button::get_name_translation_key(&name),
                "zombie.input.JoypadAxis1d" => joypad_axis1d::get_name_translation_key(&name),
                "zombie.input.JoypadAxis2d" => joypad_axis2d::get_name_translation_key(&name),
                "zombie.characters.CharacterJoypadButtonBinding" => {
                    character_joypad_button_binding::get_name_translation_key(&name)
                }
                _ => character_joypad_axis2d_binding::get_name_translation_key(&name),
            };
            ret_str(cf, Some(&key))
        },
        ("zombie.characters.CharacterJoypadButtonBinding", "getAxisMinThreshold") => {
            |s, _, cf, n| {
                want_self_args(n, 0)?;
                let o = ordinal_of(&enum_this(cf)?);
                let b = &s.state.input_bindings.borrow().button_bindings;
                ret_float(cf, b.get_axis_min_threshold(o))
            }
        }
        ("zombie.characters.CharacterJoypadButtonBinding", "getAxisMaxThreshold") => {
            |s, _, cf, n| {
                want_self_args(n, 0)?;
                let o = ordinal_of(&enum_this(cf)?);
                let b = &s.state.input_bindings.borrow().button_bindings;
                ret_float(cf, b.get_axis_max_threshold(o))
            }
        }
        ("zombie.characters.CharacterJoypadButtonBinding", "isAxisMaxThresholdInfinity") => {
            |s, _, cf, n| {
                want_self_args(n, 0)?;
                let o = ordinal_of(&enum_this(cf)?);
                let b = &s.state.input_bindings.borrow().button_bindings;
                ret_bool(cf, b.is_axis_max_threshold_infinity(o))
            }
        }
        // ---- CharacterJoypadAxis2dBinding ----
        ("zombie.characters.CharacterJoypadAxis2dBinding", "getJoypadAxis" | "getBinding") => {
            |s, _, cf, n| {
                want_self_args(n, 0)?;
                let o = ordinal_of(&enum_this(cf)?);
                let b = s.state.input_bindings.borrow().axis2d_bindings.binding[o];
                ret(cf, enum_constant(s, "zombie.input.JoypadAxis2d", b))
            }
        }
        ("zombie.characters.CharacterJoypadAxis2dBinding", "setBinding") => |s, _, cf, n| {
            want_self_args(n, 1)?;
            let axis = enum_name(cf, 1, "zombie.input.JoypadAxis2d", "JoypadAxis2d")?;
            let o = ordinal_of(&enum_this(cf)?);
            s.state.input_bindings.borrow_mut().axis2d_bindings.binding[o] = axis;
            Ok(0)
        },
        // ---- DebugType (the debug log; kept with the loader's log) ----
        ("zombie.debug.DebugType", "debugln" | "warn" | "error") => |s, _, cf, n| {
            if n < 2 {
                return Err(arg_count_error(1, n - 1));
            }
            let ty = cf.get(0).java_to_string();
            let msg = cf.get(1).java_to_string();
            s.loader.borrow_mut().log.push(format!("{ty}: {msg}"));
            Ok(0)
        },
        // DebugType.printStackTrace(LogSeverity, int, String, Object...) -> DebugLogStream.printStackTrace: the
        // message and the Java stack trace go to the debug log only (kept with the loader's log; the stack trace and
        // the isLogEnabled filter are not ported). The (), (String) overloads and format parameters are not ported.
        ("zombie.debug.DebugType", "printStackTrace") => |s, _, cf, n| {
            let severity = matches!(cf.get(1), Object::Userdata(u)
                if u.as_any().downcast_ref::<JavaEnum>().is_some_and(|e| e.class.name == "zombie.debug.LogSeverity"));
            if n != 4 || !severity || !matches!(cf.get(2), Object::Number(_)) {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: DebugType.printStackTrace with these arguments",
                )));
            }
            let ty = cf.get(0).java_to_string();
            let msg = string_arg(cf, 3)?;
            if let Some(msg) = msg {
                s.loader.borrow_mut().log.push(format!("{ty}: {msg}"));
            }
            Ok(0)
        },
        // DebugType.trace: the lowest log level, which the game does not print by default
        ("zombie.debug.DebugType", "trace") => |_, _, _, n| {
            if n < 2 {
                return Err(arg_count_error(1, n - 1));
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// The argument count check of an instance method with `params` parameters (after `self`).
fn want_self_args(n: i32, params: i32) -> Result<(), Fail> {
    super::exposed_methods::want_args(n, true, params)
}

/// zombie.input.JoypadManager.checkJoypad's slot lookup with no controller connected: -1 is no joypad;
/// `joypadsController[joypadIndex]` (16 slots) throws for any other index outside them. A button lookup
/// (`checkOrAnyJoypad`) asks every joypad for a negative index instead, which never throws.
fn joypad_slot(i: i32, button: bool) -> Result<(), Fail> {
    if (button && i < 0) || i == -1 || (0..16).contains(&i) {
        return Ok(());
    }
    Err(Throwable::Java {
        class: "java.lang.ArrayIndexOutOfBoundsException",
        message: Some(format!("Index {i} out of bounds for length 16")),
    }
    .into())
}

/// A NullPointerException inside the method.
fn npe_java() -> Fail {
    super::exposed_methods::npe()
}

/// CharacterJoypadButtonBinding.setBinding's five overloads through MultiLuaJavaInvoker: the overloads sorted by
/// parameter count (most first); one whose parameters are all instances of the arguments wins, else one whose
/// arguments convert (a number to a float parameter, nil to an object). Argument combinations no overload takes
/// are not ported (the original throws the last overload's argument failure or "No implementation found").
fn set_binding(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32) -> Ret {
    let this = enum_this(cf)?;
    let o = ordinal_of(&this);
    let is_enum = |i: i32, class: &str| match cf.get(i) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<JavaEnum>()
            .is_some_and(|e| e.class.name == class),
        _ => false,
    };
    let mut b = s.state.input_bindings.borrow_mut();
    let b = &mut b.button_bindings;
    match n - 1 {
        // setBinding(JoypadButton): an instance, or nil (converts to null)
        1 if is_enum(1, "zombie.input.JoypadButton") || cf.get(1).is_nil() => {
            let button = enum_name(cf, 1, "zombie.input.JoypadButton", "JoypadButton")?;
            b.set_binding_button(o, button);
        }
        // setBinding(JoypadAxis1d, float [, float]) / setBinding(JoypadAxis2d, float [, float])
        args @ (2 | 3) if is_enum(1, "zombie.input.JoypadAxis1d") => {
            let axis = enum_name(cf, 1, "zombie.input.JoypadAxis1d", "JoypadAxis1d")?;
            let min = float_arg(cf, 2)?;
            let max = if args == 3 {
                float_arg(cf, 3)?
            } else {
                f32::MAX
            };
            b.set_binding_axis1d(o, axis, min, max);
        }
        args @ (2 | 3) if is_enum(1, "zombie.input.JoypadAxis2d") => {
            let axis = enum_name(cf, 1, "zombie.input.JoypadAxis2d", "JoypadAxis2d")?;
            let min = float_arg(cf, 2)?;
            let max = if args == 3 {
                float_arg(cf, 3)?
            } else {
                f32::MAX
            };
            b.set_binding_axis2d(o, axis, min, max);
        }
        _ => {
            return Err(Fail::Lua(Throwable::runtime(
                "not ported: CharacterJoypadButtonBinding.setBinding with these arguments",
            )))
        }
    }
    Ok(0)
}
