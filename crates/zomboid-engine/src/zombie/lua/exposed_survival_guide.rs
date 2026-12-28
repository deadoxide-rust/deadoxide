//! zombie.core.SurvivalGuideEntry as the Lua reaches it (SurvivalGuide:populateList).
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_methods::{
    bool_arg, npe, ret, ret_str, type_error, want_args, ArrayListObject, CoreObject,
};
use super::exposer::{Fail, Imp, JavaStatics};
use crate::java_formatter::FormatArg;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::core::survival_guide_entry::SurvivalGuideEntry;

const CLASS: &str = "zombie.core.SurvivalGuideEntry";

/// A registered SurvivalGuideEntry (made once; `getAll` hands out the same objects).
pub struct SurvivalGuideEntryObject(pub SurvivalGuideEntry);

impl Userdata for SurvivalGuideEntryObject {
    fn class(&self) -> &'static JavaClass {
        super::exposer::class_named(CLASS)
    }
    /// SurvivalGuideEntry.toString: `id`
    fn java_to_string(&self) -> String {
        self.0.id.to_string()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `Registries.SURVIVAL_GUIDE_ENTRY.values()`'s objects, made on first use.
fn values(s: &Rc<JavaStatics>) -> Result<Vec<Object>, Fail> {
    let l = s.singleton(
        "zombie.scripting.objects.Registries.SURVIVAL_GUIDE_ENTRY",
        || {
            let v = SurvivalGuideEntry::all()
                .into_iter()
                .map(|e| Object::Userdata(Rc::new(SurvivalGuideEntryObject(e))))
                .collect();
            Object::Userdata(Rc::new(ArrayListObject(RefCell::new(v))))
        },
    );
    match l {
        Object::Userdata(u) => match u.as_any().downcast_ref::<ArrayListObject>() {
            Some(l) => Ok(l.0.borrow().clone()),
            None => Err(npe()),
        },
        _ => Err(npe()),
    }
}

fn list_of(items: Vec<Object>) -> Object {
    Object::Userdata(Rc::new(ArrayListObject(RefCell::new(items))))
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // SurvivalGuideEntry.getAll: `Registries.SURVIVAL_GUIDE_ENTRY.values()` (an unmodifiable view; here a new
        // list of the same entries per call: PLACEHOLDER, the view's identity and read-only checks)
        (CLASS, "getAll") => |s, _, cf, n| {
            super::exposed_client::static_args(n, 0)?;
            let v = values(s)?;
            ret(cf, list_of(v))
        },
        _ => return None,
    })
}

fn entry(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) if u.as_any().is::<SurvivalGuideEntryObject>() => Ok(u),
        o => Err(type_error("SurvivalGuideEntry", &o)),
    }
}

fn with_entry<T>(cf: &FrameRef, f: impl FnOnce(&SurvivalGuideEntry) -> T) -> Result<T, Fail> {
    let u = entry(cf)?;
    let e = u
        .as_any()
        .downcast_ref::<SurvivalGuideEntryObject>()
        .ok_or_else(npe)?;
    Ok(f(&e.0))
}

/// zombie.core.SurvivalGuideEntry.getKeyName: an `IGUI_` key is translated; a plain one is the bound key's name
/// (Input.getKeyName of Core.getKey), with " <ContextMenu_or> <alt key name>" when an alt key is bound; a
/// `<JOYPAD` / `<IMAGE` tag stays as it is.
fn get_key_name(s: &Rc<JavaStatics>, key: &str) -> Result<FormatArg, Fail> {
    if key.contains("IGUI_") {
        return Ok(FormatArg::Str(super::exposed_methods::translator_get_text(
            s,
            key,
            &[],
        )?));
    }
    if key.contains("<JOYPAD") || key.contains("<IMAGE") {
        return Ok(FormatArg::Str(key.to_string()));
    }
    let core =
        super::exposed_methods::singleton(s, super::exposer::class_named("zombie.core.Core"));
    let binding = match &core {
        Object::Userdata(u) => match u.as_any().downcast_ref::<CoreObject>() {
            Some(c) => c.key_maps.borrow().get_key_binding(Some(key)),
            None => return Err(npe()),
        },
        _ => return Err(npe()),
    };
    let client = s.state.client.borrow().clone().ok_or_else(|| {
        Fail::Lua(Throwable::runtime(
            "not ported: Input.getKeyName without a client startup",
        ))
    })?;
    let name = |code: i32| -> Result<Option<String>, Fail> {
        crate::zombie::core::input::input::get_key_name(
            &client.keyboard.borrow(),
            &mut client.translator.borrow_mut(),
            code,
        )
        .map_err(|e| Fail::Lua(Throwable::runtime(e)))
    };
    // String concatenation prints a null name as "null"
    let mut key_txt = name(binding.key_value)?.unwrap_or_else(|| "null".to_string());
    if binding.alt_key > 0 {
        let or = super::exposed_methods::translator_get_text(s, "ContextMenu_or", &[])?;
        let alt = name(binding.alt_key)?.unwrap_or_else(|| "null".to_string());
        key_txt = format!("{key_txt} {or} {alt}");
    }
    Ok(FormatArg::Str(key_txt))
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != CLASS {
        return None;
    }
    Some(match name {
        "getTitle" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_entry(cf, |e| e.title.clone())?;
            ret_str(cf, Some(&v))
        },
        "getDescription" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_entry(cf, |e| e.description.clone())?;
            ret_str(cf, Some(&v))
        },
        "getThumbnail" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_entry(cf, |e| e.thumbnail.clone())?;
            ret_str(cf, Some(&v))
        },
        "getVideo" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_entry(cf, |e| e.video.clone())?;
            ret_str(cf, Some(&v))
        },
        "getSubCategory" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_entry(cf, |e| e.sub_category)?;
            ret_str(cf, v)
        },
        "getCategoryImage" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_entry(cf, |e| e.category_image.clone())?;
            ret_str(cf, v.as_deref())
        },
        "toString" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_entry(cf, |e| e.id)?;
            ret_str(cf, Some(v))
        },
        // getKeys / getJoypadKeys: the List.of lists (a new ArrayList of the strings per call: PLACEHOLDER identity)
        "getKeys" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_entry(cf, |e| e.keys)?;
            ret(cf, list_of(v.iter().map(|k| Object::str(k)).collect()))
        },
        "getJoypadKeys" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_entry(cf, |e| e.joypad_keys)?;
            ret(cf, list_of(v.iter().map(|k| Object::str(k)).collect()))
        },
        // getText(boolean hasJoystick): `<description>_joypad` (getTextOrNull) with the joypad keys' names, else
        // `<description>` (getText) with the keys' names; null when missing or "<IGNORE>"
        "getText" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let joy = bool_arg(cf, 1)?;
            let (desc, keys) = with_entry(cf, |e| {
                (
                    e.description.clone(),
                    if joy { e.joypad_keys } else { e.keys },
                )
            })?;
            let args = keys
                .iter()
                .map(|k| get_key_name(s, k))
                .collect::<Result<Vec<_>, _>>()?;
            let text = if joy {
                match s.state.client.borrow().clone() {
                    None => None,
                    Some(client) => client
                        .translator
                        .borrow_mut()
                        .get_text_or_null(&format!("{desc}_joypad"), &args)
                        .map_err(|m| Fail::Lua(Throwable::runtime(m)))?,
                }
            } else {
                Some(super::exposed_methods::translator_get_text(
                    s, &desc, &args,
                )?)
            };
            ret_str(cf, text.as_deref().filter(|t| *t != "<IGNORE>"))
        },
        _ => return None,
    })
}
