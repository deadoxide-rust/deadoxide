//! The vehicle classes as Lua calls them: zombie.vehicles.BaseVehicle, and the vehicle methods of IsoPlayer,
//! IsoGridSquare, IsoCell and ItemContainer. The network `transmit*` methods do nothing in single player, as there.
#![allow(clippy::neg_cmp_op_on_partial_ord)] // the comparisons as written in Java: a NaN takes the same branch
use std::cell::RefCell;
use std::rc::Rc;

use super::engine::{EngineState, Reason};
use super::geometry::Quad;
use super::part::{Item, VehiclePartObject};
use super::script_object::{PieceAt, ScriptObject, ScriptPiece};
use super::vehicle::{Chr, VehicleObject};
use super::{BulletCall, Cx};
use crate::org::joml::vector3f::Vector3f;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Throwable};
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::lua::exposed_client::Vector3fObject;
use crate::zombie::lua::exposed_doors::player_arg;
use crate::zombie::lua::exposed_item_container::MapContainerObject;
use crate::zombie::lua::exposed_methods::{
    arg_count_error, bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_opt,
    ret_str, string_arg, string_arg_nn, type_error, ud, want_args, ArrayListObject, Vector2Object,
};
use crate::zombie::lua::exposed_player::{square_object, square_xyz};
use crate::zombie::lua::exposer::{Fail, Imp, Ret};
use crate::zombie::vehicles::door_obstruction::polygons_intersect;

pub(super) fn vehicle_arg(cf: &FrameRef, i: i32) -> Result<Option<Rc<VehicleObject>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.as_any().is::<VehicleObject>() => {
            let v = u.as_any().downcast_ref::<VehicleObject>();
            Ok(v.and_then(|v| v.me.upgrade()))
        }
        o => Err(type_error("BaseVehicle", &o)),
    }
}
pub(super) fn part_arg(cf: &FrameRef, i: i32) -> Result<Option<Rc<VehiclePartObject>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.as_any().is::<VehiclePartObject>() => {
            let p = u.as_any().downcast_ref::<VehiclePartObject>();
            Ok(p.and_then(|p| p.me.upgrade()))
        }
        o => Err(type_error("VehiclePart", &o)),
    }
}
/// An InventoryItem parameter
pub(super) fn item_arg(cf: &FrameRef, i: i32) -> Result<Option<Item>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => Ok(Some(u)),
        o => Err(type_error("InventoryItem", &o)),
    }
}
pub(super) fn ret_item(cf: &FrameRef, item: Option<Item>) -> Ret {
    ret(cf, item.map_or(Object::Nil, Object::Userdata))
}
pub(super) fn ret_square(cx: &Cx, cf: &FrameRef, at: (i32, i32, i32)) -> Ret {
    let there = cx.ground().is_none() || cx.square(at.0, at.1, at.2).is_some();
    let o = there.then(|| Object::Userdata(square_object(&cx.s.state, at.0, at.1, at.2)));
    ret(cf, o.unwrap_or(Object::Nil))
}
fn list(all: impl Iterator<Item = Object>) -> Object {
    ud(Rc::new(ArrayListObject(RefCell::new(all.collect()))))
}
/// Fills the Vector3f of the last argument and returns it (null: returns null).
fn ret_vector3(cf: &FrameRef, i: i32, v: Option<Vector3f>) -> Ret {
    let Some(v) = v else {
        return ret(cf, Object::Nil);
    };
    let Object::Userdata(u) = cf.get(i) else {
        return Err(npe());
    };
    let out = u.as_any().downcast_ref::<Vector3fObject>();
    let out = out.ok_or_else(|| type_error("Vector3f", &cf.get(i)))?;
    *out.0.borrow_mut() = v;
    ret(cf, Object::Userdata(u))
}
fn chr_xyz(chr: &Chr) -> Result<(f32, f32, f32), Fail> {
    let [x, y, z] = super::vehicle::chr_xyz(chr)?;
    Ok((x, y, z))
}

/// A method: how many arguments it takes, the vehicle, the statics with the thread, and the frame.
macro_rules! m {
    ($min:literal..$max:literal, |$v:ident, $cx:ident, $cf:ident, $n:ident| $e:expr) => {{
        let f: Imp = |s, t, $cf, n| {
            let $n = n - 1;
            if !($min..=$max).contains(&$n) {
                return Err(arg_count_error($max, $n));
            }
            #[allow(unused_variables)]
            let $v = vehicle_arg($cf, 0)?.ok_or_else(npe)?;
            #[allow(unused_variables)]
            let $cx = &mut Cx { s, t };
            // the borrows of `$v` end before it does
            let r: Ret = $e;
            r
        };
        f
    }};
    ($count:literal, |$v:ident, $cx:ident, $cf:ident| $e:expr) => {
        m!($count..$count, |$v, $cx, $cf, _n| {
            let _ = _n;
            $e
        })
    };
}
/// A setter of a cell; a getter of one.
macro_rules! set {
    ($arg:ident, $field:ident) => {
        m!(1, |v, cx, cf| {
            v.$field.set($arg(cf, 1)?);
            Ok(0)
        })
    };
}
macro_rules! get {
    ($ret:ident, $field:ident) => {
        m!(0, |v, cx, cf| $ret(cf, v.$field.get()))
    };
}

impl VehicleObject {
    /// zombie.vehicles.BaseVehicle.isIntersectingSquare
    pub fn is_intersecting_square(&self, cx: &Cx, x: i32, y: i32, z: i32) -> bool {
        if z != pz_math::fastfloor(self.xyz().2)
            || self.removed_from_world.get()
            || self.chunk.get().is_none()
            || !self.physics.get()
        {
            return false;
        }
        let Some(p) = self.polys(cx) else {
            return false;
        };
        let (x, y) = (x as f32, y as f32);
        let square = [[x, y], [x + 1.0, y], [x + 1.0, y + 1.0], [x, y + 1.0]];
        polygons_intersect(&square, &p.poly.map(|c| [c.x, c.y]))
    }
    /// zombie.vehicles.BaseVehicle.canUnlockDoor
    pub fn can_unlock_door(
        &self,
        cx: &mut Cx,
        part: Option<&Rc<VehiclePartObject>>,
        chr: Option<&Chr>,
    ) -> Result<bool, Fail> {
        let (Some(part), Some(chr)) = (part, chr) else {
            return Ok(false);
        };
        let Some(door) = part.door.borrow().clone() else {
            return Ok(false);
        };
        if door.lock_broken.get() || !door.locked.get() {
            return Ok(false);
        }
        if self.get_seat(Some(chr)) != -1 || self.find_key(cx, chr)?.is_some() {
            return Ok(true);
        }
        let Some(window) = part.get_child_window() else {
            return Ok(false);
        };
        if window.get_inventory_item().is_none() {
            return Ok(true);
        }
        let open = window.window.borrow().as_ref().map(|w| w.open.get());
        Ok(open.is_some_and(|open| open || window.condition.get() == 0))
    }
    /// zombie.vehicles.BaseVehicle.canAccessContainer
    pub fn can_access_container(&self, cx: &mut Cx, i: i32, chr: Object) -> Result<bool, Fail> {
        let Some(part) = self.get_part_by_index(i) else {
            return Ok(false);
        };
        let c = part.script(|p| {
            p.container
                .as_ref()
                .map(|c| (c.capacity, c.lua_test.clone()))
        });
        let Some((capacity, test)) = c.flatten() else {
            return Ok(false);
        };
        if part.is_inventory_item_uninstalled() && capacity == 0 {
            return Ok(false);
        }
        match test.filter(|t| !t.is_empty()) {
            Some(test) => cx.call_true(&test, &[self.object(), ud(part), chr]),
            None => Ok(true),
        }
    }
    /// canInstallPart ("install") and canUninstallPart ("uninstall")
    fn can_change_part(
        &self,
        cx: &mut Cx,
        table: &str,
        chr: Object,
        part: Option<Rc<VehiclePartObject>>,
    ) -> Result<bool, Fail> {
        let Some(part) = part.filter(|p| self.owns(p)) else {
            return Ok(false);
        };
        let test = part.get_table(Some(table))?;
        let test = test.map(|t| KahluaTableImpl::rawget(&t, &Object::str("test")));
        let test = test.transpose().map_err(Fail::Lua)?;
        match test {
            Some(o @ Object::String(_)) => {
                cx.call_true(&o.java_to_string(), &[self.object(), ud(part), chr])
            }
            _ => Ok(false),
        }
    }
    /// zombie.vehicles.BaseVehicle.getAllSeatParts
    fn get_all_seat_parts(&self) -> Vec<Object> {
        let mut out = vec![Object::Nil; self.passengers.borrow().len()];
        for part in self.part_list() {
            let seat = part.get_container_seat_number();
            if seat >= 0 {
                if let Some(o) = out.get_mut(seat as usize) {
                    *o = ud(part);
                }
            }
        }
        out
    }
    /// zombie.vehicles.BaseVehicle.getInsideTemperature
    pub fn get_inside_temperature(&self) -> f32 {
        let Some(part) = self.part("PassengerCompartment") else {
            return 0.0;
        };
        let data = part.get_mod_data();
        let read = |k: &str| match KahluaTableImpl::rawget(&data, &Object::str(k)) {
            Ok(Object::Number(d)) => d as f32,
            _ => 0.0,
        };
        0.0 + read("temperature") + read("windowtemperature")
    }
    /// zombie.vehicles.BaseVehicle.scriptReloaded(boolean)
    pub fn script_reloaded(&self, cx: &mut Cx, spawn_swap: bool) -> Result<(), Fail> {
        if self.physics.get() {
            self.saved_rot.set(self.jni_transform.get().get_rotation());
            self.break_constraint(cx, false);
            cx.world()
                .call(BulletCall::RemoveVehicle(self.vehicle_id.get()));
            self.physics.set(false);
        }
        self.models.borrow_mut().clear();
        for part in self.part_list() {
            part.set_inventory_item(cx, None, 0)?;
            part.created.set(false);
        }
        let name = self.script_name.borrow().clone();
        self.set_script(cx, &name)?;
        self.create_physics(cx, spawn_swap)?;
        for seat in 0..self.get_max_passengers() {
            if let Some(p) = self.get_passenger_position(seat, "inside") {
                if let Some(q) = self.passengers.borrow_mut().get_mut(seat as usize) {
                    if q.character.is_some() {
                        q.offset = p.offset;
                    }
                }
            }
        }
        self.poly.set(None);
        // VehicleEngine.scriptReloaded
        if self.is_engine_running() {
            self.engine_do_shutting_down(cx, Reason::ScriptReloaded)?;
            self.engine_do(cx, EngineState::Idle, Some(Reason::ScriptReloaded))?;
        }
        Ok(())
    }
    /// The `isInArea(String, Vector3f)` overload: an area 0.01 larger
    fn is_point_in_area(&self, cx: &Cx, id: Option<&str>, p: Vector3f) -> bool {
        let Some(area) = id.and_then(|id| self.get_area(id)) else {
            return false;
        };
        let local = self.get_local_pos(cx, p.x, p.y);
        let center = self.area_position_local(cx, &area);
        let (w, h) = ((area.w + 0.01) * 0.5, (area.h + 0.01) * 0.5);
        local.x >= center.x - w
            && local.x < center.x + w
            && local.z >= center.y - h
            && local.z < center.y + h
    }
}

fn method(name: &str) -> Option<Imp> {
    Some(match name {
        "getX" => m!(0, |v, cx, cf| ret_float(cf, v.xyz().0)),
        "getY" => m!(0, |v, cx, cf| ret_float(cf, v.xyz().1)),
        "getZ" => m!(0, |v, cx, cf| ret_float(cf, v.xyz().2)),
        "getSquare" | "getCurrentSquare" => m!(0, |v, cx, cf| ret_square(cx, cf, v.square_at())),
        "getObjectName" => m!(0, |v, cx, cf| ret_str(cf, Some("Vehicle"))),
        // zombie.iso.IsoObject.isPropaneBBQ / isFireInteractionObject: a vehicle is no barbecue and no fireplace
        "isPropaneBBQ" | "isFireInteractionObject" => m!(0, |v, cx, cf| ret_bool(cf, false)),
        // zombie.iso.IsoObject.getName: `name`, which nothing gives a vehicle
        "getName" => m!(0, |v, cx, cf| ret_str(cf, None)),
        // zombie.iso.IsoObject.getSprite. PLACEHOLDER: null, where the original has a new sprite without a name or
        // properties (`IsoSprite.CreateSprite`)
        "getSprite" => m!(0, |v, cx, cf| ret(cf, Object::Nil)),
        "getId" => m!(0, |v, cx, cf| ret_int(cf, v.vehicle_id.get().into())),
        "getSqlId" => get!(ret_int, sql_id),
        "getKeyId" => get!(ret_int, key_id),
        "setKeyId" => set!(int_arg, key_id),
        "getMechanicalID" => get!(ret_int, mechanical_id),
        "setMechanicalID" => set!(int_arg, mechanical_id),
        "getZone" => m!(0, |v, cx, cf| ret_str(cf, Some(&v.zone.borrow()))),
        "setZone" => m!(1, |v, cx, cf| {
            *v.zone.borrow_mut() = string_arg_nn(cf, 1)?;
            Ok(0)
        }),
        "getVehicleType" => m!(0, |v, cx, cf| ret_str(cf, Some(&v.vehicle_type.borrow()))),
        "setVehicleType" => m!(1, |v, cx, cf| {
            *v.vehicle_type.borrow_mut() = string_arg_nn(cf, 1)?;
            Ok(0)
        }),
        "getChoosenParts" => m!(0, |v, cx, cf| {
            let o = ChoosenParts(Rc::clone(&v));
            ret(cf, ud(Rc::new(o)))
        }),
        "isGoodCar" => get!(ret_bool, is_good_car),
        "setGoodCar" => set!(bool_arg, is_good_car),
        "isPreviouslyEntered" => get!(ret_bool, previously_entered),
        "setPreviouslyEntered" => set!(bool_arg, previously_entered),
        "isPreviouslyMoved" => get!(ret_bool, previously_moved),
        "setPreviouslyMoved" => set!(bool_arg, previously_moved),
        "isRemovedFromWorld" => get!(ret_bool, removed_from_world),
        "isCreated" => get!(ret_bool, created),
        "isBurnt" => m!(0, |v, cx, cf| ret_bool(cf, v.is_burnt())),
        "isSmashed" => m!(0, |v, cx, cf| ret_bool(cf, v.is_smashed())),
        "notKillCrops" => {
            m!(0, |v, cx, cf| ret_bool(cf, v.need_script()?.not_kill_crops))
        }
        "getAnimalTrailerSize" => {
            m!(0, |v, cx, cf| ret_float(
                cf,
                v.need_script()?.animal_trailer_size
            ))
        }

        // ---- script and skin ----
        "getScript" => {
            m!(0, |v, cx, cf| ret_opt(
                cf,
                v.script().map(ScriptObject::new)
            ))
        }
        "getScriptName" => m!(0, |v, cx, cf| ret_str(cf, Some(&v.script_name.borrow()))),
        "setScriptName" => m!(1, |v, cx, cf| {
            *v.script_name.borrow_mut() = string_arg_nn(cf, 1)?;
            Ok(0)
        }),
        "setScript" => m!(0..1, |v, cx, cf, n| {
            let name = if n == 1 {
                string_arg_nn(cf, 1)?
            } else {
                v.script_name.borrow().clone()
            };
            v.set_script(cx, &name)?;
            Ok(0)
        }),
        "scriptReloaded" => m!(0..1, |v, cx, cf, n| {
            v.script_reloaded(cx, n == 1 && bool_arg(cf, 1)?)?;
            Ok(0)
        }),
        "getSkinCount" => m!(0, |v, cx, cf| ret_int(
            cf,
            v.need_script()?.skins.len() as i32
        )),
        "getSkinIndex" => get!(ret_int, skin_index),
        "setSkinIndex" => m!(1, |v, cx, cf| {
            v.set_skin_index(int_arg(cf, 1)?);
            Ok(0)
        }),
        // the host draws from the skin index, the parts and the blood each frame
        "updateSkin" | "doDamageOverlay" => m!(0, |v, cx, cf| Ok(0)),
        "getRust" => get!(ret_float, rust),
        "setRust" => m!(1, |v, cx, cf| {
            v.rust.set(pz_math::clamp(float_arg(cf, 1)?, 0.0, 1.0));
            Ok(0)
        }),
        "getColorHue" => m!(0, |v, cx, cf| ret_float(cf, v.color.get()[0])),
        "getColorSaturation" => m!(0, |v, cx, cf| ret_float(cf, v.color.get()[1])),
        "getColorValue" => m!(0, |v, cx, cf| ret_float(cf, v.color.get()[2])),
        "setColor" => m!(3, |v, cx, cf| {
            let (value, saturation, hue) =
                (float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
            v.color.set([hue, saturation, value]);
            Ok(0)
        }),
        "setColorHSV" => m!(3, |v, cx, cf| {
            v.color
                .set([float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?]);
            Ok(0)
        }),
        "getBloodIntensity" => {
            m!(1, |v, cx, cf| ret_float(
                cf,
                v.get_blood_intensity(&string_arg_nn(cf, 1)?)
            ))
        }
        "setBloodIntensity" => m!(2, |v, cx, cf| {
            v.set_blood_intensity(&string_arg_nn(cf, 1)?, float_arg(cf, 2)?);
            Ok(0)
        }),

        // ---- parts ----
        "getPartIndex" => m!(1, |v, cx, cf| {
            let id = string_arg(cf, 1)?;
            let part = id.and_then(|id| v.part(&id));
            let parts = v.parts.borrow();
            let at = part.and_then(|p| parts.parts.iter().position(|q| Rc::ptr_eq(q, &p)));
            ret_int(cf, at.map_or(-1, |i| i as i32))
        }),
        "windowsOpen" => m!(0, |v, cx, cf| ret_int(cf, v.windows_open())),
        "sirenShutoffTimeExpired" => {
            m!(0, |v, cx, cf| ret_bool(
                cf,
                v.siren_shutoff_time_expired(cx)?
            ))
        }
        "hasEnoughGasToRun" => m!(0, |v, cx, cf| ret_bool(cf, v.has_enough_gas_to_run())),
        // empty in the original
        "setActiveInBullet" => m!(1, |v, cx, cf| {
            bool_arg(cf, 1)?;
            Ok(0)
        }),
        "getMovingObjectIndex" => m!(0, |v, cx, cf| {
            // shortcut: its place in the square's list is not kept, only whether it is there; 0 stands for any place
            ret_int(cf, if v.removed_from_world.get() { -1 } else { 0 })
        }),
        "getPartCount" => m!(0, |v, cx, cf| ret_int(
            cf,
            v.parts.borrow().parts.len() as i32
        )),
        "getPartByIndex" => {
            m!(1, |v, cx, cf| ret_opt(
                cf,
                v.get_part_by_index(int_arg(cf, 1)?)
            ))
        }
        "getPartById" => {
            m!(1, |v, cx, cf| ret_opt(
                cf,
                v.get_part_by_id(string_arg(cf, 1)?.as_deref())
            ))
        }
        "getBattery" => m!(0, |v, cx, cf| ret_opt(cf, v.battery())),
        "getEngine" => m!(0, |v, cx, cf| ret_opt(cf, v.engine_part())),
        "getHeater" => m!(0, |v, cx, cf| ret_opt(cf, v.part("Heater"))),
        "getPassengerCompartment" => {
            m!(0, |v, cx, cf| ret_opt(cf, v.part("PassengerCompartment")))
        }
        "getTrunkPart" => m!(0, |v, cx, cf| {
            let all = v.part_list();
            ret_opt(cf, all.into_iter().find(|p| p.is_vehicle_trunk()))
        }),
        "getUseablePart" => m!(1..2, |v, cx, cf, n| {
            let chr = player_arg(cf, 1)?.ok_or_else(npe)?;
            let dir = n < 2 || bool_arg(cf, 2)?;
            let p = v.get_useable_part(cx, &chr, dir)?;
            ret_opt(cf, p)
        }),
        "getClosestWindow" => m!(1, |v, cx, cf| {
            let chr = player_arg(cf, 1)?.ok_or_else(npe)?;
            let p = v.get_closest_window(cx, &chr)?;
            ret_opt(cf, p)
        }),
        "getPartForSeatContainer" => {
            m!(1, |v, cx, cf| ret_opt(
                cf,
                v.get_part_for_seat_container(int_arg(cf, 1)?)
            ))
        }
        "canAccessContainer" => m!(2, |v, cx, cf| {
            let ok = v.can_access_container(cx, int_arg(cf, 1)?, cf.get(2))?;
            ret_bool(cf, ok)
        }),
        "canInstallPart" => m!(2, |v, cx, cf| {
            let ok = v.can_change_part(cx, "install", cf.get(1), part_arg(cf, 2)?)?;
            ret_bool(cf, ok)
        }),
        "canUninstallPart" => m!(2, |v, cx, cf| {
            let ok = v.can_change_part(cx, "uninstall", cf.get(1), part_arg(cf, 2)?)?;
            ret_bool(cf, ok)
        }),
        "setGeneralPartCondition" => m!(2, |v, cx, cf| {
            v.set_general_part_condition(cx, float_arg(cf, 1)?, float_arg(cf, 2)?)?;
            Ok(0)
        }),
        "updateParts" => m!(0, |v, cx, cf| {
            v.update_parts(cx)?;
            Ok(0)
        }),
        "updatePartStats" => m!(0, |v, cx, cf| {
            v.update_part_stats(cx)?;
            Ok(0)
        }),
        "updateBulletStats" => m!(0, |v, cx, cf| {
            v.update_bullet_stats(cx)?;
            Ok(0)
        }),
        "setNeedPartsUpdate" => set!(bool_arg, need_parts_update),
        "setMechanicUIOpen" => set!(bool_arg, mechanic_ui_open),
        "repair" => m!(0, |v, cx, cf| {
            v.repair(cx)?;
            Ok(0)
        }),
        "getMass" => m!(0, |v, cx, cf| ret_float(cf, v.get_mass())),
        "getInsideTemperature" => m!(0, |v, cx, cf| ret_float(cf, v.get_inside_temperature())),
        "transmitPartCondition"
        | "transmitPartItem"
        | "transmitPartModData"
        | "transmitPartUsedDelta"
        | "transmitPartDoor"
        | "transmitPartWindow" => {
            m!(1, |v, cx, cf| Ok(0))
        }
        "transmitRust" | "transmitAlarmed" | "transmitColorHSV" | "transmitSkinIndex"
        | "transmitEngine" | "transmitBlood" => m!(0, |v, cx, cf| Ok(0)),
        "transmitCharacterPosition" => m!(2, |v, cx, cf| Ok(0)),
        "playPartAnim" => m!(2, |v, cx, cf| {
            let part = part_arg(cf, 1)?.ok_or_else(npe)?;
            v.play_part_anim(cx, &part, &string_arg_nn(cf, 2)?);
            Ok(0)
        }),
        "playPartSound" => m!(3, |v, cx, cf| {
            let part = part_arg(cf, 1)?.filter(|p| v.owns(p));
            let id = string_arg_nn(cf, 3)?;
            let sound = part.and_then(|p| p.get_anim_by_id(&id)?.sound);
            if let Some(sound) = sound {
                v.play_sound(cx, &sound);
            }
            Ok(0)
        }),
        "playActorAnim" => m!(3, |v, cx, cf| {
            let part = part_arg(cf, 1)?.filter(|p| v.owns(p));
            let id = format!("Actor{}", string_arg_nn(cf, 2)?);
            if let (Some(_), Some(p)) = (player_arg(cf, 3)?, part) {
                if let Some(anim) = p.get_anim_by_id(&id) {
                    v.play_character_anim(cx, &anim);
                }
            }
            Ok(0)
        }),

        // ---- seats ----
        "getMaxPassengers" => m!(0, |v, cx, cf| ret_int(cf, v.get_max_passengers())),
        "getCharacter" => m!(1, |v, cx, cf| ret_item(
            cf,
            v.get_character(int_arg(cf, 1)?)
        )),
        "getDriver" => m!(0, |v, cx, cf| ret_item(cf, v.get_driver())),
        "getSeat" => m!(1, |v, cx, cf| ret_int(
            cf,
            v.get_seat(player_arg(cf, 1)?.as_ref())
        )),
        "isDriver" => {
            m!(1, |v, cx, cf| ret_bool(
                cf,
                v.get_seat(player_arg(cf, 1)?.as_ref()) == 0
            ))
        }
        "getPassengerDoor" => m!(1, |v, cx, cf| ret_opt(
            cf,
            v.get_passenger_door(int_arg(cf, 1)?)
        )),
        "getPassengerDoor2" => {
            m!(1, |v, cx, cf| ret_opt(
                cf,
                v.get_passenger_door2(int_arg(cf, 1)?)
            ))
        }
        "getPassengerArea" => m!(1, |v, cx, cf| {
            let area = v.script_passenger(int_arg(cf, 1)?, |p| p.area.clone());
            ret_str(cf, area.flatten().as_deref())
        }),
        "getPassengerPosition" => m!(2, |v, cx, cf| {
            let (seat, id) = (int_arg(cf, 1)?, string_arg_nn(cf, 2)?);
            let i = v.script_passenger(seat, |p| {
                p.positions
                    .iter()
                    .position(|p| p.id.as_deref() == Some(id.as_str()))
            });
            let script = v.need_script()?;
            let o = i.flatten().map(|i| {
                Rc::new(ScriptPiece {
                    script,
                    at: PieceAt::Position(seat as usize, i),
                })
            });
            ret_opt(cf, o)
        }),
        "getPassengerPositionWorldPos" => m!(2..4, |v, cx, cf, n| {
            let offset = if n == 4 {
                Vector3f::new(float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?)
            } else {
                let Object::Userdata(u) = cf.get(1) else {
                    return Err(npe());
                };
                let p = u.as_any().downcast_ref::<ScriptPiece>();
                p.and_then(ScriptPiece::offset).ok_or_else(npe)?
            };
            let at = v.get_passenger_position_world_pos(cx, offset)?;
            ret_vector3(cf, n, Some(at))
        }),
        "getSwitchSeatSound" => m!(2, |v, cx, cf| {
            let s = v.get_switch_seat(int_arg(cf, 1)?, int_arg(cf, 2)?);
            ret_str(cf, s.and_then(|s| s.sound).as_deref())
        }),
        "canSwitchSeat" => m!(2, |v, cx, cf| {
            let s = v.get_switch_seat(int_arg(cf, 1)?, int_arg(cf, 2)?);
            ret_bool(cf, s.is_some())
        }),
        "switchSeat" => m!(2, |v, cx, cf| {
            if let Some(chr) = player_arg(cf, 1)? {
                v.switch_seat(&chr, int_arg(cf, 2)?);
            }
            Ok(0)
        }),
        // the seat animations are of the old sprite characters: nothing moves there either
        "playSwitchSeatAnim" => m!(2, |v, cx, cf| Ok(0)),
        "playPassengerAnim" => m!(2..3, |v, cx, cf, n| {
            let seat = int_arg(cf, 1)?;
            let chr = if n == 3 {
                player_arg(cf, 3)?
            } else {
                v.get_character(seat)
            };
            let anim = v.get_passenger_anim(seat, &string_arg_nn(cf, 2)?);
            if let (Some(_), Some(anim)) = (chr, anim) {
                v.play_character_anim(cx, &anim);
            }
            Ok(0)
        }),
        "playPassengerSound" => m!(2, |v, cx, cf| {
            let anim = v.get_passenger_anim(int_arg(cf, 1)?, &string_arg_nn(cf, 2)?);
            if let Some(sound) = anim.and_then(|a| a.sound) {
                v.play_sound(cx, &sound);
            }
            Ok(0)
        }),
        "isSeatOccupied" => m!(1, |v, cx, cf| {
            let b = v.is_seat_occupied(cx, int_arg(cf, 1)?)?;
            ret_bool(cf, b)
        }),
        "isSeatInstalled" => m!(1, |v, cx, cf| ret_bool(
            cf,
            v.is_seat_installed(int_arg(cf, 1)?)
        )),
        "isSeatHoldingItems" => m!(1, |v, cx, cf| {
            let part = match cf.get(1) {
                Object::Number(seat) => v.get_part_for_seat_container(seat as i32),
                _ => part_arg(cf, 1)?,
            };
            let b = v.is_seat_holding_items(cx, part.as_ref())?;
            ret_bool(cf, b)
        }),
        "getAllSeatParts" => m!(0..1, |v, cx, cf, n| {
            let all = v.get_all_seat_parts();
            if n == 0 {
                return ret(cf, list(all.into_iter()));
            }
            let Object::Userdata(u) = cf.get(1) else {
                return Err(npe());
            };
            let l = u
                .as_any()
                .downcast_ref::<ArrayListObject>()
                .ok_or_else(npe)?;
            *l.0.borrow_mut() = all;
            ret(cf, cf.get(1))
        }),
        "enter" => m!(2..3, |v, cx, cf, n| {
            let (seat, chr) = (int_arg(cf, 1)?, player_arg(cf, 2)?);
            let ok = if n == 3 {
                let Object::Userdata(u) = cf.get(3) else {
                    return Err(npe());
                };
                let at = u.as_any().downcast_ref::<Vector3fObject>();
                let at = *at.ok_or_else(npe)?.0.borrow();
                v.enter_at(cx, seat, chr.as_ref(), at)?
            } else {
                v.enter(cx, seat, chr.as_ref())?
            };
            ret_bool(cf, ok)
        }),
        "exit" => m!(1, |v, cx, cf| {
            let ok = v.exit(cx, player_arg(cf, 1)?.as_ref())?;
            ret_bool(cf, ok)
        }),
        "setCharacterPosition" => m!(3, |v, cx, cf| {
            let chr = player_arg(cf, 1)?.ok_or_else(npe)?;
            v.set_character_position(cx, &chr, int_arg(cf, 2)?, &string_arg_nn(cf, 3)?)?;
            Ok(0)
        }),
        // hasExtendOffset only moves the polygon in multiplayer collisions of zombies: the polygon is made again
        "updateHasExtendOffsetForExit" | "updateHasExtendOffsetForExitEnd" => {
            m!(1, |v, cx, cf| {
                v.poly.set(None);
                Ok(0)
            })
        }
        "isEnterBlocked" => m!(2, |v, cx, cf| {
            let blocked = v.is_exit_blocked(cx, int_arg(cf, 2)?, false)?;
            ret_bool(cf, blocked)
        }),
        "isEnterBlocked2" => m!(2, |v, cx, cf| {
            let blocked = v.is_exit_blocked(cx, int_arg(cf, 2)?, true)?;
            ret_bool(cf, blocked)
        }),
        "isExitBlocked" => m!(1..2, |v, cx, cf, n| {
            let blocked = v.is_exit_blocked(cx, int_arg(cf, n)?, false)?;
            ret_bool(cf, blocked)
        }),
        "isExitBlocked2" => m!(1, |v, cx, cf| {
            let blocked = v.is_exit_blocked(cx, int_arg(cf, 1)?, true)?;
            ret_bool(cf, blocked)
        }),
        "isPassengerUseDoor2" => m!(2, |v, cx, cf| {
            let chr = player_arg(cf, 1)?.ok_or_else(npe)?;
            let b = v.is_passenger_use_door2(cx, &chr, int_arg(cf, 2)?)?;
            ret_bool(cf, b)
        }),

        // ---- areas and positions ----
        "isInArea" => m!(2, |v, cx, cf| {
            let id = string_arg(cf, 1)?;
            if let Object::Userdata(u) = cf.get(2) {
                if let Some(p) = u.as_any().downcast_ref::<Vector3fObject>() {
                    let p = *p.0.borrow();
                    return ret_bool(cf, v.is_point_in_area(cx, id.as_deref(), p));
                }
            }
            let Some(chr) = player_arg(cf, 2)? else {
                return ret_bool(cf, false);
            };
            let (x, y, _) = chr_xyz(&chr)?;
            ret_bool(cf, v.is_in_area(cx, id.as_deref(), x, y))
        }),
        "getAreaDist" => m!(2..4, |v, cx, cf, n| {
            let id = string_arg(cf, 1)?;
            let (x, y) = if n == 4 {
                (float_arg(cf, 2)?, float_arg(cf, 3)?)
            } else {
                let (x, y, _) = chr_xyz(&player_arg(cf, 2)?.ok_or_else(npe)?)?;
                (x, y)
            };
            ret_float(cf, v.get_area_dist(cx, id.as_deref(), x, y))
        }),
        "getAreaCenter" => m!(1..2, |v, cx, cf, n| {
            let c = v.get_area_center(cx, &string_arg_nn(cf, 1)?);
            if n == 2 {
                let Object::Userdata(u) = cf.get(2) else {
                    return Err(npe());
                };
                let out = u.as_any().downcast_ref::<Vector2Object>().ok_or_else(npe)?;
                return match c {
                    Some(c) => {
                        *out.0.borrow_mut() = c;
                        ret(cf, cf.get(2))
                    }
                    None => ret(cf, Object::Nil),
                };
            }
            ret_opt(cf, c.map(|c| Rc::new(Vector2Object(RefCell::new(c)))))
        }),
        "getSquareForArea" => m!(1, |v, cx, cf| {
            let c = v.get_area_center(cx, &string_arg_nn(cf, 1)?);
            let mut at = v.square_at();
            if let Some(c) = c {
                at = (pz_math::fastfloor(c.x), pz_math::fastfloor(c.y), at.2);
            }
            ret_square(cx, cf, at)
        }),
        "getWorldPos" => m!(2..5, |v, cx, cf, n| {
            let at = |i| match cf.get(i) {
                Object::Userdata(u) => u
                    .as_any()
                    .downcast_ref::<Vector3fObject>()
                    .map(|p| *p.0.borrow()),
                _ => None,
            };
            let (local, out) = if n >= 4 {
                let p = Vector3f::new(float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
                (p, 4)
            } else {
                (at(1).ok_or_else(npe)?, 2)
            };
            let p = v.get_world_pos(cx, local);
            ret_vector3(cf, out, Some(p))
        }),
        "getAttachmentWorldPos" => m!(2, |v, cx, cf| {
            let p = v.get_attachment_world_pos(cx, string_arg(cf, 1)?.as_deref());
            ret_vector3(cf, 2, p)
        }),
        "getTowingWorldPos" | "getTowedByWorldPos" => m!(2, |v, cx, cf| {
            let p = v.get_attachment_local_pos(string_arg(cf, 1)?.as_deref());
            let p = p.map(|p| v.get_world_pos(cx, p));
            ret_vector3(cf, 2, p)
        }),
        "getPlayerTrailerWorldPos" => m!(3, |v, cx, cf| {
            let p = v.get_player_trailer_world_pos(
                cx,
                string_arg(cf, 1)?.as_deref(),
                bool_arg(cf, 2)?,
            )?;
            ret_vector3(cf, 3, p)
        }),
        "getAngleX" => m!(0, |v, cx, cf| ret_float(cf, v.get_angles()[0])),
        "getAngleY" => m!(0, |v, cx, cf| ret_float(cf, v.get_angles()[1])),
        "getAngleZ" => m!(0, |v, cx, cf| ret_float(cf, v.get_angles()[2])),
        "setAngles" => m!(3, |v, cx, cf| {
            v.set_angles(cx, float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
            Ok(0)
        }),
        "flipUpright" => m!(0, |v, cx, cf| {
            v.flip_upright(cx);
            Ok(0)
        }),

        // ---- doors, locks and keys ----
        "canLockDoor" => m!(2, |v, cx, cf| {
            let (part, chr) = (part_arg(cf, 1)?, player_arg(cf, 2)?);
            let b = v.can_lock_door(cx, part.as_ref(), chr.as_ref(), true)?;
            ret_bool(cf, b)
        }),
        "canUnlockDoor" => m!(2, |v, cx, cf| {
            let (part, chr) = (part_arg(cf, 1)?, player_arg(cf, 2)?);
            let b = v.can_unlock_door(cx, part.as_ref(), chr.as_ref())?;
            ret_bool(cf, b)
        }),
        "canOpenDoor" => m!(2, |v, cx, cf| {
            let (part, chr) = (part_arg(cf, 1)?, player_arg(cf, 2)?);
            let b = v.can_open_door(cx, part.as_ref(), chr.as_ref())?;
            ret_bool(cf, b)
        }),
        "toggleLockedDoor" => m!(3, |v, cx, cf| {
            let (part, chr) = (part_arg(cf, 1)?, player_arg(cf, 2)?);
            v.toggle_locked_door(cx, part.as_ref(), chr.as_ref(), bool_arg(cf, 3)?)?;
            Ok(0)
        }),
        "areAllDoorsLocked" => m!(0, |v, cx, cf| ret_bool(cf, v.are_all_doors_locked())),
        "isAnyDoorLocked" => m!(0, |v, cx, cf| ret_bool(cf, v.is_any_door_locked())),
        "isTrunkLocked" => m!(0, |v, cx, cf| ret_bool(cf, v.is_trunk_locked())),
        "setTrunkLocked" => m!(1, |v, cx, cf| {
            v.set_trunk_locked(bool_arg(cf, 1)?);
            Ok(0)
        }),
        "setLocked" => m!(1, |v, cx, cf| {
            let locked = bool_arg(cf, 1)?;
            for seat in 0..v.get_max_passengers() {
                // BaseVehicle.setDoorLocked
                let door = v.get_passenger_door(seat);
                if let Some(d) = door.and_then(|p| p.door.borrow().clone()) {
                    d.locked.set(locked);
                }
            }
            v.set_trunk_locked(locked);
            Ok(0)
        }),
        "createVehicleKey" => m!(0, |v, cx, cf| {
            let key = v.create_vehicle_key(cx)?;
            ret_item(cf, key)
        }),
        "addKeyToGloveBox" => m!(0, |v, cx, cf| {
            v.add_key_to_glove_box(cx)?;
            Ok(0)
        }),
        "isKeysInIgnition" => m!(0, |v, cx, cf| ret_bool(cf, v.is_keys_in_ignition())),
        "setKeysInIgnition" => m!(1, |v, cx, cf| {
            v.set_keys_in_ignition(cx, bool_arg(cf, 1)?)?;
            Ok(0)
        }),
        "isKeyIsOnDoor" => get!(ret_bool, key_is_on_door),
        "setKeyIsOnDoor" => set!(bool_arg, key_is_on_door),
        "getCurrentKey" => {
            m!(0, |v, cx, cf| ret_item(
                cf,
                v.ignition_switch.borrow().first().cloned()
            ))
        }
        "setCurrentKey" => m!(1, |v, cx, cf| {
            let key = item_arg(cf, 1)?;
            v.current_key.borrow_mut().clone_from(&key);
            v.ignition_switch.borrow_mut().extend(key);
            Ok(0)
        }),
        // the server's halves of the key moves: nothing in single player
        "putKeyInIgnition" => m!(2, |v, cx, cf| Ok(0)),
        "putKeyOnDoor" => m!(1, |v, cx, cf| Ok(0)),
        "removeKeyFromIgnition" | "removeKeyFromDoor" => m!(0, |v, cx, cf| Ok(0)),
        "isHotwired" => get!(ret_bool, hotwired),
        "isHotwiredBroken" => get!(ret_bool, hotwired_broken),
        "setHotwired" => set!(bool_arg, hotwired),
        "setHotwiredBroken" => set!(bool_arg, hotwired_broken),
        "cheatHotwire" => m!(2, |v, cx, cf| {
            v.hotwired.set(bool_arg(cf, 1)?);
            v.hotwired_broken.set(bool_arg(cf, 2)?);
            Ok(0)
        }),
        "tryHotwire" => m!(1, |v, cx, cf| {
            v.try_hotwire(cx, int_arg(cf, 1)?)?;
            Ok(0)
        }),

        // ---- engine and driving ----
        "tryStartEngine" => m!(0..1, |v, cx, cf, n| {
            v.try_start_engine(cx, n == 1 && bool_arg(cf, 1)?)?;
            Ok(0)
        }),
        "shutOff" => m!(0..1, |v, cx, cf, n| {
            let _ = n;
            v.shut_off(cx, super::engine::Reason::TurnedOff)?;
            Ok(0)
        }),
        "isEngineRunning" => m!(0, |v, cx, cf| ret_bool(cf, v.is_engine_running())),
        "isStarting" => m!(0, |v, cx, cf| ret_bool(cf, v.engine.is_starting())),
        "isEngineStarted" => m!(0, |v, cx, cf| ret_bool(cf, v.engine.is_started())),
        "isEngineWorking" => m!(0, |v, cx, cf| {
            let b = v.is_engine_working(cx)?;
            ret_bool(cf, b)
        }),
        "isOperational" => m!(0, |v, cx, cf| {
            let b = v.is_operational(cx)?;
            ret_bool(cf, b)
        }),
        "getEngineQuality" => m!(0, |v, cx, cf| ret_int(cf, v.engine.quality.get())),
        "getEngineLoudness" => m!(0, |v, cx, cf| ret_int(cf, v.engine.loudness.get())),
        "getEnginePower" => m!(0, |v, cx, cf| ret_int(cf, v.engine.power.get())),
        "getEngineSpeed" => {
            m!(0, |v, cx, cf| ret(cf, Object::Number(v.engine.speed.get())))
        }
        "setEngineFeature" => m!(3, |v, cx, cf| {
            v.set_engine_feature(int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            Ok(0)
        }),
        "getTransmissionNumber" => get!(ret_int, transmission_number),
        "getTransmissionNumberLetter" => m!(0, |v, cx, cf| {
            // TransmissionNumber.getString: R, N, then the gears from 1
            let letter = match v.transmission_number.get() {
                -1 => "R".to_owned(),
                0 => "N".to_owned(),
                g => g.to_string(),
            };
            ret_str(cf, Some(&letter))
        }),
        "getRemainingFuelPercentage" => m!(0, |v, cx, cf| {
            let f = v.get_remaining_fuel_percentage()?;
            ret_float(cf, f)
        }),
        "leftSideFuel" => {
            m!(0, |v, cx, cf| ret_bool(
                cf,
                v.get_area("GasTank").is_some_and(|a| !(a.x < 0.0))
            ))
        }
        "rightSideFuel" => {
            m!(0, |v, cx, cf| ret_bool(
                cf,
                v.get_area("GasTank").is_some_and(|a| !(a.x > 0.0))
            ))
        }
        "getBatteryCharge" => m!(0, |v, cx, cf| {
            let c = v.get_battery_charge(cx)?;
            ret_float(cf, c)
        }),
        "hasLiveBattery" => m!(0, |v, cx, cf| {
            let has = v
                .part("Battery")
                .is_some_and(|p| p.get_inventory_item().is_some());
            let live = has && v.get_battery_charge(cx)? > 0.0;
            ret_bool(cf, live)
        }),
        "canLightSmoke" => m!(1, |v, cx, cf| {
            let Some(chr) = player_arg(cf, 1)? else {
                return ret_bool(cf, false);
            };
            let ok = v.need_script()?.has_lighter
                && v.get_battery_charge(cx)? > 0.0
                && v.get_seat(Some(&chr)) <= 1;
            ret_bool(cf, ok)
        }),
        "getCurrentSpeedKmHour" => m!(0, |v, cx, cf| ret_float(cf, v.get_current_speed_km_hour())),
        "getCurrentAbsoluteSpeedKmHour" => {
            m!(0, |v, cx, cf| ret_float(
                cf,
                v.get_current_absolute_speed_km_hour()
            ))
        }
        "getSpeed2D" => m!(0, |v, cx, cf| ret_float(cf, v.get_speed_2d())),
        "isStopped" => m!(0, |v, cx, cf| ret_bool(cf, v.is_stopped())),
        "isDoingOffroad" => m!(0, |v, cx, cf| ret_bool(cf, v.is_doing_offroad(cx))),
        "getOffroadEfficiency" => m!(0, |v, cx, cf| ret_float(cf, v.get_offroad_efficiency(cx))),
        "getBrakeSpeedBetweenUpdate" => get!(ret_float, brake_between_updates_speed),
        "getBrakingForce" => get!(ret_float, braking_force),
        "getMaxSpeed" => get!(ret_float, max_speed),
        "getCurrentSteering" => get!(ret_float, current_steering),
        "isRegulator" => get!(ret_bool, regulator),
        "setRegulator" => set!(bool_arg, regulator),
        "getRegulatorSpeed" => get!(ret_float, regulator_speed),
        "setRegulatorSpeed" => set!(float_arg, regulator_speed),
        "getCurrentSpeedForRegulator" => {
            m!(0, |v, cx, cf| ret_float(
                cf,
                v.get_current_speed_for_regulator()
            ))
        }
        "setForceBrake" => m!(0, |v, cx, cf| {
            v.controller.force_brake.set(cx.world().now_ms.get());
            Ok(0)
        }),
        "setTireInflation" => m!(2, |v, cx, cf| {
            let c = BulletCall::SetTireInflation(
                v.vehicle_id.get(),
                int_arg(cf, 1)?,
                float_arg(cf, 2)?,
            );
            cx.world().call(c);
            Ok(0)
        }),
        "setTireRemoved" => m!(2, |v, cx, cf| {
            let c =
                BulletCall::SetTireRemoved(v.vehicle_id.get(), int_arg(cf, 1)?, bool_arg(cf, 2)?);
            cx.world().call(c);
            Ok(0)
        }),
        "setPhysicsActive" => m!(1..2, |v, cx, cf, n| {
            let set_static = n == 1 || bool_arg(cf, 2)?;
            v.set_physics_active_static(cx, bool_arg(cf, 1)?, set_static);
            Ok(0)
        }),
        "crash" => m!(2, |v, cx, cf| {
            v.crash(cx, float_arg(cf, 1)?, bool_arg(cf, 2)?)?;
            Ok(0)
        }),
        "update" => m!(0, |v, cx, cf| {
            v.update(cx)?;
            Ok(0)
        }),
        "addToWorld" => m!(0..1, |v, cx, cf, n| {
            v.add_to_world(cx, n == 1 && bool_arg(cf, 1)?)?;
            Ok(0)
        }),
        "removeFromWorld" => m!(0, |v, cx, cf| {
            v.remove_from_world(cx)?;
            Ok(0)
        }),
        "permanentlyRemove" => m!(0, |v, cx, cf| {
            v.permanently_remove(cx)?;
            Ok(0)
        }),

        // ---- lights, alarm and sounds ----
        "getHeadlightsOn" => get!(ret_bool, headlights_on),
        "setHeadlightsOn" => m!(1..2, |v, cx, cf, n| {
            let sound = n == 1 || bool_arg(cf, 2)?;
            v.set_headlights_on(cx, bool_arg(cf, 1)?, sound);
            Ok(0)
        }),
        "getHeadlightCanEmmitLight" => m!(0, |v, cx, cf| {
            let b = v.get_headlight_can_emit_light(cx)?;
            ret_bool(cf, b)
        }),
        "hasHeadlights" => m!(0, |v, cx, cf| ret_bool(cf, !v.lights.borrow().is_empty())),
        "getWindowLightsOn" => get!(ret_bool, window_lights_on),
        "setWindowLightsOn" => set!(bool_arg, window_lights_on),
        "getStoplightsOn" => get!(ret_bool, stoplights_on),
        "setStoplightsOn" => set!(bool_arg, stoplights_on),
        "hasLightbar" => m!(0, |v, cx, cf| ret_bool(cf, v.has_lightbar())),
        "getLightbarLightsMode" => get!(ret_int, lightbar_lights_mode),
        "setLightbarLightsMode" => m!(1, |v, cx, cf| {
            v.set_lightbar_lights_mode(cx.world().now_ms.get(), int_arg(cf, 1)?);
            Ok(0)
        }),
        "getLightbarSirenMode" => get!(ret_int, lightbar_siren_mode),
        "setLightbarSirenMode" => m!(1, |v, cx, cf| {
            v.set_lightbar_siren_mode(int_arg(cf, 1)?);
            Ok(0)
        }),
        "getSirenStartTime" => {
            m!(0, |v, cx, cf| ret(
                cf,
                Object::Number(v.siren_start_time.get())
            ))
        }
        "setSirenStartTime" => m!(1, |v, cx, cf| {
            let Object::Number(t) = cf.get(1) else {
                return Err(type_error("double", &cf.get(1)));
            };
            v.siren_start_time.set(t);
            Ok(0)
        }),
        "hasHorn" => m!(0, |v, cx, cf| ret_bool(
            cf,
            v.need_script()?.sound.horn_enable
        )),
        "onHornStart" => m!(0, |v, cx, cf| {
            v.on_horn_start(cx);
            Ok(0)
        }),
        "onHornStop" => m!(0, |v, cx, cf| {
            v.sound_horn_on.set(false);
            Ok(0)
        }),
        "onBackMoveSignalStart" => m!(0, |v, cx, cf| {
            v.sound_back_move_on.set(true);
            Ok(0)
        }),
        "onBackMoveSignalStop" => m!(0, |v, cx, cf| {
            v.sound_back_move_on.set(false);
            Ok(0)
        }),
        "isAlarmed" => get!(ret_bool, alarmed),
        "setAlarmed" => m!(1, |v, cx, cf| {
            v.set_alarmed(bool_arg(cf, 1)?);
            Ok(0)
        }),
        "triggerAlarm" => m!(0, |v, cx, cf| {
            v.trigger_alarm(cx)?;
            Ok(0)
        }),
        "playSound" | "playSoundImpl" => m!(1..2, |v, cx, cf, n| {
            let _ = n;
            let sound = v.play_sound(cx, &string_arg_nn(cf, 1)?);
            ret(cf, Object::Number(sound as f64))
        }),
        "stopSound" => m!(1, |v, cx, cf| {
            let Object::Number(sound) = cf.get(1) else {
                return Err(type_error("long", &cf.get(1)));
            };
            v.stop_sound(cx, sound as i64);
            ret_int(cf, 0)
        }),

        // ---- towing ----
        "getVehicleTowing" => m!(0, |v, cx, cf| ret_opt(cf, v.towing.borrow().upgrade())),
        "getVehicleTowedBy" => m!(0, |v, cx, cf| ret_opt(cf, v.towed_by.borrow().upgrade())),
        "getTowAttachmentSelf" => {
            m!(0, |v, cx, cf| ret_str(
                cf,
                v.tow_attachment_self.borrow().as_deref()
            ))
        }
        "getTowAttachmentOther" => {
            m!(0, |v, cx, cf| ret_str(
                cf,
                v.tow_attachment_other.borrow().as_deref()
            ))
        }
        "canAttachTrailer" => m!(3..4, |v, cx, cf, n| {
            let other = vehicle_arg(cf, 1)?.ok_or_else(npe)?;
            let (a, b) = (string_arg(cf, 2)?, string_arg(cf, 3)?);
            let reconnect = n == 4 && bool_arg(cf, 4)?;
            ret_bool(
                cf,
                v.can_attach_trailer(cx, &other, a.as_deref(), b.as_deref(), reconnect),
            )
        }),
        "addPointConstraint" => m!(4..5, |v, cx, cf, n| {
            let _ = n;
            let other = vehicle_arg(cf, 2)?.ok_or_else(npe)?;
            let (a, b) = (string_arg(cf, 3)?, string_arg(cf, 4)?);
            v.add_point_constraint(cx, &other, a.as_deref(), b.as_deref())?;
            Ok(0)
        }),
        "breakConstraint" => m!(2..3, |v, cx, cf, n| {
            v.break_constraint(cx, bool_arg(cf, n - 1)?);
            Ok(0)
        }),
        "beginAttachingTrailer" => m!(0, |v, cx, cf| {
            v.begin_attach_trailer_ms.set(cx.world().now_ms.get());
            Ok(0)
        }),
        "stopAttachingTrailer" => m!(0, |v, cx, cf| {
            v.begin_attach_trailer_ms.set(0);
            Ok(0)
        }),
        _ => return None,
    })
}

/// BaseVehicle.choosenParts, a java.util.HashMap<String, String>, as Lua's `put` and `get` reach it.
pub struct ChoosenParts(Rc<VehicleObject>);

impl crate::se::krka::kahlua::vm::object::Userdata for ChoosenParts {
    fn class(&self) -> &'static crate::se::krka::kahlua::vm::object::JavaClass {
        crate::zombie::lua::exposer::class_named("java.util.HashMap")
    }
    fn java_to_string(&self) -> String {
        format!("{:?}", self.0.choosen_parts.borrow())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl VehicleObject {
    /// zombie.pathfind.PolygonalMap2.intersectLineWithVehicle
    pub fn intersect_line(&self, cx: &Cx, from: [f32; 2], to: [f32; 2]) -> Option<Vector2> {
        let poly: Quad = self.polys(cx)?.poly;
        let ([x1, y1], [x2, y2]) = (from, to);
        let mut nearest = f32::MAX;
        let mut out = None;
        for i in 0..4 {
            let (p, q) = (poly[i], poly[(i + 1) % 4]);
            let denom = f64::from((q.y - p.y) * (x2 - x1) - (q.x - p.x) * (y2 - y1));
            if denom == 0.0 {
                return None;
            }
            let ua = f64::from((q.x - p.x) * (y1 - p.y) - (q.y - p.y) * (x1 - p.x)) / denom;
            let ub = f64::from((x2 - x1) * (y1 - p.y) - (y2 - y1) * (x1 - p.x)) / denom;
            if (0.0..=1.0).contains(&ua) && (0.0..=1.0).contains(&ub) {
                let x = (f64::from(x1) + ua * f64::from(x2 - x1)) as f32;
                let y = (f64::from(y1) + ua * f64::from(y2 - y1)) as f32;
                let (dx, dy) = (f64::from(x - x1), f64::from(y - y1));
                let dist = (dx * dx + dy * dy).sqrt() as f32;
                if dist < nearest {
                    out = Some(Vector2::new(x, y));
                    nearest = dist;
                }
            }
        }
        out
    }
}

/// The vehicles of the loaded chunks `min..max`, chunk by chunk (rows first), as the callers walk `chunk.vehicles`
pub(super) fn in_chunks(
    cx: &Cx,
    (x0, y0): (i32, i32),
    (x1, y1): (i32, i32),
) -> Vec<Rc<VehicleObject>> {
    let all = cx.world().vehicles.borrow();
    let mut out: Vec<_> = all
        .iter()
        .filter_map(|v| Some((v.chunk.get()?, v.clone())))
        .filter(|((x, y), _)| (x0..x1).contains(x) && (y0..y1).contains(y))
        .collect();
    out.sort_by_key(|((x, y), _)| (*y, *x));
    out.into_iter().map(|(_, v)| v).collect()
}
fn around_player(cx: &Cx, x: f32, y: f32) -> Vec<Rc<VehicleObject>> {
    let min = |v: f32| (pz_math::fastfloor(v) - 4) / 8 - 1;
    let max = |v: f32| f64::from((v + 4.0) / 8.0).ceil() as i32 + 1;
    in_chunks(cx, (min(x), min(y)), (max(x), max(y)))
}

/// zombie.characters.IsoPlayer.getUseableVehicle
pub fn get_useable_vehicle(cx: &mut Cx, chr: &Chr) -> Result<Option<Rc<VehicleObject>>, Fail> {
    if cx.world().player_vehicle.borrow().is_some() {
        return Ok(None);
    }
    let (x, y, _) = chr_xyz(chr)?;
    for v in around_player(cx, x, y) {
        if v.get_useable_part(cx, chr, true)?.is_some() {
            return Ok(Some(v));
        }
    }
    Ok(None)
}

/// zombie.characters.IsoPlayer.getNearVehicle. The vehicle's target alpha counts as not 0.
pub fn get_near_vehicle(cx: &mut Cx, chr: &Chr) -> Result<Option<Rc<VehicleObject>>, Fail> {
    if cx.world().player_vehicle.borrow().is_some() {
        return Ok(None);
    }
    let (x, y, z) = chr_xyz(chr)?;
    let f = cx.forward_direction(chr)?;
    let z = pz_math::fastfloor(z);
    for v in around_player(cx, x, y) {
        let (vx, vy, vz) = v.xyz();
        let (dx, dy) = (vx - x, vy - y);
        if v.script().is_none() || z != pz_math::fastfloor(vz) || dx * dx + dy * dy >= 16.0 {
            continue;
        }
        let Some(p) = v.intersect_line(cx, [x, y], [x + f.x * 4.0, y + f.y * 4.0]) else {
            continue;
        };
        if !cx.line_clear_collide([x, y], [p.x, p.y], z, &v, false, true)? {
            return Ok(Some(v));
        }
    }
    Ok(None)
}

/// zombie.iso.IsoGridSquare.getVehicleContainer
pub fn get_vehicle_container(cx: &Cx, (x, y, z): (i32, i32, i32)) -> Option<Rc<VehicleObject>> {
    let min = |v: i32| pz_math::fastfloor((v as f32 - 4.0) / 8.0);
    let max = |v: i32| f64::from((v as f32 + 4.0) / 8.0).ceil() as i32;
    let all = in_chunks(cx, (min(x), min(y)), (max(x), max(y)));
    all.into_iter()
        .find(|v| v.is_intersecting_square(cx, x, y, z))
}

fn part_of(cf: &FrameRef) -> Option<Rc<VehiclePartObject>> {
    let Object::Userdata(u) = cf.get(0) else {
        return None;
    };
    container_part(&u)
}

/// zombie.inventory.ItemContainer.getVehiclePart
pub fn container_part(
    u: &Rc<dyn crate::se::krka::kahlua::vm::object::Userdata>,
) -> Option<Rc<VehiclePartObject>> {
    let c = u.as_any().downcast_ref::<MapContainerObject>()?;
    let part = c.vehicle_part.borrow().upgrade();
    part
}

/// zombie.inventory.ItemContainer.getVehicleDoorPart (a seat: getVehicleSeatDoorPart)
pub(in crate::zombie::lua) fn container_door_part(
    part: &Rc<VehiclePartObject>,
) -> Option<Rc<VehiclePartObject>> {
    let vehicle = part.vehicle.upgrade();
    if part.is_seat() {
        let seat = part.get_container_seat_number();
        return vehicle.filter(|_| seat >= 0)?.get_passenger_door(seat);
    }
    if part.is_vehicle_trunk() {
        let trunk = vehicle?.get_part_by_id(Some("TrunkDoor"));
        if let Some(trunk) = trunk.filter(|t| t.door.borrow().is_some()) {
            return Some(trunk);
        }
    }
    let has_door = part.door.borrow().is_some();
    has_door.then(|| part.clone())
}

/// The methods of ItemContainer that ask for its `vehiclePart`
fn container_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getVehiclePart" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_opt(cf, part_of(cf))
        },
        "getVehicle" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_opt(cf, part_of(cf).and_then(|p| p.vehicle.upgrade()))
        },
        "isVehiclePart" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, part_of(cf).is_some())
        },
        "isVehicleSeat" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, part_of(cf).is_some_and(|p| p.is_seat()))
        },
        // ItemContainer.doesVehicleDoorNeedOpening
        "doesVehicleDoorNeedOpening" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let door = part_of(cf).and_then(|p| container_door_part(&p));
            let shut =
                door.is_some_and(|p| p.door.borrow().as_ref().is_some_and(|d| !d.open.get()));
            ret_bool(cf, shut)
        },
        _ => return None,
    })
}

pub(in crate::zombie::lua) fn choosen_method(name: &str) -> Option<Imp> {
    fn parts(cf: &FrameRef) -> Option<Rc<VehicleObject>> {
        let Object::Userdata(u) = cf.get(0) else {
            return None;
        };
        let p = u.as_any().downcast_ref::<ChoosenParts>()?;
        Some(p.0.clone())
    }
    Some(match name {
        "get" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = parts(cf).ok_or_else(npe)?;
            let key = string_arg_nn(cf, 1)?;
            let found = v.choosen_parts.borrow().get(&key).cloned();
            ret_str(cf, found.as_deref())
        },
        "put" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let v = parts(cf).ok_or_else(npe)?;
            let (key, value) = (string_arg_nn(cf, 1)?, string_arg_nn(cf, 2)?);
            let old = v.choosen_parts.borrow_mut().insert(key, value);
            ret_str(cf, old.as_deref())
        },
        _ => return None,
    })
}

/// The methods of this module; `None` for the others.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        "zombie.vehicles.BaseVehicle" => method(name),
        "zombie.vehicles.VehiclePart" => super::exposed_part::part_method(name),
        "zombie.vehicles.VehicleDoor" => super::exposed_part::door_method(name),
        "zombie.vehicles.VehicleWindow" => super::exposed_part::window_method(name),
        "zombie.vehicles.VehicleLight" => super::exposed_part::light_method(name),
        super::device::DEVICE => super::device::method(name),
        super::device::PRESETS => super::device::presets_method(name),
        super::device::ENTRY => super::device::entry_method(name),
        "zombie.characters.IsoPlayer" => super::exposed_player::player_method(name),
        "zombie.iso.sprite.IsoSpriteInstance" => super::exposed_player::sprite_method(name),
        "zombie.vehicles.VehicleType" => super::exposed_player::type_method(name),
        "zombie.iso.IsoObjectPicker" if name == "PickVehicle" => {
            Some(super::exposed_player::pick_vehicle())
        }
        "zombie.inventory.ItemContainer" => container_method(name),
        "zombie.iso.IsoCell" if name == "getVehicles" => Some(|s, _, cf, n| {
            want_args(n, true, 0)?;
            let all = s.state.vehicles.vehicles.borrow().clone();
            ret(cf, list(all.into_iter().map(ud)))
        }),
        "zombie.iso.IsoGridSquare" => match name {
            "getVehicleContainer" => Some(|s, t, cf, n| {
                want_args(n, true, 0)?;
                let at = square_xyz(cf)?;
                ret_opt(cf, get_vehicle_container(&Cx { s, t }, at))
            }),
            "isVehicleIntersecting" => Some(|s, t, cf, n| {
                want_args(n, true, 0)?;
                let at = square_xyz(cf)?;
                ret_bool(cf, get_vehicle_container(&Cx { s, t }, at).is_some())
            }),
            _ => None,
        },
        "java.util.HashMap" => choosen_method(name),
        _ if class.starts_with("zombie.scripting.objects.VehicleScript") => {
            super::script_object::method(class, name)
        }
        _ => None,
    }
}

/// The global functions of LuaManager.GlobalObject about vehicles; `None` for the others.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        "getVehicleById" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            ret_opt(cf, s.state.vehicles.by_id(int_arg(cf, 0)? as i16))
        },
        "sendClientCommand" => super::exposed_player::send_client_command_global(),
        "getItemNameFromFullType" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let full = string_arg_nn(cf, 0)?;
            let c = crate::zombie::lua::new_game_player::client(s)?;
            // Item.OnScriptsLoaded put every script item's name there
            let name = c
                .translator
                .borrow_mut()
                .get_item_name_from_full_type(&full, None);
            let name = name.map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
            ret_str(cf, Some(&name))
        },
        // only a client of a server sends it
        "sendSwitchSeat" => |_, _, _, n| {
            want_args(n, false, 4)?;
            Ok(0)
        },
        "removeVehicle" => |s, t, cf, n| {
            want_args(n, false, 2)?;
            let v = vehicle_arg(cf, 1)?.ok_or_else(npe)?;
            v.permanently_remove(&mut Cx { s, t })?;
            Ok(0)
        },
        _ => return None,
    })
}
