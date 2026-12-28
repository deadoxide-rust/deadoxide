//! zombie.ai.states.ForceOpenState: a door, a garage door or a window forced with a crowbar (ISForceOpen). The body plays
//! the clips of the four `forceopen...` states (player_controller); the object and the state's own work are here.
//! `clearVariable` of the outcome is the empty text here: the body is only told of values, and no condition matches it.
use std::rc::Rc;

use super::exposed_doors::{map_object, on, request, WorldRequest};
use super::exposed_methods::{npe, want_args};
use super::exposed_player::{player_receiver, IsoPlayerObject};
use super::exposer::{Fail, Imp, JavaStatics};
use super::object_state::method;
use super::timed_action::variable;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::iso::iso_object::ObjectKind;
use crate::zombie::iso::objects::object_render_effects::RenderEffectType;

type Js = Rc<JavaStatics>;
type Held = Rc<dyn Userdata>;

/// ForceOpenState.ForcingType, by what its names have between `ForceOpen` or `Force` and their endings.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    DoorLeft,
    DoorRight,
    GarageDoor,
    Window,
}

impl Kind {
    fn part(self) -> &'static str {
        match self {
            Kind::DoorLeft => "DoorLeft",
            Kind::DoorRight => "DoorRight",
            Kind::GarageDoor => "GarageDoor",
            Kind::Window => "Window",
        }
    }
    fn forcing(self) -> String {
        format!("bForceOpen{}", self.part())
    }
    fn outcome(self) -> String {
        format!("ForceOpen{}Outcome", self.part())
    }
    fn stop_after(self) -> String {
        format!("StopAfterForce{}AnimLooped", self.part())
    }
}

/// The state's parameters, which stay after it ends
pub struct Forcing {
    object: Held,
    kind: Kind,
    /// the body is in the state
    entered: bool,
}

fn text(p: &IsoPlayerObject, name: &str) -> String {
    let v = variable(p, name, |v| v.get_value_string());
    v.flatten().unwrap_or_default()
}

fn clear_variables(p: &IsoPlayerObject, kind: Kind) {
    p.actions.set_bool(&kind.forcing(), false);
    p.actions.set_string(&kind.outcome(), "");
    p.actions.set_string(&kind.stop_after(), "");
}

fn is(s: &Js, t: &mut KahluaThread, u: &Held, name: &str) -> Result<bool, Fail> {
    Ok(matches!(method(s, t, u, name, &[])?, Object::Boolean(true)))
}

fn face(s: &Js, t: &mut KahluaThread, p: &Rc<IsoPlayerObject>, object: &Held) -> Result<(), Fail> {
    let me: Held = p.clone();
    method(
        s,
        t,
        &me,
        "faceThisObject",
        &[Object::Userdata(object.clone())],
    )
    .map(drop)
}

/// `IForceablePortal.tryForceOpen`, IForceableDoor.doesOpenLeftSide, then ForceOpenState.enter: the body enters the state
/// with the event, in the same order as the variables set here
fn try_force_open(
    s: &Js,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    object: Held,
) -> Result<(), Fail> {
    let o = map_object(&object)?;
    let (x, y) = {
        let m = &p.player.borrow().character.moving;
        (m.x, m.y)
    };
    let garage = o.property(s, "GarageDoor")?.is_some();
    let kind = on(s, o, |_, i, _, _| {
        let north = match &i.kind {
            ObjectKind::IsoWindow(_) => return Ok(Some(Kind::Window)),
            ObjectKind::IsoDoor(d) => d.north,
            ObjectKind::IsoThumpable(v) => v.north,
            // "Object is not a forceable."
            _ => return Ok(None),
        };
        let left = north && o.at.1 as f32 > y || !north && (o.at.0 as f32) < x;
        Ok(Some(if garage {
            Kind::GarageDoor
        } else if left {
            Kind::DoorLeft
        } else {
            Kind::DoorRight
        }))
    })?;
    let Some(kind) = kind else {
        return Ok(());
    };
    if !is(s, t, &object, "isNotValidForForcing")? {
        clear_variables(p, kind);
        face(s, t, p, &object)?;
        p.actions.set_bool(&kind.forcing(), true);
    }
    p.actions.report(format!("EventForceOpen{}", kind.part()));
    p.actions.forcing.replace(Some(Forcing {
        object,
        kind,
        entered: false,
    }));
    Ok(())
}

fn params(p: &IsoPlayerObject) -> Option<(Held, Kind)> {
    let f = p.actions.forcing.borrow();
    f.as_ref().map(|f| (f.object.clone(), f.kind))
}

/// ForceOpenState.animEvent, of a body that is in the state
pub(super) fn anim_event(
    s: &Js,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    event: &str,
    parameter: &str,
) -> Result<(), Fail> {
    let Some((object, kind)) = params(p) else {
        return Ok(());
    };
    if !in_state(p) || !p.actions.is_true(&kind.forcing()) {
        return Ok(());
    }
    let (outcome, stop_after) = (kind.outcome(), kind.stop_after());
    let not_valid = is(s, t, &object, "isNotValidForForcing")?;
    if not_valid && text(p, &outcome) != "success" {
        p.actions.set_bool(&kind.forcing(), false);
        return Ok(());
    }
    let named = |end: &str| event.eq_ignore_ascii_case(&format!("ForceOpen{}{end}", kind.part()));
    if named("AnimLooped") {
        if parameter.eq_ignore_ascii_case("start") {
            if text(p, &outcome) != "success" {
                let locked = is(s, t, &object, "isLocked")?;
                let next = if locked { "struggle" } else { "success" };
                p.actions.set_string(&outcome, next);
            }
            return Ok(());
        }
        if parameter.eq_ignore_ascii_case(&text(p, &stop_after)) {
            p.actions.set_bool(&kind.forcing(), false);
        }
    }
    if named("Success") {
        // onSuccess
        p.actions.set_string(&stop_after, "success");
        if !not_valid {
            let me = Object::Userdata(p.clone());
            method(s, t, &object, "forceOpen", &[me])?;
            s.events
                .trigger_event("OnContainerUpdate", &s.env()?, t, &[])?;
        }
    } else if named("StruggleSound") && text(p, &outcome) == "struggle" {
        // forceStruggleEffects
        let o = map_object(&object)?;
        request(
            s,
            WorldRequest::RenderEffect {
                at: o.at,
                index: o.index.get(),
                kind: RenderEffectType::HitDoor,
            },
        );
        let sound = match kind {
            Kind::Window => "WindowIsLocked",
            Kind::GarageDoor => "GarageDoorLocked",
            _ => "DoorIsLocked",
        };
        super::timed_action::play_sound(s, p, sound.into())?;
    }
    Ok(())
}

fn in_state(p: &IsoPlayerObject) -> bool {
    let name = p.root_state.borrow();
    name.get(..9)
        .is_some_and(|n| n.eq_ignore_ascii_case("forceopen"))
}

/// ForceOpenState.execute, and its exit once the body left the state
pub(super) fn update(s: &Js, t: &mut KahluaThread, p: &Rc<IsoPlayerObject>) -> Result<(), Fail> {
    let Some((object, kind)) = params(p) else {
        return Ok(());
    };
    let now = in_state(p);
    let before = match p.actions.forcing.borrow_mut().as_mut() {
        Some(f) => std::mem::replace(&mut f.entered, now),
        None => false,
    };
    if !now {
        if before {
            clear_variables(p, kind);
        }
        return Ok(());
    }
    if !p.actions.is_true(&kind.forcing()) {
        return Ok(());
    }
    let outcome = kind.outcome();
    if text(p, &outcome) == "struggle" && !is(s, t, &object, "isLocked")? {
        p.actions.set_string(&outcome, "success");
    }
    let valid = !is(s, t, &object, "isNotValidForForcing")? || text(p, &outcome) == "success";
    // pressedCancelAction: a joypad's button
    if !p.walk.pressed_movement.get() && valid {
        face(s, t, p, &object)?;
    } else {
        p.actions.set_bool(&kind.forcing(), false);
    }
    Ok(())
}

pub(super) fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoPlayer.forceOpenWindowOrDoor
        "forceOpenWindowOrDoor" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let p = player_receiver(cf)?;
            let Object::Userdata(object) = cf.get(1) else {
                return Err(npe());
            };
            try_force_open(s, t, &p, object)?;
            Ok(0)
        },
        _ => return None,
    })
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != "zombie.ai.states.ForceOpenState" {
        return None;
    }
    Some(match name {
        "forceSucceeded" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = super::timed_action::character_arg(cf, 1)?;
            if let Some((_, kind)) = params(&p) {
                p.actions.set_string(&kind.outcome(), "success");
            }
            Ok(0)
        },
        "forceStopped" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = super::timed_action::character_arg(cf, 1)?;
            if let Some((_, kind)) = params(&p) {
                if text(&p, &kind.outcome()) != "success" {
                    clear_variables(&p, kind);
                }
            }
            Ok(0)
        },
        _ => return None,
    })
}
