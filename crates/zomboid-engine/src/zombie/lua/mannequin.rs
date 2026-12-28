//! What a mannequin wears, for the loot window (switch outfit, wear all) and for the clothes put on it. The clothes are
//! the items of its container; which ones it wears comes from the save the first time Lua asks.
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::container_items::with_script_and_all;
use super::exposed_boot::{body_location_object, worn_set_item};
use super::exposed_doors::{map_object, on};
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{
    hash, int_arg, npe, ret, ret_bool, ret_int, want_args, ArrayListObject,
};
use super::exposed_player::MapObjectObject;
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::floor_items::with_factory;
use super::item_place::{not_ported, read_item};
use super::object_state::method;
use crate::java_nio::ByteBuffer;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{rstr, JavaClass, Object, Throwable, Userdata};
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::inventory::item_picker_roll::script_complex;
use crate::zombie::iso::chunk_save::{ClassSave, WORLD_VERSION};
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

type Js = Rc<JavaStatics>;
type Held = Rc<dyn Userdata>;
/// `WornItems.items`: the location and the item's id
type Worn = Vec<(ResourceLocation, i32)>;

const MANNEQUIN: &str = "zombie.iso.objects.IsoMannequin";
const WORN_ITEMS: &str = "zombie.characters.WornItems.WornItems";
const WORN_ITEM: &str = "zombie.characters.WornItems.WornItem";
const DIRECTIONS: &str = "zombie.iso.IsoDirections";

/// `wornItems` of the mannequins Lua asked about
#[derive(Default)]
pub struct Mannequins(RefCell<Vec<(Weak<MapObjectObject>, Worn)>>);

/// IsoMannequin.wornItems as a Lua value
struct MannequinWorn(Weak<MapObjectObject>);

/// One zombie.characters.WornItems.WornItem of a mannequin
struct MannequinWornItem(ResourceLocation, Object);

impl Userdata for MannequinWorn {
    fn class(&self) -> &'static JavaClass {
        class_named(WORN_ITEMS)
    }
    fn java_to_string(&self) -> String {
        format!("{WORN_ITEMS}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Userdata for MannequinWornItem {
    fn class(&self) -> &'static JavaClass {
        class_named(WORN_ITEM)
    }
    fn java_to_string(&self) -> String {
        format!("{WORN_ITEM}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn held(o: Object) -> Result<Held, Fail> {
    match o {
        Object::Userdata(u) => Ok(u),
        _ => Err(npe()),
    }
}

fn id_of(o: &Object) -> Result<i32, Fail> {
    read_item(&held(o.clone())?, |i| Ok(i.id))
}

/// The items of the mannequin's container
fn items(s: &Js, t: &mut KahluaThread, u: &Held) -> Result<Vec<Object>, Fail> {
    let c = held(method(s, t, u, "getContainer", &[])?)?;
    let l = held(method(s, t, &c, "getItems", &[])?)?;
    let l = l.as_any().downcast_ref::<ArrayListObject>();
    let all = l.ok_or_else(npe)?.0.borrow().clone();
    Ok(all)
}

/// IsoMannequin.load's `wornItems`: the locations with the places of the items in the saved container. A mannequin of
/// the map that was never saved wears nothing: `initOutfit` is NOT PORTED.
fn from_save(s: &Js, o: &MapObjectObject) -> Result<Worn, Fail> {
    let saved = on(s, o, |_, o, _, _| {
        Ok(match o.save.as_ref().map(|v| &v.class) {
            Some(ClassSave::Mannequin(m)) => m.worn_items.clone(),
            _ => Vec::new(),
        })
    })?;
    let raw = match o.containers(s)?.first() {
        Some(c) => c.c.borrow().raw.clone(),
        None => Vec::new(),
    };
    if saved.is_empty() || raw.is_empty() {
        return Ok(Vec::new());
    }
    let was = with_factory(s, |f| {
        ItemContainer::default().load(&mut ByteBuffer::wrap(&raw), WORLD_VERSION, f)
    })?;
    let mut worn = Vec::new();
    for (location, i) in saved {
        let item = usize::try_from(i).ok().and_then(|i| was.get(i)?.as_ref());
        if let (Some(item), Ok(location)) = (item, ResourceLocation::of(&location)) {
            worn.push((location, item.id));
        }
    }
    Ok(worn)
}

/// `wornItems` now, after IsoMannequin.checkClothing: without the items that left the container
fn worn(s: &Js, t: &mut KahluaThread, u: &Held) -> Result<Vec<(ResourceLocation, Object)>, Fail> {
    let o = map_object(u)?;
    let known = {
        let all = s.state.mannequins.0.borrow();
        let own = all.iter().find(|(w, _)| std::ptr::eq(w.as_ptr(), o));
        own.map(|(_, w)| w.clone())
    };
    let known = match known {
        Some(w) => w,
        None => from_save(s, o)?,
    };
    let mut now = Vec::new();
    if !known.is_empty() {
        let here = items(s, t, u)?;
        let ids = here.iter().map(id_of).collect::<Result<Vec<_>, _>>()?;
        for (location, id) in known {
            if let Some(i) = ids.iter().position(|i| *i == id) {
                now.push((location, here[i].clone()));
            }
        }
    }
    let ids = now.iter().map(|(l, o)| Ok((l.clone(), id_of(o)?)));
    keep(s, o, ids.collect::<Result<_, Fail>>()?);
    Ok(now)
}

fn keep(s: &JavaStatics, o: &MapObjectObject, worn: Worn) {
    forget(s, o);
    let mut all = s.state.mannequins.0.borrow_mut();
    all.push((o.weak(), worn));
}

/// The mannequin's save was replaced (IsoMannequin.getCustomSettingsFromItem): read it again.
pub(super) fn forget(s: &JavaStatics, o: &MapObjectObject) {
    let mut all = s.state.mannequins.0.borrow_mut();
    all.retain(|(w, _)| w.strong_count() > 0 && !std::ptr::eq(w.as_ptr(), o));
}

/// zombie.iso.objects.IsoMannequin.setWornItem
fn set_worn_item(s: &Js, t: &mut KahluaThread, u: &Held, item: &Held) -> Result<bool, Fail> {
    let id = read_item(item, |i| Ok(i.id))?;
    let here = items(s, t, u)?;
    let ids = here.iter().map(id_of).collect::<Result<Vec<_>, _>>()?;
    if !ids.contains(&id) {
        return Ok(false);
    }
    let location = with_script_and_all(s, item, |i, d, _| {
        let key = match i.kind {
            _ if i.visual.is_none() => return None,
            ItemKind::Clothing(..) => "bodylocation",
            ItemKind::Container(_) => "canbeequipped",
            _ => return None,
        };
        let location = script_complex(d, key).map(crate::java::trim)?;
        ResourceLocation::of(location).ok()
    })?;
    let Some(location) = location else {
        return Ok(false);
    };
    let now = worn(s, t, u)?;
    let ids = now.iter().map(|(l, o)| Ok((l.clone(), id_of(o)?)));
    let mut ids = ids.collect::<Result<Worn, Fail>>()?;
    let group = s.state.body_locations.borrow_mut().get_group("Human")?;
    worn_set_item(&group, &mut ids, location, Some(id), |a, b| a == b)?;
    keep(s, map_object(u)?, ids);
    Ok(true)
}

/// zombie.iso.objects.IsoMannequin.wearItem: what the new piece pushed off goes to the character. The model is made
/// again by the world scene when it gets the container.
fn wear_item(s: &Js, t: &mut KahluaThread, u: &Held, item: &Held, chr: Object) -> Result<(), Fail> {
    if !set_worn_item(s, t, u, item)? || chr.is_nil() {
        return Ok(());
    }
    let container = held(method(s, t, u, "getContainer", &[])?)?;
    let inventory = held(method(s, t, &held(chr)?, "getInventory", &[])?)?;
    let worn = worn(s, t, u)?;
    let worn = worn.iter().map(|(_, o)| id_of(o));
    let worn = worn.collect::<Result<Vec<_>, _>>()?;
    for item in items(s, t, u)? {
        if !worn.contains(&id_of(&item)?) {
            method(s, t, &container, "Remove", std::slice::from_ref(&item))?;
            method(s, t, &inventory, "AddItem", &[item])?;
        }
    }
    Ok(())
}

/// zombie.iso.objects.IsoMannequin.getDirectionFromItem. NOT PORTED: an item without a mannequin in it (`getByteData()`
/// null), which the original dresses at random
fn direction_from_item(s: &Js, t: &mut KahluaThread, item: Object) -> Result<Object, Fail> {
    let south = s.field(DIRECTIONS, IsoDirections::S.name());
    if item.is_nil() {
        return Ok(south);
    }
    let item = held(item)?;
    let Object::String(sprite) = method(s, t, &item, "getWorldSprite", &[])? else {
        return Ok(south);
    };
    let sprite = rstr(&sprite);
    let mannequin = super::exposed_sprites::with_sprites(s, |t| {
        let Some(r) = t.sprites.named_map.get(sprite.as_str()).copied() else {
            return Ok(false);
        };
        let p = &t.sprites.sprite(r).properties;
        Ok(p.get(&t.alias, "CustomName") == Some("Mannequin"))
    })?;
    if !mannequin {
        return Ok(south);
    }
    if read_item(&item, |i| Ok(i.byte_data.is_none()))? {
        return Err(not_ported(
            "IsoMannequin.getDirectionFromItem of an item without a mannequin",
        ));
    }
    let Ok(saved) = super::moveables::mannequin_in_item(s, &item) else {
        return Ok(south);
    };
    Ok(match saved.class {
        ClassSave::Mannequin(m) => s.field(DIRECTIONS, IsoDirections::from_index(m.dir).name()),
        _ => south,
    })
}

/// The mannequin of a WornItems receiver; None: someone else's
fn owner(cf: &FrameRef) -> Result<Option<Held>, Fail> {
    let u = held(cf.get(0))?;
    let Some(w) = u.as_any().downcast_ref::<MannequinWorn>() else {
        return Ok(None);
    };
    let o = w.0.upgrade().ok_or_else(npe)?;
    Ok(Some(o))
}

/// The same method of the player's or the menu's list
fn other(
    class: &str,
    name: &str,
    s: &Js,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Result<i32, Fail> {
    let f = super::exposed_inventory_item::instance_method(class, name);
    f.ok_or_else(npe)?(s, t, cf, n)
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != MANNEQUIN {
        return None;
    }
    Some(match name {
        "getDirectionFromItem" => |s, t, cf, n| {
            want_args(n, false, 2)?;
            int_arg(cf, 1)?;
            let v = direction_from_item(s, t, cf.get(0))?;
            ret(cf, v)
        },
        // PLACEHOLDER: the mannequin under the furniture cursor is not drawn (its model is the world scene's)
        "renderMoveableItem" | "renderMoveableObject" => |_, _, cf, n| {
            want_args(n, false, 5)?;
            for i in 1..4 {
                int_arg(cf, i)?;
            }
            Ok(0)
        },
        _ => return None,
    })
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (MANNEQUIN, "getWornItems") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = held(cf.get(0))?;
            let list = MannequinWorn(map_object(&u)?.weak());
            ret(cf, Object::Userdata(Rc::new(list)))
        },
        (MANNEQUIN, "wearItem") => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let (u, item) = (held(cf.get(0))?, item_arg(cf, 1)?);
            wear_item(s, t, &u, &item, cf.get(2))?;
            Ok(0)
        },
        // IsoMannequin.rotate: setForwardIsoDirection
        (MANNEQUIN, "rotate") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            if !cf.get(1).is_nil() {
                method(s, t, &held(cf.get(0))?, "setDir", &[cf.get(1)])?;
            }
            Ok(0)
        },
        (WORN_ITEMS, "size") => |s, t, cf, n| {
            let Some(u) = owner(cf)? else {
                return other(WORN_ITEMS, "size", s, t, cf, n);
            };
            want_args(n, true, 0)?;
            let len = worn(s, t, &u)?.len();
            ret_int(cf, len as i32)
        },
        (WORN_ITEMS, "isEmpty") => |s, t, cf, n| {
            let Some(u) = owner(cf)? else {
                return other(WORN_ITEMS, "isEmpty", s, t, cf, n);
            };
            want_args(n, true, 0)?;
            let empty = worn(s, t, &u)?.is_empty();
            ret_bool(cf, empty)
        },
        (WORN_ITEMS, "get") => |s, t, cf, n| {
            let Some(u) = owner(cf)? else {
                return other(WORN_ITEMS, "get", s, t, cf, n);
            };
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let all = worn(s, t, &u)?;
            let one = usize::try_from(i).ok().and_then(|i| all.get(i).cloned());
            let Some((location, item)) = one else {
                return Err(Throwable::Java {
                    class: "java.lang.IndexOutOfBoundsException",
                    message: Some(format!("Index {i} out of bounds for length {}", all.len())),
                }
                .into());
            };
            let one = MannequinWornItem(location, item);
            ret(cf, Object::Userdata(Rc::new(one)))
        },
        (WORN_ITEMS, "getItemByIndex") => |s, t, cf, n| {
            let Some(u) = owner(cf)? else {
                return other(WORN_ITEMS, "getItemByIndex", s, t, cf, n);
            };
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let all = worn(s, t, &u)?;
            let one = usize::try_from(i).ok().and_then(|i| all.get(i).cloned());
            ret(cf, one.map_or(Object::Nil, |(_, item)| item))
        },
        (WORN_ITEMS, "contains") => |s, t, cf, n| {
            let Some(u) = owner(cf)? else {
                return other(WORN_ITEMS, "contains", s, t, cf, n);
            };
            want_args(n, true, 1)?;
            let id = match cf.get(1) {
                Object::Nil => None,
                _ => Some(read_item(&item_arg(cf, 1)?, |i| Ok(i.id))?),
            };
            let all = worn(s, t, &u)?;
            let all = all.iter().map(|(_, o)| id_of(o));
            let all = all.collect::<Result<Vec<_>, _>>()?;
            ret_bool(cf, id.is_some_and(|id| all.contains(&id)))
        },
        (WORN_ITEM, "getItem") => |s, t, cf, n| {
            let u = held(cf.get(0))?;
            let Some(w) = u.as_any().downcast_ref::<MannequinWornItem>() else {
                return other(WORN_ITEM, "getItem", s, t, cf, n);
            };
            want_args(n, true, 0)?;
            ret(cf, w.1.clone())
        },
        (WORN_ITEM, "getLocation") => |s, t, cf, n| {
            let u = held(cf.get(0))?;
            let Some(w) = u.as_any().downcast_ref::<MannequinWornItem>() else {
                return other(WORN_ITEM, "getLocation", s, t, cf, n);
            };
            want_args(n, true, 0)?;
            ret(cf, body_location_object(s, &w.0))
        },
        _ => return None,
    })
}
