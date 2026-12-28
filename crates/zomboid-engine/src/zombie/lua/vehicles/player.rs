//! What zombie.characters.IsoPlayer does about vehicles in its update: the interact key, the seat animations, the
//! containers within reach and the driving.
use std::rc::Rc;

use super::exposed::{get_useable_vehicle, in_chunks};
use super::vehicle::{Chr, VehicleObject};
use super::Cx;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::characters::character_input::TimedInputHandler;
use crate::zombie::core::math::pz_math;
use crate::zombie::lua::exercise::calendar_millis;
use crate::zombie::lua::exposed_doors::as_player;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::timed_action::{first_blocks_movement, retrigger_first};

/// The states of `actiongroups/player-vehicle` with an animation that ends: the variable that leads there, the one its
/// end sets, and which clip it plays (`Bob_SatChairIn`, `Bob_SatChairOut`)
const SEAT_STATES: [(&str, &str, usize); 3] = [
    ("bEnteringVehicle", "EnterAnimationFinished", 0),
    ("bExitingVehicle", "ExitAnimationFinished", 1),
    ("bSwitchingSeat", "SwitchSeatAnimationFinished", 0),
];
/// `m_SpeedScale` of the three animation nodes
const SEAT_SPEED: f32 = 1.6;

/// The vehicle fields of IsoPlayer.
#[derive(Default)]
pub struct PlayerVehicleUse {
    /// CharacterInputComponent.interact
    interact: TimedInputHandler,
    use_vehicle: bool,
    used_vehicle: bool,
    /// The seat animation that plays, and its time
    playing: Option<(usize, f32)>,
    /// The action group was `player-vehicle`
    was_in_vehicle: bool,
    /// `vehicleContainerData.containers`
    containers: Vec<(Rc<VehicleObject>, usize)>,
}

impl PlayerVehicleUse {
    /// zombie.characters.component.CharacterInputComponent.frameStep, of the interact key
    pub fn frame_step(&mut self, now_ms: i64, down: bool) {
        self.interact.update_state(now_ms, down, false, false);
    }

    /// zombie.characters.IsoPlayer.updateInternal2, the part about vehicles. `clips`: the seat clips' seconds.
    pub fn update(&mut self, cx: &mut Cx, chr: &Chr, clips: [f32; 2]) -> Result<(), Fail> {
        self.seat_animation(cx, chr, clips)?;
        if as_player(chr)?.player.borrow().character.asleep {
            return Ok(());
        }
        let mine = cx.world().player_vehicle.borrow().clone();
        if first_blocks_movement(as_player(chr)?)? {
            // the driver lets go of the pedals
            if let Some(v) = mine.filter(|v| v.get_seat(Some(chr)) == 0 && v.physics.get()) {
                v.controller.reset_controls();
                v.update_controller(cx)?;
            }
            return Ok(());
        }
        // zombie.characters.IsoPlayer.updateMechanicsItems: a part worked on more than a day ago gives experience again
        {
            let now = calendar_millis(cx.s);
            let mut p = as_player(chr)?.player.borrow_mut();
            p.mechanics_item
                .retain(|_, milli| now <= *milli + 86_400_000);
        }
        self.enter_exit_vehicle(cx, chr)?;
        self.check_action_group(cx, chr)?;
        if first_blocks_movement(as_player(chr)?)? {
            return Ok(());
        }
        let mine = cx.world().player_vehicle.borrow().clone();
        match mine {
            Some(v) => update_while_in_vehicle(cx, &v),
            None => self.check_vehicle_containers(cx, chr),
        }
    }

    /// zombie.characters.IsoPlayer.enterExitVehicle
    fn enter_exit_vehicle(&mut self, cx: &mut Cx, chr: &Chr) -> Result<(), Fail> {
        let interact = self.interact.is_key_clicked();
        if interact {
            self.use_vehicle = true;
        }
        if !self.used_vehicle && self.use_vehicle && !interact {
            self.used_vehicle = true;
            let mut vehicle = cx.world().player_vehicle.borrow().clone();
            if vehicle.is_none() {
                vehicle = get_useable_vehicle(cx, chr)?;
            }
            if let Some(v) = vehicle {
                retrigger_first(as_player(chr)?);
                cx.trigger("OnUseVehicle", &[Object::Userdata(chr.clone()), v.object()])?;
            }
        }
        if !interact {
            self.use_vehicle = false;
            self.used_vehicle = false;
        }
        Ok(())
    }

    /// zombie.characters.IsoPlayer.checkActionGroup: out of a vehicle its variables go
    fn check_action_group(&mut self, cx: &Cx, chr: &Chr) -> Result<(), Fail> {
        let inside = cx.world().player_vehicle.borrow().is_some();
        if self.was_in_vehicle && !inside {
            let p = as_player(chr)?;
            for (start, end, _) in SEAT_STATES {
                p.actions.clear(start);
                p.actions.clear(end);
            }
        }
        self.was_in_vehicle = inside;
        Ok(())
    }

    /// The animations of `AnimSets/player-vehicle`, of which only the end counts: a seated player is not drawn. The
    /// blend into them is left out.
    fn seat_animation(&mut self, cx: &Cx, chr: &Chr, clips: [f32; 2]) -> Result<(), Fail> {
        let p = as_player(chr)?;
        // both transitions of a state ask for the group: a player outside plays none
        let inside = cx.world().player_vehicle.borrow().is_some();
        let on = |name: &str| p.actions.is_true(name);
        let state = SEAT_STATES.iter().position(|(start, ..)| on(start));
        let Some(state) = state.filter(|_| inside) else {
            self.playing = None;
            return Ok(());
        };
        let (_, end, clip) = SEAT_STATES[state];
        let before = match self.playing {
            Some((s, t)) if s == state => t,
            _ => 0.0,
        };
        let delta = cx.time_delta();
        let now = before + delta * SEAT_SPEED;
        // the end event comes once
        if before <= clips[clip] && now > clips[clip] {
            p.actions.set_string(end, "true");
        }
        self.playing = Some((state, now));
        Ok(())
    }

    /// zombie.characters.IsoPlayer.checkVehicleContainers
    fn check_vehicle_containers(&mut self, cx: &mut Cx, chr: &Chr) -> Result<(), Fail> {
        let [x, y, _] = super::vehicle::chr_xyz(chr)?;
        let (fx, fy) = (pz_math::fastfloor(x), pz_math::fastfloor(y));
        let min = ((fx - 4) / 8, (fy - 4) / 8);
        let up = |v: i32| f64::from((v + 4) as f32 / 8.0).ceil() as i32;
        let mut now = Vec::new();
        for v in in_chunks(cx, min, (up(fx), up(fy))) {
            let Some(script) = v.script() else {
                continue;
            };
            for (i, part) in script.parts.iter().enumerate() {
                if part.container.is_some()
                    && part.area.is_some()
                    && v.is_in_area(cx, part.area.as_deref(), x, y)
                {
                    now.push((v.clone(), i));
                }
            }
        }
        let mut pairs = now.iter().zip(&self.containers);
        if now.len() != self.containers.len()
            || !pairs.all(|(a, b)| Rc::ptr_eq(&a.0, &b.0) && a.1 == b.1)
        {
            self.containers = now;
            cx.trigger("OnContainerUpdate", &[])?;
        }
        Ok(())
    }
}

/// zombie.characters.IsoPlayer.updateWhileInVehicle, what it does to the vehicle
fn update_while_in_vehicle(cx: &mut Cx, v: &Rc<VehicleObject>) -> Result<(), Fail> {
    if v.get_driver().is_some() {
        v.update_controller(cx)?;
        // aiming a firearm and loading one take the control away: NOT PORTED for a seated player
        return v.update_controls(cx);
    }
    let idle = f64::from(v.need_script()?.engine_idle_speed);
    let speed = v.engine.speed.get();
    if speed > idle {
        let by = f64::from(50.0 * (cx.multiplier() / 0.8));
        v.engine.speed.set(idle.max(speed - by));
    }
    Ok(())
}
