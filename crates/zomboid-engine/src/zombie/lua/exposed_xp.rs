//! zombie.characters.IsoGameCharacter.XP's `AddXP` on the session's player, with IsoGameCharacter.LoseLevel, and
//! LuaManager.GlobalObject's `addXp`, `addXpNoMultiplier` and `addXpMultiplier` (outside a multiplayer game).
use super::exposed_character::{owner, total_xp_for_level};
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, sandbox_options_instance,
    want_args,
};
use super::exposed_player::{
    has_trait, object, player_inventory_weight, player_receiver, IsoPlayerObject,
};
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::new_game_player::{
    add_text, client, coloured, highlight, level_event, level_halo, level_perk, perk_arg,
    perk_field, perk_level, shared, PERKS,
};
use super::timed_action::character_arg;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::characters::iso_game_character::XpMultiplier;
use crate::zombie::characters::player_runtime::XpNews;
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::sandbox_options::{double_to_string, Value};
use std::rc::Rc;

/// XP.isSkillExcludedFromSpeedReduction
fn excluded_from_speed_reduction(perk: &str) -> bool {
    matches!(perk, "Sprinting" | "Fitness" | "Strength")
}

/// XP.isSkillExcludedFromSpeedIncrease
fn excluded_from_speed_increase(perk: &str) -> bool {
    matches!(perk, "Fitness" | "Strength")
}

/// zombie.characters.BodyDamage.Nutrition.canAddFitnessXp, with characterHaveWeightTrouble
fn can_add_fitness_xp(p: &IsoPlayerObject) -> bool {
    let trouble = ["emaciated", "obese", "very underweight", "overweight"];
    let level = perk_level(p, "Fitness");
    if level >= 9 && has_trait(p, &trouble) {
        return false;
    }
    level < 6 || !has_trait(p, &trouble[..3])
}

/// The factor `doXPBoost` puts on the amount: the descriptor's boost of the perk, then the traits.
fn boost(p: &IsoPlayerObject, perk: &str, parent: &str) -> Result<f32, Fail> {
    let mut m = 1.0f32;
    let mut done = false;
    {
        let player = p.player.borrow();
        let desc = player.character.descriptor.as_ref().ok_or_else(npe)?;
        for (key, value) in &desc.xp_boosts {
            if key != perk {
                continue;
            }
            done = true;
            if *value == 0 && !excluded_from_speed_reduction(key) {
                m *= 0.25;
            } else if *value == 1 && key == "Sprinting" {
                m *= 1.25;
            } else if *value == 1 {
                m *= 1.0;
            } else if *value == 2 && !excluded_from_speed_increase(key) {
                m *= 1.33;
            } else if *value >= 3 && !excluded_from_speed_increase(key) {
                m *= 1.66;
            }
        }
    }
    if !done && !excluded_from_speed_reduction(perk) {
        m = 0.25;
    }
    if has_trait(p, &["fastlearner"]) && !excluded_from_speed_increase(perk) {
        m *= 1.3;
    }
    if has_trait(p, &["slowlearner"]) && !excluded_from_speed_reduction(perk) {
        m *= 0.7;
    }
    let fight = [
        "SmallBlade",
        "LongBlade",
        "SmallBlunt",
        "Spear",
        "Blunt",
        "Axe",
        "Aiming",
    ];
    if has_trait(p, &["pacifist"]) && fight.contains(&perk) {
        m *= 0.75;
    }
    if has_trait(p, &["crafty"]) && parent == "Crafting" {
        m *= 1.3;
    }
    Ok(m)
}

/// SandboxOptions.multipliersConfig: the global multiplier, or the perk's own as `Float.parseFloat` reads its text
fn sandbox_multiplier(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    perk: &str,
) -> Result<f32, Fail> {
    let options = sandbox_options_instance(s, thread)?;
    let options = options.0.borrow();
    let double = |name: &str| match options.get(name) {
        Some(Value::Double(v)) => Ok(*v),
        _ => Err(npe()),
    };
    if options.get("MultiplierConfig.GlobalToggle") == Some(&Value::Boolean(true)) {
        return Ok(double("MultiplierConfig.Global")? as f32);
    }
    let v = double(&format!("MultiplierConfig.{perk}"))?;
    double_to_string(v).parse().map_err(|_| npe())
}

/// zombie.characters.IsoPlayer.playGainExperienceLevelSound: DummyCharacterSoundEmitter.playSoundImpl's
/// `Rand.Next(Long.MAX_VALUE)`, unless the sound plays already
fn play_gain_experience_level_sound(s: &Rc<JavaStatics>, p: &IsoPlayerObject) -> Result<(), Fail> {
    const NAME: &str = "GainExperienceLevel";
    if p.actions.sounds.borrow().values().any(|f| f == NAME) {
        return Ok(());
    }
    let id = client(s)?.rand_standard.borrow_mut().next_long(i64::MAX);
    p.actions.sounds.borrow_mut().insert(id, NAME.into());
    Ok(())
}

/// zombie.characters.IsoGameCharacter.LoseLevel
fn lose_level(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    perk: &str,
) -> Result<(), Fail> {
    let level = {
        let mut player = p.player.borrow_mut();
        let list = &mut player.character.xp.perk_list;
        match list.iter_mut().find(|(id, _)| id == perk) {
            Some((_, level)) => {
                *level = (*level - 1).max(0);
                *level
            }
            None => 0,
        }
    };
    level_event(s, thread, p, perk, level, false)
}

/// zombie.characters.IsoGameCharacter.PerkInfo: `perkList` has one per perk, so the level is read from there.
struct PerkInfoObject(Rc<IsoPlayerObject>, &'static str);
const PERK_INFO: &str = "zombie.characters.IsoGameCharacter$PerkInfo";
super::crafting::java_class!(PerkInfoObject, PERK_INFO);

pub(super) fn perk_info_method(class: &str, name: &str) -> Option<Imp> {
    if class != PERK_INFO || name != "getLevel" {
        return None;
    }
    Some(|_, _, cf, n| {
        want_args(n, true, 0)?;
        let Object::Userdata(u) = cf.get(0) else {
            return Err(npe());
        };
        let i = (u.as_any().downcast_ref::<PerkInfoObject>()).ok_or_else(npe)?;
        ret_int(cf, perk_level(&i.0, i.1))
    })
}

pub(super) fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "LoseLevel" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            lose_level(s, t, &player_receiver(cf)?, perk_arg(cf, 1)?)?;
            Ok(0)
        },
        "LevelPerk" => |s, t, cf, n| {
            if n == 3 {
                bool_arg(cf, 2)?;
            } else {
                want_args(n, true, 1)?;
            }
            level_perk(s, t, &player_receiver(cf)?, perk_arg(cf, 1)?)?;
            Ok(0)
        },
        // null for a perk that never had a level
        "getPerkInfo" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, perk) = (player_receiver(cf)?, perk_arg(cf, 1)?);
            let known = (p.player.borrow().character.xp.perk_list.iter()).any(|(id, _)| id == perk);
            let info = known.then(|| Object::Userdata(Rc::new(PerkInfoObject(p, perk))));
            ret(cf, info.unwrap_or(Object::Nil))
        },
        "getInventoryWeight" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let w = player_inventory_weight(s, &*player_receiver(cf)?)?;
            ret_float(cf, w)
        },
        // IsoPlayer.isRandXp: at most one draw every `checkInterval` milliseconds for each perk
        "isRandXp" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let p = player_receiver(cf)?;
            let (interval, chance) = (int_arg(cf, 1)?, float_arg(cf, 2)?);
            let perk = perk_arg(cf, 3)?;
            let now = s.platform.current_time_millis.get();
            let mut times = p.next_rand_xp_check_times.borrow_mut();
            if now <= times.get(perk).copied().unwrap_or(0) {
                return ret_bool(cf, false);
            }
            times.insert(perk, now + i64::from(interval));
            // GlobalObject.ZombRand of a positive number
            let max = f64::from(1.0f32 / chance) as i64;
            let v = client(s)?.rand_lua.borrow_mut().next_long(max);
            ret_bool(cf, v == 0)
        },
        _ => return None,
    })
}

/// What XP.AddXP does besides the experience, for the experience the simulated player got outside the session (a
/// fight, a reload, sneaking): the levels' texts, sounds and events, then the event "AddXP".
pub(super) fn follow_xp(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    news: &[XpNews],
) -> Result<(), Fail> {
    let last = news.last().map_or(0, |n| n.number);
    // a new character counts from 1 again
    let heard = p.xp_news.replace(last);
    let heard = if last < heard { 0 } else { heard };
    for n in news.iter().filter(|n| n.number > heard) {
        for level in n.levels.0 + 1..=n.levels.1 {
            level_halo(s, p, n.perk)?;
            level_event(s, thread, p, n.perk, level, true)?;
            if !matches!(n.perk, "Strength" | "Fitness") || level != 10 {
                play_gain_experience_level_sound(s, p)?;
            }
        }
        let args = [
            object(p),
            s.field(PERKS, perk_field(n.perk)),
            Object::Number(f64::from(n.amount)),
        ];
        trigger(s, thread, "AddXP", &args)?;
    }
    Ok(())
}

/// zombie.characters.IsoPlayer.updateInternal1 from checkActionGroup to the event OnPlayerMove: walking ends the fast
/// forward and tells the Lua (its experience for running, aiming and carrying), an exhausted player at rest gains
/// fitness now and then. DIFFERENT: isCurrentActionPathfinding is the path alone.
pub(super) fn update_moving(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
) -> Result<(), Fail> {
    let (just_moved, has_path) = p.just_moved.get();
    let endurance = || {
        let player = p.player.borrow();
        player.character.stats.get(CharacterStat::Endurance)
    };
    if just_moved && !has_path {
        let speed = super::exposed_ui::ui_manager(s)
            .borrow()
            .speed
            .current_speed;
        if speed > 1 {
            super::exposed_game_time::set_current_game_speed(s, 1);
        }
    } else if endurance() < 0.25 {
        let mut inv = 1.0;
        super::exposed_game_time::with_game_time(s, |g| inv = g.get_inv_multiplier());
        let bound = (300.0f32 * inv) as i32;
        let v = client(s)?.rand_standard.borrow_mut().next(bound);
        if v == 0 {
            add_xp(s, thread, p, "Fitness", 1.0, true, false)?;
        }
    }
    if just_moved {
        trigger(s, thread, "OnPlayerMove", &[object(p)])?;
    }
    Ok(())
}

fn trigger(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    event: &str,
    args: &[Object],
) -> Result<(), Fail> {
    let env = s.env.upgrade().ok_or_else(npe)?;
    let done = s.events.trigger_event(event, &env, thread, args);
    done.map(drop).map_err(Fail::Lua)
}

/// zombie.characters.IsoGameCharacter.XP.AddXP(Perk, float, boolean callLua, boolean doXPBoost, boolean remote,
/// boolean haloText): `callLua` and `remote` are not read.
pub fn add_xp(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    perk: &str,
    mut amount: f32,
    do_xp_boost: bool,
    halo_text: bool,
) -> Result<(), Fail> {
    if p.player.borrow().character.asleep {
        return Ok(());
    }
    let client = client(s)?;
    let info = (shared(&client)?.perks.perk_list.iter())
        .find(|k| k.id == perk)
        .ok_or_else(npe)?;
    if perk == "Fitness" && !can_add_fitness_xp(p) {
        return Ok(());
    }
    if perk == "Strength" {
        let proteins = p.player.borrow().nutrition.proteins;
        if proteins > 50.0 && proteins < 300.0 {
            amount *= 1.5;
        }
        if proteins < -300.0 {
            amount *= 0.7;
        }
    }
    let xp_of = || {
        let player = p.player.borrow();
        player.character.xp.xp_map.get(perk).copied().unwrap_or(0.0)
    };
    let old_xp = xp_of();
    let max_xp = total_xp_for_level(Some(info), 10);
    if amount >= 0.0 && old_xp >= max_xp {
        return Ok(());
    }
    if do_xp_boost {
        amount *= boost(p, perk, info.parent)?;
        let multiplier = {
            let player = p.player.borrow();
            let m = player.character.xp.xp_map_multiplier.get(perk);
            m.map_or(0.0, |m| m.multiplier)
        };
        if multiplier > 1.0 {
            amount *= multiplier;
        }
        amount *= sandbox_multiplier(s, thread, perk)?;
    }
    let mut new_xp = old_xp + amount;
    if new_xp < 0.0 {
        new_xp = 0.0;
        amount = -old_xp;
    }
    if new_xp > max_xp {
        new_xp = max_xp;
        amount = max_xp - old_xp;
    }
    {
        let mut player = p.player.borrow_mut();
        let xp = &mut player.character.xp;
        xp.xp_map.insert(perk.to_string(), new_xp);
        if let Some(m) = xp.xp_map_multiplier.get(perk) {
            let xp_min = total_xp_for_level(Some(info), m.min_level - 1);
            let xp_max = total_xp_for_level(Some(info), m.max_level);
            if old_xp >= xp_min && new_xp < xp_min || old_xp < xp_max && new_xp >= xp_max {
                xp.xp_map_multiplier.remove(perk);
            }
        }
    }
    let threshold = |more: i32| total_xp_for_level(Some(info), perk_level(p, perk) + more);
    let mut next = threshold(1);
    while old_xp < next && new_xp >= next {
        level_perk(s, thread, p, perk)?;
        if !matches!(perk, "Strength" | "Fitness") || perk_level(p, perk) != 10 {
            play_gain_experience_level_sound(s, p)?;
        }
        if perk_level(p, perk) >= 10 {
            break;
        }
        next = threshold(1);
    }
    let mut this = threshold(0);
    while old_xp >= this && new_xp < this {
        lose_level(s, thread, p, perk)?;
        if perk_level(p, perk) >= 10 {
            break;
        }
        this = threshold(0);
    }
    if perk == "Fitness" {
        let v = perk_level(p, perk) as f32 / 5.0 - 1.0;
        let mut player = p.player.borrow_mut();
        player.character.stats.set(CharacterStat::Fitness, v);
    }
    if halo_text && xp_of() > old_xp {
        let award = crate::java::math_round_f32((new_xp - old_xp) * 10.0) as f32 / 10.0;
        if award > 0.0 {
            let name = super::exposed_methods::translator_get_text(s, &info.name, &[])?;
            let award = crate::java::float_to_string(award);
            let text = coloured(&format!("{name} XP: {award}"), highlight(s, true));
            add_text(s, p, &text, "[br/]");
        }
    }
    let args = [
        object(p),
        s.field(PERKS, perk_field(perk)),
        Object::Number(f64::from(amount)),
    ];
    trigger(s, thread, "AddXP", &args)
}

/// XP.addXpMultiplier
fn add_xp_multiplier(
    p: &IsoPlayerObject,
    perk: &str,
    multiplier: f32,
    min_level: i32,
    max_level: i32,
) {
    let m = XpMultiplier {
        multiplier,
        min_level,
        max_level,
    };
    let mut player = p.player.borrow_mut();
    let map = &mut player.character.xp.xp_map_multiplier;
    map.insert(perk.to_string(), m);
}

pub fn xp_method(name: &str) -> Option<Imp> {
    const XP: &str = super::exposed_body::XP;
    Some(match name {
        // XP.AddXP(Perk, float[, noMultiplier[, haloText]]) and (Perk, float, callLua, doXPBoost, remote[, haloText])
        "AddXP" => |s, t, cf, n| {
            let p = owner(cf, XP)?;
            let (perk, amount) = (perk_arg(cf, 1)?, float_arg(cf, 2)?);
            let (boost, halo) = match n {
                4 => (!bool_arg(cf, 3)?, false),
                5 => (!bool_arg(cf, 3)?, bool_arg(cf, 4)?),
                6 => (bool_arg(cf, 4)?, false),
                7 => (bool_arg(cf, 4)?, bool_arg(cf, 6)?),
                _ => {
                    want_args(n, true, 2)?;
                    (true, false)
                }
            };
            add_xp(s, t, &p, perk, amount, boost, halo)?;
            Ok(0)
        },
        "AddXPHaloText" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let p = owner(cf, XP)?;
            let (perk, amount) = (perk_arg(cf, 1)?, float_arg(cf, 2)?);
            add_xp(s, t, &p, perk, amount, true, true)?;
            Ok(0)
        },
        // XP.AddXPNoMultiplier: AddXP without the perk's book multiplier, put back afterwards
        "AddXPNoMultiplier" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let p = owner(cf, XP)?;
            let (perk, amount) = (perk_arg(cf, 1)?, float_arg(cf, 2)?);
            let take = |p: &IsoPlayerObject| {
                let mut player = p.player.borrow_mut();
                player.character.xp.xp_map_multiplier.remove(perk)
            };
            let multiplier = take(&p);
            let done = add_xp(s, t, &p, perk, amount, true, false);
            if let Some(m) = multiplier {
                let mut player = p.player.borrow_mut();
                let map = &mut player.character.xp.xp_map_multiplier;
                map.insert(perk.to_string(), m);
            }
            done?;
            Ok(0)
        },
        "addXpMultiplier" => |_, _, cf, n| {
            want_args(n, true, 4)?;
            let p = owner(cf, XP)?;
            let (perk, multiplier) = (perk_arg(cf, 1)?, float_arg(cf, 2)?);
            add_xp_multiplier(&p, perk, multiplier, int_arg(cf, 3)?, int_arg(cf, 4)?);
            Ok(0)
        },
        _ => return None,
    })
}

/// addXp and addXpNoMultiplier. `player.isExistInTheWorld()`: the session's player stands on its square.
fn global_add_xp(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
    boost: bool,
) -> Ret {
    want_args(n, false, 3)?;
    let p = character_arg(cf, 0)?;
    let (perk, amount) = (perk_arg(cf, 1)?, float_arg(cf, 2)?);
    add_xp(s, t, &p, perk, amount, boost, false)?;
    Ok(0)
}

pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        "addXp" => |s, t, cf, n| global_add_xp(s, t, cf, n, true),
        "addXpNoMultiplier" => |s, t, cf, n| global_add_xp(s, t, cf, n, false),
        "addXpMultiplier" => |_, _, cf, n| {
            want_args(n, false, 5)?;
            let p = character_arg(cf, 0)?;
            let (perk, multiplier) = (perk_arg(cf, 1)?, float_arg(cf, 2)?);
            add_xp_multiplier(&p, perk, multiplier, int_arg(cf, 3)?, int_arg(cf, 4)?);
            Ok(0)
        },
        // sendItemStats: a server only
        "sendItemStats" => |_, _, _, n| {
            want_args(n, false, 1)?;
            Ok(0)
        },
        // syncBodyPart, syncPlayerStats: a server only
        "syncBodyPart" | "syncPlayerStats" => |_, _, _, n| {
            want_args(n, false, 2)?;
            Ok(0)
        },
        _ => return None,
    })
}
