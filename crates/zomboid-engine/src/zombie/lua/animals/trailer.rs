//! The animals a vehicle carries (zombie.vehicles.BaseVehicle.animals). The live animals own them; the vehicle keeps
//! their saved bytes (`VehicleObject::animals`), which follow every change and are taken again each minute.
//!
//! NOT PORTED: `updateVocalProperties` (their sounds follow the others'), `needPartsUpdate`.
use std::rc::Rc;

use super::super::exposed_doors::{as_player, map_object};
use super::super::exposed_methods::{
    float_arg, int_arg, npe, ret, ret_bool, ret_float, this, want_args,
};
use super::super::exposed_player::MapObjectObject;
use super::super::exposer::{Fail, Imp, JavaStatics};
use super::super::item_place::{hand, remove, set_hand};
use super::super::vehicles::vehicle::VehicleObject;
use super::super::vehicles::Cx;
use super::animal::AnimalObject;
use super::objects::list;
use super::{corpse, inventory, now_millis, object, on_all, on_animal, with_live};
use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::animals::iso_animal::IsoAnimal;
use crate::zombie::characters::animals::live::ground::Key;
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::chunk_save::WORLD_VERSION;

fn id_of(v: &VehicleObject) -> i32 {
    i32::from(v.vehicle_id.get())
}

/// `animals`, read from the save the first time
fn animals(s: &Rc<JavaStatics>, t: &mut KahluaThread, v: &VehicleObject) -> Result<Vec<Key>, Fail> {
    let id = id_of(v);
    let known = s.state.live_animals.trailers.borrow().get(&id).cloned();
    if let Some(all) = known {
        return Ok(all);
    }
    let saved = v.animals.borrow().clone();
    let all = match saved {
        None => Vec::new(),
        Some((version, bytes)) => with_live(s, t, |live, cx| {
            let mut b = ByteBuffer::wrap(&bytes);
            let mut all = Vec::new();
            for _ in 0..b.get_int()? {
                let env = cx.tick.env;
                let a = IsoAnimal::load(&mut b, version, cx.defs, &env, cx.rand)?;
                let key = live.insert(a);
                if let Some(a) = live.get_mut(key) {
                    a.vehicle = Some(id);
                }
                all.push(key);
            }
            Ok(all)
        })?,
    };
    let mut trailers = s.state.live_animals.trailers.borrow_mut();
    trailers.insert(id, all.clone());
    Ok(all)
}

/// The animals' part of zombie.vehicles.BaseVehicle.save, into the vehicle
fn store(s: &Rc<JavaStatics>, v: &VehicleObject) -> Result<(), Fail> {
    let all = s
        .state
        .live_animals
        .trailers
        .borrow()
        .get(&id_of(v))
        .cloned();
    let Some(all) = all else { return Ok(()) };
    let saved = if all.is_empty() {
        None
    } else {
        let now = now_millis(s);
        let mut w = ByteBufferWriter::new();
        w.put_int(all.len() as i32);
        for key in all {
            let table = super::mod_data(s, key)?;
            on_animal(s, key, |a| {
                a.animal.mod_data = super::super::exposed_global_objects::saved_table(&table, None);
                a.animal.save(&mut w, false, now);
            })?;
        }
        Some((WORLD_VERSION, w.bytes().to_vec()))
    };
    *v.animals.borrow_mut() = saved;
    Ok(())
}

fn change(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    v: &VehicleObject,
    f: impl FnOnce(&mut Vec<Key>),
) -> Result<(), Fail> {
    animals(s, t, v)?;
    if let Some(all) = s
        .state
        .live_animals
        .trailers
        .borrow_mut()
        .get_mut(&id_of(v))
    {
        f(all);
    }
    store(s, v)
}

/// zombie.vehicles.BaseVehicle.recalcAnimalSize
pub(super) fn total_size(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    v: &VehicleObject,
) -> Result<f32, Fail> {
    let mut total = 0.0f32;
    for key in animals(s, t, v)? {
        total += on_animal(s, key, |a| a.animal.get_animal_trailer_size())?;
    }
    Ok(total)
}

/// zombie.vehicles.BaseVehicle.addAnimalInTrailer(IsoAnimal)
pub(super) fn add(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    v: &VehicleObject,
    key: Key,
) -> Result<(), Fail> {
    let (x, y) = {
        let m = v.moving.borrow();
        (m.x, m.y)
    };
    let id = id_of(v);
    with_live(s, t, |live, _| {
        let mother = live.get(key).and_then(|a| a.mother);
        let mother = mother.and_then(|m| live.get(m)).map(|m| m.animal.animal_id);
        live.remove_from_world(key);
        let a = live.get_mut(key).ok_or("the animal is gone")?;
        if let Some(mother) = mother {
            a.animal.attach_back_to_mother = mother;
        }
        a.vehicle = Some(id);
        a.attached_player = None;
        a.current = None;
        (a.animal.x, a.animal.y) = (x, y);
        Ok(())
    })?;
    change(s, t, v, |all| all.push(key))
}

/// zombie.vehicles.BaseVehicle.addAnimalFromHandsInTrailer(IsoAnimal, IsoPlayer)
fn add_from_hands(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    v: &VehicleObject,
    key: Key,
    player: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let id = id_of(v);
    let animal_id = on_animal(s, key, |a| {
        a.vehicle = Some(id);
        a.in_container = false;
        a.animal.animal_id
    })?;
    change(s, t, v, |all| all.push(key))?;
    let c: Rc<dyn Userdata> = as_player(player)?.inventory.clone();
    if let Some(item) = inventory::find_item(s, t, &c, animal_id)? {
        remove(s, t, &c, &item)?;
        inventory::release(s, &item)?;
    }
    empty_hands(s, t, player)
}

/// `setPrimaryHandItem(null)` and `setSecondaryHandItem(null)`
fn empty_hands(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    player: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let p = as_player(player)?
        .inventory
        .owner
        .upgrade()
        .ok_or_else(npe)?;
    set_hand(s, t, &p, true, None)?;
    set_hand(s, t, &p, false, None)?;
    Ok(())
}

/// The live animal of a corpse, dead: what a trailer keeps of it
fn of_corpse(s: &Rc<JavaStatics>, t: &mut KahluaThread, body: &Object) -> Result<Key, Fail> {
    let key = corpse::animal_of(s, t, body)?;
    on_animal(s, key, |a| a.animal.set_health(0.0))?;
    Ok(key)
}

/// zombie.vehicles.BaseVehicle.removeAnimalFromTrailer: the animal beside the trailer, or its corpse
fn take_out(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    v: &VehicleObject,
    key: Key,
) -> Result<Object, Fail> {
    if !animals(s, t, v)?.contains(&key) {
        return Ok(Object::Nil);
    }
    let center = v.get_area_center(&Cx { s, t }, "AnimalEntry");
    let center = center.ok_or_else(npe)?;
    let z = pz_math::fastfloor(v.moving.borrow().z);
    let at = (
        pz_math::fastfloor(center.x),
        pz_math::fastfloor(center.y),
        z,
    );
    let (new, dead) = with_live(s, t, |live, cx| {
        let from = live.get(key).ok_or("the animal is gone")?.animal.clone();
        let kind = from.kind.clone().unwrap_or_default();
        let breed = from.data.breed.name.as_deref();
        let env = cx.tick.env;
        let mut a = IsoAnimal::new_of_breed(at, &kind, breed, cx.defs, &env, cx.rand)?;
        a.copy_from(&from);
        let new = live.insert(a);
        if let Some(a) = live.get_mut(new) {
            a.attach_back_to_mother_timer = 10000.0;
            a.current = cx.ground.loaded(at).then_some(at);
        }
        live.delete(key);
        Ok((new, from.health <= 0.0))
    })?;
    change(s, t, v, |all| all.retain(|k| *k != key))?;
    if dead {
        return Ok(Object::Userdata(corpse::make(s, t, new, false, true)?));
    }
    Ok(object(s, new))
}

/// zombie.vehicles.BaseVehicle.replaceGrownAnimalInTrailer
pub fn replace_grown(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    current: Key,
    grown: Key,
) -> Result<(), Fail> {
    let vehicle = {
        let mut trailers = s.state.live_animals.trailers.borrow_mut();
        let found = trailers.iter_mut().find(|(_, all)| all.contains(&current));
        let Some((id, all)) = found.filter(|(_, all)| !all.contains(&grown)) else {
            return Ok(());
        };
        for k in all.iter_mut().filter(|k| **k == current) {
            *k = grown;
        }
        *id
    };
    let v = i16::try_from(vehicle).ok();
    if let Some(v) = v.and_then(|id| s.state.vehicles.by_id(id)) {
        on_animal(s, grown, |a| a.vehicle = Some(vehicle))?;
        return change(s, t, &v, |_| ());
    }
    Ok(())
}

/// The animals' part of zombie.vehicles.BaseVehicle.update and removeFromWorld
pub fn tick(s: &Rc<JavaStatics>, t: &mut KahluaThread, store_all: bool) -> Result<(), Fail> {
    let vehicles: Vec<Rc<VehicleObject>> = s.state.vehicles.vehicles.borrow().clone();
    let gone: Vec<(i32, Vec<Key>)> = {
        let trailers = s.state.live_animals.trailers.borrow();
        let left = trailers
            .iter()
            .filter(|(id, _)| !vehicles.iter().any(|v| id_of(v) == **id));
        left.map(|(id, all)| (*id, all.clone())).collect()
    };
    for (id, all) in gone {
        s.state.live_animals.trailers.borrow_mut().remove(&id);
        on_all(s, |live| {
            for key in all {
                if live.get(key).is_some() {
                    live.delete(key);
                }
            }
        })?;
    }
    for v in vehicles {
        let keep = s
            .state
            .live_animals
            .trailers
            .borrow()
            .contains_key(&id_of(&v));
        if !keep && v.animals.borrow().is_none() {
            continue;
        }
        let at = {
            let m = v.moving.borrow();
            (m.x, m.y, pz_math::fastfloor(m.z) as f32)
        };
        for key in animals(s, t, &v)?.into_iter().rev() {
            with_live(s, t, |live, cx| {
                let Some(a) = live.get_mut(key) else {
                    return Ok(());
                };
                (a.animal.x, a.animal.y, a.animal.z) = at;
                live.update(key, cx)
            })?;
        }
        if store_all {
            store(s, &v)?;
        }
    }
    Ok(())
}

/// zombie.vehicles.BaseVehicle.crash: IsoAnimal.carCrash of each
pub fn crash(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    v: &VehicleObject,
    delta: f32,
    front: bool,
) -> Result<(), Fail> {
    for key in animals(s, t, v)? {
        on_all(s, |live| live.car_crash(key, delta, front))?;
    }
    Ok(())
}

/// The vehicle a method is called on
fn vehicle(cf: &FrameRef) -> Result<Rc<VehicleObject>, Fail> {
    let u = this::<VehicleObject>(cf)?;
    let v = u.as_any().downcast_ref::<VehicleObject>();
    v.and_then(|v| v.me.upgrade()).ok_or_else(npe)
}

/// The animal of an argument, or the corpse it is
enum Load {
    Live(Key),
    Dead(Object),
}

fn load_arg(o: Object) -> Result<Load, Fail> {
    let Object::Userdata(u) = &o else {
        return Err(npe());
    };
    if let Some(a) = u.as_any().downcast_ref::<AnimalObject>() {
        return Ok(Load::Live(a.key));
    }
    map_object(u)?.corpse.as_ref().ok_or_else(npe)?;
    Ok(Load::Dead(o))
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != "zombie.vehicles.BaseVehicle" {
        return None;
    }
    Some(match name {
        "getAnimals" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let all = animals(s, t, &*vehicle(cf)?)?;
            ret(cf, list(all.into_iter().map(|k| object(s, k)).collect()))
        },
        "getAnimalById" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let id = int_arg(cf, 1)?;
            for key in animals(s, t, &*vehicle(cf)?)? {
                if on_animal(s, key, |a| a.animal.animal_id)? == id {
                    return ret(cf, object(s, key));
                }
            }
            ret(cf, Object::Nil)
        },
        "getCurrentTotalAnimalSize" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let size = total_size(s, t, &*vehicle(cf)?)?;
            ret_float(cf, size)
        },
        // the sum is taken from the animals each time
        "setCurrentTotalAnimalSize" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            vehicle(cf)?;
            float_arg(cf, 1)?;
            Ok(0)
        },
        "canAddAnimalInTrailer" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let v = vehicle(cf)?;
            let size = match load_arg(cf.get(1))? {
                Load::Live(key) => on_animal(s, key, |a| a.animal.get_animal_trailer_size())?,
                Load::Dead(Object::Userdata(u)) => {
                    let o: &MapObjectObject = map_object(&u)?;
                    let table = o.mod_data(s)?;
                    KahluaTableImpl::rawget_float(&table, "animalTrailerSize").map_err(Fail::Lua)?
                }
                Load::Dead(_) => return Err(npe()),
            };
            let room = v.need_script()?.animal_trailer_size;
            let total = total_size(s, t, &v)?;
            ret_bool(cf, room >= total + size)
        },
        "addAnimalInTrailer" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let v = vehicle(cf)?;
            match load_arg(cf.get(1))? {
                Load::Live(key) => add(s, t, &v, key)?,
                Load::Dead(body) => {
                    let key = of_corpse(s, t, &body)?;
                    add(s, t, &v, key)?;
                    corpse::take_away(s, t, &body)?;
                }
            }
            Ok(0)
        },
        "addAnimalFromHandsInTrailer" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let v = vehicle(cf)?;
            let Object::Userdata(player) = cf.get(2) else {
                return Err(npe());
            };
            match load_arg(cf.get(1))? {
                Load::Live(key) => add_from_hands(s, t, &v, key, &player)?,
                Load::Dead(body) => {
                    let key = of_corpse(s, t, &body)?;
                    let p = as_player(&player)?.inventory.owner.upgrade();
                    let p = p.ok_or_else(npe)?;
                    if let Some(item) = hand(&p, true)? {
                        let c: Rc<dyn Userdata> = p.inventory.clone();
                        remove(s, t, &c, &item)?;
                    }
                    empty_hands(s, t, &player)?;
                    add(s, t, &v, key)?;
                }
            }
            Ok(0)
        },
        "removeAnimalFromTrailer" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let v = vehicle(cf)?;
            let key = super::animal::arg(cf, 1)?;
            let out = take_out(s, t, &v, key)?;
            ret(cf, out)
        },
        "replaceGrownAnimalInTrailer" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            vehicle(cf)?;
            let (current, grown) = (super::animal::arg(cf, 1)?, super::animal::arg(cf, 2)?);
            replace_grown(s, t, current, grown)?;
            Ok(0)
        },
        _ => return None,
    })
}
