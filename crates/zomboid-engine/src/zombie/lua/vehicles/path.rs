//! zombie.pathfind.PathFindBehavior2 towards a vehicle: pathToVehicleSeat, pathToVehicleArea, pathToVehicleAdjacent.
//! As for the other walks, the world scene walks the player over its own path.
use std::rc::Rc;

use super::exposed::vehicle_arg;
use super::vehicle::VehicleObject;
use super::Cx;
use crate::org::joml::vector3f::Vector3f;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::lua::exposed_doors::{path_owner, request, BehaviorResult, WorldRequest};
use crate::zombie::lua::exposed_methods::{int_arg, npe, string_arg_nn, want_args};
use crate::zombie::lua::exposed_player::IsoPlayerObject;
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::scripting::objects::vehicle_script::Position;

/// setData of the only or the first of `to`, and the walk. `direct`: straight, nothing is asked of the way.
fn walk(cx: &Cx, chr: &IsoPlayerObject, to: Vec<[f32; 3]>, direct: bool) {
    let w = &chr.walk;
    w.number.set(w.number.get().wrapping_add(1));
    let Some(first) = to.first() else {
        w.result.set(BehaviorResult::Failed);
        return;
    };
    w.target_z.set(first[2]);
    w.result.set(BehaviorResult::Working);
    let number = w.number.get();
    request(cx.s, WorldRequest::WalkToPoint { number, to, direct });
}

/// `chr.getFinder().progress = failed`, the character's own place as the goal
fn fail(cx: &Cx, chr: &IsoPlayerObject) {
    let w = &chr.walk;
    w.number.set(w.number.get().wrapping_add(1));
    w.target_z.set(xyz(chr)[2]);
    w.result.set(BehaviorResult::Failed);
    request(cx.s, WorldRequest::Walk(w.number.get(), None));
}

fn xyz(chr: &IsoPlayerObject) -> [f32; 3] {
    let p = chr.player.borrow();
    let m = &p.character.moving;
    [m.x, m.y, m.z]
}

/// The place of a passenger position: that of its area where it has one
fn area_of(cx: &Cx, v: &VehicleObject, posn: &Position) -> Result<Option<Vector2>, Fail> {
    let Some(id) = posn.area.as_deref() else {
        return Ok(None);
    };
    let area = v.get_area(id).ok_or_else(npe)?;
    v.area_position_world_4_player_interact(cx, &area).map(Some)
}

/// zombie.pathfind.PathFindBehavior2.pathToVehicleArea
fn to_area(cx: &Cx, chr: &IsoPlayerObject, v: &VehicleObject, id: Option<&str>) {
    match id.and_then(|id| v.get_area_center(cx, id)) {
        None => fail(cx, chr),
        Some(c) => {
            let z = fastfloor(v.xyz().2) as f32;
            walk(cx, chr, vec![[c.x, c.y, z]], false);
        }
    }
}

/// zombie.pathfind.PathFindBehavior2.pathToVehicleSeat
fn to_seat(cx: &Cx, chr: &IsoPlayerObject, v: &VehicleObject, seat: i32) -> Result<(), Fail> {
    if let Some(posn) = v.get_passenger_position(seat, "outside2") {
        let at = match area_of(cx, v, &posn)? {
            None => v.get_passenger_position_world_pos(cx, posn.offset)?,
            Some(p) => Vector3f::new(p.x, p.y, 0.0),
        };
        let [x, y, z] = xyz(chr);
        let (dx, dy, dz) = (at.x - x, at.y - y, at.z - z);
        if ((dx * dx + dy * dy + dz * dz) as f64).sqrt() < 2.0 {
            let p = v.get_passenger_position_world_pos(cx, posn.offset)?;
            let to = [p.x, p.y, fastfloor(p.z) as f32];
            if fastfloor(z) == fastfloor(to[2]) {
                walk(cx, chr, vec![to], true);
                return Ok(());
            }
        }
    }
    let Some(posn) = v.get_passenger_position(seat, "outside") else {
        match v.get_passenger_door(seat) {
            None => fail(cx, chr),
            Some(door) => to_area(cx, chr, v, door.get_area().as_deref()),
        }
        return Ok(());
    };
    let at = match area_of(cx, v, &posn)? {
        None => v.get_passenger_position_world_pos(cx, posn.offset)?,
        Some(p) => {
            let level = fastfloor(v.jni_transform.get().origin.y / 2.44949);
            Vector3f::new(p.x, p.y, level as f32)
        }
    };
    walk(cx, chr, vec![[at.x, at.y, fastfloor(at.z) as f32]], false);
    Ok(())
}

/// zombie.pathfind.PathFindBehavior2.pathToVehicleAdjacent. Not filtered by canStandAt here: the scene, which has the
/// squares, does. Without any place left the original throws; here the walk fails.
fn to_adjacent(cx: &Cx, chr: &IsoPlayerObject, v: &VehicleObject) -> Result<(), Fail> {
    let script = v.need_script()?;
    let (ext, com) = (&script.extents, &script.center_of_mass_offset);
    let (width, length) = (ext.x, ext.z);
    let min_x = com.x - width / 2.0 - 0.3;
    let min_y = com.z - length / 2.0 - 0.3;
    let max_x = com.x + width / 2.0 + 0.3;
    let max_y = com.z + length / 2.0 + 0.3;
    // the height of the walk before this one, as the original has it
    let z = chr.walk.target_z.get();
    let places = [
        Vector3f::new(min_x, com.y, com.z),
        Vector3f::new(max_x, com.y, com.z),
        Vector3f::new(com.x, com.y, min_y),
        Vector3f::new(com.x, com.y, max_y),
    ];
    let to = places.map(|p| {
        let p = v.get_world_pos(cx, p);
        [p.x, p.y, z]
    });
    walk(cx, chr, to.to_vec(), false);
    Ok(())
}

/// The methods of PathFindBehavior2 that take a vehicle.
pub fn path_method(name: &str) -> Option<Imp> {
    Some(match name {
        "pathToVehicleSeat" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let chr: Rc<IsoPlayerObject> = path_owner(cf)?;
            let v = vehicle_arg(cf, 1)?.ok_or_else(npe)?;
            let seat = int_arg(cf, 2)?;
            to_seat(&Cx { s, t }, &chr, &v, seat)?;
            Ok(0)
        },
        "pathToVehicleArea" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let chr = path_owner(cf)?;
            let v = vehicle_arg(cf, 1)?.ok_or_else(npe)?;
            let id = string_arg_nn(cf, 2)?;
            to_area(&Cx { s, t }, &chr, &v, Some(&id));
            Ok(0)
        },
        "pathToVehicleAdjacent" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let chr = path_owner(cf)?;
            let v = vehicle_arg(cf, 1)?.ok_or_else(npe)?;
            to_adjacent(&Cx { s, t }, &chr, &v)?;
            Ok(0)
        },
        _ => return None,
    })
}
