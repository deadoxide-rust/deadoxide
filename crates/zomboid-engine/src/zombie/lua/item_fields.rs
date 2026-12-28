//! What Lua reads from an InventoryItem and sets on it beyond `item_state`: condition and breaking, ammunition type,
//! models, sounds, colours, the fields of a HandWeapon, a Literature and a Food; and zombie.scripting.objects.AmmoType,
//! ModelKey and WeaponReloadType.
//!
//! `breakSound` and `description` are not saved: they live on the Lua value (`LoadedItemObject`), like `jobType`.
//! NOT PORTED: a HandWeapon's active light part.
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::container_items::{outermost_container, with_script_and_all};
use super::crafting::item_ops::{self as ops, set_mod_data};
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, registry_id, ret, ret_bool, ret_float, ret_int, ret_str,
    string_arg, string_arg_nn, type_error, want_args,
};
use super::exposed_player::{object as player_object, IsoPlayerObject};
use super::exposer::{Fail, Imp, JavaObject, JavaStatics, Ret};
use super::item_place::{character_of, hand, item_of, not_ported, read_item};
use super::item_state::set;
use super::item_tooltip::mod_text_of;
use super::new_game_player::{client, perk_level, shared};
use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTableImpl, LuaValue};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::firearm::ammo_item_key;
use crate::zombie::inventory::item_picker_roll::{
    has_tag, script_bool, script_complex, script_float, script_int, script_str,
};
use crate::zombie::inventory::types::hand_weapon::HandWeaponSave;
use crate::zombie::inventory::types::literature::LiteratureSave;
use crate::zombie::iso::lighting_lights::LightItem;
use crate::zombie::scripting::item::Item as ScriptItem;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use crate::zombie::scripting::script_manager::ScriptManager;

/// InventoryItem.getDropSound
pub(super) fn drop_sound(s: &Rc<JavaStatics>, u: &Value) -> Result<Option<String>, Fail> {
    let ty = read_item(u, |i| Ok(i.full_type.clone()))?;
    let short = ty.rsplit('.').next().unwrap_or("");
    if short.eq_ignore_ascii_case("CorpseAnimal") {
        return Err(not_ported("getDropSound of an animal's corpse"));
    }
    script_text(s, u, "dropSound")
}

/// setBloodLevel: HandWeapon's within 0..1, Clothing's within 0..100, nothing for the others. NOT PORTED: a bag's
fn set_blood_level(u: &Value, level: f32) -> Ret {
    let bag = ops::write(u, |i| {
        match &mut i.kind {
            // Math.max(0.0F, Math.min(1.0F, level))
            ItemKind::Weapon(w) => w.blood_level = level.clamp(0.0, 1.0),
            ItemKind::Clothing(c, _) => c.blood_level = Some(level.clamp(0.0, 100.0)),
            ItemKind::Container(_) => return true,
            _ => {}
        }
        false
    })?;
    if bag {
        return Err(not_ported("InventoryContainer.setBloodLevel"));
    }
    Ok(0)
}

const AMMO_TYPE: &str = "zombie.scripting.objects.AmmoType";
const MODEL_KEY: &str = "zombie.scripting.objects.ModelKey";
const RELOAD_TYPE: &str = "zombie.scripting.objects.WeaponReloadType";
/// The ids of zombie.scripting.objects.ChamberRoundType but NONE's
pub(super) const CHAMBER_ROUND_TYPES: [&str; 4] = [
    "LoadChamberHandgun",
    "LoadChamberLeverAction",
    "LoadChamberM16",
    "LoadChamberRifle",
];
type Value = Rc<dyn Userdata>;

/// A value of the receiver and its item script.
macro_rules! of {
    ($ret:ident, |$i:ident, $script:ident| $v:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |$i, $script, _| $v)?;
            $ret(cf, v)
        }
    };
}

/// A text field of the item script, nil when it has none.
macro_rules! text {
    ($field:literal) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = script_text(s, &item_arg(cf, 0)?, $field)?;
            ret_str(cf, v.as_deref())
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

/// A value of the receiver's HandWeapon part and script.
macro_rules! weapon {
    ($ret:ident, |$w:ident, $script:ident| $v:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v =
                with_script_and_all(s, &item_arg(cf, 0)?, |item, $script, _| match &item.kind {
                    ItemKind::Weapon($w) => Ok($v),
                    _ => Err(npe()),
                })??;
            $ret(cf, v)
        }
    };
}

fn script_text(s: &Rc<JavaStatics>, u: &Value, field: &str) -> Result<Option<String>, Fail> {
    with_script_and_all(s, u, |_, script, _| {
        script_str(script, field).map(str::to_string)
    })
}

fn set_weapon(cf: &FrameRef, f: impl FnOnce(&mut HandWeaponSave)) -> Ret {
    set(cf, |i| match &mut i.kind {
        ItemKind::Weapon(w) => {
            f(w);
            Ok(())
        }
        _ => Err(npe()),
    })
}

fn set_literature(cf: &FrameRef, f: impl FnOnce(&mut LiteratureSave) -> Result<(), Fail>) -> Ret {
    set(cf, |i| match &mut i.kind {
        ItemKind::Literature(l) => f(l),
        _ => Err(npe()),
    })
}

fn literature<R>(cf: &FrameRef, n: i32, f: impl FnOnce(&LiteratureSave) -> R) -> Result<R, Fail> {
    want_args(n, true, 0)?;
    read_item(&item_arg(cf, 0)?, |i| match &i.kind {
        ItemKind::Literature(l) => Ok(f(l)),
        _ => Err(npe()),
    })
}

fn strings(v: Vec<String>) -> Object {
    super::container_search::list_result(v.iter().map(|s| Object::str(s)).collect())
}

/// InventoryItem.breakSound: the script's until setBreakSound
pub(super) fn break_sound(s: &Rc<JavaStatics>, u: &Value) -> Result<Option<String>, Fail> {
    let set = item_of(u)?.break_sound.borrow().clone();
    match set {
        Some(v) => Ok(v),
        None => script_text(s, u, "breakSound"),
    }
}

/// Item.getSoundByID: `SoundMap` is one pair per line, the last of an id wins
pub(super) fn sound_by_id(script: &ScriptItem, id: &str) -> Option<String> {
    let pairs = script
        .unported
        .iter()
        .rev()
        .filter(|(k, _)| k == "soundmap");
    pairs
        .filter_map(|(_, v)| v.trim().split_once(char::is_whitespace))
        .find(|(k, _)| *k == id)
        .map(|(_, v)| v.trim().to_string())
}

/// The AmmoType constant of a script's `AmmoType` (`AmmoType.get(ResourceLocation.of(val))`), nil for one the
/// registry lacks.
fn ammo_type(s: &JavaStatics, location: &str) -> Result<Object, Fail> {
    let location = ResourceLocation::of(java::trim(location))
        .map_err(|e| not_ported(&format!("ResourceLocation.of: {e:?}")))?
        .to_string();
    Ok(match location.strip_prefix("base:") {
        Some(id) => s.field(AMMO_TYPE, &id.to_uppercase()),
        None => Object::Nil,
    })
}

/// `ScriptManager.getModelScript(name)` and the name of what it finds
fn model_script_name(scripts: &ScriptManager, name: &str) -> Option<Option<String>> {
    let (module, item) = name.split_once('.').unwrap_or(("Base", name));
    let at = |m: &str| scripts.module_list.iter().position(|x| x.name == m);
    let module = at(module).or_else(|| at("Base"))?;
    let model = scripts.module_model_script(module, item, &mut Vec::new())?;
    Some(model.name.clone())
}

/// InventoryItem.getStaticModel; Food's: the Burnt, Rotten or Cooked model of that name, where there is one
fn static_model(s: &Rc<JavaStatics>, u: &Value) -> Result<Option<String>, Fail> {
    let base = super::crafting::manager::static_model(s, u)?;
    let suffixes = read_item(u, |i| {
        Ok(match &i.kind {
            ItemKind::Food(f) => [
                (f.burnt, "Burnt"),
                (super::item_state::rotten(f), "Rotten"),
                (f.cooked, "Cooked"),
            ]
            .into_iter()
            .filter_map(|(is, suffix)| is.then_some(suffix))
            .collect(),
            _ => Vec::new(),
        })
    })?;
    let client = client(s)?;
    let scripts = &shared(&client)?.scripts;
    for suffix in suffixes {
        let name = format!("{}{suffix}", base.as_deref().unwrap_or("null"));
        if let Some(name) = model_script_name(scripts, &name) {
            return Ok(name);
        }
    }
    Ok(base)
}

/// InventoryItem.getWorldStaticItem. Its `"Flatpack" == "true"` compares references: a text Lua put there is another
/// object, so the branch is not taken.
pub(super) fn world_static_model(i: &InventoryItem, script: &ScriptItem) -> Option<String> {
    if let Some(v) = mod_text_of(i, "worldStaticModel") {
        return Some(v.to_string());
    }
    let by_index = script_complex(script, "worldstaticmodelsbyindex").and_then(|list| {
        let index = usize::try_from(i.model_index).ok()?;
        let of = java::split_char(list, ';').into_iter().nth(index)?;
        Some(java::trim(of).to_string())
    });
    by_index.or_else(|| script_str(script, "worldStaticModel").map(str::to_string))
}

/// `getModData().rawset(key, model)` of setStaticModel and setWorldStaticModel, which take a String or a ModelKey
fn set_model(cf: &FrameRef, n: i32, key: &str) -> Ret {
    want_args(n, true, 1)?;
    let model = match cf.get(1) {
        Object::Userdata(u) => match u.as_any().downcast_ref::<JavaObject>() {
            Some(k) if k.class.name == MODEL_KEY => Some(k.id.to_string()),
            _ => return Err(type_error("String", &Object::Userdata(u.clone()))),
        },
        _ => string_arg(cf, 1)?,
    };
    set(cf, |i| {
        let key = LuaValue::String(key.into());
        match model {
            Some(v) => set_mod_data(i, key, LuaValue::String(v)),
            None => i
                .table
                .iter_mut()
                .for_each(|t| t.entries.retain(|e| e.0 != key)),
        }
        Ok(())
    })
}

/// InventoryItem.getPlayer: the character of the outermost container, else getOwner
pub(super) fn player(
    u: &Value,
) -> Result<Option<Rc<super::exposed_player::IsoPlayerObject>>, Fail> {
    if let Some(c) = outermost_container(u)? {
        if let Some(p) = character_of(&c)? {
            return Ok(Some(p));
        }
    }
    ops::owner(u)
}

fn is_weapon(u: &Value) -> Result<bool, Fail> {
    read_item(u, |i| Ok(matches!(i.kind, ItemKind::Weapon(_))))
}

/// InventoryItem.damageCheck and sharpnessCheck: `(skill, multiplier, maintenance, isEquipped)`, each with its default.
/// NOT PORTED: damageCheck's sixth form, with a character of its own.
fn check_args(cf: &FrameRef, n: i32) -> Result<(i32, f32, bool, bool), Fail> {
    if !(1..=5).contains(&n) {
        want_args(n, true, 0)?;
    }
    Ok((
        if n > 1 { int_arg(cf, 1)? } else { 0 },
        if n > 2 { float_arg(cf, 2)? } else { 1.0 },
        if n > 3 { bool_arg(cf, 3)? } else { true },
        if n > 4 { bool_arg(cf, 4)? } else { true },
    ))
}

/// AmmoType's and WeaponReloadType's statics. AmmoType.register: NOT PORTED (mods); getByItemKey's Optional is not
/// exposed to Lua.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (AMMO_TYPE, "get") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let location = match cf.get(0) {
                Object::Userdata(u) if u.class().name.ends_with(".ResourceLocation") => {
                    u.java_to_string()
                }
                Object::Nil => return Err(npe()),
                o => return Err(type_error("ResourceLocation", &o)),
            };
            ret(cf, ammo_type(s, &location)?)
        },
        (RELOAD_TYPE, "fromValue") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = string_arg(cf, 0)?;
            ret(cf, reload_type(s, v.as_deref()))
        },
        _ => return None,
    })
}

/// WeaponReloadType.toString: the id of a constant
pub fn reload_type_id(name: &str) -> &'static str {
    match name {
        "BOLT_ACTION" => "boltaction",
        "BOLT_ACTION_NO_MAG" => "boltactionnomag",
        "DOUBLE_BARREL_SHOTGUN" => "doublebarrelshotgun",
        "DOUBLE_BARREL_SHOTGUN_SAWN" => "doublebarrelshotgunsawn",
        "HANDGUN" => "handgun",
        "LEVER_ACTION" => "leveraction",
        "REVOLVER" => "revolver",
        "SHOTGUN" => "shotgun",
        _ => "",
    }
}

/// WeaponReloadType.fromValue: NONE for an unknown one
fn reload_type(s: &JavaStatics, value: Option<&str>) -> Object {
    let names = [
        "BOLT_ACTION",
        "BOLT_ACTION_NO_MAG",
        "DOUBLE_BARREL_SHOTGUN",
        "DOUBLE_BARREL_SHOTGUN_SAWN",
        "HANDGUN",
        "LEVER_ACTION",
        "REVOLVER",
        "SHOTGUN",
    ];
    let name = names.into_iter().find(|n| Some(reload_type_id(n)) == value);
    s.field(RELOAD_TYPE, name.unwrap_or("NONE"))
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // AmmoType.getItemKey: the ItemKey's text
        (AMMO_TYPE, "getItemKey") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, ammo_item_key(&format!("base:{}", registry_id(cf)?)))
        },
        (AMMO_TYPE, "getTranslationName") | (MODEL_KEY, "id") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(registry_id(cf)?))
        },
        _ => return None,
    })
}

/// The methods of zombie.inventory.InventoryItem and of the classes of zombie.inventory.types.
pub fn item_method(class: &str, name: &str) -> Option<Imp> {
    let class = class.rsplit('.').next().unwrap_or(class);
    let written = match class {
        "HandWeapon" => weapon_method(name),
        "Literature" => literature_method(name),
        "Food" => food_method(name),
        _ => None,
    };
    written
        .or_else(|| condition_method(name))
        .or_else(|| base_method(class, name))
}

/// `f` on an item and the script its light comes from
fn lit<R>(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&InventoryItem, &ScriptItem) -> R,
) -> Result<R, Fail> {
    lit_item(s, &item_arg(cf, 0)?, f)
}

/// [`lit`] of an item that is not an argument
fn lit_item<R>(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    f: impl FnOnce(&InventoryItem, &ScriptItem) -> R,
) -> Result<R, Fail> {
    // zombie.inventory.types.HandWeapon: the light getters answer for `activeLight`, its first attached part with a
    // torch cone (setWeaponPart), when it has one.
    // shortcut: `canEmitLight` of a weapon that gives light of its own besides the part's; no weapon script has both.
    with_script_and_all(s, item, |i, script, all| {
        let torch = match &i.kind {
            ItemKind::Weapon(w) => w
                .parts
                .iter()
                .filter_map(|p| all.item(p))
                .find(|p| script_bool(p, "torchCone")),
            _ => None,
        };
        f(i, torch.unwrap_or(script))
    })
}

/// zombie.inventory.InventoryItem.canEmitLight: a Drainable needs uses left
fn can_emit_light(i: &InventoryItem, script: &ScriptItem) -> bool {
    script_float(script, "lightStrength") > 0.0
        && (i.item_type != ItemType::Drainable || super::item_uses::current_uses(i) > 0)
}

impl MenuSession {
    /// The lights of the session's player ([`light_items`]).
    pub fn active_light_items(&self) -> Vec<LightItem> {
        match &self.world_load.player0 {
            Some(p) => light_items(&self.lm.statics, p),
            None => Vec::new(),
        }
    }
}

/// zombie.characters.IsoGameCharacter.getActiveLightItems: the secondary hand, the primary and the attached items that
/// emit light (InventoryItem.isEmittingLight), once each. The first is IsoPlayer.getActiveLightItem.
pub(super) fn light_items(s: &Rc<JavaStatics>, p: &Rc<IsoPlayerObject>) -> Vec<LightItem> {
    let hands = [hand(p, false), hand(p, true)];
    let mut items: Vec<Rc<dyn Userdata>> = Vec::new();
    let hands = hands.into_iter().filter_map(|h| h.ok().flatten());
    for item in hands.chain(p.actions.attached.borrow().iter().map(|(_, i)| i.clone())) {
        if !items.iter().any(|i| Rc::ptr_eq(i, &item)) {
            items.push(item);
        }
    }
    let light = |i: &InventoryItem, script: &ScriptItem| {
        let on = !script_bool(script, "activatedItem") || i.activated;
        (can_emit_light(i, script) && on).then(|| LightItem {
            distance: script_int(script, "lightDistance"),
            strength: script_float(script, "lightStrength"),
            cone: script_bool(script, "torchCone"),
            dot: script_float(script, "torchDot"),
        })
    };
    let lights = items.iter().filter_map(|i| lit_item(s, i, light).ok());
    lights.flatten().collect()
}

/// Condition, breaking and the checks that wear an item.
fn condition_method(name: &str) -> Option<Imp> {
    Some(match name {
        // InventoryItem.setCondition(int[, boolean]) and Clothing's setCondition(int)
        "setCondition" => |s, t, cf, n| {
            if n != 3 {
                want_args(n, true, 1)?;
            }
            let (u, v) = (item_arg(cf, 0)?, int_arg(cf, 1)?);
            let sound = n != 3 || bool_arg(cf, 2)?;
            let clothing = read_item(&u, |i| Ok(matches!(i.kind, ItemKind::Clothing(..))))?;
            if n == 3 && sound && clothing {
                return Err(not_ported("setCondition(int, true) of a Clothing"));
            }
            ops::set_condition(s, t, &u, v, sound)?;
            Ok(0)
        },
        "setConditionNoSound" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            ops::set_condition(s, t, &item_arg(cf, 0)?, v, false)?;
            Ok(0)
        },
        "setConditionMax" => set_own!(int_arg, condition_max),
        "setConditionFrom" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            ops::set_condition_from(s, t, &item_arg(cf, 0)?, &item_arg(cf, 1)?)?;
            Ok(0)
        },
        "setConditionFromHeadCondition" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            ops::set_condition_from_head_condition(s, t, &item_arg(cf, 0)?, &item_arg(cf, 1)?)?;
            Ok(0)
        },
        "setSharpnessFrom" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            ops::set_sharpness_from(&item_arg(cf, 0)?, &item_arg(cf, 1)?)?;
            Ok(0)
        },
        "setBroken" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (u, v) = (item_arg(cf, 0)?, bool_arg(cf, 1)?);
            ops::write(&u, |i| i.broken = Some(v))?;
            if v {
                ops::on_break(s, t, &u)?;
            }
            Ok(0)
        },
        "isDamaged" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let (condition, max) = ops::conditions(&item_arg(cf, 0)?)?;
            ret_bool(cf, condition < max)
        },
        // InventoryItem.randomizeCondition: not a HandWeapon without a physics object
        "randomizeCondition" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            if is_weapon(&u)? && script_text(s, &u, "physicsObject")?.is_none() {
                return Ok(0);
            }
            let max = ops::conditions(&u)?.1;
            let v = client(s)?.rand_standard.borrow_mut().next(max + 1);
            ops::set_condition(s, t, &u, v.max(1), false)?;
            Ok(0)
        },
        "damageCheck" => |s, t, cf, n| {
            let (skill, multiplier, maintenance, equipped) = check_args(cf, n)?;
            let u = item_arg(cf, 0)?;
            let b = ops::damage_check(s, t, &u, skill, multiplier, maintenance, equipped)?;
            ret_bool(cf, b)
        },
        "sharpnessCheck" => |s, t, cf, n| {
            let (skill, multiplier, maintenance, equipped) = check_args(cf, n)?;
            let u = item_arg(cf, 0)?;
            let b = ops::sharpness_check(s, t, &u, skill, multiplier, maintenance, equipped)?;
            ret_bool(cf, b)
        },
        // InventoryItem.isSharpenable
        "isSharpenable" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let b = with_script_and_all(s, &u, |_, i, _| has_tag(i, "base:sharpenable"))?
                && ops::has_sharpness(&u)?
                && ops::sharpness(&u)? < ops::max_sharpness(&u)?;
            ret_bool(cf, b)
        },
        // InventoryItem.getConditionLowerChance, and HandWeapon's and Clothing's own fields
        "getConditionLowerChance" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = ops::condition_lower_chance(s, &item_arg(cf, 0)?)?;
            ret_int(cf, v)
        },
        _ => return None,
    })
}

fn base_method(class: &str, name: &str) -> Option<Imp> {
    Some(match name {
        "getAmmoType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                script_complex(i, "ammotype").map(str::to_string)
            })?;
            let v = v.map_or(Ok(Object::Nil), |v| ammo_type(s, &v))?;
            ret(cf, v)
        },
        "getStaticModel" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = static_model(s, &item_arg(cf, 0)?)?;
            ret_str(cf, v.as_deref())
        },
        "setStaticModel" => |_, _, cf, n| set_model(cf, n, "staticModel"),
        "getModelIndex" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| Ok(i.model_index))?;
            ret_int(cf, v)
        },
        "getWorldStaticModel" | "getWorldStaticItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| {
                world_static_model(i, script)
            })?;
            ret_str(cf, v.as_deref())
        },
        "setWorldStaticModel" => |_, _, cf, n| set_model(cf, n, "worldStaticModel"),
        "getBreakSound" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = break_sound(s, &item_arg(cf, 0)?)?;
            ret_str(cf, v.as_deref())
        },
        "setBreakSound" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            *item_of(&item_arg(cf, 0)?)?.break_sound.borrow_mut() = Some(v);
            Ok(0)
        },
        "getDescription" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let v = item_of(&u)?.description.borrow().clone();
            ret_str(cf, v.as_deref())
        },
        "setDescription" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            *item_of(&item_arg(cf, 0)?)?.description.borrow_mut() = v;
            Ok(0)
        },
        // InventoryItem.getTooltip: the mod data's, else the script's
        "getTooltip" => of!(ret_text, |i, script| mod_text_of(i, "Tooltip")
            .or(script_str(script, "tooltip"))
            .map(str::to_string)),
        "getAttachSound" => text!("attachSound"),
        "getDetachSound" => text!("detachSound"),
        // InventoryItem.getDropSound: an animal corpse's own sound is NOT PORTED
        "getDropSound" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = drop_sound(s, &item_arg(cf, 0)?)?;
            ret_str(cf, v.as_deref())
        },
        // InventoryItem.copyBloodLevelFrom: setBloodLevel(item.getBloodLevel())
        "copyBloodLevelFrom" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let level = read_item(&item_arg(cf, 1)?, super::transfer::blood_level)?;
            set_blood_level(&item_arg(cf, 0)?, level)
        },
        "setBloodLevel" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            set_blood_level(&item_arg(cf, 0)?, float_arg(cf, 1)?)
        },
        // InventoryItem.SynchSpawn: both of its messages are a server's
        "SynchSpawn" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            item_arg(cf, 0)?;
            Ok(0)
        },
        // InventoryItem.Remove: ItemUser.RemoveItem
        "Remove" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            ops::user_remove_item(s, t, &item_arg(cf, 0)?)?;
            Ok(0)
        },
        "getPlaceOneSound" => text!("placeOneSound"),
        "getPlaceMultipleSound" => text!("placeMultipleSound"),
        // InventoryItem.getSoundByID(String); the SoundMapKey one is not exposed to Lua's scripts by any constant
        "getSoundByID" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                id.and_then(|id| sound_by_id(i, &id))
            })?;
            ret_str(cf, v.as_deref())
        },
        "getPourLiquidOnGroundSound" => of!(ret_text, |_i, script| {
            let pour = script_str(script, "pourType").unwrap_or("");
            let metal = pour.eq_ignore_ascii_case("Bucket") && has_tag(script, "base:hasmetal")
                || pour.eq_ignore_ascii_case("Pot");
            Some(
                if metal {
                    "PourLiquidOnGroundMetal"
                } else {
                    "PourLiquidOnGround"
                }
                .to_string(),
            )
        }),
        "playActivateDeactivateSound" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let on = read_item(&item_arg(cf, 0)?, |i| Ok(i.activated))?;
            let id = if on { "Activate" } else { "Deactivate" };
            super::item_state::activation_sound(s, cf, n, id)
        },
        "getOpeningRecipe" => text!("openingRecipe"),
        "getDoubleClickRecipe" => text!("doubleClickRecipe"),
        "getMakeUpType" => text!("makeUpType"),
        "getConsolidateOption" => text!("consolidateOption"),
        "getAnimalFeedType" => text!("animalFeedType"),
        "getClothingItemName" => text!("clothingItem"),
        "getItemAfterCleaning" => {
            of!(ret_text, |_i, script| script_complex(
                script,
                "itemaftercleaning"
            )
            .map(|v| java::trim(v).to_string()))
        }
        "isAnimalFeed" => of!(ret_bool, |_i, script| {
            script_str(script, "animalFeedType").is_some_and(|v| !v.is_empty())
        }),
        "getMaxMilk" => of!(ret_int, |_i, script| script_int(script, "maxMilk")),
        "getFireFuelRatio" => of!(ret_float, |_i, script| script_float(
            script,
            "fireFuelRatio"
        )),
        "getEngineLoudness" => {
            of!(ret_float, |_i, script| script_float(
                script,
                "engineLoudness"
            ))
        }
        "getConditionLowerNormal" => {
            of!(ret_float, |_i, script| script_float(
                script,
                "conditionLowerStandard"
            ))
        }
        "getConditionLowerOffroad" => {
            of!(ret_float, |_i, script| script_float(
                script,
                "conditionLowerOffroad"
            ))
        }
        "getBrakeForce" => of!(ret_float, |_i, script| script_float(script, "brakeForce")),
        "isCanBandage" => of!(ret_bool, |_i, script| script_bool(script, "canBandage")),
        "isVisualAid" => of!(ret_bool, |_i, script| script_bool(script, "visualAid")),
        "isRemoteController" => {
            of!(ret_bool, |_i, script| script_bool(
                script,
                "remoteController"
            ))
        }
        "canBeRemote" => of!(ret_bool, |_i, script| script_bool(script, "canBeRemote")),
        "isProtectFromRainWhileEquipped" => of!(ret_bool, |_i, script| script_bool(
            script,
            "protectFromRainWhenEquipped"
        )),
        // Item.isSpice: a food's script, or a drainable's `Spice`
        "isSpice" => of!(ret_bool, |i, script| i.item_type == ItemType::Food
            || i.item_type == ItemType::Drainable && script_bool(script, "spice")),
        // MapItem's is true
        "IsMap" if class == "MapItem" => of!(ret_bool, |_i, _script| true),
        "IsMap" => of!(ret_bool, |_i, _script| false),
        "getWetness" if !class.ends_with("Clothing") => of!(ret_float, |_i, _script| 0.0),
        // HandWeapon's are its light part's when it has one: NOT PORTED for that one
        "getLightStrength" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = lit(s, cf, |_, script| script_float(script, "lightStrength"))?;
            ret_float(cf, v)
        },
        // InventoryItem.canEmitLight: a Drainable needs uses left
        "canEmitLight" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = lit(s, cf, can_emit_light)?;
            ret_bool(cf, v)
        },
        "getColorRed" => of!(ret_float, |i, _script| i.color_red),
        "getColorGreen" => of!(ret_float, |i, _script| i.color_green),
        "getColorBlue" => of!(ret_float, |i, _script| i.color_blue),
        "setColorRed" => set_own!(float_arg, color_red),
        "setColorGreen" => set_own!(float_arg, color_green),
        "setColorBlue" => set_own!(float_arg, color_blue),
        "getA" => of!(ret_float, |i, _script| i.col[3]),
        "isCustomColor" => of!(ret_bool, |i, _script| i.custom_color),
        "setCustomColor" => set_own!(bool_arg, custom_color),
        "getWorldXRotation" => of!(ret_float, |i, _script| i.world_x_rotation),
        "getWorldYRotation" => of!(ret_float, |i, _script| i.world_y_rotation),
        "getWorldZRotation" => of!(ret_float, |i, _script| i.world_z_rotation),
        "setWorldXRotation" => set_own!(float_arg, world_x_rotation),
        "setWorldYRotation" => set_own!(float_arg, world_y_rotation),
        "setWorldZRotation" => set_own!(float_arg, world_z_rotation),
        "isCustomName" => of!(ret_bool, |i, _script| i.custom_name),
        // InventoryItem.setCustomName: modData "customName" is the name, whatever the flag
        "setCustomName" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            super::exposed_inventory_item::flush_mod_data(s)?;
            let u = item_arg(cf, 0)?;
            set(cf, |i| {
                i.custom_name = v;
                if let Some(name) = &i.name {
                    let key = Object::str("customName");
                    for (_, t) in
                        (s.state.item_mod_data.borrow().iter()).filter(|(o, _)| Rc::ptr_eq(o, &u))
                    {
                        KahluaTableImpl::rawset(t, key.clone(), Object::str(name));
                    }
                    let name = LuaValue::String(name.clone());
                    set_mod_data(i, LuaValue::String("customName".into()), name);
                }
                i.custom_name_entry = Some(i.name.clone());
                Ok(())
            })
        },
        "setKeyId" => set_own!(int_arg, key_id),
        "getRemoteRange" => of!(ret_int, |i, _script| i.remote_range),
        "getMaxCapacity" => of!(ret_int, |i, _script| i.max_capacity),
        "setMaxCapacity" => set_own!(int_arg, max_capacity),
        "haveExtraItems" => of!(ret_bool, |i, _script| !i.extra_item_types.is_empty()),
        // PLACEHOLDER: a copy of the list; the original hands out its own
        "getExtraItems" => of!(ret_list, |i, _script| i.extra_item_types.clone()),
        "getStashMap" => of!(ret_text, |i, _script| i.stash_map.clone()),
        "getOwner" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = ops::owner(&item_arg(cf, 0)?)?;
            ret(cf, p.map_or(Object::Nil, |p| player_object(&p)))
        },
        // Radio's own getPlayer (its device's parent) is NOT PORTED
        "getPlayer" if class != "Radio" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player(&item_arg(cf, 0)?)?;
            ret(cf, p.map_or(Object::Nil, |p| player_object(&p)))
        },
        "getOutermostContainer" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let c = outermost_container(&item_arg(cf, 0)?)?;
            ret(cf, c.map_or(Object::Nil, Object::Userdata))
        },
        // InventoryItem.isWaterSource: `getFluidContainer().isWaterSource() && !isMultiTileMoveable()`, which only a
        // Moveable can be: NOT PORTED for one
        "isWaterSource" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let fluid = super::fluid_container::live_of(s, &u)?;
            let first = fluid.as_ref().and_then(|f| f.primary_name());
            let water = matches!(first, Some("Water" | "TaintedWater" | "CarbonatedWater"));
            if water && read_item(&u, |i| Ok(i.item_type == ItemType::Moveable))? {
                return Err(not_ported("isWaterSource of a Moveable with water"));
            }
            ret_bool(cf, water)
        },
        _ => return None,
    })
}

fn ret_text(cf: &FrameRef, v: Option<String>) -> Ret {
    ret_str(cf, v.as_deref())
}

fn ret_list(cf: &FrameRef, v: Vec<String>) -> Ret {
    ret(cf, strings(v))
}

/// zombie.inventory.types.HandWeapon
fn weapon_method(name: &str) -> Option<Imp> {
    Some(match name {
        // HandWeapon.ammoPerShoot: 1, which no script or save changes. NOT PORTED: setAmmoPerShoot
        "getAmmoPerShoot" => weapon!(ret_int, |_w, _i| 1),
        "getEjectAmmoStartSound" => text!("ejectAmmoStartSound"),
        "getEjectAmmoSound" => text!("ejectAmmoSound"),
        "getEjectAmmoStopSound" => text!("ejectAmmoStopSound"),
        "getInsertAmmoStartSound" => text!("insertAmmoStartSound"),
        "getInsertAmmoSound" => text!("insertAmmoSound"),
        "getInsertAmmoStopSound" => text!("insertAmmoStopSound"),
        "getRackSound" => text!("rackSound"),
        "getClickSound" => text!("clickSound"),
        "getShellFallSound" => text!("shellFallSound"),
        "getDoorHitSound" => text!("doorHitSound"),
        "getDamageCategory" => text!("damageCategory"),
        "getWeaponReloadType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = script_text(s, &item_arg(cf, 0)?, "weaponReloadType")?;
            ret(cf, reload_type(s, v.as_deref()))
        },
        "isRackAfterShoot" => weapon!(ret_bool, |_w, i| script_bool(i, "rackAfterShoot")),
        "isInsertAllBulletsReload" => {
            weapon!(ret_bool, |_w, i| script_bool(i, "insertAllBulletsReload"))
        }
        "isManuallyRemoveSpentRounds" => {
            weapon!(ret_bool, |_w, i| script_bool(
                i,
                "manuallyRemoveSpentRounds"
            ))
        }
        "needToBeClosedOnceReload" => {
            weapon!(ret_bool, |_w, i| script_bool(i, "needToBeClosedOnceReload"))
        }
        // HandWeapon.canChamberRound: ChamberRoundType.fromValue gives NONE for an unknown or missing text
        "canChamberRound" => weapon!(ret_bool, |w, i| {
            script_bool(i, "haveChamber")
                && !w.round_chambered
                && script_str(i, "chamberRoundtype")
                    .is_some_and(|v| CHAMBER_ROUND_TYPES.contains(&v))
        }),
        "getJamGunChance" => weapon!(ret_float, |_w, i| script_float(i, "jamGunChance")),
        "getEnduranceMod" => weapon!(ret_float, |_w, i| script_float(i, "enduranceMod")),
        "isUseEndurance" => weapon!(ret_bool, |_w, i| script_bool(i, "useEndurance")),
        "getMaxDamage" => weapon!(ret_float, |w, _i| w.max_damage),
        "setMinDamage" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            set_weapon(cf, |w| w.min_damage = v)
        },
        "setMaxDamage" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            set_weapon(cf, |w| w.max_damage = v)
        },
        "getWeaponSprite" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| {
                let ItemKind::Weapon(w) = &i.kind else {
                    return Err(npe());
                };
                let list = script_complex(script, "weaponspritesbyindex");
                if let Some(list) = list.filter(|_| i.model_index != -1) {
                    let of = java::split_char(list, ';').into_iter().map(java::trim);
                    return Ok(of.map(str::to_string).nth(i.model_index as usize));
                }
                let own = w.weapon_sprite.as_deref();
                Ok(own
                    .or(script_str(script, "weaponSprite"))
                    .map(str::to_string))
            })??;
            ret_str(cf, v.as_deref())
        },
        "setWeaponSprite" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg_nn(cf, 1)?;
            set_weapon(cf, |w| w.weapon_sprite = Some(v))
        },
        "getFireMode" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| match &i.kind {
                ItemKind::Weapon(w) => Ok(w
                    .fire_mode
                    .as_deref()
                    .or(script_str(script, "fireMode"))
                    .map(str::to_string)),
                _ => Err(npe()),
            })??;
            ret_str(cf, v.as_deref())
        },
        "setFireMode" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg_nn(cf, 1)?;
            set_weapon(cf, |w| w.fire_mode = Some(v))
        },
        "getFireModePossibilities" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = fire_modes(s, &item_arg(cf, 0)?)?;
            ret(cf, v.map_or(Object::Nil, strings))
        },
        "isSelectFire" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = fire_modes(s, &item_arg(cf, 0)?)?;
            ret_bool(cf, v.is_some_and(|v| v.len() > 1))
        },
        // HandWeapon.getFatigueMod(IsoGameCharacter)
        "getFatigueMod" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = super::timed_action::character_arg(cf, 1)?;
            let categories = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                script_complex(i, "categories")
                    .unwrap_or("")
                    .to_ascii_lowercase()
            })?;
            let of = |category: &str| {
                let named = |c: &str| java::trim(c).trim_start_matches("base:") == category;
                categories.split(';').any(named)
            };
            let light = of("blunt") && perk_level(&p, "Blunt") >= 8
                || of("axe") && perk_level(&p, "Axe") >= 8
                || of("spear") && perk_level(&p, "Spear") >= 8;
            ret_float(cf, if light { 0.8 } else { 1.0 })
        },
        _ => return None,
    })
}

/// HandWeapon.fireModePossibilities: the script's `val.split("/")`
pub(super) fn fire_modes(s: &Rc<JavaStatics>, u: &Value) -> Result<Option<Vec<String>>, Fail> {
    with_script_and_all(s, u, |_, i, _| {
        let v = script_complex(i, "firemodepossibilities")?;
        let modes = java::split_char(java::trim(v), '/').into_iter();
        Some(modes.map(str::to_string).collect())
    })
}

/// zombie.inventory.types.Literature
fn literature_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getLvlSkillTrained" => of!(ret_int, |_i, script| script_int(script, "lvlSkillTrained")),
        "getNumLevelsTrained" => of!(ret_int, |_i, script| script_int(script, "numLevelsTrained")),
        "getReadType" => text!("readType"),
        "getAlreadyReadPages" => |_, _, cf, n| {
            let v = literature(cf, n, |l| l.already_read_pages)?;
            ret_int(cf, v)
        },
        "setAlreadyReadPages" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            set_literature(cf, |l| {
                l.already_read_pages = v;
                Ok(())
            })
        },
        "canBeWrite" => |_, _, cf, n| {
            let v = literature(cf, n, |l| l.can_be_write)?;
            ret_bool(cf, v)
        },
        "getLockedBy" => |_, _, cf, n| {
            let v = literature(cf, n, |l| l.locked_by.clone())?;
            ret_str(cf, v.as_deref())
        },
        "setLockedBy" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            set_literature(cf, |l| {
                l.locked_by = v;
                Ok(())
            })
        },
        // Literature.addPage(Integer, String): at most 16384 characters
        "addPage" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (index, text) = (int_arg(cf, 1)?, string_arg_nn(cf, 2)?);
            let text: Vec<u16> = text.encode_utf16().take(16384).collect();
            let text = String::from_utf16_lossy(&text);
            set_literature(cf, |l| {
                let pages = l.custom_pages.get_or_insert_with(Vec::new);
                let at = usize::try_from(index - 1).unwrap_or(usize::MAX);
                let len = pages.len();
                match pages.get_mut(at) {
                    Some(p) => *p = text,
                    None if at == len => pages.push(text),
                    None => return Err(not_ported("addPage past the page after the last")),
                }
                Ok(())
            })
        },
        // Literature.seePage(Integer): page 1 is made empty where there is none
        "seePage" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let index = int_arg(cf, 1)?;
            let mut page = None;
            set_literature(cf, |l| {
                let pages = l.custom_pages.get_or_insert_with(|| vec![String::new()]);
                page = usize::try_from(index - 1)
                    .ok()
                    .and_then(|at| pages.get(at).cloned());
                Ok(())
            })?;
            ret_str(cf, page.as_deref())
        },
        "isEmptyPages" => |_, _, cf, n| {
            let v = literature(cf, n, |l| {
                l.custom_pages.iter().flatten().all(String::is_empty)
            })?;
            ret_bool(cf, v)
        },
        // Literature.getKnownRecipes(IsoGameCharacter): the learned ones the character knows
        "getKnownRecipes" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = super::timed_action::character_arg(cf, 1)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| match &i.kind {
                ItemKind::Literature(l) => {
                    super::item_tooltip::learned_recipes(i, l, script).ok_or_else(npe)
                }
                _ => Err(npe()),
            })??;
            let known = &p.player.borrow().character.known_recipes;
            let v = v.into_iter().filter(|r| known.contains(r)).collect();
            ret(cf, strings(v))
        },
        _ => return None,
    })
}

/// zombie.inventory.types.Food
fn food_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getMilkType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| match &i.kind {
                ItemKind::Food(f) => Ok(f.milk.as_ref().map(|m| m.1.clone())),
                _ => Err(npe()),
            })?;
            ret_str(cf, v.as_deref())
        },
        "getSpices" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| match &i.kind {
                ItemKind::Food(f) => Ok(f.spices.clone()),
                _ => Err(npe()),
            })?;
            ret(cf, v.map_or(Object::Nil, strings))
        },
        "isbDangerousUncooked" => {
            of!(ret_bool, |_i, script| script_bool(
                script,
                "dangerousUncooked"
            ))
        }
        "isBadCold" => of!(ret_bool, |_i, script| script_bool(script, "badCold")),
        "isGoodHot" => of!(ret_bool, |_i, script| script_bool(script, "goodHot")),
        // Food.isAnimalSkeleton: modData "skeleton" is the text "true"
        "isAnimalSkeleton" => {
            of!(ret_bool, |i, _script| mod_text_of(i, "skeleton")
                == Some("true"))
        }
        // Food.isSpice: its field, the script's `Spice`
        "isSpice" => of!(ret_bool, |_i, script| script_bool(script, "spice")),
        "setAge" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            set(cf, |i| match &mut i.kind {
                ItemKind::Food(f) => {
                    f.age = v;
                    Ok(())
                }
                _ => Err(npe()),
            })
        },
        _ => return None,
    })
}
