//! The parts of a weapon (scope, sling, recoil pad...): what the context menu lists, puts on and takes off, and the
//! bomb timer of a trap. An attached part is kept on the weapon as the save writes it; Lua gets it as a loose item.
use std::rc::Rc;

use super::container_items::{function_object, with_script_and_all};
use super::container_search::list_result;
use super::crafting::item_ops as ops;
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{
    int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg, want_args,
};
use super::exposed_player::{script_of, IsoPlayerObject};
use super::exposed_ui::{call_void, report_failure};
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::floor_items::with_factory;
use super::item_place::{loose_item, not_ported, read_item};
use super::new_game_player::client;
use crate::java_nio::ByteBuffer;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemFactory, ItemKind};
use crate::zombie::inventory::item_picker_roll::{
    has_tag, script_bool, script_complex, script_float, script_int, script_str,
};
use crate::zombie::inventory::types::hand_weapon::HandWeaponSave;
use crate::zombie::iso::chunk_save::WORLD_VERSION;
use crate::zombie::scripting::item::Item as ScriptItem;

type Value = Rc<dyn Userdata>;

fn weapon(i: &InventoryItem) -> Result<&HandWeaponSave, Fail> {
    match &i.kind {
        ItemKind::Weapon(w) => Ok(w),
        _ => Err(npe()),
    }
}

/// `InventoryItemFactory.CreateItem(short)` and `load`, as HandWeapon.load reads each part
fn read_part(factory: &dyn ItemFactory, bytes: &[u8]) -> Result<InventoryItem, String> {
    let mut b = ByteBuffer::wrap(bytes);
    let registry_id = b.get_short()?;
    let template = factory
        .load_create_item(registry_id)?
        .ok_or("java.lang.NullPointerException: weapon part item")?;
    b.get()?;
    let mut part = InventoryItem::new(registry_id, -1, template);
    part.load(&mut b, WORLD_VERSION, factory)?;
    Ok(part)
}

/// HandWeapon.getAllWeaponParts, each with its script's partType
pub(super) fn parts(
    s: &Rc<JavaStatics>,
    u: &Value,
) -> Result<Vec<(InventoryItem, Option<String>)>, Fail> {
    let (bytes, count) = read_item(u, |i| {
        let w = weapon(i)?;
        Ok((w.part_bytes.clone(), w.parts.len()))
    })?;
    if bytes.is_empty() && count == 0 {
        return Ok(Vec::new());
    }
    if bytes.len() != count {
        return Err(not_ported("a weapon part without its item"));
    }
    let made = with_factory(s, |factory| {
        bytes
            .iter()
            .map(|b| read_part(factory, b))
            .collect::<Result<Vec<_>, _>>()
    })?;
    let client = client(s)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    made.into_iter()
        .map(|part| {
            let script = script_of(&shared.scripts, &part).map_err(|e| not_ported(&e))?;
            let ty = script_str(script, "partType").map(str::to_string);
            Ok((part, ty))
        })
        .collect()
}

/// `attachments.get(partType)`: the last one put there
fn part_of_type(
    s: &Rc<JavaStatics>,
    u: &Value,
    ty: Option<&str>,
) -> Result<Option<InventoryItem>, Fail> {
    let found = parts(s, u)?.into_iter().rfind(|(_, t)| t.as_deref() == ty);
    Ok(found.map(|(part, _)| part))
}

fn part_type(s: &Rc<JavaStatics>, part: &Value) -> Result<Option<String>, Fail> {
    with_script_and_all(s, part, |_, i, _| {
        script_str(i, "partType").map(str::to_string)
    })
}

fn callback(s: &Rc<JavaStatics>, part: &Value, key: &str) -> Result<Option<String>, Fail> {
    with_script_and_all(s, part, |_, i, _| {
        script_str(i, key)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    })
}

/// LuaManager.caller.protectedCallBoolean: `aBoolean != null && aBoolean`
fn call_boolean(t: &mut KahluaThread, f: &Object, args: &[Object]) -> Result<bool, Fail> {
    let r = t.pcall_args(f, args).map_err(Fail::Lua)?;
    report_failure(&r);
    Ok(matches!(
        (r.first(), r.get(1)),
        (Some(Object::Boolean(true)), Some(Object::Boolean(true)))
    ))
}

/// zombie.inventory.types.WeaponPart.canAttach
fn can_attach(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    part: &Value,
    character: Object,
    to: &Value,
) -> Result<bool, Fail> {
    let (count, full_type) = read_item(to, |i| Ok((weapon(i)?.parts.len(), i.full_type.clone())))?;
    if count > 100 {
        return Ok(false);
    }
    // setMountOn keeps the types that have a script, in the part's module when they name none
    let mount_on = with_script_and_all(s, part, |_, i, _| {
        let types = script_complex(i, "mountOn").or_else(|| script_str(i, "mountOn"));
        let types = crate::java::split_char(types.unwrap_or_default(), ';');
        types
            .iter()
            .map(|v| crate::java::trim(v))
            .filter(|v| !v.is_empty())
            .map(|v| {
                if v.contains('.') {
                    v.to_string()
                } else {
                    format!("{}.{v}", i.module)
                }
            })
            .collect::<Vec<_>>()
    })?;
    let client = client(s)?;
    let mut known = mount_on.iter().filter(|v| client.find_item(v).is_some());
    let any = known.clone().next().is_some();
    if any && !known.any(|v| *v == full_type) {
        return Ok(false);
    }
    let Some(name) = callback(s, part, "canAttach")? else {
        return Ok(true);
    };
    match function_object(s, &name)? {
        None => {
            let ty = part_type(s, part)?;
            Ok(part_of_type(s, to, ty.as_deref())?.is_none())
        }
        Some(f) => {
            let args = [
                character,
                Object::Userdata(to.clone()),
                Object::Userdata(part.clone()),
            ];
            call_boolean(t, &f, &args)
        }
    }
}

/// zombie.inventory.types.WeaponPart.canDetach
fn can_detach(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    part: &Value,
    character: Object,
    from: &Value,
) -> Result<bool, Fail> {
    let Some(name) = callback(s, part, "canDetach")? else {
        return Ok(true);
    };
    match function_object(s, &name)? {
        None => {
            let ty = part_type(s, part)?;
            let id = read_item(part, |i| Ok(i.id))?;
            Ok(part_of_type(s, from, ty.as_deref())?.is_some_and(|p| p.id == id))
        }
        Some(f) => {
            let args = [
                character,
                Object::Userdata(from.clone()),
                Object::Userdata(part.clone()),
            ];
            call_boolean(t, &f, &args)
        }
    }
}

/// What a part adds to its weapon: Item.InstanceItem's `*Modifier` of the script
struct Modifiers {
    max_range: f32,
    clip_size: i32,
    reload_time: i32,
    recoil_delay: f32,
    aiming_time: i32,
    hit_chance: i32,
    damage: f32,
}

impl Modifiers {
    fn of(i: &ScriptItem) -> Self {
        Modifiers {
            max_range: script_float(i, "maxRangeModifier"),
            clip_size: script_int(i, "clipSizeModifier"),
            reload_time: script_int(i, "reloadTimeModifier"),
            recoil_delay: script_float(i, "recoilDelayModifier"),
            aiming_time: script_int(i, "aimingTimeModifier"),
            hit_chance: script_int(i, "hitChanceModifier"),
            damage: script_float(i, "damageModifier"),
        }
    }

    /// attachWeaponPart's `doChange` (`sign` 1; the clip size stays) and detachWeaponPart's (`sign` -1). NOT PORTED:
    /// `projectileSpread`, which no save holds and the port reads from the weapon's script.
    fn apply(&self, w: &mut HandWeaponSave, sign: i32) {
        let by = sign as f32;
        w.max_range += by * self.max_range;
        if sign < 0 {
            w.clip_size -= self.clip_size;
        }
        w.reload_time += sign * self.reload_time;
        w.recoil_delay = (w.recoil_delay as f32 + by * self.recoil_delay) as i32;
        w.aiming_time += sign * self.aiming_time;
        w.hit_chance += sign * self.hit_chance;
        w.min_damage += by * self.damage;
        // getMaxDamage scales with the sharpness, which no weapon that takes parts has
        w.max_damage += by * self.damage;
    }
}

fn write_weapon<R>(u: &Value, f: impl FnOnce(&mut HandWeaponSave) -> R) -> Result<R, Fail> {
    ops::write(u, |i| match &mut i.kind {
        ItemKind::Weapon(w) => Ok(f(w)),
        _ => Err(npe()),
    })?
}

/// WeaponPart.onAttach and onDetach
fn on_change(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    key: &str,
    character: Object,
    u: &Value,
    part: &Value,
) -> Result<(), Fail> {
    let Some(name) = callback(s, part, key)? else {
        return Ok(());
    };
    let Some(f) = function_object(s, &name)? else {
        return Ok(());
    };
    let args = [
        character,
        Object::Userdata(u.clone()),
        Object::Userdata(part.clone()),
    ];
    call_void(t, &f, &args)
}

/// zombie.inventory.types.HandWeapon.detachWeaponPart(IsoGameCharacter, WeaponPart, boolean doChange). A part is known
/// by its id, since each reading of the weapon makes a new value of it.
fn detach(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    u: &Value,
    character: Object,
    part: &Value,
    do_change: bool,
) -> Result<(), Fail> {
    let id = read_item(part, |i| Ok(i.id))?;
    let ty = part_type(s, part)?;
    let list = parts(s, u)?;
    let Some(at) = list.iter().rposition(|(_, t)| *t == ty) else {
        return Ok(());
    };
    if list[at].0.id != id {
        return Ok(());
    }
    write_weapon(u, |w| {
        w.parts.remove(at);
        w.part_bytes.remove(at);
    })?;
    if do_change {
        let m = with_script_and_all(s, part, |_, i, _| Modifiers::of(i))?;
        write_weapon(u, |w| m.apply(w, -1))?;
        on_change(s, t, "onDetach", character, u, part)?;
    }
    Ok(())
}

/// zombie.inventory.types.HandWeapon.attachWeaponPart(IsoGameCharacter, WeaponPart, boolean doChange). NOT PORTED:
/// `activeLight` and `activeSight`, the first optic and the first torch among the parts.
fn attach(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    u: &Value,
    character: Object,
    part: &Value,
    do_change: bool,
) -> Result<(), Fail> {
    let ty = part_type(s, part)?;
    if let Some(old) = part_of_type(s, u, ty.as_deref())? {
        detach(s, t, u, character.clone(), &loose_item(old)?, do_change)?;
    }
    // setWeaponPart: nothing for a part without a type
    if ty.is_some_and(|v| !v.is_empty()) {
        let item = read_item(part, |i| Ok(i.clone()))?;
        let bytes = with_factory(s, |factory| item.save_changed(factory))?;
        let body = bytes.get(4..).ok_or_else(npe)?.to_vec();
        write_weapon(u, |w| {
            w.parts.push(item.full_type);
            w.part_bytes.push(body);
        })?;
    }
    if do_change {
        let m = with_script_and_all(s, part, |_, i, _| Modifiers::of(i))?;
        write_weapon(u, |w| m.apply(w, 1))?;
        on_change(s, t, "onAttach", character, u, part)?;
    }
    Ok(())
}

/// The arguments of attach and detach: `(part[, doChange])` or `(character, part[, doChange])`
fn change_args(cf: &FrameRef, n: i32) -> Result<(Object, Option<Value>, bool), Fail> {
    let is_part = |i: i32| match cf.get(i) {
        Object::Userdata(u) => u.class().name.starts_with("zombie.inventory."),
        _ => false,
    };
    let at = if is_part(1) { 1 } else { 2 };
    let character = if at == 2 { cf.get(1) } else { Object::Nil };
    let part = match cf.get(at) {
        Object::Nil => None,
        _ => Some(item_arg(cf, at)?),
    };
    let do_change = match cf.get(at + 1) {
        Object::Boolean(b) if n > at + 1 => b,
        _ => true,
    };
    Ok((character, part, do_change))
}

fn loose_or_nil(cf: &FrameRef, part: Option<InventoryItem>) -> Ret {
    let v = part.map(loose_item).transpose()?;
    ret(cf, v.map_or(Object::Nil, Object::Userdata))
}

/// The methods of WeaponPart and HandWeapon. `class` is the simple class name.
pub(super) fn item_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        "WeaponPart" => part_method(name),
        "HandWeapon" => weapon_method(name),
        _ => None,
    }
}

macro_rules! modifier {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| $f(i))?;
            $ret(cf, v)
        }
    };
}

fn part_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getPartType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = part_type(s, &item_arg(cf, 0)?)?;
            ret_str(cf, v.as_deref())
        },
        "canAttach" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let part = item_arg(cf, 0)?;
            let b = match cf.get(2) {
                Object::Nil => false,
                _ => can_attach(s, t, &part, cf.get(1), &item_arg(cf, 2)?)?,
            };
            ret_bool(cf, b)
        },
        "canDetach" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let (part, from) = (item_arg(cf, 0)?, item_arg(cf, 2)?);
            let b = can_detach(s, t, &part, cf.get(1), &from)?;
            ret_bool(cf, b)
        },
        "getMaxRange" => modifier!(ret_float, |i| script_float(i, "maxRangeModifier")),
        "getClipSize" => modifier!(ret_int, |i| script_int(i, "clipSizeModifier")),
        "getReloadTime" => modifier!(ret_int, |i| script_int(i, "reloadTimeModifier")),
        "getRecoilDelay" => modifier!(ret_float, |i| script_float(i, "recoilDelayModifier")),
        "getAimingTime" => modifier!(ret_int, |i| script_int(i, "aimingTimeModifier")),
        "getHitChance" => modifier!(ret_int, |i| script_int(i, "hitChanceModifier")),
        "getDamage" => modifier!(ret_float, |i| script_float(i, "damageModifier")),
        _ => return None,
    })
}

/// A value of the receiver's HandWeapon part.
macro_rules! own {
    ($ret:ident, $f:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| Ok($f(weapon(i)?)))?;
            $ret(cf, v)
        }
    };
}

fn weapon_method(name: &str) -> Option<Imp> {
    Some(match name {
        // HandWeapon.getWeaponPart(WeaponPart) and getWeaponPart(String)
        "getWeaponPart" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let ty = match cf.get(1) {
                Object::Userdata(_) => part_type(s, &item_arg(cf, 1)?)?,
                _ => string_arg(cf, 1)?,
            };
            loose_or_nil(cf, part_of_type(s, &item_arg(cf, 0)?, ty.as_deref())?)
        },
        // HandWeapon.getAllWeaponParts(), a new list
        "getAllWeaponParts" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let list = parts(s, &item_arg(cf, 0)?)?;
            let list = list.into_iter().map(|(p, _)| loose_item(p));
            let list = list.map(|p| p.map(Object::Userdata));
            ret(cf, list_result(list.collect::<Result<_, _>>()?))
        },
        "getDetachableWeaponParts" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = item_arg(cf, 0)?;
            let mut out = Vec::new();
            for (part, _) in parts(s, &u)? {
                let part = loose_item(part)?;
                if can_detach(s, t, &part, cf.get(1), &u)? {
                    out.push(Object::Userdata(part));
                }
            }
            ret(cf, list_result(out))
        },
        "attachWeaponPart" => |s, t, cf, n| {
            let u = item_arg(cf, 0)?;
            let (character, part, do_change) = change_args(cf, n)?;
            if let Some(part) = part {
                attach(s, t, &u, character, &part, do_change)?;
            }
            Ok(0)
        },
        "detachWeaponPart" => |s, t, cf, n| {
            let u = item_arg(cf, 0)?;
            if let Object::String(_) = cf.get(1) {
                let ty = string_arg(cf, 1)?;
                if let Some(part) = part_of_type(s, &u, ty.as_deref())? {
                    detach(s, t, &u, Object::Nil, &loose_item(part)?, true)?;
                }
                return Ok(0);
            }
            let (character, part, do_change) = change_args(cf, n)?;
            if let Some(part) = part {
                detach(s, t, &u, character, &part, do_change)?;
            }
            Ok(0)
        },
        "getClipSize" => own!(ret_int, |w: &HandWeaponSave| w.clip_size),
        "getReloadTime" => own!(ret_int, |w: &HandWeaponSave| w.reload_time),
        "getAimingTime" => own!(ret_int, |w: &HandWeaponSave| w.aiming_time),
        "getHitChance" => own!(ret_int, |w: &HandWeaponSave| w.hit_chance),
        "getExplosionTimer" => own!(ret_int, |w: &HandWeaponSave| w.explosion_timer),
        "setExplosionTimer" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            write_weapon(&item_arg(cf, 0)?, |w| w.explosion_timer = v)?;
            Ok(0)
        },
        "getSensorRange" => modifier!(ret_int, |i| script_int(i, "sensorRange")),
        "canBePlaced" => modifier!(ret_bool, |i| script_bool(i, "canBePlaced")),
        _ => return None,
    })
}

/// zombie.scripting.logic.ItemCodeOnTest.hasScrewdriver(IsoGameCharacter, HandWeapon, WeaponPart): false when any
/// screwdriver of the inventory itself is broken, true otherwise (without one, too)
pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    if (class, name) != ("zombie.scripting.logic.ItemCodeOnTest", "hasScrewdriver") {
        return None;
    }
    Some(|s, _, cf, n| {
        want_args(n, false, 3)?;
        let Object::Userdata(u) = cf.get(0) else {
            return ret_bool(cf, true);
        };
        let p = u
            .as_any()
            .downcast_ref::<IsoPlayerObject>()
            .ok_or_else(npe)?;
        let client = client(s)?;
        let shared = client.shared.get().ok_or_else(npe)?;
        let player = p.player.borrow();
        for item in &player.character.inventory.items {
            let script = script_of(&shared.scripts, item).map_err(|e| not_ported(&e))?;
            if has_tag(script, "base:screwdriver") && item.broken.unwrap_or(false) {
                return ret_bool(cf, false);
            }
        }
        ret_bool(cf, true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// attach then detach of a part gives the weapon back, but for the clip size, which only detaching changes
    #[test]
    fn modifiers_round_trip() {
        let m = Modifiers {
            max_range: 2.0,
            clip_size: 1,
            reload_time: -5,
            recoil_delay: -2.5,
            aiming_time: 3,
            hit_chance: 4,
            damage: 0.5,
        };
        let mut w = HandWeaponSave {
            max_range: 1.0,
            min_range_ranged: 0.0,
            clip_size: 0,
            min_damage: 0.4,
            max_damage: 1.5,
            recoil_delay: 20,
            aiming_time: 0,
            reload_time: 0,
            hit_chance: 0,
            min_angle: 0.5,
            parts: Vec::new(),
            part_bytes: Vec::new(),
            fire_mode: None,
            cyclic_rate_multiplier: None,
            explosion_timer: 0,
            max_angle: 1.0,
            blood_level: 0.0,
            contains_clip: false,
            round_chambered: false,
            is_jammed: false,
            spent_round_chambered: false,
            spent_round_count: 0,
            weapon_sprite: None,
            min_sight_range: None,
            max_sight_range: None,
        };
        let before = w.clone();
        m.apply(&mut w, 1);
        assert_eq!(w.recoil_delay, 17, "(int) (20 - 2.5)");
        assert_eq!(w.clip_size, before.clip_size);
        m.apply(&mut w, -1);
        assert_eq!(w.recoil_delay, 19, "(int) (17 + 2.5)");
        assert_eq!(w.clip_size, before.clip_size - 1);
        assert_eq!(w.hit_chance, before.hit_chance);
    }
}
