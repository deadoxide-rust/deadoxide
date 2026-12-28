//! Differential partner of PlayerDrinkProbe.java; only pure water.
use std::{fmt::Write, path::Path};
use zomboid_engine::zombie::{
    characters::{
        body_damage::{body_damage::BodyDamage, nutrition::Nutrition},
        player_drink::{auto_drink_water, drink_water as player_drink_water},
        player_inventory::PlayerInventory,
        stats::{CharacterStat, Stats},
    },
    game_time::GameTime,
    inventory::runtime::{ContainerId, FluidContainer, FluidType, ItemId, Scripts, World},
    sandbox_options::SandboxOptions,
    scripting::script_manager::ScriptManager,
    zomboid_globals::ZomboidGlobals,
};

const STATS: [CharacterStat; 11] = [
    CharacterStat::Thirst, CharacterStat::Hunger, CharacterStat::Endurance,
    CharacterStat::Stress, CharacterStat::Fatigue, CharacterStat::Boredom,
    CharacterStat::Unhappiness, CharacterStat::FoodSickness, CharacterStat::Poison,
    CharacterStat::Pain, CharacterStat::Intoxication,
];

fn f(v: f32) -> String {
    format!("{:x}", v.to_bits())
}

fn fields(out: &mut String, values: &[f32]) {
    for &v in values {
        let _ = write!(out, " {}", f(v));
    }
}

// The scoped core exposes thirst and amount; every other sealed property
// is explicitly zero/None for Water. The Java side reads all getters.
fn props(out: &mut String, thirst: f32) {
    fields(out, &[thirst, 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0.]);
    let _ = write!(out, " 0");
}

fn fluid<'w>(world: &'w World<'_>, id: ItemId) -> Result<&'w FluidContainer, String> {
    world.items[id].fluid.as_ref().ok_or_else(|| "missing FluidContainer".into())
}

fn fluid_mut<'w>(world: &'w mut World<'_>, id: ItemId) -> Result<&'w mut FluidContainer, String> {
    world.items[id].fluid.as_mut().ok_or_else(|| "missing FluidContainer".into())
}

// Error-only diagnostics: leave the successful Java-compatible stream untouched.
fn fluid_context(world: &World<'_>, id: ItemId) -> String {
    match world.items.get(id) {
        Some(item) => match &item.fluid {
            Some(c) => format!("item={} arena={id} owner={:?} fluid={:?} amount={} (0x{}) raw={} (0x{}) capacity={} empty={}",
                item.full_type, item.container, c.fluid_type(), c.amount(), f(c.amount()),
                c.raw_amount(), f(c.raw_amount()), c.capacity(), c.is_empty()),
            None => format!("item={} arena={id} owner={:?} no FluidContainer", item.full_type, item.container),
        },
        None => format!("missing arena item {id}"),
    }
}

fn water_state(out: &mut String, world: &World<'_>, id: ItemId, label: &str) -> Result<(), String> {
    let c = fluid(world, id)?;
    let water = c.fluid_type() == Some(FluidType::Water);
    let _ = write!(out, "WATER {label}");
    fields(out, &[c.capacity(), c.amount(), c.raw_amount(), c.free_capacity(), c.filled_ratio(), if water { 1. } else { 0. }]);
    let _ = write!(out, " {} {} {} 0", u8::from(c.is_empty()), u8::from(c.is_full()), u8::from(water));
    props(out, c.thirst_change());
    out.push('\n');
    Ok(())
}

fn refill_water(world: &mut World<'_>, id: ItemId, amount: f32) -> Result<(), String> {
    let c = fluid_mut(world, id)?;
    c.empty();
    c.add_water(amount)
}

fn drink_water(world: &mut World<'_>, root: ContainerId, id: ItemId, fixture: &mut Fixture, portion: f32) -> Result<(), String> {
    player_drink_water(world, root, id, &mut fixture.stats, &mut fixture.nutrition, &mut fixture.body, portion)?;
    Ok(())
}

fn consume_water(out: &mut String, world: &mut World<'_>, id: ItemId, index: usize, request: f32) -> Result<(), String> {
    let consumed = fluid_mut(world, id)?.remove_water(request)?;
    let _ = write!(out, "CONSUME {index} {} {} 0", f(request), f(consumed.amount));
    props(out, consumed.thirst_change);
    out.push('\n');
    Ok(())
}

fn water_properties(out: &mut String, scripts: &Scripts<'_>, multiplier: f64) -> Result<(), String> {
    let mut inventory = PlayerInventory::new(0);
    inventory.with_world(scripts, &SandboxOptions::default(), &GameTime::default(), multiplier, |world| {
        let id = world.create_item("Base.WaterBottle")?.ok_or("missing WaterBottle")?;
        refill_water(world, id, 1.)?;
        out.push_str("WATER_PROPERTIES");
        props(out, fluid(world, id)?.thirst_change());
        out.push('\n');
        Ok(())
    }).map_err(|e| format!("WATER_PROPERTIES: {e}"))
}

struct Fixture {
    stats: Stats,
    nutrition: Nutrition,
    body: BodyDamage,
}

impl Fixture {
    fn new(mode: i32) -> Self {
        let mut values = [0.8, 0.65, 0.6, 0.4, 0.5, 45., 55., 4., 3., 2., 1.];
        if mode == 1 {
            values[0] = 0.01;
        }
        if mode == 2 {
            values[0] = 1.;
        }
        let mut stats = Stats::default();
        for (stat, value) in STATS.into_iter().zip(values) {
            stats.set(stat, value);
        }
        let mut nutrition = Nutrition::new();
        nutrition.set_calories(123.5);
        nutrition.set_carbohydrates(-20.25);
        nutrition.set_proteins(5.125);
        nutrition.set_lipids(10.5);
        let mut body = BodyDamage::new(true);
        body.health_from_food_timer = if mode == 2 { 11000.75 } else { 123.75 };
        body.pain_reduction = 0.25;
        body.cold_reduction = 0.5;
        Self { stats, nutrition, body }
    }

    fn state(&self, out: &mut String, world: &World<'_>, root: ContainerId, id: ItemId, label: &str) -> Result<(), String> {
        let _ = write!(out, "PLAYER {label}");
        for stat in STATS {
            let _ = write!(out, " {}", f(self.stats.get(stat)));
        }
        fields(out, &[
            self.nutrition.calories, self.nutrition.carbohydrates, self.nutrition.proteins,
            self.nutrition.lipids, self.body.health_from_food_timer,
            self.body.pain_reduction, self.body.cold_reduction,
        ]);
        out.push('\n');
        water_state(out, world, id, label)?;
        let item = &world.items[id];
        let _ = write!(out, "ITEM {label} {} {} {}",
            item.full_type, u8::from(item.container == Some(root)), world.containers[root].items.len());
        fields(out, &[world.weight(id), world.actual_weight(id), world.contents_weight(id),
            world.unequipped_weight(id), world.container_contents_weight(root)]);
        out.push('\n');
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
fn scenario(out: &mut String, scripts: &Scripts<'_>, equipped_multiplier: f64,
            name: &str, mode: i32, amount: f32, operations: &[f32], drink: bool) -> Result<(), String> {
    let mut fixture = Fixture::new(mode);
    let mut inventory = PlayerInventory::new(0);
    let root = inventory.root;
    let action = if drink { "drink" } else { "remove" };
    let _ = writeln!(out, "CASE {action} {name} {mode} {} {}", f(amount), operations.len());
    inventory.with_world(scripts, &SandboxOptions::default(), &GameTime::default(), equipped_multiplier, |world| {
        let id = world.create_item(&format!("Base.{name}"))?
            .ok_or_else(|| format!("missing fluid item {name}"))?;
        if world.add_item(root, id)? != id {
            return Err("failed insert".into());
        }
        if amount >= 0. {
            refill_water(world, id, amount)?;
        }
        fixture.state(out, world, root, id, "before")?;
        for (i, &value) in operations.iter().enumerate() {
            if drink {
                drink_water(world, root, id, &mut fixture, value)
                    .map_err(|e| format!("DRINK {i} portion={value} (0x{}): {e}; {}", f(value), fluid_context(world, id)))?;
                let _ = writeln!(out, "DRINK {i} {} 1", f(value));
            } else {
                consume_water(out, world, id, i, value)
                    .map_err(|e| format!("CONSUME {i} request={value} (0x{}): {e}; {}", f(value), fluid_context(world, id)))?;
            }
            fixture.state(out, world, root, id, &format!("after{i}"))?;
        }
        Ok(())
    }).map_err(|e| format!("CASE {action} {name} mode={mode} initial={amount} (0x{}) operations={operations:?}: {e}", f(amount)))
}

fn factory(out: &mut String, scripts: &Scripts<'_>, multiplier: f64) -> Result<(), String> {
    for name in ["WaterBottle", "WaterBottleEmpty", "Sportsbottle", "Canteen", "CanteenMilitaryFull"] {
        for seed in [0, 1, 42, 12345, 987654321] {
            let mut inventory = PlayerInventory::new(seed);
            inventory.with_world(scripts, &SandboxOptions::default(), &GameTime::default(), multiplier, |world| {
                let id = world.create_item(&format!("Base.{name}"))?.ok_or("missing factory item")?;
                let item = &world.items[id];
                let c = fluid(world, id)?;
                let _ = write!(out, "FACTORY {name} {seed} {} {} {} {}", world.rand.id(), item.id, item.model_index,
                    c.fluid_type().map_or("-", FluidType::name));
                fields(out, &[c.capacity(), c.amount(), c.raw_amount(), c.thirst_change()]);
                let _ = writeln!(out, " {}", world.rand.next(1000000));
                Ok(())
            }).map_err(|e| format!("FACTORY {name} seed={seed}: {e}"))?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
fn auto(out: &mut String, scripts: &Scripts<'_>, multiplier: f64, label: &str, carbonated: bool, a: f32, b: f32, thirst: f32) -> Result<(), String> {
    let mut inventory = PlayerInventory::new(0);
    let root = inventory.root;
    let mut fixture = Fixture::new(0);
    fixture.stats.set(CharacterStat::Thirst, thirst);
    inventory.with_world(scripts, &SandboxOptions::default(), &GameTime::default(), multiplier, |world| {
        let first = world.create_item("Base.WaterBottle")?.ok_or("missing first bottle")?;
        if carbonated {
            if fluid(world, first)?.fluid_type() != Some(FluidType::CarbonatedWater) || a != 1. {
                return Err("expected seeded full carbonated bottle".into());
            }
        } else {
            refill_water(world, first, a)?;
        }
        let second = world.create_item("Base.WaterBottle")?.ok_or("missing second bottle")?;
        refill_water(world, second, b)?;
        world.add_item(root, first)?;
        world.add_item(root, second)?;
        let before = world.rand.id();
        auto_drink_water(world, root, &mut fixture.stats, &mut fixture.nutrition, &mut fixture.body)
            .map_err(|e| format!("AUTO {label} first call: {e}; first [{}]; second [{}]", fluid_context(world, first), fluid_context(world, second)))?;
        let _ = write!(out, "AUTO {label}");
        fields(out, &[fixture.stats.get(CharacterStat::Thirst), fluid(world, first)?.amount(), fluid(world, second)?.amount(), fixture.body.health_from_food_timer]);
        let _ = writeln!(out, " {}", world.rand.id() - before);
        if label == "snap" {
            // Keep the first bottle's negative residue and the second source
            // in the same order. Reset only the fractional body timer to
            // distinguish the original DrinkFluid call from skipping it.
            fixture.body.health_from_food_timer = 123.75;
            let before = world.rand.id();
            auto_drink_water(world, root, &mut fixture.stats, &mut fixture.nutrition, &mut fixture.body)
                .map_err(|e| format!("AUTO residue second call: {e}; first [{}]; second [{}]", fluid_context(world, first), fluid_context(world, second)))?;
            let _ = write!(out, "AUTO residue");
            fields(out, &[fixture.stats.get(CharacterStat::Thirst), fluid(world, first)?.amount(), fluid(world, second)?.amount(), fixture.body.health_from_food_timer]);
            let _ = writeln!(out, " {}", world.rand.id() - before);
        }
        Ok(())
    }).map_err(|e| format!("AUTO fixture {label} carbonated={carbonated} first={a} second={b} thirst={thirst}: {e}"))
}

pub fn playerdrink(root: &Path) -> Result<String, String> {
    let manager = ScriptManager::load(root)?;
    let scripts = Scripts::new(&manager);
    let globals = ZomboidGlobals::load_from_game(root)?;
    let multiplier = globals.field("equippedOrWornEncumbranceMultiplier");
    let mut out = String::new();
    water_properties(&mut out, &scripts, multiplier)?;
    let mut drink = |name, mode, amount, portions: &[f32]| {
        scenario(&mut out, &scripts, multiplier, name, mode, amount, portions, true)
    };
    for portion in [1., 0.5, 0.25, 0.1, 0.3, 0.95, 1.0f32 / 3.] {
        drink("WaterBottle", 0, 1., &[portion])?;
        drink("CanteenMilitaryFull", 0, -1., &[portion])?;
    }
    drink("WaterBottle", 0, 0.7, &[0.1, 0.3, 1.0f32 / 3., 1.])?;
    drink("WaterBottle", 1, 0.8, &[0.25])?;
    drink("WaterBottle", 2, 0.8, &[1.])?;
    drink("WaterBottle", 0, 2., &[0.5])?;
    for amount in [0.9989, 0.999, 0.9995, 0.99995] {
        drink("WaterBottle", 0, amount, &[0.5])?;
        drink("WaterBottle", 0, amount, &[1.])?;
    }
    let mut remove = |amount, requests: &[f32]| {
        scenario(&mut out, &scripts, multiplier, "WaterBottle", 0, amount, requests, false)
    };
    remove(0., &[0., 0.2])?;
    remove(0.5, &[-1., 0., 0.2, 2., 0.2])?;
    remove(0.0001, &[0., 0.00000001])?;
    remove(0.00010001, &[0.000000001])?;
    remove(0.00009999, &[0.000000001])?;
    remove(0.9995, &[0.5, 1.])?;
    factory(&mut out, &scripts, multiplier)?;
    for (label, carbonated, a, b, thirst) in [
        ("exact_threshold", false, 0.5, 0.8, 0.1),
        ("above_threshold", false, 0.5, 0.8, f32::from_bits(0.1f32.to_bits()+1)),
        ("tiny_first", false, 0.0001, 0.8, 0.4),
        ("small_first", false, 0.11999, 0.8, 0.4),
        ("empty_first", false, 0., 0.8, 0.4),
        ("carbonated_first", true, 1., 0.8, 0.4),
        ("carbonated_full", true, 1., 0.8, 0.8),
        ("snap", false, 0.9995, 0.8, 0.8),
    ] {
        auto(&mut out, &scripts, multiplier, label, carbonated, a, b, thirst)?;
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerdrink") if a.len() == 3 => playerdrink(Path::new(&a[2])),
        _ => return None,
    })
}
