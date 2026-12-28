//! What an InventoryItem of the session answers and takes of its own state: the script's fields, the saved ones, and the
//! job a timed action shows on it.
use std::rc::Rc;

use super::container_items::with_script_and_all;
use super::crafting::item_ops::set_mod_data;
use super::exposed_inventory_item::{item_arg, write_item};
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg,
    want_args,
};
use super::exposed_player::{equipped_ids, IsoPlayerObject};
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::{character_of, container_of, item_of, not_ported, read_item};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{
    has_tag, script_bool, script_complex, script_float, script_int, script_str,
};
use crate::zombie::inventory::types::food::FoodSave;
use crate::zombie::inventory::types::hand_weapon::HandWeaponSave;
use crate::zombie::scripting::item::Item as ScriptItem;

/// `$f` of the receiver, its item script beside it.
macro_rules! script {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| $f(i, script))?;
            $ret(cf, v)
        }
    };
}

/// `$f` of the receiver.
macro_rules! get {
    ($ret:ident, $f:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| Ok($f(i)))?;
            $ret(cf, v)
        }
    };
}

/// A script's text field, nil when it has none.
macro_rules! text {
    ($field:literal) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, script, _| {
                script_str(script, $field).map(str::to_string)
            })?;
            ret_str(cf, v.as_deref())
        }
    };
}

/// `$f` of the receiver's Food part.
macro_rules! food {
    ($ret:ident, $f:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| match &i.kind {
                ItemKind::Food(f) => Ok($f(&**f)),
                _ => Err(npe()),
            })?;
            $ret(cf, v)
        }
    };
}

/// Sets a field of the receiver's Food part to argument 1.
macro_rules! set_food {
    ($arg:ident, $field:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = $arg(cf, 1)?;
            set(cf, |i| match &mut i.kind {
                ItemKind::Food(f) => {
                    f.$field = v;
                    Ok(())
                }
                _ => Err(npe()),
            })
        }
    };
}

/// Sets a field of the receiver to argument 1.
macro_rules! set_own {
    ($arg:ident, $field:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = $arg(cf, 1)?;
            set(cf, |i| {
                i.$field = v;
                Ok(())
            })
        }
    };
}

/// `$f` of the receiver's HandWeapon part and script.
macro_rules! weapon {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| match &i.kind {
                ItemKind::Weapon(w) => Ok($f(&**w, script)),
                _ => Err(npe()),
            })??;
            $ret(cf, v)
        }
    };
}

pub(super) fn set(
    cf: &FrameRef,
    f: impl FnOnce(&mut InventoryItem) -> Result<(), Fail>,
) -> super::exposer::Ret {
    let at = item_of(&item_arg(cf, 0)?)?.place();
    write_item(&at, f)??;
    Ok(0)
}

pub(super) fn set_weapon(
    cf: &FrameRef,
    f: impl FnOnce(&mut HandWeaponSave),
) -> super::exposer::Ret {
    set(cf, |i| match &mut i.kind {
        ItemKind::Weapon(w) => {
            f(w);
            Ok(())
        }
        _ => Err(npe()),
    })
}

fn split(v: &str, by: char) -> Vec<String> {
    crate::java::split_char(crate::java::trim(v), by)
        .into_iter()
        .map(str::to_string)
        .collect()
}

fn list_or_nil(v: Option<Vec<String>>) -> Object {
    v.map_or(Object::Nil, |v| {
        super::container_search::list_result(v.iter().map(|s| Object::str(s)).collect())
    })
}

/// Item.getSoundByID and InventoryItem.playSoundOnPlayer, of a carried item. A HandWeapon's is its light part's.
pub(super) fn activation_sound(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    n: i32,
    id: &str,
) -> super::exposer::Ret {
    want_args(n, true, 0)?;
    play_activation_sound(s, &item_arg(cf, 0)?, id)?;
    Ok(0)
}

/// zombie.inventory.InventoryItem.playActivateSound / playDeactivateSound
pub(super) fn play_activation_sound(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    id: &str,
) -> Result<(), Fail> {
    let sound = with_script_and_all(s, u, |i, script, _| {
        if matches!(i.kind, ItemKind::Weapon(_)) {
            return None;
        }
        // SoundMap is one pair per line, the last of an id wins
        let pairs = script
            .unported
            .iter()
            .rev()
            .filter(|(k, _)| k == "soundmap");
        pairs
            .filter_map(|(_, v)| v.trim().split_once(char::is_whitespace))
            .find(|(k, _)| *k == id)
            .map(|(_, v)| v.trim().to_string())
    })?;
    let holder = container_of(item_of(u)?)?;
    if let (Some(sound), Some(c)) = (sound, holder) {
        if let Some(p) = character_of(&c)? {
            super::timed_action::play_sound(s, &p, sound)?;
        }
    }
    Ok(())
}

/// Food.age against `offAge` and `offAgeMax`. A fertilized egg never rots: its data is NOT PORTED (none is loaded).
fn stale(f: &FoodSave) -> bool {
    f.age >= f.off_age as f32 && f.age < f.off_age_max as f32
}
pub(super) fn rotten(f: &FoodSave) -> bool {
    f.egg.is_none() && f.age >= f.off_age_max as f32
}

/// What Food.getBoredomChange and getUnhappyChange both add.
fn spoiled(i: &InventoryItem, script: &ScriptItem, f: &FoodSave, base: f32) -> f32 {
    let mut result = base;
    let good_frozen = i.full_type.split_once('.').map(|p| p.1) == Some("Icecream")
        || has_tag(script, "GoodFrozen");
    if f.frozen && !good_frozen {
        result += 30.0f32;
    }
    if f.burnt {
        result += 20.0f32;
    }
    if stale(f) {
        result += 10.0f32;
    }
    if rotten(f) {
        result += 20.0f32;
    }
    result
}

/// zombie.inventory.types.Food.getBoredomChange; InventoryItem's field and a Literature's `alreadyRead`: NOT PORTED
pub(super) fn boredom_change(i: &InventoryItem, script: &ScriptItem) -> Result<f32, Fail> {
    match &i.kind {
        ItemKind::Food(f) => Ok(spoiled(i, script, f, f.boredom_change)),
        _ => Err(not_ported("getBoredomChange of an item that is not a Food")),
    }
}

/// zombie.inventory.types.Food.getUnhappyChange
pub(super) fn unhappy_change(i: &InventoryItem, script: &ScriptItem) -> Result<f32, Fail> {
    let ItemKind::Food(f) = &i.kind else {
        return Err(not_ported("getUnhappyChange of an item that is not a Food"));
    };
    let mut result = spoiled(i, script, f, f.unhappy_change);
    let cooked = f.is_cookable && f.cooked;
    if script_bool(script, "badCold") && cooked && f.heat < 1.3f32 {
        result += 2.0f32;
    }
    if script_bool(script, "goodHot") && cooked && f.heat > 1.3f32 {
        result -= 2.0f32;
    }
    Ok(result)
}

/// zombie.inventory.types.Food.getStressChange
pub(super) fn stress_change(i: &InventoryItem) -> Result<f32, Fail> {
    let ItemKind::Food(f) = &i.kind else {
        return Err(not_ported("getStressChange of an item that is not a Food"));
    };
    let v = f.stress_change;
    Ok(if f.burnt {
        v / 4.0f32
    } else if stale(f) {
        v / 1.3f32
    } else if rotten(f) {
        v / 2.0f32
    } else if f.cooked {
        v * 1.3f32
    } else {
        v
    })
}

/// zombie.inventory.types.Food.getHungerChange
pub(super) fn hunger_change(f: &FoodSave) -> f32 {
    let v = f.hung_change;
    if v == 0.0 {
        return v;
    }
    if f.cooked {
        return v * 1.3f32;
    }
    let sign = if v < 0.0 { -1.0f32 } else { 1.0f32 };
    let part = if f.burnt {
        3.0f32
    } else if stale(f) {
        1.3f32
    } else if rotten(f) {
        2.2f32
    } else {
        return v;
    };
    (v.abs() / part).max(0.01f32) * sign
}

/// zombie.inventory.types.Food.getThirstChange
pub(super) fn thirst_change(f: &FoodSave) -> f32 {
    match (f.burnt, f.cooked) {
        (true, _) => f.thirst_change / 5.0f32,
        (_, true) => f.thirst_change / 2.0f32,
        _ => f.thirst_change,
    }
}

/// zombie.inventory.types.Food.getEnduranceChange
pub(super) fn endurance_change(f: &FoodSave) -> f32 {
    if f.burnt {
        f.end_change / 3.0f32
    } else if stale(f) {
        f.end_change / 2.0f32
    } else if f.cooked {
        f.end_change * 2.0f32
    } else {
        f.end_change
    }
}

/// InventoryItem.getR / getG / getB: `col`, which InventoryItem.synchWithVisual (run by Clothing.load and
/// InventoryContainer.load) sets to the visual's tint, else to colorRed / Green / Blue. NOT PORTED: the asset of an
/// alternate model name (the script's own is used).
pub(super) fn item_colour(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<[f32; 3], Fail> {
    let synched = read_item(u, |i| {
        Ok(i.visual.is_some() && matches!(i.kind, ItemKind::Clothing(..) | ItemKind::Container(_)))
    })?;
    if !synched {
        return read_item(u, |i| Ok([i.col[0], i.col[1], i.col[2]]));
    }
    super::exposed_boot::load_clothing_assets(s)?;
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    read_item(u, |i| {
        let assets = s.state.menu_clothing_assets.borrow();
        let index = shared.item_by_full_type.get(&i.full_type);
        let asset = index.and_then(|at| assets.as_ref()?.0.get(*at)?.as_ref());
        let tinted = asset.ok_or_else(npe)?.allow_random_tint && !i.custom_color;
        Ok(match i.visual.as_ref().and_then(|v| v.tint) {
            Some(t) if tinted => [0, 1, 2].map(|k| t[k] as f32 / 255.0f32),
            None if tinted => return Err(npe()),
            _ => [i.color_red, i.color_green, i.color_blue],
        })
    })
}

fn colour(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, k: usize) -> super::exposer::Ret {
    want_args(n, true, 0)?;
    ret_float(cf, item_colour(s, &item_arg(cf, 0)?)?[k])
}

fn is_corpse(i: &InventoryItem) -> bool {
    let ty = i.full_type.split_once('.').map_or("", |p| p.1);
    ty.eq_ignore_ascii_case("CorpseFemale") || ty.eq_ignore_ascii_case("CorpseMale")
}

/// The character whose inventory the item is directly in.
fn holder(u: &Rc<dyn Userdata>) -> Result<Option<Rc<IsoPlayerObject>>, Fail> {
    let c = container_of(item_of(u)?)?;
    Ok(c.and_then(|c| {
        c.as_any()
            .downcast_ref::<super::exposed_player::PlayerInventoryObject>()
            .and_then(|inv| inv.owner.upgrade())
    }))
}

pub(super) fn equipped_by(u: &Rc<dyn Userdata>) -> Result<Option<Rc<IsoPlayerObject>>, Fail> {
    let id = super::item_place::id_of(u)?;
    Ok(holder(u)?.filter(|p| equipped_ids(&p.player.borrow()).contains(&id)))
}

pub(super) fn method(class: &str, name: &str) -> Option<Imp> {
    let class = class.rsplit('.').next().unwrap_or_default();
    Some(match name {
        "getEatType" => text!("eatType"),
        "getPourType" => text!("pourType"),
        "getDigType" => text!("digType"),
        "getFabricType" => text!("fabricType"),
        "getAttachmentType" => text!("attachmentType"),
        "getEquipSound" => text!("equipSound"),
        "getUnequipSound" => text!("unequipSound"),
        "getMagazineType" => text!("magazineType"),
        "getSwingSound" => text!("swingSound"),
        "getSubCategory" => text!("subCategory"),
        "getHerbalistType" => text!("herbalistType"),
        "getFoodType" => text!("foodType"),
        "getReplaceOnDeplete" => text!("replaceOnDeplete"),
        "getReplaceOnUse" => text!("replaceOnUse"),
        "getBandagePower" => {
            script!(ret_float, |_: &InventoryItem, i| script_float(
                i,
                "bandagePower"
            ))
        }
        "getAlcoholPower" => {
            script!(ret_float, |_: &InventoryItem, i| script_float(
                i,
                "alcoholPower"
            ))
        }
        "isCosmetic" => script!(ret_bool, |_: &InventoryItem, i| script_bool(i, "cosmetic")),
        "isAlcoholic" => script!(ret_bool, |_: &InventoryItem, i| script_bool(i, "alcoholic")),
        // GameEntity.hasComponent: false for null
        "hasComponent" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = super::fluid_container::component_id(cf, 1)?;
            let v = read_item(&item_arg(cf, 0)?, |i| {
                Ok((i.components.iter().flatten()).any(|(c, _)| Some(*c) == id))
            })?;
            ret_bool(cf, v)
        },
        "getReplaceOnDepleteFullType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, script, _| {
                script_str(script, "replaceOnDeplete").map(|r| {
                    if r.contains('.') {
                        r.to_string()
                    } else {
                        format!("{}.{r}", script.module)
                    }
                })
            })?;
            ret_str(cf, v.as_deref())
        },
        "getEatTime" => script!(ret_int, |_: &InventoryItem, i| script_int(i, "eatTime")),
        "isTwoHandWeapon" => script!(ret_bool, |_: &InventoryItem, i| script_bool(
            i,
            "twoHandWeapon"
        )),
        "isRequiresEquippedBothHands" => {
            script!(ret_bool, |_: &InventoryItem, i| script_bool(
                i,
                "requiresEquippedBothHands"
            ))
        }
        "isDisappearOnUse" => script!(ret_bool, |_: &InventoryItem, i| script_bool(
            i,
            "disappearOnUse"
        )),
        "isKeepOnDeplete" => script!(ret_bool, |_: &InventoryItem, i| !script_bool(
            i,
            "disappearOnUse"
        )),
        "getMaxAmmo" => script!(ret_int, |_: &InventoryItem, i| script_int(i, "maxAmmo")),
        "getModule" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| i.module.clone())?;
            ret_str(cf, Some(&v))
        },
        "IsInventoryContainer" => get!(ret_bool, |i: &InventoryItem| matches!(
            i.kind,
            ItemKind::Container(_)
        )),
        "IsDrainable" => get!(ret_bool, |i: &InventoryItem| i.item_type
            == ItemType::Drainable),
        "IsWeapon" => get!(ret_bool, |i: &InventoryItem| matches!(
            i.kind,
            ItemKind::Weapon(_)
        )),
        "IsClothing" => get!(ret_bool, |i: &InventoryItem| matches!(
            i.kind,
            ItemKind::Clothing(..)
        )),
        "isHumanCorpse" => get!(ret_bool, is_corpse),
        "getCondition" => get!(ret_int, |i: &InventoryItem| i.condition),
        "getConditionMax" => get!(ret_int, |i: &InventoryItem| i.condition_max),
        "getCurrentAmmoCount" => get!(ret_int, |i: &InventoryItem| i.current_ammo_count),
        "setCurrentAmmoCount" => set_own!(int_arg, current_ammo_count),
        "getHaveBeenRepaired" => get!(ret_int, |i: &InventoryItem| i.have_been_repaired),
        "setHaveBeenRepaired" => set_own!(int_arg, have_been_repaired),
        "getRemoteControlID" => get!(ret_int, |i: &InventoryItem| i.remote_control_id),
        "setRemoteControlID" => set_own!(int_arg, remote_control_id),
        "isInfected" => get!(ret_bool, |i: &InventoryItem| i.zombie_infected),
        "setInfected" => set_own!(bool_arg, zombie_infected),
        "getWetCooldown" => get!(ret_float, |i: &InventoryItem| i.wet_cooldown),
        "getItemCapacity" => get!(ret_float, |i: &InventoryItem| i.item_capacity),
        "setItemCapacity" => set_own!(float_arg, item_capacity),
        "getR" => |s, _, cf, n| colour(s, cf, n, 0),
        "getG" => |s, _, cf, n| colour(s, cf, n, 1),
        "getB" => |s, _, cf, n| colour(s, cf, n, 2),
        // synchWithVisual leaves an alpha of 1, which `col` has from the start
        "getA" => get!(ret_float, |i: &InventoryItem| i.col[3]),
        "isActivated" => get!(ret_bool, |i: &InventoryItem| i.activated),
        // InventoryItem.canBeActivated (a weapon part's light on a HandWeapon is NOT PORTED)
        "canBeActivated" => {
            script!(ret_bool, |_: &InventoryItem, i: &ScriptItem| script_bool(
                i,
                "activatedItem"
            ))
        }
        // InventoryItem.setActivated: the light it makes belongs to the world scene
        "setActivated" => set_own!(bool_arg, activated),
        // InventoryItem.playActivateSound / playDeactivateSound: the script's SoundMap, on the player who carries it
        "playActivateSound" => |s, _, cf, n| activation_sound(s, cf, n, "Activate"),
        "playDeactivateSound" => |s, _, cf, n| activation_sound(s, cf, n, "Deactivate"),
        "getSwingAnim" => text!("swingAnim"),
        // Food.getCustomEatSound
        "getCustomEatSound" => text!("customEatSound"),
        // InventoryItem.getCustomMenuOption: the script's customContextMenu, translated
        "getCustomMenuOption" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let key = with_script_and_all(s, &item_arg(cf, 0)?, |_, script, _| {
                script_str(script, "customContextMenu").map(|k| format!("ContextMenu_{k}"))
            })?;
            let text = key
                .map(|k| super::exposed_methods::translator_get_text(s, &k, &[]))
                .transpose()?;
            ret_str(cf, text.as_deref())
        },
        // InventoryItem.getClothingItemExtra: the script's list, nil without one
        "getClothingItemExtra" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, script, _| {
                script_complex(script, "clothingitemextra").map(|v| split(v, ';'))
            })?;
            ret(cf, list_or_nil(v))
        },
        // InventoryItem.getClothingItemExtraOption
        "getClothingItemExtraOption" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, script, _| {
                script_complex(script, "clothingitemextraoption").map(|v| split(v, ';'))
            })?;
            ret(cf, list_or_nil(v))
        },
        // InventoryItem.getRequireInHandOrInventory: the script's list, its types resolved from the item's module
        "getRequireInHandOrInventory" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, script, scripts| {
                let types = split(script_complex(script, "requireinhandorinventory")?, '/');
                let items = scripts.item_index();
                let module = scripts
                    .module_list
                    .iter()
                    .position(|m| m.name == script.module)?;
                Some(
                    types
                        .iter()
                        .filter_map(|t| scripts.resolve_item_type(&items, module, t))
                        .collect(),
                )
            })?;
            ret(cf, list_or_nil(v))
        },
        // InventoryItem.getScriptItem
        "getScriptItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let full = read_item(&item_arg(cf, 0)?, |i| Ok(i.full_type.clone()))?;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let v = client.find_item(&full);
            ret(
                cf,
                v.map_or(Object::Nil, |i| super::exposed_game::item_object(s, i)),
            )
        },
        // InventoryItem.getUseDelta: the script's
        "getUseDelta" => {
            script!(ret_float, |_: &InventoryItem, i: &ScriptItem| script_float(
                i, "useDelta"
            ))
        }
        // DrainableComboItem and WeaponPart setUsedDelta: setCurrentUsesFloat. Clothing's goes to its modData
        "setUsedDelta" | "setCurrentUsesFloat" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (u, v) = (item_arg(cf, 0)?, float_arg(cf, 1)?);
            if read_item(&u, |i| Ok(matches!(i.kind, ItemKind::Clothing(..))))? {
                super::item_garment::set_used_delta(&u, v)?;
                return Ok(0);
            }
            super::item_uses::set_used_delta(s, &u, v)?;
            Ok(0)
        },
        // InventoryItem.isForceDropHeavyItem
        "isForceDropHeavyItem" => {
            script!(ret_bool, |i: &InventoryItem, script: &ScriptItem| {
                let name = i.full_type.rsplit('.').next().unwrap_or("");
                [
                    "Generator",
                    "CorpseMale",
                    "CorpseFemale",
                    "Animal",
                    "CorpseAnimal",
                ]
                .iter()
                .any(|t| t.eq_ignore_ascii_case(name))
                    || has_tag(script, "base:heavyitem")
            })
        }
        // InventoryItem.getKeyId; Key's `keyId` too
        "getKeyId" => get!(ret_int, |i: &InventoryItem| i.key_id),
        // InventoryItem.setFavorite(boolean[, isSyncNeeded]): the sync is multiplayer's
        "setFavorite" => |_, _, cf, n| {
            if n != 3 {
                want_args(n, true, 1)?;
            }
            let v = bool_arg(cf, 1)?;
            set(cf, |i| {
                i.favorite = v;
                Ok(())
            })
        },
        // InventoryItem.syncItemFields (and Food's, DrainableComboItem's): packets, nothing in singleplayer
        "syncItemFields" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            item_arg(cf, 0)?;
            Ok(0)
        },
        "setJobType" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            *item_of(&item_arg(cf, 0)?)?.job_type.borrow_mut() = v;
            Ok(0)
        },
        "getJobType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let v = item_of(&u)?.job_type.borrow().clone();
            ret_str(cf, v.as_deref())
        },
        "setJobDelta" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            item_of(&item_arg(cf, 0)?)?.job_delta.set(v);
            Ok(0)
        },
        "getJobDelta" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = item_of(&item_arg(cf, 0)?)?.job_delta.get();
            ret_float(cf, v)
        },
        // InventoryItem.isEquipped: `container.parent` a character that has it in a hand or worn
        "isEquipped" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let b = equipped_by(&item_arg(cf, 0)?)?.is_some();
            ret_bool(cf, b)
        },
        // InventoryItem.getUser: that character
        "getUser" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = equipped_by(&item_arg(cf, 0)?)?;
            ret(cf, p.map_or(Object::Nil, |p| Object::Userdata(p)))
        },
        "isWorn" if class == "Clothing" || class == "AlarmClockClothing" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let b = match holder(&u)? {
                Some(p) => {
                    let p: Rc<dyn Userdata> = p;
                    super::container_items::is_worn(&p, &u)?
                }
                None => false,
            };
            ret_bool(cf, b)
        },
        "isInPlayerInventory" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let b = match super::container_items::outermost_container(&u)? {
                Some(c) => character_of(&c)?.is_some(),
                None => false,
            };
            ret_bool(cf, b)
        },
        "getHungChange" => food!(ret_float, |f: &FoodSave| f.hung_change),
        "setHungChange" => set_food!(float_arg, hung_change),
        "getBaseHunger" => food!(ret_float, |f: &FoodSave| f.base_hunger),
        "setBaseHunger" => set_food!(float_arg, base_hunger),
        "setWorldScale" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            set(cf, |i| {
                i.world_scale = v;
                Ok(())
            })
        },
        // The port keeps no weight apart from a custom one: NOT PORTED is a weight set without setCustomWeight(true)
        "setActualWeight" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            set(cf, |i| {
                i.custom_weight = Some(if v < 0.0 { 0.0 } else { v });
                Ok(())
            })
        },
        "setCustomWeight" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let custom = super::exposed_methods::bool_arg(cf, 1)?;
            let u = item_arg(cf, 0)?;
            let client = super::new_game_player::client(s)?;
            let shared = client.shared.get().ok_or_else(npe)?;
            let weight = read_item(&u, |i| {
                super::exposed_player::actual_weight(&shared.scripts, i).map_err(|e| not_ported(&e))
            })?;
            set(cf, |i| {
                i.custom_weight = custom.then_some(weight);
                Ok(())
            })
        },
        // InventoryItem.setTooltip: the mod data, which getTooltip reads first
        "setTooltip" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::string_arg(cf, 1)?;
            set(cf, |i| {
                let key = LuaValue::String("Tooltip".to_string());
                match v {
                    Some(v) => set_mod_data(i, key, LuaValue::String(v)),
                    None => i
                        .table
                        .iter_mut()
                        .for_each(|t| t.entries.retain(|e| e.0 != key)),
                }
                Ok(())
            })
        },
        // InventoryItem.setWeight: the weight without a custom one, which the port reads from the script.
        // NOT PORTED: a weight that is not followed by setCustomWeight(true)
        "setWeight" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            float_arg(cf, 1)?;
            item_arg(cf, 0)?;
            Ok(0)
        },
        // Food.multiplyFoodValues
        "multiplyFoodValues" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let percentage = float_arg(cf, 1)?;
            set(cf, |i| match &mut i.kind {
                ItemKind::Food(f) => {
                    f.multiply_food_values(percentage);
                    Ok(())
                }
                _ => Err(npe()),
            })
        },
        "getHungerChange" => food!(ret_float, hunger_change),
        "getThirstChange" => food!(ret_float, thirst_change),
        "getThirstChangeUnmodified" => food!(ret_float, |f: &FoodSave| f.thirst_change),
        "setThirstChange" => set_food!(float_arg, thirst_change),
        "getEnduranceChange" => food!(ret_float, endurance_change),
        "getEnduranceChangeUnmodified" => food!(ret_float, |f: &FoodSave| f.end_change),
        "getStressChangeUnmodified" => food!(ret_float, |f: &FoodSave| f.stress_change),
        "getBoredomChangeUnmodified" => food!(ret_float, |f: &FoodSave| f.boredom_change),
        "getUnhappyChangeUnmodified" => food!(ret_float, |f: &FoodSave| f.unhappy_change),
        "getFatigueChange" if class == "Food" => food!(ret_float, |f: &FoodSave| f.fatigue_change),
        "getPainReduction" => food!(ret_float, |f: &FoodSave| f.pain_reduction),
        "getFluReduction" => food!(ret_int, |f: &FoodSave| f.flu_reduction),
        "getPoisonDetectionLevel" => food!(ret_int, |f: &FoodSave| f.poison_detection_level),
        "setPoisonDetectionLevel" => set_food!(int_arg, poison_detection_level),
        "getPoisonPower" => food!(ret_int, |f: &FoodSave| f.poison_power),
        "setPoisonPower" => set_food!(int_arg, poison_power),
        "getCalories" => food!(ret_float, |f: &FoodSave| f.calories),
        "setCalories" => set_food!(float_arg, calories),
        "getCarbohydrates" => food!(ret_float, |f: &FoodSave| f.carbohydrates),
        "setCarbohydrates" => set_food!(float_arg, carbohydrates),
        "getLipids" => food!(ret_float, |f: &FoodSave| f.lipids),
        "setLipids" => set_food!(float_arg, lipids),
        "getProteins" => food!(ret_float, |f: &FoodSave| f.proteins),
        "setProteins" => set_food!(float_arg, proteins),
        "isFrozen" => food!(ret_bool, |f: &FoodSave| f.frozen),
        // Food.isTainted: not saved, so false after a load. NOT PORTED: setTainted
        "isTainted" => food!(ret_bool, |_| false),
        // DrainableComboItem.getHeat: not saved either. PLACEHOLDER: the heat of a drainable near a fire
        "getHeat" if matches!(class, "DrainableComboItem" | "WeaponPart") => {
            get!(ret_float, |_| 1.0)
        }
        "isIsCookable" | "isCookable" if class == "Food" => {
            food!(ret_bool, |f: &FoodSave| f.is_cookable)
        }
        "getCookingTime" if class == "Food" => food!(ret_float, |f: &FoodSave| f.cooking_time),
        // InventoryItem.setCookingTime, which only a Food reads
        "setCookingTime" if class == "Food" => set_food!(float_arg, cooking_time),
        "getFreezingTime" if class == "Food" => food!(ret_float, |f: &FoodSave| f.freezing_time),
        // InventoryItem.getMinutesToCook / getMinutesToBurn: the script's (InstanceItem)
        "getMinutesToCook" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                script_int(i, "minutesToCook")
            })?;
            ret_float(cf, v as f32)
        },
        "getMinutesToBurn" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                script_int(i, "minutesToBurn")
            })?;
            ret_float(cf, v as f32)
        },
        // Food.getInvHeat
        "getInvHeat" if class == "Food" => food!(ret_float, |f: &FoodSave| if f.heat > 1.0 {
            (f.heat - 1.0) / 2.0
        } else {
            1.0 - (f.heat - 0.2) / 0.8
        }),
        "isRotten" => food!(ret_bool, rotten),
        "isFresh" => food!(ret_bool, |f: &FoodSave| {
            f.egg.is_some() || f.age < f.off_age as f32
        }),
        "getHeat" if class == "Food" => food!(ret_float, |f: &FoodSave| f.heat),
        "isCooked" if class == "Food" => food!(ret_bool, |f: &FoodSave| f.cooked),
        "isBurnt" if class == "Food" => food!(ret_bool, |f: &FoodSave| f.burnt),
        "getAge" if class == "Food" => food!(ret_float, |f: &FoodSave| f.age),
        "getOffAge" if class == "Food" => food!(ret_int, |f: &FoodSave| f.off_age),
        "getOffAgeMax" if class == "Food" => food!(ret_int, |f: &FoodSave| f.off_age_max),
        // InventoryItem's own `cooked`, `burnt`, `offAge` (1000000000) and `offAgeMax`, which only a Food changes
        "isCooked" | "isBurnt" => get!(ret_bool, |_| false),
        "getOffAge" | "getOffAgeMax" => get!(ret_int, |_| 1_000_000_000),
        "getBoredomChange" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| {
                boredom_change(i, script)
            })??;
            ret_float(cf, v)
        },
        // Food.getFoodSicknessChange
        "getFoodSicknessChange" => food!(ret_int, FoodSave::get_food_sickness_change),
        "getUnhappyChange" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| {
                unhappy_change(i, script)
            })??;
            ret_float(cf, v)
        },
        "getStressChange" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, stress_change)?;
            ret_float(cf, v)
        },
        "isRanged" => weapon!(ret_bool, |_: &HandWeaponSave, i| script_bool(i, "ranged")),
        "haveChamber" => weapon!(ret_bool, |_: &HandWeaponSave, i| script_bool(
            i,
            "haveChamber"
        )),
        "isRoundChambered" => weapon!(ret_bool, |w: &HandWeaponSave, i| {
            w.round_chambered && script_bool(i, "haveChamber")
        }),
        // HandWeapon.setRoundChambered: `haveChamber && roundChambered`
        "setRoundChambered" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            let has = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                script_bool(i, "haveChamber")
            })?;
            set_weapon(cf, |w| w.round_chambered = has && v)
        },
        "isContainsClip" => weapon!(ret_bool, |w: &HandWeaponSave, i| {
            w.contains_clip && script_str(i, "magazineType").is_some()
        }),
        // HandWeapon.setContainsClip: `usesExternalMagazine() && containsClip`
        "setContainsClip" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            let uses = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                script_str(i, "magazineType").is_some()
            })?;
            set_weapon(cf, |w| w.contains_clip = uses && v)
        },
        "isJammed" => weapon!(ret_bool, |w: &HandWeaponSave, _| w.is_jammed),
        "setJammed" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            set_weapon(cf, |w| w.is_jammed = v)
        },
        "getMinDamage" => weapon!(ret_float, |w: &HandWeaponSave, _| w.min_damage),
        _ => return None,
    })
}
