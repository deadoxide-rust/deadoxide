//! zombie.characters.animals.MigrationGroupDefinitions: the groups of `MigrationGroupDefinitions.lua` that roam the map's
//! animal paths, and the animals each one starts with.
use super::animal_data::AnimalEnv;
use super::animal_definitions::{float, table};
use super::animal_gene::Rand;
use super::iso_animal::{AnimalDefs, IsoAnimal};
use super::virtual_animal::VirtualAnimal;
use crate::java::{self, JavaHashMap};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef};

/// `MigrationGroupDefinitions.migrationDef`
pub type MigrationDefs = JavaHashMap<MigrationGroupDefinitions>;

/// zombie.characters.animals.MigrationGroupDefinitions.MigrationGroupDefinitionsGrouped
#[derive(Clone, Debug, PartialEq)]
pub struct MigrationGroupDefinitionsGrouped {
    pub animal: Option<String>,
    pub chance: i32,
}

/// zombie.characters.animals.MigrationGroupDefinitions
#[derive(Clone, Debug, PartialEq)]
pub struct MigrationGroupDefinitions {
    pub type_: String,
    pub male: Option<String>,
    pub female: Option<String>,
    pub baby: Option<String>,
    pub min_animal: i32,
    pub max_animal: i32,
    pub max_male: i32,
    pub baby_chance: i32,
    pub min_time_before_eat: i32,
    pub max_time_before_eat: i32,
    pub time_to_eat: i32,
    pub min_time_before_sleep: i32,
    pub max_time_before_sleep: i32,
    pub sleep_period_start: Option<Vec<String>>,
    pub sleep_period_end: Option<Vec<String>>,
    pub eat_period_start: Option<Vec<String>>,
    pub eat_period_end: Option<Vec<String>>,
    pub time_to_sleep: i32,
    pub speed: f32,
    pub track_chance: i32,
    pub poop_chance: i32,
    pub broken_twigs_chance: i32,
    pub herb_graze_chance: i32,
    pub fur_chance: i32,
    pub flat_herb_chance: i32,
    pub possible_breed: Option<Vec<String>>,
    pub group: Option<Vec<MigrationGroupDefinitionsGrouped>>,
}

impl Default for MigrationGroupDefinitions {
    fn default() -> Self {
        MigrationGroupDefinitions {
            type_: String::new(),
            male: None,
            female: None,
            baby: None,
            min_animal: 0,
            max_animal: 0,
            max_male: 0,
            baby_chance: 0,
            min_time_before_eat: 10,
            max_time_before_eat: 60,
            time_to_eat: 30,
            min_time_before_sleep: 180,
            max_time_before_sleep: 600,
            sleep_period_start: None,
            sleep_period_end: None,
            eat_period_start: None,
            eat_period_end: None,
            time_to_sleep: 30,
            speed: 1.0,
            track_chance: 200,
            poop_chance: 200,
            broken_twigs_chance: 200,
            herb_graze_chance: 200,
            fur_chance: 200,
            flat_herb_chance: 200,
            possible_breed: None,
            group: None,
        }
    }
}

/// `Float.valueOf(s).intValue()`
pub(super) fn float_int(s: &str) -> Result<i32, String> {
    Ok(float(s)? as i32)
}

/// zombie.characters.animals.MigrationGroupDefinitions.loadMigrationsDefinitions: `definitions` is the global
/// `MigrationGroupDefinitions`
pub fn load_migrations_definitions(
    definitions: Option<&TableRef>,
) -> Result<MigrationDefs, String> {
    let mut migration_def = MigrationDefs::default();
    let Some(definitions) = definitions else {
        return Ok(migration_def);
    };
    for (key, value) in KahluaTableImpl::iterate_snapshot(definitions) {
        let mut def = MigrationGroupDefinitions {
            type_: key.java_to_string(),
            ..MigrationGroupDefinitions::default()
        };
        let value = table(&value)?;
        let groups = KahluaTableImpl::rawget_table(value, "groups");
        if let Some(groups) = groups.map_err(|e| format!("{e:?}"))? {
            def.group = Some(load_group(&groups)?);
            migration_def.put(def.type_.clone(), def);
            continue;
        }
        for (key, value) in KahluaTableImpl::iterate_snapshot(value) {
            let key = key.java_to_string();
            let value = value.java_to_string();
            load_field(&mut def, &key, java::trim(&value))?;
        }
        migration_def.put(def.type_.clone(), def);
    }
    Ok(migration_def)
}

/// One pair of a group's table (each `if ("...".equalsIgnoreCase(key))` of loadMigrationsDefinitions; no key matches
/// two of them)
fn load_field(def: &mut MigrationGroupDefinitions, key: &str, value: &str) -> Result<(), String> {
    let list = || {
        Some(
            java::split_char(value, ',')
                .into_iter()
                .map(String::from)
                .collect(),
        )
    };
    match java::to_lower_case(key).as_str() {
        "male" => def.male = Some(value.to_string()),
        "female" => def.female = Some(value.to_string()),
        "baby" => def.baby = Some(value.to_string()),
        "maxanimal" => def.max_animal = float_int(value)?,
        "minanimal" => def.min_animal = float_int(value)?,
        "maxmale" => def.max_male = float_int(value)?,
        "babychance" => def.baby_chance = float_int(value)?,
        "mintimebeforeeat" => def.min_time_before_eat = float_int(value)?,
        "maxtimebeforeeat" => def.max_time_before_eat = float_int(value)?,
        "timetoeat" => def.time_to_eat = float_int(value)?,
        "trackchance" => def.track_chance = float_int(value)?,
        "poopchance" => def.poop_chance = float_int(value)?,
        "brokentwigschance" => def.broken_twigs_chance = float_int(value)?,
        "herbgrazechance" => def.herb_graze_chance = float_int(value)?,
        "flatherbchance" => def.flat_herb_chance = float_int(value)?,
        "furchance" => def.fur_chance = float_int(value)?,
        "mintimebeforesleep" => def.min_time_before_sleep = float_int(value)?,
        "maxtimebeforesleep" => def.max_time_before_sleep = float_int(value)?,
        "timetosleep" => def.time_to_sleep = float_int(value)?,
        "sleepperiodstart" => def.sleep_period_start = list(),
        "sleepperiodend" => def.sleep_period_end = list(),
        "eatperiodend" => def.eat_period_end = list(),
        "eatperiodstart" => def.eat_period_start = list(),
        "speed" => def.speed = float(value)?,
        "possiblebreed" => def.possible_breed = list(),
        _ => {}
    }
    Ok(())
}

/// zombie.characters.animals.MigrationGroupDefinitions.loadGroup
fn load_group(def: &TableRef) -> Result<Vec<MigrationGroupDefinitionsGrouped>, String> {
    let mut result = Vec::new();
    for (_, value) in KahluaTableImpl::iterate_snapshot(def) {
        let value: &TableRef = table(&value)?;
        let animal = KahluaTableImpl::rawget_str(value, "animal");
        let chance = KahluaTableImpl::rawget_int_of(value, "chance");
        result.push(MigrationGroupDefinitionsGrouped {
            animal: animal.map_err(|e| format!("{e:?}"))?,
            chance: chance.map_err(|e| format!("{e:?}"))?,
        });
    }
    Ok(result)
}

impl MigrationGroupDefinitions {
    /// zombie.characters.animals.MigrationGroupDefinitions.getRandBreed
    pub fn get_rand_breed(&self, rand: &mut Rand) -> Result<String, String> {
        let all = self.possible_breed.as_ref();
        let all = all.ok_or("java.lang.NullPointerException: possibleBreed")?;
        let i = rand.next_range(0, all.len() as i32);
        let breed = all.get(i as usize).cloned();
        breed.ok_or_else(|| "java.lang.IndexOutOfBoundsException".to_string())
    }

    /// `new IsoAnimal(IsoWorld.instance.getCell(), 0, 0, 0, type, breedName)`
    fn animal(
        &self,
        kind: Option<&str>,
        defs: AnimalDefs,
        env: &AnimalEnv,
        rand: &mut Rand,
    ) -> Result<IsoAnimal, String> {
        let kind = kind.ok_or("java.lang.NullPointerException: IsoAnimal.type")?;
        let breed = self.get_rand_breed(rand)?;
        IsoAnimal::new_of_breed((0, 0, 0), kind, Some(&breed), defs, env, rand)
    }
}

/// zombie.characters.animals.MigrationGroupDefinitions.generatePossibleAnimals: the animals go into the virtual animal
/// (the list the original also returns is read by no caller). False: no such group.
pub fn generate_possible_animals(
    v_animal: &mut VirtualAnimal,
    kind: Option<&str>,
    migration: &MigrationDefs,
    defs: AnimalDefs,
    env: &AnimalEnv,
    rand: &mut Rand,
) -> Result<bool, String> {
    let Some(def) = kind.and_then(|k| migration.get(k)) else {
        return Ok(false);
    };
    if let Some(group) = def.group.as_ref().filter(|g| !g.is_empty()) {
        // generatePossibleAnimalsFromGroup
        let total_chance = group.iter().fold(0i32, |t, g| t.wrapping_add(g.chance));
        let roll = rand.next(total_chance);
        let mut chance_index = 0;
        for g in group {
            if g.chance.wrapping_add(chance_index) >= roll {
                let chosen = g.animal.as_deref().filter(|a| migration.contains_key(a));
                return match chosen {
                    None => Ok(false),
                    Some(k) => {
                        generate_possible_animals(v_animal, Some(k), migration, defs, env, rand)
                    }
                };
            }
            chance_index += g.chance;
        }
        return Ok(false);
    }
    let virtual_id = f64::from(rand.next(1_000_000) + 1_000_000);
    v_animal.migration_group = Some(def.type_.clone());
    let mut result = Vec::new();
    for _ in 0..def.max_male {
        let mut male = def.animal(def.male.as_deref(), defs, env, rand)?;
        male.virtual_id = virtual_id;
        male.migration_group = Some(def.type_.clone());
        result.push(male);
    }
    let animals = rand.next_range(def.min_animal, def.max_animal.wrapping_add(1));
    for _ in 0..animals {
        let mut female = def.animal(def.female.as_deref(), defs, env, rand)?;
        female.randomize_age(env, rand)?;
        female.virtual_id = virtual_id;
        female.migration_group = Some(def.type_.clone());
        let baby = if female.can_have_baby() && rand.next(100) < def.baby_chance {
            female.add_baby(defs, env, rand)?
        } else {
            None
        };
        result.push(female);
        // the original also adds the null of an animal without a baby type; `canHaveBaby` asks for one
        result.extend(baby);
    }
    v_animal.animals.append(&mut result);
    Ok(true)
}

/// zombie.characters.animals.MigrationGroupDefinitions.getNextEatTime
pub fn get_next_eat_time(
    animal_type: Option<&str>,
    migration: &MigrationDefs,
    world_age_hours: f64,
    rand: &mut Rand,
) -> f64 {
    let Some(def) = animal_type.and_then(|t| migration.get(t)) else {
        return 0.0;
    };
    let to = def.max_time_before_eat.wrapping_add(1);
    world_age_hours + f64::from(rand.next_range(def.min_time_before_eat, to)) / 60.0
}

/// zombie.characters.animals.MigrationGroupDefinitions.getNextSleepTime
pub fn get_next_sleep_time(
    animal_type: Option<&str>,
    migration: &MigrationDefs,
    world_age_hours: f64,
    rand: &mut Rand,
) -> f64 {
    let Some(def) = animal_type.and_then(|t| migration.get(t)) else {
        return 0.0;
    };
    let to = def.max_time_before_sleep.wrapping_add(1);
    world_age_hours + f64::from(rand.next_range(def.min_time_before_sleep, to)) / 60.0
}

/// zombie.characters.animals.MigrationGroupDefinitions.initValueFromDef
pub fn init_value_from_def(
    animal: &mut VirtualAnimal,
    migration: &MigrationDefs,
) -> Result<(), String> {
    let Some(def) = animal
        .migration_group
        .as_deref()
        .and_then(|g| migration.get(g))
    else {
        return Ok(());
    };
    animal.speed = def.speed;
    animal.time_to_eat = def.time_to_eat;
    animal.time_to_sleep = def.time_to_sleep;
    animal.track_chance = def.track_chance;
    animal.poop_chance = def.poop_chance;
    animal.broken_twigs_chance = def.broken_twigs_chance;
    animal.herb_graze_chance = def.herb_graze_chance;
    animal.fur_chance = def.fur_chance;
    animal.flat_herb_chance = def.flat_herb_chance;
    let hours = |list: &Option<Vec<String>>, out: &mut Vec<i32>| -> Result<(), String> {
        for s in list.iter().flatten() {
            let hour = java::parse_int(s);
            out.push(hour.ok_or_else(|| {
                format!("java.lang.NumberFormatException: For input string: \"{s}\"")
            })?);
        }
        Ok(())
    };
    hours(&def.sleep_period_start, &mut animal.sleep_period_start)?;
    hours(&def.sleep_period_end, &mut animal.sleep_period_end)?;
    hours(&def.eat_period_start, &mut animal.eat_period_start)?;
    hours(&def.eat_period_end, &mut animal.eat_period_end)
}

/// The value of a Lua table's key, for the loaders of this package
pub(super) fn sub_table(t: &TableRef, key: &str) -> Result<Option<TableRef>, String> {
    KahluaTableImpl::rawget_table(t, key).map_err(|e| format!("{e:?}"))
}

/// `iterator.getValue().toString().trim()`
pub(super) fn trimmed(value: &Object) -> String {
    java::trim(&value.java_to_string()).to_string()
}
