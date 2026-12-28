//! The exposed API the scripts reach in a client whose startup ran (GameWindow.init and initShared before LoadDirBase,
//! the luagame oracle): the fonts TextManager.Init loaded, as AngelCodeFont objects and through TextManager's
//! measuring methods. Same conventions as `exposed_methods`.
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use super::exposed_client::TextManagerObject;
use super::exposed_inventory_item::try_get_texture;
use super::exposed_methods::SandboxOptionsObject;
use super::exposed_methods::{
    float_arg, hash, int_arg, npe, registry_id, ret, ret_bool, ret_float, ret_int, ret_str,
    string_arg, ud, want_args, with_this, ArrayListObject,
};
use super::exposed_world::enum_arg;
use super::exposer::{class_named, Fail, Imp, JavaEnum, JavaStatics, Ret};
use super::instance_item::{icons_for_texture, shared_texture, texture_value, HashSetObject};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::core::textures::texture::{PngSize, Texture, TextureRef};
use crate::zombie::inventory::item_picker_roll::{
    script_actual_weight, script_bool, script_complex, script_int, script_str,
};
use crate::zombie::network::server_options::{
    Kind as ServerKind, ServerOption, ServerOptions, Value as ServerValue,
};
use crate::zombie::sandbox_options::{Kind as SandboxKind, Value as SandboxValue};
use crate::zombie::sandbox_options_table::OPTIONS;
use crate::zombie::scripting::item::Value;
use crate::zombie::ui::text_manager::FontRef;
use crate::zombie::ui::ui_font::UIFont;

/// zombie.core.fonts.AngelCodeFont as a Lua value (one object per font, so that `==` sees the font's identity).
pub struct AngelCodeFontObject(pub FontRef);

impl Userdata for AngelCodeFontObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.fonts.AngelCodeFont")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.core.fonts.AngelCodeFont@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The Lua value of `font`: the same object each time.
pub(super) fn font_object(s: &Rc<JavaStatics>, font: &FontRef) -> Object {
    let mut fonts = s.state.fonts.borrow_mut();
    if let Some((_, o)) = fonts.iter().find(|(f, _)| Rc::ptr_eq(f, font)) {
        return Object::Userdata(o.clone());
    }
    let o = Rc::new(AngelCodeFontObject(font.clone()));
    fonts.push((font.clone(), o.clone()));
    Object::Userdata(o)
}

/// A UIFont parameter (null for nil).
pub(super) fn font_arg(cf: &FrameRef, i: i32) -> Result<Option<UIFont>, Fail> {
    Ok(enum_arg(cf, i, "zombie.ui.UIFont", "UIFont")?.map(|u| {
        let ordinal = u
            .as_any()
            .downcast_ref::<JavaEnum>()
            .map_or(0, |e| usize::try_from(e.ordinal).unwrap_or(0));
        UIFont::values()[ordinal]
    }))
}

/// A String parameter as Java's UTF-16 text (null for nil).
fn text_arg(cf: &FrameRef, i: i32) -> Result<Option<Rc<[u16]>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::String(s) => Ok(Some(s)),
        o => Err(super::exposed_methods::type_error("String", &o)),
    }
}

/// A NullPointerException (or another exception) of the ported TextManager: logged, nothing returned.
fn java_fail(m: String) -> Fail {
    if m == "java.lang.NullPointerException" {
        npe()
    } else {
        Fail::Lua(Throwable::runtime(m))
    }
}

/// zombie.core.textures.Texture as a Lua value (one object per texture).
pub struct TextureObject(pub TextureRef);

impl Userdata for TextureObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.textures.Texture")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.core.textures.Texture@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The Lua value of `t`: the same object each time.
pub(crate) fn texture_object(s: &Rc<JavaStatics>, t: &TextureRef) -> Object {
    let mut textures = s.state.textures.borrow_mut();
    let key = Rc::as_ptr(t) as usize;
    let o = textures
        .entry(key)
        .or_insert_with(|| Rc::new(TextureObject(t.clone())))
        .clone();
    Object::Userdata(o)
}

/// Runs `f` on a Texture receiver with the startup's texture state (its game folder and PNGSize).
fn with_texture(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: fn(&mut Texture, &Path, &mut PngSize) -> i32,
) -> Ret {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    with_this!(cf, TextureObject, t, {
        let mut textures = client.textures.borrow_mut();
        let root = textures.root().to_path_buf();
        let v = f(&mut t.0.borrow_mut(), &root, &mut textures.png_size);
        ret_int(cf, v)
    })
}

/// zombie.scripting.objects.Item as a Lua value: the index of the item script in the startup's ScriptManager (one
/// object per item).
pub struct ItemObject(pub usize);

impl Userdata for ItemObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.scripting.objects.Item")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.scripting.objects.Item@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The Lua value of item `i`: the same object each time.
pub(super) fn item_object(s: &Rc<JavaStatics>, i: usize) -> Object {
    let o = s
        .state
        .items
        .borrow_mut()
        .entry(i)
        .or_insert_with(|| Rc::new(ItemObject(i)))
        .clone();
    Object::Userdata(o)
}

/// Runs `f` on an Item receiver's script.
/// A colour of the script item, over 255
pub(super) fn script_color(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, field: &str) -> Ret {
    want_args(n, true, 0)?;
    let v = with_item(s, cf, |i| Ok(script_int(i, field)))?;
    ret_float(cf, v as f32 / 255.0)
}

/// zombie.ui.TextManager.WrapText
fn wrap_text(
    text: &str,
    max_width: i32,
    max_lines: i32,
    suffix: &str,
    measure: impl Fn(&str) -> Result<i32, Fail>,
) -> Result<String, Fail> {
    // String.split: no trailing empty strings, but the whole of a text without the separator
    let split = |t: &str, by: char| {
        let mut parts: Vec<String> = t.split(by).map(str::to_string).collect();
        while parts.len() > 1 && parts.last().is_some_and(String::is_empty) {
            parts.pop();
        }
        parts
    };
    let mut out: Vec<String> = Vec::new();
    let space = measure(" ")?;
    for line in split(&text.replace("\r\n", "\n"), '\n') {
        if measure(&line)? <= max_width {
            out.push(line);
            continue;
        }
        let words = split(&line, ' ');
        let mut new_line: Vec<String> = Vec::new();
        let mut length = 0;
        for (i, word) in words.iter().enumerate() {
            let new_length = length + measure(word)?;
            if new_length <= max_width {
                new_line.push(word.clone());
                length += measure(word)? + space;
            } else if !new_line.is_empty() {
                out.push(new_line.join(" "));
                new_line = vec![word.clone()];
                length = measure(word)? + space;
            } else {
                let chars: Vec<char> = word.chars().collect();
                let fit = f64::from(max_width) / f64::from(new_length) * chars.len() as f64;
                let per_line = (fit.floor() as i32 - 1).max(5) as usize;
                let mut parts = chars.chunks(per_line).map(String::from_iter);
                let last = parts.next_back().unwrap_or_default();
                out.extend(parts.map(|p| p + "-"));
                length = measure(&last)? + space;
                new_line.push(last);
            }
            if i == words.len() - 1 {
                out.push(new_line.join(" "));
                length = 0;
                new_line.clear();
            }
        }
    }
    if max_lines > 0 && out.len() > max_lines as usize {
        out.truncate(max_lines as usize);
        let last = &mut out[max_lines as usize - 1];
        if max_width - measure(last)? < measure(suffix)? {
            let keep = (last.chars().count()).saturating_sub(suffix.chars().count());
            *last = last.chars().take(keep).collect();
        }
        last.push_str(suffix);
    }
    Ok(out.join("\n"))
}

pub(super) fn with_item<R>(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&crate::zombie::scripting::item::Item) -> Result<R, Fail>,
) -> Result<R, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    with_this!(cf, ItemObject, o, f(&shared.scripts.items[o.0]))
}

/// Runs `f` on an Item receiver's foraging state: `canBeForaged` and `forageFocusCategories`.
fn with_forage(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&mut (bool, std::collections::BTreeSet<String>)),
) -> Ret {
    with_this!(cf, ItemObject, o, {
        f(s.state.forage_items.borrow_mut().entry(o.0).or_default());
        Ok(0)
    })
}

/// zombie.network.ServerOptions as a Lua value, with its option objects (one per option, made on first use).
pub struct ServerOptionsObject {
    pub options: Rc<RefCell<ServerOptions>>,
    objects: RefCell<Vec<Option<Rc<ServerOptionObject>>>>,
}

impl Userdata for ServerOptionsObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.network.ServerOptions")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.network.ServerOptions@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl ServerOptionsObject {
    /// The Lua value of option `i`: the same object each time.
    fn option(&self, i: usize) -> Object {
        let mut objects = self.objects.borrow_mut();
        if objects.len() <= i {
            objects.resize(i + 1, None);
        }
        let o = objects[i].get_or_insert_with(|| {
            Rc::new(ServerOptionObject {
                options: self.options.clone(),
                index: i,
            })
        });
        Object::Userdata(o.clone())
    }
}

/// A ServerOptions$*ServerOption of a ServerOptions object.
pub struct ServerOptionObject {
    pub options: Rc<RefCell<ServerOptions>>,
    pub index: usize,
}

impl Userdata for ServerOptionObject {
    fn class(&self) -> &'static JavaClass {
        let o = self.options.borrow();
        class_named(match o.options[self.index].def.kind {
            ServerKind::Boolean(_) => "zombie.network.ServerOptions$BooleanServerOption",
            ServerKind::Double { .. } => "zombie.network.ServerOptions$DoubleServerOption",
            ServerKind::Integer { .. } => "zombie.network.ServerOptions$IntegerServerOption",
            ServerKind::Enum { .. } => "zombie.network.ServerOptions$EnumServerOption",
            ServerKind::Str { .. } => "zombie.network.ServerOptions$StringServerOption",
            ServerKind::Text { .. } => "zombie.network.ServerOptions$TextServerOption",
        })
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class().name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Runs `f` on a server option receiver.
fn with_server_option(
    cf: &FrameRef,
    f: impl FnOnce(&ServerOption, &ServerOptionObject) -> Ret,
) -> Ret {
    with_this!(cf, ServerOptionObject, o, {
        let options = o.options.borrow();
        f(&options.options[o.index], o)
    })
}

/// The translator of the startup (a server option's tooltip in a Lua state made on its own is not ported).
fn with_translator<T>(
    s: &Rc<JavaStatics>,
    f: impl FnOnce(&mut crate::zombie::core::translator::Translator) -> Result<T, String>,
) -> Result<T, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(|| {
        Fail::Lua(Throwable::runtime(
            "not ported: Translator before loadFiles",
        ))
    })?;
    let mut t = client.translator.borrow_mut();
    f(&mut t).map_err(|e| Fail::Lua(Throwable::runtime(e)))
}

/// A SandboxOptions$*SandboxOption of SandboxOptions.instance (its index). The two StrongEnumSandboxOption
/// options are EnumSandboxOption to Lua (the class is not exposed; Kahlua takes the superclass's metatable).
/// An option of a SandboxOptions object (`owner`: SandboxOptions.instance or one of `SandboxOptions.new()`).
pub struct SandboxOptionObject {
    pub owner: Rc<dyn Userdata>,
    pub index: usize,
}

impl Userdata for SandboxOptionObject {
    fn class(&self) -> &'static JavaClass {
        class_named(match OPTIONS[self.index].kind {
            SandboxKind::Boolean(_) => "zombie.SandboxOptions$BooleanSandboxOption",
            SandboxKind::Double { .. } => "zombie.SandboxOptions$DoubleSandboxOption",
            SandboxKind::Integer { .. } => "zombie.SandboxOptions$IntegerSandboxOption",
            SandboxKind::Enum { .. } => "zombie.SandboxOptions$EnumSandboxOption",
            SandboxKind::Str { .. } => "zombie.SandboxOptions$StringSandboxOption",
        })
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class().name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The Lua value of option `i` of the SandboxOptions `owner`: the same object each time.
fn sandbox_option_object(s: &Rc<JavaStatics>, owner: &Rc<dyn Userdata>, i: usize) -> Object {
    let key = (Rc::as_ptr(owner) as *const () as usize, i);
    let o = s
        .state
        .sandbox_option_objects
        .borrow_mut()
        .entry(key)
        .or_insert_with(|| {
            Rc::new(SandboxOptionObject {
                owner: owner.clone(),
                index: i,
            })
        })
        .clone();
    Object::Userdata(o)
}

/// Runs `f` on a SandboxOptions receiver's options.
fn with_sandbox_options(
    cf: &FrameRef,
    f: impl FnOnce(&crate::zombie::sandbox_options::SandboxOptions) -> Ret,
) -> Ret {
    with_this!(cf, SandboxOptionsObject, o, f(&o.0.borrow()))
}

/// The SandboxOptions an option receiver belongs to (its Lua value) and the option's index.
fn option_owner(cf: &FrameRef) -> Result<(Rc<dyn Userdata>, usize), Fail> {
    Ok(with_this!(
        cf,
        SandboxOptionObject,
        o,
        (o.owner.clone(), o.index)
    ))
}

/// Runs `f` on a sandbox option receiver: its SandboxOptions and the option's index.
fn with_sandbox_option(
    _s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&crate::zombie::sandbox_options::SandboxOptions, usize) -> Ret,
) -> Ret {
    let (owner, i) = option_owner(cf)?;
    let o = owner
        .as_any()
        .downcast_ref::<SandboxOptionsObject>()
        .ok_or_else(npe)?;
    let options = o.0.borrow();
    f(&options, i)
}

/// The methods every sandbox option class has (from ConfigOption and SandboxOptions.SandboxOption).
fn sandbox_option_method(name: &str) -> Option<Imp> {
    Some(match name {
        "asConfigOption" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            {
                option_owner(cf)?;
                ret(cf, cf.get(0))
            }
        },
        "getName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_option(s, cf, |_, i| ret_str(cf, Some(OPTIONS[i].name)))
        },
        "getType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_option(s, cf, |o, i| ret_str(cf, Some(o.get_type(i))))
        },
        "getValueAsString" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_option(s, cf, |o, i| ret_str(cf, Some(&o.value_as_string(i))))
        },
        // Boolean/Double/Integer/StringConfigOption.isValidString (an enum's is the integer's, from 1; a text option of
        // the sandbox has no list of `values`)
        "isValidString" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            with_sandbox_option(s, cf, |o, i| {
                let is_int = |min: i32, max: i32| {
                    v.as_deref()
                        .and_then(crate::java::parse_int)
                        .is_some_and(|v| (min..=max).contains(&v))
                };
                let b = match o.defs()[i].kind {
                    SandboxKind::Boolean(_) => v.as_deref().is_some_and(|v| {
                        ["true", "false", "1", "0"]
                            .iter()
                            .any(|k| v.eq_ignore_ascii_case(k))
                    }),
                    SandboxKind::Double { min, max, .. } => match v.as_deref() {
                        // Double.parseDouble(null): not the exception the original catches
                        None => return Err(npe()),
                        Some(v) => crate::zombie::sandbox_options::parse_double(v)
                            .is_some_and(|v| v >= min && v <= max),
                    },
                    SandboxKind::Integer { min, max, .. } => is_int(min, max),
                    SandboxKind::Enum { num_values, .. } => is_int(1, num_values),
                    SandboxKind::Str { .. } => true,
                };
                ret_bool(cf, b)
            })
        },
        // isCustom: only CustomSandboxOptions (mods) sets it
        "isCustom" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_option(s, cf, |_, _| ret(cf, Object::Boolean(false)))
        },
        // getPageName: only setPageName (custom options) sets it
        "getPageName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_option(s, cf, |_, _| ret(cf, Object::Nil))
        },
        "getDefaultValue" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_option(s, cf, |o, i| match o.default_value(i) {
                SandboxValue::Boolean(b) => ret(cf, Object::Boolean(*b)),
                SandboxValue::Double(d) => ret(cf, Object::Number(*d)),
                SandboxValue::Integer(v) => ret_int(cf, *v),
                SandboxValue::Str(v) => ret_str(cf, Some(v)),
            })
        },
        "getTranslatedName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (owner, i) = option_owner(cf)?;
            let instance = owner
                .as_any()
                .downcast_ref::<SandboxOptionsObject>()
                .ok_or_else(npe)?;
            let name = with_translator(s, |t| instance.0.borrow().get_translated_name(i, t))?;
            ret_str(cf, Some(&name))
        },
        "getTooltip" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (owner, i) = option_owner(cf)?;
            let instance = owner
                .as_any()
                .downcast_ref::<SandboxOptionsObject>()
                .ok_or_else(npe)?;
            let tip = with_translator(s, |t| instance.0.borrow().get_tooltip(i, t))?;
            ret_str(cf, tip.as_deref())
        },
        _ => return None,
    })
}

/// The value of a server option class's methods: every ServerOptions$*ServerOption.
const SERVER_OPTION_CLASSES: [&str; 6] = [
    "zombie.network.ServerOptions$BooleanServerOption",
    "zombie.network.ServerOptions$DoubleServerOption",
    "zombie.network.ServerOptions$IntegerServerOption",
    "zombie.network.ServerOptions$EnumServerOption",
    "zombie.network.ServerOptions$StringServerOption",
    "zombie.network.ServerOptions$TextServerOption",
];

/// The methods every server option class has (from ConfigOption and ServerOptions.ServerOption).
fn server_option_method(name: &str) -> Option<Imp> {
    Some(match name {
        // asConfigOption: the option itself
        "asConfigOption" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ServerOptionObject, _o, ret(cf, cf.get(0)))
        },
        "getName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_server_option(cf, |o, _| ret_str(cf, Some(o.def.name)))
        },
        "getType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_server_option(cf, |o, _| ret_str(cf, Some(o.get_type())))
        },
        "getValueAsString" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_server_option(cf, |o, _| ret_str(cf, Some(&o.get_value_as_string())))
        },
        // getDefaultValue: boolean, double, int (a Lua number) or String
        "getDefaultValue" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_server_option(cf, |o, _| match &o.default {
                ServerValue::Boolean(b) => ret(cf, Object::Boolean(*b)),
                ServerValue::Double(d) => ret(cf, Object::Number(*d)),
                ServerValue::Integer(i) => ret_int(cf, *i),
                ServerValue::Str(v) => ret_str(cf, Some(v)),
            })
        },
        "getTooltip" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (options, index) =
                with_this!(cf, ServerOptionObject, o, (o.options.clone(), o.index));
            let tip = with_translator(s, |t| options.borrow().options[index].get_tooltip(t))?;
            ret_str(cf, tip.as_deref())
        },
        _ => return None,
    })
}

pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // Input.getKeyName(code)
        "getKeyName" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let code = int_arg(cf, 0)?;
            let Some(client) = s.state.client.borrow().clone() else {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: getKeyName without a client startup",
                )));
            };
            let name = crate::zombie::core::input::input::get_key_name(
                &client.keyboard.borrow(),
                &mut client.translator.borrow_mut(),
                code,
            )
            .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
            ret_str(cf, name.as_deref())
        },
        // TextureID.useFiltering = bUse: the filter new textures are made with (not observable headless)
        "useTextureFiltering" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 0)?;
            s.state.use_texture_filtering.set(b);
            Ok(0)
        },
        // Texture.getSharedTexture: the startup's packs and the game folder's files (null without the startup, as
        // in a Lua state made on its own)
        "getTexture" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?;
            let Some(client) = s.state.client.borrow().clone() else {
                return ret(cf, Object::Nil);
            };
            let t = client
                .textures
                .borrow_mut()
                .get_shared_texture(&client.fs, name.as_deref());
            match t {
                Some(t) => ret(cf, texture_object(s, &t)),
                None => ret(cf, Object::Nil),
            }
        },
        _ => return None,
    })
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // PerformanceSettings.getLockFPS / setLockFPS: the static `lockFps`
        ("zombie.core.PerformanceSettings", "getLockFPS") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let v = s.state.performance_settings.borrow().lock_fps;
            ret_int(cf, v)
        },
        ("zombie.core.PerformanceSettings", "setLockFPS") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = int_arg(cf, 0)?;
            s.state.performance_settings.borrow_mut().lock_fps = v;
            Ok(0)
        },
        // Texture.getWhite (zombie::core::textures::texture::Textures::get_white): the startup's texture state
        ("zombie.core.textures.Texture", "getWhite") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: Texture.getWhite without a client's startup",
                ))
            })?;
            // no render context: the first call's exception (logged by MethodCaller, nothing returned)
            let Some(t) = client.textures.borrow_mut().get_white(false) else {
                return Err(Fail::Java(Throwable::Java {
                    class: "zombie.core.opengl.RenderContextQueueException",
                    message: None,
                }));
            };
            ret(cf, texture_object(s, &t))
        },
        // ---- Translator ----
        // Translator.getAvailableLanguage: `Languages.instance.getLanguages()`, the same list every time
        ("zombie.core.Translator", "getAvailableLanguage") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: zombie.core.Translator.getAvailableLanguage".to_string(),
                ))
            })?;
            if let Some(list) = s.state.available_language.borrow().clone() {
                return ret(cf, ud(list));
            }
            let languages = client.translator.borrow_mut().get_available_language();
            let items = languages.iter().map(|l| language_object(s, l)).collect();
            let list = Rc::new(super::exposed_methods::ArrayListObject(RefCell::new(items)));
            *s.state.available_language.borrow_mut() = Some(list.clone());
            ret(cf, ud(list))
        },
        // Translator.getLanguage
        ("zombie.core.Translator", "getLanguage") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: zombie.core.Translator.getLanguage".to_string(),
                ))
            })?;
            let language = client.translator.borrow_mut().get_language();
            ret(cf, language_object(s, &language))
        },
        // Translator.setLanguage(Language); the int overload (an index into the list) for a number
        ("zombie.core.Translator", "setLanguage") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: zombie.core.Translator.setLanguage".to_string(),
                ))
            })?;
            let language = match cf.get(0) {
                Object::Number(id) => {
                    return client
                        .translator
                        .borrow_mut()
                        .set_language_id(id as i32)
                        .map(|()| 0)
                        .map_err(|e| Fail::Lua(Throwable::runtime(e)))
                }
                Object::Userdata(u) => u
                    .as_any()
                    .downcast_ref::<LanguageObject>()
                    .map(|l| l.0.clone()),
                _ => None,
            };
            client.translator.borrow_mut().set_language(language);
            Ok(0)
        },
        // ---- SystemDisabler ----
        ("zombie.SystemDisabler", "setDoCharacterStats") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 0)?;
            s.state.system_disabler.borrow_mut().do_character_stats = b;
            Ok(0)
        },
        ("zombie.SystemDisabler", "setDoZombieCreation") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 0)?;
            s.state.system_disabler.borrow_mut().do_zombie_creation = b;
            Ok(0)
        },
        ("zombie.SystemDisabler", "setDoSurvivorCreation") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 0)?;
            s.state.system_disabler.borrow_mut().do_survivor_creation = b;
            Ok(0)
        },
        ("zombie.SystemDisabler", "setDoPlayerCreation") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 0)?;
            s.state.system_disabler.borrow_mut().do_player_creation = b;
            Ok(0)
        },
        ("zombie.SystemDisabler", "setOverridePOVCharacters") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 0)?;
            s.state
                .system_disabler
                .borrow_mut()
                .do_override_pov_characters = b;
            Ok(0)
        },
        ("zombie.SystemDisabler", "setVehiclesEverywhere") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 0)?;
            s.state.system_disabler.borrow_mut().do_vehicles_everywhere = b;
            Ok(0)
        },
        ("zombie.SystemDisabler", "setWorldSyncEnable") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 0)?;
            s.state.system_disabler.borrow_mut().do_world_sync_enable = b;
            Ok(0)
        },
        ("zombie.SystemDisabler", "setEnableAdvancedSoundOptions") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 0)?;
            s.state
                .system_disabler
                .borrow_mut()
                .enable_advanced_sound_options = b;
            Ok(0)
        },
        ("zombie.SystemDisabler", "setUncappedFPS") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 0)?;
            s.state.system_disabler.borrow_mut().uncapped_fps = b;
            Ok(0)
        },
        ("zombie.SystemDisabler", "getEnableAdvancedSoundOptions") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let b = s
                .state
                .system_disabler
                .borrow()
                .enable_advanced_sound_options;
            super::exposed_methods::ret_bool(cf, b)
        },
        ("zombie.SystemDisabler", "getUncappedFPS") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let b = s.state.system_disabler.borrow().uncapped_fps;
            super::exposed_methods::ret_bool(cf, b)
        },
        ("zombie.SystemDisabler", "getDoMainLoopDealWithNetData") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let b = s
                .state
                .system_disabler
                .borrow()
                .do_main_loop_deal_with_net_data;
            super::exposed_methods::ret_bool(cf, b)
        },
        (
            "zombie.SystemDisabler",
            "getdoHighFriction" | "getdoVehicleLowRider" | "printDetailedInfo",
        ) => |_, _, cf, n| {
            want_args(n, false, 0)?;
            super::exposed_methods::ret_bool(cf, false)
        },
        ("zombie.SystemDisabler", "Reset") => |s, _, _, n| {
            want_args(n, false, 0)?;
            s.state.system_disabler.borrow_mut().reset();
            Ok(0)
        },
        // org.lwjglx.input.Keyboard.initKeyNames (MainOptions.onKeyboardLayoutChanged): the tables made again; without
        // a client startup there is no Keyboard to fill (nothing ran Keyboard.create)
        ("org.lwjglx.input.Keyboard", "initKeyNames") => |s, _, _, n| {
            want_args(n, false, 0)?;
            if let Some(c) = s.state.client.borrow().as_ref() {
                c.keyboard.borrow_mut().init_key_names();
            }
            Ok(0)
        },
        // Keyboard.isKeyDown(key) (org::lwjglx::input::keyboard::is_key_down): false for a key without a GLFW code,
        // else the headless glfwGetKey's NullPointerException
        ("org.lwjglx.input.Keyboard", "isKeyDown") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let key = int_arg(cf, 0)?;
            let down = crate::org::lwjglx::input::keyboard::is_key_down(key).map_err(|_| npe())?;
            ret(cf, Object::Boolean(down))
        },
        // GameKeyboard.setDoLuaKeyPressed(bool): the static `doLuaKeyPressed`
        ("zombie.input.GameKeyboard", "setDoLuaKeyPressed") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = match cf.get(0) {
                Object::Boolean(b) => b,
                o => return Err(super::exposed_methods::type_error("boolean", &o)),
            };
            s.state.keyboard.borrow_mut().do_lua_key_pressed = v;
            Ok(0)
        },
        // Keyboard.getKeyName(code): `keyName[code]` (null until Keyboard.create)
        ("org.lwjglx.input.Keyboard", "getKeyName") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let code = int_arg(cf, 0)?;
            // without a client startup nothing ran Keyboard.create: every entry is null
            let name = match s.state.client.borrow().as_ref() {
                Some(c) => c.keyboard.borrow().get_key_name(code),
                None => crate::org::lwjglx::input::keyboard::Keyboard::new().get_key_name(code),
            }
            .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
            ret_str(cf, name.as_deref())
        },
        // MapGroups(): empty groups and directories
        ("zombie.MapGroups", "new") => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, ud(Rc::new(MapGroupsObject::default())))
        },
        // MapGroups.addMissingVanillaDirectories(mapName)
        ("zombie.MapGroups", "addMissingVanillaDirectories") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?.ok_or_else(npe)?;
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: zombie.MapGroups.addMissingVanillaDirectories without a client startup",
                ))
            })?;
            let r = crate::zombie::map_groups::add_missing_vanilla_directories(&client.fs, &name);
            ret_str(cf, Some(&r))
        },
        // ServerOptions(): its random defaults come from Rand (the startup's RandStandard)
        ("zombie.network.ServerOptions", "new") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let Some(client) = s.state.client.borrow().clone() else {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: zombie.network.ServerOptions.new",
                )));
            };
            let options = ServerOptions::new(&mut client.rand_standard.borrow_mut());
            ret(
                cf,
                Object::Userdata(Rc::new(ServerOptionsObject {
                    options: Rc::new(RefCell::new(options)),
                    objects: RefCell::new(Vec::new()),
                })),
            )
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == "zombie.core.PerformanceSettings" {
        return performance_method(name);
    }
    if class == "zombie.core.Language" {
        return language_method(name);
    }
    if class.starts_with("zombie.SandboxOptions$") {
        if let Some(f) = sandbox_option_method(name) {
            return Some(f);
        }
    }
    if SERVER_OPTION_CLASSES.contains(&class) {
        if let Some(f) = server_option_method(name) {
            return Some(f);
        }
    }
    Some(match (class, name) {
        // ---- MapGroups ----
        ("zombie.MapGroups", "getNumberOfGroups") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, MapGroupsObject, m, {
                let v = m.0.borrow().get_number_of_groups();
                ret_int(cf, v)
            })
        },
        ("zombie.MapGroups", "getAllMapsInOrder") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, MapGroupsObject, m, {
                let names = m.0.borrow().get_all_maps_in_order();
                ret(cf, string_list(&names))
            })
        },
        ("zombie.MapGroups", "getMapDirectoriesInGroup") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            with_this!(cf, MapGroupsObject, m, {
                let names =
                    m.0.borrow()
                        .get_map_directories_in_group(i)
                        .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
                ret(cf, string_list(&names))
            })
        },
        ("zombie.MapGroups", "getMapConflicts") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?.ok_or_else(npe)?;
            with_this!(cf, MapGroupsObject, m, {
                match m.0.borrow().get_map_conflicts(&name) {
                    Some(c) => ret(cf, string_list(&c)),
                    None => ret(cf, Object::Nil),
                }
            })
        },
        // ---- DummySoundBank: BaseSoundBank.instance of a client without sound; every method does nothing ----
        ("zombie.audio.DummySoundBank", "addVoice") => |_, _, cf, n| {
            want_args(n, true, 3)?;
            string_arg(cf, 1)?;
            string_arg(cf, 2)?;
            float_arg(cf, 3)?;
            Ok(0)
        },
        ("zombie.audio.DummySoundBank", "addFootstep") => |_, _, cf, n| {
            want_args(n, true, 5)?;
            for i in 1..=5 {
                string_arg(cf, i)?;
            }
            Ok(0)
        },
        ("zombie.audio.DummySoundBank", "getVoice" | "getFootstep") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            string_arg(cf, 1)?;
            ret(cf, Object::Nil)
        },
        // ---- DummySoundManager: SoundManager.instance of a client without sound (UI sounds do nothing) ----
        ("zombie.DummySoundManager", "playUISound") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            string_arg(cf, 1)?;
            ret(cf, Object::Number(0.0))
        },
        ("zombie.DummySoundManager", "isPlayingUISound") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            ret(cf, Object::Boolean(false))
        },
        ("zombie.DummySoundManager", "stopUISound") => |_, _, _, n| {
            want_args(n, true, 1)?;
            Ok(0)
        },
        // ---- TextManager: the fonts of TextManager.Init (none before it: the NullPointerException) ----
        ("zombie.ui.TextManager", "getFontFromEnum") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let font = font_arg(cf, 1)?;
            with_this!(cf, TextManagerObject, t, {
                let f = t.0.borrow().get_font_from_enum(font);
                match f {
                    None => ret(cf, Object::Nil),
                    Some(f) => ret(cf, font_object(s, &f)),
                }
            })
        },
        ("zombie.ui.TextManager", "getFontHeight") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let font = font_arg(cf, 1)?;
            with_this!(cf, TextManagerObject, t, {
                let h = t.0.borrow().get_font_height(font).map_err(java_fail)?;
                ret_int(cf, h)
            })
        },
        // TextManager.MeasureFont (zombie::ui::text_manager)
        ("zombie.ui.TextManager", "MeasureFont") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let font = font_arg(cf, 1)?;
            with_this!(cf, TextManagerObject, t, {
                let h = t.0.borrow().measure_font(font).map_err(java_fail)?;
                ret_int(cf, h)
            })
        },
        ("zombie.ui.TextManager", "MeasureStringX") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let font = font_arg(cf, 1)?;
            let text = text_arg(cf, 2)?;
            with_this!(cf, TextManagerObject, t, {
                let w =
                    t.0.borrow()
                        .measure_string_x(font, text.as_deref())
                        .map_err(java_fail)?;
                ret_int(cf, w)
            })
        },
        ("zombie.ui.TextManager", "WrapText") => |_, _, cf, n| {
            let text = |i| {
                let units = text_arg(cf, i)?.ok_or_else(npe)?;
                Ok::<_, Fail>(String::from_utf16_lossy(&units))
            };
            let (max_lines, suffix) = if n == 4 {
                (-1, String::new())
            } else {
                want_args(n, true, 5)?;
                (int_arg(cf, 4)?, text(5)?)
            };
            let font = font_arg(cf, 1)?;
            let text = text(2)?;
            let width = int_arg(cf, 3)?;
            with_this!(cf, TextManagerObject, t, {
                let t = t.0.borrow();
                let measure = |x: &str| {
                    let units: Vec<u16> = x.encode_utf16().collect();
                    t.measure_string_x(font, Some(&units)).map_err(java_fail)
                };
                let out = wrap_text(&text, width, max_lines, &suffix, measure)?;
                ret_str(cf, Some(&out))
            })
        },
        ("zombie.ui.TextManager", "MeasureStringY") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let font = font_arg(cf, 1)?;
            let text = text_arg(cf, 2)?;
            with_this!(cf, TextManagerObject, t, {
                let h =
                    t.0.borrow()
                        .measure_string_y(font, text.as_deref())
                        .map_err(java_fail)?;
                ret_int(cf, h)
            })
        },
        // ---- Texture ----
        ("zombie.core.textures.Texture", "getWidth") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_texture(s, cf, Texture::get_width)
        },
        ("zombie.core.textures.Texture", "getHeight") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_texture(s, cf, Texture::get_height)
        },
        // Texture.getName: the `name` field
        ("zombie.core.textures.Texture", "getName") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, TextureObject, t, {
                let name = t.0.borrow().name.clone();
                ret_str(cf, Some(&name))
            })
        },
        // Texture.getOffsetX / getOffsetY: the `offsetX` / `offsetY` fields (no load)
        ("zombie.core.textures.Texture", "getOffsetX") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, TextureObject, t, {
                let v = t.0.borrow().offset_x as f32;
                super::exposed_methods::ret_float(cf, v)
            })
        },
        ("zombie.core.textures.Texture", "getOffsetY") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, TextureObject, t, {
                let v = t.0.borrow().offset_y as f32;
                super::exposed_methods::ret_float(cf, v)
            })
        },
        ("zombie.core.textures.Texture", "getWidthOrig") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_texture(s, cf, Texture::get_width_orig)
        },
        ("zombie.core.textures.Texture", "getHeightOrig") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_texture(s, cf, Texture::get_height_orig)
        },
        // ---- ScriptManager: the startup's scripts (none in a Lua state made on its own) ----
        // (getItem looks a name up the same way: ScriptBucketCollection.getScript)
        ("zombie.scripting.ScriptManager", "FindItem" | "getItem") => |s, _, cf, _| {
            let name = string_arg(cf, 1)?.ok_or_else(npe)?;
            let Some(client) = s.state.client.borrow().clone() else {
                return ret(cf, Object::Nil);
            };
            match client.find_item(&name) {
                Some(i) => ret(cf, item_object(s, i)),
                None => ret(cf, Object::Nil),
            }
        },
        // ---- Item ----
        ("zombie.scripting.objects.Item", "getFullName") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| ret_str(cf, Some(&i.full_name())))
        },
        ("zombie.scripting.objects.Item", "getName") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| ret_str(cf, Some(&i.name)))
        },
        ("zombie.scripting.objects.Item", "getDisplayName") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| {
                let full = i.full_name();
                let name = match i.get("displayName") {
                    Some(Value::Str(Some(d))) if !d.is_empty() => d.clone(),
                    _ => full,
                };
                ret_str(cf, Some(&name))
            })
        },
        ("zombie.scripting.objects.Item", "getUseDelta") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| match i.get("useDelta") {
                Some(Value::F32(f)) => ret(cf, Object::Number(f64::from(*f))),
                _ => Err(Fail::Lua(Throwable::runtime("not ported: Item.useDelta"))),
            })
        },
        ("zombie.scripting.objects.Item", "getObsolete") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| {
                ret_bool(cf, matches!(i.get("obsolete"), Some(Value::Bool(true))))
            })
        },
        ("zombie.scripting.objects.Item", "getIcon") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| {
                ret_str(cf, Some(script_complex(i, "icon").unwrap_or("None")))
            })
        },
        ("zombie.scripting.objects.Item", "getTooltip") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| ret_str(cf, script_str(i, "tooltip")))
        },
        ("zombie.scripting.objects.Item", "getWeaponSprite") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| ret_str(cf, script_str(i, "weaponSprite")))
        },
        ("zombie.scripting.objects.Item", "getClothingItem" | "getSpriteName") => {
            if name == "getSpriteName" {
                |s, _, cf, n| {
                    want_args(n, true, 0)?;
                    with_item(s, cf, |i| {
                        ret_str(
                            cf,
                            crate::zombie::inventory::item_picker_roll::script_str(i, "spriteName"),
                        )
                    })
                }
            } else {
                |s, _, cf, n| {
                    want_args(n, true, 0)?;
                    with_item(s, cf, |i| {
                        ret_str(
                            cf,
                            crate::zombie::inventory::item_picker_roll::script_str(
                                i,
                                "clothingItem",
                            ),
                        )
                    })
                }
            }
        }
        ("zombie.scripting.objects.Item", "getReplaceWhenUnequip") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| ret_str(cf, script_str(i, "replaceWhenUnequip")))
        },
        ("zombie.scripting.objects.Item", "getOpeningRecipe") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| ret_str(cf, script_str(i, "openingRecipe")))
        },
        ("zombie.scripting.objects.Item", "isCantEat") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| ret_bool(cf, script_bool(i, "cantEat")))
        },
        ("zombie.scripting.objects.Item", "hasResearchableRecipes") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let shared = client.shared.get().ok_or_else(npe)?;
            with_item(s, cf, |i| {
                ret_bool(cf, super::item_tooltip::has_researchable(s, shared, i))
            })
        },
        // Item.getResearchableRecipes(chr) and (chr, true). NOT PORTED: without a character (the debug menu), and with
        // the known ones
        ("zombie.scripting.objects.Item", "getResearchableRecipes") => |s, _, cf, n| {
            if n < 2 || n > 2 && !super::exposed_methods::bool_arg(cf, 2)? {
                return Err(super::item_place::not_ported(
                    "scripting.objects.Item.getResearchableRecipes of every character",
                ));
            }
            let p = super::timed_action::character_arg(cf, 1)?;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let shared = client.shared.get().ok_or_else(npe)?;
            let names = with_item(s, cf, |i| {
                let found = super::item_tooltip::researchable(s, shared, i, &p);
                let recipes = &shared.scripts.craft_recipes;
                Ok(found
                    .into_iter()
                    .filter_map(|i| recipes[i].name.clone())
                    .collect::<Vec<_>>())
            })?;
            ret(cf, string_list(&names))
        },
        ("zombie.scripting.objects.Item", "researchRecipes") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if cf.get(1).is_nil() {
                return Ok(0);
            }
            let p = super::timed_action::character_arg(cf, 1)?;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let shared = client.shared.get().ok_or_else(npe)?;
            let mut found = Vec::new();
            with_item(s, cf, |i| {
                found = super::item_tooltip::researchable(s, shared, i, &p);
                Ok(0)
            })?;
            for i in found {
                if let Some(name) = &shared.scripts.craft_recipes[i].name {
                    super::new_game_player::learn_researched(s, &p, name)?;
                }
            }
            Ok(0)
        },
        ("zombie.scripting.objects.Item", "isHidden") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| {
                ret_bool(cf, matches!(i.get("hidden"), Some(Value::Bool(true))))
            })
        },
        ("zombie.scripting.objects.Item", "getRecordedMediaCat") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_item(s, cf, |i| {
                Ok(
                    crate::zombie::inventory::item_picker_roll::script_str(i, "recordedMediaCat")
                        .map(str::to_string),
                )
            })?;
            ret_str(cf, v.as_deref())
        },
        // Item.getR, getG, getB: colorRed, colorGreen, colorBlue / 255.0F
        ("zombie.scripting.objects.Item", "getR") => {
            |s, _, cf, n| script_color(s, cf, n, "colorRed")
        }
        ("zombie.scripting.objects.Item", "getG") => {
            |s, _, cf, n| script_color(s, cf, n, "colorGreen")
        }
        ("zombie.scripting.objects.Item", "getB") => {
            |s, _, cf, n| script_color(s, cf, n, "colorBlue")
        }
        ("zombie.scripting.objects.Item", "getNormalTexture") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (icon, first) = with_item(s, cf, |i| {
                let icon = script_complex(i, "icon").map(str::to_string);
                let first = icons_for_texture(i).and_then(|l| l.first().map(|n| n.to_string()));
                Ok((icon, first))
            })?;
            // Item.DoParam of `Icon`; a script without one takes the first of IconsForTexture (Item.Load)
            let texture = match (icon, first) {
                (Some(icon), _) => match try_get_texture(s, &format!("Item_{icon}"))? {
                    Some(t) => Some(t),
                    None => shared_texture(s, "media/inventory/Question_On.png")?,
                },
                (None, Some(first)) => try_get_texture(s, &format!("Item_{first}"))?,
                (None, None) => None,
            };
            ret(cf, texture_value(s, texture.as_ref()))
        },
        ("zombie.scripting.objects.Item", "getIconsForTexture") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| match icons_for_texture(i) {
                Some(l) => {
                    let l = l.into_iter().map(Object::str).collect();
                    ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(l)))))
                }
                None => ret(cf, Object::Nil),
            })
        },
        // Item.getActualWeight: a Moveable's script holds the weight of the last item made of it
        ("zombie.scripting.objects.Item", "getActualWeight") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let made = with_this!(cf, ItemObject, o, {
                s.state.item_weights.borrow().get(&o.0).copied()
            });
            with_item(s, cf, |i| {
                let weight = made.unwrap_or_else(|| script_actual_weight(i));
                super::exposed_methods::ret_float(cf, weight)
            })
        },
        ("zombie.scripting.objects.Item", "setCanBeForaged") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::Boolean(can_be) = cf.get(1) else {
                return Err(super::exposed_methods::type_error("boolean", &cf.get(1)));
            };
            with_forage(s, cf, |i| i.0 = can_be)
        },
        ("zombie.scripting.objects.Item", "addForageFocusCategory") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            // a HashSet takes null too; the Lua never gives it
            let name = string_arg(cf, 1)?.ok_or_else(npe)?;
            with_forage(s, cf, |i| {
                i.1.insert(name);
            })
        },
        ("zombie.scripting.objects.Item", "clearForageFocusCategories") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_forage(s, cf, |i| i.1.clear())
        },
        ("zombie.scripting.objects.Item", "getForageFocusCategories") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ItemObject, o, {
                ret(cf, ud(Rc::new(HashSetObject::ForageFocus(o.0))))
            })
        },
        ("zombie.scripting.objects.Item", "isItemType") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = super::exposed_inventory_item::registry_arg(
                cf,
                1,
                "zombie.scripting.objects.ItemType",
            )?;
            with_item(s, cf, |i| {
                let own = crate::zombie::inventory::item_picker_roll::script_item_type(i);
                let own = own.map_err(|e| Fail::Lua(Throwable::runtime(&e)))?;
                let asked = crate::zombie::inventory::inventory_item::ItemType::from_script(id);
                super::exposed_methods::ret_bool(cf, asked == Some(own))
            })
        },
        // ---- SandboxOptions: the options of SandboxOptions.instance ----
        ("zombie.SandboxOptions", "getNumOptions") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_options(cf, |o| ret_int(cf, o.get_num_options() as i32))
        },
        // getOptionByIndex: ArrayList.get (IndexOutOfBoundsException outside the list)
        ("zombie.SandboxOptions", "getOptionByIndex") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            with_sandbox_options(cf, |o| {
                let len = o.get_num_options();
                if i < 0 || i as usize >= len {
                    return Err(Fail::Java(Throwable::Java {
                        class: "java.lang.IndexOutOfBoundsException",
                        message: Some(format!("Index {i} out of bounds for length {len}")),
                    }));
                }
                Ok(0)
            })?;
            let owner = super::exposed_methods::this::<SandboxOptionsObject>(cf)?;
            ret(cf, sandbox_option_object(s, &owner, i as usize))
        },
        ("zombie.SandboxOptions", "getOptionByName") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?;
            let mut found = None;
            with_sandbox_options(cf, |o| {
                found = name.and_then(|name| o.get_option_by_name(&name));
                Ok(0)
            })?;
            match found {
                Some(i) => {
                    let owner = super::exposed_methods::this::<SandboxOptionsObject>(cf)?;
                    ret(cf, sandbox_option_object(s, &owner, i))
                }
                None => ret(cf, Object::Nil),
            }
        },
        // getAllClothesUnlocked: `allClothesUnlocked.getValue()` (the boolean option AllClothesUnlocked)
        ("zombie.SandboxOptions", "getAllClothesUnlocked") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_options(cf, |o| match o.get("AllClothesUnlocked") {
                Some(SandboxValue::Boolean(b)) => super::exposed_methods::ret_bool(cf, *b),
                _ => Err(Fail::Lua(Throwable::runtime(
                    "no AllClothesUnlocked option",
                ))),
            })
        },
        // isUnstableScriptNameSpam: `return false`
        ("zombie.SandboxOptions", "isUnstableScriptNameSpam") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_options(cf, |_| super::exposed_methods::ret_bool(cf, false))
        },
        // getElecShutModifier / getTimeSinceApo: `elecShutModifier.getValue()` / `timeSinceApo.getValue()` (an
        // integer and an enum option)
        ("zombie.SandboxOptions", "getElecShutModifier") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_options(cf, |o| {
                sandbox_int(cf, o.get("ElecShutModifier"), "ElecShutModifier")
            })
        },
        ("zombie.SandboxOptions", "getTimeSinceApo") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_options(cf, |o| {
                sandbox_int(cf, o.get("TimeSinceApo"), "TimeSinceApo")
            })
        },
        // loadGameFile(preset) on the receiver (SandboxOptions.instance or one of `SandboxOptions.new()`)
        ("zombie.SandboxOptions", "loadGameFile") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let preset = string_arg(cf, 1)?.ok_or_else(npe)?;
            let me =
                super::exposed_methods::this::<super::exposed_methods::SandboxOptionsObject>(cf)?;
            let me = me
                .as_any()
                .downcast_ref::<super::exposed_methods::SandboxOptionsObject>()
                .ok_or_else(npe)?;
            let ok = super::exposed_methods::sandbox_load_game_file(
                s,
                t,
                &mut me.0.borrow_mut(),
                &preset,
            )
            .map_err(Fail::Lua)?;
            super::exposed_methods::ret_bool(cf, ok)
        },
        // getFirstYear: 1993
        ("zombie.SandboxOptions", "getFirstYear") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_options(cf, |_| Ok(0))?;
            ret_int(cf, 1993)
        },
        ("zombie.SandboxOptions$EnumSandboxOption", "getNumValues") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_option(s, cf, |o, i| ret_int(cf, o.get_num_values(i).unwrap_or(0)))
        },
        ("zombie.SandboxOptions$EnumSandboxOption", "getValueTranslationByIndex") => {
            |s, _, cf, n| {
                want_args(n, true, 1)?;
                let index = int_arg(cf, 1)?;
                let (owner, i) = option_owner(cf)?;
                let instance = owner
                    .as_any()
                    .downcast_ref::<SandboxOptionsObject>()
                    .ok_or_else(npe)?;
                let client = s.state.client.borrow().clone().ok_or_else(npe)?;
                let r = {
                    let mut t = client.translator.borrow_mut();
                    instance
                        .0
                        .borrow()
                        .get_value_translation_by_index(i, index, false, &mut t)
                };
                match r {
                    Ok(v) => ret_str(cf, v.as_deref()),
                    Err(e) if e == "java.lang.ArrayIndexOutOfBoundsException" => {
                        Err(Fail::Java(Throwable::Java {
                            class: "java.lang.ArrayIndexOutOfBoundsException",
                            message: None,
                        }))
                    }
                    Err(e) => Err(Fail::Lua(Throwable::runtime(e))),
                }
            }
        }
        // BooleanConfigOption / DoubleConfigOption / IntegerConfigOption.getValue (EnumConfigOption's is the
        // integer's): the value, returned through KahluaConverterManager (a number for int and double)
        (
            "zombie.SandboxOptions$BooleanSandboxOption"
            | "zombie.SandboxOptions$DoubleSandboxOption"
            | "zombie.SandboxOptions$IntegerSandboxOption"
            | "zombie.SandboxOptions$EnumSandboxOption",
            "getValue",
        ) => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_option(s, cf, |o, i| ret(cf, o.value_as_object(i)))
        },
        // The same classes' setValue: a number or a boolean; one out of range is logged and not taken
        (
            "zombie.SandboxOptions$BooleanSandboxOption"
            | "zombie.SandboxOptions$DoubleSandboxOption"
            | "zombie.SandboxOptions$IntegerSandboxOption"
            | "zombie.SandboxOptions$EnumSandboxOption",
            "setValue",
        ) => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (owner, i) = option_owner(cf)?;
            let of = owner.as_any().downcast_ref::<SandboxOptionsObject>();
            let mut options = of.ok_or_else(npe)?.0.borrow_mut();
            match (options.get_type(i), cf.get(1)) {
                ("boolean", v @ Object::Boolean(_)) => options.set_value_from_object(i, &v),
                ("boolean", o) => return Err(super::exposed_methods::type_error("boolean", &o)),
                (_, v @ Object::Number(_)) => options.set_value_from_object(i, &v),
                (_, o) => return Err(super::exposed_methods::type_error("double", &o)),
            }
            Ok(0)
        },
        // Boolean/Double/Integer/StringConfigOption.parse: Boolean's reads a null as invalid, the numbers' `parseDouble`
        // of a null is a NullPointerException
        (
            "zombie.SandboxOptions$BooleanSandboxOption"
            | "zombie.SandboxOptions$DoubleSandboxOption"
            | "zombie.SandboxOptions$EnumSandboxOption"
            | "zombie.SandboxOptions$IntegerSandboxOption"
            | "zombie.SandboxOptions$StringSandboxOption",
            "parse",
        ) => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?.ok_or_else(npe)?;
            let (owner, i) = option_owner(cf)?;
            let of = owner.as_any().downcast_ref::<SandboxOptionsObject>();
            of.ok_or_else(npe)?.0.borrow_mut().parse(i, &v);
            Ok(0)
        },
        // StringConfigOption.setValue (a sandbox option has no list of `values`): a null reads as ""
        ("zombie.SandboxOptions$StringSandboxOption", "setValue") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?.unwrap_or_default();
            let (owner, i) = option_owner(cf)?;
            let of = owner.as_any().downcast_ref::<SandboxOptionsObject>();
            of.ok_or_else(npe)?.0.borrow_mut().set_string(i, &v);
            Ok(0)
        },
        // StringConfigOption.getSplitCSVList: `valueCacheSet`
        ("zombie.SandboxOptions$StringSandboxOption", "getSplitCSVList") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let (owner, i) = option_owner(cf)?;
            ret(cf, ud(Rc::new(HashSetObject::SplitCsv(owner, i))))
        },
        // StringConfigOption.getValue
        ("zombie.SandboxOptions$StringSandboxOption", "getValue") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_sandbox_option(s, cf, |o, i| ret_str(cf, Some(&o.value_as_string(i))))
        },
        // ---- ServerOptions ----
        ("zombie.network.ServerOptions", "getNumOptions") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ServerOptionsObject, o, {
                let len = o.options.borrow().get_num_options();
                ret_int(cf, len as i32)
            })
        },
        // getOptionByIndex: ArrayList.get (IndexOutOfBoundsException outside the list)
        ("zombie.network.ServerOptions", "getOptionByIndex") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            with_this!(cf, ServerOptionsObject, o, {
                let len = o.options.borrow().get_num_options();
                if i < 0 || i as usize >= len {
                    return Err(Fail::Java(Throwable::Java {
                        class: "java.lang.IndexOutOfBoundsException",
                        message: Some(format!("Index {i} out of bounds for length {len}")),
                    }));
                }
                ret(cf, o.option(i as usize))
            })
        },
        ("zombie.network.ServerOptions", "getOptionByName") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?;
            with_this!(cf, ServerOptionsObject, o, {
                let i = name.and_then(|name| o.options.borrow().get_option_by_name(&name));
                match i {
                    Some(i) => ret(cf, o.option(i)),
                    None => ret(cf, Object::Nil),
                }
            })
        },
        ("zombie.network.ServerOptions$EnumServerOption", "getNumValues") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_server_option(cf, |o, _| ret_int(cf, o.get_num_values().unwrap_or(0)))
        },
        ("zombie.network.ServerOptions$EnumServerOption", "getValueTranslationByIndex") => {
            |s, _, cf, n| {
                want_args(n, true, 1)?;
                let index = int_arg(cf, 1)?;
                let (options, i) =
                    with_this!(cf, ServerOptionObject, o, (o.options.clone(), o.index));
                let r = {
                    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
                    let mut t = client.translator.borrow_mut();
                    options.borrow().options[i].get_value_translation_by_index(&mut t, index)
                };
                match r {
                    Ok(v) => ret_str(cf, v.as_deref()),
                    Err(e) if e == "java.lang.ArrayIndexOutOfBoundsException" => {
                        Err(Fail::Java(Throwable::Java {
                            class: "java.lang.ArrayIndexOutOfBoundsException",
                            message: None,
                        }))
                    }
                    Err(e) => Err(Fail::Lua(Throwable::runtime(e))),
                }
            }
        }
        // ---- GameMode: its strings, made from the id in the constructor ----
        ("zombie.core.GameMode", "getTitle") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let id = registry_id(cf)?;
            ret_str(cf, Some(&format!("UI_NewGame_{id}")))
        },
        ("zombie.core.GameMode", "getDescription") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let id = registry_id(cf)?;
            ret_str(cf, Some(&format!("UI_NewGame_{id}_desc")))
        },
        ("zombie.core.GameMode", "getThumbnail") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let id = registry_id(cf)?;
            ret_str(cf, Some(&format!("media/ui/playstyleIcons/{id}.png")))
        },
        ("zombie.core.GameMode", "getVideo") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let id = registry_id(cf)?;
            ret_str(cf, Some(&format!("{id}.bik")))
        },
        // ---- AngelCodeFont ----
        ("zombie.core.fonts.AngelCodeFont", "getLineHeight") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, AngelCodeFontObject, f, {
                let h = f.0.borrow().get_line_height();
                ret_int(cf, h)
            })
        },
        _ => return None,
    })
}

// ---- the statics initShared and GameWindow.enter fill ----

/// The registry constants of `class` (`registerBase("Id")` fields of the exposed class), as locations.
pub(super) fn registry_locations(
    class: &str,
) -> std::collections::HashSet<crate::zombie::scripting::objects::resource_location::ResourceLocation>
{
    use super::exposed_table::{CLASSES, JAVA_CLASSES};
    use super::exposer::Static;
    use crate::zombie::scripting::objects::resource_location::ResourceLocation;
    let mut out = std::collections::HashSet::new();
    for e in CLASSES.iter() {
        if JAVA_CLASSES[e.class as usize].name != class {
            continue;
        }
        for (_, st) in e.statics {
            if let Static::Object(ci, id) = st {
                if JAVA_CLASSES[*ci as usize].name == class && !id.is_empty() {
                    if let Ok(l) = ResourceLocation::of(id) {
                        out.insert(l);
                    }
                }
            }
        }
    }
    out
}

/// GameWindow.TexturePack as a Lua value (an element of `GameWindow.texturePacks`; the class is not exposed).
pub struct TexturePackObject(pub String);

static TEXTURE_PACK_CLASS: JavaClass = JavaClass {
    name: "zombie.GameWindow$TexturePack",
    superclass: Some(&crate::se::krka::kahlua::vm::object::classes::OBJECT),
    interfaces: &[],
};

impl Userdata for TexturePackObject {
    fn class(&self) -> &'static JavaClass {
        &TEXTURE_PACK_CLASS
    }
    fn java_to_string(&self) -> String {
        format!("zombie.GameWindow$TexturePack@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The ArrayList a public static field holds, as the exposer published it.
fn static_list(s: &Rc<JavaStatics>, class: &str, field: &str) -> Option<Rc<dyn Userdata>> {
    match s.field(class, field) {
        Object::Userdata(u) if u.as_any().is::<super::exposed_methods::ArrayListObject>() => {
            Some(u)
        }
        _ => None,
    }
}

/// `list.add(o)` on a static ArrayList.
fn list_add(list: &Option<Rc<dyn Userdata>>, o: Object) {
    if let Some(l) = list.as_ref().and_then(|u| {
        u.as_any()
            .downcast_ref::<super::exposed_methods::ArrayListObject>()
    }) {
        l.0.borrow_mut().push(o);
    }
}

/// The Item objects of ScriptManager.getAllItems that `hasTag(tag)` (`itemTags.contains`: an entry the ItemTag
/// registry does not hold is a null there, which only a null tag matches); none without a client's startup.
pub fn items_with_tag(s: &Rc<JavaStatics>, tag: &Object) -> Vec<Object> {
    use crate::zombie::scripting::objects::resource_location::ResourceLocation;
    let client = s.state.client.borrow().clone();
    let Some(shared) = client.as_ref().and_then(|c| c.shared.get()) else {
        return Vec::new();
    };
    let registered = registry_locations("zombie.scripting.objects.ItemTag");
    let want: Option<ResourceLocation> = match tag {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<super::exposer::JavaObject>()
            .and_then(|o| ResourceLocation::of(o.id).ok()),
        _ => None,
    };
    let has = |t: &ResourceLocation| match &want {
        Some(w) => registered.contains(t) && t == w,
        None => !registered.contains(t),
    };
    shared
        .all_items
        .iter()
        .filter(|i| shared.scripts.items[**i].tags.iter().any(has))
        .map(|i| item_object(s, *i))
        .collect()
}

/// zombie.MapGroups as a Lua value.
#[derive(Default)]
pub struct MapGroupsObject(pub RefCell<crate::zombie::map_groups::MapGroups>);

impl Userdata for MapGroupsObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.MapGroups")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.MapGroups@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A new java.util.ArrayList<String> (the converter hands the strings to Lua as they are).
fn string_list(items: &[String]) -> Object {
    Object::Userdata(Rc::new(super::exposed_methods::ArrayListObject(
        RefCell::new(items.iter().map(|s| Object::str(s)).collect()),
    )))
}

/// SoundManager.instance: GameWindow.mainThreadInit's `new DummySoundManager()` (Core.soundDisabled) in a client
/// whose startup ran, else null (the original's default SoundManager is not ported).
pub fn sound_manager(s: &Rc<JavaStatics>) -> Object {
    if s.state.client.borrow().is_none() {
        return Object::Nil;
    }
    if let Some(o) = super::sound_host::sound_manager(s) {
        return o;
    }
    s.singleton("zombie.SoundManager", || {
        Object::Userdata(Rc::new(super::exposer::JavaObject {
            class: class_named("zombie.DummySoundManager"),
            id: "",
        }))
    })
}

/// BaseSoundBank.instance: GameWindow.mainThreadInit's `new DummySoundBank()` (Core.soundDisabled) in a client
/// whose startup ran, else null.
pub fn base_sound_bank(s: &Rc<JavaStatics>) -> Object {
    if s.state.client.borrow().is_none() {
        return Object::Nil;
    }
    s.singleton("zombie.audio.BaseSoundBank", || {
        Object::Userdata(Rc::new(super::exposer::JavaObject {
            class: class_named("zombie.audio.DummySoundBank"),
            id: "",
        }))
    })
}

/// zombie.GameWindow.initShared on the Lua state of a client whose startup ran: the port's initShared
/// (`ClientStartup::init_shared`), with what it adds to the published statics: `GameWindow.texturePacks` (each
/// LoadTexturePack) and `PerkFactory.PerkList` (each AddPerk, the Perks constants themselves).
pub fn init_shared(s: &Rc<JavaStatics>) -> Result<(), String> {
    let Some(client) = s.state.client.borrow().clone() else {
        return Ok(());
    };
    let traits = registry_locations("zombie.scripting.objects.CharacterTrait");
    let professions = registry_locations("zombie.scripting.objects.CharacterProfession");
    let registries = crate::zombie::game_window::Registries {
        character_trait: &|l| traits.contains(l),
        character_profession: &|l| professions.contains(l),
    };
    client.init_shared(&registries)?;
    let packs = static_list(s, "zombie.GameWindow", "texturePacks");
    for p in crate::zombie::game_window::ClientStartup::UI_PACKS {
        list_add(
            &packs,
            Object::Userdata(Rc::new(TexturePackObject(p.to_string()))),
        );
    }
    let perk_list = static_list(s, "zombie.characters.skills.PerkFactory", "PerkList");
    if let Some(shared) = client.shared.get() {
        for p in &shared.perks.perk_list {
            list_add(
                &perk_list,
                s.field("zombie.characters.skills.PerkFactory$Perks", p.id),
            );
        }
        // Colors' tables as ScriptManager.Load's XuiManager.ParseScripts left them
        super::exposed_colors::init_shared(s, &shared.scripts.colors);
    }
    Ok(())
}

/// zombie.GameWindow.enter's steps before OnGameBoot (`ClientStartup::enter`), with the tile packs it adds to
/// `GameWindow.texturePacks`.
pub fn enter(s: &Rc<JavaStatics>) -> Result<(), String> {
    let Some(client) = s.state.client.borrow().clone() else {
        return Ok(());
    };
    let packs = static_list(s, "zombie.GameWindow", "texturePacks");
    for p in crate::zombie::game_window::ClientStartup::TILE_PACKS {
        list_add(
            &packs,
            Object::Userdata(Rc::new(TexturePackObject(p.to_string()))),
        );
    }
    client.enter()
}

/// A static map the startup fills, as a Lua value: its size is read from the ported state each time.
pub struct StartupMapObject {
    pub class: &'static JavaClass,
    pub client: Rc<crate::zombie::game_window::ClientStartup>,
    pub which: StartupMap,
}

/// Which static map a StartupMapObject is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupMap {
    /// GameWindow.texturePackTextures
    TexturePackTextures,
    /// CharacterTraitDefinition.characterTraitDefinitions
    CharacterTraitDefinitions,
    /// CharacterProfessionDefinition.characterProfessionDefinitions
    CharacterProfessionDefinitions,
    /// Item.netIdToItem
    NetIdToItem,
    /// Item.netItemToId
    NetItemToId,
}

impl StartupMap {
    /// The map a public static field holds, for the ones the startup fills.
    pub fn of(owner: &str, field: &str) -> Option<StartupMap> {
        Some(match (owner, field) {
            ("zombie.GameWindow", "texturePackTextures") => StartupMap::TexturePackTextures,
            ("zombie.characters.traits.CharacterTraitDefinition", "characterTraitDefinitions") => {
                StartupMap::CharacterTraitDefinitions
            }
            (
                "zombie.characters.professions.CharacterProfessionDefinition",
                "characterProfessionDefinitions",
            ) => StartupMap::CharacterProfessionDefinitions,
            ("zombie.scripting.objects.Item", "netIdToItem") => StartupMap::NetIdToItem,
            ("zombie.scripting.objects.Item", "netItemToId") => StartupMap::NetItemToId,
            _ => return None,
        })
    }
}

impl StartupMapObject {
    /// `Map.size()`
    pub fn size(&self) -> usize {
        let c = &self.client;
        if self.which == StartupMap::TexturePackTextures {
            return c.textures.borrow().texture_pack_textures.len();
        }
        let Some(shared) = c.shared.get() else {
            return 0;
        };
        match self.which {
            StartupMap::TexturePackTextures => 0,
            StartupMap::CharacterTraitDefinitions => shared.traits.definitions.len(),
            StartupMap::CharacterProfessionDefinitions => shared.professions.definitions.len(),
            StartupMap::NetIdToItem => shared.scripts.item_net_id_counts().0,
            StartupMap::NetItemToId => shared.scripts.item_net_id_counts().1,
        }
    }
}

impl Userdata for StartupMapObject {
    fn class(&self) -> &'static JavaClass {
        self.class
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class.name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.core.Language as a Lua value.
pub struct LanguageObject(pub std::sync::Arc<crate::zombie::core::language::Language>);

impl Userdata for LanguageObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.Language")
    }
    /// Language.toString: its name.
    fn java_to_string(&self) -> String {
        self.0.name.clone()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The one Language object of `language` (a Language is a single object in Java, equal to itself by identity).
fn language_object(
    s: &Rc<JavaStatics>,
    language: &std::sync::Arc<crate::zombie::core::language::Language>,
) -> Object {
    let mut objects = s.state.language_objects.borrow_mut();
    if let Some((_, o)) = objects
        .iter()
        .find(|(l, _)| std::sync::Arc::ptr_eq(l, language))
    {
        return ud(o.clone());
    }
    let o = Rc::new(LanguageObject(language.clone()));
    objects.push((language.clone(), o.clone()));
    ud(o)
}

/// zombie.core.Language's methods.
fn language_method(name: &str) -> Option<Imp> {
    Some(match name {
        "name" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, LanguageObject, l, ret_str(cf, Some(&l.0.name)))
        },
        "text" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, LanguageObject, l, ret_str(cf, l.0.text.as_deref()))
        },
        "base" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, LanguageObject, l, ret_str(cf, l.0.base.as_deref()))
        },
        "isAzerty" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(
                cf,
                LanguageObject,
                l,
                super::exposed_methods::ret_bool(cf, l.0.azerty)
            )
        },
        "toString" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, LanguageObject, l, ret_str(cf, Some(&l.0.name)))
        },
        _ => return None,
    })
}

/// PerformanceSettings.instance (LuaManager.GlobalObject.getPerformance): one object; its methods read and write the
/// statics (`JavaStatics::state.performance_settings`).
pub struct PerformanceSettingsObject;

impl Userdata for PerformanceSettingsObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.PerformanceSettings")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.core.PerformanceSettings@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// PerformanceSettings.instance, made on first use.
pub fn performance_settings_instance(s: &Rc<JavaStatics>) -> Object {
    s.singleton("zombie.core.PerformanceSettings", || {
        ud(Rc::new(PerformanceSettingsObject))
    })
}

/// The instance methods of zombie.core.PerformanceSettings.
fn performance_method(name: &str) -> Option<Imp> {
    fn bool_ret(cf: &FrameRef, v: bool) -> Ret {
        ret(cf, Object::Boolean(v))
    }
    fn this_bool(cf: &FrameRef, i: i32) -> Result<bool, Fail> {
        match cf.get(i) {
            Object::Boolean(b) => Ok(b),
            o => Err(super::exposed_methods::type_error("boolean", &o)),
        }
    }
    Some(match name {
        "getFramerate" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.performance_settings.borrow().lock_fps;
            ret_int(cf, v)
        },
        // setFramerate: setLockFPS
        "setFramerate" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            s.state.performance_settings.borrow_mut().lock_fps = v;
            Ok(0)
        },
        "isFramerateUncapped" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.performance_settings.borrow().uncapped_fps;
            bool_ret(cf, v)
        },
        "setFramerateUncapped" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = this_bool(cf, 1)?;
            s.state.performance_settings.borrow_mut().uncapped_fps = v;
            Ok(0)
        },
        // getLightingQuality: 0; setLightingQuality: does nothing
        "getLightingQuality" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, 0)
        },
        "setLightingQuality" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            int_arg(cf, 1)?;
            Ok(0)
        },
        "getWaterQuality" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.performance_settings.borrow().water_quality;
            ret_int(cf, v)
        },
        "getPuddlesQuality" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.performance_settings.borrow().puddles_quality;
            ret_int(cf, v)
        },
        // setWaterQuality: `waterQuality = water`, then IsoWater.getInstance().applyWaterQuality()
        "setWaterQuality" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            s.state.performance_settings.borrow_mut().water_quality = v;
            super::loading_host::iso_water(s).apply_water_quality(v);
            Ok(0)
        },
        // setPuddlesQuality: `puddlesQuality = puddles` (0 outside 0..2), then
        // IsoPuddles.getInstance().applyPuddlesQuality()
        "setPuddlesQuality" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            s.state.performance_settings.borrow_mut().puddles_quality =
                if (0..=2).contains(&v) { v } else { 0 };
            let (perf, quality) = super::loading_host::puddles_settings(s);
            super::loading_host::iso_puddles(s).apply_puddles_quality(perf, quality);
            Ok(0)
        },
        "getNewRoofHiding" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.performance_settings.borrow().new_roof_hiding;
            bool_ret(cf, v)
        },
        "setNewRoofHiding" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = this_bool(cf, 1)?;
            s.state.performance_settings.borrow_mut().new_roof_hiding = v;
            Ok(0)
        },
        "getLightingFPS" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.performance_settings.borrow().lighting_fps;
            ret_int(cf, v)
        },
        // setLightingFPS: the original prints its line on System.out (the process's stdout)
        "setLightingFPS" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            let line = s
                .state
                .performance_settings
                .borrow_mut()
                .set_lighting_fps(v);
            println!("{line}");
            Ok(0)
        },
        "getUIRenderFPS" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.performance_settings.borrow().get_ui_render_fps();
            ret_int(cf, v)
        },
        "getFogQuality" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.performance_settings.borrow().fog_quality;
            ret_int(cf, v)
        },
        "setFogQuality" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            s.state.performance_settings.borrow_mut().set_fog_quality(v);
            Ok(0)
        },
        "getViewConeOpacity" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.performance_settings.borrow().view_cone_opacity;
            ret_int(cf, v)
        },
        "setViewConeOpacity" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            s.state
                .performance_settings
                .borrow_mut()
                .set_view_cone_opacity(v);
            Ok(0)
        },
        _ => return None,
    })
}

/// An integer or enum sandbox option's value as the Lua return.
fn sandbox_int(cf: &FrameRef, v: Option<&SandboxValue>, name: &str) -> Ret {
    match v {
        Some(SandboxValue::Integer(i)) => super::exposed_methods::ret_int(cf, *i),
        _ => Err(Fail::Lua(Throwable::runtime(format!("no {name} option")))),
    }
}
