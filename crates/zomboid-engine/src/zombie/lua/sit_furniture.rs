//! zombie.ai.states.PlayerSitOnFurnitureState and the walk to the seat (PathFindBehavior2.pathToSitOnFurniture). The body
//! plays the clips (player_controller); the furniture, its seat and the state's tests of it are here.
use std::rc::Rc;

use super::exposed_doors::{map_object, on};
use super::exposed_doors::{path_owner, request, BehaviorResult, WorldRequest};
use super::exposed_methods::{npe, ret, ret_bool, want_args};
use super::exposed_player::{player_receiver, IsoPlayerObject};
use super::exposer::{Fail, Imp, JavaEnum, JavaStatics};
use super::seats;
use super::timed_action::variable;
use super::world_object::sprite_grid_objects;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::exercise::Seat;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::{line_clear, GetSquare, TestResults};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::pathfind::line_clear_collide_main::can_stand_at_old;

type Js = Rc<JavaStatics>;
type Held = Rc<dyn Userdata>;

const DIRECTIONS: [&str; 4] = ["N", "S", "W", "E"];
const SIDES: [&str; 3] = ["Front", "Left", "Right"];

/// The pieces of furniture of `furniture`'s sprite grid, itself last (getSpriteGridObjectsExcludingSelf, then `add`)
fn grid(s: &Js, furniture: &Held, any: bool) -> Result<Vec<Held>, Fail> {
    let me = map_object(furniture)?;
    let mut all = Vec::new();
    if any {
        for (at, i) in sprite_grid_objects(s, me)? {
            if (at, i) == (me.at, me.index.get()) {
                continue;
            }
            if let Object::Userdata(o) = super::exposed_doors::object_at(s, at, Some(i))? {
                all.push(o);
            }
        }
    }
    all.push(furniture.clone());
    Ok(all)
}

/// PathFindBehavior2.pathToSitOnFurnitureNoSpriteGrid
fn places(s: &Js, furniture: &Held, to: &mut Vec<[f32; 3]>) -> Result<(), Fail> {
    let o = map_object(furniture)?;
    let (qx, qy, qz) = o.at;
    let (sx, sy) = (qx as f32, qy as f32);
    let inside = |x: f32, y: f32| x >= sx && x < sx + 1.0 && y >= sy && y < sy + 1.0;
    for (d, direction) in DIRECTIONS.into_iter().enumerate() {
        for (i, side) in SIDES.into_iter().enumerate() {
            let Some([ox, oy, z]) = seats::adjacent_position(s, o, direction, side)? else {
                continue;
            };
            let (mut x, mut y) = (ox, oy);
            let good = on(s, o, |_, _, g, t| {
                let q = g.get_grid_square(qx, qy, qz);
                let solid = q.is_some_and(|q| q.has(F::solid) || q.has(F::solidtrans));
                // the target square of the line: the place's own, or the furniture's
                let mut line = None;
                if solid && inside(ox, oy) {
                    match (d, i) {
                        (0, 0) | (2, 2) | (3, 1) => y = sy - 0.3,
                        (0, 1) | (1, 2) | (2, 0) => x = sx - 0.3,
                        (0, 2) | (1, 1) | (3, 0) => x = sx + 1.0 + 0.3,
                        _ => y = sy + 1.0 + 0.3,
                    }
                    line = Some((ox.floor() as i32, oy.floor() as i32, z.floor() as i32));
                } else if !inside(ox, oy) {
                    line = Some((qx, qy, qz));
                }
                if let Some((x1, y1, z1)) = line {
                    let (x0, y0) = (x.floor() as i32, y.floor() as i32);
                    let z0 = z.floor() as i32;
                    let seen = line_clear(
                        &t.sprites, &t.alias, g, x0, y0, z0, x1, y1, z1, false, 10000, false,
                    );
                    if matches!(
                        seen,
                        TestResults::Blocked
                            | TestResults::ClearThroughClosedDoor
                            | TestResults::ClearThroughWindow
                    ) {
                        return Ok(false);
                    }
                }
                Ok(solid || can_stand_at_old(g, &t.alias, x, y, z.floor(), 17).unwrap_or(false))
            })?;
            if good {
                to.push([x, y, z]);
            }
        }
    }
    Ok(())
}

/// PathFindBehavior2.fixSitOnFurniturePath: the furniture whose seat is nearest to where the walk ended. shortcut: the
/// path's extra last node, the way into a solid piece of furniture, is left out; the state puts the body there.
fn reached(s: &Js, p: &IsoPlayerObject, goal: &Held, any: bool) -> Result<Held, Fail> {
    let (x, y) = {
        let m = &p.player.borrow().character.moving;
        (m.x, m.y)
    };
    let (mut best, mut closest) = (f32::MAX, goal.clone());
    for object in grid(s, goal, any)? {
        for direction in DIRECTIONS {
            for side in SIDES {
                if let Some([ax, ay, _]) =
                    seats::adjacent_position(s, map_object(&object)?, direction, side)?
                {
                    let (dx, dy) = (ax - x, ay - y);
                    let d = dx * dx + dy * dy;
                    if d < best {
                        best = d;
                        closest = object.clone();
                    }
                }
            }
        }
    }
    Ok(if best > 1.0 { goal.clone() } else { closest })
}

pub(super) fn path_method(name: &str) -> Option<Imp> {
    Some(match name {
        "pathToSitOnFurniture" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let p = path_owner(cf)?;
            let Object::Userdata(furniture) = cf.get(1) else {
                return Err(npe());
            };
            let any = super::exposed_methods::bool_arg(cf, 2)?;
            let mut to = Vec::new();
            for o in grid(s, &furniture, any)? {
                places(s, &o, &mut to)?;
            }
            let w = &p.walk;
            w.number.set(w.number.get().wrapping_add(1));
            p.actions.sit_goal.replace(Some((furniture, any)));
            if let Some(first) = to.first() {
                w.result.set(BehaviorResult::Working);
                w.target_z.set(first[2]);
                let number = w.number.get();
                let walk = WorldRequest::WalkToPoint {
                    number,
                    to,
                    direct: false,
                };
                request(s, walk);
            } else {
                w.result.set(BehaviorResult::Failed);
            }
            Ok(0)
        },
        "getGoalSitOnFurnitureObject" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let p = path_owner(cf)?;
            let goal = p.actions.sit_goal.borrow().clone();
            let v = match goal {
                Some((goal, any)) => Object::Userdata(reached(s, &p, &goal, any)?),
                None => Object::Nil,
            };
            ret(cf, v)
        },
        _ => return None,
    })
}

fn side(p: &IsoPlayerObject) -> String {
    let v = variable(p, "SitOnFurnitureDirection", |v| v.get_value_string());
    v.flatten().unwrap_or_default()
}

fn direction(s: &Js) -> D {
    let v = s.state.player_extra.sit_direction.borrow();
    match &*v {
        Some(Object::Userdata(u)) => u
            .as_any()
            .downcast_ref::<JavaEnum>()
            .map_or(D::S, |e| D::from_index(e.ordinal)),
        _ => D::S,
    }
}

/// What PlayerSitOnFurnitureState.enter, PlayerGetUpState and the drawing need of the furniture; None without any
pub(super) fn seat(s: &Js, p: &IsoPlayerObject) -> Result<Option<Seat>, Fail> {
    let object = p.actions.sit_object.borrow().clone();
    let Some(object) = object else {
        return Ok(None);
    };
    let o = map_object(&object)?;
    let (direction, side) = (direction(s), side(p));
    let name = direction.name();
    let at = seats::adjacent_position(s, o, name, &side)?;
    let material = o.property(s, "SeatMaterial")?;
    Ok(Some(Seat {
        square: o.at,
        at: at.map(|v| [v[0], v[1]]),
        direction,
        height: seats::translation(s, o, name)?[2] / 2.44949,
        material: material.unwrap_or_else(|| "Fabric".into()),
    }))
}

fn sat_chair(s: &Js, p: &IsoPlayerObject) {
    if let Some(o) = p.actions.sit_object.borrow().as_ref() {
        s.state.sat_chairs.set(o, false);
    }
}

/// PlayerSitOnFurnitureState.execute: the furniture is gone. And the end of PlayerGetUpState.exit or abortSitting, once the
/// body left the seat. NOT PORTED: another player on the furniture (there is one player).
pub(super) fn update(s: &Js, t: &mut KahluaThread, p: &Rc<IsoPlayerObject>) -> Result<(), Fail> {
    let was = p.actions.sitting.replace(is_sitting(p));
    let now = p.actions.sitting.get();
    if was && !now {
        sat_chair(s, p);
        p.actions.sit_object.replace(None);
        s.state.player_extra.sit_direction.replace(None);
    }
    if now && p.root_state.borrow().eq_ignore_ascii_case("sitonfurniture") {
        let object = p.actions.sit_object.borrow().clone();
        let there =
            object.is_some_and(|o| map_object(&o).is_ok_and(|o| o.loose.object.borrow().is_none()));
        if !there {
            super::timed_action::stop_all_actions(t, p)?;
            for name in ["forceGetUp", "pressedRunButton", "getUpQuick"] {
                p.actions.set_bool(name, true);
            }
        }
    }
    Ok(())
}

pub(super) fn is_sitting(p: &IsoPlayerObject) -> bool {
    p.actions.is_true("sittingonfurniture")
}

pub(super) fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // the body answers the event a frame or two later; until then it counts as seated, as it already is in the
        // original when the action's first update asks
        "isSittingOnFurniture" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let asked = p.actions.sit_asked.get();
            p.actions.sit_asked.set(asked.saturating_sub(1));
            ret_bool(cf, asked > 0 || is_sitting(&p))
        },
        "getSitOnFurnitureObject" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player_receiver(cf)?.actions.sit_object.borrow().clone();
            ret(cf, v.map_or(Object::Nil, Object::Userdata))
        },
        "setSitOnFurnitureObject" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = match cf.get(1) {
                Object::Userdata(u) => {
                    map_object(&u)?;
                    Some(u)
                }
                _ => None,
            };
            player_receiver(cf)?.actions.sit_object.replace(v);
            Ok(0)
        },
        // IsoGameCharacter.isSitOnFurnitureObject: it, or another piece of its sprite grid
        "isSitOnFurnitureObject" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let mine = player_receiver(cf)?.actions.sit_object.borrow().clone();
            let (Some(mine), Object::Userdata(other)) = (mine, cf.get(1)) else {
                return ret_bool(cf, false);
            };
            let o = map_object(&other)?;
            let all = sprite_grid_objects(s, map_object(&mine)?)?;
            ret_bool(cf, all.contains(&(o.at, o.index.get())))
        },
        _ => return None,
    })
}
