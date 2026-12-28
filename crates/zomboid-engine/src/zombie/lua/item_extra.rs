//! What the scripts ask of items, containers and item scripts besides the big modules (`item_state`, `item_fields`,
//! `container_items`): the overloads that take an `ItemKey`, SpawnWorldInventoryItem, the sounds and tables of
//! zombie.scripting.objects.Item, the fields of the smaller item classes.
use std::cell::RefCell;
use std::rc::Rc;

use super::container_items::with_script_and_all;
use super::exposed_game::with_item;
use super::exposed_inventory_item::{item_arg, registry_arg};
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, object_to_string, ret, ret_bool, ret_float, ret_int,
    ret_str, string_arg, ud, want_args, ArrayListObject,
};
use super::exposed_sprites::with_sprites;
use super::exposer::{Fail, Imp, JavaObject, JavaStatics, Ret};
use super::item_place::{hand, not_ported, read_item};
use super::item_state::set;
use super::new_game_player::perk_level;
use super::object_state::method;
use crate::java;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{
    script_bool, script_complex, script_int, script_item_type, script_str,
};
use crate::zombie::scripting::item::Item as ScriptItem;

type Js = Rc<JavaStatics>;
type Held = Rc<dyn Userdata>;

const CONTAINER: &str = "zombie.inventory.ItemContainer";
const SCRIPT: &str = "zombie.scripting.objects.Item";
const SQUARE: &str = "zombie.iso.IsoGridSquare";

fn receiver(cf: &FrameRef) -> Result<Held, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => Ok(u),
        _ => Err(npe()),
    }
}

/// `itemKey.toString()` where the argument is an ItemKey, else the argument
fn key_text(o: Object) -> Object {
    let text = match &o {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<JavaObject>()
            .filter(|o| o.class.name == "zombie.scripting.objects.ItemKey")
            .and_then(object_to_string),
        _ => None,
    };
    text.map_or(o, |t| Object::str(&t))
}

fn array_list(items: Vec<Object>) -> Object {
    ud(Rc::new(ArrayListObject(RefCell::new(items))))
}

/// `getItems()` of a container, as it is now
fn items(s: &Js, t: &mut KahluaThread, c: &Held) -> Result<Vec<Held>, Fail> {
    let list = match method(s, t, c, "getItems", &[])? {
        Object::Userdata(u) => u,
        _ => return Err(npe()),
    };
    let size = match method(s, t, &list, "size", &[])? {
        Object::Number(v) => v as i32,
        _ => 0,
    };
    let mut all = Vec::new();
    for i in 0..size {
        if let Object::Userdata(u) = method(s, t, &list, "get", &[Object::Number(i.into())])? {
            all.push(u);
        }
    }
    Ok(all)
}

/// zombie.inventory.ItemContainer.AddItem(type, useDelta): true when the item was made
fn add_with_delta(
    s: &Js,
    t: &mut KahluaThread,
    c: &Held,
    kind: Object,
    delta: f32,
) -> Result<bool, Fail> {
    let Object::Userdata(item) = method(s, t, c, "AddItem", &[kind])? else {
        return Ok(false);
    };
    if read_item(&item, |i| Ok(i.item_type == ItemType::Drainable))? {
        let uses = (super::item_uses::max_uses(s, &item)? as f32 * delta) as i32;
        method(
            s,
            t,
            &item,
            "setCurrentUses",
            &[Object::Number(uses.into())],
        )?;
    }
    Ok(true)
}

fn container_method(name: &str) -> Option<Imp> {
    Some(match name {
        // addItem(ItemKey), addItem(InventoryItem): AddItem
        "addItem" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let v = method(s, t, &receiver(cf)?, "AddItem", &[key_text(cf.get(1))])?;
            ret(cf, v)
        },
        // addItems(ItemKey, count): AddItems(String, count), what was made of them
        "addItems" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let v = add_items(s, t, cf)?;
            ret(cf, v)
        },
        // SpawnItem(String), (ItemKey), (InventoryItem), (String, useDelta). SynchSpawn is a server's packet
        "SpawnItem" => |s, t, cf, n| {
            let c = receiver(cf)?;
            let what = key_text(cf.get(1));
            if n == 3 {
                let b = add_with_delta(s, t, &c, what, float_arg(cf, 2)?)?;
                return ret_bool(cf, b);
            }
            want_args(n, true, 1)?;
            if matches!(what, Object::String(_)) {
                let v = method(s, t, &c, "AddItem", &[what])?;
                return ret(cf, v);
            }
            // the original only puts a null in, and then fails on it
            if matches!(what, Object::Nil) {
                return Err(npe());
            }
            Ok(0)
        },
        // ItemContainer.findHumanCorpseItem: findItem(InventoryItem::isHumanCorpse, false)
        "findHumanCorpseItem" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            for item in items(s, t, &receiver(cf)?)? {
                let is = method(s, t, &item, "isHumanCorpse", &[])?;
                if matches!(is, Object::Boolean(true)) {
                    return ret(cf, Object::Userdata(item));
                }
            }
            ret(cf, Object::Nil)
        },
        // ItemContainer.takeItemsFrom: `while (!other.isEmpty()) { other.Remove(first); AddItem(first); }`
        "takeItemsFrom" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let c = receiver(cf)?;
            let Object::Userdata(other) = cf.get(1) else {
                return Err(npe());
            };
            for item in items(s, t, &other)? {
                let item = Object::Userdata(item);
                method(s, t, &other, "Remove", std::slice::from_ref(&item))?;
                method(s, t, &c, "AddItem", &[item])?;
            }
            Ok(0)
        },
        // ItemContainer.setCustomName: the parent's mod data `<type>_customContainerName`
        "setCustomName" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let c = receiver(cf)?;
            let kind = method(s, t, &c, "getType", &[])?.java_to_string();
            let Object::Userdata(parent) = method(s, t, &c, "getParent", &[])? else {
                return Err(npe());
            };
            let name = string_arg(cf, 1)?.unwrap_or_else(|| "null".into());
            let Object::Table(data) = method(s, t, &parent, "getModData", &[])? else {
                return Err(npe());
            };
            crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl::rawset(
                &data,
                Object::str(&format!("{kind}_customContainerName")),
                Object::str(&name),
            );
            Ok(0)
        },
        _ => return None,
    })
}

fn add_items(s: &Js, t: &mut KahluaThread, cf: &FrameRef) -> Result<Object, Fail> {
    let c = receiver(cf)?;
    let kind = key_text(cf.get(1));
    let mut made = Vec::new();
    for _ in 0..int_arg(cf, 2)? {
        let v = method(s, t, &c, "AddItem", std::slice::from_ref(&kind))?;
        if !matches!(v, Object::Nil) {
            made.push(v);
        }
    }
    Ok(array_list(made))
}

// ---- the item script ----

/// `parts` of the last `key` line of the script, split at `;`
fn split_list(i: &ScriptItem, key: &str) -> Option<Vec<String>> {
    let v = script_complex(i, key)?;
    Some(v.split(';').map(|v| java::trim(v).to_owned()).collect())
}

/// zombie.scripting.objects.Item.getSoundByID: the `SoundMap = <id> <sound>` lines, the last of an id wins
fn sound_by_id<'i>(i: &'i ScriptItem, id: &str) -> Option<&'i str> {
    i.unported.iter().rev().find_map(|(k, v)| {
        let mut parts = v.split_whitespace();
        let (key, sound) = (parts.next()?, parts.next()?);
        (k == "soundmap" && parts.next().is_none() && key == id).then_some(sound)
    })
}

macro_rules! script_text {
    ($field:literal) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| ret_str(cf, script_str(i, $field)))
        }
    };
}

fn script_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getReplaceOnUse" => script_text!("replaceOnUse"),
        "getReplaceOnDeplete" => script_text!("replaceOnDeplete"),
        "getStaticModel" => script_text!("staticModel"),
        "getSkillTrained" => script_text!("skillTrained"),
        "getMapID" => script_text!("map"),
        "getModuleName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| ret_str(cf, Some(&i.module)))
        },
        "getColorRed" => |s, _, cf, n| super::exposed_game::script_color(s, cf, n, "colorRed"),
        "getColorGreen" => |s, _, cf, n| super::exposed_game::script_color(s, cf, n, "colorGreen"),
        "getColorBlue" => |s, _, cf, n| super::exposed_game::script_color(s, cf, n, "colorBlue"),
        // getSoundByID(String), (SoundMapKey)
        "getSoundByID" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = match cf.get(1) {
                Object::Userdata(_) => {
                    let id = registry_arg(cf, 1, "zombie.scripting.objects.SoundMapKey")?;
                    Some(id.rsplit(':').next().unwrap_or(id).to_owned())
                }
                _ => string_arg(cf, 1)?,
            };
            with_item(s, cf, |i| {
                ret_str(cf, id.as_deref().and_then(|id| sound_by_id(i, id)))
            })
        },
        // Item.weaponCategories: of every `Categories` line
        "containsWeaponCategory" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = registry_arg(cf, 1, "zombie.scripting.objects.WeaponCategory")?;
            let plain = |v: &str| {
                let v = java::trim(v).to_ascii_lowercase();
                v.strip_prefix("base:").map(str::to_owned).unwrap_or(v)
            };
            let id = plain(id);
            with_item(s, cf, |i| {
                let mut lines = i.unported.iter().filter(|(k, _)| k == "categories");
                let b = lines.any(|(_, v)| v.split(';').any(|c| plain(c) == id));
                ret_bool(cf, b)
            })
        },
        "getLearnedRecipes" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let l = with_item(s, cf, |i| Ok(split_list(i, "learnedrecipes")))?;
            ret(cf, strings(l))
        },
        "getClothingItemExtra" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let l = with_item(s, cf, |i| Ok(split_list(i, "clothingitemextra")))?;
            ret(cf, strings(l))
        },
        // `itemType == FOOD || itemType == DRAINABLE && spice`
        "isSpice" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(s, cf, |i| {
                let kind = script_item_type(i).map_err(|e| not_ported(&e))?;
                let b = kind == ItemType::Food
                    || kind == ItemType::Drainable && script_bool(i, "spice");
                ret_bool(cf, b)
            })
        },
        _ => return None,
    })
}

fn strings(l: Option<Vec<String>>) -> Object {
    l.map_or(Object::Nil, |l| {
        array_list(l.iter().map(|v| Object::str(v)).collect())
    })
}

// ---- the items ----

/// zombie.inventory.InventoryItem.equipParent: the character that has the item in a hand
fn equip_parent(s: &Js, item: &Held) -> Result<Option<Held>, Fail> {
    let all: Vec<_> = s
        .state
        .iso_players
        .borrow()
        .iter()
        .flatten()
        .cloned()
        .collect();
    for p in all {
        let Object::Userdata(u) = &p else {
            continue;
        };
        let own = u
            .as_any()
            .downcast_ref::<super::exposed_player::IsoPlayerObject>();
        let Some(own) = own.and_then(|p| p.inventory.owner.upgrade()) else {
            continue;
        };
        for primary in [true, false] {
            if hand(&own, primary)?.is_some_and(|h| Rc::ptr_eq(&h, item)) {
                return Ok(Some(u.clone()));
            }
        }
    }
    Ok(None)
}

fn sound_text(s: &Js, cf: &FrameRef, n: i32, field: &str) -> Ret {
    want_args(n, true, 0)?;
    let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
        script_str(i, field).map(str::to_owned)
    })?;
    ret_str(cf, v.as_deref())
}

/// zombie.inventory.InventoryItem.getStringItemType
fn string_item_type(i: &ScriptItem) -> Result<&'static str, Fail> {
    let kind = script_item_type(i).map_err(|e| not_ported(&e))?;
    let ranged = script_bool(i, "ranged");
    let ammo = script_complex(i, "ammotype").is_some();
    Ok(match kind {
        ItemType::Food if script_bool(i, "cannedFood") => "CannedFood",
        ItemType::Food => "Food",
        _ if script_str(i, "displayCategory") == Some("Ammo") => "Ammo",
        ItemType::Weapon if !ranged => "MeleeWeapon",
        ItemType::WeaponPart | ItemType::Weapon => "RangedWeapon",
        ItemType::Normal if ammo => "RangedWeapon",
        ItemType::Literature => "Literature",
        _ if script_bool(i, "medical") => "Medical",
        _ if script_bool(i, "survivalGear") => "SurvivalGear",
        _ if script_bool(i, "mechanicsItem") => "Mechanic",
        _ => "Other",
    })
}

/// `static_field` of an exposed class, as a script reads it
fn field(s: &Js, t: &mut KahluaThread, class: &str, name: &str) -> Result<Object, Fail> {
    let env = Object::Table(s.env()?);
    let class = t.tableget(&env, &Object::str(class)).map_err(Fail::Lua)?;
    t.tableget(&class, &Object::str(name)).map_err(Fail::Lua)
}

fn truth(o: Object) -> bool {
    matches!(o, Object::Boolean(true))
}

/// zombie.inventory.InventoryItem.isPureWater(includeTainted)
fn is_pure_water(s: &Js, t: &mut KahluaThread, item: &Held, tainted: bool) -> Result<bool, Fail> {
    let Object::Userdata(fc) = method(s, t, item, "getFluidContainer", &[])? else {
        return Ok(false);
    };
    if truth(method(s, t, &fc, "isEmpty", &[])?) {
        return Ok(false);
    }
    let water = field(s, t, "Fluid", "Water")?;
    if truth(method(s, t, &fc, "isPureFluid", &[water])?) {
        return Ok(true);
    }
    if !tainted {
        return Ok(false);
    }
    let water = field(s, t, "Fluid", "TaintedWater")?;
    Ok(truth(method(s, t, &fc, "isPureFluid", &[water])?))
}

fn item_method(name: &str) -> Option<Imp> {
    Some(match name {
        // InventoryItem.getSquare, getX, getY: equipParent's
        "getSquare" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let v = match equip_parent(s, &item_arg(cf, 0)?)? {
                Some(p) => method(s, t, &p, "getSquare", &[])?,
                None => Object::Nil,
            };
            ret(cf, v)
        },
        "getX" => |s, t, cf, n| coordinate(s, t, cf, n, "getX"),
        "getY" => |s, t, cf, n| coordinate(s, t, cf, n, "getY"),
        // InventoryItem.setAge; a Food keeps its own
        "setAge" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            item_arg(cf, 0)?;
            set(cf, |i| {
                if let ItemKind::Food(f) = &mut i.kind {
                    f.age = v;
                }
                // `age` of the other classes is read by nothing the scripts reach
                Ok(())
            })
        },
        "setID" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            set(cf, |i| {
                i.id = v;
                Ok(())
            })
        },
        // `beingFilled` and `doingExtendedPlacement`: the first is read by nothing; NOT PORTED: the model of an item
        // under placement drawn where it was left while its square is redrawn
        "setBeingFilled" | "setDoingExtendedPlacement" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            bool_arg(cf, 1)?;
            item_arg(cf, 0)?;
            Ok(0)
        },
        // InventoryItem.setItemHeat: held to 0..3
        "setItemHeat" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            set_heat(cf, float_arg(cf, 1)?.clamp(0.0, 3.0))
        },
        // InventoryItem.setColor(Color): `col`
        "setColor" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(c) = cf.get(1) else {
                return Err(npe());
            };
            let c = c
                .as_any()
                .downcast_ref::<super::exposed_boot::ColorObject>()
                .ok_or_else(|| super::exposed_methods::type_error("Color", &cf.get(1)))?;
            let col = {
                let c = c.0.borrow();
                [c.r, c.g, c.b, c.a]
            };
            set(cf, |i| {
                i.col = col;
                Ok(())
            })
        },
        "getFillFromDispenserSound" => |s, _, cf, n| sound_text(s, cf, n, "fillFromDispenserSound"),
        "getFillFromLakeSound" => |s, _, cf, n| sound_text(s, cf, n, "fillFromLakeSound"),
        "getFillFromTapSound" => |s, _, cf, n| sound_text(s, cf, n, "fillFromTapSound"),
        "getFillFromToiletSound" => |s, _, cf, n| sound_text(s, cf, n, "fillFromToiletSound"),
        "getStringItemType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| string_item_type(i))??;
            ret_str(cf, Some(v))
        },
        "isPureWater" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let v = is_pure_water(s, t, &item_arg(cf, 0)?, bool_arg(cf, 1)?)?;
            ret_bool(cf, v)
        },
        // InventoryItem.getExtinguishedItem: instanceItem(replaceOnExtinguish) in the state of this one
        "getExtinguishedItem" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let item = item_arg(cf, 0)?;
            let name = with_script_and_all(s, &item, |_, i, _| {
                script_str(i, "replaceOnExtinguish").map(str::to_owned)
            })?;
            let Some(name) = name else {
                return ret(cf, Object::Nil);
            };
            let new = super::instance_item::instance_session_item(s, t, &name)?;
            if let Object::Userdata(new) = &new {
                super::crafting::item_ops::copy_condition_states_from(s, t, new, &item)?;
            }
            ret(cf, new)
        },
        // InventoryItem.createCloneItem: only with -debug, which the port has not
        "createCloneItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            item_arg(cf, 0)?;
            ret(cf, Object::Nil)
        },
        // InventoryItem.setReplaceOnUse(type), DrainableComboItem.setReplaceOnDeplete(type)
        "setReplaceOnUse" => |s, _, cf, n| replace_with(s, cf, n, false),
        "setReplaceOnDeplete" => |s, _, cf, n| replace_with(s, cf, n, true),
        // InventoryItem.getTags: the script's
        "getTags" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let item = item_arg(cf, 0)?;
            let script = match method(s, t, &item, "getScriptItem", &[])? {
                Object::Userdata(u) => u,
                _ => return Err(npe()),
            };
            let v = method(s, t, &script, "getTags", &[])?;
            ret(cf, v)
        },
        _ => return None,
    })
}

/// `itemHeat` of a Food; the others have no heat the port keeps
fn set_heat(cf: &FrameRef, v: f32) -> Ret {
    set(cf, |i| {
        if let ItemKind::Food(f) = &mut i.kind {
            f.heat = v;
            return Ok(());
        }
        Err(not_ported(
            "InventoryItem.setItemHeat of an item that is no Food",
        ))
    })
}

fn coordinate(s: &Js, t: &mut KahluaThread, cf: &FrameRef, n: i32, name: &str) -> Ret {
    want_args(n, true, 0)?;
    match equip_parent(s, &item_arg(cf, 0)?)? {
        Some(p) => {
            let v = method(s, t, &p, name, &[])?;
            ret(cf, v)
        }
        None => ret_float(cf, f32::MAX),
    }
}

/// `replaceOnUseFullType = moduleDotType(getModule(), type)`, for `item_uses::use_item`
fn replace_with(s: &Js, cf: &FrameRef, n: i32, deplete: bool) -> Ret {
    want_args(n, true, 1)?;
    let item = item_arg(cf, 0)?;
    let (id, module) = with_script_and_all(s, &item, |i, script, _| (i.id, script.module.clone()))?;
    let v = string_arg(cf, 1)?.map(|v| {
        if v.contains('.') {
            v
        } else {
            format!("{module}.{v}")
        }
    });
    let mut all = s.state.item_replacements.borrow_mut();
    all.insert((id, deplete), v);
    Ok(0)
}

fn moveable_method(name: &str) -> Option<Imp> {
    fn sprite(i: &InventoryItem) -> Result<Option<String>, Fail> {
        match &i.kind {
            ItemKind::Moveable(m) | ItemKind::Radio(m, _) => {
                Ok(Some(m.world_sprite.clone()).filter(|v| !v.is_empty()))
            }
            _ => Err(npe()),
        }
    }
    Some(match name {
        "getWorldSprite" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, sprite)?;
            ret_str(cf, v.as_deref())
        },
        "getSpriteGrid" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = match read_item(&item_arg(cf, 0)?, sprite)? {
                Some(v) => {
                    let r = with_sprites(s, |t| Ok(t.sprites.get_sprite(&v)))?;
                    super::world_object::sprite_grid(s, r)?
                }
                None => Object::Nil,
            };
            ret(cf, v)
        },
        // Moveable.CanBeDroppedOnFloor: `canBeDroppedOnFloor` is never set
        "CanBeDroppedOnFloor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = match read_item(&item_arg(cf, 0)?, sprite)? {
                Some(v) => with_sprites(s, |t| {
                    let r = t.sprites.get_sprite(&v);
                    let r = t.sprites.sprite(r);
                    Ok(r.sprite_grid.is_some()
                        && !r.properties.has_str(&t.alias, "ForceSingleItem"))
                })?,
                None => false,
            };
            ret_bool(cf, v)
        },
        _ => return None,
    })
}

fn weapon_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getSoundRadius" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v =
                with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| script_int(i, "soundRadius"))?;
            ret_int(cf, v)
        },
        "getSoundVolume" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v =
                with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| script_int(i, "soundVolume"))?;
            ret_int(cf, v)
        },
        "isDamageMakeHole" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                script_bool(i, "damageMakeHole")
            })?;
            ret_bool(cf, v)
        },
        _ => return None,
    })
}

fn bag_method(name: &str) -> Option<Imp> {
    Some(match name {
        // InventoryContainer.getItemContainer: `container`, as getInventory
        "getItemContainer" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let v = method(s, t, &item_arg(cf, 0)?, "getInventory", &[])?;
            ret(cf, v)
        },
        // `getInventory().getItems().get(index)`
        "getItem" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let v = match method(s, t, &item_arg(cf, 0)?, "getInventory", &[])? {
                Object::Userdata(c) => match method(s, t, &c, "getItems", &[])? {
                    Object::Userdata(l) => method(s, t, &l, "get", &[cf.get(1)])?,
                    _ => return Err(npe()),
                },
                _ => Object::Nil,
            };
            ret(cf, v)
        },
        _ => return None,
    })
}

fn key_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getNumberOfKey" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| match &i.kind {
                ItemKind::Key(k) => Ok(i32::from(k.number_of_key)),
                _ => Err(npe()),
            })?;
            ret_int(cf, v)
        },
        // saved as one byte, which is all the port keeps of it
        "setNumberOfKey" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            set(cf, |i| match &mut i.kind {
                ItemKind::Key(k) => {
                    k.number_of_key = v as i8;
                    Ok(())
                }
                _ => Err(npe()),
            })
        },
        _ => return None,
    })
}

// ---- the ground ----

/// zombie.iso.IsoGridSquare.SpawnWorldInventoryItem: AddWorldInventoryItem, then SynchSpawn (a server's packet).
/// (ItemKey), (ItemKey or String, x, y, height[, autoAge or count]), (InventoryItem, x, y, height, transmit)
fn spawn_world_item(s: &Js, t: &mut KahluaThread, cf: &FrameRef, n: i32) -> Ret {
    let q = receiver(cf)?;
    let what = key_text(cf.get(1));
    let zero = Object::Number(0.0);
    let mut args = match n {
        2 => vec![what, zero.clone(), zero.clone(), zero],
        5 | 6 => vec![what, cf.get(2), cf.get(3), cf.get(4)],
        _ => {
            want_args(n, true, 4)?;
            return Ok(0);
        }
    };
    if let (6, Object::Number(count)) = (n, cf.get(5)) {
        for _ in 0..count as i32 {
            method(s, t, &q, "AddWorldInventoryItem", &args)?;
        }
        return Ok(0);
    }
    if n == 6 {
        args.push(cf.get(5));
    }
    let v = method(s, t, &q, "AddWorldInventoryItem", &args)?;
    ret(cf, v)
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        CONTAINER => return container_method(name),
        SCRIPT => return script_method(name),
        SQUARE if name == "SpawnWorldInventoryItem" => return Some(spawn_world_item),
        _ => {}
    }
    let own = match class.strip_prefix("zombie.inventory.")? {
        "types.Moveable" | "types.Radio" => moveable_method(name),
        "types.HandWeapon" => weapon_method(name),
        "types.InventoryContainer" => bag_method(name),
        "types.Key" => key_method(name),
        "InventoryItem" => None,
        other if other.starts_with("types.") => None,
        _ => return None,
    };
    own.or_else(|| item_method(name))
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != "zombie.inventory.types.Clothing" {
        return None;
    }
    /// `max(1, max * (max(1, Tailoring) / 10))` of the fabric's defence
    fn defense(s: &Js, cf: &FrameRef, n: i32, bite: bool) -> Ret {
        want_args(n, false, 2)?;
        let p = super::timed_action::character_arg(cf, 0)?;
        let level = perk_level(&p, "Tailoring").max(1);
        let fabric = with_script_and_all(s, &item_arg(cf, 1)?, |_, i, _| {
            script_str(i, "fabricType").map(str::to_owned)
        })?;
        let (scratch, teeth) = match fabric.as_deref() {
            Some("Cotton") => (5, 0),
            Some("Denim") => (10, 5),
            Some("Leather") => (20, 10),
            _ => return Err(npe()),
        };
        let max = if bite { teeth } else { scratch };
        if bite && max <= 0 {
            return ret_int(cf, 0);
        }
        let v = 1.0f32.max(max as f32 * (level as f32 / 10.0f32)) as i32;
        ret_int(cf, v)
    }
    Some(match name {
        "getBiteDefenseFromItem" => |s, _, cf, n| defense(s, cf, n, true),
        "getScratchDefenseFromItem" => |s, _, cf, n| defense(s, cf, n, false),
        _ => return None,
    })
}
