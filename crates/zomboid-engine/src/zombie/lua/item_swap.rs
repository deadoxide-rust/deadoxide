//! What the scripts ask when one item takes another's place: a cap turned round or a watch on the other wrist takes the
//! look and the data of the old item, a broken weapon the best one of the inventory. With them the device of a square,
//! the door of a container that is a vehicle's seat.
use std::rc::Rc;

use super::container_items::with_script_and_all;
use super::crafting::item_ops as ops;
use super::exposed_inventory_item::{blood_parts, item_arg, part_sum};
use super::exposed_methods::{
    copy_table, instance_of, npe, ret, type_error, want_args, ArrayListObject,
};
use super::exposer::{Fail, Imp, JavaStatics};
use super::object_state::method;
use super::vehicles::exposed::{container_door_part, container_part};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::inventory::item_picker_roll::{script_complex, script_float, script_int};

type Js = Rc<JavaStatics>;
type Held = Rc<dyn Userdata>;

const CONTAINER: &str = "zombie.inventory.ItemContainer";
const WEAPON: &str = "zombie.inventory.types.HandWeapon";
const SQUARE: &str = "zombie.iso.IsoGridSquare";
/// The classes that extend IsoWaveSignal
const WAVES: [&str; 2] = [
    "zombie.iso.objects.IsoRadio",
    "zombie.iso.objects.IsoTelevision",
];

fn held(o: Object) -> Option<Held> {
    match o {
        Object::Userdata(u) => Some(u),
        _ => None,
    }
}

fn items_of(l: Object) -> Vec<Object> {
    let l = held(l);
    let l = l
        .as_ref()
        .and_then(|l| l.as_any().downcast_ref::<ArrayListObject>());
    l.map(|l| l.0.borrow().clone()).unwrap_or_default()
}

/// zombie.inventory.types.HandWeapon.getScore. PLACEHOLDER: `desc.getInstance().getThreatLevel()` counts as at most 2:
/// the player's lists of near zombies (localRelevantEnemyList, veryCloseEnemyList) are not in the engine, so with more
/// than 20 of them near a loud weapon still loses its noise.
fn score(
    s: &Js,
    t: &mut KahluaThread,
    container: &Held,
    u: &Held,
    desc: bool,
) -> Result<f32, Fail> {
    let mut score = 0.0f32;
    if let Some(ammo) = held(method(s, t, u, "getAmmoType", &[])?) {
        let key = method(s, t, &ammo, "getItemKey", &[])?;
        let any = method(s, t, container, "contains", &[key])?;
        if !matches!(any, Object::Boolean(true)) {
            score -= 100000.0;
        }
    }
    let (condition, damage, angle, minimum, swing, radius) =
        with_script_and_all(s, u, |i, d, _| {
            let ItemKind::Weapon(w) = &i.kind else {
                return Err(npe());
            };
            Ok((
                i.condition,
                w.max_damage,
                w.max_angle,
                script_float(d, "minimumSwingTime"),
                script_float(d, "swingTime"),
                script_int(d, "soundRadius"),
            ))
        })??;
    if condition == 0 {
        score -= 100000.0;
    }
    score += damage * 10.0;
    score += angle * 5.0;
    score -= minimum * 0.1;
    score -= swing;
    if desc && radius > 5 {
        if score > 0.0 && radius as f32 > score {
            score = 1.0;
        }
        score -= radius as f32;
    }
    Ok(score)
}

/// zombie.inventory.ItemContainer.getBestWeapon() and getBestWeapon(SurvivorDesc): the last of the best ones
fn best_weapon(s: &Js, t: &mut KahluaThread, c: &Held, desc: Option<bool>) -> Result<Object, Fail> {
    let mut best = Object::Nil;
    let mut best_score = desc.map_or(0.0f32, |_| -1.0E7);
    let all = items_of(method(s, t, c, "getItems", &[])?);
    for item in all {
        if !instance_of(&item, WEAPON) {
            continue;
        }
        let u = held(item.clone()).ok_or_else(npe)?;
        let score = score(s, t, c, &u, desc.unwrap_or(false))?;
        if score >= best_score {
            best_score = score;
            best = item;
        }
    }
    Ok(best)
}

/// zombie.inventory.InventoryItem.synchWithVisual. The texture and the colour it sets are worked out from the look each
/// time they are asked for (`exposed_inventory_item::texture`, `item_state::item_colour`); what is left is the draw of a
/// model that has none yet, the blood and the dirt.
fn synch_with_visual(s: &Js, u: &Held) -> Result<(), Fail> {
    let (models, parts) = with_script_and_all(s, u, |i, d, _| {
        let len = |k: &str| script_complex(d, k).map(|v| v.split(';').count() as i32);
        let sprites = len("weaponspritesbyindex").filter(|_| matches!(i.kind, ItemKind::Weapon(_)));
        let model = len("staticmodelsbyindex");
        let world = len("worldstaticmodelsbyindex");
        let most = sprites.or(match (model, world) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        });
        (most.filter(|_| i.model_index == -1), blood_parts(d))
    })?;
    if let Some(max) = models {
        let index = ops::next(s, max)?;
        ops::write(u, |i| i.model_index = index)?;
    }
    let parts = parts?;
    ops::write(u, |i| {
        // `getVisual() != null && getBloodClothingType() != null`
        let (Some(v), Some(parts), ItemKind::Clothing(c, _)) = (&i.visual, &parts, &mut i.kind)
        else {
            return;
        };
        let mean = |b| match parts.is_empty() {
            true => 0.0,
            false => part_sum(b, parts, 100.0) / parts.len() as f32,
        };
        c.blood_level = Some(mean(&v.blood));
        c.dirtyness = Some(mean(&v.dirt));
    })?;
    Ok(())
}

/// zombie.iso.IsoGridSquare.getDeviceData: the radio of the vehicle there, else the first radio or television
fn device_data(s: &Js, t: &mut KahluaThread, q: &Held) -> Result<Object, Fail> {
    if let Some(v) = held(method(s, t, q, "getVehicleContainer", &[])?) {
        let Object::Number(count) = method(s, t, &v, "getPartCount", &[])? else {
            return Err(npe());
        };
        for i in 0..count as i32 {
            let part = method(s, t, &v, "getPartByIndex", &[Object::Number(i.into())])?;
            let d = method(s, t, &held(part).ok_or_else(npe)?, "getDeviceData", &[])?;
            if !d.is_nil() {
                return Ok(d);
            }
        }
        return Ok(Object::Nil);
    }
    let all = items_of(method(s, t, q, "getObjects", &[])?);
    match all
        .into_iter()
        .find(|o| WAVES.iter().any(|c| instance_of(o, c)))
    {
        Some(o) => method(s, t, &held(o).ok_or_else(npe)?, "getDeviceData", &[]),
        None => Ok(Object::Nil),
    }
}

fn this(cf: &FrameRef) -> Result<Held, Fail> {
    held(cf.get(0)).ok_or_else(npe)
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class.starts_with("zombie.inventory.types.") || class == "zombie.inventory.InventoryItem" {
        return item_method(name);
    }
    Some(match (class, name) {
        (CONTAINER, "getBestWeapon") => |s, t, cf, n| {
            let c = this(cf)?;
            let desc = match n {
                1 => None,
                _ => {
                    want_args(n, true, 1)?;
                    Some(!cf.get(1).is_nil())
                }
            };
            let v = best_weapon(s, t, &c, desc)?;
            ret(cf, v)
        },
        (CONTAINER, "getVehicleSeatDoorPart") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let seat = container_part(&this(cf)?).filter(|p| p.is_seat());
            let door = seat.and_then(|p| container_door_part(&p));
            ret(cf, door.map_or(Object::Nil, |p| Object::Userdata(p)))
        },
        // ItemContainer.canCharacterUnlockVehicleDoor
        (CONTAINER, "canCharacterUnlockVehicleDoor") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let part = container_part(&this(cf)?).and_then(|p| container_door_part(&p));
            let part = part.filter(|p| p.door.borrow().is_some());
            let Some((part, vehicle)) = part.and_then(|p| Some((p.clone(), p.vehicle.upgrade()?)))
            else {
                return ret(cf, Object::Boolean(false));
            };
            let vehicle: Held = vehicle;
            let args = [Object::Userdata(part), cf.get(1)];
            let v = method(s, t, &vehicle, "canUnlockDoor", &args)?;
            ret(cf, v)
        },
        (SQUARE, "getDeviceData") => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let v = device_data(s, t, &this(cf)?)?;
            ret(cf, v)
        },
        _ => return None,
    })
}

fn item_method(name: &str) -> Option<Imp> {
    Some(match name {
        "synchWithVisual" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            synch_with_visual(s, &item_arg(cf, 0)?)?;
            Ok(0)
        },
        // InventoryItem.copyModData: the item's own table emptied, then filled
        "copyModData" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let from = match cf.get(1) {
                Object::Nil => None,
                Object::Table(t) => Some(t),
                o => return Err(type_error("KahluaTable", &o)),
            };
            let Object::Table(to) = method(s, t, &this(cf)?, "getModData", &[])? else {
                return Err(npe());
            };
            copy_table(Some(to), from.as_ref()).map_err(Fail::Lua)?;
            Ok(0)
        },
        _ => return None,
    })
}
