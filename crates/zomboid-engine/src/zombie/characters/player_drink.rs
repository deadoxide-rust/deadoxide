//! Scoped single-player IsoGameCharacter.DrinkFluid with a single clean water type.
//! The caller handles local player action eligibility, movement and timing.
use super::{
    body_damage::{body_damage::BodyDamage, nutrition::Nutrition},
    stats::{CharacterStat, Stats},
};
use crate::zombie::inventory::runtime::{ContainerId, FluidConsume, FluidType, ItemId, World};

fn unsupported(reason: &str) -> String {
    format!("not ported: player drinking {reason}")
}

/// Manual UI eligibility; a negative Java residue is not a drinkable amount
/// in the menu, even though the original autoDrink still selects it.
pub fn validate_water_item(world: &World<'_>, item: ItemId) -> Result<(), String> {
    validate_drink_fluid_item(world, item)?;
    if world.items[item]
        .fluid
        .as_ref()
        .is_some_and(|f| f.raw_amount() <= 0.0)
    {
        return Err(unsupported("no positive fluid amount"));
    }
    Ok(())
}

/// DrinkFluid uses getPrimaryFluid, which returns the retained instance for
/// any nonzero cached amount, including a negative residue.
fn validate_drink_fluid_item(world: &World<'_>, item: ItemId) -> Result<(), String> {
    let it = world
        .items
        .get(item)
        .ok_or_else(|| unsupported("missing item"))?;
    let fluid = it
        .fluid
        .as_ref()
        .ok_or_else(|| unsupported("no FluidContainer"))?;
    if !matches!(
        fluid.fluid_type(),
        Some(FluidType::Water | FluidType::CarbonatedWater)
    ) || fluid.is_empty()
    {
        return Err(unsupported("empty or non-water fluid"));
    }
    if it.attached_slot >= 0 || it.attached_to_model.is_some() || it.attached_slot_type.is_some() {
        return Err(unsupported("attached item"));
    }
    Ok(())
}

/// Validate the bounded carried item path before any mutation.
pub fn can_drink_water(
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
    validate_drink_fluid_item(world, item)
}

/// IsoGameCharacter.DrinkFluid(FluidContainer,float,false): the fraction is
/// of CURRENT cached fluid amount. Water's other properties are all zero;
/// keep the original setter and stat-add calls, including the integer
/// conversion of the health timer even though hunger change is zero.
pub fn drink_water(
    world: &mut World<'_>,
    root: ContainerId,
    item: ItemId,
    stats: &mut Stats,
    nutrition: &mut Nutrition,
    body: &mut BodyDamage,
    portion: f32,
) -> Result<FluidConsume, String> {
    can_drink_water(world, root, item, portion)?;
    let fluid = world.items[item]
        .fluid
        .as_mut()
        .ok_or_else(|| unsupported("no FluidContainer"))?;
    nutrition.set_calories(nutrition.calories + 0.0 * portion);
    nutrition.set_carbohydrates(nutrition.carbohydrates + 0.0 * portion);
    nutrition.set_proteins(nutrition.proteins + 0.0 * portion);
    nutrition.set_lipids(nutrition.lipids + 0.0 * portion);
    let consume = fluid.remove_water(fluid.amount() * portion)?;
    stats.add(CharacterStat::Thirst, consume.thirst_change);
    stats.add(CharacterStat::Hunger, 0.0);
    stats.add(CharacterStat::Endurance, 0.0);
    stats.add(CharacterStat::Stress, 0.0);
    stats.add(CharacterStat::Fatigue, 0.0);
    stats.add(CharacterStat::Boredom, 0.0);
    stats.add(CharacterStat::Unhappiness, 0.0);
    body.health_from_food_timer = (body.health_from_food_timer + 0.0 * 13000.0) as i32 as f32;
    body.pain_reduction += 0.0;
    body.cold_reduction += 0.0;
    stats.add(CharacterStat::Poison, 0.0);
    Ok(consume)
}

/// IsoGameCharacter.autoDrink/getWaterSource: first eligible item in the
/// root list. A Normal fluid item below .12 L still hits the second break
/// (the item is not an InventoryContainer). Only the clean single-fluid
/// categories are represented in this runtime.
pub fn auto_drink_water(
    world: &mut World<'_>,
    root: ContainerId,
    stats: &mut Stats,
    nutrition: &mut Nutrition,
    body: &mut BodyDamage,
) -> Result<Option<FluidConsume>, String> {
    let thirst = stats.get(CharacterStat::Thirst);
    if thirst <= 0.1 {
        return Ok(None);
    }
    let items = &world
        .containers
        .get(root)
        .ok_or_else(|| unsupported("missing root container"))?
        .items;
    let Some((item, amount)) = items.iter().find_map(|&id| {
        let fluid = world.items.get(id)?.fluid.as_ref()?;
        (!fluid.is_empty() && fluid.fluid_type().is_some()).then_some((id, fluid.amount()))
    }) else {
        return Ok(None);
    };
    let amount_needed = thirst * 2.0;
    let portion = amount.min(amount_needed) / amount;
    drink_water(world, root, item, stats, nutrition, body, portion).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::{
        inventory::runtime::Scripts,
        sandbox_options::SandboxOptions,
        scripting::{
            item::{Item, Value},
            script_manager::{ScriptManager, ScriptModule},
        },
    };

    #[test]
    fn carried_bottle_drinks_current_amount_and_stays_in_inventory() {
        let manager = manager();
        let scripts = Scripts::new(&manager);
        let mut world = World::new(&scripts, SandboxOptions::new(), 0.3, 1);
        let root = world.new_container("none", 50);
        let item = world.create_item("Base.WaterBottle").unwrap().unwrap();
        world.add_item(root, item).unwrap();
        let mut stats = Stats::default();
        stats.set(CharacterStat::Thirst, 0.6);
        let mut nutrition = Nutrition::new();
        let mut body = BodyDamage::new(true);
        body.health_from_food_timer = 123.75;
        let first = drink_water(
            &mut world,
            root,
            item,
            &mut stats,
            &mut nutrition,
            &mut body,
            0.5,
        )
        .unwrap();
        assert_eq!(first.amount, 0.5);
        assert_eq!(stats.get(CharacterStat::Thirst), 0.6f32 - 0.25);
        assert_eq!(world.contents_weight(item), 0.5);
        assert_eq!(world.unequipped_weight(item), 0.1f32 + 0.5);
        assert_eq!(body.health_from_food_timer, 123.0);
        assert_eq!(
            drink_water(
                &mut world,
                root,
                item,
                &mut stats,
                &mut nutrition,
                &mut body,
                0.5
            )
            .unwrap()
            .amount,
            0.25
        );
        assert_eq!(
            drink_water(
                &mut world,
                root,
                item,
                &mut stats,
                &mut nutrition,
                &mut body,
                1.0
            )
            .unwrap()
            .amount,
            0.25
        );
        assert_eq!(world.containers[root].items, vec![item]);
        assert_eq!(world.contents_weight(item), 0.0);
        assert_eq!(nutrition, Nutrition::new());
        assert!(can_drink_water(&world, root, item, 1.0).is_err());
    }

    #[test]
    fn negative_residue_keeps_original_autodrink_source_and_zero_effect() {
        let manager = manager();
        let scripts = Scripts::new(&manager);
        let mut world = World::new(&scripts, SandboxOptions::new(), 0.3, 1);
        let root = world.new_container("none", 50);
        let item = world.create_item("Base.WaterBottle").unwrap().unwrap();
        let full = world.create_item("Base.WaterBottle").unwrap().unwrap();
        world.add_item(root, item).unwrap();
        world.add_item(root, full).unwrap();
        let fluid = world.items[item].fluid.as_mut().unwrap();
        fluid.empty();
        fluid.add_water(0.9995).unwrap();
        fluid.remove_water(1.0).unwrap();
        let residue = fluid.raw_amount();
        assert!(residue < 0.0);
        assert!(validate_water_item(&world, item).is_err());
        assert!(can_drink_water(&world, root, item, 1.0).is_ok());
        let mut stats = Stats::default();
        stats.set(CharacterStat::Thirst, 0.25);
        let mut nutrition = Nutrition::new();
        let mut body = BodyDamage::new(true);
        body.health_from_food_timer = 123.75;
        assert_eq!(
            drink_water(
                &mut world,
                root,
                item,
                &mut stats,
                &mut nutrition,
                &mut body,
                0.5
            )
            .unwrap(),
            FluidConsume::default()
        );
        assert_eq!(body.health_from_food_timer, 123.0);
        body.health_from_food_timer = 122.5;
        assert_eq!(
            auto_drink_water(&mut world, root, &mut stats, &mut nutrition, &mut body).unwrap(),
            Some(FluidConsume::default())
        );
        assert_eq!(stats.get(CharacterStat::Thirst), 0.25);
        assert_eq!(body.health_from_food_timer, 122.0);
        assert_eq!(world.contents_weight(item), residue);
        assert_eq!(world.contents_weight(full), 1.0);
        assert_eq!(nutrition, Nutrition::new());
    }

    fn manager() -> ScriptManager {
        let mut manager = ScriptManager::default();
        manager.module_list.push(ScriptModule {
            name: "Base".into(),
            ..Default::default()
        });
        let mut script = Item::new("Base", "WaterBottle");
        script.load("item WaterBottle { ItemType = base:normal, Weight = 0.1, component FluidContainer { Capacity = 1.0, fluids { Fluid = Water:1.0, } } }").unwrap();
        script.set("displayName", Value::Str(Some("Water Bottle".into())));
        manager.item_parse_order.push(script.full_name());
        manager.items.push(script);
        manager
    }

    #[test]
    fn autodrink_threshold_first_source_and_live_transfer() {
        use super::super::{
            player_inventory::{add_water_item_type, carry_weight, transfer_item, TransferOutcome},
            traits::character_traits::CharacterTraits,
        };
        let manager = manager();
        let scripts = Scripts::new(&manager);
        let mut world = World::new(&scripts, SandboxOptions::new(), 0.3, 1);
        let root = world.new_container("none", 50);
        let chest = world.new_container("crate", 10);
        let empty = add_water_item_type(&mut world, root, "Base.WaterBottle")
            .unwrap()
            .unwrap();
        let small = add_water_item_type(&mut world, root, "Base.WaterBottle")
            .unwrap()
            .unwrap();
        let full = add_water_item_type(&mut world, root, "Base.WaterBottle")
            .unwrap()
            .unwrap();
        world.items[empty].fluid.as_mut().unwrap().empty();
        world.items[small].fluid.as_mut().unwrap().empty();
        world.items[small]
            .fluid
            .as_mut()
            .unwrap()
            .add_water(0.05)
            .unwrap();
        let mut stats = Stats::default();
        let mut nutrition = Nutrition::new();
        let mut body = BodyDamage::new(true);
        stats.set(CharacterStat::Thirst, 0.1);
        assert!(
            auto_drink_water(&mut world, root, &mut stats, &mut nutrition, &mut body)
                .unwrap()
                .is_none()
        );
        stats.set(CharacterStat::Thirst, 0.25);
        assert_eq!(
            auto_drink_water(&mut world, root, &mut stats, &mut nutrition, &mut body)
                .unwrap()
                .unwrap()
                .amount,
            0.05
        );
        assert_eq!(world.contents_weight(small), 0.0);
        assert_eq!(world.contents_weight(full), 1.0);
        let thirst = stats.get(CharacterStat::Thirst);
        assert_eq!(
            auto_drink_water(&mut world, root, &mut stats, &mut nutrition, &mut body)
                .unwrap()
                .unwrap()
                .amount,
            thirst * 2.0
        );
        let before = world.items[full].fluid.clone();
        let id = world.items[full].id;
        assert_eq!(
            transfer_item(
                &mut world,
                root,
                root,
                chest,
                full,
                &CharacterTraits::default()
            )
            .unwrap(),
            TransferOutcome::Moved
        );
        assert_eq!(world.items[full].fluid, before);
        assert_eq!(world.items[full].id, id);
        assert_eq!(
            carry_weight(&world, chest).unwrap(),
            world.unequipped_weight(full)
        );
        assert_eq!(world.containers[root].items, vec![empty, small]);
    }
}
