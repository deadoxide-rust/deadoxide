//! The uses of an item (`uses`; a Food counts its hunger, a DrainableComboItem weighs by them) over the session's items.
use std::rc::Rc;

use super::container_items::with_script_and_all;
use super::exposed_inventory_item::{item_arg, write_item};
use super::exposed_methods::{bool_arg, int_arg, ret_float, ret_int, want_args};
use super::exposed_player::weight_of_script;
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::{
    character_of, container_of, do_remove_item, hand, item_of, not_ported, read_item, remove,
    remove_from_hands, set_hand,
};
use super::new_game_player::add_item_type;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{
    script_actual_weight, script_bool, script_float, script_str,
};

/// InventoryItem.getCurrentUses: `uses`; that of a Food with a base hunger `(int) abs(hungChange * 100)`.
pub(super) fn current_uses(i: &InventoryItem) -> i32 {
    match &i.kind {
        ItemKind::Food(f) if f.base_hunger != 0.0 => (f.hung_change * 100.0f32).abs() as i32,
        _ => i.uses,
    }
}

/// InventoryItem.setCurrentUses. Food: with a base hunger, consumeHunger of the uses gone; DrainableComboItem: updateWeight.
pub(super) fn set_current_uses(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    uses: i32,
) -> Result<(), Fail> {
    let at = item_of(item)?.place();
    write_item(&at, |i| {
        let current = current_uses(i);
        match &mut i.kind {
            ItemKind::Food(f) if f.base_hunger != 0.0 => {
                f.consume_hunger((current - uses.max(0)) as f32 / 100.0f32);
            }
            ItemKind::Food(_) => i.uses = uses.max(0),
            _ => i.uses = uses,
        }
    })?;
    update_weight(s, item)
}

/// `uses = newUses` (setCurrentUsesFloat), then a drainable's updateWeight.
pub(super) fn set_uses_field(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    uses: i32,
) -> Result<(), Fail> {
    write_item(&item_of(item)?.place(), |i| i.uses = uses)?;
    update_weight(s, item)
}

/// zombie.inventory.types.DrainableComboItem.updateWeight
pub(super) fn update_weight(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<(), Fail> {
    if read_item(item, |i| Ok(i.item_type == ItemType::Drainable))? {
        let at = item_of(item)?.place();
        if let Some(w) = drainable_weight(s, item)? {
            write_item(&at, |i| i.custom_weight = Some(w.max(0.0)))?;
        }
    }
    Ok(())
}

/// InventoryItem.getUseDelta: the script's
pub(super) fn use_delta(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<f32, Fail> {
    with_script_and_all(s, item, |_, script, _| script_float(script, "useDelta"))
}

/// zombie.inventory.types.DrainableComboItem.updateWeight: the custom weight it sets, None where it sets none.
fn drainable_weight(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<Option<f32>, Fail> {
    with_script_and_all(s, item, |i, script, scripts| {
        let full = script_actual_weight(script);
        let used = i.uses as f32 * script_float(script, "useDelta");
        let mut weight = None;
        if let Some(replace) = script_str(script, "replaceOnDeplete") {
            if used >= 1.0f32 {
                return Some(full);
            }
            if let Some(empty) = weight_of_script(scripts, &script.module, replace) {
                weight = Some((full - empty) * used + empty);
            }
        }
        let empty = script_float(script, "weightEmpty");
        if empty != 0.0 {
            weight = Some((full - empty) * used + empty);
        }
        weight
    })
}

pub(super) fn method(name: &str) -> Option<Imp> {
    Some(match name {
        "getCurrentUses" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| Ok(current_uses(i)))?;
            ret_int(cf, v)
        },
        // InventoryItem.getUses: `uses`, of a Food too
        "getUses" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| Ok(i.uses))?;
            ret_int(cf, v)
        },
        "setCurrentUses" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            set_current_uses(s, &item_arg(cf, 0)?, int_arg(cf, 1)?)?;
            Ok(0)
        },
        // InventoryItem.getMaxUses: 1; DrainableComboItem and WeaponPart `(int) floor(1 / useDelta)`, Food
        // `(int) abs(baseHunger * 100)` (a Food without a base hunger: as InventoryItem)
        "getMaxUses" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = max_uses(s, &item_arg(cf, 0)?)?;
            ret_int(cf, v)
        },
        // InventoryItem.getCurrentUsesFloat: `uses / getMaxUses()`; Food `abs(hungChange)`, a drainable or weapon part
        // `uses * useDelta`
        "getCurrentUsesFloat" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = current_uses_float(s, &item_arg(cf, 0)?)?;
            ret_float(cf, v)
        },
        // UseAndSync: `Use(false, false, GameServer.server)`; UseItem: `Use(false)`
        "UseAndSync" | "UseItem" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            use_item(s, t, &item_arg(cf, 0)?)?;
            Ok(0)
        },
        // Use(bCrafting, bInContainer, bNeedSync): NOT PORTED but with the three false
        "Use" => |s, t, cf, n| {
            if !matches!(n, 1 | 2 | 4) {
                want_args(n, true, 0)?;
            }
            for i in 1..n {
                if bool_arg(cf, i)? {
                    return Err(not_ported("InventoryItem.Use of a crafting"));
                }
            }
            use_item(s, t, &item_arg(cf, 0)?)?;
            Ok(0)
        },
        _ => return None,
    })
}

pub(super) fn current_uses_float(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<f32, Fail> {
    with_script_and_all(s, u, |i, script, _| match (&i.kind, i.item_type) {
        (ItemKind::Food(f), _) if f.base_hunger != 0.0 => f.hung_change.abs(),
        (_, ItemType::Drainable | ItemType::WeaponPart) => {
            i.uses as f32 * script_float(script, "useDelta")
        }
        _ => i.uses as f32,
    })
}

/// DrainableComboItem and WeaponPart setUsedDelta: setCurrentUsesFloat
pub(super) fn set_used_delta(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    v: f32,
) -> Result<(), Fail> {
    let delta = with_script_and_all(s, u, |_, script, _| script_float(script, "useDelta"))?;
    set_uses_field(s, u, crate::java::math_round_f32(v.clamp(0.0, 1.0) / delta))
}

pub(super) fn max_uses(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<i32, Fail> {
    with_script_and_all(s, u, |i, script, _| match (&i.kind, i.item_type) {
        (ItemKind::Food(f), _) if f.base_hunger != 0.0 => (f.base_hunger * 100.0f32).abs() as i32,
        (_, ItemType::Drainable | ItemType::WeaponPart) => {
            f64::from(1.0f32 / script_float(script, "useDelta")).floor() as i32
        }
        _ => 1,
    })
}

/// zombie.inventory.InventoryItem.getClothingItem != null: the script's `ClothingItem` (one the XML files lack: UNKNOWN)
fn has_clothing_item(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<bool, Fail> {
    with_script_and_all(s, u, |_, script, _| {
        script_str(script, "clothingItem").is_some()
    })
}

/// InventoryItem.setConditionNoSound: kept in `0..=conditionMax`; none left is broken
fn set_condition(item: &Rc<dyn Userdata>, condition: i32) -> Result<(), Fail> {
    write_item(&item_of(item)?.place(), |i| {
        i.condition = condition.max(0).min(i.condition_max);
        i.broken = Some(i.condition <= 0);
    })
}

/// zombie.inventory.InventoryItem.copyConditionStatesFrom. NOT PORTED: an item with a head condition or a sharpness;
/// the mod data `condition:` entries.
fn copy_condition_states_from(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    item: &Rc<dyn Userdata>,
    other: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    if has_clothing_item(s, item)? && has_clothing_item(s, other)? {
        // copyClothing
        if let Some(f) = super::container_items::function_object(s, "copyClothingItem")? {
            let args = [other, item].map(|u| Object::Userdata(u.clone()));
            super::exposed_ui::call_void(thread, &f, &args)?;
        }
        return Ok(());
    }
    let attributes = read_item(item, |i| Ok(super::item_tooltip::Attributes::of(i)))?;
    if attributes.sharpness.is_some() || attributes.head_condition.is_some() {
        return Err(not_ported(
            "InventoryItem.copyConditionStatesFrom: head condition or sharpness",
        ));
    }
    let of = read_item(other, |i| {
        if (i.table.iter()).any(|t| {
            t.entries
                .iter()
                .any(|(k, _)| matches!(k, LuaValue::String(k) if k.starts_with("condition:")))
        }) {
            return Err(not_ported("InventoryItem.copyConditionModData"));
        }
        Ok((
            i.condition,
            i.condition_max,
            i.have_been_repaired,
            i.favorite,
            i.item_type,
        ))
    })?;
    let (condition, condition_max, repaired, favorite, item_type) = of;
    let max = read_item(item, |i| Ok(i.condition_max))?;
    // setConditionFrom
    set_condition(
        item,
        if max == condition_max {
            condition
        } else {
            (max as f32 * (condition as f32 / condition_max as f32)) as i32
        },
    )?;
    write_item(&item_of(item)?.place(), |i| {
        i.have_been_repaired = repaired;
        i.favorite = favorite;
    })?;
    // copyBloodLevelFrom: InventoryItem.setBloodLevel does nothing
    let drainable = |t| t == ItemType::Drainable;
    if drainable(item_type) && read_item(item, |i| Ok(drainable(i.item_type)))? {
        set_used_delta(s, item, current_uses_float(s, other)?)?;
    }
    Ok(())
}

/// zombie.inventory.InventoryItem.Use(false, false, false), and DrainableComboItem's (ItemUser.UseItem on the floor).
pub(super) fn use_item(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    item: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let container = container_of(item_of(item)?)?;
    let (disappears, replace_on_use, replace_on_deplete) =
        with_script_and_all(s, item, |_, script, _| {
            let full = |field| {
                script_str(script, field).map(|t| {
                    if t.contains('.') {
                        t.to_string()
                    } else {
                        format!("{}.{t}", script.module)
                    }
                })
            };
            (
                script_bool(script, "disappearOnUse"),
                full("replaceOnUse"),
                full("replaceOnDeplete"),
            )
        })?;
    let id = read_item(item, |i| Ok(i.id))?;
    let set = |deplete: bool, script: Option<String>| {
        let all = s.state.item_replacements.borrow();
        all.get(&(id, deplete)).cloned().unwrap_or(script)
    };
    let replace_on_use = set(false, replace_on_use);
    let replace_on_deplete = set(true, replace_on_deplete);
    if read_item(item, |i| Ok(i.item_type == ItemType::Drainable))? {
        if let Some(w) = super::container_items::world_item(item)? {
            // ItemUser.UseItem(item, false, false, 1, false, false)
            if !disappears {
                return Ok(());
            }
            let uses = read_item(item, |i| Ok(i.uses))?;
            set_current_uses(s, item, uses - uses.min(1))?;
            let empty = uses - uses.min(1) <= 0;
            for full_type in [replace_on_use, replace_on_deplete.filter(|_| empty)] {
                let Some(full_type) = full_type else {
                    continue;
                };
                if let Some(new) = super::new_game_player::create_item(s, thread, &full_type)? {
                    let new = super::item_place::loose_item(new)?;
                    super::floor_items::add_beside(s, thread, &w, &new)?;
                    copy_condition_states_from(s, thread, &new, item)?;
                }
            }
            if empty {
                super::floor_items::transmit_remove(s, thread, &w)?;
            }
            return Ok(());
        }
        write_item(&item_of(item)?.place(), |i| i.uses -= 1)?;
        if read_item(item, |i| Ok(i.uses))? <= 0 {
            if let Some(full_type) = replace_on_deplete {
                if let Some(c) = &container {
                    if let Object::Userdata(new) = add_item_type(s, thread, c, &full_type)? {
                        if let Some(p) = character_of(c)? {
                            for primary in [true, false] {
                                if hand(&p, primary)?.is_some_and(|h| Rc::ptr_eq(&h, item)) {
                                    set_hand(s, thread, &p, primary, Some(&new))?;
                                }
                            }
                        }
                        copy_condition_states_from(s, thread, &new, item)?;
                        remove(s, thread, c, item)?;
                    }
                }
            } else if !disappears {
                // isKeepOnDeplete
                return Ok(());
            } else if let Some(c) = &container {
                if let Some(p) = character_of(c)? {
                    remove_from_hands(s, thread, &p, item)?;
                }
                do_remove_item(c, item)?;
            }
        }
        return update_weight(s, item);
    }
    if !disappears {
        return Ok(());
    }
    let uses = read_item(item, |i| Ok(current_uses(i)))?;
    set_current_uses(s, item, uses - 1)?;
    let Some(c) = &container else {
        return Ok(());
    };
    if let Some(full_type) = replace_on_use {
        if let Object::Userdata(new) = add_item_type(s, thread, c, &full_type)? {
            let (red, green, blue, model, favorite) = read_item(item, |i| {
                Ok((
                    i.color_red,
                    i.color_green,
                    i.color_blue,
                    i.model_index,
                    i.favorite,
                ))
            })?;
            let at = item_of(&new)?.place();
            write_item(&at, |i| {
                (i.color_red, i.color_green, i.color_blue) = (red, green, blue);
                i.col = [red, green, blue, 1.0];
                i.custom_color = true;
                i.model_index = model;
            })?;
            copy_condition_states_from(s, thread, &new, item)?;
            write_item(&at, |i| i.favorite = favorite)?;
        }
    }
    if read_item(item, |i| Ok(current_uses(i)))? <= 0 {
        if let Some(p) = character_of(c)? {
            if !read_item(item, |i| Ok(i.item_type == ItemType::Weapon))? {
                remove_from_hands(s, thread, &p, item)?;
            }
        }
        do_remove_item(c, item)?;
    }
    Ok(())
}
