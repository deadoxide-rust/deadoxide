//! The moves a script asks of zombie.characters.IsoPlayer: over a fence or a wall, up a rope, through a window, a window
//! smashed. The tests are here, on the session's squares; the body's state (`reportEvent`) is the scene's player's.
//! NOT PORTED: ladders (ClimbState with a ladder), `climbDown` (no floor under a rope's top, so nobody stands there to
//! ask it) and BentFences.checkDamageHoppableFence.
use std::rc::Rc;

use super::exposed_doors::{map_object, object_at, request, PlayerMove, WorldRequest};
use super::exposed_methods::{bool_arg, npe, ret_bool, want_args};
use super::exposed_player::{player_receiver, with_tables, IsoPlayerObject};
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::item_place::not_ported;
use super::object_state::method;
use super::player_death::drop_heavy_items;
use super::player_extra::{direction_arg, trigger_contextual};
use super::world_object::{climb_between, climb_rope_up, ladder_near, window_frame_edge};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::iso_zombie_climb::has_non_hoppable_wall;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;

type Js = Rc<JavaStatics>;
type At = (i32, i32, i32);

pub(super) fn current(p: &IsoPlayerObject) -> Option<At> {
    p.current.borrow().as_ref().map(|q| (q.x, q.y, q.z))
}

pub(super) fn next((x, y, z): At, d: D) -> At {
    (x + d.dx(), y + d.dy(), z)
}

pub(super) fn north(d: D) -> bool {
    matches!(d, D::N | D::S)
}

fn ask(s: &JavaStatics, m: PlayerMove) {
    request(s, WorldRequest::Move(m));
}

/// zombie.iso.IsoGridSquare.isPlayerAbleToHopWallTo, to the square next to it on that side
fn able_to_hop(s: &JavaStatics, at: At, d: D) -> Result<bool, Fail> {
    with_tables(s, |g, t| {
        let get = |(x, y, z): At| g.get_grid_square(x, y, z);
        let to = next(at, d);
        let (Some(q), Some(other)) = (get(at), get(to)) else {
            return Ok(false);
        };
        let wall = |a: &IsoGridSquare, b: &IsoGridSquare| match d {
            D::N => has_non_hoppable_wall(&t.sprites, a, true),
            D::S => has_non_hoppable_wall(&t.sprites, b, true),
            D::W => has_non_hoppable_wall(&t.sprites, a, false),
            D::E => has_non_hoppable_wall(&t.sprites, b, false),
            _ => false,
        };
        if (!q.has_stairs() || !q.has_type(T::stairsTN)) && !q.has_type(T::stairsTW) {
            return Ok(!wall(q, other));
        }
        let above = |(x, y, z): At| get((x, y, z + 1));
        Ok(match (above(at), above(to)) {
            (Some(a), Some(b)) => !wall(a, b),
            _ => true,
        })
    })
}

/// zombie.characters.IsoPlayer.isSafeToClimbOver
fn safe_to_climb_over(s: &JavaStatics, p: &IsoPlayerObject, d: D) -> Result<bool, Fail> {
    if !d.is_cardinal() {
        return Ok(false);
    }
    let at = {
        let m = &p.player.borrow().character.moving;
        (m.x.floor() as i32, m.y.floor() as i32, m.z.floor() as i32)
    };
    let (x, y, z) = next(at, d);
    with_tables(s, |g, t| {
        let Some(q) = g.get_grid_square(x, y, z).filter(|q| !q.has(F::water)) else {
            return Ok(false);
        };
        let below = || g.get_grid_square(x, y, z - 1);
        Ok(q.treat_as_solid_floor(&t.alias) || below().is_some_and(IsoGridSquare::has_stairs))
    })
}

/// zombie.characters.IsoPlayer.canClimbOverWall
fn can_climb_over_wall(s: &JavaStatics, p: &IsoPlayerObject, d: D) -> Result<bool, Fail> {
    if p.motion.get().2 || !safe_to_climb_over(s, p, d)? {
        return Ok(false);
    }
    let Some(at) = current(p) else {
        return Ok(false);
    };
    let to = next(at, d);
    let clear = with_tables(s, |g, _| {
        let get = |(x, y, z): At| g.get_grid_square(x, y, z);
        let above = |(x, y, z): At| get((x, y, z + 1));
        // HasSlopedRoofWest and HasSlopedRoofNorth both ask for the west roofs
        let sloped = |q: &IsoGridSquare| {
            [T::WestRoofB, T::WestRoofM, T::WestRoofT]
                .iter()
                .any(|r| q.has_type(*r))
                && !q.has(F::isEave)
        };
        let q = get(at).ok_or_else(npe)?;
        let other = get(to).ok_or_else(npe)?;
        for (i, (sq, at)) in [(q, at), (other, to)].into_iter().enumerate() {
            let solid = i == 1 && (sq.has(F::solid) || sq.has(F::solidtrans));
            if sq.have_roof
                || solid
                || super::exposed_doors::room_index(sq).is_some()
                || above(at).is_some_and(sloped)
            {
                return Ok(false);
            }
        }
        let (wall, top) = match d {
            D::N | D::W => (q, above(at)),
            _ => (other, above(to)),
        };
        let (collide, hop) = if north(d) {
            (F::collideN, F::HoppableN)
        } else {
            (F::collideW, F::HoppableW)
        };
        Ok(!wall.has(F::CantClimb)
            && wall.has_type(T::wall)
            && wall.has(collide)
            && !wall.has(hop)
            && !top.is_some_and(|q| q.has(collide)))
    })?;
    Ok(clear && climb_between(s, p, at, to, north(d))?)
}

/// zombie.characters.IsoPlayer.hopFence
fn hop_fence(
    s: &Js,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    d: D,
    test: bool,
) -> Result<bool, Fail> {
    let (mut lx, mut ly) = {
        let m = &p.player.borrow().character.moving;
        (m.x - m.x.floor(), m.y - m.y.floor())
    };
    let pair = match d {
        D::NW => Some((D::N, D::W)),
        D::NE => {
            lx = 1.0 - lx;
            Some((D::N, D::E))
        }
        D::SE => {
            lx = 1.0 - lx;
            ly = 1.0 - ly;
            Some((D::S, D::E))
        }
        D::SW => {
            ly = 1.0 - ly;
            Some((D::S, D::W))
        }
        _ => None,
    };
    if let Some((across, along)) = pair {
        let (first, second) = if ly < lx {
            (across, along)
        } else {
            (along, across)
        };
        return Ok(hop_fence(s, t, p, first, test)? || hop_fence(s, t, p, second, test)?);
    }
    let Some(at) = current(p) else {
        return Ok(false);
    };
    let owner = if matches!(d, D::N | D::W) {
        at
    } else {
        next(at, d)
    };
    // `getHoppable(north)`: the first hoppable object or window frame of the edge
    let fence = with_tables(s, |g, t| {
        let get = |(x, y, z): At| g.get_grid_square(x, y, z);
        let hop = if north(d) { F::HoppableN } else { F::HoppableW };
        if get(next(at, d)).is_none_or(|q| q.has(F::water)) {
            return Ok(None);
        }
        Ok(get(owner).filter(|q| q.has(hop)).map(|q| {
            q.objects
                .iter()
                .position(|o| o.has_property(&t.sprites, hop) || window_frame_edge(o, north(d), t))
        }))
    })?;
    let Some(fence) = fence else {
        return Ok(false);
    };
    if !test {
        let args = [
            object_at(s, owner, fence)?,
            s.field("zombie.iso.IsoDirections", d.name()),
        ];
        let me: Rc<dyn Userdata> = p.clone();
        trigger_contextual(s, t, &me, "ClimbOverFence", &args)?;
    }
    Ok(true)
}

/// `w.canClimbThrough(this)`, dropHeavyItems, ClimbThroughWindowState.setParams and its event. The step to the window's
/// square of climbThroughWindow(w) changes nothing for a player next to it, where the scripts bring them first.
fn climb_through(s: &Js, t: &mut KahluaThread, cf: &FrameRef) -> Ret {
    let p = player_receiver(cf)?;
    let Object::Userdata(w) = cf.get(1) else {
        return Err(npe());
    };
    let me = Object::Userdata(p.clone());
    let can = method(s, t, &w, "canClimbThrough", &[me])?;
    if !matches!(can, Object::Boolean(true)) {
        return Ok(0);
    }
    drop_heavy_items(s, t, &p)?;
    let m = map_object(&w)?;
    let index = m.index.get();
    ask(s, PlayerMove::Window { at: m.at, index });
    Ok(0)
}

fn direction(cf: &FrameRef) -> Result<D, Fail> {
    direction_arg(cf, 1)?.ok_or_else(npe)
}

pub(super) fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "climbOverFence" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, d) = (player_receiver(cf)?, direction(cf)?);
            let Some(at) = current(&p) else {
                return Ok(0);
            };
            if climb_between(s, &p, at, next(at, d), north(d))? && able_to_hop(s, at, d)? {
                ask(s, PlayerMove::Fence(d));
            }
            Ok(0)
        },
        "canClimbOverWall" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let b = can_climb_over_wall(s, &*player_receiver(cf)?, direction(cf)?)?;
            ret_bool(cf, b)
        },
        "climbOverWall" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (p, d) = (player_receiver(cf)?, direction(cf)?);
            let can = can_climb_over_wall(s, &p, d)?;
            if can {
                drop_heavy_items(s, t, &p)?;
                ask(s, PlayerMove::Wall(d));
            }
            ret_bool(cf, can)
        },
        "hopFence" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let p = player_receiver(cf)?;
            let b = hop_fence(s, t, &p, direction(cf)?, bool_arg(cf, 2)?)?;
            ret_bool(cf, b)
        },
        "climbThroughWindow" => |s, t, cf, n| {
            // the second argument, a frame to start from, is not read
            if n != 3 {
                want_args(n, true, 1)?;
            }
            climb_through(s, t, cf)
        },
        "climbThroughWindowFrame" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            climb_through(s, t, cf)
        },
        "climb" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let at = current(&p).ok_or_else(npe)?;
            if climb_rope_up(s, at)? {
                drop_heavy_items(s, t, &p)?;
                ask(s, PlayerMove::RopeUp);
            } else if ladder_near(s, at)? {
                return Err(not_ported("IsoGameCharacter.climb of a ladder"));
            }
            Ok(0)
        },
        // IsoGameCharacter.smashWindow: nothing on an invincible window; a broken one ends the state at once
        "smashWindow" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            let Object::Userdata(w) = cf.get(1) else {
                return Err(npe());
            };
            let m = map_object(&w)?;
            let index = m.index.get();
            let whole = super::exposed_doors::on(s, m, |q, o, _, t| match &o.kind {
                crate::zombie::iso::iso_object::ObjectKind::IsoWindow(w) => Ok(!w.smashed
                    && w.health > 0
                    && !super::world_click::is_invincible(q, o, index, t)),
                _ => Err(npe()),
            })?;
            if whole {
                ask(s, PlayerMove::Smash { at: m.at, index });
            }
            Ok(0)
        },
        "smashCarWindow" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let p = player_receiver(cf)?;
            if let Some(toward) = super::vehicles::smash::ask(s, t, cf, &p)? {
                ask(s, PlayerMove::SmashCar { toward });
            }
            Ok(0)
        },
        _ => return None,
    })
}
