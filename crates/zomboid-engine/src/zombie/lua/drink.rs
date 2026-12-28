//! zombie.characters.IsoGameCharacter.DrinkFluid and zombie.characters.BodyDamage.JustTookPill over the session's player
//! and items.
use std::rc::Rc;

use super::container_items::{function_object, with_script_and_all};
use super::exposed_methods::npe;
use super::exposed_player::{has_trait, IsoPlayerObject};
use super::exposer::{Fail, JavaStatics};
use super::fluid_container;
use super::item_place::read_item;
use super::item_uses::use_item;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::inventory::inventory_item::ItemType;
use crate::zombie::inventory::item_picker_roll::{script_float, script_str};

/// zombie.characters.IsoGameCharacter.SleepingTablet
fn sleeping_tablet(p: &IsoPlayerObject, delta: f32) {
    let c = &mut p.player.borrow_mut().character;
    c.sleeping_tablet_effect = 6600.0;
    c.sleeping_tablet_delta += delta;
}

/// zombie.characters.IsoGameCharacter.BetaAntiDepress
fn beta_anti_depress(p: &IsoPlayerObject, delta: f32) {
    let c = &mut p.player.borrow_mut().character;
    if c.depress_effect == 0.0 {
        c.depress_first_take_time = 10000.0;
    }
    c.depress_effect = 6600.0;
    let depress = &p.actions.depress_delta;
    depress.set(depress.get() + delta);
}

/// zombie.characters.IsoGameCharacter.BetaBlockers
fn beta_blockers(p: &IsoPlayerObject, delta: f32) {
    let c = &mut p.player.borrow_mut().character;
    c.beta_effect = 6600.0;
    c.beta_delta += delta;
}

/// zombie.characters.IsoGameCharacter.PainMeds
fn pain_meds(p: &IsoPlayerObject, delta: f32) {
    let c = &mut p.player.borrow_mut().character;
    c.pain_effect = 5400.0;
    c.pain_delta += delta;
}

/// The end of zombie.characters.BodyDamage.JustDrankBooze and JustDrankBoozeFluid: alcohol works as every medicine.
pub(super) fn alcohol_as_medicine(p: &IsoPlayerObject, amount: f32) {
    sleeping_tablet(p, 0.02f32 * amount);
    beta_anti_depress(p, 0.4f32 * amount);
    beta_blockers(p, 0.2f32 * amount);
    pain_meds(p, 0.2f32 * amount);
}

/// zombie.characters.BodyDamage.JustDrankBoozeFluid
fn just_drank_booze_fluid(p: &IsoPlayerObject, alcohol: f32) {
    {
        let c = &mut p.player.borrow_mut().character;
        let mut del = 1.0f32;
        del *= alcohol;
        let hunger = c.stats.get(CharacterStat::Hunger);
        if hunger > 0.8f32 {
            del *= 1.1f32;
        } else if hunger > 0.6f32 {
            del *= 1.25f32;
        }
        c.stats.add(
            CharacterStat::Intoxication,
            c.body_damage.drunk_increase_value * del,
        );
    }
    alcohol_as_medicine(p, alcohol);
}

/// zombie.characters.IsoGameCharacter.DrinkFluid(FluidContainer, float, boolean), of the container of `of` (an item or an
/// object of the world); false for an item without one. A FluidConsume never has a food sickness (addFromMultiplied leaves it out), so the
/// original's `effectiveEdibleBuffTimer` is never set here.
pub(super) fn drink_fluid(
    s: &Rc<JavaStatics>,
    p: &Rc<IsoPlayerObject>,
    of: &Rc<dyn Userdata>,
    percentage: f32,
) -> Result<bool, Fail> {
    let Some(mut fluid) = fluid_container::live_of(s, of)? else {
        return Ok(false);
    };
    {
        let all = fluid.properties();
        let n = &mut p.player.borrow_mut().nutrition;
        n.set_calories(n.calories + all.calories * percentage);
        n.set_carbohydrates(n.carbohydrates + all.carbohydrates * percentage);
        n.set_proteins(n.proteins + all.proteins * percentage);
        n.set_lipids(n.lipids + all.lipids * percentage);
    }
    let tainted = fluid.contains("TaintedWater");
    let bleach = fluid.primary_name().ok_or_else(npe)? == "Bleach";
    let consume = fluid.remove(fluid.amount() * percentage);
    fluid_container::store(s, &fluid, of)?;
    {
        let c = &mut p.player.borrow_mut().character;
        c.stats.add(CharacterStat::Thirst, consume.thirst_change);
        c.stats.add(CharacterStat::Hunger, consume.hunger_change);
        c.stats
            .add(CharacterStat::Endurance, consume.endurance_change);
        c.stats.add(CharacterStat::Stress, consume.stress_change);
        c.stats.add(CharacterStat::Fatigue, consume.fatigue_change);
        // the original's boredom takes the unhappiness too
        c.stats.add(CharacterStat::Boredom, consume.unhappy_change);
        c.stats
            .add(CharacterStat::Unhappiness, consume.unhappy_change);
        let timer = c.body_damage.health_from_food_timer + consume.hunger_change.abs() * 13000.0f32;
        c.body_damage.health_from_food_timer = timer as i32 as f32;
    }
    if consume.alcohol > 0.0 {
        just_drank_booze_fluid(p, consume.alcohol);
    }
    let (iron_gut, weak_stomach) = (
        has_trait(p, &["base:irongut"]),
        has_trait(p, &["base:weakstomach"]),
    );
    let c = &mut p.player.borrow_mut().character;
    c.body_damage.pain_reduction += consume.pain_reduction;
    c.body_damage.cold_reduction += consume.flu_reduction;
    let mut poison = consume.poison;
    if tainted {
        poison *= 0.75f32;
    }
    if iron_gut {
        if tainted {
            poison = 0.0;
        } else if !bleach {
            poison /= 2.0f32;
        }
    }
    if weak_stomach {
        poison *= if tainted { 1.2f32 } else { 2.0f32 };
    }
    c.stats.add(CharacterStat::Poison, poison);
    Ok(true)
}

/// zombie.characters.BodyDamage.JustTookPill
pub(super) fn just_took_pill(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    pill: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    // InventoryItem.getFatigueChange and getStressChange, as Item.InstanceItem sets them
    let (fatigue, stress, on_eat) = with_script_and_all(s, pill, |_, script, _| {
        (
            script_float(script, "fatigueChange") / 100.0f32,
            script_float(script, "stressChange") / 100.0f32,
            script_str(script, "onEat").map(str::to_string),
        )
    })?;
    let drunk = p
        .player
        .borrow()
        .character
        .stats
        .get(CharacterStat::Intoxication)
        > 10.0;
    let full_type = read_item(pill, |i| Ok(i.full_type.clone()))?;
    match full_type.rsplit('.').next().unwrap_or_default() {
        "PillsBeta" => beta_blockers(p, if drunk { 0.15f32 } else { 0.3f32 }),
        "PillsAntiDep" => beta_anti_depress(p, if drunk { 0.15f32 } else { 0.3f32 }),
        "PillsSleepingTablets" => {
            sleeping_tablet(p, 0.1f32);
            let now = super::exercise::calendar_millis(s);
            let mut player = p.player.borrow_mut();
            let mut pills = player.sleeping_pills;
            pills.set_taken(pills.taken + 1, &player.character.stats, now);
            player.sleeping_pills = pills;
        }
        "Pills" => pain_meds(p, if drunk { 0.15f32 } else { 0.45f32 }),
        "PillsVitamins" => {
            let fatigue = if drunk { fatigue / 2.0f32 } else { fatigue };
            let stats = &mut p.player.borrow_mut().character.stats;
            stats.add(CharacterStat::Fatigue, fatigue);
        }
        _ => {}
    }
    p.player
        .borrow_mut()
        .character
        .stats
        .add(CharacterStat::Stress, stress);
    if !read_item(pill, |i| Ok(i.item_type == ItemType::Drainable))? {
        // ClassCastException
        return Err(npe());
    }
    if let Some(name) = on_eat {
        if let Some(function) = function_object(s, &name)? {
            let args = [
                Object::Userdata(pill.clone()),
                super::exposed_player::object(p),
            ];
            super::exposed_ui::call_void(thread, &function, &args)?;
        }
    }
    use_item(s, thread, pill)
}
