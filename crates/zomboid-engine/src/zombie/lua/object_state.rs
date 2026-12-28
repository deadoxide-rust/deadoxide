//! What the scripts set and take on the objects of a square: the health of doors, windows and composters, a door forced
//! open (ISForceOpen...), the fuel of barbecues and fireplaces, the bulb of a lamp, the rope of sheets on a window.
//!
//! Many of the originals only call other methods of the same objects; those go through `method`, the way a script
//! would call them, so that there is one port of each.
use std::rc::Rc;

use super::building::{add_object, change, save, thumpable};
use super::crafting::item_ops;
use super::exposed_doors::{
    as_player, beyond, map_object, north_of, object_at, on, player_arg, receiver, set_door,
    toggle_curtain_silent, At,
};
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_int, ret_str, string_arg, want_args,
};
use super::exposed_player::{
    has_trait, square_object, with_tables, IsoPlayerObject, MapObjectObject,
};
use super::exposed_sprites::with_sprites;
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::item_place::{hand, item_of, loose_item, not_ported, read_item, remove_from_hands};
use super::new_game_player::{client, create_item, perk_level};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Throwable, Userdata};
use crate::zombie::inventory::item_picker_roll::script_int;
use crate::zombie::iso::chunk_save::{ClassSave, LightSwitchSave};
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;

type Held = Rc<dyn Userdata>;
type Js = Rc<JavaStatics>;

/// `u.name(args)`, as a script calls it
pub(super) fn method(
    s: &Js,
    t: &mut KahluaThread,
    u: &Held,
    name: &str,
    args: &[Object],
) -> Result<Object, Fail> {
    let _ = s;
    let this = Object::Userdata(u.clone());
    let f = t.tableget(&this, &Object::str(name)).map_err(Fail::Lua)?;
    let args: Vec<_> = std::iter::once(this).chain(args.iter().cloned()).collect();
    let r = t.pcall_args(&f, &args).map_err(Fail::Lua)?;
    if matches!(r.first(), Some(Object::Boolean(true))) {
        return Ok(r.get(1).cloned().unwrap_or(Object::Nil));
    }
    let why = r.get(1).map(Object::java_to_string).unwrap_or_default();
    Err(Fail::Lua(Throwable::runtime(why)))
}

/// `Rand.Next(int)`
fn rand(s: &Js, max: i32) -> Result<i32, Fail> {
    Ok(client(s)?.rand_standard.borrow_mut().next(max))
}

fn held(v: Object) -> Option<Held> {
    match v {
        Object::Userdata(u) => Some(u),
        _ => None,
    }
}

fn give(cf: &FrameRef, item: Option<Held>) -> Ret {
    ret(cf, item.map_or(Object::Nil, Object::Userdata))
}

/// The class fields a save holds of the object; made from `fresh` for one that was never saved
pub(super) fn class_mut(o: &mut IsoObject, fresh: impl FnOnce() -> ClassSave) -> &mut ClassSave {
    let class = &mut save(o).class;
    if matches!(class, ClassSave::None) {
        *class = fresh();
    }
    class
}

// ---- health ----

/// The health and the maximum of a door that was never saved: the constructor of zombie.iso.objects.IsoDoor
pub(super) fn new_door_health(s: &JavaStatics, o: &MapObjectObject) -> Result<i32, Fail> {
    on(s, o, |_, o, _, t| {
        let ObjectKind::IsoDoor(d) = &o.kind else {
            return Err(npe());
        };
        let closed = d.closed_sprite.map(|r| t.sprites.sprite(r));
        if let Some(name) = o.sprite.and_then(|r| t.sprites.sprite(r).name.as_ref()) {
            if name.contains("fences") {
                return Ok(100);
            }
        }
        let forced = closed.is_some_and(|c| c.properties.has_str(&t.alias, "forceLocked"));
        Ok(if forced { 2000 } else { 500 })
    })
}

pub(super) fn new_door(health: i32) -> ClassSave {
    ClassSave::Door {
        health,
        max_health: health,
        key_id: -1,
        has_curtain: false,
        curtain_open: false,
        curtain_inside: false,
    }
}

/// `health` and `maxHealth` of a door, a window, a composter or an IsoThumpable
fn health(s: &JavaStatics, o: &MapObjectObject) -> Result<(i32, i32), Fail> {
    let known = on(s, o, |_, o, _, _| {
        Ok(match (&o.kind, o.save.as_ref().map(|v| &v.class)) {
            (ObjectKind::IsoThumpable(t), _) => Some((t.health, t.max_health)),
            (ObjectKind::IsoWindow(w), _) => Some((w.health, w.max_health)),
            (
                _,
                Some(
                    ClassSave::Door {
                        health, max_health, ..
                    }
                    | ClassSave::Compost {
                        health, max_health, ..
                    },
                ),
            ) => Some((*health, *max_health)),
            // IsoCompost: 100, 100
            (ObjectKind::IsoCompost, _) => Some((100, 100)),
            _ => None,
        })
    })?;
    match known {
        Some(v) => Ok(v),
        None => new_door_health(s, o).map(|h| (h, h)),
    }
}

fn set_health(s: &JavaStatics, o: &MapObjectObject, v: i32, max: Option<i32>) -> Result<(), Fail> {
    let (_, old_max) = health(s, o)?;
    let max = max.unwrap_or(old_max);
    let door = on(s, o, |_, o, _, _| {
        Ok(matches!(o.kind, ObjectKind::IsoDoor(_)))
    })?;
    let fresh = if door { new_door_health(s, o)? } else { 0 };
    change(s, o, |o| {
        match &mut o.kind {
            ObjectKind::IsoThumpable(t) => {
                (t.health, t.max_health) = (v, max);
                return Ok(());
            }
            ObjectKind::IsoWindow(w) => {
                (w.health, w.max_health) = (v, max);
                if let Some(ClassSave::Window { health, max_health }) =
                    o.save.as_mut().map(|s| &mut s.class)
                {
                    (*health, *max_health) = (v, max);
                }
                return Ok(());
            }
            _ => {}
        }
        let make = || if door { new_door(fresh) } else { new_compost() };
        match class_mut(o, make) {
            ClassSave::Door {
                health, max_health, ..
            }
            | ClassSave::Compost {
                health, max_health, ..
            } => (*health, *max_health) = (v, max),
            _ => return Err(npe()),
        }
        Ok(())
    })
}

fn new_compost() -> ClassSave {
    ClassSave::Compost {
        compost: 0.0,
        last_updated: -1.0,
        health: 100,
        max_health: 100,
    }
}

fn health_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getHealth" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = health(s, map_object(&receiver(cf)?)?)?.0;
            ret_int(cf, v)
        },
        "getMaxHealth" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = health(s, map_object(&receiver(cf)?)?)?.1;
            ret_int(cf, v)
        },
        "setHealth" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            set_health(s, map_object(&receiver(cf)?)?, int_arg(cf, 1)?, None)?;
            Ok(0)
        },
        "setMaxHealth" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            set_health(s, o, health(s, o)?.0, Some(int_arg(cf, 1)?))?;
            Ok(0)
        },
        _ => return None,
    })
}

// ---- doors ----

/// zombie.iso.objects.IsoDoor.getSoundPrefix: the closed sprite's DoorSound
fn sound_prefix(s: &JavaStatics, o: &MapObjectObject) -> Result<String, Fail> {
    on(s, o, |_, o, _, t| {
        let closed = match &o.kind {
            ObjectKind::IsoDoor(d) => d.closed_sprite,
            ObjectKind::IsoThumpable(v) => v.closed_sprite,
            _ => None,
        };
        let v = closed.and_then(|r| t.sprites.sprite(r).properties.get(&t.alias, "DoorSound"));
        Ok(v.unwrap_or("WoodDoor").to_owned())
    })
}

/// The end of zombie.iso.objects.IsoDoor.getThumpSound and IsoThumpable.getThumpSound: the sound of a sound prefix
/// (None: "WoodDoor"), None for one that has none
pub(super) fn door_thump_sound(prefix: Option<&str>) -> Option<&'static str> {
    Some(match prefix? {
        "MetalGate" => "ZombieThumpChainlinkFence",
        "MetalPoleGate" | "MetalPoleGateDouble" => "ZombieThumpMetalPoleFence",
        "GarageDoor" => "ZombieThumpGarageDoor",
        "MetalDoor" | "PrisonMetalDoor" => "ZombieThumpMetal",
        "SlidingGlassDoor" => "ZombieThumpWindow",
        _ => return None,
    })
}

/// `owner.getEmitter().playSound(name, this)`
fn play(s: &Js, p: &IsoPlayerObject, name: String) -> Result<(), Fail> {
    super::timed_action::play_sound(s, p, name).map(drop)
}

fn world_sound(s: &Js, t: &mut KahluaThread, at: At, source: Object) -> Result<(), Fail> {
    super::fishing::world_sound(s, t, at, (20, 20), source)
}

fn is_garage_door(s: &JavaStatics, o: &MapObjectObject) -> Result<bool, Fail> {
    Ok(o.property(s, "GarageDoor")?.is_some())
}

fn on_container_update(s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
    s.events
        .trigger_event("OnContainerUpdate", &s.env()?, t, &[])?;
    Ok(())
}

/// `square.AddWorldInventoryItem(item, x, y, 0)`
fn on_floor(s: &Js, at: At, item: &Held, (x, y): (f32, f32)) -> Result<(), Fail> {
    let q = square_object(&s.state, at.0, at.1, at.2);
    super::floor_items::add_world_inventory_item(s, &q, item, (x, y, 0.0))
}

fn new_on_floor(s: &Js, t: &mut KahluaThread, at: At, kind: &str) -> Result<(), Fail> {
    match create_item(s, t, kind)? {
        Some(i) => on_floor(s, at, &loose_item(i)?, (0.0, 0.0)),
        None => Ok(()),
    }
}

/// `square.AddWorldInventoryItem(CreateItem(kind), Rand.Next(0, 0.5), Rand.Next(0, 0.5), 0)`
fn dropped(s: &Js, t: &mut KahluaThread, at: At, kind: &str) -> Result<(), Fail> {
    let Some(item) = create_item(s, t, kind)? else {
        return Ok(());
    };
    let (x, y) = {
        let c = client(s)?;
        let mut r = c.rand_standard.borrow_mut();
        let x = r.next_float(0.0, 0.5);
        (x, r.next_float(0.0, 0.5))
    };
    on_floor(s, at, &loose_item(item)?, (x, y))
}

/// zombie.iso.IsoObject.addItemsFromProperties
fn add_items_from_properties(
    s: &Js,
    t: &mut KahluaThread,
    at: At,
    materials: &[String],
) -> Result<(), Fail> {
    let made_of = |m: &str| materials.iter().any(|v| v == m);
    if made_of("Wood") {
        dropped(s, t, at, "Base.UnusableWood")?;
        if item_ops::next_bool(s, 5)? {
            dropped(s, t, at, "Base.UnusableWood")?;
        }
    }
    for (material, chance, item) in [
        ("MetalBars", 2, "Base.MetalBar"),
        ("MetalPlates", 2, "Base.SheetMetal"),
        ("MetalPipe", 2, "Base.MetalPipe"),
        ("MetalWire", 3, "Base.Wire"),
        ("Nails", 2, "Base.Nails"),
        ("Screws", 2, "Base.Screws"),
    ] {
        if made_of(material) && item_ops::next_bool(s, chance)? {
            dropped(s, t, at, item)?;
        }
    }
    Ok(())
}

/// `square.transmitRemoveItemFromSquare(this)`
fn off_square(s: &Js, t: &mut KahluaThread, u: &Held) -> Result<(), Fail> {
    let (x, y, z) = map_object(u)?.at;
    let q = square_object(&s.state, x, y, z);
    super::floor_items::transmit_remove_from(s, t, &q, u).map(drop)
}

/// zombie.iso.objects.IsoDoor.destroy() and zombie.iso.objects.IsoThumpable.destroy()
fn destroy(s: &Js, t: &mut KahluaThread, u: &Held) -> Result<(), Fail> {
    let o = map_object(u)?;
    let door = on(s, o, |_, o, _, _| {
        Ok(matches!(o.kind, ObjectKind::IsoDoor(_)))
    })?;
    if !door {
        return method(s, t, u, "destroy", &[]).map(drop);
    }
    if is_garage_door(s, o)? {
        return off_square(s, t, u);
    }
    let at = o.at;
    let mut materials = Vec::new();
    for m in ["Material", "Material2", "Material3"] {
        materials.extend(o.property(s, m)?.filter(|v| !v.is_empty()));
    }
    if materials.is_empty() {
        for _ in 0..rand(s, 2)? + 1 {
            new_on_floor(s, t, at, "Base.Plank")?;
        }
    } else {
        add_items_from_properties(s, t, at, &materials)?;
    }
    let knob = loose_item(create_item(s, t, "Base.Doorknob")?.ok_or_else(npe)?)?;
    let key = method(s, t, u, "checkKeyId", &[])?;
    method(s, t, &knob, "setKeyId", &[key])?;
    on_floor(s, at, &knob, (0.0, 0.0))?;
    for _ in 0..rand(s, 3)? {
        new_on_floor(s, t, at, "Base.Hinge")?;
    }
    if held(method(s, t, u, "HasCurtains", &[])?).is_some() {
        new_on_floor(s, t, at, "Base.Sheet")?;
    }
    off_square(s, t, u)
}

/// A static method of zombie.iso.objects.IsoDoor that finds the other parts of a double or a garage door
fn part(s: &Js, t: &mut KahluaThread, name: &str, args: &[Object]) -> Result<Object, Fail> {
    let env = Object::Table(s.env()?);
    let class = t
        .tableget(&env, &Object::str("IsoDoor"))
        .map_err(Fail::Lua)?;
    let f = t.tableget(&class, &Object::str(name)).map_err(Fail::Lua)?;
    super::building::call_object(t, &f, args)
}

fn number(o: &Object) -> i32 {
    match o {
        Object::Number(v) => *v as i32,
        _ => -1,
    }
}

/// zombie.iso.objects.IsoDoor.destroyDoubleDoor, destroyGarageDoor
fn destroy_all_parts(s: &Js, t: &mut KahluaThread, u: &Held) -> Result<bool, Fail> {
    let this = Object::Userdata(u.clone());
    let index = part(s, t, "getDoubleDoorIndex", std::slice::from_ref(&this))?;
    let index = number(&index);
    if index != -1 {
        if index == 1 || index == 4 {
            let other = Object::Number(if index == 1 { 2.0 } else { 3.0 });
            let other = part(s, t, "getDoubleDoorObject", &[this, other])?;
            if let Some(other) = held(other) {
                destroy(s, t, &other)?;
            }
        }
        destroy(s, t, u)?;
        on_container_update(s, t)?;
        return Ok(true);
    }
    let index = part(s, t, "getGarageDoorIndex", std::slice::from_ref(&this))?;
    if number(&index) == -1 {
        return Ok(false);
    }
    for step in ["getGarageDoorPrev", "getGarageDoorNext"] {
        let mut next = held(part(s, t, step, std::slice::from_ref(&this))?);
        while let Some(o) = next {
            next = held(part(s, t, step, &[Object::Userdata(o.clone())])?);
            destroy(s, t, &o)?;
        }
    }
    destroy(s, t, u)?;
    on_container_update(s, t)?;
    Ok(true)
}

/// zombie.iso.objects.IsoDoor.Damage(amount, owner), with damageCheck and destroy(owner); of an IsoThumpable
/// Damage(amount) and the check that follows it. A closed sprite without DoorSound breaks as WoodDoor.
fn damage(
    s: &Js,
    t: &mut KahluaThread,
    u: &Held,
    amount: i32,
    p: &Rc<IsoPlayerObject>,
) -> Result<(), Fail> {
    let o = map_object(u)?;
    let thump = on(s, o, |_, o, _, _| {
        Ok(match &o.kind {
            ObjectKind::IsoThumpable(v) => Some(v.is_thumpable),
            _ => None,
        })
    })?;
    if thump != Some(false) || is_barricaded(s, t, u)? {
        set_health(s, o, health(s, o)?.0 - amount, None)?;
    }
    if health(s, o)?.0 > 0 {
        return Ok(());
    }
    if thump.is_some() {
        if !destroy_all_parts(s, t, u)? {
            destroy(s, t, u)?;
        }
        return Ok(());
    }
    play(s, p, sound_prefix(s, o)? + "Break")?;
    let source: Held = p.clone();
    world_sound(s, t, o.at, Object::Userdata(source))?;
    if !destroy_all_parts(s, t, u)? {
        on_container_update(s, t)?;
        destroy(s, t, u)?;
    }
    Ok(())
}

fn is_barricaded(s: &Js, t: &mut KahluaThread, u: &Held) -> Result<bool, Fail> {
    Ok(matches!(
        method(s, t, u, "isBarricaded", &[])?,
        Object::Boolean(true)
    ))
}

/// The owner every force-open method casts to: an IsoPlayer
fn forcing(cf: &FrameRef) -> Result<Rc<IsoPlayerObject>, Fail> {
    let p = player_arg(cf, 1)?.ok_or_else(npe)?;
    let p = as_player(&p)?;
    p.inventory.owner.upgrade().ok_or_else(npe)
}

/// `if (Rand.Next(100) < 50.0F - Maintenance * 3.0F) crowbar.reduceCondition()`
fn wear_crowbar(
    s: &Js,
    t: &mut KahluaThread,
    p: &IsoPlayerObject,
    crowbar: &Held,
) -> Result<(), Fail> {
    let luck = 50.0f32 - perk_level(p, "Maintenance") as f32 * 3.0;
    if (rand(s, 100)? as f32) < luck {
        let condition = item_ops::conditions(crowbar)?.0 - 1;
        item_ops::set_condition(s, t, crowbar, condition, true)?;
    }
    Ok(())
}

fn weapon_in_hand(p: &Rc<IsoPlayerObject>) -> Result<Option<Held>, Fail> {
    let Some(u) = hand(p, true)? else {
        return Ok(None);
    };
    let weapon = read_item(&u, |i| {
        Ok(matches!(
            i.item_type,
            crate::zombie::inventory::inventory_item::ItemType::Weapon
        ))
    })?;
    Ok(weapon.then_some(u))
}

/// zombie.inventory.types.HandWeapon.getDoorDamage
fn door_damage(s: &Js, u: &Held) -> Result<i32, Fail> {
    let damage = item_ops::script(s, u, |_, i| script_int(i, "doorDamage"))?;
    if damage < 1 {
        return Ok(0);
    }
    let multiplier = match item_ops::sharpness_attribute(u)? {
        Some(v) => (v + 1.0f32) / 2.0f32,
        None => 1.0,
    };
    Ok(((damage as f32 * multiplier) as i32).max(1))
}

/// zombie.iso.objects.IsoDoor.getBaseForceOpenChance
fn door_force_chance(
    s: &Js,
    t: &mut KahluaThread,
    u: &Held,
    p: &IsoPlayerObject,
) -> Result<i32, Fail> {
    let burglar = if has_trait(p, &["base:burglar"]) {
        20
    } else {
        0
    };
    let o = map_object(u)?;
    if is_garage_door(s, o)? {
        return Ok(-30 + burglar);
    }
    if let Some(script) = held(method(s, t, u, "getEntityScript", &[])?) {
        let name = method(s, t, &script, "getName", &[])?.java_to_string();
        match name.as_str() {
            "WoodenDoorLvl1" => return Ok(30 + burglar),
            "WoodenDoorLvl2" | "MetalDoorLvl1" => return Ok(15 + burglar),
            "MetalDoorLvl2" | "MetalPoleFenceGate" | "DoubleFenceGate" => return Ok(-15 + burglar),
            _ => {}
        }
    }
    let metal = o
        .property(s, "DoorSound")?
        .is_some_and(|v| v.contains("Metal"));
    Ok(if metal { -30 + burglar } else { 0 })
}

/// What IsoDoor and the door of an IsoThumpable share: zombie.iso.objects.IForceableDoor
fn forced_method(class: &str, name: &str) -> Option<Imp> {
    Some(match name {
        // IForceableDoor.getBaseForceOpenChance: 0, which IsoThumpable keeps
        "getBaseForceOpenChance" if class == "IsoThumpable" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            receiver(cf)?;
            ret_int(cf, 0)
        },
        "getBaseForceOpenChance" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let v = door_force_chance(s, t, &receiver(cf)?, &*forcing(cf)?)?;
            ret_int(cf, v)
        },
        "forceOpen" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            forcing(cf)?;
            let o = map_object(&u)?;
            let open = on(s, o, |_, o, _, _| {
                Ok(match &o.kind {
                    ObjectKind::IsoDoor(d) => d.open,
                    ObjectKind::IsoThumpable(v) => v.open,
                    _ => return Err(npe()),
                })
            })?;
            unlock(s, o)?;
            if !open {
                method(s, t, &u, "ToggleDoor", &[cf.get(1)])?;
            }
            Ok(0)
        },
        "failForceOpen" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let p = forcing(cf)?;
            let sound = method(s, t, &u, "getBreakSound", &[])?.java_to_string();
            play(s, &p, sound)?;
            if let Some(crowbar) = weapon_in_hand(&p)? {
                damage(s, t, &u, door_damage(s, &crowbar)?, &p)?;
                wear_crowbar(s, t, &p, &crowbar)?;
            }
            Ok(0)
        },
        "forceStruggleDamage" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let p = forcing(cf)?;
            if !has_trait(&p, &["base:burglar"]) || rand(s, 100)? < 50 {
                damage(s, t, &u, 1, &p)?;
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// `setIsLocked(false); setLockedByKey(false)`
fn unlock(s: &JavaStatics, o: &MapObjectObject) -> Result<(), Fail> {
    let door = on(s, o, |_, o, _, _| {
        Ok(matches!(o.kind, ObjectKind::IsoDoor(_)))
    })?;
    if door {
        return set_door(s, o, |d| (d.locked, d.locked_by_key) = (false, false)).map(drop);
    }
    change(s, o, |o| {
        let v = thumpable(o)?;
        (v.locked, v.locked_by_key) = (false, false);
        Ok(())
    })
}

fn door_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getBreakSound" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = sound_prefix(s, map_object(&receiver(cf)?)?)? + "Break";
            ret_str(cf, Some(&v))
        },
        "toggleCurtain" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            toggle_curtain_silent(s, map_object(&receiver(cf)?)?)?;
            Ok(0)
        },
        _ => return None,
    })
}

// ---- IsoThumpable ----

fn thumpable_method(name: &str) -> Option<Imp> {
    macro_rules! ask {
        ($field:ident) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let v = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| match &o.kind {
                    ObjectKind::IsoThumpable(v) => Ok(v.$field),
                    _ => Err(npe()),
                })?;
                ret_bool(cf, v)
            }
        };
    }
    Some(match name {
        "haveFuel" => ask!(have_fuel),
        "isLightSourceOn" => ask!(light_source_on),
        "canBePlastered" => ask!(can_be_plastered),
        "isPaintable" => ask!(paintable),
        "getCanBarricade" => ask!(can_barricade),
        // setLockedByKey(lockedByKey[, doSync]): the lock goes with it
        "setLockedByKey" => |s, _, cf, n| {
            if n != 3 {
                want_args(n, true, 1)?;
            }
            let b = bool_arg(cf, 1)?;
            change(s, map_object(&receiver(cf)?)?, |o| {
                let v = thumpable(o)?;
                (v.locked, v.locked_by_key) = (b, b);
                Ok(())
            })?;
            Ok(0)
        },
        "insertNewFuel" => insert_new_fuel,
        _ => return None,
    })
}

/// zombie.iso.objects.IsoThumpable.insertNewFuel
fn insert_new_fuel(s: &Js, t: &mut KahluaThread, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 2)?;
    let u = receiver(cf)?;
    let Object::Userdata(item) = cf.get(1) else {
        return ret(cf, Object::Nil);
    };
    item_of(&item)?;
    let previous = method(s, t, &u, "removeCurrentFuel", &[cf.get(2)])?;
    if player_arg(cf, 2)?.is_some() {
        take_from(s, t, cf, 2, &item)?;
    }
    use crate::zombie::inventory::inventory_item::ItemType;
    let drainable = read_item(&item, |i| Ok(matches!(i.item_type, ItemType::Drainable)))?;
    let (left, delta) = if drainable {
        let left = super::item_uses::current_uses_float(s, &item)?;
        (left, Some(super::item_uses::use_delta(s, &item)?))
    } else {
        (1.0, None)
    };
    change(s, map_object(&u)?, |o| {
        let v = thumpable(o)?;
        v.life_left = left;
        if let Some(d) = delta {
            v.life_delta = d;
        }
        v.have_fuel = true;
        v.light_source_on = true;
        Ok(())
    })?;
    ret(cf, previous)
}

/// `chr.removeFromHands(item); chr.getInventory().Remove(item)`
fn take_from(s: &Js, t: &mut KahluaThread, cf: &FrameRef, i: i32, item: &Held) -> Result<(), Fail> {
    let p = player_arg(cf, i)?.ok_or_else(npe)?;
    let owner = as_player(&p)?;
    let owner = owner.inventory.owner.upgrade().ok_or_else(npe)?;
    remove_from_hands(s, t, &owner, item)?;
    let inventory = held(method(s, t, &p, "getInventory", &[])?).ok_or_else(npe)?;
    method(
        s,
        t,
        &inventory,
        "Remove",
        &[Object::Userdata(item.clone())],
    )?;
    Ok(())
}

/// `chr.getInventory().AddItem(item)`
fn give_to(s: &Js, t: &mut KahluaThread, cf: &FrameRef, item: &Held) -> Result<(), Fail> {
    let p = player_arg(cf, 1)?.ok_or_else(npe)?;
    let inventory = held(method(s, t, &p, "getInventory", &[])?).ok_or_else(npe)?;
    let item = Object::Userdata(item.clone());
    method(s, t, &inventory, "AddItem", &[item]).map(drop)
}

// ---- fire ----

struct Fire {
    fuel: i32,
    lit: bool,
    tank: bool,
    propane: bool,
}

/// The fuel, the fire and the tank of an IsoBarbecue or an IsoFireplace
fn fire(s: &JavaStatics, o: &MapObjectObject) -> Result<Fire, Fail> {
    on(s, o, |_, o, _, _| {
        let class = o.save.as_ref().map(|v| &v.class);
        Ok(match &o.kind {
            ObjectKind::IsoBarbecue {
                has_propane_tank,
                fuel_amount_minutes,
            } => {
                let (lit, propane) = match class {
                    Some(ClassSave::Barbecue {
                        lit,
                        normal,
                        no_tank,
                        ..
                    }) => (
                        *lit,
                        o.sprite.is_some() && { o.sprite == *normal || o.sprite == *no_tank },
                    ),
                    _ => (false, *has_propane_tank),
                };
                Fire {
                    fuel: *fuel_amount_minutes,
                    lit,
                    tank: *has_propane_tank,
                    propane,
                }
            }
            ObjectKind::IsoFireplace => {
                let (fuel, lit) = match class {
                    Some(ClassSave::Fireplace {
                        fuel_amount_minutes,
                        lit,
                        ..
                    }) => (*fuel_amount_minutes, *lit),
                    _ => (0, false),
                };
                Fire {
                    fuel,
                    lit,
                    tank: false,
                    propane: false,
                }
            }
            _ => return Err(npe()),
        })
    })
}

fn new_fire(o: &IsoObject) -> ClassSave {
    if matches!(o.kind, ObjectKind::IsoFireplace) {
        ClassSave::Fireplace {
            fuel_amount_minutes: 0,
            lit: false,
            last_update_time: 0.0,
            minutes_since_extinguished: 0,
        }
    } else {
        ClassSave::Barbecue {
            lit: false,
            last_update_time: 0.0,
            minutes_since_extinguished: 0,
            normal: None,
            no_tank: None,
        }
    }
}

/// `setFuelAmount`: never below 0
fn set_fuel(s: &JavaStatics, o: &MapObjectObject, v: i32) -> Result<(), Fail> {
    let v = v.max(0);
    change(s, o, |o| {
        if let ObjectKind::IsoBarbecue {
            fuel_amount_minutes,
            ..
        } = &mut o.kind
        {
            *fuel_amount_minutes = v;
            return Ok(());
        }
        let fresh = new_fire(o);
        if let ClassSave::Fireplace {
            fuel_amount_minutes,
            ..
        } = class_mut(o, || fresh)
        {
            *fuel_amount_minutes = v;
        }
        Ok(())
    })
}

/// `setLit`, and with `since` the minutes since the fire went out start again
fn set_lit(s: &JavaStatics, o: &MapObjectObject, on: bool, since: bool) -> Result<(), Fail> {
    change(s, o, |o| {
        let fresh = new_fire(o);
        match class_mut(o, || fresh) {
            ClassSave::Barbecue {
                lit,
                minutes_since_extinguished,
                ..
            }
            | ClassSave::Fireplace {
                lit,
                minutes_since_extinguished,
                ..
            } => {
                *lit = on;
                if since {
                    *minutes_since_extinguished = 0;
                }
            }
            _ => return Err(npe()),
        }
        Ok(())
    })
}

/// The tank and the fuel of a barbecue, with zombie.iso.objects.IsoBarbecue.updateSprite
fn set_tank(
    s: &JavaStatics,
    o: &MapObjectObject,
    tank: bool,
    fuel: i32,
    propane: bool,
) -> Result<(), Fail> {
    change(s, o, |o| {
        if let ObjectKind::IsoBarbecue {
            has_propane_tank,
            fuel_amount_minutes,
        } = &mut o.kind
        {
            (*has_propane_tank, *fuel_amount_minutes) = (tank, fuel);
        }
        if let Some(ClassSave::Barbecue {
            normal, no_tank, ..
        }) = o.save.as_ref().map(|v| &v.class)
        {
            if propane {
                o.sprite = if tank { *normal } else { *no_tank };
            }
        }
        Ok(())
    })
}

/// zombie.iso.objects.IsoBarbecue, zombie.iso.objects.IsoFireplace
fn fire_method(class: &str, name: &str) -> Option<Imp> {
    if class == "IsoFireplace"
        && !matches!(
            name,
            "getFuelAmount" | "hasFuel" | "addFuel" | "setFuelAmount" | "extinguish"
        )
    {
        return None;
    }
    Some(match name {
        "getFuelAmount" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = fire(s, map_object(&receiver(cf)?)?)?.fuel;
            ret_int(cf, v)
        },
        "hasFuel" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = fire(s, map_object(&receiver(cf)?)?)?.fuel;
            ret_bool(cf, v > 0)
        },
        "setFuelAmount" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            set_fuel(s, map_object(&receiver(cf)?)?, int_arg(cf, 1)?)?;
            Ok(0)
        },
        "addFuel" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            set_fuel(s, o, fire(s, o)?.fuel.wrapping_add(int_arg(cf, 1)?))?;
            Ok(0)
        },
        "turnOn" => |s, _, cf, n| light_up(s, cf, n, Some(true)),
        "turnOff" => |s, _, cf, n| light_up(s, cf, n, Some(false)),
        "toggle" => |s, _, cf, n| light_up(s, cf, n, None),
        // `if (hasFuel() && !isPropaneBBQ()) minutesSinceExtinguished = 0`, of a fire that burns
        "extinguish" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let f = fire(s, o)?;
            if f.lit {
                set_lit(s, o, false, f.fuel > 0 && !f.propane)?;
            }
            Ok(0)
        },
        // IsoBarbecue.setPropaneTank: a Base.PropaneTank
        "setPropaneTank" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let Object::Userdata(tank) = cf.get(1) else {
                return Err(npe());
            };
            if read_item(&tank, |i| Ok(i.full_type == "Base.PropaneTank"))? {
                let uses = read_item(&tank, |i| Ok(super::item_uses::current_uses(i)))?;
                let fuel = crate::java::math_round_f32(uses as f32 * 0.24);
                let o = map_object(&u)?;
                set_tank(s, o, true, fuel, fire(s, o)?.propane)?;
            }
            Ok(0)
        },
        "removePropaneTank" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let f = fire(s, o)?;
            if !f.tank {
                return ret(cf, Object::Nil);
            }
            set_lit(s, o, false, false)?;
            let tank = create_item(s, t, "Base.PropaneTank")?.ok_or_else(npe)?;
            let tank = loose_item(tank)?;
            let uses = crate::java::math_round_f32(f.fuel as f32 / 0.24);
            method(
                s,
                t,
                &tank,
                "setCurrentUses",
                &[Object::Number(uses.into())],
            )?;
            set_tank(s, o, false, 0, f.propane)?;
            give(cf, Some(tank))
        },
        _ => return None,
    })
}

/// zombie.iso.objects.IsoBarbecue.turnOn, turnOff, toggle
fn light_up(s: &Js, cf: &FrameRef, n: i32, to: Option<bool>) -> Ret {
    want_args(n, true, 0)?;
    let u = receiver(cf)?;
    let o = map_object(&u)?;
    let lit = fire(s, o)?.lit;
    let to = to.unwrap_or(!lit);
    if to != lit {
        set_lit(s, o, to, false)?;
    }
    Ok(0)
}

// ---- IsoCompost ----

fn compost_method(name: &str) -> Option<Imp> {
    Some(match name {
        "setCompost" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            // PZMath.clamp
            let v = float_arg(cf, 1)?.clamp(0.0, 100.0);
            change(s, map_object(&receiver(cf)?)?, |o| {
                if let ClassSave::Compost { compost, .. } = class_mut(o, new_compost) {
                    *compost = v;
                }
                Ok(())
            })?;
            Ok(0)
        },
        "updateSprite" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let full = on(s, o, |_, o, _, _| {
                Ok(matches!(o.save.as_ref().map(|v| &v.class),
                    Some(ClassSave::Compost { compost, .. }) if *compost >= 10.0))
            })?;
            let name = o.sprite_name(s)?;
            let to = match (full, name.as_deref()) {
                (true, Some("camping_01_19")) => "camping_01_20",
                (false, Some("camping_01_20")) => "camping_01_19",
                (true, Some("carpentry_02_116")) => "carpentry_02_117",
                (false, Some("carpentry_02_117")) => "carpentry_02_116",
                _ => return Ok(0),
            };
            let r = with_sprites(s, |t| Ok(t.sprites.get_sprite(to)))?;
            change(s, o, |o| {
                o.sprite = Some(r);
                Ok(())
            })?;
            Ok(0)
        },
        // syncCompost: a client's or a server's
        "syncCompost" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            receiver(cf)?;
            Ok(0)
        },
        _ => return None,
    })
}

// ---- IsoLightSwitch ----

fn switch(s: &JavaStatics, o: &MapObjectObject) -> Result<LightSwitchSave, Fail> {
    on(s, o, |_, o, _, _| match o.save.as_ref().map(|v| &v.class) {
        Some(ClassSave::LightSwitch(l)) => Ok(l.clone()),
        _ => Err(not_ported("a light switch that was never saved")),
    })
}

fn set_switch(
    s: &JavaStatics,
    o: &MapObjectObject,
    f: impl FnOnce(&mut LightSwitchSave),
) -> Result<(), Fail> {
    change(s, o, |o| {
        if let ClassSave::LightSwitch(l) = &mut save(o).class {
            f(l);
        }
        Ok(())
    })
}

/// zombie.iso.objects.IsoLightSwitch. `getPrimaryLight()`: the lamps have one, the switch of a room (`lightRoom`) none
fn switch_method(name: &str) -> Option<Imp> {
    Some(match name {
        "addLightBulb" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let l = switch(s, o)?;
            let (None, Object::Userdata(bulb)) = (&l.bulb_item, cf.get(2)) else {
                return Ok(0);
            };
            let (full, color) = read_item(&bulb, |i| {
                let c = [i.color_red, i.color_green, i.color_blue];
                Ok((i.full_type.clone(), c))
            })?;
            let kind = full.split_once('.').map_or(full.as_str(), |v| v.1);
            if !kind.starts_with("LightBulb") || l.light_room {
                return Ok(0);
            }
            set_switch(s, o, |l| {
                l.primary = color;
                l.bulb_item = Some(full.clone());
            })?;
            take_from(s, t, cf, 1, &bulb)?;
            Ok(0)
        },
        "removeLightBulb" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let l = switch(s, o)?;
            let (false, Some(kind)) = (l.light_room, &l.bulb_item) else {
                return ret(cf, Object::Nil);
            };
            let Some(mut bulb) = create_item(s, t, kind)? else {
                return ret(cf, Object::Nil);
            };
            let [r, g, b] = l.primary;
            [bulb.color_red, bulb.color_green, bulb.color_blue] = [r, g, b];
            bulb.col = [r, g, b, 1.0];
            let bulb = loose_item(bulb)?;
            set_switch(s, o, |l| l.bulb_item = None)?;
            give_to(s, t, cf, &bulb)?;
            super::world_click::set_active(s, o, false, false, true)?;
            give(cf, Some(bulb))
        },
        // setActive(active[, setActiveBoolOnly[, ignoreSwitchCheck]])
        "setActive" => |s, _, cf, n| {
            if !matches!(n, 3 | 4) {
                want_args(n, true, 1)?;
            }
            let only = n > 2 && bool_arg(cf, 2)?;
            let ignore = n > 3 && bool_arg(cf, 3)?;
            let u = receiver(cf)?;
            let v =
                super::world_click::set_active(s, map_object(&u)?, bool_arg(cf, 1)?, only, ignore)?;
            ret_bool(cf, v)
        },
        "setUseBattery" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            super::world_click::set_active(s, o, false, false, false)?;
            set_switch(s, o, |l| l.use_battery = b)?;
            Ok(0)
        },
        _ => return None,
    })
}

// ---- IsoWindow ----

/// zombie.iso.objects.IsoWindow.isInvincible
fn invincible(s: &JavaStatics, o: &MapObjectObject) -> Result<bool, Fail> {
    on(s, o, |q, obj, _, t| {
        Ok(super::world_click::is_invincible(q, obj, o.index.get(), t))
    })
}

/// zombie.iso.IsoGridSquare.addBrokenGlass, of zombie.iso.objects.IsoWindow.addBrokenGlass(chr): the side the
/// character is not on
fn add_broken_glass(s: &Js, o: &MapObjectObject, p: &IsoPlayerObject) -> Result<(), Fail> {
    let (x, y) = {
        let p = p.player.borrow();
        (p.character.moving.x, p.character.moving.y)
    };
    let north = on(s, o, |_, o, _, _| north_of(o).ok_or_else(npe))?;
    let opposite = if north {
        y >= o.at.1 as f32
    } else {
        x >= o.at.0 as f32
    };
    let at = if opposite { beyond(o.at, north) } else { o.at };
    let free = with_tables(s, |g, _| {
        Ok(g.get_grid_square(at.0, at.1, at.2).map(|q| {
            q.is_free(false, false)
                && !q
                    .objects
                    .iter()
                    .any(|o| matches!(o.kind, ObjectKind::IsoBrokenGlass))
        }))
    })?;
    if free != Some(true) {
        return Ok(());
    }
    let name = format!("brokenglass_1_{}", rand(s, 4)?);
    let r = with_sprites(s, |t| Ok(t.sprites.get_sprite(&name)))?;
    let u = MapObjectObject::loose(at, "zombie.iso.objects.IsoBrokenGlass");
    let glass = IsoObject::new(ObjectKind::IsoBrokenGlass, Some(r));
    *u.loose.object.borrow_mut() = Some(Box::new(glass));
    let u: Held = u;
    let q = square_object(&s.state, at.0, at.1, at.2);
    add_object(s, &q, &u, -1, true)
}

/// zombie.iso.objects.IsoWindow.damage(amount, chr)
fn damage_window(
    s: &Js,
    t: &mut KahluaThread,
    u: &Held,
    amount: i32,
    p: &IsoPlayerObject,
) -> Result<(), Fail> {
    let o = map_object(u)?;
    // Core.isTutorial: the tutorial is not started from the port
    if invincible(s, o)? {
        return Ok(());
    }
    let left = (health(s, o)?.0 - amount).max(0);
    set_health(s, o, left, None)?;
    if left == 0 {
        break_window(s, t, u, p)?;
    }
    Ok(())
}

/// `if (!isDestroyed()) { smashWindow(); addBrokenGlass(chr); }`
fn break_window(s: &Js, t: &mut KahluaThread, u: &Held, p: &IsoPlayerObject) -> Result<(), Fail> {
    let o = map_object(u)?;
    let smashed = on(s, o, |_, o, _, _| {
        Ok(matches!(&o.kind, ObjectKind::IsoWindow(w) if w.smashed))
    })?;
    if smashed {
        return Ok(());
    }
    method(s, t, u, "smashWindow", &[])?;
    add_broken_glass(s, o, p)
}

fn window_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getBaseForceOpenChance" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            receiver(cf)?;
            ret_int(cf, 30)
        },
        "forceOpen" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            forcing(cf)?;
            let open = change(s, map_object(&u)?, |o| match &mut o.kind {
                ObjectKind::IsoWindow(w) => {
                    (w.locked, w.perma_locked) = (false, false);
                    Ok(w.open)
                }
                _ => Err(npe()),
            })?;
            if !open {
                method(s, t, &u, "ToggleWindow", &[cf.get(1)])?;
            }
            Ok(0)
        },
        "ToggleWindow" => toggle_window,
        "failForceOpen" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let p = forcing(cf)?;
            play(s, &p, "BreakLockOnWindow".into())?;
            let all = health(s, map_object(&u)?)?.0;
            damage_window(s, t, &u, all, &p)?;
            Ok(0)
        },
        "forceStruggleDamage" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            damage_window(s, t, &receiver(cf)?, 1, &*forcing(cf)?)?;
            Ok(0)
        },
        // IsoWindow.WeaponHit(owner, weapon). NOT PORTED: bare hands, whose weapon no script passes, and a barricade in
        // the way
        "WeaponHit" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let u = receiver(cf)?;
            let p = forcing(cf)?;
            let o = map_object(&u)?;
            for name in ["getBarricadeForCharacter", "getBarricadeOppositeCharacter"] {
                if held(method(s, t, &u, name, &[cf.get(1)])?).is_some() {
                    return Err(not_ported("IsoWindow.WeaponHit of a barricaded window"));
                }
            }
            let gone = on(s, o, |_, o, _, _| {
                Ok(matches!(&o.kind, ObjectKind::IsoWindow(w) if w.smashed || w.open))
            })?;
            if gone {
                return Ok(0);
            }
            let args = [cf.get(1), cf.get(2), cf.get(0)];
            s.events
                .trigger_event("OnWeaponHitThumpable", &s.env()?, t, &args)?;
            let weapon = held(cf.get(2));
            let amount = match &weapon {
                Some(w) => (door_damage(s, w)? as f32 * 5.0) as i32,
                None => 100,
            };
            damage_window(s, t, &u, amount, &p)?;
            if let Some(w) = &weapon {
                let sound = item_ops::script(s, w, |_, i| {
                    crate::zombie::inventory::item_picker_roll::script_str(i, "doorHitSound")
                        .map(str::to_owned)
                })?;
                if let Some(sound) = sound {
                    play(s, &p, sound)?;
                }
            }
            world_sound(s, t, o.at, cf.get(1))?;
            if !invincible(s, o)? {
                set_health(s, o, 0, None)?;
            }
            if health(s, o)?.0 <= 0 {
                break_window(s, t, &u, &p)?;
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.iso.objects.IsoWindow.ToggleWindow. NOT PORTED: the house's alarm (the scene asks for it when it sees the
/// window opened by the player's state) and the music
fn toggle_window(s: &Js, t: &mut KahluaThread, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 1)?;
    let u = receiver(cf)?;
    let o = map_object(&u)?;
    let shut = on(s, o, |_, o, _, _| {
        Ok(matches!(&o.kind, ObjectKind::IsoWindow(w) if w.perma_locked || w.smashed))
    })?;
    if shut {
        return Ok(0);
    }
    if player_arg(cf, 1)?.is_some() {
        let b = method(s, t, &u, "getBarricadeForCharacter", &[cf.get(1)])?;
        if held(b).is_some() {
            return Ok(0);
        }
    }
    change(s, o, |o| {
        if let ObjectKind::IsoWindow(w) = &mut o.kind {
            w.locked = false;
            w.open = !w.open;
            o.sprite = if w.open {
                w.open_sprite
            } else {
                w.closed_sprite
            };
        }
        Ok(())
    })?;
    on_container_update(s, t)?;
    Ok(0)
}

// ---- the rope of sheets ----

fn string(name: String) -> Object {
    Object::str(&name)
}

/// `new IsoObject(cell, square, sprite)` named after the item, last on the square
fn hang(s: &Js, at: At, sprite: &str, item: &str) -> Result<(), Fail> {
    let r = with_sprites(s, |t| Ok(t.sprites.get_sprite(sprite)))?;
    let u = MapObjectObject::loose(at, "zombie.iso.IsoObject");
    let mut o = IsoObject::new(ObjectKind::IsoObject, Some(r));
    o.name = Some(item.to_owned());
    let kept = save(&mut o);
    kept.name = Some(item.to_owned());
    kept.sheet_rope_health = Some(100.0);
    kept.sprite_id = with_sprites(s, |t| Ok(t.sprites.sprite(r).id))?;
    *u.loose.object.borrow_mut() = Some(Box::new(o));
    let u: Held = u;
    let q = square_object(&s.state, at.0, at.1, at.2);
    add_object(s, &q, &u, -1, false)
}

/// Whether the square is there, and whether it stops the rope (`TreatAsSolidFloor`)
fn floor_at(s: &JavaStatics, at: At) -> Result<Option<bool>, Fail> {
    with_tables(s, |g, t| {
        let q = g.get_grid_square(at.0, at.1, at.2);
        Ok(q.map(|q| q.treat_as_solid_floor(&t.alias)))
    })
}

/// zombie.iso.objects.IsoWindow.addSheetRope(player, square, north, itemType). `unset(solidtrans)` until the next
/// RecalcProperties is not kept. NOT PORTED: a square that is not there is not made; the rope is then refused whole.
fn add_sheet_rope(
    s: &Js,
    t: &mut KahluaThread,
    p: &Held,
    start: At,
    north: bool,
    item: &str,
) -> Result<bool, Fail> {
    let mut i = i32::from(north);
    let mut over = None;
    if floor_at(s, start)?.ok_or_else(npe)? {
        let other = beyond(start, north);
        if floor_at(s, other)?.is_some() {
            over = Some(other);
            i = if north { 4 } else { 3 };
        }
    }
    let mut at = over.unwrap_or(start);
    loop {
        at.2 -= 1;
        match floor_at(s, at)? {
            Some(true) => break,
            Some(false) => {}
            None => return Err(not_ported("a rope of sheets where the map has no square")),
        }
    }
    let inventory = held(method(s, t, p, "getInventory", &[])?).ok_or_else(npe)?;
    let one = Object::Number(1.0);
    let (mut at, mut n, mut last) = (start, 0, false);
    while matches!(
        method(s, t, &inventory, "contains", &[string(item.into())])?,
        Object::Boolean(true)
    ) {
        let sprite = match (n, over) {
            (0, _) => format!("crafted_01_{i}"),
            (_, Some(_)) if north => "crafted_01_13".into(),
            (_, Some(_)) => "crafted_01_10".into(),
            _ => format!("crafted_01_{}", i + 8),
        };
        hang(s, at, &sprite, item)?;
        if let (0, Some(other)) = (n, over) {
            at = other;
            let sprite = if north {
                "crafted_01_5"
            } else {
                "crafted_01_2"
            };
            hang(s, at, sprite, item)?;
        }
        let tie = with_tables(s, |g, t| {
            let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
            Ok(q.objects.iter().any(|o| {
                o.sprite.is_some_and(|r| {
                    let p = &t.sprites.sprite(r).properties;
                    p.has_str(&t.alias, "TieSheetRope")
                })
            }))
        })?;
        if n == 0 && !tie {
            method(
                s,
                t,
                &inventory,
                "RemoveAll",
                &[string("Nails".into()), one.clone()],
            )?;
        }
        method(
            s,
            t,
            &inventory,
            "RemoveAll",
            &[string(item.into()), one.clone()],
        )?;
        n += 1;
        if last {
            break;
        }
        at.2 -= 1;
        last = floor_at(s, at)?.ok_or_else(npe)?;
    }
    Ok(true)
}

/// zombie.iso.objects.IsoWindow.removeSheetRope(player, square, north)
fn remove_sheet_rope(
    s: &Js,
    t: &mut KahluaThread,
    p: Option<&Held>,
    square: At,
    north: bool,
) -> Result<bool, Fail> {
    let has = |at: At, f: F| {
        with_tables(s, |g, _| {
            Ok(g.get_grid_square(at.0, at.1, at.2)
                .is_some_and(|q| q.has(f)))
        })
    };
    let (own, other, tile) = if north {
        (
            [F::climbSheetTopN, F::climbSheetN],
            [F::climbSheetTopS, F::climbSheetS],
            "crafted_01_4",
        )
    } else {
        (
            [F::climbSheetTopW, F::climbSheetW],
            [F::climbSheetTopE, F::climbSheetE],
            "crafted_01_3",
        )
    };
    let across = beyond(square, north);
    let (mut at, kinds) = if has(square, own[0])? {
        (square, own)
    } else if has(across, other[0])? {
        let i = with_tables(s, |g, t| {
            let q = g.get_grid_square(square.0, square.1, square.2);
            Ok(q.and_then(|q| {
                q.objects.iter().position(|o| {
                    let name = o.sprite.and_then(|r| t.sprites.sprite(r).name.as_deref());
                    name == Some(tile)
                })
            }))
        })?;
        if let Some(top) = held(object_at(s, square, i)?) {
            off_square(s, t, &top)?;
        }
        (across, other)
    } else {
        return Ok(false);
    };
    let inventory = match p {
        Some(p) => held(method(s, t, p, "getInventory", &[])?),
        None => None,
    };
    loop {
        let found = with_tables(s, |g, t| {
            let Some(q) = g.get_grid_square(at.0, at.1, at.2) else {
                return Ok(None);
            };
            let is = |o: &IsoObject| kinds.iter().any(|f| o.has_property(&t.sprites, *f));
            let i = q.objects.iter().position(is);
            let name = i.and_then(|i| q.objects[i].name.clone());
            Ok(i.map(|i| (i, name)))
        })?;
        let Some((i, name)) = found else {
            break;
        };
        if let Some(o) = held(object_at(s, at, Some(i))?) {
            off_square(s, t, &o)?;
        }
        if let Some(inventory) = &inventory {
            let name = name.map_or(Object::Nil, string);
            method(s, t, inventory, "AddItem", &[name])?;
        }
        // `sq.getChunk().getMinLevel()` ends it: below there is no square
        at.2 -= 1;
    }
    Ok(true)
}

/// addSheetRope(player, itemType) and removeSheetRope(player) of a window, a frame, a thumpable or an IsoObject
fn rope_method(name: &str) -> Option<Imp> {
    fn asked(s: &Js, t: &mut KahluaThread, u: &Held, name: &str) -> Result<bool, Fail> {
        let v = method(s, t, u, name, &[])?;
        Ok(matches!(v, Object::Boolean(true)))
    }
    fn is_north(s: &JavaStatics, o: &MapObjectObject) -> Result<bool, Fail> {
        on(s, o, |_, o, _, t| Ok(super::world_object::rope_north(o, t)))
    }
    Some(match name {
        "addSheetRope" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let u = receiver(cf)?;
            let v = if asked(s, t, &u, "canAddSheetRope")? {
                let p = player_arg(cf, 1)?.ok_or_else(npe)?;
                let item = string_arg(cf, 2)?.ok_or_else(npe)?;
                let o = map_object(&u)?;
                add_sheet_rope(s, t, &p, o.at, is_north(s, o)?, &item)?
            } else {
                false
            };
            ret_bool(cf, v)
        },
        "removeSheetRope" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let v = if asked(s, t, &u, "haveSheetRope")? {
                let p = player_arg(cf, 1)?;
                let o = map_object(&u)?;
                remove_sheet_rope(s, t, p.as_ref(), o.at, is_north(s, o)?)?
            } else {
                false
            };
            ret_bool(cf, v)
        },
        _ => return None,
    })
}

// ---- IsoObject ----

/// zombie.iso.IsoObject.addFluid and emptyFluid. NOT PORTED: an object that takes its water from another
/// (`usesExternalWaterSource`)
fn change_fluid(
    s: &Js,
    t: &mut KahluaThread,
    cf: &FrameRef,
    f: impl FnOnce(&Js, &mut KahluaThread, &Held, f32) -> Result<bool, Fail>,
) -> Ret {
    let u = receiver(cf)?;
    let external = method(s, t, &u, "getUsesExternalWaterSource", &[])?;
    if matches!(external, Object::Boolean(true)) {
        return Err(not_ported(
            "IsoObject.addFluid with an external water source",
        ));
    }
    let old = method(s, t, &u, "getFluidAmount", &[])?;
    let amount = match old {
        Object::Number(v) => v as f32,
        _ => 0.0,
    };
    let Some(fc) = held(method(s, t, &u, "getFluidContainer", &[])?) else {
        return Ok(0);
    };
    if f(s, t, &fc, amount)? {
        let args = [Object::Userdata(u), Object::Number(f64::from(amount))];
        s.events
            .trigger_event("OnWaterAmountChange", &s.env()?, t, &args)?;
    }
    Ok(0)
}

fn any_method(name: &str) -> Option<Imp> {
    Some(match name {
        "emptyFluid" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            change_fluid(s, t, cf, |s, t, fc, _| {
                method(s, t, fc, "Empty", &[])?;
                Ok(true)
            })
        },
        "addFluid" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let amount = float_arg(cf, 2)?;
            let capacity = method(s, t, &receiver(cf)?, "getFluidCapacity", &[])?;
            let capacity = match capacity {
                Object::Number(v) => v as f32,
                _ => 0.0,
            };
            let kind = cf.get(1);
            change_fluid(s, t, cf, |s, t, fc, old| {
                let free = capacity - old;
                let amount = if amount < 0.0 { 0.0 } else { amount.min(free) };
                if amount > 0.0 {
                    let v = Object::Number(f64::from(amount));
                    method(s, t, fc, "addFluid", &[kind, v])?;
                }
                Ok(amount > 0.0)
            })
        },
        // IsoObject.isType: `getType() == type`
        "isType" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let own = held(method(s, t, &receiver(cf)?, "getType", &[])?);
            let b = match (own, held(cf.get(1))) {
                (Some(a), Some(b)) => a.java_to_string() == b.java_to_string(),
                (None, None) => true,
                _ => false,
            };
            ret_bool(cf, b)
        },
        "getDir" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let v = method(s, t, &receiver(cf)?, "getForwardIsoDirection", &[])?;
            ret(cf, v)
        },
        // the render chunk of the square is drawn again when the scene hears of a change: nothing to mark here
        "invalidateRenderChunkLevel" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            receiver(cf)?;
            Ok(0)
        },
        // sync(): a client's or a server's packet
        "sync" => |_, _, cf, n| {
            if n != 2 {
                want_args(n, true, 0)?;
            }
            receiver(cf)?;
            Ok(0)
        },
        // IsoObject.removeAllContainers: `container = null; secondaryContainers = null`
        "removeAllContainers" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            change(s, o, |o| {
                o.containers.clear();
                if let Some(v) = o.save.as_mut() {
                    v.containers.clear();
                }
                Ok(())
            })?;
            o.containers.borrow_mut().take();
            Ok(0)
        },
        // IsoCurtain.isAdjacentToSquare(square2)
        "isAdjacentToSquare" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let Object::Userdata(q) = cf.get(1) else {
                return ret_bool(cf, false);
            };
            let q = q
                .as_any()
                .downcast_ref::<super::exposed_player::GridSquareObject>()
                .ok_or_else(npe)?;
            let north = on(s, o, |_, o, _, t| {
                Ok(matches!(o.get_type(&t.sprites), T::curtainN | T::curtainS))
            })?;
            let (x, y, _) = o.at;
            let b = if north {
                y == q.y && (x - q.x).abs() <= 1
            } else {
                x == q.x && (y - q.y).abs() <= 1
            };
            ret_bool(cf, b)
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == "zombie.iso.IsoObject" {
        return rope_method(name).or_else(|| match name {
            "isAdjacentToSquare" => None,
            _ => any_method(name),
        });
    }
    let class = class.strip_prefix("zombie.iso.objects.")?;
    let own = match class {
        "IsoDoor" => forced_method(class, name)
            .or_else(|| door_method(name))
            .or_else(|| health_method(name).filter(|_| name != "setMaxHealth")),
        "IsoThumpable" => forced_method(class, name)
            .or_else(|| thumpable_method(name))
            .or_else(|| rope_method(name)),
        "IsoWindow" => window_method(name)
            .or_else(|| rope_method(name))
            .or_else(|| health_method(name).filter(|_| !name.contains("Max"))),
        "IsoWindowFrame" => rope_method(name),
        "IsoBarbecue" | "IsoFireplace" => fire_method(class, name),
        "IsoCompost" => compost_method(name).or_else(|| health_method(name)),
        "IsoLightSwitch" => switch_method(name),
        "IsoCurtain" if name == "isAdjacentToSquare" => any_method(name),
        // the classes whose objects are no map objects of the session
        "IsoZombie" | "IsoDeadBody" | "IsoWorldInventoryObject" | "IsoAnimal" | "IsoPlayer" => {
            return None
        }
        _ => None,
    };
    own.or_else(|| match name {
        "isAdjacentToSquare" => None,
        _ => any_method(name),
    })
}
