//! What the vehicles' Lua asks of the player: zombie.characters.IsoPlayer and IsoGameCharacter, the methods only it
//! uses, IsoObjectPicker.PickVehicle, and `sendClientCommand`.
use std::rc::Rc;

use super::exposed::{get_near_vehicle, get_useable_vehicle, part_arg};
use super::Cx;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::lua::container_items::free_capacity_of;
use crate::zombie::lua::exposed_doors::player_arg;
use crate::zombie::lua::exposed_global_objects::{send_client_command, send_mechanic_action_done};
use crate::zombie::lua::exposed_methods::{
    bool_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_opt, string_arg_nn, this, ud,
    want_args,
};
use crate::zombie::lua::exposed_player::player_receiver;
use crate::zombie::lua::exposed_world::enum_arg;
use crate::zombie::lua::exposer::{class_named, Fail, Imp, JavaEnum};
use crate::zombie::vehicles::vehicle_type::VehicleType;

/// Long.parseLong
fn parse_long(s: &str) -> Result<i64, Fail> {
    s.parse().map_err(|_| {
        Fail::Java(crate::se::krka::kahlua::vm::object::Throwable::Java {
            class: "java.lang.NumberFormatException",
            message: Some(format!("For input string: \"{s}\"")),
        })
    })
}

/// zombie.iso.sprite.IsoSpriteInstance, the character's own (`def`): nothing animates it
struct CharacterSprite;
impl Userdata for CharacterSprite {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.iso.sprite.IsoSpriteInstance")
    }
    fn java_to_string(&self) -> String {
        "zombie.iso.sprite.IsoSpriteInstance@0".into()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub fn sprite_method(name: &str) -> Option<Imp> {
    (name == "isFinished").then_some(|_, _, cf, n| {
        want_args(n, true, 0)?;
        ret_bool(cf, false)
    })
}

pub fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getVehicle" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player_arg(cf, 0)?;
            ret_opt(cf, s.state.vehicles.player_vehicle.borrow().clone())
        },
        // IsoGameCharacter.getFreeInventoryCapacity: getInventory().getFreeCapacity(this)
        "getFreeInventoryCapacity" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let inventory: Rc<dyn Userdata> = player_receiver(cf)?.inventory.clone();
            let chr = player_arg(cf, 0)?;
            ret_float(cf, free_capacity_of(s, &inventory, chr.as_ref())?)
        },
        "isSeatedInVehicle" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let chr = player_arg(cf, 0)?;
            let v = s.state.vehicles.player_vehicle.borrow().clone();
            ret_bool(cf, v.is_some_and(|v| v.get_seat(chr.as_ref()) != -1))
        },
        "isDriving" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let chr = player_arg(cf, 0)?;
            let v = s.state.vehicles.player_vehicle.borrow().clone();
            let driving = v.is_some_and(|v| {
                v.get_seat(chr.as_ref()) == 0 && v.physics.get() && !v.is_stopped()
            });
            ret_bool(cf, driving)
        },
        "getUseableVehicle" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let chr = player_arg(cf, 0)?.ok_or_else(npe)?;
            let v = get_useable_vehicle(&mut Cx { s, t }, &chr)?;
            ret_opt(cf, v)
        },
        "getNearVehicle" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let chr = player_arg(cf, 0)?.ok_or_else(npe)?;
            let v = get_near_vehicle(&mut Cx { s, t }, &chr)?;
            ret_opt(cf, v)
        },
        // IsoMovingObject.DistTo(int, int): IsoUtils.DistanceManhatten
        "DistTo" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let p = player_receiver(cf)?;
            let (x, y) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let p = p.player.borrow();
            let m = &p.character.moving;
            ret_float(cf, (x as f32 - m.x).abs() + (y as f32 - m.y).abs())
        },
        // IsoGameCharacter.PlayAnimUnlooped: empty
        "PlayAnimUnlooped" => |_, _, _, n| {
            want_args(n, true, 1)?;
            Ok(0)
        },
        // IsoObject.getSpriteDef
        "getSpriteDef" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(Rc::new(CharacterSprite)))
        },
        // IsoPlayer.getOnlineID: SinglePlayerClient.update sets it to the player's index
        "getOnlineID" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_int(cf, 0)
        },
        "isBlockMovement" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let chr = player_arg(cf, 0)?.ok_or_else(npe)?;
            ret_bool(cf, Cx { s, t }.is_block_movement(&chr)?)
        },
        "isMechanicsCheat" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let v = p.player.borrow().character.cheats.is_set("MechanicsCheat");
            ret_bool(cf, v)
        },
        "getMechanicsItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = player_receiver(cf)?;
            let id = parse_long(&string_arg_nn(cf, 1)?)?;
            let v = p.player.borrow().mechanics_item.get(&id).copied();
            ret(cf, v.map_or(Object::Nil, |v| Object::Number(v as f64)))
        },
        "addMechanicsItem" => |s, t, cf, n| {
            want_args(n, true, 3)?;
            let p = player_receiver(cf)?;
            let id = parse_long(&string_arg_nn(cf, 1)?)?;
            let part = part_arg(cf, 2)?;
            let Object::Number(milli) = cf.get(3) else {
                return Err(npe());
            };
            let known = p.player.borrow().mechanics_item.contains_key(&id);
            if !known {
                let (mut min, mut max) = (1, 1);
                let uninstall = part.ok_or_else(npe)?.get_table(Some("uninstall"))?;
                let skills = uninstall
                    .map(|t| KahluaTableImpl::rawget_str(&t, "skills"))
                    .transpose()
                    .map_err(Fail::Lua)?
                    .flatten();
                if let Some(skills) = skills {
                    let cx = &mut Cx { s, t };
                    for skill in skills.split(';') {
                        if !skill.contains("Mechanics") {
                            continue;
                        }
                        let number = skill.split(':').nth(1).ok_or_else(npe)?;
                        let number = parse_long(number)?;
                        if number >= 6 {
                            (min, max) = (3, 7);
                        } else if number >= 4 {
                            (min, max) = (3, 5);
                        } else if number >= 2 {
                            (min, max) = (2, 4);
                        } else if cx.rand(|r| r.next(3))? == 0 {
                            (min, max) = (2, 2);
                        }
                        min *= 2;
                        max *= 2;
                    }
                }
                let xp = Cx { s, t }.rand(|r| r.next_range(min, max))?;
                crate::zombie::lua::exposed_xp::add_xp(
                    s,
                    t,
                    &p,
                    "Mechanics",
                    xp as f32,
                    true,
                    false,
                )?;
            }
            p.player
                .borrow_mut()
                .mechanics_item
                .insert(id, milli as i64);
            Ok(0)
        },
        // IsoObject.sendObjectChange(change, table): SinglePlayerServer's packet to the client. NOT PORTED: the other
        // changes of a player
        "sendObjectChange" => |s, _, cf, n| {
            let p = player_receiver(cf)?;
            let change = enum_arg(
                cf,
                1,
                "zombie.core.properties.IsoObjectChange",
                "IsoObjectChange",
            )?
            .ok_or_else(npe)?;
            let change = change.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
            if change.name == "MECHANIC_ACTION_DONE" && n == 3 {
                let Object::Table(t) = cf.get(2) else {
                    return Err(npe());
                };
                let success = KahluaTableImpl::rawget_bool(&t, "success").map_err(Fail::Lua)?;
                send_mechanic_action_done(s, ud(p), success);
            }
            Ok(0)
        },
        // IsoPlayer.setBannedAttacking. PLACEHOLDER: the scene's player does not read it
        "setBannedAttacking" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            bool_arg(cf, 1)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.iso.IsoObjectPicker.PickVehicle: the vehicle under a point of the screen, at the player's level
pub fn pick_vehicle() -> Imp {
    |s, t, cf, n| {
        want_args(n, true, 2)?;
        let (x, y) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
        let z = match &s.state.iso_players.borrow()[0] {
            Some(Object::Userdata(u)) => super::vehicle::chr_xyz(u)?[2].floor(),
            _ => return Err(npe()),
        };
        let at = s.state.camera.borrow().as_ref().map(|c| {
            let (x, y) = (x as f32, y as f32);
            [c.x_to_iso(x, y, z), c.y_to_iso(x, y, z)]
        });
        let cx = &Cx { s, t };
        let all = s.state.vehicles.vehicles.borrow().clone();
        let found = at.and_then(|[x, y]| all.into_iter().find(|v| v.is_in_bounds(cx, x, y)));
        ret_opt(cf, found)
    }
}

/// zombie.vehicles.VehicleType as Lua holds it
pub struct VehicleTypeObject(pub VehicleType);
impl Userdata for VehicleTypeObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.vehicles.VehicleType")
    }
    fn java_to_string(&self) -> String {
        "zombie.vehicles.VehicleType@0".into()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn vehicle_type(cf: &FrameRef) -> Result<VehicleType, Fail> {
    let u = this::<VehicleTypeObject>(cf)?;
    let t = u.as_any().downcast_ref::<VehicleTypeObject>();
    t.map(|t| t.0.clone()).ok_or_else(npe)
}

pub fn type_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getBaseVehicleQuality" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, vehicle_type(cf)?.base_vehicle_quality)
        },
        "getRandomBaseVehicleQuality" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let ty = vehicle_type(cf)?;
            let v = Cx { s, t }.rand(|r| ty.get_random_base_vehicle_quality(r))?;
            ret_float(cf, v)
        },
        "getChanceToSpawnKey" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, vehicle_type(cf)?.chance_to_spawn_key)
        },
        _ => return None,
    })
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.vehicles.VehicleType", "getTypeFromName") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = match cf.get(0) {
                Object::Nil => None,
                _ => Some(string_arg_nn(cf, 0)?),
            };
            let ty = name.and_then(|n| s.state.vehicles.type_named(&n));
            ret_opt(cf, ty.map(|t| Rc::new(VehicleTypeObject(t))))
        },
        // single player: 1
        ("zombie.vehicles.BaseVehicle", "getFakeSpeedModifier") => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret_float(cf, 1.0)
        },
        _ => return None,
    })
}

/// LuaManager.GlobalObject.sendClientCommand([player, ]module, command, args)
pub fn send_client_command_global() -> Imp {
    |s, _, cf, n| {
        let i = i32::from(n == 4);
        want_args(n, false, 3 + i)?;
        if i == 1 && player_arg(cf, 0)?.is_none() {
            return Ok(0);
        }
        let (module, command) = (string_arg_nn(cf, i)?, string_arg_nn(cf, i + 1)?);
        let args = match cf.get(i + 2) {
            Object::Table(t) => Some(t),
            _ => None,
        };
        send_client_command(s, if i == 1 { 0 } else { -1 }, module, command, args);
        Ok(0)
    }
}
