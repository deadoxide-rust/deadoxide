//! IsoGameCharacter.pickUpCorpse and what the scripts ask about a dragged corpse. The body that drags and the corpse that
//! stands again as a zombie are the client's (`characters::grapple`); it tells the session `grapple.on`,
//! `grapple.dragging` and `grapple.state` (PlayerDraggingCorpse runs).
//! A throw is tested here and asked of the client; the corpse that reaches a container comes back as one on the ground
//! there, which becomes the item (`MenuSession::deposit_corpse`).
use std::rc::Rc;

use super::exposed_doors::{
    map_object, on, path_owner, request, At, BehaviorResult, ThrowTo, WorldRequest,
};
use super::exposed_methods::{
    bool_arg, npe, ret, ret_bool, string_arg_nn, want_args, ArrayListObject,
};
use super::exposed_player::{player_receiver, with_world, IsoPlayerObject, MapObjectObject};
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::item_place::{not_ported, read_item};
use super::object_state::method;
use super::player_moves::{current, next, north};
use super::world_object::climb_between;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{classes, JavaClass, Object, Userdata};
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::ObjectKind;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;

type Js = Rc<JavaStatics>;
type Held = Rc<dyn Userdata>;

const CONTAINER: &str = "zombie.inventory.ItemContainer";

/// No method of it is in `exposed_table`, but `instanceof` asks its name.
pub(super) static ZOMBIE: JavaClass = JavaClass {
    name: "zombie.characters.IsoZombie",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};

/// The corpse in the player's hands. The scene owns it: NOT PORTED: every method of it.
struct HeldCorpse;

impl Userdata for HeldCorpse {
    fn class(&self) -> &'static JavaClass {
        &ZOMBIE
    }
    fn java_to_string(&self) -> String {
        "zombie.characters.IsoZombie".into()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn held(o: Object) -> Option<Held> {
    match o {
        Object::Userdata(u) => Some(u),
        _ => None,
    }
}

fn yes(o: &Object) -> bool {
    matches!(o, Object::Boolean(true))
}

/// ClimbThroughWindowPositioningParams.canClimb of the window for the player, with the draws of its scratch
pub(super) fn can_climb(
    s: &Js,
    t: &mut KahluaThread,
    player: &Object,
    w: &Held,
) -> Result<bool, Fail> {
    let m = map_object(w)?;
    let can = |t: &mut KahluaThread| {
        let v = method(s, t, w, "canClimbThrough", std::slice::from_ref(player))?;
        Ok::<_, Fail>(yes(&v))
    };
    let (can, draw) = on(s, m, |_, o, _, _| {
        Ok(match &o.kind {
            ObjectKind::IsoWindow(w) => (None, (w.smashed && !w.glass_removed).then_some(2)),
            // the scratch of a "Barbed Fence": `Rand.Next(101) > 75`
            ObjectKind::IsoThumpable(_) => {
                let saved = o.save.as_ref().and_then(|v| v.name.as_deref());
                let name = saved.or(o.name.as_deref());
                (None, (name == Some("Barbed Fence")).then_some(101))
            }
            ObjectKind::IsoWindowFrame { .. } => (Some(true), None),
            _ => (Some(false), None),
        })
    })
    .and_then(|(known, draw)| Ok((known.map_or_else(|| can(t), Ok)?, draw)))?;
    if let Some(max) = draw {
        super::crafting::item_ops::next(s, max)?;
    }
    Ok(can)
}

/// IsoPlayer.canPlaceCorpseOnSquare, and the first floor below (getFloorSquareBelow) when not on `at` itself
fn room_for_corpse(s: &Js, at: At) -> Result<bool, Fail> {
    super::exposed_player::with_tables(s, |g, t| {
        let place = |q: &IsoGridSquare| {
            q.treat_as_solid_floor(&t.alias)
                && !q.has(F::water)
                && !q.has(F::solid)
                && !q.has(F::solidtrans)
        };
        let (x, y, z) = at;
        if g.get_grid_square(x, y, z).is_some_and(place) {
            return Ok(true);
        }
        let floor = (-32..z)
            .rev()
            .filter_map(|z| g.get_grid_square(x, y, z))
            .find(|q| q.treat_as_solid_floor(&t.alias));
        Ok(floor.is_some_and(place))
    })
}

/// zombie.characters.IsoPlayer.canThrowCorpseOver
fn can_throw_over(s: &Js, t: &mut KahluaThread, from: &Held, d: D) -> Result<bool, Fail> {
    if !d.is_cardinal() {
        return Ok(false);
    }
    let q = super::exposed_player::xyz(from)?;
    let to = next(q, d);
    let there = with_world(s, |g, _| Ok(g.get_grid_square(to.0, to.1, to.2).is_some()))?;
    if !there {
        return Ok(false);
    }
    let square = super::exposed_player::square_object(&s.state, to.0, to.1, to.2);
    let square = Object::Userdata(square);
    let mut ask = |name: &str| method(s, t, from, name, std::slice::from_ref(&square));
    let over = !ask("getHoppableTo")?.is_nil()
        && ask("getWindowFrameTo")?.is_nil()
        && ask("getWindowThumpableTo")?.is_nil();
    Ok(over && room_for_corpse(s, to)?)
}

/// IsoGameCharacter.canDropCorpseInto, or canGrabCorpseFrom
fn suits(s: &Js, t: &mut KahluaThread, me: &Object, c: &Held, grab: bool) -> Result<bool, Fail> {
    let me = std::slice::from_ref(me);
    let fits = if grab {
        method(s, t, c, "containsHumanCorpse", &[])?
    } else {
        method(s, t, c, "canHumanCorpseFit", me)?
    };
    Ok(yes(&fits) && !yes(&method(s, t, c, "isLockedToCharacter", me)?))
}

/// The containers found, each once
struct Found<'a> {
    s: &'a Js,
    me: Object,
    grab: bool,
    list: Vec<Held>,
}

impl Found<'_> {
    fn add(&mut self, t: &mut KahluaThread, c: Object) -> Result<(), Fail> {
        let Some(c) = held(c) else {
            return Ok(());
        };
        let known = self.list.iter().any(|v| Rc::ptr_eq(v, &c));
        if !known && suits(self.s, t, &self.me, &c, self.grab)? {
            self.list.push(c);
        }
        Ok(())
    }

    /// zombie.iso.IsoGridSquare.getAllContainers
    fn square(&mut self, t: &mut KahluaThread, q: &Held) -> Result<(), Fail> {
        let s = self.s;
        let objects = held(method(s, t, q, "getObjects", &[])?).ok_or_else(npe)?;
        let objects = objects.as_any().downcast_ref::<ArrayListObject>();
        let objects = objects.map(|l| l.0.borrow().clone()).unwrap_or_default();
        for o in objects.into_iter().filter_map(held) {
            let c = method(s, t, &o, "getContainer", &[])?;
            self.add(t, c)?;
        }
        if let Some(v) = held(method(s, t, q, "getVehicleContainer", &[])?) {
            let Object::Number(count) = method(s, t, &v, "getPartCount", &[])? else {
                return Err(npe());
            };
            for i in 0..count as i32 {
                let part = method(s, t, &v, "getPartByIndex", &[Object::Number(i.into())])?;
                let part = held(part).ok_or_else(npe)?;
                let c = method(s, t, &part, "getItemContainer", &[])?;
                self.add(t, c)?;
            }
        }
        Ok(())
    }

    /// IsoGameCharacter.getContextWorldContainers. Its square to a side that is not there is passed over, where the
    /// original fails.
    fn around(&mut self, t: &mut KahluaThread, p: &IsoPlayerObject) -> Result<(), Fail> {
        let Some(at) = current(p) else {
            return Err(npe());
        };
        let (fx, fy) = p.walk.forward.get().ok_or_else(npe)?;
        let d = D::from_angle_xy(fx, fy);
        let (l, r) = (d.rot_left(), d.rot_right());
        let sides = [d, l, r, l.rot_left(), r.rot_right()];
        for at in std::iter::once(at).chain(sides.map(|d| next(at, d))) {
            let there = |g: &dyn GetSquare| g.get_grid_square(at.0, at.1, at.2).is_some();
            if with_world(self.s, |g, _| Ok(there(g)))? {
                let q = super::exposed_player::square_object(&self.s.state, at.0, at.1, at.2);
                let q: Held = q;
                self.square(t, &q)?;
            }
        }
        Ok(())
    }
}

/// The four lists of containers for a corpse: those of `objects` (an IsoObject[] from a Lua table) or of a square
fn containers(
    s: &Js,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
    grab: bool,
    of_square: bool,
) -> Ret {
    if n != 3 || !of_square {
        want_args(n, true, 1)?;
    }
    let p = player_receiver(cf)?;
    let me: Held = p.clone();
    let mut found = Found {
        s,
        me: Object::Userdata(me.clone()),
        grab,
        list: Vec::new(),
    };
    if n == 3 {
        let list = held(cf.get(2)).ok_or_else(npe)?;
        let list = list
            .as_any()
            .downcast_ref::<ArrayListObject>()
            .ok_or_else(npe)?;
        let own = list.0.borrow().clone();
        found.list.extend(own.into_iter().filter_map(held));
    }
    match cf.get(1) {
        Object::Userdata(q) if of_square => {
            // the player's own square of a drop: all that is around
            let own = current(&p) == Some(super::exposed_player::xyz(&q)?);
            if own && !grab {
                found.around(t, &p)?;
            } else {
                found.square(t, &q)?;
            }
        }
        Object::Nil if !of_square || !grab => {}
        Object::Table(objects) if !of_square => {
            for i in 1.. {
                let o = KahluaTableImpl::rawget(&objects, &Object::Number(f64::from(i)));
                let Some(o) = held(o.map_err(Fail::Lua)?) else {
                    break;
                };
                if Rc::ptr_eq(&o, &me) {
                    found.around(t, &p)?;
                } else {
                    let c = method(s, t, &o, "getContainer", &[])?;
                    found.add(t, c)?;
                }
            }
        }
        _ => return Err(npe()),
    }
    if n == 3 {
        let list = held(cf.get(2)).ok_or_else(npe)?;
        if let Some(l) = list.as_any().downcast_ref::<ArrayListObject>() {
            *l.0.borrow_mut() = found.list.into_iter().map(Object::Userdata).collect();
        }
        return ret(cf, Object::Userdata(list));
    }
    let l = ArrayListObject::default();
    *l.0.borrow_mut() = found.list.into_iter().map(Object::Userdata).collect();
    ret(cf, Object::Userdata(Rc::new(l)))
}

/// zombie.inventory.ItemContainer.getWorldPosition
fn world_position(s: &Js, t: &mut KahluaThread, c: &Held) -> Result<[f32; 2], Fail> {
    let outer = held(method(s, t, c, "getOutermostContainer", &[])?).unwrap_or_else(|| c.clone());
    if let Some(part) = super::vehicles::exposed::container_part(&outer) {
        let area = held(Object::Userdata(part.clone())).ok_or_else(npe)?;
        let area = method(s, t, &area, "getArea", &[])?;
        if let (Some(v), Object::String(area)) = (part.vehicle.upgrade(), area) {
            let cx = super::vehicles::Cx { s, t };
            if let Some(c) = v.get_area_center(&cx, &String::from_utf16_lossy(&area)) {
                let p = v.get_facing_position(&cx, c.x, c.y)?;
                return Ok([p.x, p.y]);
            }
        }
    }
    let q = held(method(s, t, &outer, "getSquare", &[])?).ok_or_else(npe)?;
    let (x, y, _) = super::exposed_player::xyz(&q)?;
    Ok([x as f32, y as f32])
}

/// IsoGameCharacter.getWeightAsCorpse
const CORPSE_WEIGHT: f32 = 20.0;

const CORPSE_CONTAINERS: &str = "bin cardboardbox crate militarycrate clothingdryer clothingdryerbasic clothingwasher \
    coffin doghouse dumpster fireplace fridge freezer locker militarylocker postbox shelter tent wardrobe";

/// zombie.inventory.ItemContainer.canHumanCorpseFit
fn can_corpse_fit(s: &Js, t: &mut KahluaThread, c: &Held, chr: Object) -> Result<bool, Fail> {
    let mut number = |name: &str, args: &[Object]| match method(s, t, c, name, args)? {
        Object::Number(v) => Ok(v as f32),
        _ => Err(npe()),
    };
    let part = super::vehicles::exposed::container_part(c);
    if part.as_ref().is_some_and(|p| p.is_seat()) {
        let full = number("getCapacityWeight", &[])? > 5.0;
        return Ok(!full && !yes(&method(s, t, c, "containsHumanCorpse", &[])?));
    }
    let room = if chr.is_nil() {
        number("getAvailableWeightCapacity", &[])?
    } else {
        number("getEffectiveCapacity", &[chr])? - number("getContentsWeight", &[])?
    };
    if room < CORPSE_WEIGHT {
        return Ok(false);
    }
    let Object::String(kind) = method(s, t, c, "getType", &[])? else {
        return Ok(part.is_some());
    };
    let kind = String::from_utf16_lossy(&kind);
    let mut allowed = CORPSE_CONTAINERS.split_whitespace();
    Ok(part.is_some() || allowed.any(|a| crate::java::equals_ignore_case(a, &kind)))
}

pub(super) fn container_method(class: &str, name: &str) -> Option<Imp> {
    if class != CONTAINER {
        return None;
    }
    Some(match name {
        "canHumanCorpseFit" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let c = held(cf.get(0)).ok_or_else(npe)?;
            let v = can_corpse_fit(s, t, &c, cf.get(1))?;
            ret_bool(cf, v)
        },
        "containsHumanCorpse" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let c = held(cf.get(0)).ok_or_else(npe)?;
            let v = method(s, t, &c, "findHumanCorpseItem", &[])?;
            ret_bool(cf, !v.is_nil())
        },
        // ItemContainer.canCharacterOpenVehicleDoor
        "canCharacterOpenVehicleDoor" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let c = held(cf.get(0)).ok_or_else(npe)?;
            let part = super::vehicles::exposed::container_part(&c);
            let door = part.and_then(|p| super::vehicles::exposed::container_door_part(&p));
            let door = door.filter(|p| p.door.borrow().is_some());
            let Some((door, vehicle)) = door.and_then(|p| Some((p.clone(), p.vehicle.upgrade()?)))
            else {
                return ret_bool(cf, false);
            };
            let vehicle: Held = vehicle;
            let v = method(
                s,
                t,
                &vehicle,
                "canOpenDoor",
                &[Object::Userdata(door), cf.get(1)],
            )?;
            ret(cf, v)
        },
        _ => return None,
    })
}

impl super::client_boot::MenuSession {
    /// IsoGameCharacter.becomeCorpseItem of the thrown corpse, which lies at `place`: false while the scripts' world does
    /// not have it yet
    pub fn deposit_corpse(&mut self, place: [f32; 4]) -> Result<bool, String> {
        let s = self.lm.statics.clone();
        let Some(p) = self.world_load.player0.clone() else {
            return Ok(true);
        };
        let [x, y, z] = [place[0], place[1], place[2]].map(|v| v.floor() as i32);
        let here = super::corpse_object::on_square(&s, (x, y, z));
        let body = here
            .into_iter()
            .find(|o| o.corpse.as_ref().is_some_and(|c| c.place() == place));
        let Some(body) = body else {
            return Ok(false);
        };
        let Some(c) = s.state.player_extra.corpse_container.take() else {
            return Ok(true);
        };
        let t = &mut self.lm.thread;
        let me = Object::Userdata(p.clone());
        let put = |t: &mut KahluaThread| -> Result<(), Fail> {
            if !can_corpse_fit(&s, t, &c, me)? {
                return Ok(());
            }
            let item = super::animals::corpse::get_item(&s, t, &body)?;
            super::animals::corpse::remove_from_square(&s, &body);
            method(&s, t, &c, "AddItem", &[Object::Userdata(item)])?;
            Ok(())
        };
        put(t).map_err(|e| format!("becomeCorpseItem: {e:?}"))?;
        p.inv_page_dirty.set(true);
        Ok(true)
    }
}

/// IsoDeadBody.canPickUpBodyFromSquare
fn can_pick_up_from(s: &Js, from: At, to: At) -> Result<bool, Fail> {
    let reach = with_world(s, |g, sm| {
        let square = |(x, y, z): At| g.get_grid_square(x, y, z);
        Ok(match (square(from), square(to)) {
            (Some(a), Some(b)) => a.can_reach_to(b, sm, g),
            _ => false,
        })
    })?;
    Ok(reach && super::fire::fire_at(s, to).is_none())
}

/// IsoDeadBody.canBeGrabbed
fn can_be_grabbed(s: &Js, o: &MapObjectObject) -> bool {
    let person = (o.corpse.as_ref()).is_some_and(|c| c.animal.borrow().is_none());
    let here = super::corpse_object::on_square(s, o.at);
    person && here.iter().any(|v| std::ptr::eq(v.as_ref(), o))
}

/// IsoPlayer.findClosestCorpseOnGroundToPickup
fn closest(s: &Js, p: &IsoPlayerObject) -> Result<Option<Rc<MapObjectObject>>, Fail> {
    let Some(from) = super::world_click::current(p) else {
        return Ok(None);
    };
    let (x, y) = {
        let m = &p.player.borrow().character.moving;
        (m.x, m.y)
    };
    let mut best: Option<(f32, Rc<MapObjectObject>)> = None;
    for to_x in from.0 - 1..=from.0 + 1 {
        for to_y in from.1 - 1..=from.1 + 1 {
            let to = (to_x, to_y, from.2);
            if !can_pick_up_from(s, from, to)? {
                continue;
            }
            for o in super::corpse_object::on_square(s, to) {
                if !can_be_grabbed(s, &o) {
                    continue;
                }
                let [bx, by, ..] = o.corpse.as_ref().ok_or_else(npe)?.place();
                let (dx, dy) = (x - bx, y - by);
                let d = dx * dx + dy * dy;
                if !best.as_ref().is_some_and(|(b, _)| d >= *b) {
                    best = Some((d, o));
                }
            }
        }
    }
    Ok(best.map(|(_, o)| o))
}

pub(super) fn is_dragging(p: &IsoPlayerObject) -> bool {
    p.actions.is_true("grapple.dragging")
}

pub(super) fn is_grappling(p: &IsoPlayerObject) -> bool {
    p.actions.is_true("grapple.on")
}

pub(super) fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isDraggingCorpse" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = is_dragging(&*player_receiver(cf)?);
            ret_bool(cf, v)
        },
        "isGrappling" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = is_grappling(&*player_receiver(cf)?);
            ret_bool(cf, v)
        },
        // IsoGameCharacter.pickUpCorpse: IsoDeadBody.Grappled and what follows are the client's
        "pickUpCorpse" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            player_receiver(cf)?;
            let Object::Userdata(u) = cf.get(1) else {
                return Ok(0); // "Body is null."
            };
            let kind = string_arg_nn(cf, 2)?;
            let o = map_object(&u)?;
            let c = o.corpse.as_ref().ok_or_else(npe)?;
            // reanimateZombieForGrapple of an animal, or a fake dead: no grapple
            if c.animal.borrow().is_some() || c.body().fake_dead {
                return Ok(0);
            }
            let (at, place) = (o.at, c.place());
            request(s, WorldRequest::PickUpCorpse { at, place, kind });
            Ok(0)
        },
        // IGrappleable.setDoGrappleLetGo: setDoContinueGrapple(false)
        "setDoGrappleLetGo" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            request(s, WorldRequest::LetGoOfCorpse);
            Ok(0)
        },
        // `true` is what a grapple starts with
        "setDoContinueGrapple" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            if !bool_arg(cf, 1)? {
                request(s, WorldRequest::LetGoOfCorpse);
            }
            Ok(0)
        },
        "setDoGrapple" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            if bool_arg(cf, 1)? {
                return Err(not_ported("IsoGameCharacter.setDoGrapple(true)"));
            }
            Ok(0)
        },
        "getContextWorldSuitableContainersToDropCorpseInObjects" => {
            |s, t, cf, n| containers(s, t, cf, n, false, false)
        }
        "getSuitableContainersToDropCorpseInSquare" => {
            |s, t, cf, n| containers(s, t, cf, n, false, true)
        }
        "getContextWorldContainersWithHumanCorpse" => {
            |s, t, cf, n| containers(s, t, cf, n, true, false)
        }
        "getSuitableContainersWithHumanCorpseInSquare" => {
            |s, t, cf, n| containers(s, t, cf, n, true, true)
        }
        "getGrapplingTarget" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let on = is_grappling(&*player_receiver(cf)?);
            let corpse = || Object::Userdata(Rc::new(HeldCorpse));
            ret(cf, if on { corpse() } else { Object::Nil })
        },
        // canThrowCorpseOver([fromSquare,] dir)
        "canThrowCorpseOver" => |s, t, cf, n| {
            let p = player_receiver(cf)?;
            let (from, d) = if n == 3 {
                (held(cf.get(1)), super::player_extra::direction_arg(cf, 2)?)
            } else {
                want_args(n, true, 1)?;
                let q = p.current.borrow().clone();
                (
                    q.map(|q| q as Held),
                    super::player_extra::direction_arg(cf, 1)?,
                )
            };
            let v = match (from, d) {
                (Some(from), Some(d)) => can_throw_over(s, t, &from, d)?,
                (None, _) => false,
                _ => return Err(npe()),
            };
            ret_bool(cf, v)
        },
        // throwGrappledOverFence(fence, dir): the fence is not read
        "throwGrappledOverFence" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let p = player_receiver(cf)?;
            let d = super::player_extra::direction_arg(cf, 2)?;
            let (true, Some(at), Some(d)) = (is_grappling(&p), current(&p), d) else {
                return Ok(0);
            };
            if climb_between(s, &p, at, next(at, d), north(d))? {
                request(s, WorldRequest::ThrowCorpse(ThrowTo::Fence(d)));
            }
            Ok(0)
        },
        "throwGrappledTargetOutWindow" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let p = player_receiver(cf)?;
            let w = held(cf.get(1)).ok_or_else(npe)?;
            let me = Object::Userdata(p.clone());
            if !is_grappling(&p) || !can_climb(s, t, &me, &w)? {
                return Ok(0);
            }
            let m = map_object(&w)?;
            let north = on(s, m, |_, o, _, _| match &o.kind {
                ObjectKind::IsoWindow(w) => Ok(w.north),
                ObjectKind::IsoThumpable(v) => Ok(v.north),
                ObjectKind::IsoWindowFrame { north } => Ok(*north),
                _ => Err(npe()),
            })?;
            let (at, index) = (m.at, m.index.get());
            let to = ThrowTo::Window { at, index, north };
            request(s, WorldRequest::ThrowCorpse(to));
            Ok(0)
        },
        "throwGrappledIntoInventory" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let p = player_receiver(cf)?;
            if !is_grappling(&p) || current(&p).is_none() {
                return Ok(0);
            }
            let c = held(cf.get(1)).ok_or_else(npe)?;
            let at = world_position(s, t, &c)?;
            *s.state.player_extra.corpse_container.borrow_mut() = Some(c);
            let to = ThrowTo::Container { at };
            request(s, WorldRequest::ThrowCorpse(to));
            Ok(0)
        },
        // IsoGameCharacter.pickUpCorpseItem: the body is on no square before it is in the hands
        "pickUpCorpseItem" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = player_receiver(cf)?;
            if is_grappling(&p) {
                return Ok(0);
            }
            let item = held(cf.get(1)).ok_or_else(npe)?;
            let item = read_item(&item, |i| Ok(i.clone()))?;
            if !["Base.CorpseMale", "Base.CorpseFemale"].contains(&item.full_type.as_str()) {
                return Ok(0);
            }
            let at = current(&p).ok_or_else(npe)?;
            let (x, y) = {
                let m = &p.player.borrow().character.moving;
                (m.x, m.y)
            };
            let mut body = super::animals::corpse::load_body(s, &item, [x, y, at.2 as f32])?;
            body.fall_on_front = false;
            let body = Box::new(body);
            let kind = "PickUpCorpseItem".to_string();
            request(s, WorldRequest::PickUpCorpseItem { at, body, kind });
            Ok(0)
        },
        "findClosestCorpseOnGroundToPickup" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let found = if is_dragging(&p) {
                None
            } else {
                closest(s, &p)?
            };
            ret(cf, found.map_or(Object::Nil, |o| Object::Userdata(o)))
        },
        _ => return None,
    })
}

pub(super) fn body_method(name: &str) -> Option<Imp> {
    Some(match name {
        "canBeGrabbed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let v = can_be_grabbed(s, map_object(&u)?);
            ret_bool(cf, v)
        },
        _ => return None,
    })
}

/// PathFindBehavior2.getGrabCorpseLocations of a person's corpse: its head, its legs, else itself
fn grab_places(s: &Js, o: &MapObjectObject) -> Result<Vec<[f32; 3]>, Fail> {
    let c = o.corpse.as_ref().ok_or_else(npe)?;
    let [x, y, z, angle] = c.place();
    let turned = f64::from(angle) + std::f64::consts::FRAC_PI_2;
    // the second column of the rotation
    let forward = [-(turned.sin() as f32) * 0.9, turned.cos() as f32 * 0.9];
    let (ahead, behind) = (
        [x + forward[0], y + forward[1], z],
        [x - forward[0], y - forward[1], z],
    );
    let (head, legs) = if c.body().fall_on_front {
        (behind, ahead)
    } else {
        (ahead, behind)
    };
    let square = |p: [f32; 3]| {
        let [x, y, z] = p.map(|v| v.floor() as i32);
        (x, y, z)
    };
    let usable = |p: [f32; 3]| -> Result<bool, Fail> {
        Ok(can_be_grabbed(s, o) && can_pick_up_from(s, square(p), o.at)?)
    };
    let mut to = Vec::new();
    for p in [head, legs] {
        if usable(p)? {
            to.push(p);
        }
    }
    if to.is_empty() && usable([x, y, z])? {
        to.push([x, y, z]);
    }
    Ok(to)
}

pub(super) fn path_method(name: &str) -> Option<Imp> {
    Some(match name {
        "pathToGrabCorpse" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = path_owner(cf)?;
            let Object::Userdata(body) = cf.get(1) else {
                return Err(npe());
            };
            let o = map_object(&body)?;
            if o.corpse
                .as_ref()
                .is_some_and(|c| c.animal.borrow().is_some())
            {
                return Err(not_ported("pathToGrabCorpse to an animal's corpse"));
            }
            let to = grab_places(s, o)?;
            let w = &p.walk;
            w.number.set(w.number.get().wrapping_add(1));
            // the original keeps its last goal when there is no place to grab from; that walk has ended
            let Some(first) = to.first() else {
                w.result.set(BehaviorResult::Failed);
                return Ok(0);
            };
            w.result.set(BehaviorResult::Working);
            w.target_z.set(first[2]);
            let number = w.number.get();
            let direct = false;
            request(s, WorldRequest::WalkToPoint { number, to, direct });
            Ok(0)
        },
        _ => return None,
    })
}

/// The Lua event of IsoGameCharacter.OnAnimEvent_GrapplerLetGo
pub(super) fn anim_event(
    s: &Js,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    name: &str,
    parameter: &str,
) -> Result<(), Fail> {
    if name.eq_ignore_ascii_case("GrapplerLetGo") {
        let args = [Object::Userdata(p.clone()), Object::str(parameter)];
        s.events
            .trigger_event("GrapplerLetGo", &s.env()?, t, &args)?;
    }
    Ok(())
}

/// The Lua event of zombie.characters.IsoPlayer.doContext with nothing to use at hand
pub(super) fn context_key(
    s: &Js,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    ms: i32,
) -> Result<(), Fail> {
    super::timed_action::retrigger_first(p);
    let args = [Object::Userdata(p.clone()), Object::Number(f64::from(ms))];
    s.events
        .trigger_event("OnContextKey", &s.env()?, t, &args)?;
    Ok(())
}

/// PlayerDraggingCorpse.execute
pub(super) fn update(t: &mut KahluaThread, p: &IsoPlayerObject) -> Result<(), Fail> {
    if p.actions.is_true("grapple.state")
        && !(is_dragging(p) && super::timed_action::first_allowed_while_dragging(p)?)
    {
        super::timed_action::stop_all_actions(t, p)?;
    }
    Ok(())
}
