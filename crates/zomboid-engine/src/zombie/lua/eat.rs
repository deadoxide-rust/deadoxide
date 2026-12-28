//! zombie.characters.IsoGameCharacter.Eat and zombie.characters.BodyDamage.JustAteFood over the session's player and
//! items.
//!
//! NOT PORTED: the `weight` field a partly eaten food of custom weight gets is not kept.
use std::rc::Rc;

use super::container_items::{function_object, with_script_and_all};
use super::drink::alcohol_as_medicine;
use super::exposed_inventory_item::{item_arg, item_name, write_item};
use super::exposed_methods::{float_arg, npe, want_args};
use super::exposed_player::{has_trait, IsoPlayerObject};
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::{item_of, read_item};
use super::item_state::{
    boredom_change, endurance_change, hunger_change, stress_change, thirst_change, unhappy_change,
};
use super::item_uses::use_item;
use super::timed_action::character_arg;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::inventory::item_picker_roll::{
    has_tag, script_bool, script_float, script_int, script_str,
};
use crate::zombie::inventory::types::food::FoodSave;

/// What Eat and JustAteFood read of the food, before they change it (they read it again between the stats, which do
/// not change it).
struct Meal {
    food: FoodSave,
    hunger: f32,
    thirst: f32,
    endurance: f32,
    stress: f32,
    boredom: f32,
    unhappy: f32,
    alcoholic: bool,
    low_alcohol: bool,
    egg: bool,
    reduce_infection_power: f32,
    on_eat: Option<String>,
    bleach: bool,
}

/// InventoryItem.getReduceInfectionPower, of a Food
fn reduce_infection_power(f: &FoodSave, power: f32) -> f32 {
    let part = |by: f32| ((power / by) as i32) as f32;
    if f.burnt {
        part(3.0f32)
    } else if f.age >= f.off_age as f32 && f.age < f.off_age_max as f32 {
        part(1.3f32)
    } else if f.age >= f.off_age_max as f32 {
        part(2.2f32)
    } else if f.cooked {
        power * 1.3f32
    } else {
        power
    }
}

fn meal(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<Option<Meal>, Fail> {
    with_script_and_all(s, item, |i, script, _| {
        let ItemKind::Food(f) = &i.kind else {
            return Ok(None);
        };
        Ok(Some(Meal {
            hunger: hunger_change(f),
            thirst: thirst_change(f),
            endurance: endurance_change(f),
            stress: stress_change(i)?,
            boredom: boredom_change(i, script)?,
            unhappy: unhappy_change(i, script)?,
            alcoholic: script_bool(script, "alcoholic"),
            low_alcohol: has_tag(script, "base:lowalcohol"),
            egg: has_tag(script, "base:egg"),
            reduce_infection_power: reduce_infection_power(
                f,
                script_float(script, "reduceInfectionPower"),
            ),
            on_eat: script_str(script, "onEat").map(str::to_string),
            bleach: i.full_type.ends_with(".Bleach"),
            food: (**f).clone(),
        }))
    })?
}

/// zombie.characters.IsoGameCharacter.Eat(InventoryItem, float, boolean): false for what is not a Food.
pub(super) fn eat(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    item: &Rc<dyn Userdata>,
    percentage: f32,
    use_utensil: bool,
) -> Result<bool, Fail> {
    let Some(m) = meal(s, item)? else {
        return Ok(false);
    };
    let f = &m.food;
    let mut percentage = percentage.clamp(0.0, 1.0);
    if f.base_hunger != 0.0 && f.hung_change != 0.0 {
        percentage = (f.base_hunger * percentage / f.hung_change).clamp(0.0, 1.0);
    }
    if f.hung_change < 0.0 && f.hung_change * (1.0 - percentage) > -0.01 {
        percentage = 1.0;
    }
    if f.hung_change == 0.0 && m.thirst < 0.0 && m.thirst * (1.0 - percentage) > -0.01 {
        percentage = 1.0;
    }

    let (iron_gut, weak_stomach) = (
        has_trait(p, &["base:irongut"]),
        has_trait(p, &["base:weakstomach"]),
    );
    {
        let mut player = p.player.borrow_mut();
        let stats = &mut player.character.stats;
        stats.add(CharacterStat::Thirst, m.thirst * percentage);
        stats.add(CharacterStat::Hunger, m.hunger * percentage);
        stats.add(CharacterStat::Endurance, m.endurance * percentage);
        stats.add(CharacterStat::Stress, m.stress * percentage);
        stats.add(CharacterStat::Fatigue, f.fatigue_change * percentage);
        let nutrition = &mut player.nutrition;
        let part = |v: f32| {
            if f.burnt {
                v * percentage / 5.0f32
            } else {
                v * percentage
            }
        };
        nutrition.set_calories(nutrition.calories + part(f.calories));
        nutrition.set_carbohydrates(nutrition.carbohydrates + part(f.carbohydrates));
        nutrition.set_proteins(nutrition.proteins + part(f.proteins));
        nutrition.set_lipids(nutrition.lipids + part(f.lipids));
        let c = &mut player.character;
        c.body_damage.pain_reduction += f.pain_reduction * percentage;
        c.body_damage.cold_reduction += f.flu_reduction as f32 * percentage;
        let sickness = f.get_food_sickness_change();
        if c.stats.get(CharacterStat::FoodSickness) > CharacterStat::FoodSickness.minimum()
            && sickness < 0
            && p.actions.edible_buff_timer.get() <= 0.0
        {
            let less = sickness.abs() as f32 * percentage;
            c.stats.remove(CharacterStat::FoodSickness, less);
            c.stats.remove(CharacterStat::Poison, less);
            let (low, high) = if iron_gut {
                (80.0, 150.0)
            } else if weak_stomach {
                (200.0, 280.0)
            } else {
                (120.0, 230.0)
            };
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let timer = client.rand_standard.borrow_mut().next_float(low, high);
            p.actions.edible_buff_timer.set(timer);
        }
    }
    just_ate_food(
        s,
        p,
        item,
        &m,
        percentage,
        use_utensil,
        (iron_gut, weak_stomach),
    )?;

    if let Some(name) = &m.on_eat {
        if let Some(function) = function_object(s, name)? {
            let args = [
                Object::Userdata(item.clone()),
                super::exposed_player::object(p),
                Object::Number(f64::from(percentage)),
            ];
            super::exposed_ui::call_void(thread, &function, &args)?;
        }
    }

    // read again: the OnEat function may have changed the food
    let at = item_of(item)?.place();
    let mut finished = percentage == 1.0;
    write_item(&at, |i| {
        let ItemKind::Food(f) = &mut i.kind else {
            return;
        };
        if !finished {
            let (hung, thirst) = (f.hung_change, thirst_change(f));
            f.multiply_food_values(1.0 - percentage);
            finished = hung == 0.0 && thirst < 0.0 && thirst_change(f) > -0.01;
        }
        if finished {
            f.hung_change = 0.0;
        }
    })?;
    if finished {
        use_item(s, thread, item)?;
    }
    Ok(true)
}

/// InventoryItem.getFoodSicknessChange, of a Food or as Item.InstanceItem sets it
fn food_sickness_change(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<i32, Fail> {
    with_script_and_all(s, item, |i, script, _| match &i.kind {
        ItemKind::Food(f) => f.get_food_sickness_change(),
        _ => script_int(script, "foodSicknessChange"),
    })
}

/// zombie.scripting.logic.RecipeCodeOnEat. NOT PORTED: a cough's voice, words and the noise it makes in the world (IsoGameCharacter.triggerCough).
pub(super) fn on_eat_method(name: &str) -> Option<Imp> {
    Some(match name {
        "consumeNicotine" => |s, _, cf, n| {
            if n != 2 {
                want_args(n, false, 3)?;
            }
            let (item, p) = (item_arg(cf, 0)?, character_arg(cf, 1)?);
            let percent = if n > 2 { float_arg(cf, 2)? } else { 1.0 };
            let sickness = food_sickness_change(s, &item)?;
            let (stress, cough) = with_script_and_all(s, &item, |i, script, _| {
                let stress = match &i.kind {
                    ItemKind::Food(_) => stress_change(i)?,
                    _ => script_float(script, "stressChange") / 100.0f32,
                };
                let cough = [
                    script_int(script, "inverseCoughProbability"),
                    script_int(script, "inverseCoughProbabilitySmoker"),
                ];
                Ok::<_, Fail>((stress, cough))
            })??;
            let smoker = has_trait(&p, &["base:smoker"]);
            {
                let mut player = p.player.borrow_mut();
                let c = &mut player.character;
                if smoker {
                    c.stats.add(CharacterStat::Unhappiness, stress * percent);
                    c.stats.add(CharacterStat::Stress, stress * percent);
                    let most = CharacterStat::NicotineWithdrawal.maximum();
                    c.stats
                        .remove(CharacterStat::NicotineWithdrawal, most * percent);
                    let left = c.stats.get(CharacterStat::NicotineWithdrawal) / most;
                    c.time_since_last_smoke = left.clamp(0.0, 10.0);
                } else {
                    c.stats
                        .add(CharacterStat::FoodSickness, sickness as f32 * percent);
                }
                c.stats.add(CharacterStat::Hunger, -0.03f32);
            }
            let cough = cough[usize::from(smoker)];
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            if cough > 0 && client.rand_standard.borrow_mut().next_bool(cough) {
                p.actions.set_string("Ext", "Cough");
            }
            Ok(0)
        },
        "consumeCorrectionFluid" => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let (item, p) = (item_arg(cf, 0)?, character_arg(cf, 1)?);
            let sickness = food_sickness_change(s, &item)?;
            let stats = &mut p.player.borrow_mut().character.stats;
            stats.remove(CharacterStat::Unhappiness, 5.0);
            stats.remove(CharacterStat::Boredom, 5.0);
            stats.add(CharacterStat::FoodSickness, sickness as f32);
            Ok(0)
        },
        "consumeRatPoison" => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let (item, p) = (item_arg(cf, 0)?, character_arg(cf, 1)?);
            let sickness = food_sickness_change(s, &item)?;
            let stats = &mut p.player.borrow_mut().character.stats;
            stats.set(CharacterStat::Poison, CharacterStat::Poison.maximum());
            stats.set(CharacterStat::Thirst, CharacterStat::Thirst.maximum());
            stats.add(CharacterStat::FoodSickness, sickness as f32);
            Ok(0)
        },
        "consumeWildFoodGeneric" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let (item, p) = (item_arg(cf, 0)?, character_arg(cf, 1)?);
            let percent = float_arg(cf, 2)?;
            let poison = meal(s, &item)?.ok_or_else(npe)?.food.poison_power;
            if poison > 0 {
                let mut player = p.player.borrow_mut();
                let stats = &mut player.character.stats;
                stats.add(CharacterStat::FoodSickness, 50.0f32 * percent);
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.characters.BodyDamage.JustAteFood(Food, float, boolean). A Food of a save is never tainted (`isTainted` is
/// not saved), and the session taints none. A tutorial's exception is NOT PORTED.
fn just_ate_food(
    s: &Rc<JavaStatics>,
    p: &Rc<IsoPlayerObject>,
    item: &Rc<dyn Userdata>,
    m: &Meal,
    percentage: f32,
    use_utensil: bool,
    (iron_gut, weak_stomach): (bool, bool),
) -> Result<(), Fail> {
    let f = &m.food;
    let beer = m.alcoholic
        && read_item(item, |i| item_name(s, i))?
            .to_lowercase()
            .contains("beer");
    let mut player = p.player.borrow_mut();
    let c = &mut player.character;
    let infected = c.body_damage.is_infected;
    if f.poison_power > 0 {
        let mut power = f.poison_power as f32 * percentage;
        if iron_gut && !m.bleach {
            power /= 2.0f32;
        }
        if weak_stomach {
            power *= 2.0f32;
        }
        c.stats.add(CharacterStat::Poison, power);
        c.stats.add(
            CharacterStat::Pain,
            f.poison_power as f32 * percentage / 6.0f32,
        );
    }
    if m.reduce_infection_power > 0.0 {
        c.reduce_infection_power = m.reduce_infection_power;
    }
    // an eating utensil improves a good change and weakens a bad one
    let modifier = |change: f32| match use_utensil {
        true if change * percentage < 0.0 => 1.25f32,
        true => 0.75f32,
        false => 1.0f32,
    };
    c.stats.add(
        CharacterStat::Boredom,
        m.boredom * percentage * modifier(m.boredom),
    );
    c.stats.add(
        CharacterStat::Unhappiness,
        m.unhappy * percentage * modifier(m.unhappy),
    );
    if m.alcoholic {
        // BodyDamage.JustDrankBooze
        let mut percentage = percentage;
        if f.base_hunger != 0.0 {
            percentage = f.hung_change * percentage / f.base_hunger * 2.0f32;
        }
        let mut del = percentage;
        if beer || m.low_alcohol {
            del *= 0.25f32;
        }
        let hunger = c.stats.get(CharacterStat::Hunger);
        if hunger > 0.8f32 {
            del *= 1.25f32;
        } else if hunger > 0.6f32 {
            del *= 1.1f32;
        }
        c.stats.add(
            CharacterStat::Intoxication,
            c.body_damage.drunk_increase_value * del,
        );
        drop(player);
        alcohol_as_medicine(p, percentage);
        player = p.player.borrow_mut();
    }
    let c = &mut player.character;
    if c.stats.is_at_minimum(CharacterStat::Hunger) {
        let hunger_change = m.hunger.abs() * percentage;
        // getHealthFromFoodTimeByHunger() is 13000; a cooked food counts twice
        for _ in 0..if f.cooked { 2 } else { 1 } {
            let timer = c.body_damage.health_from_food_timer + hunger_change * 13000.0f32;
            c.body_damage.health_from_food_timer = timer as i32 as f32;
        }
        if c.body_damage.health_from_food_timer > 11000.0 {
            c.body_damage.health_from_food_timer = 11000.0;
        }
    }
    if !f.cooked && f.dangerous_uncooked {
        c.body_damage.health_from_food_timer = 0.0;
        let mut chance = if m.egg { 5 } else { 75 };
        if iron_gut {
            chance = if m.egg { 0 } else { chance / 2 };
        }
        if weak_stomach {
            chance *= 2;
        }
        if chance > 0 && !infected && !f.burnt {
            c.stats.add(CharacterStat::Poison, 15.0f32 * percentage);
        }
    }
    if f.age >= f.off_age_max as f32 {
        let mut offness = f.age - f.off_age_max as f32;
        if offness == 0.0 {
            offness = 1.0;
        }
        if offness > 5.0 {
            offness = 5.0;
        }
        let mut chance = if f.off_age_max > f.off_age {
            (offness / (f.off_age_max - f.off_age) as f32 * 100.0f32) as i32
        } else {
            100
        };
        if iron_gut {
            chance /= 2;
        }
        if weak_stomach {
            chance *= 2;
        }
        if !infected {
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let sick = client.rand_standard.borrow_mut().next(100) < chance;
            let power = if sick { 5.0f32 } else { 2.0f32 };
            c.stats.add(
                CharacterStat::Poison,
                power * (f.hung_change * 10.0f32).abs() * percentage,
            );
        }
    }
    Ok(())
}
