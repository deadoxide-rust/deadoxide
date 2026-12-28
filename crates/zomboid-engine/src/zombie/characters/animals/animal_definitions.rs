//! zombie.characters.animals.AnimalDefinitions with its AnimalBreed and AnimalGrowStage: the Lua's
//! `AnimalDefinitions.animals` as the engine reads it. NOT PORTED: the models (`bodyModel` and the other Model fields,
//! which `ModelManager.getLoadedModel` starts to load here): only their names are kept.
use std::rc::Rc;

use crate::java::{self, JavaHashMap};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef};
use crate::zombie::util::string_utils::{discard_null_or_whitespace, is_null_or_whitespace};

/// zombie.characters.animals.AnimalDefinitions
#[derive(Clone, Debug)]
pub struct AnimalDefinitions {
    pub animal_type_str: Option<String>,
    pub body_model_str: Option<String>,
    pub body_model_skel_no_head_str: Option<String>,
    pub body_model_fleece_str: Option<String>,
    pub body_model_skel_str: Option<String>,
    pub body_model_headless_str: Option<String>,
    pub texture_skeleton: Option<String>,
    pub texture_skeleton_bloody: Option<String>,
    pub texture_rotten: Option<String>,
    pub texture_skinned: Option<String>,
    pub animset: Option<String>,
    pub mate: Option<String>,
    pub shadoww: f32,
    pub shadowfm: f32,
    pub shadowbm: f32,
    pub turn_delta: f32,
    pub animal_size: f32,
    pub min_size: f32,
    pub max_size: f32,
    pub min_age: i32,
    pub min_enclosure_size: i32,
    pub baby_type: Option<String>,
    pub min_age_for_baby: i32,
    pub max_age_geriatric: i32,
    pub udder: bool,
    pub female: bool,
    pub male: bool,
    pub always_flee_humans: bool,
    pub flee_zombies: bool,
    pub can_be_attached: bool,
    pub can_be_transported: bool,
    pub hunger_multiplier: f32,
    pub thirst_multiplier: f32,
    pub health_loss_multiplier: f32,
    pub wander_mul: f32,
    pub idle_type_nbr: i32,
    pub eating_type_nbr: i32,
    pub sitting_type_nbr: i32,
    pub eat_from_mother: bool,
    pub periodic_run: bool,
    pub pregnant_period: i32,
    pub eat_grass: bool,
    pub sit_randomly: bool,
    pub eat_type_trough: Option<Vec<String>>,
    pub can_be_milked: bool,
    pub min_baby: i32,
    pub max_baby: i32,
    pub idle_emote_chance: i32,
    pub eggs_per_day: i32,
    pub egg_type: Option<String>,
    pub fertilized_time_max: i32,
    pub time_to_hatch: i32,
    pub can_be_picked: bool,
    pub hutches: Option<Vec<String>>,
    pub enter_hutch_time: i32,
    pub exit_hutch_time: i32,
    pub genes: Option<Vec<String>>,
    pub min_milk: f32,
    pub max_milk: f32,
    pub max_wool: f32,
    pub min_weight: f32,
    pub max_weight: f32,
    pub carcass_item: Option<String>,
    pub attack_dist: i32,
    pub attack_timer: i32,
    pub dont_attack_other_male: bool,
    pub can_be_feed_by_hand: bool,
    pub base_dmg: f32,
    pub milk_anim_preset: Option<String>,
    pub feed_by_hand_type: Option<Vec<String>>,
    pub trailer_base_size: f32,
    pub can_be_pet: bool,
    pub attack_back: bool,
    pub collision_size: f32,
    pub base_encumbrance: f32,
    pub mating_period_start: i32,
    pub mating_period_end: i32,
    pub time_before_next_pregnancy: i32,
    pub thirst_hunger_trigger: f32,
    pub collidable: bool,
    pub can_thump: bool,
    pub wild: bool,
    pub spotting_dist: i32,
    pub group: Option<String>,
    pub can_be_alerted: bool,
    pub dung: Option<String>,
    pub attack_if_stressed: bool,
    pub happy_anim: i32,
    pub rope_bone: Option<String>,
    pub min_clutch_size: i32,
    pub max_clutch_size: i32,
    pub lay_egg_period_start: i32,
    pub stress_above_ground: bool,
    pub can_climb_stairs: bool,
    pub stress_under_rain: bool,
    pub can_climb_fences: bool,
    pub need_mom: bool,
    pub can_be_domesticated: bool,
    pub dung_chance_per_day: i32,
    pub hunger_boost: f32,
    pub thirst_boost: f32,
    pub dist_to_eat: f32,
    pub knockdown_attack: bool,
    pub min_body_part: i32,
    pub can_do_laceration: bool,
    pub max_blood: f32,
    pub min_blood: f32,
    pub litter_eat_together: bool,
    pub add_tracking_xp: bool,
    pub corpse_size: f32,
    pub corpse_length: f32,
    pub idle_sound_radius: f32,
    pub idle_sound_volume: f32,
    pub wild_flee_time_until_dead_timer: f32,
    pub can_be_killed_without_weapon: bool,
    pub feed_by_hand_anim: Option<String>,
    pub stages: Vec<AnimalGrowStage>,
    pub breeds: Vec<Rc<AnimalBreed>>,
}

impl Default for AnimalDefinitions {
    fn default() -> Self {
        AnimalDefinitions {
            animal_type_str: None,
            body_model_str: None,
            body_model_skel_no_head_str: None,
            body_model_fleece_str: None,
            body_model_skel_str: None,
            body_model_headless_str: None,
            texture_skeleton: None,
            texture_skeleton_bloody: None,
            texture_rotten: None,
            texture_skinned: None,
            animset: None,
            mate: None,
            shadoww: 0.0,
            shadowfm: 0.0,
            shadowbm: 0.0,
            turn_delta: 0.8,
            animal_size: 0.0,
            min_size: 0.0,
            max_size: 0.0,
            min_age: 0,
            min_enclosure_size: 0,
            baby_type: None,
            min_age_for_baby: 0,
            max_age_geriatric: 0,
            udder: false,
            female: false,
            male: false,
            always_flee_humans: true,
            flee_zombies: true,
            can_be_attached: false,
            can_be_transported: false,
            hunger_multiplier: 0.0,
            thirst_multiplier: 0.0,
            health_loss_multiplier: 0.05,
            wander_mul: 400.0,
            idle_type_nbr: 0,
            eating_type_nbr: 0,
            sitting_type_nbr: 0,
            eat_from_mother: false,
            periodic_run: false,
            pregnant_period: 0,
            eat_grass: false,
            sit_randomly: false,
            eat_type_trough: None,
            can_be_milked: false,
            min_baby: 1,
            max_baby: 1,
            idle_emote_chance: 1000,
            eggs_per_day: 0,
            egg_type: None,
            fertilized_time_max: 0,
            time_to_hatch: 0,
            can_be_picked: true,
            hutches: None,
            enter_hutch_time: 0,
            exit_hutch_time: 0,
            genes: None,
            min_milk: 0.0,
            max_milk: 0.0,
            max_wool: 0.0,
            min_weight: 10.0,
            max_weight: 100.0,
            carcass_item: None,
            attack_dist: 1,
            attack_timer: 1000,
            dont_attack_other_male: false,
            can_be_feed_by_hand: false,
            base_dmg: 0.5,
            milk_anim_preset: None,
            feed_by_hand_type: None,
            trailer_base_size: 0.0,
            can_be_pet: false,
            attack_back: false,
            collision_size: 0.0,
            base_encumbrance: 1.0,
            mating_period_start: 0,
            mating_period_end: 0,
            time_before_next_pregnancy: 0,
            thirst_hunger_trigger: 0.1,
            collidable: true,
            can_thump: true,
            wild: false,
            spotting_dist: 10,
            group: None,
            can_be_alerted: false,
            dung: None,
            attack_if_stressed: false,
            happy_anim: 0,
            rope_bone: Some("Bip01_Head".into()),
            min_clutch_size: -1,
            max_clutch_size: -1,
            lay_egg_period_start: -1,
            stress_above_ground: false,
            can_climb_stairs: false,
            stress_under_rain: false,
            can_climb_fences: false,
            need_mom: true,
            can_be_domesticated: true,
            dung_chance_per_day: 50,
            hunger_boost: 1.0,
            thirst_boost: 1.0,
            dist_to_eat: 2.0,
            knockdown_attack: false,
            min_body_part: 0,
            can_do_laceration: false,
            max_blood: 0.0,
            min_blood: 0.0,
            litter_eat_together: false,
            add_tracking_xp: true,
            corpse_size: 1.0,
            corpse_length: 1.0,
            idle_sound_radius: 0.0,
            idle_sound_volume: 0.0,
            wild_flee_time_until_dead_timer: 0.0,
            can_be_killed_without_weapon: false,
            feed_by_hand_anim: Some("AnimalLureHigh".into()),
            stages: Default::default(),
            breeds: Default::default(),
        }
    }
}

/// zombie.characters.animals.datas.AnimalBreed
#[derive(Default, Clone, Debug)]
pub struct AnimalBreed {
    pub name: Option<String>,
    pub texture: Option<Vec<String>>,
    pub texture_male: Option<String>,
    pub texture_baby: Option<String>,
    pub min_weight_bonus: i32,
    pub max_weight_bonus: i32,
    pub milk_type: Option<String>,
    pub wool_type: Option<String>,
    pub inv_icon_male: Option<String>,
    pub inv_icon_female: Option<String>,
    pub inv_icon_baby: Option<String>,
    pub inv_icon_male_dead: Option<String>,
    pub inv_icon_female_dead: Option<String>,
    pub inv_icon_baby_dead: Option<String>,
    pub inv_icon_male_skel: Option<String>,
    pub inv_icon_female_skel: Option<String>,
    pub inv_icon_baby_skel: Option<String>,
    pub leather: Option<String>,
    pub head_item: Option<String>,
    pub feather_item: Option<String>,
    pub max_feather: i32,
    pub rotten_texture: Option<String>,
    pub forced_genes: Option<JavaHashMap<ForcedGenes>>,
    pub sounds: JavaHashMap<Sound>,
}

/// zombie.characters.animals.datas.AnimalBreed.ForcedGenes
#[derive(Clone, Debug, Default)]
pub struct ForcedGenes {
    pub name: String,
    pub min_value: f32,
    pub max_value: f32,
}

/// zombie.characters.animals.datas.AnimalBreed.Sound
#[derive(Clone, Debug)]
pub struct Sound {
    pub id: String,
    pub sound_name: Option<String>,
    pub interval_min: i32,
    pub interval_max: i32,
    pub slot: Option<String>,
    pub priority: i32,
}

impl Sound {
    /// zombie.characters.animals.datas.AnimalBreed.Sound.isIntervalValid
    pub fn is_interval_valid(&self) -> bool {
        self.interval_min >= 0 && self.interval_min <= self.interval_max
    }
}

/// zombie.characters.animals.datas.AnimalGrowStage
#[derive(Clone, Debug, Default)]
pub struct AnimalGrowStage {
    pub age_to_grow: i32,
    pub next_stage: Option<String>,
    pub next_stage_male: Option<String>,
    pub stage: String,
}

/// `(KahluaTableImpl) value`
pub(super) fn table(value: &Object) -> Result<&TableRef, String> {
    match value {
        Object::Table(t) => Ok(t),
        o => Err(format!(
            "java.lang.ClassCastException: {} cannot be cast to KahluaTableImpl",
            o.java_to_string()
        )),
    }
}

/// `Float.parseFloat`
pub(super) fn float(s: &str) -> Result<f32, String> {
    java::parse_float(s)
        .ok_or_else(|| format!("java.lang.NumberFormatException: For input string: \"{s}\""))
}

/// `Boolean.parseBoolean`
pub(super) fn boolean(s: &str) -> bool {
    java::equals_ignore_case(s, "true")
}

/// `Integer.parseInt(split[i])`
fn int(s: Option<&String>) -> Result<i32, String> {
    let s = s.ok_or("java.lang.ArrayIndexOutOfBoundsException")?;
    java::parse_int(s)
        .ok_or_else(|| format!("java.lang.NumberFormatException: For input string: \"{s}\""))
}

/// `Arrays.asList(s.split(","))`
fn list(s: &str) -> Vec<String> {
    java::split_char(s, ',')
        .into_iter()
        .map(String::from)
        .collect()
}

/// zombie.characters.animals.AnimalDefinitions.loadAnimalDefinitions, after the genome: `definitions` is the global
/// `AnimalDefinitions`. The map's order is the original's.
pub fn load_animal_definitions(
    definitions: Option<&TableRef>,
) -> Result<JavaHashMap<Rc<AnimalDefinitions>>, String> {
    let mut animal_defs = JavaHashMap::default();
    let Some(definitions) = definitions else {
        return Ok(animal_defs);
    };
    let animals = KahluaTableImpl::rawget_table(definitions, "animals")
        .map_err(|e| format!("{e:?}"))?
        .ok_or("java.lang.NullPointerException: AnimalDefinitions.animals")?;
    for (name, animal) in KahluaTableImpl::iterate_snapshot(&animals) {
        let name = name.java_to_string();
        let mut def = AnimalDefinitions {
            animal_type_str: Some(name.clone()),
            ..AnimalDefinitions::default()
        };
        for (key, value) in KahluaTableImpl::iterate_snapshot(table(&animal)?) {
            let key = key.java_to_string();
            let is = |k: &str| java::equals_ignore_case(k, &key);
            let value_str = value.java_to_string();
            let value_str = java::trim(&value_str);
            if is("bodyModel") {
                def.body_model_str = Some(value.java_to_string());
            }
            if is("bodyModelFleece") {
                def.body_model_fleece_str = Some(value.java_to_string());
            }
            if is("bodyModelHeadless") {
                def.body_model_headless_str = Some(value.java_to_string());
            }
            if is("bodyModelSkelNoHead") {
                def.body_model_skel_no_head_str = Some(value.java_to_string());
            }
            if is("textureSkeleton") {
                def.texture_skeleton = Some(value.java_to_string());
            }
            if is("textureSkeletonBloody") {
                def.texture_skeleton_bloody = Some(value.java_to_string());
            }
            if is("textureRotten") {
                def.texture_rotten = Some(value.java_to_string());
            }
            if is("textureSkinned") {
                def.texture_skinned = Some(value.java_to_string());
            }
            if is("bodyModelSkel") {
                def.body_model_skel_str = Some(value.java_to_string());
            }
            if is("carcassItem") {
                def.carcass_item = Some(value_str.to_string());
            }
            if is("corpseSize") {
                def.corpse_size = float(value_str)?;
            }
            if is("corpseLength") {
                def.corpse_length = float(value_str)?;
            }
            if is("idleSoundRadius") {
                def.idle_sound_radius = float(value_str)?;
            }
            if is("idleSoundVolume") {
                def.idle_sound_volume = float(value_str)?;
            }
            if is("wildFleeTimeUntilDeadTimer") {
                def.wild_flee_time_until_dead_timer = float(value_str)?;
            }
            if is("maxBlood") {
                def.max_blood = float(value_str)?;
            }
            if is("minBlood") {
                def.min_blood = float(value_str)?;
            }
            if is("milkAnimPreset") {
                def.milk_anim_preset = Some(value_str.to_string());
            }
            if is("animset") {
                def.animset = Some(value_str.to_string());
            }
            if is("ropeBone") {
                def.rope_bone = Some(value_str.to_string());
            }
            if is("mate") {
                def.mate = Some(value_str.to_string());
            }
            if is("dung") {
                def.dung = Some(value_str.to_string());
            }
            if is("shadoww") {
                def.shadoww = float(value_str)?;
            }
            if is("shadowfm") {
                def.shadowfm = float(value_str)?;
            }
            if is("shadowbm") {
                def.shadowbm = float(value_str)?;
            }
            if is("turnDelta") {
                def.turn_delta = float(value_str)?;
            }
            if is("animalSize") {
                def.animal_size = float(value_str)?;
            }
            if is("minSize") {
                def.min_size = float(value_str)?;
            }
            if is("maxSize") {
                def.max_size = float(value_str)?;
            }
            if is("hungerMultiplier") {
                def.hunger_multiplier = float(value_str)?;
            }
            if is("thirstMultiplier") {
                def.thirst_multiplier = float(value_str)?;
            }
            if is("healthLossMultiplier") {
                def.health_loss_multiplier = float(value_str)?;
            }
            if is("wanderMul") {
                def.wander_mul = float(value_str)?;
            }
            if is("minEnclosureSize") {
                def.min_enclosure_size = float(value_str)? as i32;
            }
            if is("happyAnim") {
                def.happy_anim = float(value_str)? as i32;
            }
            if is("minAge") {
                def.min_age = float(value_str)? as i32;
            }
            if is("minAgeForBaby") {
                def.min_age_for_baby = float(value_str)? as i32;
            }
            if is("attackDist") {
                def.attack_dist = float(value_str)? as i32;
            }
            if is("attackTimer") {
                def.attack_timer = float(value_str)? as i32;
            }
            if is("timeBeforeNextPregnancy") {
                def.time_before_next_pregnancy = float(value_str)? as i32;
            }
            if is("spottingDist") {
                def.spotting_dist = float(value_str)? as i32;
            }
            if is("dungChancePerDay") {
                def.dung_chance_per_day = float(value_str)? as i32;
            }
            if is("minBodyPart") {
                def.min_body_part = float(value_str)? as i32;
            }
            if is("minClutchSize") {
                def.min_clutch_size = float(value_str)? as i32;
            }
            if is("maxClutchSize") {
                def.max_clutch_size = float(value_str)? as i32;
            }
            if is("layEggPeriodStart") {
                def.lay_egg_period_start = float(value_str)? as i32;
            }
            if is("matingPeriodStart") {
                def.mating_period_start = float(value_str)? as i32;
            }
            if is("matingPeriodEnd") {
                def.mating_period_end = float(value_str)? as i32;
            }
            if is("babyType") {
                def.baby_type = Some(value_str.to_string());
            }
            if is("group") {
                def.group = Some(value_str.to_string());
            }
            if is("eggType") {
                def.egg_type = Some(value_str.to_string());
            }
            if is("maxAgeGeriatric") {
                def.max_age_geriatric = float(value_str)? as i32;
            }
            if is("idleEmoteChance") {
                def.idle_emote_chance = float(value_str)? as i32;
            }
            if is("eggsPerDay") {
                def.eggs_per_day = float(value_str)? as i32;
            }
            if is("fertilizedTimeMax") {
                def.fertilized_time_max = float(value_str)? as i32;
            }
            if is("timeToHatch") {
                def.time_to_hatch = float(value_str)? as i32;
            }
            if is("enterHutchTime") {
                def.enter_hutch_time = float(value_str)? as i32;
            }
            if is("exitHutchTime") {
                def.exit_hutch_time = float(value_str)? as i32;
            }
            if is("idleTypeNbr") {
                def.idle_type_nbr = float(value_str)? as i32;
            }
            if is("eatingTypeNbr") {
                def.eating_type_nbr = float(value_str)? as i32;
            }
            if is("sittingTypeNbr") {
                def.sitting_type_nbr = float(value_str)? as i32;
            }
            if is("pregnantPeriod") {
                def.pregnant_period = float(value_str)? as i32;
            }
            if is("minWeight") {
                def.min_weight = float(value_str)?;
            }
            if is("maxWeight") {
                def.max_weight = float(value_str)?;
            }
            if is("litterEatTogether") {
                def.litter_eat_together = boolean(value_str);
            }
            if is("udder") {
                def.udder = boolean(value_str);
            }
            if is("female") {
                def.female = boolean(value_str);
            }
            if is("male") {
                def.male = boolean(value_str);
            }
            if is("addTrackingXp") {
                def.add_tracking_xp = boolean(value_str);
            }
            if is("fleeZombies") {
                def.flee_zombies = boolean(value_str);
            }
            if is("stressAboveGround") {
                def.stress_above_ground = boolean(value_str);
            }
            if is("stressUnderRain") {
                def.stress_under_rain = boolean(value_str);
            }
            if is("canClimbFences") {
                def.can_climb_fences = boolean(value_str);
            }
            if is("needMom") {
                def.need_mom = boolean(value_str);
            }
            if is("canBeDomesticated") {
                def.can_be_domesticated = boolean(value_str);
            }
            if is("knockdownAttack") {
                def.knockdown_attack = boolean(value_str);
            }
            if is("canDoLaceration") {
                def.can_do_laceration = boolean(value_str);
            }
            if is("canClimbStairs") {
                def.can_climb_stairs = boolean(value_str);
            }
            if is("canBeAlerted") {
                def.can_be_alerted = boolean(value_str);
            }
            if is("attackIfStressed") {
                def.attack_if_stressed = boolean(value_str);
            }
            if is("alwaysFleeHumans") {
                def.always_flee_humans = boolean(value_str);
            }
            if is("canBeAttached") {
                def.can_be_attached = boolean(value_str);
            }
            if is("canBeTransported") {
                def.can_be_transported = boolean(value_str);
            }
            if is("eatFromMother") {
                def.eat_from_mother = boolean(value_str);
            }
            if is("periodicRun") {
                def.periodic_run = boolean(value_str);
            }
            if is("eatGrass") {
                def.eat_grass = boolean(value_str);
            }
            if is("sitRandomly") {
                def.sit_randomly = boolean(value_str);
            }
            if is("canBeMilked") {
                def.can_be_milked = boolean(value_str);
            }
            if is("canBePicked") {
                def.can_be_picked = boolean(value_str);
            }
            if is("collidable") {
                def.collidable = boolean(value_str);
            }
            if is("canThump") {
                def.can_thump = boolean(value_str);
            }
            if is("wild") {
                def.wild = boolean(value_str);
            }
            if is("dontAttackOtherMale") {
                def.dont_attack_other_male = boolean(value_str);
            }
            if is("canBePet") {
                def.can_be_pet = boolean(value_str);
            }
            if is("attackBack") {
                def.attack_back = boolean(value_str);
            }
            if is("canBeFeedByHand") {
                def.can_be_feed_by_hand = boolean(value_str);
            }
            if is("eatTypeTrough") {
                def.eat_type_trough = Some(list(value_str));
            }
            if is("hutches") {
                def.hutches = Some(list(value_str));
            }
            if is("feedByHandType") {
                def.feed_by_hand_type = Some(list(value_str));
            }
            if is("collisionSize") {
                def.collision_size = float(value_str)?;
            }
            if is("thirstHungerTrigger") {
                def.thirst_hunger_trigger = float(value_str)?;
            }
            if is("hungerBoost") {
                def.hunger_boost = float(value_str)?;
            }
            if is("thirstBoost") {
                def.thirst_boost = float(value_str)?;
            }
            if is("distToEat") {
                def.dist_to_eat = float(value_str)?;
            }
            if is("babyNbr") {
                let split = list(value_str);
                def.min_baby = int(split.first())?;
                def.max_baby = int(split.get(1))?;
            }
            if is("maxMilk") {
                def.max_milk = float(value_str)?;
            }
            if is("baseDmg") {
                def.base_dmg = float(value_str)?;
            }
            if is("minMilk") {
                def.min_milk = float(value_str)?;
            }
            if is("trailerBaseSize") {
                def.trailer_base_size = float(value_str)?;
            }
            if is("maxWool") {
                def.max_wool = float(value_str)?;
            }
            if is("baseEncumbrance") {
                def.base_encumbrance = float(value_str)?;
            }
            if is("stages") {
                def.stages.extend(load_stages(&value)?);
            }
            if is("breeds") {
                def.breeds.extend(load_breeds(&value)?);
            }
            if is("genes") {
                def.genes = Some(load_genes(&value)?);
            }
            if is("canBeKilledWithoutWeapon") {
                def.can_be_killed_without_weapon = boolean(value_str);
            }
            if is("feedByHandAnim") {
                def.feed_by_hand_anim = Some(value_str.to_string());
            }
        }
        animal_defs.put(name, Rc::new(def));
    }
    Ok(animal_defs)
}

/// zombie.characters.animals.AnimalDefinitions.loadGenes
fn load_genes(genes: &Object) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for (_, value) in KahluaTableImpl::iterate_snapshot(table(genes)?) {
        let value = value.java_to_string();
        let value = java::trim(&value).to_string();
        if !out.contains(&value) {
            out.push(value);
        }
    }
    Ok(out)
}

/// zombie.characters.animals.AnimalDefinitions.loadBreeds
fn load_breeds(breeds: &Object) -> Result<Vec<Rc<AnimalBreed>>, String> {
    let mut out = Vec::new();
    for (name, value) in KahluaTableImpl::iterate_snapshot(table(breeds)?) {
        let mut breed = AnimalBreed {
            name: Some(name.java_to_string()),
            ..AnimalBreed::default()
        };
        for (key, value) in KahluaTableImpl::iterate_snapshot(table(&value)?) {
            let key = key.java_to_string();
            let is = |k: &str| java::equals_ignore_case(k, &key);
            let value_str = &value.java_to_string();
            if is("texture") {
                breed.texture = Some(list(value_str));
            }
            if is("textureMale") {
                breed.texture_male = Some(value_str.to_string());
            }
            if is("textureBaby") {
                breed.texture_baby = Some(value_str.to_string());
            }
            if is("milkType") {
                breed.milk_type = Some(value_str.to_string());
            }
            if is("woolType") {
                breed.wool_type = Some(value_str.to_string());
            }
            if is("forcedGenes") {
                breed.forced_genes = Some(load_forced_genes(&value)?);
            }
            if is("invIconMale") {
                breed.inv_icon_male = Some(value_str.to_string());
            }
            if is("invIconFemale") {
                breed.inv_icon_female = Some(value_str.to_string());
            }
            if is("invIconBaby") {
                breed.inv_icon_baby = Some(value_str.to_string());
            }
            if is("invIconMaleDead") {
                breed.inv_icon_male_dead = Some(value_str.to_string());
            }
            if is("invIconFemaleDead") {
                breed.inv_icon_female_dead = Some(value_str.to_string());
            }
            if is("invIconBabyDead") {
                breed.inv_icon_baby_dead = Some(value_str.to_string());
            }
            if is("invIconMaleSkel") {
                breed.inv_icon_male_skel = Some(value_str.to_string());
            }
            if is("invIconFemaleSkel") {
                breed.inv_icon_female_skel = Some(value_str.to_string());
            }
            if is("invIconBabySkel") {
                breed.inv_icon_baby_skel = Some(value_str.to_string());
            }
            if is("leather") {
                breed.leather = Some(value_str.to_string());
            }
            if is("headItem") {
                breed.head_item = Some(value_str.to_string());
            }
            if is("featherItem") {
                breed.feather_item = Some(value_str.to_string());
            }
            if is("maxFeather") {
                breed.max_feather = float(value_str)? as i32;
            }
            if is("sounds") {
                breed.sounds = load_sounds(&value)?;
            }
            if is("rottenTexture") {
                breed.rotten_texture = Some(value_str.to_string());
            }
        }
        out.push(Rc::new(breed));
    }
    Ok(out)
}

/// zombie.characters.animals.datas.AnimalBreed.loadForcedGenes
fn load_forced_genes(def: &Object) -> Result<JavaHashMap<ForcedGenes>, String> {
    let mut out = JavaHashMap::default();
    for (name, value) in KahluaTableImpl::iterate_snapshot(table(def)?) {
        let mut gene = ForcedGenes {
            name: java::to_lower_case(&name.java_to_string()),
            ..ForcedGenes::default()
        };
        for (key, value) in KahluaTableImpl::iterate_snapshot(table(&value)?) {
            let key = key.java_to_string();
            if java::equals_ignore_case("minValue", &key) {
                gene.min_value = float(&value.java_to_string())?;
            }
            if java::equals_ignore_case("maxValue", &key) {
                gene.max_value = float(&value.java_to_string())?;
            }
        }
        out.put(gene.name.clone(), gene);
    }
    Ok(out)
}

/// zombie.characters.animals.datas.AnimalBreed.loadSounds
fn load_sounds(sounds: &Object) -> Result<JavaHashMap<Sound>, String> {
    let mut out = JavaHashMap::default();
    for (id, value) in KahluaTableImpl::iterate_snapshot(table(sounds)?) {
        let Object::Table(t) = &value else {
            continue;
        };
        let string = |key| KahluaTableImpl::rawget_str(t, key).map_err(|e| format!("{e:?}"));
        let int = |key| KahluaTableImpl::rawget_int_of(t, key).map_err(|e| format!("{e:?}"));
        let id = java::to_lower_case(&id.java_to_string());
        let sound = Sound {
            id: id.clone(),
            sound_name: string("name")?,
            interval_min: int("intervalMin")?,
            interval_max: int("intervalMax")?,
            slot: discard_null_or_whitespace(string("slot")?),
            priority: int("priority")?.max(0),
        };
        out.put(id, sound);
    }
    Ok(out)
}

/// zombie.characters.animals.AnimalDefinitions.loadStages
fn load_stages(stages: &Object) -> Result<Vec<AnimalGrowStage>, String> {
    let mut out = Vec::new();
    for (name, value) in KahluaTableImpl::iterate_snapshot(table(stages)?) {
        let mut stage = AnimalGrowStage {
            stage: name.java_to_string(),
            ..AnimalGrowStage::default()
        };
        for (key, value) in KahluaTableImpl::iterate_snapshot(table(&value)?) {
            let key = key.java_to_string();
            let is = |k: &str| java::equals_ignore_case(k, &key);
            let value_str = value.java_to_string();
            if is("ageToGrow") {
                stage.age_to_grow = float(&value_str)? as i32;
            }
            if is("nextStage") {
                stage.next_stage = Some(value_str.clone());
            }
            if is("nextStageMale") {
                stage.next_stage_male = Some(value_str);
            }
        }
        out.push(stage);
    }
    Ok(out)
}

impl AnimalBreed {
    /// zombie.characters.animals.datas.AnimalBreed.getSound
    pub fn get_sound(&self, id: Option<&str>) -> Option<&Sound> {
        let id = id.filter(|s| !is_null_or_whitespace(Some(s)))?;
        self.sounds.get(&java::to_lower_case(id))
    }
}

impl AnimalDefinitions {
    /// zombie.characters.animals.AnimalDefinitions.getBreedByName
    pub fn get_breed_by_name(&self, name: &str) -> Option<&Rc<AnimalBreed>> {
        self.breeds.iter().find(|b| b.name.as_deref() == Some(name))
    }

    /// zombie.characters.animals.AnimalDefinitions.isInsideHutchTime; a null or negative hour is the clock's
    pub fn is_inside_hutch_time(&self, hour: Option<i32>, clock: i32) -> bool {
        let hour = hour.filter(|h| *h >= 0).unwrap_or(clock);
        let (enter, exit) = (self.enter_hutch_time, self.exit_hutch_time);
        if enter < exit {
            hour >= enter && hour < exit
        } else {
            hour < exit || hour >= enter
        }
    }

    /// zombie.characters.animals.AnimalDefinitions.getGrowStage
    pub fn get_grow_stage(&self) -> Option<&AnimalGrowStage> {
        (self.stages.iter()).find(|s| Some(&s.stage) == self.animal_type_str.as_ref())
    }

    /// zombie.characters.animals.AnimalDefinitions.isBaby
    pub fn is_baby(&self) -> bool {
        self.get_grow_stage()
            .is_some_and(|s| s.next_stage.is_some())
    }
}
