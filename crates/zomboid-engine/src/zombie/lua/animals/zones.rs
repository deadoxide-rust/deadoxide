//! zombie.iso.areas.DesignationZoneAnimal as a Lua value: a number ([`ZoneId`]) of the live animals' zones. The base
//! class's list (`DesignationZone.allZones`) is the same one here: the game makes no other kind of zone.
use std::collections::HashMap;
use std::rc::Rc;

use super::super::exposed_doors::square_or_nil;
use super::super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_int, ret_str, string_arg,
    string_arg_nn, this, type_error, want_args, ArrayListObject,
};
use super::super::exposed_player::{xyz, MapObjectObject};
use super::super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::objects::{list, object_of};
use super::{object, on_all, with_live};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::characters::animals::live::ground::{ItemKey, Square};
use crate::zombie::characters::animals::live::zones::{DesignationZoneAnimal, ZoneId, ZONE_TYPE};
use crate::zombie::characters::animals::live::LiveAnimals;

pub const ZONE: &str = "zombie.iso.areas.DesignationZoneAnimal";
const BASE: &str = "zombie.iso.areas.DesignationZone";

pub struct ZoneValue(ZoneId);

impl Userdata for ZoneValue {
    fn class(&self) -> &'static JavaClass {
        class_named(ZONE)
    }
    fn java_to_string(&self) -> String {
        format!("{ZONE}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The Lua value of each zone, by the bits of its id: Lua compares them by identity
#[derive(Default)]
pub struct ZoneObjects(HashMap<u64, Rc<ZoneValue>>);

pub fn zone_object(s: &Rc<JavaStatics>, id: ZoneId) -> Object {
    let mut all = s.state.live_animals.zone_objects.borrow_mut();
    let o = (all.0)
        .entry(id.to_bits())
        .or_insert_with(|| Rc::new(ZoneValue(id)));
    Object::Userdata(o.clone())
}

pub fn object_or_nil(s: &Rc<JavaStatics>, id: Option<ZoneId>) -> Object {
    id.map_or(Object::Nil, |id| zone_object(s, id))
}

fn zone_arg(cf: &FrameRef, i: i32) -> Result<Option<ZoneId>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => match u.as_any().downcast_ref::<ZoneValue>() {
            Some(z) => Ok(Some(z.0)),
            None => Err(type_error(ZONE, &Object::Userdata(u.clone()))),
        },
        o => Err(type_error(ZONE, &o)),
    }
}

fn id_of(cf: &FrameRef) -> Result<ZoneId, Fail> {
    this::<ZoneValue>(cf)?;
    zone_arg(cf, 0)?.ok_or_else(npe)
}

/// A field of the zone; a zone that was removed answers nothing here, where the original still has the object
fn field<R>(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&mut DesignationZoneAnimal) -> R,
) -> Result<R, Fail> {
    let id = id_of(cf)?;
    on_all(s, |live| live.zone_mut(id).map(f))?.ok_or_else(npe)
}

fn all<R>(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&LiveAnimals, ZoneId) -> R,
) -> Result<R, Fail> {
    let id = id_of(cf)?;
    on_all(s, |live| f(live, id))
}

fn objects(s: &Rc<JavaStatics>, at: Vec<Square>, class: &str) -> Result<Object, Fail> {
    let mut found = Vec::new();
    for at in at {
        if super::is_loaded(s, at)? {
            found.extend(object_of(s, at, class)?.map(Object::Userdata));
        }
    }
    Ok(list(found))
}

fn hutches(s: &Rc<JavaStatics>, at: Vec<Square>) -> Result<Object, Fail> {
    let mut found = Vec::new();
    for at in at {
        if super::is_loaded(s, at)? {
            match super::hutch::object_at(s, Some(at))? {
                Object::Nil => {}
                o => found.push(o),
            }
        }
    }
    Ok(list(found))
}

/// The IsoWorldInventoryObjects of the items
fn world_items(s: &Rc<JavaStatics>, items: Vec<ItemKey>) -> Result<Object, Fail> {
    let mut found = Vec::new();
    for item in items {
        if let Some(u) = s.state.live_animals.items.get(item) {
            let w = super::super::container_items::world_item(&u)?;
            found.extend(w.map(|w| Object::Userdata(w)));
        }
    }
    Ok(list(found))
}

fn corpses(s: &Rc<JavaStatics>, ids: Vec<i32>) -> Object {
    let found = ids.into_iter().filter_map(|i| super::corpse::by_id(s, i));
    list(found.map(|o| Object::Userdata(o)).collect())
}

macro_rules! get {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = field(s, cf, $f)?;
            $ret(cf, v)
        }
    };
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != ZONE && class != BASE {
        return None;
    }
    Some(match name {
        "getName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = field(s, cf, |z| z.name.clone())?;
            ret_str(cf, Some(&v))
        },
        "setName" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?.unwrap_or_default();
            field(s, cf, |z| z.name = v)?;
            Ok(0)
        },
        // a Double, which Lua has as its number
        "getId" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, Object::Number(id_of(cf)?))
        },
        "getX" => get!(ret_int, |z| z.x),
        "getY" => get!(ret_int, |z| z.y),
        "getZ" => get!(ret_int, |z| z.z),
        "getW" => get!(ret_int, |z| z.w),
        "getH" => get!(ret_int, |z| z.h),
        "getNbOfDung" => get!(ret_int, |z| z.nb_of_dung),
        "getNbOfFeather" => get!(ret_int, |z| z.nb_of_feather),
        "getHourLastSeen" => get!(ret_int, |z| z.hour_last_seen),
        "getFullZoneSize" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, all(s, cf, |l, id| l.full_zone_size(id))?)
        },
        "isFullyStreamed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let [a, b] = field(s, cf, |z| z.corners())?;
            ret_bool(cf, super::is_loaded(s, a)? && super::is_loaded(s, b)?)
        },
        "isStillStreamed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let [a, b] = field(s, cf, |z| z.corners())?;
            ret_bool(cf, super::is_loaded(s, a)? || super::is_loaded(s, b)?)
        },
        "check" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let id = id_of(cf)?;
            with_live(s, t, |live, cx| live.check_zone_contents(id, cx))?;
            Ok(0)
        },
        "getAnimals" | "getAnimalsInZone" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let keys = all(s, cf, |l, id| l.animals_in_zone(id))?;
            ret(cf, list(keys.into_iter().map(|k| object(s, k)).collect()))
        },
        "getAnimalsConnected" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let keys = all(s, cf, |l, id| l.animals_connected(id))?;
            ret(cf, list(keys.into_iter().map(|k| object(s, k)).collect()))
        },
        "getTroughs" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = field(s, cf, |z| z.troughs.clone())?;
            ret(cf, objects(s, at, "IsoFeedingTrough")?)
        },
        "getTroughsConnected" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = all(s, cf, |l, id| l.troughs_connected(id))?;
            ret(cf, objects(s, at, "IsoFeedingTrough")?)
        },
        "getHutchs" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = field(s, cf, |z| z.hutchs.clone())?;
            ret(cf, hutches(s, at)?)
        },
        "getHutchsConnected" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = all(s, cf, |l, id| l.hutchs_connected(id))?;
            ret(cf, hutches(s, at)?)
        },
        "getFoodOnGround" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let items = field(s, cf, |z| z.food_on_ground.clone())?;
            ret(cf, world_items(s, items)?)
        },
        "getFoodOnGroundConnected" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let items = all(s, cf, |l, id| l.food_on_ground_connected(id))?;
            ret(cf, world_items(s, items)?)
        },
        "getNearWaterSquaresConnected" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = all(s, cf, |l, id| l.near_water_squares_connected(id))?;
            let at = at.into_iter().map(|at| square_or_nil(s, Some(at)));
            ret(cf, list(at.collect()))
        },
        // a list of Position3D there, of the squares here: the Lua only counts them
        "getRoofAreas" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = field(s, cf, |z| z.roof_areas.clone())?;
            let at = at.into_iter().map(|at| square_or_nil(s, Some(at)));
            ret(cf, list(at.collect()))
        },
        "getRoofAreasConnected" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = all(s, cf, |l, id| l.roof_areas_connected(id))?;
            let at = at.into_iter().map(|at| square_or_nil(s, Some(at)));
            ret(cf, list(at.collect()))
        },
        "getCorpses" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let ids = field(s, cf, |z| z.corpses.clone())?;
            ret(cf, corpses(s, ids))
        },
        "getCorpsesConnected" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let ids = all(s, cf, |l, id| l.corpses_connected(id))?;
            ret(cf, corpses(s, ids))
        },
        _ => return None,
    })
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != ZONE && class != BASE {
        return None;
    }
    Some(match name {
        "new" => |s, t, cf, n| {
            want_args(n, false, 7)?;
            let name = string_arg(cf, 0)?.unwrap_or_default();
            let (from, z) = ((int_arg(cf, 1)?, int_arg(cf, 2)?), int_arg(cf, 3)?);
            let to = (int_arg(cf, 4)?, int_arg(cf, 5)?);
            bool_arg(cf, 6)?;
            let id = with_live(s, t, |live, cx| live.add_zone(&name, from, z, to, cx))?;
            ret(cf, zone_object(s, id))
        },
        "getType" => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret_str(cf, Some(ZONE_TYPE))
        },
        "getAllZones" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let ids = on_all(s, |l| l.zones.iter().map(|z| z.id).collect::<Vec<_>>())?;
            ret(cf, list(ids.iter().map(|id| zone_object(s, *id)).collect()))
        },
        "getAllDZones" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let mut result = Vec::new();
            if let Object::Userdata(u) = cf.get(0) {
                let l = u.as_any().downcast_ref::<ArrayListObject>();
                for o in l.ok_or_else(npe)?.0.borrow().iter() {
                    if let Object::Userdata(u) = o {
                        let zone = u.as_any().downcast_ref::<ZoneValue>();
                        result.extend(zone.map(|z| z.0));
                    }
                }
            }
            // of no zone, and a zone that was removed: the list as it came
            let (zone, previous) = (zone_arg(cf, 1)?, zone_arg(cf, 2)?);
            let ids = match zone {
                Some(zone) => on_all(s, |l| l.all_d_zones(result, zone, previous))?,
                None => result,
            };
            ret(cf, list(ids.iter().map(|id| zone_object(s, *id)).collect()))
        },
        "getZone" => |s, _, cf, n| {
            // (x, y, z), and (x, y) on any level
            let (x, y) = (int_arg(cf, 0)?, int_arg(cf, 1)?);
            let id = if n == 2 {
                on_all(s, |l| {
                    let mut all = l.zones.iter();
                    all.find(|d| x >= d.x && x < d.x + d.w && y >= d.y && y < d.y + d.h)
                        .map(|d| d.id)
                })?
            } else {
                want_args(n, false, 3)?;
                let z = int_arg(cf, 2)?;
                on_all(s, |l| l.zone_at((x, y, z)))?
            };
            ret(cf, object_or_nil(s, id))
        },
        "getZoneF" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let at = (float_arg(cf, 0)?, float_arg(cf, 1)?, float_arg(cf, 2)?);
            let floor = crate::zombie::core::math::pz_math::fastfloor;
            let at = (floor(at.0), floor(at.1), floor(at.2));
            ret(cf, object_or_nil(s, on_all(s, |l| l.zone_at(at))?))
        },
        "getZoneById" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let Object::Number(id) = cf.get(0) else {
                return Err(npe());
            };
            let id = on_all(s, |l| l.zone(id).map(|z| z.id))?;
            ret(cf, object_or_nil(s, id))
        },
        "getZoneByName" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg_nn(cf, 0)?;
            let id = on_all(s, |l| l.zones.iter().find(|z| z.name == name).map(|z| z.id))?;
            ret(cf, object_or_nil(s, id))
        },
        "removeZone" => |s, _, cf, n| {
            want_args(n, false, 2)?;
            bool_arg(cf, 1)?;
            if let Some(id) = zone_arg(cf, 0)? {
                on_all(s, |l| l.remove_zone(id))?;
            }
            Ok(0)
        },
        "addNewRoof" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let at = (int_arg(cf, 0)?, int_arg(cf, 1)?, int_arg(cf, 2)?);
            on_all(s, |l| l.add_new_roof(at))?;
            Ok(0)
        },
        "removeItemFromGround" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let at = xyz(&u)?;
            let o = u.as_any().downcast_ref::<MapObjectObject>();
            // the item the object holds now or held: ISTransferAction calls this after the item left
            if let Some(item) = super::super::exposed_player::floor_item(s, o.ok_or_else(npe)?)? {
                let item = s.state.live_animals.items.key(&item)?;
                on_all(s, |l| l.remove_item_from_ground(item, at))?;
            }
            Ok(0)
        },
        _ => return None,
    })
}
