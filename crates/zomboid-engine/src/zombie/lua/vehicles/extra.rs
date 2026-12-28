//! What the vehicles' Lua calls of other classes and nothing else ported yet: the fuel pumps, the cut of a smashed
//! window, the region of a square, the name of an item.
use super::story_host::add_vehicle_debug;
use super::{Cx, Rc};
use crate::java_formatter::FormatArg;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::inventory::item_picker_roll::script_int;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::lua::exposed_character::{owner, part_object, BODY_DAMAGE, BODY_PART};
use crate::zombie::lua::exposed_methods::{
    float_arg, int_arg, npe, ret, ret_str, string_arg, string_arg_nn, want_args, ArrayListObject,
};
use crate::zombie::lua::exposed_player::{has_trait, square_arg, square_xyz, xyz, MapObjectObject};
use crate::zombie::lua::exposed_world::direction_or_null;
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::lua::item_place::not_ported;
use crate::zombie::lua::new_game_player::{client, shared};
use crate::zombie::lua::world_object::grid_power;
use crate::zombie::randomized_world::vehicle_story_bodies::StoryZombie;
use crate::zombie::randomized_world::zone_story_bodies::StoryPerson;

/// `IsoPropertyType.FUEL_AMOUNT.getName()`
const FUEL_AMOUNT: &str = "fuelAmount";

/// A zombie that `addZombiesInOutfit` gives the Lua. The scene owns the zombies and makes this one in its next step:
/// NOT PORTED: every method of it.
struct NewZombie;

impl Userdata for NewZombie {
    fn class(&self) -> &'static JavaClass {
        &crate::zombie::lua::corpse_drag::ZOMBIE
    }
    fn java_to_string(&self) -> String {
        super::java_name("zombie.characters.IsoZombie", self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.Lua.LuaManager.GlobalObject.addZombiesInOutfit, standing zombies. NOT PORTED: the other states (crawler,
/// fake dead, knocked down...), `Core.getDebug()`, ZombieSpawnRecorder.
fn add_zombies_in_outfit(
    cx: &mut Cx,
    at: (i32, i32, i32),
    total: i32,
    outfit: Option<&str>,
    female_chance: Option<i32>,
    health: f32,
) -> Result<Vec<Object>, Fail> {
    let mut result = Vec::new();
    // IsoWorld.getZombiesDisabled
    if cx.sandbox_int("Zombies")? == 6 || cx.square(at.0, at.1, at.2).is_none() {
        return Ok(result);
    }
    for _ in 0..total {
        let dir = cx.rand(IsoDirections::get_random)?;
        let female = match female_chance {
            Some(c) => Some(cx.rand(|r| r.next(100))? < c),
            None => None,
        };
        let zombie = StoryZombie {
            square: at,
            dir,
            outfit: outfit.map(str::to_string),
            female,
            corpse: None,
            eats: None,
            person: StoryPerson {
                health: Some(health),
                ..Default::default()
            },
        };
        let mut people = cx.world().story_people.borrow_mut();
        people.zombies.push((zombie, Vec::new()));
        drop(people);
        result.push(Object::Userdata(Rc::new(NewZombie)));
    }
    Ok(result)
}

/// zombie.iso.IsoObject.getPipedFuelAmount of an object with a sprite. An empty pump may get the "out of gas"
/// sign beside it.
pub fn piped_fuel_amount(cx: &mut Cx, o: &MapObjectObject) -> Result<i32, Fail> {
    let table = o.mod_data(cx.s)?;
    let key = Object::str(FUEL_AMOUNT);
    let mut amount = match KahluaTableImpl::rawget(&table, &key).map_err(Fail::Lua)? {
        Object::Number(v) => v,
        _ => -1.0,
    };
    let Some(full) = o.property(cx.s, FUEL_AMOUNT)? else {
        return Ok(amount as i32);
    };
    if cx.sandbox_bool("FuelStationGasInfinite")? {
        return Ok(1000);
    }
    let generator = amount == -1.0
        && crate::zombie::lua::generator::allow_exterior(cx.s)?
        && crate::zombie::lua::object_power::have_electricity(cx.s, o.at)?;
    if amount == -1.0 && (generator || grid_power(cx.s, o.at)?) {
        let mut min = cx.sandbox_double("FuelStationGasMin")? as f32;
        let max = cx.sandbox_double("FuelStationGasMax")? as f32;
        if min > max {
            min = max;
        }
        let full = full.trim().parse::<i32>().map_err(|_| npe())? as f32;
        amount = f64::from(cx.rand(|r| r.next_float(full * min, full * max))? as i32);
        let no_gas = cx.zones(o.at.0, o.at.1).iter().any(|(t, _)| t == "NoGas");
        if no_gas || cx.rand(|r| r.next(100))? < cx.sandbox_int("FuelStationGasEmptyChance")? {
            amount = 0.0;
        }
        if amount == 0.0 && cx.rand(|r| r.next_bool(2))? {
            put_out_of_gas_sign(cx, o)?;
        }
        KahluaTableImpl::rawset(&table, key, Object::Number(amount));
    }
    Ok(amount as i32)
}

/// The sign part of zombie.iso.IsoObject.getPipedFuelAmount: beside the pump, on the side it faces (or, by a draw,
/// across from it for E and S)
fn put_out_of_gas_sign(cx: &mut Cx, o: &MapObjectObject) -> Result<(), Fail> {
    use IsoDirections as D;
    let mut facing = match o.property(cx.s, "Facing")?.as_deref() {
        Some("N") => D::N,
        Some("S") => D::S,
        Some("W") => D::W,
        _ => D::E,
    };
    if cx.rand(|r| r.next_bool(2))? {
        if facing == D::E {
            facing = D::W;
        }
        if facing == D::S {
            facing = D::N;
        }
    }
    let (x, y, z) = o.at;
    let at = (x + facing.dx(), y + facing.dy(), z);
    let count = |cx: &Cx, (x, y, z): (i32, i32, i32)| {
        let grid = cx.s.state.world_grid.borrow().clone()?;
        let grid = grid.borrow();
        grid.get_grid_square(x, y, z).map(|q| q.objects.len())
    };
    let zones = cx.zones(at.0, at.1);
    let sides = match facing {
        D::E | D::W => [(at.0, at.1 - 1, z), (at.0, at.1 + 1, z)],
        _ => [(at.0 + 1, at.1, z), (at.0 - 1, at.1, z)],
    };
    let free = |q| count(cx, q).is_some_and(|n| n < 2);
    let no_gas = zones.iter().any(|(t, _)| t == "NoGas");
    if no_gas || !free(at) || !sides.into_iter().all(free) {
        return Ok(());
    }
    // IsoGridSquare.getZombiesType
    let kind = cx.zones(x, y).into_iter();
    let kind = kind
        .filter(|(t, _)| t.eq_ignore_ascii_case("ZombiesType"))
        .map(|(_, name)| name)
        .next();
    let (sign, mut last) = match kind.flatten().as_deref() {
        Some("Fossoil") => ("location_shop_fossoil_01_", 8),
        Some("Gas2Go") => ("location_shop_gas2go_01_", 8),
        _ => ("signs_one-off_07_", 5),
    };
    if matches!(facing, D::E | D::W) {
        last += 1;
    }
    // IsoGridSquare.addTileObject; NOT PORTED: MapObjects.newGridSquare and loadGridSquare
    super::object_hits::put_object(cx, at, &format!("{sign}{last}"), -1)?;
    Ok(())
}

/// zombie.iso.IsoObject.setPipedFuelAmount
pub fn set_piped_fuel_amount(cx: &mut Cx, o: &MapObjectObject, units: i32) -> Result<(), Fail> {
    let units = units.max(0);
    if units != piped_fuel_amount(cx, o)? {
        let table = o.mod_data(cx.s)?;
        let v = Object::Number(f64::from(units));
        KahluaTableImpl::rawset(&table, Object::str(FUEL_AMOUNT), v);
    }
    Ok(())
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // zombie.iso.IsoGridSquare.addTileObject(String); NOT PORTED: MapObjects.newGridSquare and loadGridSquare
        ("zombie.iso.IsoGridSquare", "addTileObject") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg_nn(cf, 1)?;
            let at = square_xyz(cf)?;
            let o = super::object_hits::put_object(&mut Cx { s, t }, at, &name, -1)?;
            ret(cf, Object::Userdata(o))
        },
        // zombie.iso.IsoGridSquare.getSquareRegion
        ("zombie.iso.IsoGridSquare", "getSquareRegion") => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, _) = square_xyz(cf)?;
            let zones = Cx { s, t }.zones(x, y);
            let region = zones.into_iter().find(|(kind, _)| kind == "Region");
            match region {
                Some((_, name)) => ret_str(cf, name.as_deref()),
                None => ret_str(cf, Some("General")),
            }
        },
        // zombie.characters.BodyDamage.BodyDamage.setScratchedWindow()
        (BODY_DAMAGE, "setScratchedWindow") => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let p = owner(cf, BODY_DAMAGE)?;
            let cx = &mut Cx { s, t };
            let severity = cx.sandbox_int("InjurySeverity")?;
            let fast = has_trait(&p, &["fasthealer"]);
            let slow = has_trait(&p, &["slowhealer"]);
            let cut = cx.rand(|r| {
                let body = &mut p.player.borrow_mut().character.body_damage;
                body.set_scratched_window(r, fast, slow, severity)
            })?;
            let cut = cut.map_err(|e| not_ported(&e))?;
            ret(cf, part_object(&p, BODY_PART, cut))
        },
        _ => return None,
    })
}

/// The functions of LuaManager.GlobalObject
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        "getItemName" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg_nn(cf, 0)?;
            let c = client(s)?;
            let Some(i) = c.find_item(&name) else {
                return ret_str(cf, Some(&name));
            };
            let item = &shared(&c)?.scripts.items[i];
            let kind = script_int(item, "vehicleType");
            let mut t = c.translator.borrow_mut();
            let fail = |e: String| not_ported(&e);
            let display = t.get_item_name_from_full_type(&item.full_name(), None);
            let display = display.map_err(fail)?;
            if kind <= 0 {
                return ret_str(cf, Some(&display));
            }
            let kind = t
                .get_text(&format!("IGUI_VehicleType_{kind}"), &[])
                .map_err(fail)?;
            let args = [FormatArg::Str(display), FormatArg::Str(kind)];
            let text = t
                .get_text("IGUI_ItemNameMechanicalType", &args)
                .map_err(fail)?;
            ret_str(cf, Some(&text))
        },
        "addVehicleDebug" => |s, t, cf, n| {
            want_args(n, false, 4)?;
            let script = string_arg(cf, 0)?;
            let dir = direction_or_null(cf, 1)?;
            let skin = match cf.get(2) {
                Object::Number(d) => Some(d as i32),
                _ => None,
            };
            let at = xyz(&square_arg(cf, 3)?)?;
            let v = add_vehicle_debug(&mut Cx { s, t }, script.as_deref(), dir, skin, at)?;
            ret(cf, v.object())
        },
        "addZombiesInOutfit" => |s, t, cf, n| {
            // the shorter overloads give the longer ones these values
            const PLAIN: [Object; 12] = [
                Object::Boolean(false),
                Object::Boolean(false),
                Object::Boolean(false),
                Object::Boolean(false),
                Object::Boolean(false),
                Object::Boolean(false),
                Object::Number(1.0),
                Object::Boolean(false),
                Object::Number(0.0),
                Object::Boolean(false),
                Object::Boolean(false),
                Object::Boolean(false),
            ];
            if !matches!(n, 6 | 13 | 14 | 15 | 16 | 17 | 18) {
                return want_args(n, false, 6).map(|()| 0);
            }
            let at = (int_arg(cf, 0)?, int_arg(cf, 1)?, int_arg(cf, 2)?);
            let total = int_arg(cf, 3)?;
            let outfit = string_arg(cf, 4)?;
            let female_chance = match cf.get(5) {
                Object::Nil => None,
                _ => Some(int_arg(cf, 5)?),
            };
            for i in 6..n {
                let same = match (&PLAIN[i as usize - 6], cf.get(i)) {
                    (Object::Boolean(a), Object::Boolean(b)) => *a == b,
                    (Object::Number(a), Object::Number(b)) => i == 12 && b > 0.0 || *a == b,
                    _ => false,
                };
                if !same {
                    return Err(not_ported("addZombiesInOutfit: a zombie made in a state"));
                }
            }
            let health = if n > 12 { float_arg(cf, 12)? } else { 1.0 };
            let all = add_zombies_in_outfit(
                &mut Cx { s, t },
                at,
                total,
                outfit.as_deref(),
                female_chance,
                health,
            )?;
            ret(cf, Object::Userdata(Rc::new(ArrayListObject(all.into()))))
        },
        // GameServer.PlayWorldSound: only a server plays it
        "playServerSound" => |_, _, _, n| want_args(n, false, 2).map(|()| 0),
        "sendAddItemsToContainer" => |_, _, _, n| want_args(n, false, 2).map(|()| 0),
        "emulateAnimEvent" => |_, _, _, n| want_args(n, false, 4).map(|()| 0),
        _ => return None,
    })
}
