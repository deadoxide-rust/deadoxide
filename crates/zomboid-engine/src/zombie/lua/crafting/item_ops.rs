//! What a craft does to an InventoryItem (zombie.inventory.InventoryItem, its subclasses and zombie.inventory.ItemUser):
//! condition, head condition, sharpness and their checks, the copies from one item to another, the uses.
//!
//! NOT PORTED: the server's branches, an item part of a vehicle, `Food.setTainted`.
use std::rc::Rc;

use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, LuaValue};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::core::math::pz_math::clamp;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{
    has_tag, script_bool, script_complex, script_float, script_int, script_str,
};
use crate::zombie::inventory::types::food::FoodSave;
use crate::zombie::lua::container_items::{function_object, with_script_and_all, world_item};
use crate::zombie::lua::exposed_inventory_item::{item_arg, write_item};
use crate::zombie::lua::exposed_methods::{ret_bool, ret_float, ret_int, want_args};
use crate::zombie::lua::exposed_player::{IsoPlayerObject, MapObjectObject, PlayerInventoryObject};
use crate::zombie::lua::exposed_ui::call_void;
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::lua::item_place::{
    add_item, container_of, do_remove_item, hand, item_of, loose_item, read_item,
    remove_from_hands, write_container,
};
use crate::zombie::lua::item_tooltip::Attributes;
use crate::zombie::lua::item_uses::{current_uses, set_current_uses, set_used_delta};
use crate::zombie::lua::new_game_player::{client, create_item, perk_level, shared};

use super::{Js, Value};

/// Runs `f` on the item, to change it.
pub(in crate::zombie::lua) fn write<R>(
    u: &Value,
    f: impl FnOnce(&mut InventoryItem) -> R,
) -> Result<R, Fail> {
    write_item(&item_of(u)?.place(), f)
}

pub(super) fn attributes(u: &Value) -> Result<Attributes, Fail> {
    read_item(u, |i| Ok(Attributes::of(i)))
}

/// `Rand.NextBool(int)`
/// `Rand.Next(max)`
pub(in crate::zombie::lua) fn next(s: &Js, max: i32) -> Result<i32, Fail> {
    Ok(client(s)?.rand_standard.borrow_mut().next(max))
}

pub(in crate::zombie::lua) fn next_bool(s: &Js, inv_probability: i32) -> Result<bool, Fail> {
    Ok(client(s)?
        .rand_standard
        .borrow_mut()
        .next_bool(inv_probability))
}

/// `getContainer().getParent()` as the character whose inventory holds the item (InventoryItem.getOwner).
pub(in crate::zombie::lua) fn owner(u: &Value) -> Result<Option<Rc<IsoPlayerObject>>, Fail> {
    let c = container_of(item_of(u)?)?;
    Ok(c.and_then(|c| {
        c.as_any()
            .downcast_ref::<PlayerInventoryObject>()
            .and_then(|inv| inv.owner.upgrade())
    }))
}

/// A script field of the item.
pub(in crate::zombie::lua) fn script<R>(
    s: &Js,
    u: &Value,
    f: impl FnOnce(&InventoryItem, &crate::zombie::scripting::item::Item) -> R,
) -> Result<R, Fail> {
    with_script_and_all(s, u, |i, script, _| f(i, script))
}

// ---- sharpness and head condition (the AttributeContainer component) ----

/// InventoryItem.hasSharpness
pub(in crate::zombie::lua) fn has_sharpness(u: &Value) -> Result<bool, Fail> {
    Ok(attributes(u)?.sharpness.is_some())
}

/// The Sharpness attribute as it is, over its maximum or not
pub(in crate::zombie::lua) fn sharpness_attribute(u: &Value) -> Result<Option<f32>, Fail> {
    Ok(attributes(u)?.sharpness)
}

/// InventoryItem.hasHeadCondition
pub(in crate::zombie::lua) fn has_head_condition(u: &Value) -> Result<bool, Fail> {
    Ok(attributes(u)?.head_condition.is_some())
}

/// InventoryItem.getMaxSharpness
pub(in crate::zombie::lua) fn max_sharpness(u: &Value) -> Result<f32, Fail> {
    read_item(u, |i| {
        let a = Attributes::of(i);
        Ok(match (a.sharpness, a.head_condition) {
            (None, _) => 1.0,
            (_, Some(head)) => clamp(head as f32 / a.head_condition_max(i) as f32, 0.0, 1.0),
            _ => clamp(i.condition as f32 / i.condition_max as f32, 0.0, 1.0),
        })
    })
}

/// InventoryItem.getSharpness: one above the maximum is lowered to it for good.
pub(in crate::zombie::lua) fn sharpness(u: &Value) -> Result<f32, Fail> {
    let Some(v) = attributes(u)?.sharpness else {
        return Ok(0.0);
    };
    let max = max_sharpness(u)?;
    if v > max {
        set_sharpness(u, max)?;
    }
    Ok(attributes(u)?.sharpness.unwrap_or(0.0))
}

/// InventoryItem.isDull
pub(super) fn is_dull(u: &Value) -> Result<bool, Fail> {
    Ok(has_sharpness(u)? && sharpness(u)? <= max_sharpness(u)? / 3.0f32)
}

/// InventoryItem.setSharpness
pub(in crate::zombie::lua) fn set_sharpness(u: &Value, mut value: f32) -> Result<(), Fail> {
    if has_sharpness(u)? {
        let max = max_sharpness(u)?;
        if value > max {
            value = max;
        }
        value = value.clamp(0.0, 1.0);
        write(u, |i| {
            super::super::item_tooltip::set_attribute(i, 0, value.to_be_bytes())
        })?;
    }
    Ok(())
}

/// InventoryItem.setSharpnessFrom
pub(in crate::zombie::lua) fn set_sharpness_from(u: &Value, other: &Value) -> Result<(), Fail> {
    if has_sharpness(u)? && has_sharpness(other)? {
        set_sharpness(u, sharpness(other)?)?;
    }
    Ok(())
}

/// InventoryItem.getHeadConditionMax
pub(in crate::zombie::lua) fn head_condition_max(u: &Value) -> Result<i32, Fail> {
    read_item(u, |i| Ok(Attributes::of(i).head_condition_max(i)))
}

/// InventoryItem.setHeadCondition
pub(in crate::zombie::lua) fn set_head_condition(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
    value: i32,
) -> Result<(), Fail> {
    if has_head_condition(u)? {
        let max = read_item(u, |i| Ok(Attributes::of(i).head_condition_max(i)))?;
        let value = value.max(0).min(max);
        write(u, |i| {
            super::super::item_tooltip::set_attribute(i, 1, value.to_be_bytes())
        })?;
        if value <= 0 {
            set_condition(s, t, u, 0, true)?;
        }
    }
    Ok(())
}

/// InventoryItem.getHeadCondition
pub(super) fn head_condition(u: &Value) -> Result<i32, Fail> {
    Ok(attributes(u)?.head_condition.unwrap_or(0))
}

/// InventoryItem.setHeadConditionFromCondition
pub(super) fn set_head_condition_from_condition(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
    other: &Value,
) -> Result<(), Fail> {
    if has_head_condition(u)? {
        let max = read_item(u, |i| Ok(Attributes::of(i).head_condition_max(i)))?;
        let (condition, condition_max) = conditions(other)?;
        if max == condition_max {
            set_head_condition(s, t, u, condition)?;
        } else {
            let perc = condition as f32 / condition_max as f32;
            set_head_condition(s, t, u, (max as f32 * perc) as i32)?;
        }
        set_sharpness_from(u, other)?;
    }
    Ok(())
}

/// InventoryItem.setConditionFromHeadCondition
pub(in crate::zombie::lua) fn set_condition_from_head_condition(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
    other: &Value,
) -> Result<(), Fail> {
    if has_head_condition(other)? {
        let max = conditions(u)?.1;
        let head_max = read_item(other, |i| Ok(Attributes::of(i).head_condition_max(i)))?;
        let head = head_condition(other)?;
        if max == head_max {
            set_condition(s, t, u, head, false)?;
        } else {
            let perc = head as f32 / head_max as f32;
            set_condition(s, t, u, (max as f32 * perc) as i32, false)?;
        }
        set_sharpness_from(u, other)?;
    }
    Ok(())
}

/// InventoryItem.getTimesHeadRepaired
pub(super) fn times_head_repaired(u: &Value) -> Result<i32, Fail> {
    read_item(u, |i| {
        Ok(Attributes::of(i)
            .times_head_repaired
            .unwrap_or(i.have_been_repaired))
    })
}

/// InventoryItem.setTimesHeadRepaired
pub(super) fn set_times_head_repaired(u: &Value, v: i32) -> Result<(), Fail> {
    write(u, |i| {
        if Attributes::of(i).times_head_repaired.is_some() {
            super::super::item_tooltip::set_attribute(i, 4, v.to_be_bytes());
        } else {
            i.have_been_repaired = v;
        }
    })
}

// ---- condition ----

/// (getCondition, getConditionMax)
pub(in crate::zombie::lua) fn conditions(u: &Value) -> Result<(i32, i32), Fail> {
    read_item(u, |i| Ok((i.condition, i.condition_max)))
}

/// InventoryItem.setCondition(int, boolean) with doBreakSound, doDamagedSound and onBreak; Clothing.setCondition(int)
/// (the one with sound) also takes a broken garment off.
pub(in crate::zombie::lua) fn set_condition(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
    condition: i32,
    do_sound: bool,
) -> Result<(), Fail> {
    let (old, max) = conditions(u)?;
    let condition = condition.max(0).min(max);
    let sound = |key: &'static str| {
        script(s, u, |_, script| {
            script_str(script, key)
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string)
        })
    };
    if do_sound && old > 0 && condition < old {
        let broken = if condition <= 0 {
            crate::zombie::lua::item_fields::break_sound(s, u)?.filter(|v| !v.trim().is_empty())
        } else {
            None
        };
        let file = match broken {
            Some(v) => Some(v),
            None => sound("damagedSound")?,
        };
        let player = crate::zombie::lua::item_fields::player(u)?;
        if let (Some(file), Some(p)) = (file, player) {
            crate::zombie::lua::timed_action::play_sound(s, &p, file)?;
        }
    }
    write(u, |i| {
        i.condition = condition;
        i.broken = Some(condition <= 0);
    })?;
    if condition <= 0 {
        on_break(s, t, u)?;
        let clothing = read_item(u, |i| Ok(matches!(i.kind, ItemKind::Clothing(..))))?;
        if do_sound && clothing {
            on_break(s, t, u)?;
            if let Some(c) = container_of(item_of(u)?)? {
                write_container(&c, |c| c.draw_clean = false)?;
            }
            if script(s, u, |_, i| script_bool(i, "removeOnBroken"))? && is_worn(u)? {
                return Err(super::super::item_place::not_ported(
                    "Clothing.Unwear(true) of a garment that broke",
                ));
            }
        }
    }
    Ok(())
}

/// InventoryItem.onBreak: the script's OnBreak function with the item and the character that holds it
pub(in crate::zombie::lua) fn on_break(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
) -> Result<(), Fail> {
    let Some(name) = script(s, u, |_, i| script_str(i, "onBreak").map(str::to_string))? else {
        return Ok(());
    };
    if let Some(f) = function_object(s, &name)? {
        let user = owner(u)?.map_or(Object::Nil, |p| {
            crate::zombie::lua::exposed_player::object(&p)
        });
        let asked = s.state.world_requests.borrow().len();
        call_void(t, &f, &[Object::Userdata(u.clone()), user])?;
        crate::zombie::lua::floor_items::refresh_added(s, asked)?;
    }
    Ok(())
}

/// InventoryItem.setConditionFrom
pub(in crate::zombie::lua) fn set_condition_from(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
    other: &Value,
) -> Result<(), Fail> {
    set_sharpness_from(u, other)?;
    let max = conditions(u)?.1;
    let (condition, condition_max) = conditions(other)?;
    if max == condition_max {
        set_condition(s, t, u, condition, false)?;
    } else {
        let perc = condition as f32 / condition_max as f32;
        set_condition(s, t, u, (max as f32 * perc) as i32, false)?;
        let repaired = read_item(other, |i| Ok(i.have_been_repaired))?;
        write(u, |i| i.have_been_repaired = repaired)?;
    }
    Ok(())
}

/// InventoryItem.reduceCondition
fn reduce_condition(s: &Js, t: &mut KahluaThread, u: &Value) -> Result<(), Fail> {
    let condition = conditions(u)?.0;
    set_condition(s, t, u, condition - 1, true)
}

/// InventoryItem.reduceHeadCondition
fn reduce_head_condition(s: &Js, t: &mut KahluaThread, u: &Value) -> Result<(), Fail> {
    let head = head_condition(u)?;
    set_head_condition(s, t, u, head - 1)
}

/// InventoryItem.reduceSharpness
fn reduce_sharpness(s: &Js, t: &mut KahluaThread, u: &Value) -> Result<(), Fail> {
    if has_sharpness(u)? {
        if sharpness(u)? <= 0.0 {
            if has_head_condition(u)? {
                reduce_head_condition(s, t, u)?;
            } else {
                reduce_condition(s, t, u)?;
            }
        } else {
            // getSharpnessIncrement
            let increment = 1.0f32 / conditions(u)?.1 as f32;
            set_sharpness(u, sharpness(u)? - increment)?;
        }
    }
    Ok(())
}

/// InventoryItem.getConditionLowerChance
pub(in crate::zombie::lua) fn condition_lower_chance(s: &Js, u: &Value) -> Result<i32, Fail> {
    script(s, u, |_, i| script_int(i, "conditionLowerChance"))
}

/// zombie.characters.IsoGameCharacter.getWeaponLevel(HandWeapon): by the categories of the weapon in the primary hand.
/// `level` starts at -1 and an axe replaces it, the others add to it, as in the original.
pub(in crate::zombie::lua) fn weapon_level(s: &Js, p: &Rc<IsoPlayerObject>) -> Result<i32, Fail> {
    let mut level = -1;
    if let Some(weapon) = hand(p, true)? {
        let weapon_ = read_item(&weapon, |i| Ok(matches!(i.kind, ItemKind::Weapon(_))))?;
        if weapon_ {
            let categories = script(s, &weapon, |_, i| {
                script_complex(i, "categories").map(str::to_string)
            })?
            .unwrap_or_default();
            let of = |name: &str| {
                categories.split(';').any(|c| {
                    c.trim()
                        .trim_start_matches("base:")
                        .eq_ignore_ascii_case(name)
                })
            };
            if of("axe") {
                level = perk_level(p, "Axe");
            }
            for (category, perk) in [
                ("spear", "Spear"),
                ("smallblade", "SmallBlade"),
                ("longblade", "LongBlade"),
                ("blunt", "Blunt"),
                ("smallblunt", "SmallBlunt"),
            ] {
                if of(category) {
                    level += perk_level(p, perk);
                }
            }
        }
    }
    Ok(match level.min(10) {
        -1 => 0,
        v => v,
    })
}

/// InventoryItem.getMaintenanceMod(boolean isEquipped, null)
pub(super) fn maintenance_mod(s: &Js, u: &Value, is_equipped: bool) -> Result<i32, Fail> {
    let user = crate::zombie::lua::item_state::equipped_by(u)?;
    if is_equipped && user.is_none() {
        return Ok(0);
    }
    let character = if is_equipped { user } else { owner(u)? };
    let Some(p) = character else {
        return Ok(0);
    };
    maintenance_mod_of(s, u, &p)
}

/// InventoryItem.getMaintenanceMod(IsoGameCharacter)
pub(super) fn maintenance_mod_of(s: &Js, u: &Value, p: &Rc<IsoPlayerObject>) -> Result<i32, Fail> {
    let mut level = perk_level(p, "Maintenance");
    if read_item(u, |i| Ok(matches!(i.kind, ItemKind::Weapon(_))))? {
        level += weapon_level(s, p)? / 2;
    }
    Ok(level)
}

/// InventoryItem.sharpnessCheck(int, float, boolean, boolean)
pub(in crate::zombie::lua) fn sharpness_check(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
    skill: i32,
    multiplier: f32,
    maintenance: bool,
    is_equipped: bool,
) -> Result<bool, Fail> {
    if !has_sharpness(u)? {
        return Ok(false);
    }
    let multiplier = crate::java::math_max_f32(multiplier, 0.0);
    let mut modifier = 0;
    if maintenance {
        modifier += maintenance_mod(s, u, is_equipped)?;
    }
    let chance = condition_lower_chance(s, u)? as f32 * multiplier + (skill + modifier) as f32;
    if next_bool(s, 2 * (chance as i32))? {
        reduce_sharpness(s, t, u)?;
        return Ok(true);
    }
    Ok(false)
}

/// InventoryItem.headConditionCheck(int, float, false, boolean)
fn head_condition_check(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
    skill: i32,
    multiplier: f32,
) -> Result<bool, Fail> {
    if !has_head_condition(u)? {
        return Ok(false);
    }
    let multiplier = crate::java::math_max_f32(multiplier, 0.0);
    // getHeadConditionLowerChance
    let lower = condition_lower_chance(s, u)? as f32
        * script(s, u, |_, i| {
            script_float(i, "headConditionLowerChanceMultiplier")
        })?;
    if next_bool(
        s,
        ((lower as i32) as f32 * multiplier + skill as f32) as i32,
    )? {
        reduce_head_condition(s, t, u)?;
        return Ok(true);
    }
    Ok(false)
}

/// InventoryItem.damageCheck(int, float, boolean, boolean)
pub(in crate::zombie::lua) fn damage_check(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
    mut skill: i32,
    multiplier: f32,
    maintenance: bool,
    is_equipped: bool,
) -> Result<bool, Fail> {
    let multiplier = crate::java::math_max_f32(multiplier, 0.0);
    if maintenance {
        skill += maintenance_mod(s, u, is_equipped)?;
    }
    let mut damage = sharpness_check(s, t, u, skill / 2, multiplier / 2.0f32, false, is_equipped)?;
    if head_condition_check(s, t, u, skill, multiplier)? {
        damage = true;
    }
    let chance = condition_lower_chance(s, u)? as f32 * multiplier + skill as f32;
    if next_bool(s, chance as i32)? {
        reduce_condition(s, t, u)?;
        return Ok(true);
    }
    Ok(damage)
}

/// The methods of an item that only the crafting asks.
pub fn item_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$s:ident, $u:ident| $v:expr) => {
            |$s, _, cf, n| {
                want_args(n, true, 0)?;
                let $u = &item_arg(cf, 0)?;
                $ret(cf, $v)
            }
        };
    }
    Some(match name {
        "hasSharpness" => get!(ret_bool, |_s, u| has_sharpness(u)?),
        // InventoryItem.damageCheck: (), (skill), (skill, multiplier), .. (.., maintenance), .. (.., isEquipped)
        "damageCheck" => |s, t, cf, n| {
            use super::super::exposed_methods::{bool_arg, float_arg, int_arg};
            let u = item_arg(cf, 0)?;
            let skill = if n > 1 { int_arg(cf, 1)? } else { 0 };
            let multiplier = if n > 2 { float_arg(cf, 2)? } else { 1.0 };
            let maintenance = n <= 3 || bool_arg(cf, 3)?;
            let is_equipped = n <= 4 || bool_arg(cf, 4)?;
            let v = damage_check(s, t, &u, skill, multiplier, maintenance, is_equipped)?;
            ret_bool(cf, v)
        },
        "getSharpness" => get!(ret_float, |_s, u| sharpness(u)?),
        "getMaxSharpness" => get!(ret_float, |_s, u| max_sharpness(u)?),
        "isDull" => get!(ret_bool, |_s, u| is_dull(u)?),
        "hasHeadCondition" => get!(ret_bool, |_s, u| has_head_condition(u)?),
        "getHeadCondition" => get!(ret_int, |_s, u| head_condition(u)?),
        "getTimesHeadRepaired" => get!(ret_int, |_s, u| times_head_repaired(u)?),
        _ => return None,
    })
}

// ---- copies ----

/// InventoryItem.getClothingItem != null: the script's `ClothingItem` (one the XML files lack: UNKNOWN)
pub(super) fn has_clothing_item(s: &Js, u: &Value) -> Result<bool, Fail> {
    script(s, u, |_, i| script_str(i, "clothingItem").is_some())
}

/// InventoryItem.copyClothing: the Lua function copyClothingItem(other, this)
pub(super) fn copy_clothing(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
    other: &Value,
) -> Result<(), Fail> {
    if has_clothing_item(s, u)? && has_clothing_item(s, other)? {
        if let Some(f) = function_object(s, "copyClothingItem")? {
            let args = [other, u].map(|u| Object::Userdata(u.clone()));
            call_void(t, &f, &args)?;
        }
    }
    Ok(())
}

/// InventoryItem.copyConditionStatesFrom
pub(in crate::zombie::lua) fn copy_condition_states_from(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
    other: &Value,
) -> Result<(), Fail> {
    if has_clothing_item(s, u)? && has_clothing_item(s, other)? {
        return copy_clothing(s, t, u, other);
    }
    // copyConditionModData
    let entries: Vec<(LuaValue, LuaValue)> = read_item(other, |i| {
        let entries = i.table.iter().flat_map(|t| &t.entries);
        let of = |k: &LuaValue| matches!(k, LuaValue::String(k) if k.starts_with("condition:"));
        Ok(entries.filter(|(k, _)| of(k)).cloned().collect())
    })?;
    for (k, v) in entries {
        write(u, |i| set_mod_data(i, k, v))?;
    }
    set_condition_from(s, t, u, other)?;
    let (repaired, favorite) = read_item(other, |i| Ok((i.have_been_repaired, i.favorite)))?;
    write(u, |i| i.have_been_repaired = repaired)?;
    if has_head_condition(u)? {
        set_times_head_repaired(u, times_head_repaired(other)?)?;
        set_head_condition_from_condition(s, t, u, other)?;
    }
    if has_sharpness(u)? {
        set_sharpness_from(u, other)?;
    }
    write(u, |i| i.favorite = favorite)?;
    // copyBloodLevelFrom: InventoryItem.setBloodLevel does nothing, HandWeapon and Clothing keep it
    copy_blood_level(u, other)?;
    let drainable = |u: &Value| read_item(u, |i| Ok(i.item_type == ItemType::Drainable));
    if drainable(u)? && drainable(other)? {
        let delta = script(s, other, |i, script| {
            i.uses as f32 * script_float(script, "useDelta")
        })?;
        set_used_delta(s, u, delta)?;
    }
    Ok(())
}

/// InventoryItem.copyBloodLevelFrom between HandWeapons (a garment's blood is its visual's, copyClothingItem)
fn copy_blood_level(u: &Value, other: &Value) -> Result<(), Fail> {
    let level = read_item(other, |i| {
        Ok(match &i.kind {
            ItemKind::Weapon(w) => w.blood_level,
            _ => 0.0,
        })
    })?;
    write(u, |i| {
        if let ItemKind::Weapon(w) = &mut i.kind {
            w.blood_level = clamp(level, 0.0, 1.0);
        }
    })
}

/// `getModData().rawset(key, value)`
pub(in crate::zombie::lua) fn set_mod_data(i: &mut InventoryItem, key: LuaValue, value: LuaValue) {
    let table = i.table.get_or_insert_with(|| KahluaTable {
        entries: Vec::new(),
    });
    match table.entries.iter_mut().find(|(k, _)| *k == key) {
        Some((_, v)) => *v = value,
        None => table.entries.push((key, value)),
    }
}

/// HandWeapon.inheritAmmunition. `spentRoundChambered` is not kept by a save: NOT PORTED.
pub(super) fn inherit_ammunition(s: &Js, u: &Value, other: &Value) -> Result<(), Fail> {
    let gun = |u: &Value| {
        script(s, u, |i, script| match &i.kind {
            ItemKind::Weapon(w) => Some((
                (**w).clone(),
                script_bool(script, "haveChamber"),
                script_str(script, "magazineType").is_some_and(|m| !m.is_empty()),
                i.current_ammo_count,
            )),
            _ => None,
        })
    };
    let (Some(from), Some(to)) = (gun(other)?, gun(u)?) else {
        return Ok(());
    };
    write(u, |i| {
        i.current_ammo_count = from.3;
        if let ItemKind::Weapon(w) = &mut i.kind {
            w.is_jammed = from.0.is_jammed;
            if from.1 && to.1 {
                w.round_chambered = from.0.round_chambered;
            }
            if from.2 && to.2 {
                w.contains_clip = from.0.contains_clip;
            }
            w.fire_mode = from.0.fire_mode.clone();
        }
    })
}

/// Runs `f` on both Food parts; nothing when one of the two is not a Food.
fn foods(u: &Value, other: &Value, f: impl FnOnce(&mut FoodSave, &FoodSave)) -> Result<(), Fail> {
    let from = read_item(other, |i| {
        Ok(match &i.kind {
            ItemKind::Food(f) => Some((**f).clone()),
            _ => None,
        })
    })?;
    write(u, |i| {
        if let (ItemKind::Food(to), Some(from)) = (&mut i.kind, &from) {
            f(to, from);
        }
    })
}

/// Food.setFreezingTime
fn set_freezing_time(f: &mut FoodSave, time: f32) {
    f.freezing_time = if time >= 100.0 {
        f.frozen = true;
        100.0
    } else if time <= 0.0 {
        f.frozen = false;
        0.0
    } else {
        time
    };
}

/// Food.canBeFrozen
pub(super) fn can_be_frozen(s: &Js, u: &Value) -> Result<bool, Fail> {
    script(s, u, |_, i| !script_bool(i, "cantBeFrozen"))
}

/// Food.copyFrozenFrom
pub(super) fn copy_frozen_from(s: &Js, u: &Value, other: &Value) -> Result<(), Fail> {
    if can_be_frozen(s, u)? {
        foods(u, other, |f, from| {
            set_freezing_time(f, from.freezing_time);
            f.frozen = from.frozen;
        })?;
    }
    Ok(())
}

/// Food.copyAgeFrom
pub(super) fn copy_age_from(u: &Value, other: &Value) -> Result<(), Fail> {
    foods(u, other, |f, from| {
        if f.off_age_max == 1_000_000_000 {
            return;
        }
        let (off_age, off_age_max) = (f.off_age as f32, f.off_age_max as f32);
        let (from_off, from_max) = (from.off_age as f32, from.off_age_max as f32);
        if from.age >= from_max {
            let new_age = off_age_max * (from.age / from_max);
            if new_age >= off_age_max {
                f.age = new_age;
            }
        } else if from.age >= from_off {
            let new_age = off_age * (from.age / from_off);
            if new_age >= off_age {
                f.age = new_age;
            }
        } else if from.age > 0.0 {
            let new_age = off_age * (from.age / from_off);
            if new_age < off_age {
                f.age = new_age;
            }
        }
    })
}

/// Food.copyCookedBurntFrom
pub(super) fn copy_cooked_burnt_from(s: &Js, u: &Value, other: &Value) -> Result<(), Fail> {
    let minutes = |u: &Value| {
        script(s, u, |_, i| {
            (
                script_int(i, "minutesToCook") as f32,
                script_int(i, "minutesToBurn") as f32,
            )
        })
    };
    let (to_cook, to_burn) = minutes(u)?;
    let (other_cook, other_burn) = minutes(other)?;
    foods(u, other, |f, from| {
        if from.burnt {
            f.burnt = true;
            let time = to_cook * (from.cooking_time / other_burn);
            if time >= to_burn {
                f.cooking_time = time;
            }
            if from.cooked_in_microwave {
                f.cooked_in_microwave = true;
            }
        } else if from.cooked {
            f.cooked = true;
            let time = to_cook * (from.cooking_time / other_cook);
            if time >= to_cook {
                f.cooking_time = time;
            }
            if from.cooked_in_microwave {
                f.cooked_in_microwave = true;
            }
        } else if from.cooking_time > 0.0 {
            let time = to_cook * (from.cooking_time / other_cook);
            if time < to_cook {
                f.cooking_time = time;
            }
        }
    })
}

/// Food.copyFoodFromSplit. NOT PORTED: the tainted flag (`copyPoisonFrom`), which no save keeps.
pub(super) fn copy_food_from_split(
    s: &Js,
    u: &Value,
    other: &Value,
    split: i32,
) -> Result<(), Fail> {
    // copyNutritionFromRatio
    let ratio = 1.0f32 / split as f32;
    let (unhappy, boredom) = script(s, other, |i, script| {
        Ok::<_, Fail>((
            crate::zombie::lua::item_state::unhappy_change(i, script)?,
            crate::zombie::lua::item_state::boredom_change(i, script)?,
        ))
    })??;
    foods(u, other, |f, from| {
        f.base_hunger = from.base_hunger * ratio;
        f.hung_change = from.hung_change * ratio;
        f.carbohydrates = from.carbohydrates * ratio;
        f.lipids = from.lipids * ratio;
        f.proteins = from.proteins * ratio;
        f.calories = from.calories * ratio;
        f.unhappy_change = unhappy * ratio;
        f.thirst_change = crate::zombie::lua::item_state::thirst_change(from) * ratio;
        f.boredom_change = boredom * ratio;
    })?;
    copy_frozen_from(s, u, other)?;
    copy_cooked_burnt_from(s, u, other)?;
    foods(u, other, |f, from| {
        // copyTemperatureFrom, copyPoisonFrom
        f.heat = from.heat;
        if from.poison_detection_level > -1 {
            f.poison_detection_level = from.poison_detection_level;
        }
        if from.poison_power > 0 {
            f.poison_power = from.poison_power;
        }
    })?;
    copy_age_from(u, other)?;
    // copyExtraItems
    let (ids, types) = read_item(other, |i| {
        Ok((i.extra_items.clone(), i.extra_item_types.clone()))
    })?;
    write(u, |i| {
        i.extra_items.extend(ids);
        i.extra_item_types.extend(types);
    })?;
    foods(u, other, |f, from| {
        if from.spices.as_ref().is_some_and(|s| !s.is_empty()) {
            f.spices.clone_from(&from.spices);
        }
    })
}

/// Food.isWholeFoodItem: nothing of it was eaten or changed (against its script and one just made)
pub(super) fn is_whole_food_item(s: &Js, t: &mut KahluaThread, u: &Value) -> Result<bool, Fail> {
    use crate::zombie::lua::item_state::{boredom_change, thirst_change, unhappy_change};
    let same = script(s, u, |i, script| {
        let ItemKind::Food(f) = &i.kind else {
            return Ok(false);
        };
        let of = |key| script_float(script, key);
        Ok::<_, Fail>(
            f.hung_change * 100.0f32 == of("hungerChange")
                && unhappy_change(i, script)? == of("unhappyChange")
                && boredom_change(i, script)? == of("boredomChange")
                && thirst_change(f) * 100.0f32 == of("thirstChange"),
        )
    })??;
    if !same {
        return Ok(false);
    }
    let (full_type, food) = read_item(u, |i| match &i.kind {
        ItemKind::Food(f) => Ok((i.full_type.clone(), f.clone())),
        _ => Err(crate::zombie::lua::exposed_methods::npe()),
    })?;
    let Some(test) = create_item(s, t, &full_type)? else {
        return Ok(false);
    };
    let ItemKind::Food(test) = &test.kind else {
        return Ok(false);
    };
    Ok(food.calories == test.calories
        && food.proteins == test.proteins
        && food.lipids == test.lipids
        && food.carbohydrates == test.carbohydrates
        && food.pain_reduction == test.pain_reduction
        && food.flu_reduction == test.flu_reduction
        && food.get_food_sickness_change() == test.get_food_sickness_change()
        && food.fatigue_change == test.fatigue_change)
}

// ---- worn, equipped ----

/// Clothing.isWorn: a Clothing the character that holds it wears. InventoryItem.isWorn is false for another class.
pub(super) fn is_worn(u: &Value) -> Result<bool, Fail> {
    if !read_item(u, |i| Ok(matches!(i.kind, ItemKind::Clothing(..))))? {
        return Ok(false);
    }
    match owner(u)? {
        Some(p) => {
            let chr: Value = p;
            crate::zombie::lua::container_items::is_worn(&chr, u)
        }
        None => Ok(false),
    }
}

// ---- ItemUser ----

/// zombie.inventory.ItemUser.CreateItem: `Count` items of the type
fn user_create_item(s: &Js, t: &mut KahluaThread, full_type: &str) -> Result<Vec<Value>, Fail> {
    let count = {
        let c = client(s)?;
        let shared = shared(&c)?;
        match shared.scripts.item(full_type) {
            Some(i) => script_int(i, "count"),
            None => 0,
        }
    };
    let mut made = Vec::new();
    for _ in 0..count {
        match create_item(s, t, full_type)? {
            Some(i) => made.push(loose_item(i)?),
            None => break,
        }
    }
    Ok(made)
}

/// The square an item lies on: its world item's, when that is still in the world.
pub(super) fn lies_on(u: &Value) -> Result<Option<Rc<MapObjectObject>>, Fail> {
    Ok(world_item(u)?.filter(|w| w.index.get() != usize::MAX))
}

/// zombie.inventory.ItemUser.AddItem: beside the one it comes from
fn user_add_item(s: &Js, t: &mut KahluaThread, existing: &Value, new: &Value) -> Result<(), Fail> {
    if let Some(w) = lies_on(existing)? {
        return crate::zombie::lua::floor_items::add_beside(s, t, &w, new);
    }
    if let Some(c) = container_of(item_of(existing)?)? {
        add_item(s, t, &c, new)?;
    }
    Ok(())
}

/// zombie.inventory.ItemUser.RemoveItem: off the floor, or off the body and out of its container
pub(in crate::zombie::lua) fn user_remove_item(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
) -> Result<(), Fail> {
    let container = container_of(item_of(u)?)?;
    if let Some(w) = lies_on(u)? {
        crate::zombie::lua::floor_items::transmit_remove(s, t, &w)?;
        if let Some(c) = container {
            do_remove_item(&c, u)?;
        }
        return Ok(());
    }
    let Some(c) = container else {
        return Ok(());
    };
    if let Some(p) = owner(u)? {
        let chr: Value = p.clone();
        if crate::zombie::lua::container_items::is_worn(&chr, u)? {
            // Clothing.Unwear, else setClothingItem_Back(null)
            let clothing = is_worn(u)?;
            crate::zombie::lua::item_wear::remove_worn(s, &p, u)?;
            if clothing {
                let me = crate::zombie::lua::exposed_player::object(&p);
                let env = s.env()?;
                s.events
                    .trigger_event("OnClothingUpdated", &env, t, &[me])?;
            }
        }
        remove_from_hands(s, t, &p, u)?;
    }
    if container_of(item_of(u)?)?.is_some() {
        do_remove_item(&c, u)?;
    }
    Ok(())
}

/// zombie.inventory.ItemUser.UseItem(item, bCrafting, bInContainer, consumes, keep, destroy): the uses it took
#[allow(clippy::too_many_arguments)]
pub(super) fn user_use_item(
    s: &Js,
    t: &mut KahluaThread,
    u: &Value,
    crafting: bool,
    in_container: bool,
    consumes: i32,
    keep: bool,
    destroy: bool,
) -> Result<i32, Fail> {
    let (disappears, keep_on_deplete, replace_on_use, replace_on_deplete) =
        script(s, u, |_, script| {
            let full = |field| {
                script_str(script, field)
                    .filter(|t| !t.is_empty())
                    .map(|t| match t.contains('.') {
                        true => t.to_string(),
                        false => format!("{}.{t}", script.module),
                    })
            };
            (
                script_bool(script, "disappearOnUse"),
                !script_bool(script, "disappearOnUse"),
                full("replaceOnUse"),
                full("replaceOnDeplete"),
            )
        })?;
    if !disappears && !crafting && !destroy {
        return Ok(0);
    }
    let uses = |u: &Value| read_item(u, |i| Ok(current_uses(i)));
    let consumed = uses(u)?.min(consumes);
    if !keep {
        set_current_uses(s, u, uses(u)? - consumed)?;
    }
    let replace = |t: &mut KahluaThread, full_type: String| {
        for new in user_create_item(s, t, &full_type)? {
            user_add_item(s, t, u, &new)?;
            copy_condition_states_from(s, t, &new, u)?;
        }
        Ok::<_, Fail>(())
    };
    if let Some(full_type) = replace_on_use {
        if !in_container && !crafting && !destroy {
            replace(t, full_type)?;
        }
    }
    if let Some(full_type) = replace_on_deplete {
        if read_item(u, |i| Ok(i.item_type == ItemType::Drainable))? && uses(u)? <= 0 {
            replace(t, full_type)?;
        }
    }
    if destroy || (uses(u)? <= 0 && !keep_on_deplete) {
        user_remove_item(s, t, u)?;
    }
    Ok(consumed)
}

/// InventoryItem.hasTag
pub(in crate::zombie::lua) fn item_has_tag(s: &Js, u: &Value, tag: &str) -> Result<bool, Fail> {
    script(s, u, |_, i| has_tag(i, tag))
}
