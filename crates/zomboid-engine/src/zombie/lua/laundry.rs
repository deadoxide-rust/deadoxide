//! zombie.iso.objects.IsoClothingWasher, IsoClothingDryer and IsoCombinationWasherDryer (ClothingWasherLogic and
//! ClothingDryerLogic) in the menu session: what Lua switches, and what a machine that runs does to what is in it.
//!
//! NOT PORTED: a mode's change of the container's button before the next look.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::appliances::world_age_hours;
use super::container_items::with_script_and_all;
use super::exposed_doors::{change_at, map_object, on, receiver, request, WorldRequest};
use super::exposed_inventory_item::{blood_parts, part_sum, write_item};
use super::exposed_methods::{npe, want_args, State};
use super::exposed_player::MapObjectObject;
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_garment::set_part_byte;
use super::item_place::{item_of, read_item, values_of};
use super::world_object::{call, use_fluid, water_amount};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::audio::audio_system::EmitterOwner;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::item_picker_roll::{
    script_actual_weight, script_complex, script_str,
};
use crate::zombie::inventory::runtime::food::check_hours;
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_object::ObjectKind;

type Js = Rc<JavaStatics>;
type Value = Rc<dyn Userdata>;

/// A machine with the fields its save does not hold.
pub struct Machine {
    object: Rc<MapObjectObject>,
    /// `alreadyExecuted` and `startTime` of the logic in use
    started: Cell<Option<f32>>,
    cycle_finished: Cell<bool>,
    /// ClothingDryerLogic.lastUpdate
    dryer_last_update: Cell<f32>,
    emitter: EmitterOwner,
    sound: Cell<i64>,
}

/// IsoCell.processIsoObject, its washers and dryers
#[derive(Default)]
pub struct Machines(RefCell<Vec<Rc<Machine>>>);

fn machine_of(s: &Js, o: &MapObjectObject) -> Result<Rc<Machine>, Fail> {
    let me = o.weak().upgrade().ok_or_else(npe)?;
    let mut all = s.state.machines.0.borrow_mut();
    if let Some(v) = all.iter().find(|v| Rc::ptr_eq(&v.object, &me)) {
        return Ok(v.clone());
    }
    let v = Rc::new(Machine {
        object: me,
        started: Cell::new(None),
        cycle_finished: Cell::new(false),
        dryer_last_update: Cell::new(-1.0),
        emitter: Default::default(),
        sound: Cell::new(-1),
    });
    all.push(v.clone());
    Ok(v)
}

/// The fields a save holds, as the constructor leaves them for a machine of the map.
#[derive(Clone, Copy, PartialEq)]
struct Saved {
    combo: bool,
    /// the dryer's logic is the one in use
    dryer: bool,
    washer_on: bool,
    washer_last_update: f32,
    dryer_on: bool,
}

impl Saved {
    fn activated(self) -> bool {
        if self.dryer {
            self.dryer_on
        } else {
            self.washer_on
        }
    }

    fn set_activated(&mut self, v: bool) {
        if self.dryer {
            self.dryer_on = v;
        } else {
            self.washer_on = v;
        }
    }

    fn class(self) -> ClassSave {
        if self.combo {
            ClassSave::WasherDryer {
                dryer: self.dryer,
                washer_activated: self.washer_on,
                washer_last_update: self.washer_last_update,
                dryer_activated: self.dryer_on,
            }
        } else if self.dryer {
            ClassSave::Dryer {
                activated: self.dryer_on,
            }
        } else {
            ClassSave::Washer {
                activated: self.washer_on,
                last_update: self.washer_last_update,
            }
        }
    }
}

fn saved(s: &Js, o: &MapObjectObject) -> Result<Saved, Fail> {
    on(s, o, |_, o, _, _| {
        let mut v = Saved {
            combo: matches!(o.kind, ObjectKind::IsoCombinationWasherDryer),
            dryer: matches!(o.kind, ObjectKind::IsoClothingDryer),
            washer_on: false,
            washer_last_update: -1.0,
            dryer_on: false,
        };
        if !v.combo && !v.dryer && !matches!(o.kind, ObjectKind::IsoClothingWasher) {
            return Err(npe());
        }
        match o.save.as_ref().map(|v| &v.class) {
            Some(&ClassSave::Washer {
                activated,
                last_update,
            }) => (v.washer_on, v.washer_last_update) = (activated, last_update),
            Some(&ClassSave::Dryer { activated }) => v.dryer_on = activated,
            Some(&ClassSave::WasherDryer {
                dryer,
                washer_activated,
                washer_last_update,
                dryer_activated,
            }) => {
                v.dryer = dryer;
                v.washer_on = washer_activated;
                v.washer_last_update = washer_last_update;
                v.dryer_on = dryer_activated;
            }
            _ => {}
        }
        Ok(v)
    })
}

fn set_saved(s: &Js, o: &MapObjectObject, v: Saved) -> Result<(), Fail> {
    if saved(s, o)? == v {
        return Ok(());
    }
    let class = v.class();
    let (at, index) = (o.at, o.index.get());
    change_at(s, at, index, |o| {
        o.save.get_or_insert_default().class = class.clone();
    })?;
    request(
        s,
        WorldRequest::Class {
            at,
            index,
            class: Box::new(class),
        },
    );
    Ok(())
}

/// ClothingWasherLogic.setActivated / ClothingDryerLogic.setActivated of the logic in use
fn set_activated(s: &Js, m: &Machine, activated: bool) -> Result<(), Fail> {
    let mut v = saved(s, &m.object)?;
    let changed = activated != v.activated();
    v.set_activated(activated);
    set_saved(s, &m.object, v)?;
    if changed {
        m.started.set(None);
        super::generator::update_generator(s, m.object.at)?;
    }
    Ok(())
}

/// ClothingWasherLogic.cycleFinished / ClothingDryerLogic.cycleFinished: after 90 minutes of the world
fn cycle_finished(s: &Js, m: &Machine) -> Result<(), Fail> {
    if !saved(s, &m.object)?.activated() {
        return Ok(());
    }
    let now = world_age_hours(s) as f32;
    let start = m.started.get().unwrap_or(now);
    m.started.set(Some(start));
    if ((((now - start) * 60.0) as i32) as f32) < 90.0 {
        return Ok(());
    }
    m.cycle_finished.set(true);
    set_activated(s, m, false)
}

/// `getContainerByType("clothingwasher" | "clothingdryer")`
fn container(s: &Js, o: &MapObjectObject, dryer: bool) -> Result<Option<Value>, Fail> {
    let name = if dryer {
        "clothingdryer"
    } else {
        "clothingwasher"
    };
    for c in o.containers(s)? {
        if c.c.borrow().r#type == name {
            let c: Value = c.clone();
            return Ok(Some(c));
        }
    }
    Ok(None)
}

/// ClothingWasherLogic.hasNoisyItems: shoes, or five units of weight that is not clothing
fn has_noisy_items(s: &Js, c: &Value) -> Result<bool, Fail> {
    let mut weight = 0.0f32;
    for item in values_of(c)? {
        let (clothing, shoes, w) = with_script_and_all(s, &item, |i, script, _| {
            let location = script_complex(script, "bodylocation");
            (
                matches!(i.kind, ItemKind::Clothing(..)),
                location.is_some_and(|v| v.trim().eq_ignore_ascii_case("base:shoes")),
                i.custom_weight
                    .unwrap_or_else(|| script_actual_weight(script)),
            )
        })?;
        if !clothing {
            weight += w;
        } else if shoes {
            return Ok(true);
        }
    }
    Ok(weight >= 5.0)
}

/// updateSound of both logics, with the noise the zombies hear
fn update_sound(s: &Js, m: &Machine, dryer: bool, c: &Value) -> Result<(), Fail> {
    let (running, finished) = if dryer {
        ("ClothingDryerRunning", "ClothingDryerFinished")
    } else {
        ("ClothingWasherRunning", "ClothingWasherFinished")
    };
    let activated = saved(s, &m.object)?.activated();
    let (x, y, z) = m.object.at;
    let loaded = activated && !dryer && has_noisy_items(s, c)?;
    if let Some(audio) = s.state.audio.borrow().clone() {
        let mut a = audio.system.borrow_mut();
        if activated && m.sound.get() == -1 {
            let id = a.get_free_emitter_at(x as f32 + 0.5, y as f32 + 0.5, z as f32);
            m.emitter.set(Some(id));
            a.set_emitter_owner(id, &m.emitter);
            let (e, core) = a.emitter(id);
            m.sound.set(e.play_sound(core, running));
            if !dryer {
                let v = if loaded { 1.0 } else { 0.0 };
                e.set_parameter_value_by_name(core, m.sound.get(), "ClothingWasherLoaded", v);
            }
        } else if !activated && m.sound.get() != -1 {
            if let Some(id) = m.emitter.get() {
                let (e, core) = a.emitter(id);
                e.stop_sound(core, m.sound.get());
                if m.cycle_finished.replace(false) {
                    e.play_sound(core, finished);
                }
            }
            m.sound.set(-1);
        }
    }
    if activated {
        let radius = if !dryer && has_noisy_items(s, c)? {
            20
        } else {
            10
        };
        s.state.vehicles.add_world_sound([x, y, z], radius, 10);
    }
    Ok(())
}

/// IsoObject.isItemAllowedInContainer and isRemoveItemAllowedFromContainer of ClothingWasherLogic and
/// ClothingDryerLogic (the combination asks the logic in use). `remove`: the second one, `empty` the container's.
pub(super) fn allows(
    s: &Js,
    o: &MapObjectObject,
    c: &Value,
    remove: Option<bool>,
) -> Result<bool, Fail> {
    let v = saved(s, o)?;
    let own = container(s, o, v.dryer)?.is_some_and(|own| Rc::ptr_eq(&own, c));
    Ok(match remove {
        None => own && !v.activated(),
        // the washer's asks the container first, the dryer's only when it holds something
        Some(empty) if !v.dryer => own && (empty || !v.activated()),
        Some(empty) => !(!empty && v.activated()) && own,
    })
}

/// `update` of the logic in use
fn update(s: &Js, t: &mut KahluaThread, m: &Machine) -> Result<(), Fail> {
    let o = &m.object;
    let dryer = saved(s, o)?.dryer;
    let Some(c) = container(s, o, dryer)? else {
        return Ok(());
    };
    if !super::object_power::check_object_powered(s, o)? {
        set_activated(s, m, false)?;
    }
    update_sound(s, m, dryer, &c)?;
    cycle_finished(s, m)?;
    let u: Value = o.clone();
    if !dryer && saved(s, o)?.activated() && water_amount(s, t, &u)? <= 0.0 {
        set_activated(s, m, false)?;
    }
    let mut v = saved(s, o)?;
    if !v.activated() {
        if dryer {
            m.dryer_last_update.set(-1.0);
        } else {
            v.washer_last_update = -1.0;
            set_saved(s, o, v)?;
        }
        return Ok(());
    }
    let now = world_age_hours(s) as f32;
    let last = check_hours(
        if dryer {
            m.dryer_last_update.get()
        } else {
            v.washer_last_update
        },
        now,
    );
    let minutes = ((now - last) * 60.0) as i32;
    let kept = if minutes >= 1 { now } else { last };
    if dryer {
        m.dryer_last_update.set(kept);
    } else {
        v.washer_last_update = kept;
        set_saved(s, o, v)?;
    }
    if minutes < 1 {
        return Ok(());
    }
    if dryer {
        for item in values_of(&c)? {
            dry(s, t, &c, &item, minutes)?;
        }
    } else {
        use_fluid(s, t, &u, minutes as f32)?;
        for item in values_of(&c)? {
            wash(s, t, &c, &item, minutes)?;
        }
    }
    Ok(())
}

/// The item of `ItemContainer.addItem(InventoryItemFactory.CreateItem(type))` in place of `item`
fn replace(s: &Js, t: &mut KahluaThread, c: &Value, item: &Value, ty: &str) -> Result<(), Fail> {
    const CONTAINER: &str = "zombie.inventory.ItemContainer";
    let c = Object::Userdata(c.clone());
    call(s, t, CONTAINER, "AddItem", &[c.clone(), Object::str(ty)])?;
    call(
        s,
        t,
        CONTAINER,
        "Remove",
        &[c, Object::Userdata(item.clone())],
    )?;
    Ok(())
}

/// ClothingDryerLogic.update of one item
fn dry(s: &Js, t: &mut KahluaThread, c: &Value, item: &Value, minutes: i32) -> Result<(), Fail> {
    let at = item_of(item)?.place();
    write_item(&at, |i| {
        if let ItemKind::Clothing(v, _) = &mut i.kind {
            if v.wetness > 0.0 {
                v.wetness = (v.wetness - minutes as f32).clamp(0.0, 100.0);
            }
        }
    })?;
    let (wet, when_dry, cooldown) = with_script_and_all(s, item, |i, script, _| {
        (
            crate::zombie::inventory::item_picker_roll::script_bool(script, "isWet"),
            script_str(script, "itemWhenDry").map(str::to_string),
            i.wet_cooldown,
        )
    })?;
    let Some(when_dry) = when_dry.filter(|_| wet) else {
        return Ok(());
    };
    let cooldown = cooldown - (minutes * 250) as f32;
    write_item(&at, |i| i.wet_cooldown = cooldown)?;
    if cooldown <= 0.0 {
        replace(s, t, c, item, &when_dry)?;
    }
    Ok(())
}

fn number_of(i: &InventoryItem, key: &str) -> Option<f64> {
    let entries = i.table.iter().flat_map(|t| t.entries.iter());
    let is = |k: &LuaValue| matches!(k, LuaValue::String(k) if k == key);
    entries.filter(|(k, _)| is(k)).find_map(|(_, v)| match v {
        LuaValue::Number(v) => Some(*v),
        _ => None,
    })
}

fn set_number(i: &mut InventoryItem, key: &str, v: f64) {
    let t = i.table.get_or_insert_default();
    let is = |k: &LuaValue| matches!(k, LuaValue::String(k) if k == key);
    match t.entries.iter_mut().find(|(k, _)| is(k)) {
        Some(e) => e.1 = LuaValue::Number(v),
        None => t
            .entries
            .push((LuaValue::String(key.into()), LuaValue::Number(v))),
    }
}

/// ClothingWasherLogic.removeBlood / removeDirt: `setBlood(part, getBlood(part) - amount / 100)` of every part that
/// has some
fn remove_from_parts(bytes: &mut Option<[i8; 18]>, amount: f32) {
    let Some(parts) = bytes else {
        return;
    };
    for b in parts {
        let v = f32::from(*b as u8) / 255.0;
        if v > 0.0 {
            *b = ((v - amount / 100.0).clamp(0.0, 1.0) * 255.0) as u8 as i8;
        }
    }
}

/// ClothingWasherLogic.update of one item
fn wash(s: &Js, t: &mut KahluaThread, c: &Value, item: &Value, minutes: i32) -> Result<(), Fail> {
    super::exposed_inventory_item::flush_mod_data(s)?;
    let (parts, after) = with_script_and_all(s, item, |_, script, _| {
        let after = script_complex(script, "itemaftercleaning");
        (blood_parts(script), after.map(|v| v.trim().to_string()))
    })?;
    let parts = parts?;
    let at = item_of(item)?.place();
    let clothing = read_item(item, |i| Ok(matches!(i.kind, ItemKind::Clothing(..))))?;
    if clothing {
        let amount = (minutes * 2) as f32;
        return write_item(&at, |i| {
            let ItemKind::Clothing(k, _) = &mut i.kind else {
                return;
            };
            // `getBloodlevel() > 0`: the total the item keeps, not its parts; removeBlood ends in calcTotalBloodLevel
            if let (Some(v), Some(parts)) = (&mut i.visual, &parts) {
                let level =
                    |b: &Option<[i8; 18]>| part_sum(b, parts, 100.0) / parts.len().max(1) as f32;
                if k.blood_level.unwrap_or(0.0) > 0.0 {
                    remove_from_parts(&mut v.blood, amount);
                    k.blood_level = Some(level(&v.blood));
                }
                if k.dirtyness.unwrap_or(0.0) > 0.0 {
                    remove_from_parts(&mut v.dirt, amount);
                    k.dirtyness = Some(level(&v.dirt));
                }
            }
            k.wetness = 100.0;
        });
    }
    if let Some(after) = after {
        let progress = read_item(item, |i| Ok(number_of(i, "CleaningProgress")))?;
        match progress {
            None => write_item(&at, |i| {
                set_number(i, "CleaningProgress", f64::from(minutes) * 3.0)
            })?,
            // the replaced item is not looked at again
            Some(p) if p >= 100.0 => return replace(s, t, c, item, &after),
            Some(p) => write_item(&at, |i| {
                set_number(i, "CleaningProgress", p + f64::from(minutes * 2))
            })?,
        }
    }
    let Some(parts) = parts else {
        return Ok(());
    };
    write_item(&at, |i| {
        if let (ItemKind::Container(_), Some(v)) = (&i.kind, &mut i.visual) {
            // InventoryContainer.getBloodLevel: the sum of the covered parts
            let level = part_sum(&v.blood, &parts, 1.0);
            if level > 0.0 {
                // setBloodLevel: every covered part takes that one value, clamped
                for &part in &parts {
                    set_part_byte(&mut v.blood, part, level - (minutes * 2) as f32 / 100.0);
                }
            }
        }
    })
}

/// IsoCombinationWasherDryer.setModeWasher / setModeDryer: the other logic is switched off
fn set_mode(s: &Js, t: &mut KahluaThread, m: &Machine, dryer: bool) -> Result<(), Fail> {
    let v = saved(s, &m.object)?;
    if v.dryer == dryer {
        return Ok(());
    }
    // switchModeOff: setActivated(false), its sound stops
    let c = container(s, &m.object, v.dryer)?;
    set_activated(s, m, false)?;
    if let Some(c) = &c {
        update_sound(s, m, v.dryer, c)?;
    }
    m.cycle_finished.set(false);
    let mut now = saved(s, &m.object)?;
    now.dryer = dryer;
    set_saved(s, &m.object, now)?;
    if let Some(c) = c {
        let name = if dryer {
            "clothingdryer"
        } else {
            "clothingwasher"
        };
        call(
            s,
            t,
            "zombie.inventory.ItemContainer",
            "setType",
            &[Object::Userdata(c), Object::str(name)],
        )?;
    }
    let env = s.env()?;
    s.events
        .trigger_event("OnContainerUpdate", &env, t, &[])
        .map_err(Fail::Lua)?;
    Ok(())
}

/// The machines of a chunk that came in and that were saved running.
pub(super) fn add_to_world(s: &Js, found: &[((i32, i32, i32), usize)]) -> Result<(), Fail> {
    for (at, index) in found {
        let u = super::exposed_doors::object_at(s, *at, Some(*index))?;
        let Object::Userdata(u) = u else {
            continue;
        };
        let o = map_object(&u)?;
        if saved(s, o)?.activated() {
            machine_of(s, o)?;
        }
    }
    Ok(())
}

/// `update` of every machine. One off its square, or whose chunk is gone, leaves.
pub(super) fn update_all(s: &Js, t: &mut KahluaThread) -> Result<(), Fail> {
    let all = s.state.machines.0.borrow().clone();
    let mut first = Ok(());
    for m in all {
        if saved(s, &m.object).is_err() {
            remove_from_world(&s.state, &m);
        } else if let Err(e) = update(s, t, &m) {
            first = first.and(Err(e));
        }
    }
    first
}

fn remove_from_world(state: &State, m: &Rc<Machine>) {
    if let (Some(id), Some(audio)) = (m.emitter.take(), state.audio.borrow().clone()) {
        let mut a = audio.system.borrow_mut();
        let (e, core) = a.emitter(id);
        e.stop_all(core);
    }
    state.machines.0.borrow_mut().retain(|o| !Rc::ptr_eq(o, m));
}

/// The machines of a chunk that is gone or replaced leave.
pub(super) fn chunk_gone(state: &State, (wx, wy): (i32, i32)) {
    let all = state.machines.0.borrow().clone();
    for m in all {
        if (m.object.at.0.div_euclid(8), m.object.at.1.div_euclid(8)) == (wx, wy) {
            remove_from_world(state, &m);
        }
    }
}

/// Methods of the three machines.
pub(super) fn machine_method(name: &str) -> Option<Imp> {
    Some(match name {
        "setActivated" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 1)?;
            let m = machine_of(s, map_object(&receiver(cf)?)?)?;
            set_activated(s, &m, b)?;
            Ok(0)
        },
        "setModeWasher" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let m = machine_of(s, map_object(&receiver(cf)?)?)?;
            set_mode(s, t, &m, false)?;
            Ok(0)
        },
        "setModeDryer" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let m = machine_of(s, map_object(&receiver(cf)?)?)?;
            set_mode(s, t, &m, true)?;
            Ok(0)
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ItemVisual.setBlood clamps to 0..1 and truncates to a byte
    #[test]
    fn washing_takes_blood_from_the_parts_that_have_it() {
        let mut parts = [0i8; 18];
        parts[1] = -1; // 255: 1.0
        parts[2] = 3;
        let mut v = Some(parts);
        remove_from_parts(&mut v, 2.0);
        let v = v.expect("parts");
        assert_eq!(v[0], 0);
        assert_eq!(v[1] as u8, 249);
        assert_eq!(v[2], 0);
    }
}
