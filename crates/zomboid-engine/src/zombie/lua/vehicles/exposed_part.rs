//! zombie.vehicles.VehiclePart, VehicleDoor, VehicleWindow and VehicleLight as Lua calls them.
use std::rc::Rc;

use super::device::{device_arg, DeviceObject, Parent};
use super::exposed::{item_arg, part_arg, ret_item, ret_square};
use super::part::{PartPiece, PieceObject, VehicleLight, VehiclePartObject};
use super::script_object::{PieceAt, ScriptPiece};
use super::Cx;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::lua::exposed_client::Vector3fObject;
use crate::zombie::lua::exposed_doors::player_arg;
use crate::zombie::lua::exposed_methods::{
    arg_count_error, bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_opt,
    ret_str, string_arg, string_arg_nn, this, ud, ArrayListObject,
};
use crate::zombie::lua::exposer::{Fail, Imp};

macro_rules! m {
    ($min:literal..$max:literal, |$v:ident, $cx:ident, $cf:ident, $n:ident| $e:expr) => {{
        let f: Imp = |s, t, $cf, n| {
            let $n = n - 1;
            if !($min..=$max).contains(&$n) {
                return Err(arg_count_error($max, $n));
            }
            let $v = part_arg($cf, 0)?.ok_or_else(npe)?;
            #[allow(unused_variables)]
            let $cx = &mut Cx { s, t };
            // the borrows of `$v` end before it does
            let r: crate::zombie::lua::exposer::Ret = $e;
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
macro_rules! get {
    ($ret:ident, $field:ident) => {
        m!(0, |v, cx, cf| $ret(cf, v.$field.get()))
    };
}

impl VehiclePartObject {
    /// zombie.vehicles.VehiclePart.getDeviceData; the saved one is made an object on the first call
    pub fn get_device_data(self: &Rc<Self>) -> Option<Rc<DeviceObject>> {
        if self.device.borrow().is_none() {
            let saved = self.saved_device.borrow_mut().take()?;
            *self.device.borrow_mut() = Some(DeviceObject::of_part(self, Some(saved)));
        }
        self.device.borrow().clone()
    }
}

pub fn part_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getId" => m!(0, |v, cx, cf| ret_str(cf, v.get_id().as_deref())),
        "getIndex" => m!(0, |v, cx, cf| ret_int(cf, v.get_index()?)),
        "getArea" => m!(0, |v, cx, cf| ret_str(cf, v.get_area().as_deref())),
        "getOwner" | "getVehicle" => m!(0, |v, cx, cf| ret_opt(cf, v.vehicle.upgrade())),
        "getX" => m!(0, |v, cx, cf| ret_float(cf, v.owner()?.xyz().0)),
        "getY" => m!(0, |v, cx, cf| ret_float(cf, v.owner()?.xyz().1)),
        "getZ" => m!(0, |v, cx, cf| ret_float(cf, v.owner()?.xyz().2)),
        "getSquare" => m!(0, |v, cx, cf| ret_square(cx, cf, v.owner()?.square_at())),
        "getScriptPart" => m!(0, |v, cx, cf| {
            let at = v.script_part.borrow().clone();
            let o = at.map(|(script, i)| {
                Rc::new(ScriptPiece {
                    script,
                    at: PieceAt::Part(i),
                })
            });
            ret_opt(cf, o)
        }),
        "getCategory" => m!(0, |v, cx, cf| {
            let c = v.category.borrow().clone();
            ret_str(cf, c.as_deref())
        }),
        "getItemType" => m!(0, |v, cx, cf| {
            let l = v.get_item_type().map(|all| {
                let all = all.iter().map(|s| Object::str(s)).collect();
                Rc::new(ArrayListObject(std::cell::RefCell::new(all)))
            });
            ret_opt(cf, l)
        }),
        "getTable" => m!(1, |v, cx, cf| {
            let t = v.get_table(string_arg(cf, 1)?.as_deref())?;
            ret(cf, t.map_or(Object::Nil, Object::Table))
        }),
        "getLuaFunction" => {
            m!(1, |v, cx, cf| ret_str(
                cf,
                v.get_lua_function(&string_arg_nn(cf, 1)?).as_deref()
            ))
        }
        "getParent" => m!(0, |v, cx, cf| ret_opt(cf, v.get_parent())),
        "getChildCount" => m!(0, |v, cx, cf| ret_int(cf, v.children.borrow().len() as i32)),
        "getChild" => m!(1, |v, cx, cf| ret_opt(cf, v.get_child(int_arg(cf, 1)?))),
        "addChild" => m!(1, |v, cx, cf| {
            let child = part_arg(cf, 1)?.ok_or_else(npe)?;
            v.children.borrow_mut().push(Rc::downgrade(&child));
            Ok(0)
        }),
        "getModData" => m!(0, |v, cx, cf| ret(cf, Object::Table(v.get_mod_data()))),
        "hasModData" => m!(0, |v, cx, cf| ret_bool(cf, v.has_mod_data())),

        // ---- the item ----
        "getInventoryItem" => m!(0, |v, cx, cf| ret_item(cf, v.get_inventory_item())),
        "setInventoryItem" => m!(1..2, |v, cx, cf, n| {
            let skill = if n == 2 { int_arg(cf, 2)? } else { 0 };
            v.set_inventory_item(cx, item_arg(cf, 1)?, skill)?;
            Ok(0)
        }),
        "isInventoryItemUninstalled" => {
            m!(0, |v, cx, cf| ret_bool(
                cf,
                v.is_inventory_item_uninstalled()
            ))
        }
        "doInventoryItemStats" => m!(2, |v, cx, cf| {
            v.do_inventory_item_stats(cx, item_arg(cf, 1)?.as_ref(), int_arg(cf, 2)?)?;
            Ok(0)
        }),
        "setRandomCondition" => m!(1, |v, cx, cf| {
            v.set_random_condition(cx, item_arg(cf, 1)?.as_ref())?;
            Ok(0)
        }),
        "getCondition" => get!(ret_int, condition),
        "setCondition" => m!(1, |v, cx, cf| {
            v.set_condition(cx, int_arg(cf, 1)?)?;
            Ok(0)
        }),
        "damage" => m!(1, |v, cx, cf| {
            v.damage(cx, int_arg(cf, 1)?)?;
            Ok(0)
        }),
        "repair" => m!(0, |v, cx, cf| {
            v.repair(cx)?;
            Ok(0)
        }),
        "isSpecificItem" => get!(ret_bool, specific_item),
        "getWheelFriction" => get!(ret_float, wheel_friction),
        "getMechanicSkillInstaller" => get!(ret_int, mechanic_skill_installer),
        "getSuspensionDamping" => get!(ret_float, suspension_damping),
        "getSuspensionCompression" => get!(ret_float, suspension_compression),
        "getEngineLoudness" => get!(ret_float, engine_loudness),
        "getDurability" => get!(ret_float, durability),
        "getWheelIndex" => m!(0, |v, cx, cf| ret_int(cf, v.get_wheel_index())),
        "setModelVisible" => m!(2, |v, cx, cf| {
            v.set_model_visible(cx, &string_arg_nn(cf, 1)?, bool_arg(cf, 2)?)?;
            Ok(0)
        }),
        "setAllModelsVisible" => m!(1, |v, cx, cf| {
            v.set_all_models_visible(cx, bool_arg(cf, 1)?)?;
            Ok(0)
        }),

        // ---- the container ----
        "getItemContainer" => m!(0, |v, cx, cf| ret_opt(cf, v.get_item_container())),
        "isContainer" => m!(0, |v, cx, cf| ret_bool(cf, v.is_container())),
        "getContainerCapacity" => m!(0..1, |v, cx, cf, n| {
            let mut capacity = v.get_container_capacity()?;
            let chr = if n == 1 { player_arg(cf, 1)? } else { None };
            if let (Some(chr), Some(c)) = (chr, v.get_item_container()) {
                let class =
                    crate::zombie::lua::exposer::class_named("zombie.inventory.ItemContainer");
                let f = crate::zombie::lua::exposer::Invoker::new(
                    class,
                    "getEffectiveCapacity",
                    1,
                    true,
                    cx.s,
                );
                let args = [ud(c), Object::Userdata(chr)];
                let r = cx.t.call_args(&Object::Function(Rc::new(f)), &args);
                if let Object::Number(d) = r.map_err(Fail::Lua)? {
                    capacity = d as i32;
                }
            }
            ret_int(cf, capacity)
        }),
        "setContainerCapacity" => m!(1, |v, cx, cf| {
            v.set_container_capacity(int_arg(cf, 1)?);
            Ok(0)
        }),
        "getContainerContentType" => {
            m!(0, |v, cx, cf| ret_str(
                cf,
                v.get_container_content_type().as_deref()
            ))
        }
        "getContainerContentAmount" => {
            m!(0, |v, cx, cf| ret_float(
                cf,
                v.get_container_content_amount()
            ))
        }
        "setContainerContentAmount" => m!(1..3, |v, cx, cf, n| {
            let (force, no_update) = if n == 3 {
                (bool_arg(cf, 2)?, bool_arg(cf, 3)?)
            } else {
                (false, false)
            };
            v.set_container_content_amount(cx, float_arg(cf, 1)?, force, no_update)?;
            Ok(0)
        }),
        "getContainerSeatNumber" => m!(0, |v, cx, cf| ret_int(cf, v.get_container_seat_number())),
        "isSeat" => m!(0, |v, cx, cf| ret_bool(cf, v.is_seat())),
        "isVehicleTrunk" => m!(0, |v, cx, cf| ret_bool(cf, v.is_vehicle_trunk())),

        // ---- door, window, light, radio ----
        "getDoor" => m!(0, |v, cx, cf| ret(cf, v.piece(PartPiece::Door))),
        "getWindow" => m!(0, |v, cx, cf| ret(cf, v.piece(PartPiece::Window))),
        "getLight" => m!(0, |v, cx, cf| ret(cf, v.piece(PartPiece::Light))),
        "getChildWindow" => m!(0, |v, cx, cf| ret_opt(cf, v.get_child_window())),
        "findWindow" => m!(0, |v, cx, cf| {
            let child = v.get_child_window();
            ret(
                cf,
                child.map_or(Object::Nil, |c| c.piece(PartPiece::Window)),
            )
        }),
        "createSpotLight" => m!(6, |v, cx, cf| {
            let f = |i| float_arg(cf, i);
            v.create_spot_light([f(1)?, f(2)?], f(3)?, f(4)?, f(5)?, int_arg(cf, 6)?);
            Ok(0)
        }),
        "createSpotLightColor" => m!(9, |v, cx, cf| {
            let f = |i| float_arg(cf, i);
            v.create_spot_light([f(1)?, f(2)?], f(3)?, f(4)?, f(5)?, int_arg(cf, 6)?);
            if let Some(light) = v.light.get() {
                let (r, g, b) = (f(7)?, f(8)?, f(9)?);
                v.light.set(Some(VehicleLight { r, g, b, ..light }));
            }
            Ok(0)
        }),
        "getLightDistance" => m!(0, |v, cx, cf| ret_float(cf, v.get_light_distance())),
        "getLightIntensity" => m!(0, |v, cx, cf| ret_float(cf, v.get_light_intensity())),
        "getLightFocusing" => m!(0, |v, cx, cf| ret_float(cf, v.get_light_focusing())),
        "setLightActive" => m!(1, |v, cx, cf| {
            v.set_light_active(bool_arg(cf, 1)?);
            Ok(0)
        }),
        "createSignalDevice" => m!(0, |v, cx, cf| {
            if v.get_device_data().is_none() {
                *v.device.borrow_mut() = Some(DeviceObject::of_part(&v, None));
            }
            ret_opt(cf, v.get_device_data())
        }),
        "getDeviceData" => m!(0, |v, cx, cf| ret_opt(cf, v.get_device_data())),
        "setDeviceData" => m!(1, |v, cx, cf| {
            let data = device_arg(cf, 1)?;
            if let Some(old) = v.get_device_data() {
                old.clean_sounds_and_emitter(cx.s);
            }
            let d = data.unwrap_or_else(|| DeviceObject::of_part(&v, None));
            *d.parent.borrow_mut() = Parent::Part(Rc::downgrade(&v));
            *v.saved_device.borrow_mut() = None;
            *v.device.borrow_mut() = Some(d);
            Ok(0)
        }),
        _ => return None,
    })
}

/// The part behind a VehicleDoor, VehicleWindow or VehicleLight value
fn piece(cf: &FrameRef) -> Result<Rc<VehiclePartObject>, Fail> {
    let u = this::<PieceObject>(cf)?;
    let p = u.as_any().downcast_ref::<PieceObject>();
    p.and_then(|p| p.part.upgrade()).ok_or_else(npe)
}
macro_rules! with {
    ($count:literal, $field:ident, |$x:ident, $part:ident, $cf:ident| $e:expr) => {{
        let f: Imp = |_, _, $cf, n| {
            crate::zombie::lua::exposed_methods::want_args(n, true, $count)?;
            let $part = piece($cf)?;
            let $x = $part.$field.borrow().clone().ok_or_else(npe)?;
            $e
        };
        f
    }};
}

pub fn door_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isOpen" => with!(0, door, |d, p, cf| ret_bool(cf, d.open.get())),
        "isLocked" => with!(0, door, |d, p, cf| ret_bool(cf, d.locked.get())),
        "isLockBroken" => with!(0, door, |d, p, cf| ret_bool(cf, d.lock_broken.get())),
        "setOpen" => with!(1, door, |d, p, cf| {
            d.open.set(bool_arg(cf, 1)?);
            Ok(0)
        }),
        "setLocked" => with!(1, door, |d, p, cf| {
            d.locked.set(bool_arg(cf, 1)?);
            Ok(0)
        }),
        "setLockBroken" => with!(1, door, |d, p, cf| {
            d.lock_broken.set(bool_arg(cf, 1)?);
            Ok(0)
        }),
        _ => return None,
    })
}

pub fn window_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getPart" => with!(0, window, |w, p, cf| {
            let _ = w;
            ret_opt(cf, Some(p))
        }),
        "getHealth" => with!(0, window, |w, p, cf| {
            let _ = w;
            ret_int(cf, p.condition.get())
        }),
        "isDestroyed" => with!(0, window, |w, p, cf| {
            let _ = w;
            ret_bool(cf, p.condition.get() == 0)
        }),
        "isOpenable" => with!(0, window, |w, p, cf| ret_bool(cf, w.openable.get())),
        "isOpen" => with!(0, window, |w, p, cf| ret_bool(cf, w.open.get())),
        "setOpen" => with!(1, window, |w, p, cf| {
            w.open.set(bool_arg(cf, 1)?);
            Ok(0)
        }),
        "getOpenDelta" => with!(0, window, |w, p, cf| ret_float(cf, w.open_delta.get())),
        "setOpenDelta" => with!(1, window, |w, p, cf| {
            w.open_delta.set(float_arg(cf, 1)?);
            Ok(0)
        }),
        "isHittable" => with!(0, window, |w, p, cf| {
            let _ = w;
            ret_bool(cf, p.is_window_hittable())
        }),
        "hit" => |s, t, cf, n| {
            crate::zombie::lua::exposed_methods::want_args(n, true, 1)?;
            piece(cf)?.hit_window(&mut Cx { s, t })?;
            Ok(0)
        },
        "damage" => |s, t, cf, n| {
            crate::zombie::lua::exposed_methods::want_args(n, true, 1)?;
            piece(cf)?.damage_window(&mut Cx { s, t }, int_arg(cf, 1)?)?;
            Ok(0)
        },
        _ => return None,
    })
}

pub fn light_method(name: &str) -> Option<Imp> {
    macro_rules! light {
        ($count:literal, |$l:ident, $cf:ident| $e:expr) => {{
            let f: Imp = |_, _, $cf, n| {
                crate::zombie::lua::exposed_methods::want_args(n, true, $count)?;
                let part = piece($cf)?;
                #[allow(unused_mut)]
                let mut $l = part.light.get().ok_or_else(npe)?;
                let r = $e;
                part.light.set(Some($l));
                r
            };
            f
        }};
    }
    Some(match name {
        "getActive" => light!(0, |l, cf| ret_bool(cf, l.active)),
        "setActive" => light!(1, |l, cf| {
            l.active = bool_arg(cf, 1)?;
            Ok(0)
        }),
        "getIntensity" => light!(0, |l, cf| ret_float(cf, l.intensity)),
        "getDistanization" => light!(0, |l, cf| ret_float(cf, l.dist)),
        "getFocusing" => light!(0, |l, cf| ret_int(cf, l.focusing)),
        "canFocusingUp" => light!(0, |l, cf| ret_bool(cf, l.focusing != 0)),
        "canFocusingDown" => light!(0, |l, cf| ret_bool(cf, l.focusing != 1)),
        "setFocusingUp" => light!(0, |l, _cf| {
            l.focusing = match l.focusing {
                0 => 0,
                f if f < 4 => 4,
                f if f < 10 => 10,
                f if f < 30 => 30,
                f if f < 100 => 100,
                _ => 0,
            };
            Ok(0)
        }),
        "setFocusingDown" => light!(0, |l, _cf| {
            l.focusing = match l.focusing {
                1 => 1,
                0 => 100,
                f if f > 30 => 30,
                f if f > 10 => 10,
                f if f > 4 => 4,
                _ => 1,
            };
            Ok(0)
        }),
        "getOffset" => light!(0, |l, cf| {
            let [x, y, z] = l.offset;
            let v = crate::org::joml::vector3f::Vector3f::new(x, y, z);
            ret_opt(
                cf,
                Some(Rc::new(Vector3fObject(std::cell::RefCell::new(v)))),
            )
        }),
        _ => return None,
    })
}
