//! What the click on a door, a window, a curtain, a light switch or a container asks of the world
//! (media/lua/server/ISObjectClickHandler.lua): zombie.iso.objects.IsoDoor/IsoThumpable/IsoWindow/IsoCurtain/
//! IsoLightSwitch, zombie.iso.IsoObject and zombie.iso.IsoGridSquare.
use std::rc::Rc;

use super::exposed_doors::{
    as_player, beyond, map_object, north_of, object_at, on, player_arg, receiver, request,
    room_index, sprite_edge, toggle_curtain_silent, At, WorldRequest,
};
use super::exposed_methods::{int_arg, npe, ret, ret_bool, ret_float, want_args};
use super::exposed_player::{
    square_arg, square_object, square_xyz, with_tables, xyz, CellSquares, IsoPlayerObject,
    MapObjectObject,
};
use super::exposed_sprites::{sprite_object, PROPERTIES};
use super::exposer::{Fail, Imp, JavaStatics};
use super::world_init_host::ChunkTables;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;

/// getSpriteEdge(ignore_open) of a door, or of an IsoThumpable that is a door or a window, and IsOpen.
/// zombie.iso.objects.IsoThumpable.getSpriteEdge knows no garage door.
pub(super) fn edge_of(o: &IsoObject, t: &ChunkTables, ignore_open: bool) -> Option<(D, bool)> {
    match &o.kind {
        ObjectKind::IsoDoor(d) => Some((sprite_edge(o, d, t, ignore_open), d.open)),
        ObjectKind::IsoThumpable(h) if h.is_door || is_window(o, t) => {
            let edge = if !h.open || ignore_open {
                if h.north {
                    D::N
                } else {
                    D::W
                }
            } else if o.has_property(&t.sprites, F::attachedE) {
                D::E
            } else if o.has_property(&t.sprites, F::attachedS) {
                D::S
            } else if h.north {
                D::W
            } else {
                D::N
            };
            Some((edge, h.open))
        }
        _ => None,
    }
}

/// zombie.iso.objects.IsoThumpable.isWindow: `sprite != null && (WindowN || WindowW)`
pub(super) fn is_window(o: &IsoObject, t: &ChunkTables) -> bool {
    o.has_property(&t.sprites, F::WindowN) || o.has_property(&t.sprites, F::WindowW)
}

/// zombie.iso.IsoGridSquare.hasDoorOnEdge(edge, false); with `open`, hasOpenDoorOnEdge and hasClosedDoorOnEdge.
fn has_door_on_edge(q: &IsoGridSquare, t: &ChunkTables, edge: D, open: Option<bool>) -> bool {
    q.objects.iter().filter(|o| o.special).any(|o| {
        edge_of(o, t, false)
            .is_some_and(|(e, is_open)| e == edge && open.is_none_or(|v| v == is_open))
    })
}

/// zombie.iso.objects.IsoDoor.isAdjacentToSquare and IsoThumpable's, the same text: whether a character on `square2`
/// can work the door of `square1`.
pub(super) fn is_adjacent_to_square(
    square1: &IsoGridSquare,
    o: &IsoObject,
    square2: &IsoGridSquare,
    g: &CellSquares,
    t: &ChunkTables,
) -> Result<bool, Fail> {
    let (edge, is_open) = edge_of(o, t, false).ok_or_else(npe)?;
    let closed = !is_open;
    let near = |dx: i32, dy: i32| g.get_grid_square(square1.x + dx, square1.y + dy, square1.z);
    let sq = |s: Option<&'_ IsoGridSquare>| s.map(|s| (s.x, s.y, s.z));
    let at = (square2.x, square2.y, square2.z);
    let is = |dx: i32, dy: i32| sq(near(dx, dy)) == Some(at);
    let door = |q: &IsoGridSquare, e: D| has_door_on_edge(q, t, e, None);
    // `!a.isWallTo(b) && !a.isWindowTo(b) && !a.hasDoorOnEdge(ea, false) && !b.hasDoorOnEdge(eb, false)`
    let clear = |a: &IsoGridSquare, b: &IsoGridSquare, ea: D, c: &IsoGridSquare, eb: D| {
        !a.is_wall_to(b, g) && !a.is_window_to(b, g) && !door(a, ea) && !door(c, eb)
    };
    let own_open = |e: D| closed && has_door_on_edge(square1, t, e, Some(true));
    let own_closed = |e: D| is_open && has_door_on_edge(square1, t, e, Some(false));
    let (n, w, e, s) = (near(0, -1), near(-1, 0), near(1, 0), near(0, 1));
    let same = at == (square1.x, square1.y, square1.z);
    Ok(match edge {
        D::N => {
            let beyond = |n: &IsoGridSquare| !door(n, D::S) && !own_closed(D::N);
            if is(-1, -1) {
                let n = n.ok_or_else(npe)?;
                clear(square2, n, D::E, n, D::W) && beyond(n)
            } else if is(0, -1) {
                beyond(square2)
            } else if is(1, -1) {
                let n = n.ok_or_else(npe)?;
                clear(square2, n, D::W, n, D::E) && beyond(n)
            } else if is(-1, 0) {
                clear(square2, square1, D::E, square1, D::W) && !own_open(D::N)
            } else if same {
                !own_open(D::N)
            } else if is(1, 0) {
                clear(square2, square1, D::W, square1, D::E) && !own_open(D::N)
            } else {
                false
            }
        }
        D::S => {
            if is(-1, 0) {
                clear(square2, square1, D::E, square1, D::W) && !own_open(D::S)
            } else if same {
                !own_open(D::S)
            } else if is(1, 0) {
                clear(square2, square1, D::W, square1, D::E) && !own_open(D::S)
            } else if is(-1, 1) {
                let s = s.ok_or_else(npe)?;
                clear(square2, s, D::E, s, D::W) && !door(s, D::N)
            } else if is(0, 1) {
                !door(square2, D::N)
            } else if is(1, 1) {
                let s = s.ok_or_else(npe)?;
                clear(square2, s, D::W, s, D::E) && !door(s, D::N)
            } else {
                false
            }
        }
        D::W => {
            let beyond = |w: &IsoGridSquare| !(closed && door(w, D::E)) && !own_closed(D::W);
            if is(-1, -1) {
                let w = w.ok_or_else(npe)?;
                clear(square2, w, D::S, w, D::N) && beyond(w)
            } else if is(-1, 0) {
                beyond(square2)
            } else if is(-1, 1) {
                let w = w.ok_or_else(npe)?;
                clear(square2, w, D::N, w, D::S) && beyond(w)
            } else if is(0, -1) {
                clear(square2, square1, D::S, square1, D::N) && !own_open(D::W)
            } else if same {
                !own_open(D::W)
            } else if is(0, 1) {
                clear(square2, square1, D::N, square1, D::S) && !own_open(D::W)
            } else {
                false
            }
        }
        D::E => {
            if is(0, -1) {
                clear(square2, square1, D::S, square1, D::N) && !own_open(D::E)
            } else if same {
                !own_open(D::E)
            } else if is(0, 1) {
                clear(square2, square1, D::N, square1, D::S) && !own_open(D::E)
            } else if is(1, -1) {
                // the original asks the west square here, not the east one
                let e = e.ok_or_else(npe)?;
                clear(square2, e, D::S, w.ok_or_else(npe)?, D::N) && !door(e, D::W)
            } else if is(1, 0) {
                !door(square2, D::W)
            } else if is(1, 1) {
                // and here the east square's east edge
                let e = e.ok_or_else(npe)?;
                clear(square2, e, D::N, e, D::S) && !door(e, D::E)
            } else {
                false
            }
        }
        _ => false,
    })
}

/// IsoGameCharacter.getCurrentSquare
pub(super) fn current(p: &IsoPlayerObject) -> Option<At> {
    p.current.borrow().as_ref().map(|q| (q.x, q.y, q.z))
}

/// zombie.iso.objects.IsoWindow.isInvincible
pub(super) fn is_invincible(
    q: &IsoGridSquare,
    o: &IsoObject,
    index: usize,
    t: &ChunkTables,
) -> bool {
    if !q.has(F::makeWindowInvincible) {
        return false;
    }
    let cut = if north_of(o) == Some(true) {
        F::cutN
    } else {
        F::cutW
    };
    q.objects.iter().enumerate().any(|(i, o)| {
        i != index
            && o.has_property(&t.sprites, cut)
            && o.has_property(&t.sprites, F::makeWindowInvincible)
    }) || o.has_property(&t.sprites, F::makeWindowInvincible)
}

/// zombie.iso.objects.IsoLightSwitch.toggle: setActive(!activated)
fn toggle_light(s: &JavaStatics, o: &MapObjectObject) -> Result<bool, Fail> {
    let on = on(s, o, |_, o, _, _| match o.save.as_ref().map(|v| &v.class) {
        Some(ClassSave::LightSwitch(l)) => Ok(l.activated),
        // refused in `set_active`
        _ => Ok(false),
    })?;
    set_active(s, o, !on, false, false)
}

/// zombie.iso.objects.IsoLightSwitch.setActive(active, setActiveBoolOnly, ignoreSwitchCheck), with canSwitchLight and
/// switchLight (the room's other switches follow). NOT PORTED: the objects of the same sprite grid.
pub(super) fn set_active(
    s: &JavaStatics,
    o: &MapObjectObject,
    active: bool,
    only: bool,
    ignore: bool,
) -> Result<bool, Fail> {
    let (l, room) = on(s, o, |q, o, _, _| match o.save.as_ref().map(|v| &v.class) {
        Some(ClassSave::LightSwitch(l)) => Ok((l.clone(), room_index(q))),
        _ => Err(super::item_place::not_ported(
            "IsoLightSwitch.toggle of a switch that was never saved",
        )),
    })?;
    let active = active && l.bulb_item.is_some();
    if active == l.activated
        || (room.is_none() && !l.can_be_modified)
        || !(ignore || super::exposed_doors::can_switch_light(s, o)?)
    {
        return Ok(l.activated);
    }
    if only {
        super::building::change(s, o, |o| {
            if let Some(ClassSave::LightSwitch(l)) = o.save.as_mut().map(|v| &mut v.class) {
                l.activated = active;
            }
            Ok(())
        })?;
        return Ok(active);
    }
    let mut same = vec![(o.at, o.index.get())];
    if let Some(room) = room.filter(|_| l.light_room) {
        same = with_tables(s, |g, _| {
            // the room's loaded squares: the session holds the chunks around the player
            let (x, y, z) = o.at;
            Ok((-24..=24)
                .flat_map(|dy| (-24..=24).map(move |dx| (x + dx, y + dy)))
                .filter_map(|(x, y)| g.get_grid_square(x, y, z))
                .filter(|q| room_index(q) == Some(room))
                .flat_map(|q| {
                    let is = |o: &IsoObject| matches!(o.kind, ObjectKind::IsoLightSwitch);
                    let found = q.objects.iter().enumerate().filter(move |(_, o)| is(o));
                    found.map(|(i, _)| ((q.x, q.y, q.z), i))
                })
                .collect())
        })?;
    }
    for (at, index) in same {
        super::exposed_doors::change_at(s, at, index, |o| {
            if let Some(ClassSave::LightSwitch(l)) = o.save.as_mut().map(|v| &mut v.class) {
                l.activated = active;
            }
        })?;
    }
    super::generator::update_generator(s, o.at)?;
    request(
        s,
        WorldRequest::Light {
            at: o.at,
            index: o.index.get(),
            active,
        },
    );
    Ok(active)
}

/// The methods of the map's objects.
pub(super) fn object_method(class: &str, name: &str) -> Option<Imp> {
    let class = class.strip_prefix("zombie.iso.objects.").unwrap_or("");
    Some(match (class, name) {
        // IsoObject.getX, getY, getZ: the square's
        (_, "getX") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = map_object(&receiver(cf)?)?.at.0;
            ret_float(cf, v as f32)
        },
        (_, "getY") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = map_object(&receiver(cf)?)?.at.1;
            ret_float(cf, v as f32)
        },
        (_, "getZ") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = map_object(&receiver(cf)?)?.at.2;
            ret_float(cf, v as f32)
        },
        // IsoObject.getProperties: the sprite's
        (_, "getProperties") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let r = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| Ok(o.sprite))?;
            ret(
                cf,
                r.map_or(Object::Nil, |r| sprite_object(s, r, PROPERTIES)),
            )
        },
        // IsoObject.getContainerClickedOn: the lower or the upper container of two by where the texture was hit
        (_, "getContainerClickedOn") => |s, _, cf, n| {
            want_args(n, true, 2)?;
            int_arg(cf, 1)?;
            int_arg(cf, 2)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let all = o.containers(s)?;
            let upper = all.len() >= 2 && super::object_picker::upper_half(s, o);
            let c = all.get(usize::from(upper)).cloned();
            ret(cf, c.map_or(Object::Nil, |c| Object::Userdata(c)))
        },
        ("IsoDoor" | "IsoThumpable", "isAdjacentToSquare") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            if cf.get(1).is_nil() {
                return ret_bool(cf, false);
            }
            let to = xyz(&square_arg(cf, 1)?)?;
            let b = on(s, map_object(&u)?, |q, o, g, t| {
                let to = g.get_grid_square(to.0, to.1, to.2).ok_or_else(npe)?;
                is_adjacent_to_square(q, o, to, g, t)
            })?;
            ret_bool(cf, b)
        },
        ("IsoThumpable", "isDoor") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| {
                Ok(matches!(&o.kind, ObjectKind::IsoThumpable(t) if t.is_door))
            })?;
            ret_bool(cf, b)
        },
        // IsoDoor.getSheetSquare: the side the sheet hangs on
        ("IsoDoor", "getSheetSquare") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let found = on(s, map_object(&receiver(cf)?)?, |q, o, g, t| {
                let ObjectKind::IsoDoor(d) = &o.kind else {
                    return Err(npe());
                };
                let Some(ClassSave::Door {
                    has_curtain: true,
                    curtain_inside,
                    ..
                }) = o.save.as_ref().map(|v| &v.class)
                else {
                    return Ok(None);
                };
                let own = (q.x, q.y, q.z);
                let (other, own_inside) = match sprite_edge(o, d, t, false) {
                    D::N => (beyond(own, true), !d.open),
                    D::W => (beyond(own, false), !d.open),
                    D::S => ((q.x, q.y + 1, q.z), false),
                    _ => ((q.x + 1, q.y, q.z), false),
                };
                let at = if *curtain_inside == own_inside {
                    own
                } else {
                    other
                };
                Ok(g.get_grid_square(at.0, at.1, at.2).map(|_| at))
            })?;
            let v = found.map_or(Object::Nil, |(x, y, z)| {
                Object::Userdata(square_object(&s.state, x, y, z))
            });
            ret(cf, v)
        },
        // IsoCurtain.canInteractWith: next to it along the wall or behind it, with nothing between
        ("IsoCurtain", "canInteractWith") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let Some(p) = player_arg(cf, 1)? else {
                return ret_bool(cf, false);
            };
            let Some(c) = current(as_player(&p)?) else {
                return ret_bool(cf, false);
            };
            let b = on(s, map_object(&u)?, |q, o, g, t| {
                let c = g.get_grid_square(c.0, c.1, c.2).ok_or_else(npe)?;
                let kind = o.get_type(&t.sprites);
                // isAdjacentToSquare: the original compares no level
                let near = if matches!(kind, T::curtainN | T::curtainS) {
                    q.y == c.y && (q.x - c.x).abs() <= 1
                } else {
                    q.x == c.x && (q.y - c.y).abs() <= 1
                };
                let opposite = match kind {
                    T::curtainN => Some((q.x, q.y - 1, q.z)),
                    T::curtainS => Some((q.x, q.y + 1, q.z)),
                    T::curtainW => Some((q.x - 1, q.y, q.z)),
                    T::curtainE => Some((q.x + 1, q.y, q.z)),
                    _ => None,
                };
                Ok((near || opposite == Some((c.x, c.y, c.z))) && !q.is_blocked_to(c, g))
            })?;
            ret_bool(cf, b)
        },
        ("IsoWindow", "isInvincible") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let m = map_object(&u)?;
            let b = on(s, m, |q, o, _, t| Ok(is_invincible(q, o, m.index.get(), t)))?;
            ret_bool(cf, b)
        },
        // IsoBarricade.GetBarricadeForCharacter: the one on the character's side
        (
            "IsoDoor" | "IsoWindow" | "IsoThumpable" | "IsoWindowFrame",
            "getBarricadeForCharacter",
        ) => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let p = player_arg(cf, 1)?;
            let pos = p
                .as_ref()
                .map(|p| {
                    let p = as_player(p)?.player.borrow();
                    Ok::<_, Fail>((p.character.moving.x, p.character.moving.y))
                })
                .transpose()?;
            let found = on(s, map_object(&u)?, |q, o, g, _| {
                let north = north_of(o).ok_or_else(npe)?;
                let across = pos.is_some_and(|(x, y)| {
                    if north {
                        y < q.y as f32
                    } else {
                        x < q.x as f32
                    }
                });
                let own = (q.x, q.y, q.z);
                let (at, dir) = match (across, north) {
                    (true, true) => (beyond(own, true), D::S),
                    (true, false) => (beyond(own, false), D::E),
                    (false, true) => (own, D::N),
                    (false, false) => (own, D::W),
                };
                Ok(g.get_grid_square(at.0, at.1, at.2).and_then(|q| {
                    let i = q.objects.iter().position(|o| {
                        o.special
                            && matches!(&o.kind, ObjectKind::IsoBarricade(b) if b.direction == dir)
                    })?;
                    Some((at, i))
                }))
            })?;
            let v = match found {
                Some((at, i)) => object_at(s, at, Some(i))?,
                None => Object::Nil,
            };
            ret(cf, v)
        },
        // IsoWindow.openCloseCurtain: the first curtain of the indoor side
        ("IsoWindow", "openCloseCurtain") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            if player_arg(cf, 1)?.is_none() {
                return Ok(0);
            }
            let found = on(s, map_object(&u)?, |q, o, g, _| {
                let own = (q.x, q.y, q.z);
                let at = if room_index(q).is_none() {
                    beyond(own, north_of(o).ok_or_else(npe)?)
                } else {
                    own
                };
                Ok(g.get_grid_square(at.0, at.1, at.2).and_then(|q| {
                    let is =
                        |o: &IsoObject| o.special && matches!(o.kind, ObjectKind::IsoCurtain(_));
                    q.objects.iter().position(is).map(|i| (at, i))
                }))
            })?;
            if let Some((at, i)) = found {
                if let Object::Userdata(c) = object_at(s, at, Some(i))? {
                    toggle_curtain_silent(s, map_object(&c)?)?;
                }
            }
            Ok(0)
        },
        ("IsoLightSwitch", "toggle") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = toggle_light(s, map_object(&receiver(cf)?)?)?;
            ret_bool(cf, b)
        },
        _ => return None,
    })
}

pub(super) fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isWallTo" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let b = super::exposed_doors::between(s, cf, |a, b, g| a.is_wall_to(b, g))?;
            ret_bool(cf, b)
        },
        "isSomethingTo" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let b = super::exposed_doors::between(s, cf, |a, b, g| a.is_something_to(b, g))?;
            ret_bool(cf, b)
        },
        // IsoGridSquare.isSeen and getSeen(playerIndex): what the world scene's lighting has marked seen
        "isSeen" | "getSeen" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            int_arg(cf, 1)?;
            let at = square_xyz(cf)?;
            let b = s.state.pick.borrow().seen.contains(&at);
            ret_bool(cf, b)
        },
        _ => return None,
    })
}

/// IsoGameCharacter.openWindow and closeWindow: `reportEvent("EventOpenWindow")`; the scene's player runs the state,
/// which toggles the window.
fn work_window(
    s: &Rc<JavaStatics>,
    cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
    open: bool,
) -> Result<(), Fail> {
    let Object::Userdata(u) = cf.get(1) else {
        return Err(npe());
    };
    let m = map_object(&u)?;
    let invincible = on(s, m, |q, o, _, t| Ok(is_invincible(q, o, m.index.get(), t)))?;
    if !invincible {
        request(
            s,
            WorldRequest::Window {
                at: m.at,
                index: m.index.get(),
                open,
            },
        );
    }
    Ok(())
}

pub(super) fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "openWindow" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            work_window(s, cf, true)?;
            Ok(0)
        },
        "closeWindow" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            work_window(s, cf, false)?;
            Ok(0)
        },
        // IsoPlayer.isClimbingLadder / isClimbingDownLadder: `get(ClimbState.CLIMBING_LADDER) != null`. PLACEHOLDER:
        // false (no ladder is climbed in the port); isIgnoreContextKey: `ignoreContextKey`, which only a vehicle sets
        // IsoGameCharacter.isClimbing: `climbing`, which only the ladder states (ClimbState, ClimbDownState) set
        "isClimbingLadder" | "isClimbingDownLadder" | "isIgnoreContextKey" | "isClimbing" => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                ret_bool(cf, false)
            }
        }
        "isAlive" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = cf.get(0);
            let Object::Userdata(u) = &u else {
                return Err(npe());
            };
            let p = as_player(u)?;
            let dead = p.health.get() <= 0.0
                || p.player.borrow().character.body_damage.overall_body_health <= 0.0;
            ret_bool(cf, !dead)
        },
        // IsoPlayer.isWalking: `isWalking`, moving without running or sprinting
        "isWalking" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = cf.get(0);
            let Object::Userdata(u) = &u else {
                return Err(npe());
            };
            let (moving, running, sprinting) = as_player(u)?.motion.get();
            ret_bool(cf, moving && !running && !sprinting)
        },
        // IsoMovingObject.DistToSquared(float, float). NOT PORTED: (IsoMovingObject)
        "DistToSquared" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let u = cf.get(0);
            let Object::Userdata(u) = &u else {
                return Err(npe());
            };
            let (x, y) = (
                super::exposed_methods::float_arg(cf, 1)?,
                super::exposed_methods::float_arg(cf, 2)?,
            );
            let p = as_player(u)?.player.borrow();
            let m = &p.character.moving;
            let (dx, dy) = (m.x - x, m.y - y);
            ret_float(cf, dx * dx + dy * dy)
        },
        _ => return None,
    })
}

/// System.currentTimeMillis() as getTimestampMs gives it to the scripts
fn now_ms(s: &JavaStatics) -> f64 {
    if s.state.ui_runtime.borrow().viewport.is_some() {
        super::ui_runtime::wall_clock_ms() as f64
    } else {
        s.platform.current_time_millis.get() as f64
    }
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // UIManager.isDoubleClick: at most 5 pixels away each way, within 500 ms
        ("zombie.ui.UIManager", "isDoubleClick") => |s, _, cf, n| {
            want_args(n, false, 5)?;
            let mut v = [0.0_f64; 5];
            for (i, v) in v.iter_mut().enumerate() {
                match cf.get(i as i32) {
                    Object::Number(d) => *v = d,
                    o => return Err(super::exposed_methods::type_error("double", &o)),
                }
            }
            let [x1, y1, x2, y2, clicked] = v;
            let near = (x2 - x1).abs() <= 5.0 && (y2 - y1).abs() <= 5.0;
            ret_bool(cf, near && now_ms(s) - clicked <= 500.0)
        },
        // IsoUtils.DistanceToSquared(x, y, x, y) and (x, y, z, x, y, z)
        ("zombie.iso.IsoUtils", "DistanceToSquared") => |_, _, cf, n| {
            if n != 6 {
                want_args(n, false, 4)?;
            }
            let half = n / 2;
            let mut sum = 0.0;
            for i in 0..half {
                let (from, to) = (
                    super::exposed_methods::float_arg(cf, i)?,
                    super::exposed_methods::float_arg(cf, i + half)?,
                );
                sum += f64::from(to - from).powi(2);
            }
            ret_float(cf, sum as f32)
        },
        _ => return None,
    })
}

pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        "timSort" => super::ui_runtime::services::tim_sort,
        // LuaManager.GlobalObject.getItemDisplayName: the script's, or the type asked for
        "getItemDisplayName" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = super::exposed_methods::string_arg_nn(cf, 0)?;
            let client = s.state.client.borrow().clone();
            let shared = client
                .as_ref()
                .and_then(|c| c.shared.get())
                .ok_or_else(|| super::item_place::not_ported("ScriptManager"))?;
            let full = shared.scripts.find_item(&shared.item_index, &name);
            let v = full
                .and_then(|f| shared.scripts.item(&f))
                .map(super::item_tooltip::script_display_name);
            super::exposed_methods::ret_str(cf, Some(&v.unwrap_or(name)))
        },
        _ => return None,
    })
}
