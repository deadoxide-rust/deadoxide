//! IsoGameCharacter's worn items over the session's player (WornItems, group "Human").
use std::rc::Rc;

use super::exposed_boot::{body_location_arg, body_location_object, worn_set_item};
use super::exposed_inventory_item::{item_arg, saved_item_object, ItemsRoot};
use super::exposed_methods::{bool_arg, npe, ret, type_error, want_args};
use super::exposed_player::IsoPlayerObject;
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::{compact_saved, item_of, not_ported};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::item_picker_roll::script_complex;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

fn owner(cf: &FrameRef) -> Result<Rc<IsoPlayerObject>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<IsoPlayerObject>()
            .and_then(|p| p.inventory.owner.upgrade())
            .ok_or_else(npe),
        _ => Err(npe()),
    }
}

/// WornItems.getItem(ItemBodyLocation): the first item worn there.
pub(super) fn worn_at(
    p: &Rc<IsoPlayerObject>,
    location: Option<&ResourceLocation>,
) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    let saved = {
        let player = p.player.borrow();
        let worn = player.worn_items.iter();
        location.and_then(|l| worn.clone().find(|(at, _)| at == l).map(|(_, i)| *i))
    };
    match saved.map(|i| saved_item_object(p, i)).transpose()? {
        Some(Object::Userdata(u)) => Ok(Some(u)),
        _ => {
            let away = p.away.borrow();
            let mut worn = away.worn.iter();
            Ok(location.and_then(|l| worn.find(|(at, _)| at == l).map(|(_, i)| i.clone())))
        }
    }
}

/// zombie.characters.IsoGameCharacter.setWornItem(ItemBodyLocation, InventoryItem, boolean). An item the character
/// takes off and has no room for falls on the floor: NOT PORTED, it stays in the inventory. The wetness, the model and
/// the ragdoll flag it refreshes are the world scene's. An item outside the character's own inventory is refused.
/// IsoGameCharacter.getWornItem of a body location of the game
pub(super) fn worn_on(
    p: &Rc<IsoPlayerObject>,
    location: &str,
) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    let location = ResourceLocation::of(location).map_err(|e| not_ported(&e))?;
    worn_at(p, Some(&location))
}

/// Clothing.Unwear and setClothingItem_Back(null) of a worn item: its location is emptied
pub(super) fn remove_worn(
    s: &Rc<JavaStatics>,
    p: &Rc<IsoPlayerObject>,
    item: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    match location_of(p, item)? {
        Some(location) => set_worn(s, p, Some(location), None),
        None => Ok(()),
    }
}

fn set_worn(
    s: &Rc<JavaStatics>,
    p: &Rc<IsoPlayerObject>,
    location: Option<ResourceLocation>,
    item: Option<&Rc<dyn Userdata>>,
) -> Result<(), Fail> {
    let current = worn_at(p, location.as_ref())?;
    let same = match (&current, item) {
        (None, None) => true,
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        _ => false,
    };
    if same {
        return Ok(());
    }
    let location = location.ok_or_else(npe)?;
    let index = match item {
        Some(item) => {
            let at = item_of(item)?.place();
            match (&at.owner, at.path.as_slice()) {
                (ItemsRoot::Player(of), [i]) if of.ptr_eq(&Rc::downgrade(p)) => Some(*i),
                _ => {
                    return Err(not_ported(
                        "wearing an item that is not in the character's inventory",
                    ))
                }
            }
        }
        None => None,
    };
    let group = s.state.body_locations.borrow_mut().get_group("Human")?;
    let mut player = p.player.borrow_mut();
    compact_saved(&mut player);
    p.away.borrow_mut().worn.retain(|(at, _)| *at != location);
    let hat = matches!(location.to_string().as_str(), "base:hat" | "base:fullhat");
    worn_set_item(&group, &mut player.worn_items, location, index, |a, b| {
        a == b
    })?;
    let hair = &mut player.character.visual.hair_model;
    if hat && hair.as_ref().is_some_and(|h| h.contains("Mohawk")) {
        *hair = Some("MohawkFlat".into());
    }
    Ok(())
}

/// An ItemBodyLocation argument: null for nil.
fn location_or_nil(cf: &FrameRef, i: i32) -> Result<Option<ResourceLocation>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        _ => body_location_arg(cf, i).map(Some),
    }
}

pub(super) fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getWornItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = worn_at(&owner(cf)?, location_or_nil(cf, 1)?.as_ref())?;
            ret(cf, v.map_or(Object::Nil, Object::Userdata))
        },
        "setWornItem" => |s, _, cf, n| {
            if n == 4 {
                bool_arg(cf, 3)?;
            } else {
                want_args(n, true, 2)?;
            }
            let item = match cf.get(2) {
                Object::Nil => None,
                Object::Userdata(_) => Some(item_arg(cf, 2)?),
                o => return Err(type_error("InventoryItem", &o)),
            };
            set_worn(s, &owner(cf)?, location_or_nil(cf, 1)?, item.as_ref())?;
            Ok(0)
        },
        // IsoGameCharacter.removeWornItem(item[, forceDropTooHeavy]): `setWornItem(wornItems.getLocation(item), null)`
        "removeWornItem" => |s, _, cf, n| {
            if n == 3 {
                bool_arg(cf, 2)?;
            } else {
                want_args(n, true, 1)?;
            }
            let p = owner(cf)?;
            let location = match cf.get(1) {
                Object::Nil => None,
                _ => location_of(&p, &item_arg(cf, 1)?)?,
            };
            set_worn(s, &p, location, None)?;
            Ok(0)
        },
        "clearWornItems" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            owner(cf)?.player.borrow_mut().worn_items.clear();
            Ok(0)
        },
        _ => return None,
    })
}

/// WornItems.getLocation(InventoryItem)
fn location_of(
    p: &Rc<IsoPlayerObject>,
    item: &Rc<dyn Userdata>,
) -> Result<Option<ResourceLocation>, Fail> {
    let worn = p.player.borrow().worn_items.clone();
    for (location, i) in worn {
        if matches!(saved_item_object(p, i)?, Object::Userdata(u) if Rc::ptr_eq(&u, item)) {
            return Ok(Some(location));
        }
    }
    let away = p.away.borrow();
    let mut worn = away.worn.iter();
    Ok(worn
        .find(|(_, i)| Rc::ptr_eq(i, item))
        .map(|(location, _)| location.clone()))
}

/// A worn item's Lua object and where it is worn.
type WornObject = (ResourceLocation, Rc<dyn Userdata>);

/// The character's WornItems: (location, item).
pub(super) fn worn_values(p: &Rc<IsoPlayerObject>) -> Result<Vec<WornObject>, Fail> {
    let worn = p.player.borrow().worn_items.clone();
    let mut out = Vec::new();
    for (location, i) in worn {
        if let Object::Userdata(u) = saved_item_object(p, i)? {
            out.push((location, u));
        }
    }
    out.extend(p.away.borrow().worn.iter().cloned());
    Ok(out)
}

/// `chr.getBodyLocationGroup().isExclusive(a, b)`
pub(super) fn is_exclusive(
    s: &Rc<JavaStatics>,
    a: &ResourceLocation,
    b: &ResourceLocation,
) -> Result<bool, Fail> {
    use super::exposed_boot::body_location_object as location;
    let group = s.state.body_locations.borrow_mut().get_group("Human")?;
    Ok(group.is_exclusive(&location(s, a), &location(s, b))?)
}

pub(super) fn item_method(name: &str) -> Option<Imp> {
    Some(match name {
        // InventoryItem.getBodyLocation: the script's
        "getBodyLocation" => |s, _, cf, n| script_location(s, cf, n, "bodylocation"),
        // InventoryContainer.canBeEquipped (and Radio's): the script's; null for the others
        "canBeEquipped" => |s, _, cf, n| script_location(s, cf, n, "canbeequipped"),
        _ => return None,
    })
}

fn script_location(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, key: &str) -> super::exposer::Ret {
    want_args(n, true, 0)?;
    let class = cf.get(0).class().map_or("", |c| c.name);
    if key == "canbeequipped"
        && !(class.ends_with(".InventoryContainer") || class.ends_with(".Radio"))
    {
        return ret(cf, Object::Nil);
    }
    let v = super::container_items::with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
        script_complex(i, key).and_then(|v| ResourceLocation::of(crate::java::trim(v)).ok())
    })?;
    ret(cf, v.map_or(Object::Nil, |l| body_location_object(s, &l)))
}
