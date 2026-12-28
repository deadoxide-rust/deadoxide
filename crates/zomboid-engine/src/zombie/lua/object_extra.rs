//! The last small ones of the map's objects and of the character creation: an object taken off the world by a script
//! (`MOButcherHook`), the data a barricade takes from its recipe, the lists behind the "All Clothes Unlocked" option.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_boot::body_location_object;
use super::exposed_doors::map_object;
use super::exposed_methods::{
    bool_arg, npe, ret, string_arg, type_error, want_args, ArrayListObject,
};
use super::exposed_player::square_object;
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::not_ported;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Throwable, Userdata};
use crate::zombie::core::skinnedmodel::population::outfit_manager::OutfitManager;
use crate::zombie::inventory::item_picker_roll::{script_complex, script_str};
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use crate::zombie::util::string_utils::is_null_or_whitespace;

type Js = Rc<JavaStatics>;

const OBJECT: &str = "zombie.iso.IsoObject";

fn this(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => Ok(u),
        _ => Err(npe()),
    }
}

/// zombie.Lua.LuaManager.GlobalObject.getAllOutfits
fn all_outfits(s: &Js, female: bool) -> Result<Object, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let manager = OutfitManager::init(&client.root).map_err(|e| not_ported(&e))?;
    let mut names = Vec::new();
    if let Some(m) = manager {
        let all = if female {
            m.female_outfits
        } else {
            m.male_outfits
        };
        names.extend(all.into_iter().map(|o| o.name));
    }
    // String.compareTo
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let names = names.iter().map(|n| Object::str(n)).collect();
    Ok(Object::Userdata(Rc::new(ArrayListObject(RefCell::new(
        names,
    )))))
}

/// zombie.Lua.LuaManager.GlobalObject.getAllItemsForBodyLocation
fn items_for_location(s: &Js, location: Option<&str>) -> Result<Object, Fail> {
    let result = KahluaTableImpl::new_ref();
    let Some(location) = location.filter(|l| !is_null_or_whitespace(Some(l))) else {
        return Ok(Object::Table(result));
    };
    let wanted = ResourceLocation::of(location).map_err(Throwable::runtime)?;
    // ItemBodyLocation.get: null for one nobody registered, which an item without a location then equals
    let wanted = Some(wanted).filter(|l| !body_location_object(s, l).is_nil());
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let mut index = 1;
    for item in &shared.scripts.items {
        if is_null_or_whitespace(script_str(item, "clothingItem")) {
            continue;
        }
        let at = |key| {
            let l = script_complex(item, key).map(crate::java::trim)?;
            ResourceLocation::of(l).ok()
        };
        if at("bodylocation") == wanted || at("canbeequipped") == wanted {
            let name = Object::str(&item.full_name());
            KahluaTableImpl::rawset(&result, Object::Number(index.into()), name);
            index += 1;
        }
    }
    Ok(Object::Table(result))
}

pub(super) fn global(name: &str) -> Option<Imp> {
    Some(match name {
        "getAllOutfits" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = all_outfits(s, bool_arg(cf, 0)?)?;
            ret(cf, v)
        },
        "getAllItemsForBodyLocation" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = items_for_location(s, string_arg(cf, 0)?.as_deref())?;
            ret(cf, v)
        },
        _ => return None,
    })
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // IsoObject.removeFromWorld: out of the cell's process lists, its light and its sound. The session finds what
        // it processes on the squares, so an object leaves those with removeFromSquare
        (OBJECT, "removeFromWorld") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            map_object(&this(cf)?)?;
            Ok(0)
        },
        // IsoObject.removeFromSquare: off the lists of its square, without the events of RemoveTileObject
        (OBJECT, "removeFromSquare") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this(cf)?;
            let o = map_object(&u)?;
            if o.loose.object.borrow().is_none() {
                let (x, y, z) = o.at;
                super::floor_items::remove_floor_object(s, &square_object(&s.state, x, y, z), &u)?;
            }
            Ok(0)
        },
        // IsoObject.setModData: `table`; `building::changed_mod_data` writes it
        ("zombie.iso.objects.IsoBarricade", "setModData") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let table = match cf.get(1) {
                Object::Nil => None,
                Object::Table(t) => Some(t),
                o => return Err(type_error("KahluaTable", &o)),
            };
            *map_object(&this(cf)?)?.mod_data.borrow_mut() = table;
            Ok(0)
        },
        _ => return None,
    })
}
