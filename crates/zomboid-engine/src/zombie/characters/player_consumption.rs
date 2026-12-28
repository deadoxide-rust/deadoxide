//! Scoped single-player IsoGameCharacter.Eat / BodyDamage.JustAteFood for
//! unequipped, carried, shelf-stable simple Food. No fluid-container, Lua
//! OnEat, replacement factory, spoilage, medicine or alcohol side effects.
//! The caller owns the awake/alive local-player and timed-action eligibility,
//! and runs the regular moodle/body update after consumption.
use super::{
    body_damage::{body_damage::BodyDamage, nutrition::Nutrition},
    stats::{CharacterStat, Stats},
};
use crate::zombie::inventory::runtime::item::Kind;
use crate::zombie::inventory::{
    inventory_item::ItemType,
    item_picker_roll::{script_bool, script_float, script_str},
    runtime::{ContainerId, ItemId, World},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConsumptionOutcome {
    /// Actual fraction of the *remaining* food used by Eat (the requested
    /// fraction is of base hunger when the food has a base hunger).
    pub fraction: f32,
    pub removed: bool,
}

fn unsupported(reason: &str) -> String {
    format!("not ported: food consumption {reason}")
}

/// Validate the entire admitted path without mutation or RNG draws. The
/// root is the caller's unequipped local inventory, not a nearby container.
pub fn can_consume_food(
    world: &World<'_>,
    root: ContainerId,
    item: ItemId,
    portion: f32,
) -> Result<(), String> {
    if !portion.is_finite() || portion <= 0.0 || portion > 1.0 {
        return Err(unsupported("portion outside (0,1]"));
    }
    let container = world
        .containers
        .get(root)
        .ok_or_else(|| unsupported("missing root container"))?;
    let it = world
        .items
        .get(item)
        .ok_or_else(|| unsupported("missing item"))?;
    if container.type_name != "none"
        || it.container != Some(root)
        || container.items.iter().filter(|&&id| id == item).count() != 1
    {
        return Err(unsupported("not in local root inventory"));
    }
    validate_food_item(world, item)
}

/// Item-only eligibility for the same scope, independent of ownership.
/// Usable by the inventory import, transfer and UI projection before the
/// item is carried. Does not imply the player can eat a nearby item yet.
pub fn validate_food_item(world: &World<'_>, item: ItemId) -> Result<(), String> {
    let it = world
        .items
        .get(item)
        .ok_or_else(|| unsupported("missing item"))?;
    let Kind::Food(food) = &it.kind else {
        return Err(unsupported("not Food"));
    };
    if it.item_type != ItemType::Food
        || it.module != "Base"
        || it.attached_slot >= 0
        || it.attached_to_model.is_some()
        || it.attached_slot_type.is_some()
        || it.zombie_infected
        || it.broken
        || it.is_wet
        || it.activated
        || it.ammo_item.is_some()
        || it.current_ammo_count != 0
        || !it.extra_items.is_empty()
        || it.custom_weight
        || it.replace_on_use.is_some()
        || it.replace_on_use_full_type.is_some()
    {
        return Err(unsupported(
            "special item state, custom weight or replacement",
        ));
    }
    let script = world
        .scripts
        .manager
        .items
        .get(it.script)
        .ok_or_else(|| unsupported("missing script"))?;
    if script.full_name() != it.full_type
        || !script.components.is_empty()
        || !script_bool(script, "disappearOnUse")
        || script_bool(script, "alcoholic")
        || script_bool(script, "cantEat")
        || script_str(script, "openingRecipe").is_some()
        || script_str(script, "luaCreate").is_some()
        || script_str(script, "customContextMenu").is_some()
        || script_str(script, "onEat").is_some()
        || script
            .unported
            .iter()
            .any(|(k, _)| k == "requireinhandorinventory")
        || script_float(script, "reduceInfectionPower") != 0.0
        || script
            .unported
            .iter()
            .any(|(k, v)| k == "useonconsume" && !v.is_empty())
    {
        return Err(unsupported("script effects or non-disappearing item"));
    }
    if it.off_age != 1_000_000_000
        || it.off_age_max != 1_000_000_000
        || !it.age.is_finite()
        || it.age < 0.0
        || !world.food_is_fresh(item)
        || world.food_is_rotten(item)
        || it.cooked
        || it.burnt
        || it.is_cookable
        || food.rotten
        || food.frozen
        || food.freezing_time != 0.0
        || food.heat != 1.0
        || food.cooked_in_microwave
        || food.good_hot
        || food.bad_cold
        || script_bool(script, "removeUnhappinessWhenCooked")
        || food.is_spice
        || food.is_tainted
        || food.poison
        || food.poison_power != 0
        || food.dangerous_uncooked
        || food.on_eat.is_some()
        || food.on_cooked.is_some()
        || food.replace_on_rotten.is_some()
        || food.replace_on_cooked.is_some()
        || food.herbalist_type.is_some()
        || food.spices.is_some()
        || food.milk_qty != 0
        || food.milk_type.is_some()
        || food.food_sickness_change != 0
        || it.food_sickness_change != 0
        || food.flu_reduction != 0
        || food.pain_reduction != 0.0
    {
        return Err(unsupported("non-shelf-stable or special food effects"));
    }
    // Do not admit empty foods, positive hunger, or malformed partial saves.
    if ![
        food.base_hunger,
        food.hung_change,
        food.thirst_change,
        food.end_change,
        food.calories,
        food.carbohydrates,
        food.proteins,
        food.lipids,
        it.boredom_change,
        it.unhappy_change,
        it.stress_change,
        it.fatigue_change,
        it.weight,
        it.actual_weight,
        world.actual_weight(item),
    ]
    .iter()
    .all(|v| v.is_finite())
        || food.base_hunger > 0.0
        || food.hung_change > 0.0
        || food.hung_change < food.base_hunger
        || (food.base_hunger < 0.0 && food.hung_change == 0.0)
        || (food.base_hunger == 0.0
            && (food.hung_change != 0.0 || food.thirst_change >= 0.0 || it.uses != 1))
    {
        return Err(unsupported("empty or invalid food values"));
    }
    Ok(())
}

/// The live Lua eating action can select a spoon or fork for these EatType
/// values, which would invoke Eat(..., true). The core API explicitly ports
/// Eat(..., false), so direct calls can still consume such simple foods.
/// The current UI only schedules actions for the unconditional no-utensil
/// branch; do not misreport the item as inedible in Java's game-state getters.
pub fn validate_food_action_item(world: &World<'_>, item: ItemId) -> Result<(), String> {
    validate_food_item(world, item)?;
    let script = world.scripts.item(world.items[item].script);
    if matches!(
        script_str(script, "eatType"),
        Some("Can" | "Candrink" | "2hand" | "Plate" | "2handbowl")
    ) {
        return Err(unsupported("utensil-dependent eating action"));
    }
    Ok(())
}

/// IsoGameCharacter.Eat(info, percentage, false), for the admitted ordinary
/// Food branch. All possible unsupported paths fail before stats, nutrition,
/// food or ownership mutation. Use existing virtual Food getters and setters
/// to retain Java's float arithmetic and the actual remaining-item weight.
pub fn consume_food(
    world: &mut World<'_>,
    root: ContainerId,
    item: ItemId,
    stats: &mut Stats,
    nutrition: &mut Nutrition,
    body: &mut BodyDamage,
    portion: f32,
) -> Result<ConsumptionOutcome, String> {
    can_consume_food(world, root, item, portion)?;
    let it = &world.items[item];
    let Kind::Food(food) = &it.kind else {
        unreachable!()
    };
    // Eat clamps the original requested amount and divides the original
    // base hunger portion by the *remaining* raw hunger, not the adjusted
    // getHungerChange value (which is a separate getter).
    let hung = food.hung_change;
    let thirst = world.food_thirst_change(item);
    let mut percentage = portion.clamp(0.0, 1.0);
    if food.base_hunger != 0.0 && hung != 0.0 {
        percentage = (food.base_hunger * percentage / hung).clamp(0.0, 1.0);
    }
    if hung < 0.0 && hung * (1.0 - percentage) > -0.01 {
        percentage = 1.0;
    }
    if hung == 0.0 && thirst < 0.0 && thirst * (1.0 - percentage) > -0.01 {
        percentage = 1.0;
    }

    let hunger = world.food_hunger_change(item);
    stats.add(CharacterStat::Thirst, thirst * percentage);
    stats.add(CharacterStat::Hunger, hunger * percentage);
    stats.add(
        CharacterStat::Endurance,
        world.food_endurance_change(item) * percentage,
    );
    stats.add(
        CharacterStat::Stress,
        world.food_stress_change(item) * percentage,
    );
    stats.add(CharacterStat::Fatigue, it.fatigue_change * percentage);
    nutrition.set_calories(nutrition.calories + food.calories * percentage);
    nutrition.set_carbohydrates(nutrition.carbohydrates + food.carbohydrates * percentage);
    nutrition.set_proteins(nutrition.proteins + food.proteins * percentage);
    nutrition.set_lipids(nutrition.lipids + food.lipids * percentage);
    body.pain_reduction += food.pain_reduction * percentage;
    body.cold_reduction += food.flu_reduction as f32 * percentage;

    // BodyDamage.JustAteFood: no utensil, poison, medicine or booze.
    stats.add(
        CharacterStat::Boredom,
        world.food_boredom_change(item) * percentage * 1.0,
    );
    stats.add(
        CharacterStat::Unhappiness,
        world.food_unhappy_change(item) * percentage * 1.0,
    );
    if stats.is_at_minimum(CharacterStat::Hunger) {
        let hunger_change = hunger.abs() * percentage;
        // getHealthFromFoodTimeByHunger() returns 13000.0F. The integer
        // conversion occurs before capping, even for a fractional timer.
        body.health_from_food_timer =
            (body.health_from_food_timer + hunger_change * 13000.0) as i32 as f32;
        if body.health_from_food_timer > 11000.0 {
            body.health_from_food_timer = 11000.0;
        }
    }

    // Original Eat full and tiny thirst-only remainder paths call UseAndSync.
    // The latter's direct list removal is NOT ItemContainer.Remove (that
    // would call Food.OnBeforeRemoveFromContainer and update age).
    let remove = if percentage == 1.0 {
        true
    } else {
        world.multiply_food_values(item, 1.0 - percentage);
        hung == 0.0 && thirst < 0.0 && world.food_thirst_change(item) > -0.01
    };
    if remove {
        let Kind::Food(food) = &mut world.items[item].kind else {
            unreachable!()
        };
        food.hung_change = 0.0;
        // InventoryItem.Use(false,false,false) invokes the virtual setter.
        // For a hunger-based Food already set to zero, Java computes 0/0
        // during consumeHunger; detached object's food fields become NaN.
        // Preserve this source behavior and the arena identity rather than
        // replacing or recycling it. getCurrentUses casts NaN to zero.
        let uses = world.current_uses(item) - 1;
        world.set_current_uses_virtual(item, uses);
        debug_assert!(world.current_uses(item) <= 0);
        world.containers[root].items.retain(|&id| id != item);
        world.items[item].container = None;
    }
    Ok(ConsumptionOutcome {
        fraction: percentage,
        removed: remove,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::{
        inventory::runtime::{LiveItem, Scripts},
        sandbox_options::SandboxOptions,
        scripting::{
            item::{Item, Value},
            script_manager::ScriptManager,
        },
    };

    fn fixture(hunger: f32, thirst: f32) -> ScriptManager {
        let mut script = Item::new("Base", "TestFood");
        script
            .unported
            .push(("itemtype".into(), "base:food".into()));
        for (field, value) in [
            ("hungerChange", hunger),
            ("thirstChange", thirst),
            ("calories", 400.0),
            ("carbohydrates", 20.0),
            ("proteins", 8.0),
            ("lipids", 12.0),
            ("unhappyChange", -8.0),
        ] {
            script.set(field, Value::F32(value));
        }
        script.set("displayName", Value::Str(Some("Test food".into())));
        let mut manager = ScriptManager::default();
        manager.items.push(script);
        manager
    }

    fn world<'a>(scripts: &'a Scripts<'a>) -> World<'a> {
        let mut w = World::new(scripts, SandboxOptions::new(), 0.3, 1);
        let root = w.new_container("none", 50);
        let mut food = LiveItem::instance(0, scripts.item(0), ItemType::Food).unwrap();
        food.container = Some(root);
        w.items.push(food);
        w.containers[root].items.push(0);
        w
    }

    #[test]
    fn base_hunger_portions_and_full_use() {
        let manager = fixture(-20.0, -10.0);
        let scripts = Scripts::new(&manager);
        let mut w = world(&scripts);
        let mut stats = Stats::default();
        stats.set(CharacterStat::Hunger, 0.2);
        stats.set(CharacterStat::Thirst, 0.5);
        stats.set(CharacterStat::Unhappiness, 20.0);
        let mut body = BodyDamage::new(true);
        let mut nutrition = Nutrition::new();
        let half = consume_food(&mut w, 0, 0, &mut stats, &mut nutrition, &mut body, 0.5).unwrap();
        assert_eq!(
            half,
            ConsumptionOutcome {
                fraction: 0.5,
                removed: false
            }
        );
        assert_eq!(w.food_hunger_change(0), -0.1);
        assert_eq!(stats.get(CharacterStat::Hunger), 0.1);
        assert_eq!(nutrition.calories, 1000.0);
        assert_eq!(body.health_from_food_timer, 0.0);
        let next = consume_food(&mut w, 0, 0, &mut stats, &mut nutrition, &mut body, 0.25).unwrap();
        assert_eq!(next.fraction, 0.5); // one quarter of base, half of remainder
        assert_eq!(w.food_hunger_change(0), -0.05);
        let last = consume_food(&mut w, 0, 0, &mut stats, &mut nutrition, &mut body, 0.25).unwrap();
        assert!(last.removed);
        assert!(w.containers[0].items.is_empty());
        assert_eq!(w.items[0].container, None);
        assert!(w.food_hunger_change(0).is_nan()); // original Use after hungChange=0
        assert_eq!(stats.get(CharacterStat::Hunger), 0.0);
        assert_eq!(nutrition.calories, 1200.0);
        assert_eq!(body.health_from_food_timer, 650.0);
    }

    #[test]
    fn thirst_only_small_remainder_is_consumed() {
        let manager = fixture(0.0, -1.5);
        let scripts = Scripts::new(&manager);
        let mut w = world(&scripts);
        let mut stats = Stats::default();
        stats.set(CharacterStat::Thirst, 0.5);
        let mut nutrition = Nutrition::new();
        let mut body = BodyDamage::new(true);
        let out = consume_food(&mut w, 0, 0, &mut stats, &mut nutrition, &mut body, 0.5).unwrap();
        assert_eq!(
            out,
            ConsumptionOutcome {
                fraction: 1.0,
                removed: true
            }
        );
        assert_eq!(stats.get(CharacterStat::Thirst), 0.5f32 - 0.015f32);
        assert_eq!(w.items[0].uses, 0);
        assert_eq!(nutrition.calories, 1200.0);
    }

    #[test]
    fn rejection_does_not_mutate_player_or_item() {
        let manager = fixture(-20.0, -10.0);
        let scripts = Scripts::new(&manager);
        let mut w = world(&scripts);
        let mut stats = Stats::default();
        stats.set(CharacterStat::Hunger, 0.5);
        let mut nutrition = Nutrition::new();
        let before = nutrition;
        let mut body = BodyDamage::new(true);
        w.items[0].replace_on_use = Some("Empty".into());
        assert!(consume_food(&mut w, 0, 0, &mut stats, &mut nutrition, &mut body, 1.0).is_err());
        assert_eq!(stats.get(CharacterStat::Hunger), 0.5);
        assert_eq!(nutrition, before);
        assert_eq!(body.health_from_food_timer, 0.0);
        assert_eq!(w.food_hunger_change(0), -0.2);
        assert_eq!(w.containers[0].items, vec![0]);
    }

    #[test]
    fn interrupted_action_fraction_and_zero_rejection() {
        let manager = fixture(-20.0, -10.0);
        let scripts = Scripts::new(&manager);
        let mut w = world(&scripts);
        let mut stats = Stats::default();
        let mut nutrition = Nutrition::new();
        let mut body = BodyDamage::new(true);
        assert!(can_consume_food(&w, 0, 0, 0.0).is_err());
        assert!(can_consume_food(&w, 0, 0, f32::NAN).is_err());
        assert!(can_consume_food(&w, 0, 0, 1.01).is_err());
        // Original Lua serverStop multiplies progress by requested portion
        // after rounding progress > .95; Eat receives the resulting fraction.
        let out = consume_food(&mut w, 0, 0, &mut stats, &mut nutrition, &mut body, 0.125).unwrap();
        assert_eq!(
            out,
            ConsumptionOutcome {
                fraction: 0.125,
                removed: false
            }
        );
        assert_eq!(w.food_hunger_change(0), -0.2f32 * 0.875);
        assert_eq!(nutrition.calories, 850.0);
    }

    #[test]
    fn utensil_dependent_script_is_valid_for_explicit_eat_without_utensil() {
        let mut manager = fixture(-25.0, 0.0);
        manager.items[0].set("eatType", Value::Str(Some("Candrink".into())));
        let scripts = Scripts::new(&manager);
        let mut w = world(&scripts);
        assert!(validate_food_action_item(&w, 0).is_err());
        assert!(can_consume_food(&w, 0, 0, 0.5).is_ok());
        let mut stats = Stats::default();
        stats.set(CharacterStat::Unhappiness, 20.0);
        let mut nutrition = Nutrition::new();
        let mut body = BodyDamage::new(true);
        consume_food(&mut w, 0, 0, &mut stats, &mut nutrition, &mut body, 0.5).unwrap();
        assert_eq!(stats.get(CharacterStat::Unhappiness), 16.0);
    }
}
