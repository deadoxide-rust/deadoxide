//! zombie.iso.objects.IsoCarBatteryCharger in the menu session: the charger put on the ground, the car battery on it and
//! the charge it takes with the hours.
//!
//! Where it differs: the original marks the generators around (`IsoGenerator.updateGenerator`) at each update of a
//! charger that is off; here only when it goes on or off, or Lua sets it. The charge reaches the scene's copy of the map
//! once a game minute: `lastUpdate` goes with it, so what a load finds missing is charged then.
//! NOT PORTED: `render` (the client does not draw the charger and its battery yet).
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::appliances::world_age_hours;
use super::exposed_doors::{
    change_at, map_object, on, receiver, request, room_index, WorldRequest,
};
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{bool_arg, float_arg, npe, ret, ret_bool, ret_float, want_args};
use super::exposed_player::{square_arg, GridSquareObject, MapObjectObject};
use super::exposer::{Fail, Imp, JavaStatics};
use super::floor_items::saved_bytes;
use super::item_place::{loose_item, read_item};
use super::object_state::method;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Throwable, Userdata};
use crate::zombie::audio::audio_system::EmitterOwner;
use crate::zombie::inventory::item_picker_roll::script_str;
use crate::zombie::inventory::runtime::food::check_hours;
use crate::zombie::iso::chunk_save::{ChargerSave, ClassSave, SavedItem};
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};

type Js = Rc<JavaStatics>;
type Value = Rc<dyn Userdata>;
type At = (i32, i32, i32);

pub(super) const CLASS: &str = "zombie.iso.objects.IsoCarBatteryCharger";
const DRAINABLE: &str = "zombie.inventory.types.DrainableComboItem";

/// What a charger has that its save does not.
struct Charger {
    object: Rc<MapObjectObject>,
    /// `item` and `battery`, once Lua or the update asked for them
    item: RefCell<Option<Value>>,
    battery: RefCell<Option<Value>>,
    /// `sound`
    sound: Cell<i64>,
    emitter: EmitterOwner,
    /// it was on its square: one that is not any more was taken away
    placed: Cell<bool>,
    /// `lastUpdate` as the scene's copy of the map has it
    told: Cell<f32>,
}

/// The chargers, on a square or not yet.
#[derive(Default)]
pub struct Chargers(RefCell<Vec<Rc<Charger>>>);

/// `getObjectIndex() != -1`
fn on_square(o: &MapObjectObject) -> bool {
    o.loose.object.borrow().is_none()
}

fn state(s: &Js, o: &MapObjectObject) -> Result<ChargerSave, Fail> {
    let of = |o: &IsoObject| match o.save.as_ref().map(|v| &v.class) {
        Some(ClassSave::Charger(v)) => Ok((**v).clone()),
        _ => Err(npe()),
    };
    if let Some(o) = &*o.loose.object.borrow() {
        return of(o);
    }
    on(s, o, |_, o, _, _| of(o))
}

/// `tell`: the scene's copy of the map takes it too.
fn set_state(s: &Js, c: &Charger, v: ChargerSave, tell: bool) -> Result<(), Fail> {
    let o = &c.object;
    let last_update = v.last_update;
    let class = ClassSave::Charger(Box::new(v));
    if let Some(o) = &mut *o.loose.object.borrow_mut() {
        o.save.get_or_insert_default().class = class;
        return Ok(());
    }
    let (at, index) = (o.at, o.index.get());
    change_at(s, at, index, |o| {
        o.save.get_or_insert_default().class = class.clone();
    })?;
    if tell {
        c.told.set(last_update);
        let class = Box::new(class);
        request(s, WorldRequest::Class { at, index, class });
    }
    Ok(())
}

/// The part of the object that Lua does not see.
fn charger_of(s: &Js, o: &MapObjectObject) -> Result<Rc<Charger>, Fail> {
    let me = o.weak().upgrade().ok_or_else(npe)?;
    let mut all = s.state.chargers.0.borrow_mut();
    if let Some(v) = all.iter().find(|v| Rc::ptr_eq(&v.object, &me)) {
        return Ok(v.clone());
    }
    let v = Rc::new(Charger {
        object: me,
        item: RefCell::default(),
        battery: RefCell::default(),
        sound: Cell::new(0),
        emitter: Default::default(),
        placed: Cell::new(false),
        told: Cell::new(-1.0),
    });
    all.push(v.clone());
    Ok(v)
}

/// The item of a field: the one Lua put there, else the one the save has.
fn held(field: &RefCell<Option<Value>>, saved: &Option<SavedItem>) -> Result<Option<Value>, Fail> {
    if field.borrow().is_none() {
        let item = saved.as_ref().map(|i| loose_item(i.item.clone()));
        *field.borrow_mut() = item.transpose()?;
    }
    Ok(field.borrow().clone())
}

fn saved_item(s: &Js, u: &Value) -> Result<SavedItem, Fail> {
    super::exposed_inventory_item::flush_mod_data(s)?;
    let item = read_item(u, |i| Ok(i.clone()))?;
    let raw = saved_bytes(s, &item, &item)?;
    Ok(SavedItem { item, raw })
}

/// The square's chargers of a chunk that is loaded.
pub(super) fn chunk_loaded(s: &Js, found: &[(At, usize)]) -> Result<(), Fail> {
    for (at, index) in found {
        if let Object::Userdata(u) = super::exposed_doors::object_at(s, *at, Some(*index))? {
            charger_of(s, map_object(&u)?)?;
        }
    }
    Ok(())
}

pub(super) fn chunk_gone(state: &super::exposed_methods::State, (wx, wy): (i32, i32)) {
    let all = state.chargers.0.borrow().clone();
    for c in all {
        let (x, y, _) = c.object.at;
        if (x.div_euclid(8), y.div_euclid(8)) == (wx, wy) {
            remove_from_world(state, &c);
        }
    }
}

/// zombie.iso.objects.IsoCarBatteryCharger.removeFromWorld
fn remove_from_world(state: &super::exposed_methods::State, c: &Rc<Charger>) {
    stop_charging_sound(state, c);
    let mut all = state.chargers.0.borrow_mut();
    all.retain(|o| !Rc::ptr_eq(o, c));
}

/// zombie.iso.objects.IsoCarBatteryCharger.startChargingSound
fn start_charging_sound(s: &Js, c: &Charger) {
    if !on_square(&c.object) || c.sound.get() == -1 {
        return;
    }
    let Some(audio) = s.state.audio.borrow().clone() else {
        return;
    };
    let mut a = audio.system.borrow_mut();
    let id = c.emitter.get().unwrap_or_else(|| {
        let (x, y, z) = c.object.at;
        let id = a.get_free_emitter_at(x as f32 + 0.5, y as f32 + 0.5, z as f32);
        c.emitter.set(Some(id));
        a.take_ownership_of_emitter(id);
        id
    });
    let (e, core) = a.emitter(id);
    if !e.is_playing(c.sound.get()) {
        let sound = e.play_sound(core, "CarBatteryChargerRunning");
        c.sound.set(if sound == 0 { -1 } else { sound });
    }
    e.tick(core);
}

/// zombie.iso.objects.IsoCarBatteryCharger.stopChargingSound
fn stop_charging_sound(state: &super::exposed_methods::State, c: &Charger) {
    if let (Some(id), Some(audio)) = (c.emitter.take(), state.audio.borrow().clone()) {
        let mut a = audio.system.borrow_mut();
        let (e, core) = a.emitter(id);
        e.stop_or_trigger_sound(core, c.sound.get());
        c.sound.set(0);
        a.return_ownership_of_emitter(id);
    }
}

pub(super) fn update_all(s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
    let all = s.state.chargers.0.borrow().clone();
    let mut first = Ok(());
    for c in all {
        if !on_square(&c.object) {
            // made by Lua and not placed yet, or taken away
            if c.placed.get() {
                remove_from_world(&s.state, &c);
            }
            continue;
        }
        c.placed.set(true);
        if state(s, &c.object).is_err() {
            remove_from_world(&s.state, &c);
        } else if let Err(e) = update(s, t, &c) {
            first = first.and(Err(e));
        }
    }
    first
}

/// zombie.iso.objects.IsoCarBatteryCharger.update
fn update(s: &Js, t: &mut KahluaThread, c: &Charger) -> Result<(), Fail> {
    let at = c.object.at;
    let before = state(s, &c.object)?;
    let mut now = before.clone();
    let battery = held(&c.battery, &now.battery)?.filter(|u| u.class().name == DRAINABLE);
    let Some(battery) = battery else {
        *c.battery.borrow_mut() = None;
        now.battery = None;
        now.last_update = -1.0;
        now.activated = false;
        return settle(s, c, &before, now);
    };
    if now.activated {
        let has_room = on(s, &c.object, |q, _, _, _| Ok(room_index(q).is_some()))?;
        let powered = super::object_power::have_electricity(s, at)?
            || super::world_object::grid_power(s, at)? && has_room;
        now.activated = powered;
    }
    if !now.activated {
        now.last_update = -1.0;
        return settle(s, c, &before, now);
    }
    start_charging_sound(s, c);
    let uses = number(method(s, t, &battery, "getCurrentUsesFloat", &[])?)? as f32;
    if uses >= 1.0 {
        return Ok(());
    }
    let world_age = world_age_hours(s) as f32;
    now.last_update = check_hours(now.last_update, world_age);
    let elapsed = world_age - now.last_update;
    if elapsed > 0.0 {
        let max = number(method(s, t, &battery, "getMaxUses", &[])?)? as i32;
        let charge = (max as f32 * (uses + now.charge_rate * elapsed).min(1.0)) as i32;
        let charge = Object::Number(f64::from(charge));
        method(s, t, &battery, "setCurrentUses", &[charge])?;
        now.last_update = world_age;
        now.battery = Some(saved_item(s, &battery)?);
    }
    if now == before {
        return Ok(());
    }
    let tell = before.last_update < 0.0 || now.last_update - c.told.get() >= 1.0 / 60.0;
    set_state(s, c, now, tell)
}

/// The end of an update of a charger that is off.
fn settle(s: &Js, c: &Charger, before: &ChargerSave, now: ChargerSave) -> Result<(), Fail> {
    stop_charging_sound(&s.state, c);
    if now == *before {
        return Ok(());
    }
    let switched = now.activated != before.activated;
    set_state(s, c, now, true)?;
    if switched {
        super::generator::update_generator(s, c.object.at)?;
    }
    Ok(())
}

fn number(o: Object) -> Result<f64, Fail> {
    match o {
        Object::Number(v) => Ok(v),
        _ => Err(npe()),
    }
}

fn illegal(class: &str, message: &str) -> Fail {
    Fail::Lua(Throwable::runtime(format!("java.lang.{class}: {message}")))
}

pub(super) fn static_method(name: &str) -> Option<Imp> {
    Some(match name {
        // (item, cell, square). NOT PORTED: (cell), which only the loader calls
        "new" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            if cf.get(0).is_nil() {
                return Err(npe());
            }
            let item = item_arg(cf, 0)?;
            let q = square_arg(cf, 2)?;
            let q = q.as_any().downcast_ref::<GridSquareObject>();
            let q = q.ok_or_else(npe)?;
            let mut object = IsoObject::new(ObjectKind::IsoCarBatteryCharger, None);
            object.save.get_or_insert_default().class = ClassSave::Charger(Box::new(ChargerSave {
                item: Some(saved_item(s, &item)?),
                ..ChargerSave::default()
            }));
            let o = MapObjectObject::loose((q.x, q.y, q.z), CLASS);
            *o.loose.object.borrow_mut() = Some(Box::new(object));
            *charger_of(s, &o)?.item.borrow_mut() = Some(item);
            ret(cf, Object::Userdata(o))
        },
        _ => return None,
    })
}

fn ret_item(
    cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
    item: Option<Value>,
) -> super::exposer::Ret {
    ret(cf, item.map_or(Object::Nil, Object::Userdata))
}

pub(super) fn charger_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = charger_of(s, map_object(&receiver(cf)?)?)?;
            ret_item(cf, held(&c.item, &state(s, &c.object)?.item)?)
        },
        "getBattery" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = charger_of(s, map_object(&receiver(cf)?)?)?;
            ret_item(cf, held(&c.battery, &state(s, &c.object)?.battery)?)
        },
        "setBattery" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let c = charger_of(s, map_object(&receiver(cf)?)?)?;
            let mut v = state(s, &c.object)?;
            let battery = match cf.get(1) {
                Object::Nil => None,
                _ => Some(item_arg(cf, 1)?),
            };
            if let Some(b) = &battery {
                if b.class().name != DRAINABLE {
                    let why = "battery isn't DrainableComboItem";
                    return Err(illegal("IllegalArgumentException", why));
                }
                if held(&c.battery, &v.battery)?.is_some() {
                    let why = "battery already inserted";
                    return Err(illegal("IllegalStateException", why));
                }
            }
            v.battery = battery.as_ref().map(|b| saved_item(s, b)).transpose()?;
            *c.battery.borrow_mut() = battery;
            set_state(s, &c, v, true)?;
            Ok(0)
        },
        "isActivated" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = state(s, map_object(&receiver(cf)?)?)?;
            ret_bool(cf, v.activated)
        },
        "setActivated" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let on = bool_arg(cf, 1)?;
            let c = charger_of(s, map_object(&receiver(cf)?)?)?;
            let mut v = state(s, &c.object)?;
            v.activated = on;
            set_state(s, &c, v, true)?;
            super::generator::update_generator(s, c.object.at)?;
            Ok(0)
        },
        "getChargeRate" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = state(s, map_object(&receiver(cf)?)?)?;
            ret_float(cf, v.charge_rate)
        },
        "setChargeRate" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let rate = float_arg(cf, 1)?;
            if rate <= 0.0 {
                return Err(illegal("IllegalArgumentException", "chargeRate <= 0.0f"));
            }
            let c = charger_of(s, map_object(&receiver(cf)?)?)?;
            let mut v = state(s, &c.object)?;
            v.charge_rate = rate;
            set_state(s, &c, v, true)?;
            Ok(0)
        },
        // IsoCarBatteryCharger.getTexture: the picture `configureSprite` gives the charger, which the original has from
        // its first frame on
        "getTexture" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let c = charger_of(s, map_object(&receiver(cf)?)?)?;
            let item = held(&c.item, &state(s, &c.object)?.item)?.ok_or_else(npe)?;
            let icon = super::container_items::with_script_and_all(s, &item, |_, i, _| {
                script_str(i, "icon").map(str::to_string)
            })?;
            let world = icon.map(|i| format!("media/inventory/world/WItem_{i}.png"));
            let texture = match world {
                Some(name) => super::instance_item::shared_texture(s, &name)?,
                None => None,
            };
            let texture = match texture {
                Some(v) => super::exposed_game::texture_object(s, &v),
                None => method(s, t, &item, "getTex", &[])?,
            };
            ret(cf, texture)
        },
        _ => return None,
    })
}
