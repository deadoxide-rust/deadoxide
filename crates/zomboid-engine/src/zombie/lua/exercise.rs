//! zombie.characters.BodyDamage.Fitness as the exercise window and its action call it, IsoPlayer.setFitnessSpeed, and
//! the session's side of the fitness state (`characters::exercise`).
use super::client_boot::MenuSession;
use super::exposed_character::owner;
use super::exposed_methods::{npe, ret, ret_float, ret_int, singleton, string_arg, want_args};
use super::exposed_player::IsoPlayerObject;
use super::exposed_xp::add_xp;
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::new_game_player::perk_level;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::characters::body_damage::fitness::{painful_parts, FitnessExercise};
use crate::zombie::characters::exercise::{ExerciseNews, ExerciseRequest};
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::scripting::objects::moodle_type::MoodleType;
use std::rc::Rc;

const FITNESS: &str = "zombie.characters.BodyDamage.Fitness";

/// `GameTime.instance`'s calendar.
pub(super) fn calendar_millis(s: &Rc<JavaStatics>) -> i64 {
    let mut millis = 0;
    super::exposed_game_time::with_game_time(s, |g| millis = g.calendar_millis());
    millis
}

fn moodle(p: &IsoPlayerObject, of: MoodleType) -> i32 {
    let moodles = p.moodles.borrow();
    moodles.as_ref().map_or(0, |m| m.get_moodle_level(of))
}

fn current(p: &IsoPlayerObject) -> Result<(String, FitnessExercise), Fail> {
    let e = p.current_exercise.borrow().clone().ok_or_else(npe)?;
    Ok((e.r#type.clone().ok_or_else(npe)?, e))
}

/// zombie.characters.BodyDamage.Fitness.exerciseRepeat
fn exercise_repeat(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
) -> Result<(), Fail> {
    let (exe, e) = current(p)?;
    let (heavy_load, tired) = (
        moodle(p, MoodleType::HeavyLoad),
        moodle(p, MoodleType::Tired),
    );
    let (fitness_level, strength_level) = (perk_level(p, "Fitness"), perk_level(p, "Strength"));
    {
        let ip = &mut *p.player.borrow_mut();
        ip.fitness.inc_regularity(&exe, fitness_level);
        let cost = ip.fitness.endurance_cost(&exe, e.heavy, heavy_load);
        ip.character.stats.remove(CharacterStat::Endurance, cost);
        ip.fitness.inc_future_stiffness(&exe, &e, tired);
    }
    let (str, fit) = e.experience(strength_level, fitness_level);
    add_xp(s, thread, p, "Strength", str, true, false)?;
    add_xp(s, thread, p, "Fitness", fit, true, false)?;
    let now = calendar_millis(s);
    p.player.borrow_mut().fitness.exe_timer.insert(exe, now);
    Ok(())
}

/// zombie.characters.BodyDamage.Fitness.update
fn update(s: &Rc<JavaStatics>, p: &IsoPlayerObject) {
    let mut minutes = 0;
    super::exposed_game_time::with_game_time(s, |g| minutes = g.get_minutes());
    let now = calendar_millis(s);
    let ip = &mut *p.player.borrow_mut();
    for name in ip.fitness.update(minutes / 10, now) {
        for i in painful_parts(&name) {
            if let Some(part) = ip.character.body_damage.body_parts.get_mut(i) {
                part.set_stiffness(part.stiffness + 2.5);
            }
        }
    }
}

/// `type.split(",")[0]`
fn first(cf: &FrameRef) -> Result<String, Fail> {
    let t = string_arg(cf, 1)?.ok_or_else(npe)?;
    let parts = crate::java::split_char(&t, ',');
    Ok(parts.first().copied().unwrap_or_default().to_string())
}

pub(super) fn is_method(name: &str) -> bool {
    method(name).is_some()
}

pub(super) fn method(name: &str) -> Option<Imp> {
    Some(match name {
        "update" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            update(s, &*owner(cf, FITNESS)?);
            Ok(0)
        },
        "getRegularity" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, exe) = (owner(cf, FITNESS)?, string_arg(cf, 1)?);
            let v = p
                .player
                .borrow()
                .fitness
                .get_regularity(&exe.unwrap_or_default());
            ret_float(cf, v)
        },
        "setCurrentExercise" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, exe) = (owner(cf, FITNESS)?, string_arg(cf, 1)?);
            let e = p
                .exercises
                .borrow()
                .iter()
                .find(|(k, _)| Some(k) == exe.as_ref())
                .cloned();
            *p.current_exercise.borrow_mut() = e.map(|(_, e)| e);
            Ok(0)
        },
        // Fitness.getCurrentExe. FitnessExercise is not exposed to Lua: a script only sees that there is one
        "getCurrentExe" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = owner(cf, FITNESS)?;
            let some = p.current_exercise.borrow().is_some();
            let v = Object::Userdata(Rc::new(super::exposer::JavaObject {
                class: &crate::se::krka::kahlua::vm::object::classes::OBJECT,
                id: "FitnessExercise",
            }));
            ret(cf, if some { v } else { Object::Nil })
        },
        "exerciseRepeat" => |s, thread, cf, n| {
            want_args(n, true, 0)?;
            exercise_repeat(s, thread, &owner(cf, FITNESS)?)?;
            Ok(0)
        },
        "resetValues" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = owner(cf, FITNESS)?;
            let f = &mut p.player.borrow_mut().fitness;
            f.stiffness_inc_map.clear();
            f.stiffness_timer_map.clear();
            f.regularity_map.clear();
            Ok(0)
        },
        "removeStiffnessValue" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, part) = (owner(cf, FITNESS)?, string_arg(cf, 1)?.unwrap_or_default());
            let f = &mut p.player.borrow_mut().fitness;
            f.stiffness_inc_map.remove(&part);
            f.stiffness_timer_map.remove(&part);
            Ok(0)
        },
        "onGoingStiffness" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = owner(cf, FITNESS)?;
            let v = !p
                .player
                .borrow()
                .fitness
                .bodypart_to_inc_stiffness
                .is_empty();
            super::exposed_methods::ret_bool(cf, v)
        },
        "getCurrentExeStiffnessTimer" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, part) = (owner(cf, FITNESS)?, first(cf)?);
            let v = p
                .player
                .borrow()
                .fitness
                .stiffness_timer_map
                .get(&part)
                .copied();
            ret_int(cf, v.unwrap_or(0))
        },
        "getCurrentExeStiffnessInc" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, part) = (owner(cf, FITNESS)?, first(cf)?);
            let v = p
                .player
                .borrow()
                .fitness
                .stiffness_inc_map
                .get(&part)
                .copied();
            ret_float(cf, v.unwrap_or(0.0))
        },
        _ => return None,
    })
}

/// zombie.characters.IsoPlayer.setFitnessSpeed
pub(super) fn set_fitness_speed(p: &IsoPlayerObject) {
    p.actions.clear("FitnessStruggle");
    let level = perk_level(p, "Fitness");
    let tired = moodle(p, MoodleType::Endurance);
    let mut speed = level as f32 / 5.0f32 / 1.1f32 - tired as f32 / 20.0f32;
    if speed > 1.5 {
        speed = 1.5;
    }
    if speed < 0.85 {
        speed = 1.0;
        p.actions.set_bool("FitnessStruggle", true);
    }
    p.actions.set_float("FitnessSpeed", speed);
}

/// zombie.characters.IsoGameCharacter.getCurrentState: the state IsoPlayer.initializeStates gives the root action
/// state's name; null before the first frame in the world. NOT PORTED: the states that no script names (null too).
pub(super) fn current_state(s: &Rc<JavaStatics>, p: &IsoPlayerObject) -> Object {
    let class = match p.root_state.borrow().to_ascii_lowercase().as_str() {
        "idle" => "zombie.ai.states.IdleState",
        "fitness" => "zombie.ai.states.FitnessState",
        "fishing" => "zombie.ai.states.FishingState",
        "climbfence" => "zombie.ai.states.ClimbOverFenceState",
        "climbwall" => "zombie.ai.states.ClimbOverWallState",
        "climbwindow" => "zombie.ai.states.ClimbThroughWindowState",
        "openwindow" => "zombie.ai.states.OpenWindowState",
        "closewindow" => "zombie.ai.states.CloseWindowState",
        "forceopendoorleft" | "forceopendoorright" | "forceopengaragedoor" | "forceopenwindow" => {
            "zombie.ai.states.ForceOpenState"
        }
        _ => return Object::Nil,
    };
    singleton(s, class_named(class))
}

pub(super) fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "setFitnessSpeed" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            set_fitness_speed(&*super::exposed_player::player_receiver(cf)?);
            Ok(0)
        },
        "getCurrentState" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let p = super::exposed_player::player_receiver(cf)?;
            ret(cf, current_state(s, &p))
        },
        // IsoGameCharacter.isCurrentState: the same object
        "isCurrentState" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = super::exposed_player::player_receiver(cf)?;
            let same = matches!((current_state(s, &p), cf.get(1)),
                (Object::Userdata(a), Object::Userdata(b)) if Rc::ptr_eq(&a, &b));
            super::exposed_methods::ret_bool(cf, same)
        },
        // IsoGameCharacter.PlayAnim: empty
        "PlayAnim" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            string_arg(cf, 1)?;
            Ok(0)
        },
        // IsoGameCharacter.updateHandEquips: only a packet
        "updateHandEquips" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            super::exposed_player::player_receiver(cf)?;
            Ok(0)
        },
        // IsoGameCharacter.SetVariable: setVariable(String, String)
        "SetVariable" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let p = super::exposed_player::player_receiver(cf)?;
            let (key, value) = (string_arg(cf, 1)?.ok_or_else(npe)?, string_arg(cf, 2)?);
            p.actions.set_string(&key, &value.unwrap_or_default());
            Ok(0)
        },
        // IsoGameCharacter.ClearVariable: clearVariable(String)
        "ClearVariable" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = super::exposed_player::player_receiver(cf)?;
            p.actions.clear(&string_arg(cf, 1)?.ok_or_else(npe)?);
            Ok(0)
        },
        "setSneaking" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            super::exposed_player::player_receiver(cf)?;
            let v = super::exposed_methods::bool_arg(cf, 1)?;
            s.state
                .world_requests
                .borrow_mut()
                .push(super::exposed_doors::WorldRequest::Sneak(v));
            Ok(0)
        },
        _ => return None,
    })
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.ai.states.IdleState", "instance") => {
            |s, _, cf, _| ret(cf, singleton(s, class_named("zombie.ai.states.IdleState")))
        }
        ("zombie.ai.states.FitnessState", "instance") => |s, _, cf, _| {
            ret(
                cf,
                singleton(s, class_named("zombie.ai.states.FitnessState")),
            )
        },
        ("zombie.ai.states.FishingState", "instance") => |s, _, cf, _| {
            ret(
                cf,
                singleton(s, class_named("zombie.ai.states.FishingState")),
            )
        },
        _ => return None,
    })
}

impl MenuSession {
    /// What this frame's Lua did to the exercise's variables; None when nothing.
    pub fn take_exercise(&self) -> Option<ExerciseRequest> {
        let p = self.world_load.player0.as_ref()?;
        let mut r = p.actions.take_exercise();
        match super::timed_action::hand_models(&self.lm.statics, p) {
            Ok(hands) => r.hands = p.actions.changed_hands(hands),
            Err(e) => eprintln!("the models of the action in hand: {e:?}"),
        }
        match super::timed_action::attached_models(&self.lm.statics, p) {
            Ok(models) => r.attached = p.actions.changed_attached(models),
            Err(e) => eprintln!("the models attached to the body: {e:?}"),
        }
        let sits = |e: &String| e.eq_ignore_ascii_case("EventSitOnFurniture");
        if r.reported.iter().any(sits) {
            match super::sit_furniture::seat(&self.lm.statics, p) {
                Ok(seat) => r.seat = seat,
                Err(e) => eprintln!("the seat to sit on: {e:?}"),
            }
            p.actions.sit_asked.set(20);
        }
        (r != ExerciseRequest::default()).then_some(r)
    }

    /// The simulated player's fitness state in the session: its variables, then each animation event to the first
    /// action (LuaTimedActionNew.OnAnimEvent).
    pub fn follow_exercise(&mut self, news: ExerciseNews) -> Result<(), String> {
        let Some(p) = self.world_load.player0.clone() else {
            return Ok(());
        };
        p.root_state.replace(news.state);
        if news.seat_steps.is_some() {
            let extra = &self.lm.statics.state.player_extra;
            extra.seat_steps.set(news.seat_steps);
        }
        p.actions.follow_exercise(news.set);
        let s = self.lm.statics.clone();
        for (name, parameter) in news.events {
            super::force_open::anim_event(&s, &mut self.lm.thread, &p, &name, &parameter)
                .map_err(|e| format!("ForceOpenState.animEvent {name}: {e:?}"))?;
            super::corpse_drag::anim_event(&s, &mut self.lm.thread, &p, &name, &parameter)
                .map_err(|e| format!("GrapplerLetGo: {e:?}"))?;
            super::timed_action::on_anim_event(&mut self.lm.thread, &p, &name, &parameter)
                .map_err(|e| format!("{name}: {e:?}"))?;
        }
        p.actions.follow_others(news.others);
        p.actions.emote.set(news.emote);
        super::force_open::update(&s, &mut self.lm.thread, &p)
            .map_err(|e| format!("ForceOpenState.execute: {e:?}"))?;
        super::sit_furniture::update(&s, &mut self.lm.thread, &p)
            .map_err(|e| format!("PlayerSitOnFurnitureState.execute: {e:?}"))?;
        if let Some(ms) = news.context_key {
            super::corpse_drag::context_key(&s, &mut self.lm.thread, &p, ms)
                .map_err(|e| format!("OnContextKey: {e:?}"))?;
        }
        super::corpse_drag::update(&mut self.lm.thread, &p)
            .map_err(|e| format!("PlayerDraggingCorpse.execute: {e:?}"))?;
        if news.stop_actions {
            super::timed_action::stop_all_actions(&mut self.lm.thread, &p)
                .map_err(|e| format!("StopAllActionQueue: {e:?}"))?;
        }
        if news.force_stop {
            super::timed_action::force_stop_first(&p).map_err(|e| format!("forceStop: {e:?}"))?;
        }
        Ok(())
    }

    /// Fitness.update of `players[0]`, as IsoPlayer.update calls it.
    pub(super) fn update_fitness(&mut self) {
        if let Some(p) = &self.world_load.player0 {
            update(&self.lm.statics, p);
        }
    }
}
