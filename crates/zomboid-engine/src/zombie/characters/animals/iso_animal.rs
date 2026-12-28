//! zombie.characters.animals.IsoAnimal as plain state: what a save holds of an animal, its genes, its `AnimalData` and
//! the rules that only read them. Ownership restructured: the object the world and the Lua hold, with its targets,
//! square, path and animation, is `live/mod.rs`; the virtual animals of the map keep this state.
use std::rc::Rc;

use super::animal_data::{AnimalData, AnimalEnv};
use super::animal_definitions::{AnimalBreed, AnimalDefinitions};
use super::animal_gene::{
    check_genetic_disorder, init_genes_from_parents, init_genome, AnimalGene, FullGenome, Rand,
};
use super::animal_genome_definitions::Genome;
use crate::java::{self, JavaHashMap, JavaIntHashMap};
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, LuaValue};
use crate::zombie::characters::stats::{CharacterStat, Stats};
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_directions::IsoDirections;

/// `IsoObject.factoryGetClassID("Animal")`
pub const CLASS_ID: i8 = 36;

/// `AnimalDefinitions.animalDefs` and the statics of AnimalGenomeDefinitions
#[derive(Clone, Copy)]
pub struct AnimalDefs<'a> {
    pub defs: &'a JavaHashMap<Rc<AnimalDefinitions>>,
    pub genome: &'a Genome,
}

impl AnimalDefs<'_> {
    /// zombie.characters.animals.AnimalDefinitions.getDef(String)
    pub fn get_def(&self, kind: &str) -> Option<Rc<AnimalDefinitions>> {
        self.defs.get(kind).cloned()
    }
}

/// zombie.characters.animals.IsoAnimal (the fields named in the module's note)
#[derive(Clone, Debug)]
pub struct IsoAnimal {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// `getForwardIsoDirection()`
    pub dir: IsoDirections,
    /// `type`
    pub kind: Option<String>,
    pub adef: Rc<AnimalDefinitions>,
    pub data: AnimalData,
    pub stats: Stats,
    pub health: f32,
    pub hours_survived: f64,
    /// `getDescriptor().isFemale()`
    pub female: bool,
    pub animal_id: i32,
    pub item_id: i32,
    pub custom_name: Option<String>,
    /// `getModData()`: the saved form (the live object holds the table the Lua writes)
    pub mod_data: KahluaTable,
    pub full_genome: FullGenome,
    pub genetic_disorder: Vec<String>,
    /// `animalZone.id`, (0, 0) for none
    pub animal_zone_id: (i64, i64),
    pub move_forward_on_zone: bool,
    pub attach_back_to_mother: i32,
    /// `mother.animalId`, when it has a mother
    pub mother: Option<i32>,
    pub mother_id: i32,
    /// `attachBackToTreeX`, `attachBackToTreeY`: `None` for INVALID_SQUARE_XY
    pub attach_back_to_tree: Option<(i32, i32)>,
    pub time_since_last_update: i64,
    pub milk_removed: i32,
    pub stress_level: f32,
    /// `playerAcceptanceList`, by the player's online id (a Short hashes as its int)
    pub player_acceptance_list: JavaIntHashMap<f32>,
    pub virtual_id: f64,
    pub migration_group: Option<String>,
    pub on_hook: bool,
    /// The square of `hook`, when it hangs on one
    pub hook_square: Option<(i32, i32, i32)>,
    pub attach_back_to_hook: (i32, i32, i32),
    pub pet_timer: f32,
    pub wild: bool,
    /// `getOnlineID()`
    pub online_id: i16,
    pub invincible: bool,
    pub small_enclosure: bool,
    pub from_meta: bool,
    pub should_be_skeleton: bool,
    pub road_kill: bool,
    /// `getStateEventDelayTimer()`
    pub state_event_delay_timer: f32,
    /// `getAnimalVisual().getSkinTexture()`
    pub skin_texture: Option<String>,
    /// `getAnimalVisual().animalRotStage`
    pub animal_rot_stage: i32,
}

/// The draws of the constructors every animal goes through: `new SurvivorDesc()` (doStats), `patience` of
/// IsoGameCharacter and the bare hands of IsoLivingCharacter (the outfit seed of Item.InstanceItem and the id of the item);
/// no animal reads what they give.
fn constructor_draws(rand: &mut Rand) {
    for _ in 0..6 {
        rand.next(2);
    }
    rand.next_range(20, 150);
    rand.next(i32::MAX);
    rand.next(2_146_250_223);
}

/// `adef.breeds.get(Rand.Next(0, adef.breeds.size() + 1))`: one past the end is an exception, as in the original
fn random_breed(adef: &AnimalDefinitions, rand: &mut Rand) -> Result<Rc<AnimalBreed>, String> {
    let i = rand.next_range(0, adef.breeds.len() as i32 + 1);
    let breed = adef.breeds.get(i as usize).cloned();
    breed.ok_or_else(|| format!("java.lang.IndexOutOfBoundsException: Index {i}"))
}

impl IsoAnimal {
    /// zombie.characters.animals.IsoAnimal(cell, x, y, z, type, breed) without the world's checks
    /// (`checkForChickenpocalypse`, `checkForWater`), which the caller makes: a null `breed` is drawn.
    pub fn new(
        (x, y, z): (i32, i32, i32),
        kind: &str,
        breed: Option<Rc<AnimalBreed>>,
        skeleton: bool,
        defs: AnimalDefs,
        env: &AnimalEnv,
        rand: &mut Rand,
    ) -> Result<Self, String> {
        constructor_draws(rand);
        Self::placed((x, y, z), kind, breed, skeleton, defs, env, rand)
    }

    /// zombie.characters.animals.IsoAnimal(cell, x, y, z, type, breedName): a null or empty name is any breed, an
    /// unknown one is a null breed
    pub fn new_of_breed(
        at: (i32, i32, i32),
        kind: &str,
        breed_name: Option<&str>,
        defs: AnimalDefs,
        env: &AnimalEnv,
        rand: &mut Rand,
    ) -> Result<Self, String> {
        let adef = defs.get_def(kind);
        let adef = adef.ok_or_else(|| format!("{kind} is not a valid Animal Type."))?;
        let Some(name) = breed_name.filter(|n| !n.is_empty()) else {
            constructor_draws(rand);
            // AnimalDefinitions.getRandomBreed
            let breed = adef
                .breeds
                .get(rand.next_range(0, adef.breeds.len() as i32) as usize);
            let breed = breed.ok_or("java.lang.IndexOutOfBoundsException")?.clone();
            return Self::placed(at, kind, Some(breed), false, defs, env, rand);
        };
        let breed = adef.get_breed_by_name(name).cloned();
        Self::new(at, kind, breed, false, defs, env, rand)
    }

    /// What the constructors do after `super(...)`
    fn placed(
        (x, y, z): (i32, i32, i32),
        kind: &str,
        breed: Option<Rc<AnimalBreed>>,
        skeleton: bool,
        defs: AnimalDefs,
        env: &AnimalEnv,
        rand: &mut Rand,
    ) -> Result<Self, String> {
        let mut a = Self::init_type(kind, breed, skeleton, defs, env, rand)?;
        (a.x, a.y, a.z) = (x as f32 + 0.5, y as f32 + 0.5, z as f32);
        a.dir = IsoDirections::get_random(rand);
        Ok(a)
    }

    /// zombie.characters.animals.IsoAnimal.addBaby, without `addToWorld` or the mother's vehicle, which the caller
    /// does; `None` for an animal without a baby type. The mother's list of babies is the live object's.
    pub fn add_baby(
        &mut self,
        defs: AnimalDefs,
        env: &AnimalEnv,
        rand: &mut Rand,
    ) -> Result<Option<IsoAnimal>, String> {
        let Some(kind) = self.adef.baby_type.clone() else {
            return Ok(None);
        };
        let baby_def = defs.get_def(&kind);
        let baby_def = baby_def.ok_or("java.lang.NullPointerException: AnimalDefinitions")?;
        let name = self.data.breed.name.as_deref().unwrap_or_default();
        let breed = baby_def.get_breed_by_name(name).cloned();
        let at = (
            pz_math::fastfloor(self.x),
            pz_math::fastfloor(self.y),
            pz_math::fastfloor(self.z),
        );
        let mut baby = IsoAnimal::new(at, &kind, breed, false, defs, env, rand)?;
        let male = self.data.male_genome.as_ref();
        baby.full_genome = init_genes_from_parents(&self.full_genome, male, defs.genome, rand)?;
        check_genetic_disorder(&baby.full_genome, &mut baby.genetic_disorder);
        baby.init_size()?;
        if baby.has_disorder("dieatbirth") {
            baby.set_health(0.0);
        }
        self.data.last_pregnancy_time = env.calendar_millis;
        self.data.male_genome = None;
        self.data.fertilized = false;
        if self.adef.udder {
            self.set_can_have_milk(env, true);
            self.data.last_milk_timer = env.calendar_millis;
        }
        baby.mother = Some(self.animal_id);
        baby.mother_id = self.animal_id;
        baby.invincible = self.invincible;
        Ok(Some(baby))
    }

    /// zombie.characters.animals.IsoAnimal.init with the field initialisers of the class
    fn init_type(
        kind: &str,
        breed: Option<Rc<AnimalBreed>>,
        skeleton: bool,
        defs: AnimalDefs,
        env: &AnimalEnv,
        rand: &mut Rand,
    ) -> Result<Self, String> {
        let adef = defs.get_def(kind);
        let adef = adef.ok_or_else(|| format!("{kind} is not a valid Animal Type."))?;
        // new AnimalData(this, breed)
        let breed = match breed {
            Some(b) => b,
            None => random_breed(&adef, rand)?,
        };
        let female = if adef.female {
            true
        } else if adef.male {
            false
        } else {
            rand.next_bool(2)
        };
        let mut a = IsoAnimal {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            dir: IsoDirections::W,
            kind: Some(kind.to_string()),
            adef,
            data: AnimalData::new(breed),
            stats: Stats::default(),
            health: 1.0,
            hours_survived: 0.0,
            female,
            animal_id: rand.next(10_000),
            item_id: 0,
            custom_name: None,
            mod_data: KahluaTable::default(),
            full_genome: FullGenome::default(),
            genetic_disorder: Vec::new(),
            animal_zone_id: (0, 0),
            move_forward_on_zone: false,
            attach_back_to_mother: 0,
            mother: None,
            mother_id: 0,
            attach_back_to_tree: None,
            time_since_last_update: -1,
            milk_removed: 0,
            stress_level: 0.0,
            player_acceptance_list: JavaIntHashMap::default(),
            virtual_id: 0.0,
            migration_group: None,
            on_hook: false,
            hook_square: None,
            attach_back_to_hook: (0, 0, 0),
            pet_timer: 0.0,
            wild: false,
            online_id: 1,
            invincible: false,
            small_enclosure: false,
            from_meta: false,
            should_be_skeleton: skeleton,
            road_kill: false,
            state_event_delay_timer: 0.0,
            skin_texture: None,
            animal_rot_stage: -1,
        };
        a.init_age();
        let forced = a.data.breed.forced_genes.as_ref();
        if let Some(g) = init_genome(a.adef.genes.as_deref(), forced, defs.genome, rand)? {
            a.full_genome = g;
        }
        check_genetic_disorder(&a.full_genome, &mut a.genetic_disorder);
        a.init_data(env)?;
        a.init_texture(rand)?;
        a.state_event_delay_timer = a.pick_random_wander_interval(env, 0.0, rand);
        a.init_stress(env, rand);
        let wild = a.adef.wild;
        a.set_wild(wild, rand);
        Ok(a)
    }

    /// zombie.characters.animals.IsoAnimal.initAge
    fn init_age(&mut self) {
        self.data.age = 1;
        if self.adef.min_age > 0 {
            self.data.age = self.adef.min_age;
        }
        self.hours_survived = f64::from(self.data.age.wrapping_mul(24));
    }

    /// zombie.characters.animals.IsoAnimal.initTexture
    pub fn init_texture(&mut self, rand: &mut Rand) -> Result<(), String> {
        let breed = self.data.breed.clone();
        let some = |s: &Option<String>| s.as_deref().is_some_and(|s| !s.is_empty());
        self.skin_texture = if self.should_be_skeleton {
            self.adef.texture_skeleton.clone()
        } else if some(&self.adef.texture_skinned) && self.is_skin_removed() {
            self.adef.texture_skinned.clone()
        } else {
            let stage = self.data.current_stage.as_ref();
            let stage = stage.ok_or("java.lang.NullPointerException: AnimalData.currentStage")?;
            if some(&stage.next_stage) && some(&breed.texture_baby) {
                breed.texture_baby.clone()
            } else if self.female {
                let all = breed.texture.as_ref();
                let all = all.ok_or("java.lang.NullPointerException: AnimalBreed.texture")?;
                let i = rand.next_range(0, all.len() as i32);
                let texture = all.get(i as usize);
                Some(
                    texture
                        .ok_or("java.lang.IndexOutOfBoundsException")?
                        .clone(),
                )
            } else {
                breed.texture_male.clone()
            }
        };
        Ok(())
    }

    /// zombie.characters.animals.IsoAnimal.initStress
    fn init_stress(&mut self, env: &AnimalEnv, rand: &mut Rand) {
        let allele = self.used_value("stress");
        let mut base = rand.next_float(0.01, 0.15);
        if allele.is_none() {
            self.stress_level = base;
        }
        let modifier = allele.map_or(1.0, |v| 1.0 - v + 1.0);
        if !self.is_baby() {
            // the product is a double (days) by a float constant widened
            base += (env.world_age_days_since_begin * f64::from(0.005f32)) as f32;
        }
        self.stress_level = modifier * base * 100.0;
        self.stress_level = java::math_min_f32(70.0, self.stress_level);
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.pickRandomWanderInterval
    pub fn pick_random_wander_interval(
        &self,
        env: &AnimalEnv,
        wander_mul_mod: f32,
        rand: &mut Rand,
    ) -> f32 {
        let wander = self.adef.wander_mul - wander_mul_mod;
        let mut interval = rand.next_float(wander, wander * 5.0);
        if self.has_disorder("fidget") {
            interval /= 10.0;
        }
        if env.raining {
            interval *= 3.0;
        }
        interval
    }

    /// zombie.characters.animals.IsoAnimal.setWild
    pub fn set_wild(&mut self, wild: bool, rand: &mut Rand) {
        if wild || self.adef.can_be_domesticated {
            if wild {
                self.stress_level = rand.next_float(50.0, 80.0);
            } else {
                self.migration_group = None;
                self.virtual_id = 0.0;
            }
            self.wild = wild;
        }
    }

    /// zombie.characters.animals.IsoAnimal.setHealth: nothing takes the health of an invincible animal
    #[allow(clippy::neg_cmp_op_on_partial_ord)] // a NaN passes, as in the original
    pub fn set_health(&mut self, health: f32) {
        if !self.invincible || !(health < self.health) {
            self.health = health;
        }
    }

    /// zombie.characters.IsoGameCharacter.isDead
    pub fn is_dead(&self) -> bool {
        self.health <= 0.0
    }

    /// zombie.characters.animals.IsoAnimal.getUsedGene
    pub fn get_used_gene(&self, name: &str) -> Option<&super::animal_allele::AnimalAllele> {
        let gene = self.full_genome.get(&java::to_lower_case(name))?;
        Some(gene.get_used_gene())
    }

    /// `getUsedGene(name).currentValue`
    pub fn used_value(&self, name: &str) -> Option<f32> {
        self.get_used_gene(name).map(|a| a.current_value)
    }

    /// zombie.characters.animals.IsoAnimal.hasGeneticDisorder
    pub fn has_disorder(&self, disorder: &str) -> bool {
        self.genetic_disorder.iter().any(|d| d == disorder)
    }

    /// zombie.characters.animals.IsoAnimal.isBaby (a null stage throws in the original)
    pub fn is_baby(&self) -> bool {
        let stage = self.data.current_stage.as_ref();
        stage.is_some_and(|s| s.next_stage.is_some())
    }

    /// zombie.characters.animals.IsoAnimal.isGeriatric
    pub fn is_geriatric(&self) -> bool {
        if self.adef.max_age_geriatric <= 0 {
            return false;
        }
        let delta = self.get_max_age_geriatric() - self.adef.min_age as f32;
        f64::from(self.get_days_survived()) > f64::from(delta) * 0.8
    }

    /// zombie.characters.animals.IsoAnimal.isSkinRemoved: `getModData().rawgetBool("skinned")`
    pub fn is_skin_removed(&self) -> bool {
        let skinned = self.mod_data.rawget(&LuaValue::String("skinned".into()));
        matches!(skinned, Some(LuaValue::Boolean(true)))
    }

    /// zombie.characters.animals.IsoAnimal.setAgeDebug
    pub fn set_age_debug(&mut self, new_age: i32, env: &AnimalEnv) -> Result<(), String> {
        self.data.age = new_age.max(self.adef.min_age);
        self.hours_survived = f64::from(self.data.age.wrapping_mul(24));
        self.init_data(env)
    }

    /// zombie.characters.animals.IsoAnimal.randomizeAge
    pub fn randomize_age(&mut self, env: &AnimalEnv, rand: &mut Rand) -> Result<(), String> {
        let from = self.adef.min_age_for_baby;
        let to = from
            .wrapping_add(self.current_age_to_grow()?)
            .wrapping_sub(5);
        let age = rand.next_range(from, to);
        self.set_age_debug(age, env)
    }

    /// zombie.characters.animals.IsoAnimal.changeStress
    pub fn change_stress(&mut self, mut inc: f32) {
        if self.invincible && inc < 0.0 {
            return;
        }
        if let Some(allele) = self.used_value("stress") {
            if inc > 0.0 {
                inc *= 1.0 + allele;
            } else {
                inc *= allele;
            }
        }
        if self.has_disorder("highstress") {
            if inc < 0.0 {
                inc *= 10.0;
            } else {
                inc /= 10.0;
            }
        }
        self.stress_level += inc;
        self.stress_level = java::math_min_f32(100.0, java::math_max_f32(0.0, self.stress_level));
    }

    /// zombie.characters.animals.IsoAnimal.getEggGeneMod
    pub fn get_egg_gene_mod(&self) -> f32 {
        match self.used_value("eggSize") {
            Some(_) if self.has_disorder("smalleggs") => 0.1,
            Some(v) => v,
            None => 1.0,
        }
    }

    /// zombie.characters.animals.IsoAnimal.getAcceptanceLevel: drawn the first time a player is met
    pub fn get_acceptance_level(&mut self, online_id: i16, rand: &mut Rand) -> f32 {
        let id = i32::from(online_id);
        if let Some(v) = self.player_acceptance_list.get(id) {
            return *v;
        }
        let v = rand.next_float(0.0, 20.0);
        self.player_acceptance_list.put(id, v);
        v
    }

    /// zombie.characters.animals.IsoAnimal.getPlayerAcceptance
    pub fn get_player_acceptance(&mut self, online_id: i16, rand: &mut Rand) -> f32 {
        if self.player_acceptance_list.is_empty() {
            return 0.0;
        }
        java::math_round_f32(self.get_acceptance_level(online_id, rand)) as f32
    }

    /// zombie.characters.animals.IsoAnimal.addAcceptance: `husbandry` is the player's level
    pub fn add_acceptance(
        &mut self,
        online_id: i16,
        husbandry: i32,
        acceptance: f32,
        rand: &mut Rand,
    ) {
        let mut new_acceptance = self.get_acceptance_level(online_id, rand);
        new_acceptance += acceptance;
        new_acceptance *= 1.0 + husbandry as f32 / 10.0;
        if new_acceptance > 100.0 {
            new_acceptance = 100.0;
        }
        (self.player_acceptance_list).put(i32::from(online_id), new_acceptance);
    }

    /// zombie.characters.animals.IsoAnimal.setDebugAcceptance
    pub fn set_debug_acceptance(&mut self, online_id: i16, acceptance: f32) {
        (self.player_acceptance_list).put(i32::from(online_id), acceptance);
    }

    /// zombie.characters.animals.IsoAnimal.calcDamage
    pub fn calc_damage(&self) -> f32 {
        let mut base_dmg = self.adef.base_dmg;
        if let Some(v) = self.used_value("strength") {
            base_dmg *= v;
        }
        base_dmg
    }

    /// zombie.characters.animals.IsoAnimal.haveEnoughMilkToFeedFrom
    pub fn have_enough_milk_to_feed_from(&self) -> bool {
        f64::from(self.data.milk_qty) >= 0.02
    }

    /// zombie.characters.animals.IsoAnimal.canBeSheared
    pub fn can_be_sheared(&self) -> bool {
        self.data.breed.wool_type.is_some() && self.get_max_wool() > 0.0
    }

    /// zombie.characters.animals.IsoAnimal.readyToBeMilked
    pub fn ready_to_be_milked(&self) -> bool {
        self.data.milk_qty > 1.0 && self.adef.can_be_milked
    }

    /// zombie.characters.animals.IsoAnimal.readyToBeSheared
    pub fn ready_to_be_sheared(&self) -> bool {
        self.data.wool_qty > 1.0 && self.can_be_sheared()
    }

    /// zombie.characters.animals.IsoAnimal.getMeatRatio
    pub fn get_meat_ratio(&self) -> f32 {
        self.used_value("meatRatio").unwrap_or(1.0)
    }

    /// zombie.characters.animals.IsoAnimal.getMinClutchSize, getMaxClutchSize: `size` is the definition's
    pub fn clutch_size_bound(&self, size: i32) -> i32 {
        let modifier = self.used_value("eggClutch").unwrap_or(1.0);
        (size as f32 * modifier) as i32
    }

    /// zombie.characters.animals.IsoAnimal.getBloodQuantity
    pub fn get_blood_quantity(&self) -> f32 {
        let d = &self.adef;
        let weight_perc = (self.data.weight - d.min_weight) / (d.max_weight - self.data.weight);
        (d.min_blood + (d.max_blood - d.min_blood) * weight_perc) / 100.0
    }

    /// zombie.characters.animals.IsoAnimal.getFeatherNumber
    pub fn get_feather_number(&self) -> i32 {
        let breed = &self.data.breed;
        let feathers = breed.feather_item.as_deref().is_some_and(|f| !f.is_empty());
        if !self.is_baby() && feathers && breed.max_feather > 0 {
            (breed.max_feather as f32 * self.data.size) as i32
        } else {
            0
        }
    }

    /// zombie.characters.animals.IsoAnimal.getAnimalTrailerSize
    pub fn get_animal_trailer_size(&self) -> f32 {
        self.adef.trailer_base_size * self.data.size
    }

    /// zombie.characters.animals.IsoAnimal.getNextStageAnimalType: "" without a stage
    pub fn get_next_stage_animal_type(&self) -> Option<String> {
        match &self.data.current_stage {
            None => Some(String::new()),
            Some(s) if self.female => s.next_stage.clone(),
            Some(s) => s.next_stage_male.clone(),
        }
    }

    /// zombie.characters.animals.IsoAnimal.getEatTypePossibleFromHand
    pub fn get_eat_type_possible_from_hand(&self) -> Vec<String> {
        let mut result = Vec::new();
        result.extend(self.adef.feed_by_hand_type.iter().flatten().cloned());
        result.extend(self.adef.eat_type_trough.iter().flatten().cloned());
        let milk = self.data.breed.milk_type.as_ref();
        if let Some(milk) = milk.filter(|m| self.is_baby() && !m.is_empty()) {
            result.push(milk.clone());
        }
        result.push("AnimalMilk".to_string());
        result
    }

    /// The draws and the outcome of zombie.characters.animals.IsoAnimal.fertilize(male, force); a null `male` only
    /// comes with `force`. It also writes the male's `lastImpregnateTime`; the caller empties its
    /// `animalToInseminate`.
    pub fn fertilize(
        &mut self,
        male: Option<&mut IsoAnimal>,
        force: bool,
        rand: &mut Rand,
    ) -> Result<(), String> {
        fn fertility(a: &IsoAnimal) -> Result<f32, String> {
            let gene = a.used_value("fertility");
            let mut f = gene.ok_or("java.lang.NullPointerException: AnimalAllele.currentValue")?;
            if a.has_disorder("poorfertility") {
                f = 1.0;
            }
            if a.has_disorder("fertile") {
                f = 100.0;
            }
            if a.has_disorder("sterile") {
                f = 0.0;
            }
            Ok(f * (1.0 - a.get_geriatric_percentage()))
        }
        let genome = match male {
            Some(male) => {
                if !force {
                    let male_fertility = fertility(male)?;
                    let female_fertility = fertility(self)?;
                    let rand_value = male_fertility * female_fertility * 100.0;
                    male.data.last_impregnate_time = 24;
                    if rand.next(100) as f32 > rand_value {
                        return Ok(());
                    }
                }
                male.full_genome.clone()
            }
            None if !force => return Err("java.lang.NullPointerException: IsoAnimal".into()),
            None => self.full_genome.clone(),
        };
        self.data.male_genome = Some(genome);
        if self.adef.eggs_per_day > 0 {
            self.data.fertilized = true;
            self.data.fertilized_time = 1;
        } else {
            self.data.pregnant_time = 0;
            self.data.pregnant = true;
        }
        Ok(())
    }

    /// zombie.characters.animals.IsoAnimal.copyFrom (the mod data as `LuaManager.copyTable` leaves it)
    pub fn copy_from(&mut self, animal: &IsoAnimal) {
        self.mod_data = animal.mod_data.clone();
        self.hours_survived = animal.hours_survived;
        for stat in [CharacterStat::Hunger, CharacterStat::Thirst] {
            self.stats.set(stat, animal.stats.get(stat));
        }
        self.custom_name = animal.custom_name.clone();
        self.stress_level = animal.stress_level;
        self.player_acceptance_list = animal.player_acceptance_list.clone();
        self.set_health(animal.health);
        self.animal_id = animal.animal_id;
        self.pet_timer = animal.pet_timer;
        self.full_genome = animal.full_genome.clone();
        self.genetic_disorder = animal.genetic_disorder.clone();
        self.attach_back_to_mother = animal.attach_back_to_mother;
        self.data = animal.data.clone();
        self.female = animal.female;
        self.wild = animal.wild;
    }

    /// zombie.characters.animals.IsoAnimal.save(ByteBuffer, boolean, boolean serialize): `now_millis` is
    /// `GameTime.getInstance().getCalender().getTimeInMillis()`
    pub fn save(&self, output: &mut ByteBufferWriter, serialize: bool, now_millis: i64) {
        if serialize {
            output.put(1);
            output.put(CLASS_ID);
        }
        output.put_long(self.animal_zone_id.0);
        output.put_long(self.animal_zone_id.1);
        output.put_float(self.x);
        output.put_float(self.y);
        output.put_float(self.z);
        output.put_int(self.dir.ordinal() as i32);
        self.stats.save(output);
        write_string(output, self.kind.as_deref());
        write_string(output, self.data.breed.name.as_deref());
        write_string(output, self.custom_name.as_deref());
        self.mod_data.save(output);
        output.put_int(self.item_id);
        output.put(i8::from(self.female));
        output.put_int(self.animal_id);
        output.put_int(self.full_genome.len() as i32);
        for gene in self.full_genome.values() {
            gene.save(output);
        }
        match self.data.attached_tree {
            Some((x, y)) => {
                output.put(1);
                output.put_int(x);
                output.put_int(y);
            }
            None => output.put(0),
        }
        output.put_int(self.data.age);
        output.put_double(self.hours_survived);
        output.put_long(now_millis);
        output.put_float(self.data.size);
        output.put_int(self.attach_back_to_mother);
        match self.mother {
            Some(id) => {
                output.put(1);
                output.put_int(id);
            }
            None => output.put(0),
        }
        output.put(i8::from(self.data.pregnant));
        if self.data.pregnant {
            output.put_int(self.data.pregnant_time);
        }
        output.put(i8::from(self.data.can_have_milk));
        output.put_float(self.data.milk_qty);
        output.put_float(self.data.max_milk_actual);
        output.put_int(self.milk_removed);
        output.put(self.data.preferred_hutch_position as i8);
        if self.can_be_sheared() {
            output.put_float(self.data.wool_qty);
        }
        output.put_int(self.data.fertilized_time);
        output.put(i8::from(self.data.fertilized));
        if self.adef.eggs_per_day > 0 {
            output.put_int(self.data.eggs_today);
        }
        output.put_float(self.stress_level);
        output.put_int(self.player_acceptance_list.len() as i32);
        for (id, acceptance) in self.player_acceptance_list.iter() {
            output.put_short(id as i16);
            output.put_float(*acceptance);
        }
        output.put_float(self.data.weight);
        output.put_long(self.data.last_pregnancy_time);
        output.put_long(self.data.last_milk_timer);
        output.put_int(self.data.last_impregnate_time);
        output.put_float(self.health);
        output.put_double(self.virtual_id);
        write_string(output, self.migration_group.as_deref());
        output.put_int(self.data.clutch_size);
        match self.hook_square.filter(|_| self.on_hook) {
            Some(square) => {
                output.put(1);
                let back = self.attach_back_to_hook;
                let (x, y, z) = if back.0 > 0 && back.1 > 0 {
                    back
                } else {
                    square
                };
                output.put_int(x);
                output.put_int(y);
                output.put_int(z);
            }
            None => output.put(0),
        }
        output.put_float(self.pet_timer);
        output.put(i8::from(self.wild));
        output.put_short(self.online_id);
    }

    /// `new IsoAnimal(cell)` and zombie.characters.animals.IsoAnimal.load(ByteBuffer, int, boolean), after the
    /// serialize and class bytes (see `read_header`). Everything `init` draws is drawn before the saved values
    /// replace it, as in the original. The zone id is kept even when no zone has it: the live object looks it up.
    pub fn load(
        input: &mut ByteBuffer,
        world_version: i32,
        defs: AnimalDefs,
        env: &AnimalEnv,
        rand: &mut Rand,
    ) -> Result<Self, String> {
        constructor_draws(rand);
        let zone_id = (input.get_long()?, input.get_long()?);
        let (x, y, z) = (input.get_float()?, input.get_float()?, input.get_float()?);
        let dir = IsoDirections::from_index(input.get_int()?);
        let stats = Stats::load(input)?;
        let kind = read_string(input)?;
        let adef = defs.get_def(&kind).ok_or_else(|| {
            format!("java.lang.NullPointerException: AnimalDefinitions.getDef(\"{kind}\")")
        })?;
        let breed = adef.get_breed_by_name(&read_string(input)?).cloned();
        let new_name = read_string(input)?;
        let mod_data = KahluaTable::load(input, world_version)?;
        let item_id = input.get_int()?;
        let mut a = Self::init_type(&kind, breed, false, defs, env, rand)?;
        a.animal_zone_id = zone_id;
        (a.x, a.y, a.z) = (x, y, z);
        a.dir = dir;
        a.stats = stats;
        a.custom_name = (!new_name.is_empty()).then_some(new_name);
        a.mod_data = mod_data;
        a.item_id = item_id;
        a.female = input.get()? != 0;
        a.animal_id = input.get_int()?;
        let genome_size = input.get_int()?;
        for _ in 0..genome_size {
            AnimalGene::new(rand);
            let gene = AnimalGene::load(input)?;
            let name = gene.name.clone().unwrap_or_default();
            a.full_genome.put(name, gene);
        }
        check_genetic_disorder(&a.full_genome, &mut a.genetic_disorder);
        a.attach_back_to_tree = if input.get()? != 0 {
            let tree = (input.get_int()?, input.get_int()?);
            (tree.0 != i32::MAX && tree.1 != i32::MAX).then_some(tree)
        } else {
            None
        };
        a.data.age = input.get_int()?;
        a.hours_survived = input.get_double()?;
        a.time_since_last_update = input.get_long()?;
        let size = input.get_float()?;
        a.set_size(size);
        a.attach_back_to_mother = input.get_int()?;
        if input.get()? != 0 {
            a.attach_back_to_mother = input.get_int()?;
        }
        a.data.pregnant = input.get()? != 0;
        if a.data.pregnant {
            a.data.pregnant_time = input.get_int()?;
        }
        a.data.can_have_milk = input.get()? != 0;
        let milk_qty = input.get_float()?;
        a.data.max_milk_actual = input.get_float()?;
        a.set_milk_quantity(env, milk_qty, rand);
        a.milk_removed = input.get_int()?;
        a.data.preferred_hutch_position = i32::from(input.get()?);
        if a.can_be_sheared() {
            a.data.wool_qty = input.get_float()?;
        }
        a.data.fertilized_time = input.get_int()?;
        a.data.fertilized = input.get()? != 0;
        if a.adef.eggs_per_day > 0 {
            a.data.eggs_today = input.get_int()?;
        }
        a.stress_level = input.get_float()?;
        let size = input.get_int()?;
        for _ in 0..size {
            let id = i32::from(input.get_short()?);
            a.player_acceptance_list.put(id, input.get_float()?);
        }
        a.data.weight = input.get_float()?;
        a.data.last_pregnancy_time = input.get_long()?;
        a.data.last_milk_timer = input.get_long()?;
        a.data.last_impregnate_time = input.get_int()?;
        let health = input.get_float()?;
        a.set_health(health);
        a.virtual_id = input.get_double()?;
        a.migration_group = Some(read_string(input)?);
        a.data.clutch_size = input.get_int()?;
        a.on_hook = input.get()? != 0;
        if a.on_hook {
            a.attach_back_to_hook = (input.get_int()?, input.get_int()?, input.get_int()?);
        }
        if world_version >= 236 {
            a.pet_timer = input.get_float()?;
        }
        if world_version >= 245 {
            // a wild animal's stress is drawn again here, over the saved one
            let wild = input.get()? != 0;
            a.set_wild(wild, rand);
        }
        if world_version >= 247 {
            // only a client keeps it
            input.get_short()?;
        }
        Ok(a)
    }

    /// The two bytes of `serialize`: whether it was serialized, and its class (`IsoObject.factoryFromFileInput`)
    pub fn read_header(input: &mut ByteBuffer) -> Result<bool, String> {
        let serialize = input.get()? != 0;
        let class_id = input.get()?;
        if class_id != CLASS_ID {
            return Err(format!("not an animal: IsoObject class id {class_id}"));
        }
        Ok(serialize)
    }
}

/// Reads over the bytes zombie.characters.animals.IsoAnimal.save wrote for an animal that lays eggs and has no wool (the
/// one of a nest box), whose definition alone would tell which of the two fields are there.
pub fn skip_saved_layer(input: &mut ByteBuffer, world_version: i32) -> Result<(), String> {
    // the zone id, x, y, z and dir
    input.get_bytes(16 + 12 + 4)?;
    Stats::load(input)?;
    for _ in 0..3 {
        read_string(input)?;
    }
    KahluaTable::load(input, world_version)?;
    // itemId, female, animalId
    input.get_bytes(4 + 1 + 4)?;
    for _ in 0..input.get_int()? {
        AnimalGene::load(input)?;
    }
    if input.get()? != 0 {
        input.get_bytes(8)?;
    }
    // age, hoursSurvived, timeSinceLastUpdate, size, attachBackToMother
    input.get_bytes(4 + 8 + 8 + 4 + 4)?;
    if input.get()? != 0 {
        input.get_bytes(4)?;
    }
    if input.get()? != 0 {
        input.get_bytes(4)?;
    }
    // canHaveMilk, milkQty, maxMilkActual, milkRemoved, preferredHutchPosition; fertilizedTime, fertilized; eggsToday;
    // stressLevel
    input.get_bytes(1 + 4 + 4 + 4 + 1 + 4 + 1 + 4 + 4)?;
    for _ in 0..input.get_int()? {
        input.get_bytes(6)?;
    }
    // weight, lastPregnancyTime, lastMilkTimer, lastImpregnateTime, health, virtualId
    input.get_bytes(4 + 8 + 8 + 4 + 4 + 8)?;
    read_string(input)?;
    input.get_int()?;
    if input.get()? != 0 {
        input.get_bytes(12)?;
    }
    if world_version >= 236 {
        input.get_float()?;
    }
    if world_version >= 245 {
        input.get()?;
    }
    if world_version >= 247 {
        input.get_short()?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
    use crate::zombie::characters::animals::animal_definitions::AnimalGrowStage;
    use crate::zombie::characters::animals::animal_genome_definitions::AnimalGenomeDefinitions;

    pub(crate) fn rand() -> Rand {
        Rand::new(CellularAutomatonRng::new([1, 2, 3, 4]))
    }

    /// A cow with one gene, wool-less, and a baby stage
    pub(crate) fn definitions() -> (JavaHashMap<Rc<AnimalDefinitions>>, Genome) {
        let stage = |stage: &str, next: Option<&str>| AnimalGrowStage {
            age_to_grow: 100,
            next_stage: next.map(String::from),
            next_stage_male: next.map(String::from),
            stage: stage.into(),
        };
        let cow = AnimalDefinitions {
            animal_type_str: Some("cow".into()),
            min_size: 0.5,
            max_size: 1.5,
            min_age: 10,
            female: true,
            udder: true,
            min_milk: 5.0,
            max_milk: 20.0,
            max_age_geriatric: 1000,
            genes: Some(vec!["maxMilk".into(), "maxSize".into()]),
            stages: vec![stage("cowcalf", Some("cow")), stage("cow", None)],
            breeds: vec![Rc::new(AnimalBreed {
                name: Some("holstein".into()),
                texture: Some(vec!["Cow_Holstein".into()]),
                ..AnimalBreed::default()
            })],
            ..AnimalDefinitions::default()
        };
        let mut genome = Genome {
            genetic_disorder: Some(vec!["fertile".into()]),
            ..Genome::default()
        };
        for name in ["maxmilk", "maxsize"] {
            let def = AnimalGenomeDefinitions {
                name: name.into(),
                current_value: 0.0,
                ratios: None,
                min_value: 0.2,
                max_value: 0.6,
                forced_values: false,
            };
            genome.full_genome_def.put(name.into(), def);
        }
        let mut defs = JavaHashMap::default();
        defs.put("cow".to_string(), Rc::new(cow));
        (defs, genome)
    }

    /// Saving an animal, reading it back and saving again gives the same bytes, and the reader takes them all.
    #[test]
    fn a_saved_animal_round_trips() -> Result<(), String> {
        let (defs, genome) = definitions();
        let defs = AnimalDefs {
            defs: &defs,
            genome: &genome,
        };
        let (env, mut rand) = (AnimalEnv::default(), rand());
        let breed = defs.get_def("cow").and_then(|d| d.breeds.first().cloned());
        let mut a = IsoAnimal::new((10, 20, 0), "cow", breed, false, defs, &env, &mut rand)?;
        a.custom_name = Some("Mimosa".into());
        a.data.attached_tree = Some((11, 21));
        a.data.pregnant = true;
        a.data.pregnant_time = 7;
        a.set_can_have_milk(&env, true);
        a.set_milk_quantity(&env, 3.0, &mut rand);
        a.set_debug_acceptance(1, 42.0);
        a.mother = Some(99);
        a.migration_group = Some(String::new());
        let mut first = ByteBufferWriter::new();
        a.save(&mut first, true, 1234);

        let mut input = ByteBuffer::wrap(first.bytes());
        assert!(IsoAnimal::read_header(&mut input)?);
        let mut b = IsoAnimal::load(&mut input, 253, defs, &env, &mut rand)?;
        assert_eq!(input.remaining(), 0);
        assert_eq!(b.custom_name.as_deref(), Some("Mimosa"));
        assert_eq!(b.data.milk_qty, a.data.milk_qty);
        assert_eq!(b.attach_back_to_tree, Some((11, 21)));
        assert_eq!(b.attach_back_to_mother, 99);
        // what the world gives back when the animal is placed: its tree, its mother, no migration
        b.data.attached_tree = b.attach_back_to_tree;
        b.attach_back_to_mother = 0;
        b.mother = Some(99);
        b.migration_group = Some(String::new());
        let mut second = ByteBufferWriter::new();
        b.save(&mut second, true, 1234);
        assert_eq!(first.bytes(), second.bytes());
        Ok(())
    }

    /// A pregnant mother in poor health loses every baby: the original multiplies by `(int) health`.
    #[test]
    fn a_weak_mother_has_no_baby() -> Result<(), String> {
        let (defs, genome) = definitions();
        let defs = AnimalDefs {
            defs: &defs,
            genome: &genome,
        };
        let (env, mut rand) = (AnimalEnv::default(), rand());
        let breed = defs.get_def("cow").and_then(|d| d.breeds.first().cloned());
        let mut a = IsoAnimal::new((0, 0, 0), "cow", breed, false, defs, &env, &mut rand)?;
        a.stress_level = 0.0;
        for (health, babies) in [(1.0, 1), (0.4, 0)] {
            a.data.pregnant = true;
            a.data.pregnant_time = 8;
            a.health = health;
            assert_eq!(a.check_pregnancy(&env, &mut rand), babies);
            assert!(!a.data.pregnant);
        }
        Ok(())
    }
}
