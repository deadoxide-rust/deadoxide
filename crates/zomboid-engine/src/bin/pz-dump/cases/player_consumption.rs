//! Paired with PlayerConsumptionProbe.java: ordinary local-player Food consumption.
use std::{fmt::Write, path::Path};
use zomboid_engine::zombie::{
    characters::{
        body_damage::{body_damage::BodyDamage, nutrition::Nutrition},
        moodles::moodles::Moodles,
        player_consumption::consume_food,
        player_inventory::PlayerInventory,
        stats::{CharacterStat, Stats},
    },
    game_time::GameTime,
    inventory::runtime::{item::Kind, ContainerId, ItemId, Scripts, World},
    sandbox_options::SandboxOptions,
    scripting::{objects::moodle_type::MoodleType, script_manager::ScriptManager},
    zomboid_globals::ZomboidGlobals,
};

const STATS: [CharacterStat; 10] = [
    CharacterStat::Hunger, CharacterStat::Thirst, CharacterStat::Endurance,
    CharacterStat::Stress, CharacterStat::Fatigue, CharacterStat::Boredom,
    CharacterStat::Unhappiness, CharacterStat::FoodSickness, CharacterStat::Poison,
    CharacterStat::Pain,
];

fn f(v: f32) -> String {
    // Detached hunger-based Food has NaN after Use's 0/0, with an unspecified
    // payload/sign. All finite values are compared by their exact raw bits.
    if v.is_nan() { "nan".into() } else { format!("{:x}", v.to_bits()) }
}

fn fields(out: &mut String, values: &[f32]) {
    for &value in values {
        let _ = write!(out, " {}", f(value));
    }
}

struct Fixture {
    stats: Stats,
    nutrition: Nutrition,
    body: BodyDamage,
}

impl Fixture {
    fn new(mode: i32) -> Self {
        let mut values = [0.8, 0.7, 0.6, 0.4, 0.5, 45., 55., 4., 3., 2.];
        if mode == 1 {
            values[0] = 0.01; values[1] = 0.01; values[5] = 1.; values[6] = 1.;
        }
        if mode == 2 {
            values[0] = 0.; values[1] = 1.; values[4] = 0.01;
        }
        let mut stats = Stats::default();
        for (stat, value) in STATS.into_iter().zip(values) {
            stats.set(stat, value);
        }
        let mut nutrition = Nutrition::new();
        nutrition.set_calories(if mode == 1 { 3699. } else { 100. });
        nutrition.set_carbohydrates(if mode == 1 { 999. } else { -20. });
        nutrition.set_proteins(if mode == 1 { 999. } else { 5. });
        nutrition.set_lipids(if mode == 1 { 999. } else { 10. });
        let mut body = BodyDamage::new(true);
        body.health_from_food_timer = if mode == 2 { 10999. } else { 0. };
        body.pain_reduction = 0.25;
        body.cold_reduction = 0.5;
        Self { stats, nutrition, body }
    }

    fn state(&self, out: &mut String, world: &World<'_>, root: ContainerId, id: ItemId, label: &str) -> Result<(), String> {
        let _ = write!(out, "STATE {label}");
        for stat in STATS {
            let _ = write!(out, " {}", f(self.stats.get(stat)));
        }
        fields(out, &[
            self.nutrition.calories, self.nutrition.carbohydrates, self.nutrition.proteins,
            self.nutrition.lipids, self.body.health_from_food_timer,
            self.body.pain_reduction, self.body.cold_reduction,
        ]);
        out.push('\n');
        let it = &world.items[id];
        let Kind::Food(food) = &it.kind else { return Err("not Food".into()); };
        let owner = match it.container {
            Some(c) if c == root => "main",
            None => "-",
            Some(_) => "other",
        };
        let _ = write!(out, "ITEM {label} {owner} {} {} {}",
            world.containers[root].items.len(), world.current_uses(id), world.max_uses(id));
        fields(out, &[
            world.current_uses_float(id), food.base_hunger, food.hung_change,
            world.food_hunger_change(id), food.thirst_change, food.end_change,
            it.stress_change, it.fatigue_change, it.boredom_change, it.unhappy_change,
            food.calories, food.carbohydrates, food.proteins, food.lipids,
            world.weight(id), world.actual_weight(id), food.pain_reduction,
        ]);
        let _ = writeln!(out, " {} {} {} {}", food.flu_reduction,
            world.food_sickness_change(id), food.poison_power, u8::from(it.custom_weight));
        Ok(())
    }
}

fn scenario(out: &mut String, scripts: &Scripts<'_>, equipped_multiplier: f64, name: &str,
            mode: i32, portions: &[f32]) -> Result<(), String> {
    let mut fixture = Fixture::new(mode);
    let mut inventory = PlayerInventory::new(0);
    let root = inventory.root;
    inventory.with_world(
        scripts, &SandboxOptions::default(), &GameTime::default(), equipped_multiplier,
        |world| {
            let id = world.create_item(&format!("Base.{name}"))?
                .ok_or_else(|| format!("missing food script {name}"))?;
            let Kind::Food(food) = &mut world.items[id].kind else {
                return Err(format!("not Food: {name}"));
            };
            // Explicit controlled values, matching the Java fixture. No
            // qualifying shelf-stable food script has negative thirst.
            if mode == 3 { food.thirst_change = -0.2; }
            if mode == 4 || mode == 5 {
                food.base_hunger = 0.;
                food.hung_change = 0.;
                food.thirst_change = if mode == 4 { -0.2 } else { -0.025 };
            }
            if world.add_item(root, id)? != id {
                return Err("failed insert".into());
            }
            let _ = writeln!(out, "CASE {name} {mode} {}", portions.len());
            fixture.state(out, world, root, id, "before")?;
            for (i, &portion) in portions.iter().enumerate() {
                consume_food(world, root, id, &mut fixture.stats, &mut fixture.nutrition,
                    &mut fixture.body, portion)?;
                let _ = writeln!(out, "EAT {i} {} 1", f(portion));
                fixture.state(out, world, root, id, &format!("after{i}"))?;
            }
            Ok(())
        },
    )
}

fn food_eaten(out: &mut String) {
    let mut body = BodyDamage::new(true);
    let mut moodles = Moodles::new();
    let _ = writeln!(out, "FOOD_STANDARD {}", body.standard_health_from_food_time);
    let mut update = |timer: f32| {
        body.health_from_food_timer = timer;
        moodles.moodles_state_changed = false;
        moodles.update_food_eaten(&body, false);
        let _ = writeln!(out, "FOOD_MOODLE {} {} {}", f(body.health_from_food_timer),
            moodles.get_moodle_level(MoodleType::FoodEaten), u8::from(moodles.moodles_state_changed));
    };
    for threshold in [0.0f32, 1600., 3200., 4800., 4800., 3200., 1600., 0.] {
        update(threshold);
        // Exact adjacent representable positive float, including subnormal nextUp(0).
        update(f32::from_bits(threshold.to_bits() + 1));
    }
    update(0.);
}

pub fn playerconsumption(root: &Path) -> Result<String, String> {
    let manager = ScriptManager::load(root)?;
    let scripts = Scripts::new(&manager);
    let globals = ZomboidGlobals::load_from_game(root)?;
    let multiplier = globals.field("equippedOrWornEncumbranceMultiplier");
    let mut out = String::new();
    for name in ["Chocolate", "Crackers", "BeefJerky", "GranolaBar", "Cereal", "PeanutButter",
        "ChocolateCoveredCoffeeBeans"] {
        for portion in [1., 0.5, 0.25] {
            scenario(&mut out, &scripts, multiplier, name, 0, &[portion])?;
        }
    }
    scenario(&mut out, &scripts, multiplier, "Chocolate", 0, &[0.25, 0.25, 0.5])?;
    scenario(&mut out, &scripts, multiplier, "Crackers", 0, &[0.25, 0.25, 0.25])?;
    scenario(&mut out, &scripts, multiplier, "Cereal", 1, &[1.])?;
    scenario(&mut out, &scripts, multiplier, "ChocolateCoveredCoffeeBeans", 2, &[0.5])?;
    scenario(&mut out, &scripts, multiplier, "Chocolate", 2, &[1.])?;
    for mode in [3, 4] {
        for portion in [1., 0.5, 0.25] {
            scenario(&mut out, &scripts, multiplier, "Chocolate", mode, &[portion])?;
        }
    }
    scenario(&mut out, &scripts, multiplier, "Chocolate", 5, &[0.5, 0.25])?;
    for portion in [0.1, 0.3, 0.95, 1.0f32 / 3.0] {
        scenario(&mut out, &scripts, multiplier, "Chocolate", 0, &[portion])?;
        scenario(&mut out, &scripts, multiplier, "Chocolate", 4, &[portion])?;
    }
    scenario(&mut out, &scripts, multiplier, "Chocolate", 0, &[0.1, 0.3, 1.0f32 / 3.0, 0.95])?;
    food_eaten(&mut out);
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerconsumption") if a.len() == 3 => playerconsumption(Path::new(&a[2])),
        _ => return None,
    })
}
