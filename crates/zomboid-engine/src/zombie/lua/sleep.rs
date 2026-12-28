//! The player asleep and at rest, as the bed's menu (ISWorldObjectContextMenu.onSleep, ISSleepDialog, ISSitOnGround) and
//! IsoPlayer.processWakingUp use them. The session has the clock, so falling asleep and waking up are decided here; the
//! simulated player takes `SleepState` over and sleeps (`characters::live_body`), and may ask to be woken (`force_wake_up`).
//!
//! NOT PORTED: sleeping in a vehicle, and sitting on furniture: its path always fails, and
//! the game's own Lua then sits the player on the ground beside the bed.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::exposed_game_time::{with_climate, with_game_time};
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_str, string_arg, want_args,
};
use super::exposed_player::{player_receiver, with_tables, IsoPlayerObject, MapObjectObject};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::item_place::not_ported;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::ai::sadistic_ai_director::sleeping_event::{
    self as event, FallAsleep, SleepingEventData,
};
use crate::zombie::audio::music_status::WakeState;
use crate::zombie::characters::body_damage::body_part_type::NECK;
use crate::zombie::characters::live_body::SleepState;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::scripting::objects::moodle_type::MoodleType;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

const EVENT: &str = "zombie.ai.sadisticAIDirector.SleepingEvent";

/// The IsoGameCharacter / IsoPlayer fields of sleeping and resting that a save does not hold
#[derive(Default)]
pub struct SleepFields {
    /// IsoPlayer.asleepTime
    asleep_time: Cell<f32>,
    /// IsoGameCharacter.bed
    bed: RefCell<Option<Rc<dyn Userdata>>>,
    /// IsoGameCharacter.sleepingEventData
    data: RefCell<SleepingEventData>,
    /// bedType, timeOfSleep, delayToActuallySleep, isResting, forceWakeUp: the simulated player's, as of this frame
    pub(super) state: RefCell<SleepState>,
}

pub(super) fn has_trait(p: &IsoPlayerObject, name: &str) -> bool {
    ResourceLocation::of(name).is_ok_and(|t| p.player.borrow().character.traits.get(&t))
}

/// zombie.iso.IsoObject.isTent
fn is_tent(s: &JavaStatics, bed: &Rc<dyn Userdata>) -> Result<bool, Fail> {
    let o = bed.as_any().downcast_ref::<MapObjectObject>();
    let o = o.ok_or_else(npe)?;
    let name = o.with(s, |o, _| {
        let saved = o.save.as_ref().and_then(|v| v.name.clone());
        Ok(saved.or_else(|| o.name.clone()))
    })?;
    let custom = o.property(s, "CustomName")?;
    let any = |v: Option<String>| {
        v.is_some_and(|v| {
            ["Tent", "Shelter", "tent", "shelter"]
                .iter()
                .any(|w| v.contains(w))
        })
    };
    Ok(any(custom) || any(name))
}

/// zombie.ai.sadisticAIDirector.SleepingEvent.isExposedToPrecipitation of a player on foot
fn is_exposed(s: &JavaStatics, p: &IsoPlayerObject) -> Result<bool, Fail> {
    let Some(at) = p.current.borrow().as_ref().map(|q| (q.x, q.y, q.z)) else {
        return Ok(false);
    };
    let sheltered = with_tables(s, |g, _| {
        let q = g.get_grid_square(at.0, at.1, at.2);
        Ok(q.is_none_or(|q| super::exposed_doors::room_index(q).is_some() || q.have_roof))
    })?;
    Ok(!sheltered && !p.sleep.state.borrow().bed_is_tent)
}

/// zombie.ai.sadisticAIDirector.SleepingEvent.setPlayerFallAsleep
fn fall_asleep(
    s: &Rc<JavaStatics>,
    p: &IsoPlayerObject,
    sleeping_time: i32,
    nightmare: bool,
) -> Result<(), Fail> {
    let raining = with_climate(s, |c| c.is_raining()).map_err(super::exposed_ui::box_fail)?;
    let mut time = (0.0, 0.0);
    with_game_time(s, |g| time = (g.time_of_day, g.get_world_age_hours()));
    let level = |m: MoodleType| {
        let moodles = p.moodles.borrow();
        moodles.as_ref().map_or(0, |all| all.get_moodle_level(m))
    };
    let bed_type = p.sleep.state.borrow().bed_type.clone();
    let chr = FallAsleep {
        insomniac: has_trait(p, "Insomniac"),
        night_owl: has_trait(p, "NightOwl"),
        desensitized: has_trait(p, "Desensitized"),
        pain: level(MoodleType::Pain),
        stress: level(MoodleType::Stress),
        bed_type: &bed_type,
        sleeping_tablet_effect: p.player.borrow().character.sleeping_tablet_effect,
        time_of_day: time.0,
        world_age_hours: time.1,
        raining,
        exposed: is_exposed(s, p)?,
    };
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let (time_of_sleep, delay) = event::set_player_fall_asleep(
        &mut p.sleep.data.borrow_mut(),
        &chr,
        sleeping_time,
        nightmare,
        &mut client.rand_standard.borrow_mut(),
    );
    let mut state = p.sleep.state.borrow_mut();
    state.time_of_sleep = time_of_sleep;
    state.delay_to_actually_sleep = delay;
    Ok(())
}

impl MenuSession {
    /// The players' part of zombie.GameTime.update: `asleepTime` and SleepingEvent.update.
    pub(super) fn sleep_step(&mut self, time: f32) {
        let Some(p) = self.world_load.player0.clone() else {
            return;
        };
        if !p.player.borrow().character.asleep {
            p.sleep.asleep_time.set(0.0);
            return;
        }
        let asleep_time = p.sleep.asleep_time.get() + time;
        p.sleep.asleep_time.set(asleep_time);
        let woken = event::update(
            &mut p.sleep.data.borrow_mut(),
            &mut p.player.borrow_mut().character.stats,
            asleep_time,
        );
        if let Some(why) = woken {
            // WorldSoundManager.addSound(chr, ..., 6, 1): the noise of the fright
            let at = {
                let ip = p.player.borrow();
                let m = &ip.character.moving;
                [m.x, m.y, m.z].map(crate::zombie::core::math::pz_math::fastfloor)
            };
            self.lm.statics.state.vehicles.add_world_sound(at, 6, 1);
            self.set_music_wake_state(match why {
                event::Woken::Zombies => WakeState::WakeZombies,
                event::Woken::Nightmare => WakeState::WakeNightmare,
            });
            self.wake_up(&p);
        }
        let s = self.lm.statics.clone();
        let raining = with_climate(&s, |c| c.is_raining()).unwrap_or(false);
        let exposed = is_exposed(&s, &p).unwrap_or(false);
        let mut hours = 0.0;
        with_game_time(&s, |g| hours = g.get_world_age_hours());
        event::update_rain(&mut p.sleep.data.borrow_mut(), raining, exposed, hours);
    }

    /// zombie.characters.IsoPlayer.processWakingUp of the one player, in single player; nothing while awake. The dead
    /// are not updated.
    pub(super) fn process_waking_up(&mut self) {
        let Some(p) = self.world_load.player0.clone() else {
            return;
        };
        if !p.player.borrow().character.asleep || super::ingame_time::is_dead(&p) {
            return;
        }
        let time = self.game_time();
        let wakes = event::is_waking_up(
            &mut p.player.borrow_mut().character.force_wake_up_time,
            time.time_of_day,
            time.last_time_of_day,
            p.sleep.asleep_time.get(),
            p.sleep.state.borrow().force_wake_up,
        );
        if wakes {
            p.sleep.state.borrow_mut().force_wake_up = false;
            self.set_music_wake_state(WakeState::WakeNormal);
            self.wake_up(&p);
        }
    }

    /// zombie.SoundManager.setMusicWakeState of the one player, still asleep
    fn set_music_wake_state(&self, state: WakeState) {
        if let Some(h) = self.audio() {
            (h.ambience.borrow_mut().music.wake).set_state(Some(true), state);
        }
    }

    /// zombie.ai.sadisticAIDirector.SleepingEvent.wakeUp of the local player in single player
    fn wake_up(&mut self, p: &Rc<IsoPlayerObject>) {
        let s = self.lm.statics.clone();
        let fast = p.sleep.data.borrow().fast_wakeup;
        let fps = s.state.performance_settings.borrow().lock_fps;
        {
            let mut ui = super::exposed_ui::ui_manager(&s).borrow_mut();
            let fade = &mut ui.fades.player_fade_info[0];
            fade.fade_before_ui = true;
            // UIManager.FadeIn(double, double): `(int) seconds`, so 0.5 is no fade
            fade.fade((if fast { 0.5f64 } else { 2.0 }) as i32, false, fps);
        }
        let all_asleep = self.all_players_asleep();
        if all_asleep {
            if let Err(e) = super::exposed_speed_controls::normal_speed(&s) {
                self.ingame_errors.insert(format!("{e:?}"));
            }
        }
        {
            let ip = &mut *p.player.borrow_mut();
            ip.character.last_hour_sleeped = ip.hours_survived as i32;
            ip.character.force_wake_up_time = -1.0;
            ip.character.asleep = false;
        }
        // GameWindow.save(true); the world scene has the player and the chunks, so it saves after this frame
        s.state
            .save_requested
            .set(s.state.save_requested.get() | all_asleep);
        let Some(client) = s.state.client.borrow().clone() else {
            return;
        };
        let c = &mut p.player.borrow_mut().character;
        event::wake_up(
            &mut p.sleep.data.borrow_mut(),
            &p.sleep.state.borrow().bed_type,
            &mut c.stats,
            &mut c.body_damage.body_parts[NECK],
            &mut client.rand_standard.borrow_mut(),
        );
    }
}

pub(super) fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // LuaManager.GlobalObject.getSleepingEvent: `SleepingEvent.instance`
        "getSleepingEvent" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, super::exposed_methods::singleton(s, class_named(EVENT)))
        },
        // LuaManager.GlobalObject.save(doCharacter): `GameWindow.save(doCharacter)`, after this frame
        "save" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            if !bool_arg(cf, 0)? {
                return Err(not_ported("GameWindow.save(false)"));
            }
            s.state.save_requested.set(true);
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.iso.areas.IsoBuilding.forceAwake: IsoGameCharacter.forceAwake of the players in it (the session has no
/// other characters).
/// shortcut: a player in one of its rooms, not on any square of the def's rectangle and floors 0 to 4; the session
/// keeps no def rectangle
pub(super) fn wake_in_building(s: &Rc<JavaStatics>, building: usize) -> Result<(), Fail> {
    let players = s.state.iso_players.borrow().clone();
    for o in players.iter().flatten() {
        let Object::Userdata(u) = o else { continue };
        let Some(p) = u.as_any().downcast_ref::<IsoPlayerObject>() else {
            continue;
        };
        let at = {
            let ip = p.player.borrow();
            let m = &ip.character.moving;
            (m.x.floor() as i32, m.y.floor() as i32, m.z.floor() as i32)
        };
        if super::generator::square_building(s, at)?.2 == Some(building)
            && p.player.borrow().character.asleep
        {
            p.sleep.state.borrow_mut().force_wake_up = true;
        }
    }
    Ok(())
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // IsoPlayer.allPlayersAsleep: every living one, and at least one
        ("zombie.characters.IsoPlayer", "allPlayersAsleep") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let players = s.state.iso_players.borrow().clone();
            let (mut count, mut asleep) = (0, 0);
            for o in players.iter().flatten() {
                let Object::Userdata(u) = o else { continue };
                let Some(p) = u.as_any().downcast_ref::<IsoPlayerObject>() else {
                    continue;
                };
                if !super::ingame_time::is_dead(p) {
                    count += 1;
                    asleep += i32::from(p.player.borrow().character.asleep);
                }
            }
            ret_bool(cf, count > 0 && count == asleep)
        },
        _ => return None,
    })
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        "zombie.characters.IsoPlayer" => player_method(name),
        EVENT => event_method(name),
        _ => None,
    }
}

fn event_method(name: &str) -> Option<Imp> {
    Some(match name {
        "setPlayerFallAsleep" => |s, _, cf, n| {
            if n != 3 {
                want_args(n, true, 4)?;
            }
            let p = player_arg(cf, 1)?;
            let p = p.as_any().downcast_ref().ok_or_else(npe)?;
            if n > 3 && bool_arg(cf, 3)? {
                return Err(not_ported("SleepingEvent: the zombies that break in"));
            }
            let nightmare = n > 3 && bool_arg(cf, 4)?;
            fall_asleep(s, p, int_arg(cf, 2)?, nightmare)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn player_arg(
    cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
    i: i32,
) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(i) {
        Object::Userdata(u) if u.as_any().is::<IsoPlayerObject>() => Ok(u),
        _ => Err(npe()),
    }
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "setAsleep" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            player_receiver(cf)?.player.borrow_mut().character.asleep = v;
            Ok(0)
        },
        "getAsleepTime" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player_receiver(cf)?.sleep.asleep_time.get();
            ret_float(cf, v)
        },
        "setAsleepTime" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            player_receiver(cf)?.sleep.asleep_time.set(v);
            Ok(0)
        },
        "getForceWakeUpTime" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let v = p.player.borrow().character.force_wake_up_time;
            ret_float(cf, v)
        },
        "setForceWakeUpTime" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            let p = player_receiver(cf)?;
            p.player.borrow_mut().character.force_wake_up_time = v;
            Ok(0)
        },
        // IsoGameCharacter.forceAwake: `if (isAsleep()) forceWakeUp = true`
        "forceAwake" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            if p.player.borrow().character.asleep {
                p.sleep.state.borrow_mut().force_wake_up = true;
            }
            Ok(0)
        },
        "getBed" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player_receiver(cf)?.sleep.bed.borrow().clone();
            ret(cf, v.map_or(Object::Nil, Object::Userdata))
        },
        "setBed" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = player_receiver(cf)?;
            let bed = match cf.get(1) {
                Object::Userdata(u) => Some(u),
                _ => None,
            };
            let tent = bed.as_ref().map_or(Ok(false), |b| is_tent(s, b))?;
            p.sleep.state.borrow_mut().bed_is_tent = tent;
            *p.sleep.bed.borrow_mut() = bed;
            Ok(0)
        },
        "getBedType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player_receiver(cf)?.sleep.state.borrow().bed_type.clone();
            ret_str(cf, Some(&v))
        },
        "setBedType" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            // null: the original throws at the next getBedType().contains
            let v = string_arg(cf, 1)?.ok_or_else(npe)?;
            player_receiver(cf)?.sleep.state.borrow_mut().bed_type = v;
            Ok(0)
        },
        "setTimeOfSleep" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            player_receiver(cf)?.sleep.state.borrow_mut().time_of_sleep = v;
            Ok(0)
        },
        "setDelayToSleep" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            let p = player_receiver(cf)?;
            p.sleep.state.borrow_mut().delay_to_actually_sleep = v;
            Ok(0)
        },
        "isResting" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player_receiver(cf)?.sleep.state.borrow().resting;
            ret_bool(cf, v)
        },
        "setIsResting" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            player_receiver(cf)?.sleep.state.borrow_mut().resting = v;
            Ok(0)
        },
        "setLastHourSleeped" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            let p = player_receiver(cf)?;
            p.player.borrow_mut().character.last_hour_sleeped = v;
            Ok(0)
        },
        // IsoGameCharacter.getCurrentActionContextStateName: the root state of the simulated player's action context
        "getCurrentActionContextStateName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player_receiver(cf)?.root_state.borrow().clone();
            ret_str(cf, Some(&v))
        },
        _ => return None,
    })
}
