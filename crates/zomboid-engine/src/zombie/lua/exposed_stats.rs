//! zombie.characters.Stats (a player's `IsoGameCharacter.stats`) and zombie.characters.CharacterStat (the registry
//! constants `CharacterStat.PANIC` and the rest, JavaObjects whose id is the stat's) as Lua values.
use std::rc::Weak;

use super::animals::animal::AnimalStatsObject;
use super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, this,
    type_error, want_args,
};
use super::exposed_player::IsoPlayerObject;
use super::exposer::{class_named, Fail, Imp, JavaObject};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::characters::stats::{Stats, ORDERED_STATS};
use crate::zombie::core::math::pz_math;

const STATS: &str = "zombie.characters.Stats";
const CHARACTER_STAT: &str = "zombie.characters.CharacterStat";

/// A player's Stats as a Lua value (one per player, as the field is one object).
pub struct PlayerStatsObject {
    pub owner: Weak<IsoPlayerObject>,
}

impl Userdata for PlayerStatsObject {
    fn class(&self) -> &'static JavaClass {
        class_named(STATS)
    }
    fn java_to_string(&self) -> String {
        format!("{STATS}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The index in ORDERED_STATS of a CharacterStat argument (null: NullPointerException, as the Map lookup's
/// `stat.getDefaultValue()` would throw).
fn stat_arg(cf: &FrameRef, i: i32) -> Result<usize, Fail> {
    match cf.get(i) {
        Object::Userdata(u) => {
            let o = u
                .as_any()
                .downcast_ref::<JavaObject>()
                .filter(|o| o.class.name == CHARACTER_STAT)
                .ok_or_else(|| type_error(CHARACTER_STAT, &Object::Userdata(u.clone())))?;
            ORDERED_STATS
                .iter()
                .position(|(id, ..)| *id == o.id)
                .ok_or_else(npe)
        }
        Object::Nil => Err(npe()),
        o => Err(type_error(CHARACTER_STAT, &o)),
    }
}

/// Runs `f` on the receiver's player's Stats.
fn with_stats<R>(cf: &FrameRef, f: impl FnOnce(&mut Stats) -> R) -> Result<R, Fail> {
    if let Object::Userdata(u) = cf.get(0) {
        if let Some(o) = u.as_any().downcast_ref::<AnimalStatsObject>() {
            let s = o.statics.upgrade().ok_or_else(npe)?;
            return super::animals::on_animal(&s, o.key, |a| f(&mut a.animal.stats));
        }
    }
    let u = this::<PlayerStatsObject>(cf)?;
    let o = u
        .as_any()
        .downcast_ref::<PlayerStatsObject>()
        .ok_or_else(npe)?;
    let p = o.owner.upgrade().ok_or_else(npe)?;
    let mut player = p.player.borrow_mut();
    Ok(f(&mut player.character.stats))
}

/// zombie.characters.Stats.set: the value through CharacterStat.clamp; true when it changed.
fn set(stats: &mut Stats, i: usize, value: f32) -> bool {
    let (_, min, max, _) = ORDERED_STATS[i];
    let old = stats.values[i];
    let new = pz_math::clamp(value, min, max);
    stats.values[i] = new;
    new != old
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        STATS => stats_method(name),
        CHARACTER_STAT => character_stat_method(name),
        _ => None,
    }
}

fn stats_method(name: &str) -> Option<Imp> {
    Some(match name {
        // Stats.get: `stats.getOrDefault(stat, default)` (every stat is set by load)
        "get" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = stat_arg(cf, 1)?;
            let v = with_stats(cf, |s| s.values[i])?;
            ret_float(cf, v)
        },
        "set" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (i, v) = (stat_arg(cf, 1)?, float_arg(cf, 2)?);
            let changed = with_stats(cf, |s| set(s, i, v))?;
            ret_bool(cf, changed)
        },
        // Stats.add: set(stat, get(stat) + amount)
        "add" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (i, a) = (stat_arg(cf, 1)?, float_arg(cf, 2)?);
            let changed = with_stats(cf, |s| set(s, i, s.values[i] + a))?;
            ret_bool(cf, changed)
        },
        // Stats.remove: add(stat, -amount)
        "remove" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (i, a) = (stat_arg(cf, 1)?, float_arg(cf, 2)?);
            let changed = with_stats(cf, |s| set(s, i, s.values[i] + -a))?;
            ret_bool(cf, changed)
        },
        // Stats.reset: set(stat, stat.getDefaultValue())
        "reset" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = stat_arg(cf, 1)?;
            let changed = with_stats(cf, |s| set(s, i, ORDERED_STATS[i].3))?;
            ret_bool(cf, changed)
        },
        // Stats.isAtMinimum / isAboveMinimum / isAtMaximum: CharacterStat.isAtMinimum (`<= min`) / isAtMaximum (`>= max`)
        "isAtMinimum" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = stat_arg(cf, 1)?;
            let v = with_stats(cf, |s| s.values[i])?;
            ret_bool(cf, v <= ORDERED_STATS[i].1)
        },
        "isAboveMinimum" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = stat_arg(cf, 1)?;
            let v = with_stats(cf, |s| s.values[i])?;
            #[allow(clippy::neg_cmp_op_on_partial_ord)] // Java: !isAtMinimum (NaN is above)
            let above = !(v <= ORDERED_STATS[i].1);
            ret_bool(cf, above)
        },
        "isAtMaximum" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = stat_arg(cf, 1)?;
            let v = with_stats(cf, |s| s.values[i])?;
            ret_bool(cf, v >= ORDERED_STATS[i].2)
        },
        // Stats.getNicotineStress: STRESS.clamp(STRESS + NICOTINE_WITHDRAWAL)
        "getNicotineStress" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let (stress, nicotine) = (index("Stress"), index("NicotineWithdrawal"));
            let (_, min, max, _) = ORDERED_STATS[stress];
            let v = with_stats(cf, |s| {
                pz_math::clamp(s.values[stress] + s.values[nicotine], min, max)
            })?;
            ret_float(cf, v)
        },
        // getNumVisibleZombies / getVisibleZombies: `numVisibleZombies`
        "getNumVisibleZombies" | "getVisibleZombies" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_stats(cf, |s| s.num_visible_zombies)?;
            ret_int(cf, v)
        },
        "setNumVisibleZombies" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            with_stats(cf, |s| s.num_visible_zombies = v)?;
            Ok(0)
        },
        // getNumChasingZombies: `lastNumChasingZombies`
        "getNumChasingZombies" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_stats(cf, |s| s.last_num_chasing_zombies)?;
            ret_int(cf, v)
        },
        "setLastNumberChasingZombies" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            with_stats(cf, |s| s.last_num_chasing_zombies = v)?;
            Ok(0)
        },
        // getNumVeryCloseZombies: `lastVeryCloseZombies`
        "getNumVeryCloseZombies" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_stats(cf, |s| s.last_very_close_zombies)?;
            ret_int(cf, v)
        },
        "getLastEndurance" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_stats(cf, |s| s.last_endurance)?;
            ret_float(cf, v)
        },
        "setLastEndurance" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            with_stats(cf, |s| s.last_endurance = v)?;
            Ok(0)
        },
        "getEnduranceDangerWarning" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, 0.25)
        },
        "getEnduranceWarning" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, 0.5)
        },
        "isEnduranceRecharging" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, false)
        },
        "isTripping" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_stats(cf, |s| s.tripping)?;
            ret_bool(cf, v)
        },
        "setTripping" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            with_stats(cf, |s| s.tripping = v)?;
            Ok(0)
        },
        "getTrippingRotAngle" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_stats(cf, |s| s.tripping_rot_angle)?;
            ret_float(cf, v)
        },
        "setTrippingRotAngle" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            with_stats(cf, |s| s.tripping_rot_angle = v)?;
            Ok(0)
        },
        "addTrippingRotAngle" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            with_stats(cf, |s| s.tripping_rot_angle += v)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn index(id: &str) -> usize {
    ORDERED_STATS
        .iter()
        .position(|(i, ..)| *i == id)
        .unwrap_or_default()
}

/// The receiver's index in ORDERED_STATS.
fn me_stat(cf: &FrameRef) -> Result<usize, Fail> {
    stat_arg(cf, 0)
}

fn character_stat_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getId" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let i = me_stat(cf)?;
            ret_str(cf, Some(ORDERED_STATS[i].0))
        },
        "getMinimumValue" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let i = me_stat(cf)?;
            ret_float(cf, ORDERED_STATS[i].1)
        },
        "getMaximumValue" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let i = me_stat(cf)?;
            ret_float(cf, ORDERED_STATS[i].2)
        },
        "getDefaultValue" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let i = me_stat(cf)?;
            ret_float(cf, ORDERED_STATS[i].3)
        },
        // CharacterStat.clamp: PZMath.clamp(value, min, max)
        "clamp" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = me_stat(cf)?;
            let v = float_arg(cf, 1)?;
            let (_, min, max, _) = ORDERED_STATS[i];
            ret_float(cf, pz_math::clamp(v, min, max))
        },
        "isAtMinimum" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = me_stat(cf)?;
            ret_bool(cf, float_arg(cf, 1)? <= ORDERED_STATS[i].1)
        },
        "isAtMaximum" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = me_stat(cf)?;
            ret_bool(cf, float_arg(cf, 1)? >= ORDERED_STATS[i].2)
        },
        _ => return None,
    })
}

/// IsoGameCharacter.getStats: the player's one Stats object.
pub fn get_stats(cf: &FrameRef, p: &IsoPlayerObject) -> super::exposer::Ret {
    ret(cf, Object::Userdata(p.stats.clone()))
}
