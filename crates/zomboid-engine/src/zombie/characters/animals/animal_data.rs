//! zombie.characters.animals.datas.AnimalData: the husbandry side of an animal (age, size, milk, wool, pregnancy, eggs)
//! as plain state. Ownership restructured: the data is a field of `IsoAnimal`, so the methods that read
//! `this.parent` are methods of `IsoAnimal`, and what the original asks its singletons comes in `AnimalEnv`. The
//! methods that reach the world (eating, drinking, eggs, babies, dung, feathers, the search for a mate) are in
//! `live/husbandry.rs`.
use std::rc::Rc;

use super::animal_definitions::{AnimalBreed, AnimalGrowStage};
use super::animal_gene::{FullGenome, Rand};
use super::iso_animal::IsoAnimal;
use crate::java;
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::core::math::pz_math;

/// `AnimalData.ONE_WEEK_MILLISECONDS`, `ONE_DAY_MILLISECONDS`, `ONE_HOUR_MILLISECONDS`, `TIME_TO_LOSE_MILK`
pub const ONE_WEEK_MILLISECONDS: i64 = 604_800_000;
pub const ONE_DAY_MILLISECONDS: i64 = 86_400_000;
pub const ONE_HOUR_MILLISECONDS: i64 = 3_600_000;
const TIME_TO_LOSE_MILK: i64 = 1_814_400_000;
/// `HUNGER_PER_DRAINABLE_USE`
pub const HUNGER_PER_DRAINABLE_USE: f32 = 0.1;

/// The animal options of zombie.SandboxOptions, as `getValue()` gives them
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimalSandbox {
    pub stats_modifier: i32,
    pub meta_stats_modifier: i32,
    pub pregnancy_time: i32,
    pub age_modifier: i32,
    pub milk_inc_modifier: i32,
    pub wool_inc_modifier: i32,
    pub egg_hatch: i32,
    pub mating_season: bool,
    pub meta_predator: bool,
}

impl Default for AnimalSandbox {
    /// The defaults of the options in SandboxOptions
    fn default() -> Self {
        AnimalSandbox {
            stats_modifier: 4,
            meta_stats_modifier: 4,
            pregnancy_time: 2,
            age_modifier: 3,
            milk_inc_modifier: 3,
            wool_inc_modifier: 3,
            egg_hatch: 3,
            mating_season: true,
            meta_predator: false,
        }
    }
}

/// What the original reads of GameTime, SandboxOptions and RainManager. `ServerOptions
/// .ultraSpeedDoesnotAffectToAnimals` is false in single player (its default; no server file is read), so its
/// branches are never taken and are left out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimalEnv {
    /// GameTime.getHour
    pub hour: i32,
    /// GameTime.getMonth, from 0
    pub month: i32,
    /// GameTime.getCalender().getTimeInMillis()
    pub calendar_millis: i64,
    /// GameTime.getWorldAgeDaysSinceBegin
    pub world_age_days_since_begin: f64,
    /// GameTime.getMultiplier
    pub multiplier: f32,
    /// RainManager.isRaining
    pub raining: bool,
    pub sandbox: AnimalSandbox,
}

impl Default for AnimalEnv {
    fn default() -> Self {
        AnimalEnv {
            hour: 0,
            month: 0,
            calendar_millis: 0,
            world_age_days_since_begin: 0.0,
            multiplier: 1.0,
            raining: false,
            sandbox: AnimalSandbox::default(),
        }
    }
}

/// zombie.characters.animals.datas.AnimalData: the fields (`attachedTree` is its square)
#[derive(Clone, Debug)]
pub struct AnimalData {
    pub breed: Rc<AnimalBreed>,
    /// `attachedTree` with `attachedTreeX`, `attachedTreeY`: `None` when null
    pub attached_tree: Option<(i32, i32)>,
    pub milk_qty: f32,
    pub wool_qty: f32,
    pub can_have_milk: bool,
    pub weight: f32,
    pub size: f32,
    pub original_size: f32,
    pub age: i32,
    pub current_stage_nbr: i32,
    pub last_hour_check: i32,
    pub current_stage: Option<AnimalGrowStage>,
    pub pregnant: bool,
    pub pregnant_time: i32,
    pub max_milk_actual: f32,
    pub going_to_mom_test: bool,
    pub going_to_mom: bool,
    pub going_to_mom_timer: f32,
    pub eating_grass: bool,
    pub eggs_today: i32,
    pub egg_time: i64,
    pub fertilized: bool,
    pub fertilized_time: i32,
    /// `maleGenome`: an empty map at first, null after a birth
    pub male_genome: Option<FullGenome>,
    pub hutch_position: i32,
    pub preferred_hutch_position: i32,
    pub trough_path_timer: i32,
    pub last_milk_timer: i64,
    pub last_pregnancy_time: i64,
    pub last_impregnate_time: i32,
    pub clutch_size: i32,
    pub clutch_size_done: bool,
    pub enter_hutch_timer_after_destroy: i32,
}

impl AnimalData {
    /// The field initialisers of `new AnimalData(parent, breed)`; its draws are `IsoAnimal::init`'s.
    pub fn new(breed: Rc<AnimalBreed>) -> Self {
        AnimalData {
            breed,
            attached_tree: None,
            milk_qty: 0.0,
            wool_qty: 0.0,
            can_have_milk: false,
            weight: 720.0,
            size: 1.0,
            original_size: 1.0,
            age: 0,
            current_stage_nbr: 0,
            last_hour_check: -1,
            current_stage: None,
            pregnant: false,
            pregnant_time: 0,
            max_milk_actual: 0.0,
            going_to_mom_test: false,
            going_to_mom: false,
            going_to_mom_timer: 0.0,
            eating_grass: false,
            eggs_today: 0,
            egg_time: 0,
            fertilized: false,
            fertilized_time: 0,
            male_genome: Some(FullGenome::default()),
            hutch_position: -1,
            preferred_hutch_position: -1,
            trough_path_timer: -1,
            last_milk_timer: 0,
            last_pregnancy_time: 0,
            last_impregnate_time: 0,
            clutch_size: 0,
            clutch_size_done: false,
            enter_hutch_timer_after_destroy: 0,
        }
    }
}

/// The modifiers of `AnimalMilkIncModifier` and `AnimalWoolIncModifier`
fn inc_modifier(option: i32) -> f32 {
    match option {
        1 => 30.0,
        2 => 5.0,
        3 => 2.5,
        5 => 0.7,
        6 => 0.2,
        _ => 1.0,
    }
}

/// The modifiers of `AnimalStatsModifier` and `AnimalMetaStatsModifier`
fn stats_modifier(option: i32) -> f32 {
    match option {
        1 => 4.0,
        2 => 2.0,
        3 => 1.5,
        5 => 0.7,
        6 => 0.2,
        _ => 1.0,
    }
}

/// The modifiers of `AnimalPregnancyTime`
fn pregnancy_modifier(option: i32) -> f32 {
    match option {
        1 => 0.01,
        2 => 0.2,
        3 => 0.7,
        5 => 2.0,
        6 => 3.0,
        _ => 1.0,
    }
}

/// `0.25F - aValue / 4.0F + 1.0F`: how a gene shortens or stretches an age
fn age_modifier(allele: Option<f32>) -> f32 {
    let value = allele.unwrap_or(1.0);
    0.25 - value / 4.0 + 1.0
}

/// `GameTime.instance.getCalender().getTimeInMillis() / 1000L` through `Long.intValue()`
fn seconds(millis: i64) -> i32 {
    (millis / 1000) as i32
}

impl IsoAnimal {
    /// zombie.characters.animals.datas.AnimalGrowStage.getAgeToGrow
    pub fn age_to_grow(&self, stage: &AnimalGrowStage) -> i32 {
        let modifier = age_modifier(self.used_value("ageToGrow"));
        (stage.age_to_grow as f32 * modifier) as i32
    }

    /// `currentStage.getAgeToGrow(parent)`: a null stage is the original's NullPointerException
    pub fn current_age_to_grow(&self) -> Result<i32, String> {
        let stage = self.data.current_stage.as_ref();
        let stage = stage.ok_or("java.lang.NullPointerException: AnimalData.currentStage")?;
        Ok(self.age_to_grow(stage))
    }

    /// The stage `AnimalData.checkStages` finds: what the animal becomes now (`nextStage` of a female,
    /// `nextStageMale` of a male, which may be null), when it is old enough.
    pub fn stage_to_grow(&self) -> Option<Option<String>> {
        let kind = self.kind.as_deref();
        let stage = (self.adef.stages.iter()).find(|s| {
            Some(s.stage.as_str()) == kind && self.get_days_survived() >= self.age_to_grow(s)
        })?;
        stage.next_stage.as_ref()?;
        Some(if self.female {
            stage.next_stage.clone()
        } else {
            stage.next_stage_male.clone()
        })
    }

    /// The first half of zombie.characters.animals.datas.AnimalData.update: `(hourGrow, growUp)`
    pub fn advance_age(&mut self, env: &AnimalEnv) -> (bool, bool) {
        let mut hour_grow = false;
        if env.hour != self.data.last_hour_check {
            self.data.last_hour_check = env.hour;
            self.hours_survived += 1.0;
            hour_grow = true;
        }
        let mut grow_up = false;
        if self.data.age < self.get_days_survived() {
            let modifier = Self::get_age_grow_modifier(env);
            self.data.age = (self.get_days_survived() as f32 + (modifier - 1.0)) as i32;
            self.hours_survived = f64::from(self.data.age.wrapping_mul(24));
            grow_up = true;
        }
        (hour_grow, grow_up)
    }

    /// The end of zombie.characters.animals.datas.AnimalData.update: when the next egg comes
    pub fn plan_egg(&mut self, env: &AnimalEnv, rand: &mut Rand) {
        if self.data.eggs_today < self.adef.eggs_per_day && self.data.egg_time == 0 {
            let at = seconds(env.calendar_millis).wrapping_add(rand.next_range(0, 43_200));
            self.data.egg_time = i64::from(at);
        }
    }

    /// zombie.characters.animals.datas.AnimalData.checkPregnancy up to the births: how many `addBaby` to make
    pub fn check_pregnancy(&mut self, env: &AnimalEnv, rand: &mut Rand) -> i32 {
        if !self.data.pregnant || self.data.pregnant_time <= 0 {
            return 0;
        }
        if self.stress_level > 80.0 && rand.next_bool(50) {
            self.data.pregnant = false;
            self.data.pregnant_time = 0;
        }
        if self.data.pregnant_time < self.get_pregnant_period(env) {
            return 0;
        }
        self.data.pregnant = false;
        self.data.pregnant_time = 0;
        let max = self.adef.max_baby.wrapping_add(1);
        let mut baby_nbr = rand.next_range(self.adef.min_baby, max);
        let health_delta = self.health;
        if f64::from(health_delta) < 0.5 {
            // `(int)healthDelta` is 0 for a weak mother: no baby, as in the original
            baby_nbr = baby_nbr.wrapping_mul(health_delta as i32);
        }
        baby_nbr
    }

    /// zombie.characters.animals.datas.AnimalData.getAgeGrowModifier
    pub fn get_age_grow_modifier(env: &AnimalEnv) -> f32 {
        match env.sandbox.age_modifier {
            1 => 90.0,
            2 => 10.0,
            3 => 5.0,
            _ => 1.0,
        }
    }

    /// zombie.characters.animals.datas.AnimalData.growUp before `checkPoop` (the caller drops the dung and clears
    /// `animalToInseminate`)
    pub fn grow_up(&mut self, env: &AnimalEnv) -> Result<(), String> {
        self.data.eggs_today = 0;
        if self.data.pregnant {
            self.data.pregnant_time = self.data.pregnant_time.wrapping_add(1);
            if self.adef.udder {
                self.set_can_have_milk(env, true);
            }
        }
        let days = self.current_age_to_grow()? as f32;
        let mut size_grow = (self.get_max_size() - self.get_min_size()) / days;
        let mut weight_grow = (self.get_max_weight() - self.get_min_weight()) / days;
        if self.small_enclosure {
            size_grow /= 8.0;
            weight_grow /= 8.0;
        }
        let size = self.data.size + size_grow * self.health;
        self.set_size(java::math_min_f32(self.get_max_size(), size));
        let weight = self.data.weight + weight_grow * self.health;
        self.set_weight(java::math_min_f32(self.get_max_weight(), weight));
        Ok(())
    }

    /// zombie.characters.animals.datas.AnimalData.updateHungerAndThirst: `resting` is `hutch != null ||
    /// isAnimalSitting()`
    pub fn update_hunger_and_thirst(&mut self, env: &AnimalEnv, from_meta: bool, resting: bool) {
        if self.wild {
            return;
        }
        let modifier = if resting { 0.5 } else { 1.0 };
        if self.invincible {
            return;
        }
        let mut hunger_red = self.get_hunger_reduction(env);
        let mut thirst_red = self.get_thirst_reduction(env);
        if from_meta {
            hunger_red *= stats_modifier(env.sandbox.meta_stats_modifier);
            thirst_red *= stats_modifier(env.sandbox.meta_stats_modifier);
        }
        (self.stats).add(CharacterStat::Hunger, hunger_red * modifier);
        (self.stats).add(CharacterStat::Thirst, thirst_red * modifier);
    }

    /// zombie.characters.animals.datas.AnimalData.reduceHealthDueToMilk
    pub fn reduce_health_due_to_milk(&self) -> bool {
        self.data.can_have_milk && self.data.milk_qty / self.get_max_milk() > 1.15
    }

    /// zombie.characters.animals.datas.AnimalData.updateHealth: `hutch_dirt` is that of the hutch it is in
    pub fn update_health(&mut self, hutch_dirt: Option<f32>) {
        if self.wild {
            return;
        }
        let mut increase_health = !hutch_dirt.is_some_and(|d| d > 40.0);
        if self.stats.get(CharacterStat::Hunger) > 0.8
            || self.stats.get(CharacterStat::Thirst) > 0.8
        {
            increase_health = false;
            self.set_health(self.health - self.get_health_loss(Some(3.0)));
        }
        if self.is_geriatric() {
            increase_health = false;
            self.set_health(self.health - self.get_health_loss(Some(30.0)));
        }
        if !self.reduce_health_due_to_milk() && self.health < 1.0 && increase_health {
            let health = self.health + self.get_health_loss(Some(3.0));
            self.set_health(java::math_min_f32(1.0, health));
        }
    }

    /// zombie.characters.animals.datas.AnimalData.updateWeight
    pub fn update_weight(&mut self) {
        if f64::from(self.stats.get(CharacterStat::Hunger)) > 0.8 {
            self.set_weight(self.data.weight - self.data.weight / 800.0);
        }
    }

    /// zombie.characters.animals.datas.AnimalData.updateMilk: `has_babies` is a `getBabies()` neither null nor empty
    pub fn update_milk(&mut self, env: &AnimalEnv, has_babies: bool, rand: &mut Rand) {
        if self.adef.udder {
            if self.data.can_have_milk {
                self.set_milk_quantity(env, self.data.milk_qty + self.get_milk_inc(env), rand);
                if !self.data.pregnant
                    && env.calendar_millis - self.data.last_milk_timer > TIME_TO_LOSE_MILK
                    && !has_babies
                {
                    self.data.can_have_milk = false;
                }
            } else {
                let milk = self.data.milk_qty - self.get_milk_inc(env) / 2.0;
                self.set_milk_quantity(env, milk, rand);
            }
        }
        if self.reduce_health_due_to_milk() {
            let share = self.data.milk_qty / self.get_max_milk();
            self.set_health(self.health - self.get_health_loss(Some(10.0)) * share);
        }
    }

    /// zombie.characters.animals.datas.AnimalData.checkOld
    pub fn check_old(&mut self) {
        if !self.is_baby()
            && self.get_max_age_geriatric() > 0.0
            && self.get_geriatric_percentage() >= 0.95
        {
            self.set_health(self.health - 0.1);
        }
    }

    /// zombie.characters.animals.datas.AnimalData.getHealthLoss: a null `divide` is 1
    pub fn get_health_loss(&self, divide: Option<f32>) -> f32 {
        let divide = divide.unwrap_or(1.0);
        let base = self.adef.health_loss_multiplier;
        let Some(resistance) = self.used_value("resistance") else {
            return base;
        };
        let allele_value = 1.5 - resistance;
        let dbg_divide = 1.0;
        base * allele_value / divide * dbg_divide
    }

    /// zombie.characters.animals.datas.AnimalData.getMaxMilk
    pub fn get_max_milk(&self) -> f32 {
        match self.used_value("maxMilk") {
            None => self.adef.max_milk,
            Some(v) => self.adef.max_milk * v,
        }
    }

    /// zombie.characters.animals.datas.AnimalData.getMaxWool
    pub fn get_max_wool(&self) -> f32 {
        if self.adef.max_wool <= 0.0 {
            return 0.0;
        }
        match self.used_value("maxWool") {
            None => self.adef.max_wool,
            Some(v) => self.adef.max_wool * v,
        }
    }

    /// zombie.characters.animals.datas.AnimalData.getMinMilk
    pub fn get_min_milk(&self) -> f32 {
        match self.used_value("maxMilk") {
            None => self.adef.min_milk,
            Some(v) => self.adef.min_milk * v,
        }
    }

    /// The `stressMod` of the milk and the wool
    fn stress_mod(&self) -> f32 {
        if self.stress_level > 40.0 {
            40.0 / self.stress_level
        } else {
            1.0
        }
    }

    /// zombie.characters.animals.datas.AnimalData.getMilkInc
    pub fn get_milk_inc(&self, env: &AnimalEnv) -> f32 {
        let mut inc = self.data.max_milk_actual / 20.0;
        let Some(allele) = self.used_value("milkInc") else {
            return inc;
        };
        inc *= allele;
        let stress_mod = self.stress_mod();
        let disorder_mod = if self.has_disorder("poormilk") {
            0.2
        } else {
            1.0
        };
        inc * inc_modifier(env.sandbox.milk_inc_modifier) * stress_mod * disorder_mod
    }

    /// zombie.characters.animals.datas.AnimalData.getWoolInc
    pub fn get_wool_inc(&self, env: &AnimalEnv) -> f32 {
        let allele = self.used_value("woolInc");
        let mut inc = self.get_max_wool() / 2400.0;
        let Some(allele) = allele else {
            return inc;
        };
        inc *= allele;
        let stress_mod = self.stress_mod();
        let disorder_mod = if self.has_disorder("poorwool") {
            0.2
        } else {
            1.0
        };
        inc * inc_modifier(env.sandbox.wool_inc_modifier) * stress_mod * disorder_mod
    }

    /// zombie.characters.animals.datas.AnimalData.calcClutchSize
    fn calc_clutch_size(&self) -> i32 {
        let modifier = self.used_value("eggClutch").unwrap_or(1.0);
        (self.adef.max_clutch_size as f32 * modifier) as i32
    }

    /// zombie.characters.animals.datas.AnimalData.checkEggs up to the laying: true when an egg is due. The caller
    /// checks `isDead()` through `health`; `millis` and `month` (from 0) are the calendar's, which in a catch-up is
    /// not the game's.
    pub fn egg_is_due(&mut self, env: &AnimalEnv, millis: i64, month: i32, meta: bool) -> bool {
        if self.wild || self.is_dead() {
            return false;
        }
        if self.data.eggs_today < self.adef.eggs_per_day && self.data.egg_time == 0 && meta {
            self.data.egg_time = i64::from(seconds(millis).wrapping_sub(10));
        }
        if self.adef.eggs_per_day <= 0 {
            return false;
        }
        let have_period = self.have_laying_egg_period(env);
        if have_period && !self.is_in_laying_egg_period(env, month) {
            self.data.clutch_size_done = false;
            return false;
        }
        if have_period
            && !self.data.clutch_size_done
            && self.data.clutch_size == 0
            && self.adef.min_clutch_size > 0
            && self.is_in_laying_egg_period(env, month)
            && env.sandbox.mating_season
        {
            self.data.clutch_size = self.calc_clutch_size();
            self.data.clutch_size_done = true;
        }
        if have_period
            && self.data.clutch_size == 0
            && self.adef.min_clutch_size > 0
            && env.sandbox.mating_season
        {
            return false;
        }
        self.data.egg_time > 0 && millis / 1000 > self.data.egg_time
    }

    /// zombie.characters.animals.datas.AnimalData.checkFertilizedTime
    pub fn check_fertilized_time(&mut self) {
        if self.data.fertilized {
            self.data.fertilized_time = self.data.fertilized_time.wrapping_add(1);
        }
        if self.data.fertilized_time > self.adef.fertilized_time_max {
            self.data.fertilized = false;
            self.data.fertilized_time = 0;
        }
    }

    /// zombie.characters.animals.datas.AnimalData.getPregnantPeriod
    pub fn get_pregnant_period(&self, env: &AnimalEnv) -> i32 {
        let modifier = pregnancy_modifier(env.sandbox.pregnancy_time);
        let result = (self.adef.pregnant_period as f32 * modifier) as i32;
        result.max(8)
    }

    /// zombie.characters.animals.datas.AnimalData.getThirstReduction
    fn get_thirst_reduction(&self, env: &AnimalEnv) -> f32 {
        let mut base = self.adef.thirst_multiplier;
        let Some(allele) = self.used_value("thirstResistance") else {
            return base;
        };
        let modifier = 1.0 - allele + 1.0;
        if self.has_disorder("highthirst") {
            base *= 10.0;
        }
        base * (modifier * stats_modifier(env.sandbox.stats_modifier))
    }

    /// zombie.characters.animals.datas.AnimalData.getHungerReduction
    fn get_hunger_reduction(&self, env: &AnimalEnv) -> f32 {
        let mut base = self.adef.hunger_multiplier;
        let Some(allele) = self.used_value("hungerResistance") else {
            return base;
        };
        let modifier = 1.0 - allele + 1.0;
        if self.has_disorder("gluttonous") {
            base *= 10.0;
        }
        base * (modifier * stats_modifier(env.sandbox.stats_modifier))
    }

    /// zombie.characters.animals.datas.AnimalData.canBePregnant: `on_square` is `getCurrentSquare() != null`
    pub fn can_be_pregnant(&self, env: &AnimalEnv, on_square: bool) -> bool {
        if !self.female {
            return false;
        }
        let wait = self.get_time_before_next_pregnancy(env);
        if wait > 0
            && self.data.last_pregnancy_time > 0
            && env.calendar_millis - self.data.last_pregnancy_time
                < ONE_DAY_MILLISECONDS * i64::from(wait)
        {
            return false;
        }
        if self.is_geriatric() {
            return false;
        }
        let grown = self.is_in_mating_season(env)
            && self
                .adef
                .baby_type
                .as_deref()
                .is_some_and(|b| !b.is_empty())
            && on_square
            && self.get_days_survived() >= self.get_min_age_for_baby();
        if grown && self.adef.eggs_per_day == 0 && !self.data.pregnant {
            return true;
        }
        grown
            && self.adef.eggs_per_day > 0
            && self.data.fertilized_time == 0
            && !self.data.fertilized
    }

    /// The conditions on the male itself in zombie.characters.animals.datas.AnimalData.findFemaleToInseminate
    pub fn can_look_for_a_mate(&self) -> bool {
        !self.female
            && self.adef.mate.as_deref().is_some_and(|m| !m.is_empty())
            && self.get_days_survived() >= self.get_min_age_for_baby()
            && self.get_last_impregnate_period() == 0
    }

    /// zombie.characters.animals.datas.AnimalData.initSize: whatever it computes, the size ends at 0.1 (clamped)
    pub fn init_size(&mut self) -> Result<(), String> {
        self.set_size(self.get_min_size());
        let days = self.current_age_to_grow()? as f32;
        let size_grow = (self.get_max_size() - self.get_min_size()) / days;
        let size =
            self.data.size + size_grow * self.data.age.wrapping_sub(self.adef.min_age) as f32;
        let size = java::math_min_f32(self.get_max_size(), size);
        self.set_size(java::math_max_f32(self.get_min_size(), size));
        self.set_size(0.1);
        Ok(())
    }

    /// zombie.characters.animals.datas.AnimalData.initWeight
    pub fn init_weight(&mut self) -> Result<(), String> {
        self.set_weight(self.get_min_weight());
        let days = self.current_age_to_grow()? as f32;
        let weight_grow = (self.get_max_weight() - self.get_min_weight()) / days;
        let weight =
            self.data.weight + weight_grow * self.data.age.wrapping_sub(self.adef.min_age) as f32;
        let weight = java::math_min_f32(self.get_max_weight(), weight);
        self.set_weight(java::math_max_f32(self.get_min_weight(), weight));
        Ok(())
    }

    /// zombie.characters.animals.datas.AnimalData.initStage
    pub fn init_stage(&mut self) {
        if self.data.current_stage.is_none() {
            let kind = self.kind.as_deref();
            let stages = &self.adef.stages;
            let stage = stages.iter().find(|s| Some(s.stage.as_str()) == kind);
            self.data.current_stage = stage.cloned();
        }
    }

    /// zombie.characters.animals.datas.AnimalData.init
    pub fn init_data(&mut self, env: &AnimalEnv) -> Result<(), String> {
        self.init_stage();
        self.init_size()?;
        self.init_weight()?;
        self.data.last_hour_check = env.hour;
        Ok(())
    }

    /// zombie.characters.animals.datas.AnimalData.getDaysSurvived
    pub fn get_days_survived(&self) -> i32 {
        let hours = java::math_max_f32(0.0, self.hours_survived as f32);
        hours as i32 / 24
    }

    /// zombie.characters.animals.datas.AnimalData.canHaveBaby
    pub fn can_have_baby(&self) -> bool {
        self.female
            && self.adef.baby_type.is_some()
            && self.get_days_survived() >= self.get_min_age_for_baby()
    }

    /// zombie.characters.animals.datas.AnimalData.setMilkQuantity
    pub fn set_milk_quantity(&mut self, env: &AnimalEnv, milk_qty: f32, rand: &mut Rand) {
        if milk_qty < self.data.milk_qty {
            if self.data.max_milk_actual < self.get_max_milk() {
                self.data.max_milk_actual += rand.next_float(0.01, 0.03);
                self.data.max_milk_actual =
                    java::math_min_f32(self.data.max_milk_actual, self.get_max_milk());
            }
            if self.data.can_have_milk {
                self.data.last_milk_timer = env.calendar_millis;
            }
        }
        let milk_qty = java::math_max_f32(milk_qty, 0.0);
        self.data.milk_qty = java::math_min_f32(milk_qty, self.data.max_milk_actual);
    }

    /// zombie.characters.animals.datas.AnimalData.setSize
    pub fn set_size(&mut self, size: f32) {
        self.data.size = pz_math::clamp(size, self.get_min_size(), self.get_max_size());
    }

    /// zombie.characters.animals.datas.AnimalData.setSizeForced
    pub fn set_size_forced(&mut self, size: f32) {
        self.data.original_size = self.data.size;
        self.data.size = size;
    }

    /// zombie.characters.animals.datas.AnimalData.setCanHaveMilk
    pub fn set_can_have_milk(&mut self, env: &AnimalEnv, mut can_have_milk: bool) {
        if f64::from(self.get_geriatric_percentage()) > 0.8 {
            can_have_milk = false;
        }
        if self.has_disorder("nomilk") {
            can_have_milk = false;
        }
        if !self.data.can_have_milk && can_have_milk {
            self.data.last_milk_timer = env.calendar_millis;
        }
        if can_have_milk && self.data.max_milk_actual == 0.0 {
            self.data.max_milk_actual = self.get_min_milk();
        }
        self.data.can_have_milk = can_have_milk;
    }

    /// zombie.characters.animals.datas.AnimalData.setWoolQuantity: true when the fleece appears or goes (the caller
    /// then clears `idleAction`, resets the path and the model)
    pub fn set_wool_quantity(&mut self, mut wool_qty: f32, force: bool) -> bool {
        if !force && self.data.age < 200 {
            return false;
        }
        if !force && self.has_disorder("nowool") {
            wool_qty = 0.0;
        }
        let max = self.get_max_wool();
        let was_fleece = self.data.wool_qty >= max / 2.0;
        self.data.wool_qty = java::math_min_f32(wool_qty, max);
        was_fleece != (self.data.wool_qty >= max / 2.0)
    }

    /// zombie.characters.animals.datas.AnimalData.getGeriatricPercentage
    pub fn get_geriatric_percentage(&self) -> f32 {
        let max = self.get_max_age_geriatric();
        let age = self.data.age as f32;
        if age < max / 10.0 * 7.0 {
            return 0.0;
        }
        let diff = age - max / 10.0 * 7.0;
        let total = max - max / 10.0 * 7.0;
        if diff > total {
            1.0
        } else {
            diff / total
        }
    }

    /// zombie.characters.animals.datas.AnimalData.getMaxAgeGeriatric
    pub fn get_max_age_geriatric(&self) -> f32 {
        let mut base = self.adef.max_age_geriatric;
        let allele = self.used_value("lifeExpectancy");
        if self.has_disorder("poorlife") {
            base /= 3;
        }
        if self.has_disorder("dwarf") {
            base /= 2;
        }
        ((base as f32 * age_modifier(allele)) as i32) as f32
    }

    /// The bound of a size: zombie.characters.animals.datas.AnimalData.getMinSize, getMaxSize
    fn size_bound(&self, mut base: f32) -> f32 {
        let Some(allele) = self.used_value("maxSize") else {
            return base;
        };
        if self.has_disorder("dwarf") {
            if self.is_baby() {
                base /= 1.5;
            } else {
                base /= 2.2;
            }
        }
        base * allele
    }
    pub fn get_min_size(&self) -> f32 {
        self.size_bound(self.adef.min_size)
    }
    pub fn get_max_size(&self) -> f32 {
        self.size_bound(self.adef.max_size)
    }

    /// The bound of a weight: zombie.characters.animals.datas.AnimalData.getMinWeight, getMaxWeight
    fn weight_bound(&self, mut base: f32) -> f32 {
        let Some(allele) = self.used_value("maxWeight") else {
            return base;
        };
        if self.has_disorder("skinny") {
            base /= 3.0;
        }
        base * allele
    }
    pub fn get_min_weight(&self) -> f32 {
        self.weight_bound(self.adef.min_weight)
    }
    pub fn get_max_weight(&self) -> f32 {
        self.weight_bound(self.adef.max_weight)
    }

    /// zombie.characters.animals.datas.AnimalData.setWeight
    pub fn set_weight(&mut self, weight: f32) {
        let weight = java::math_max_f32(self.get_min_weight(), weight);
        self.data.weight = java::math_min_f32(self.get_max_weight(), weight);
    }

    /// zombie.characters.animals.datas.AnimalData.getTimeBeforeNextPregnancy
    pub fn get_time_before_next_pregnancy(&self, env: &AnimalEnv) -> i32 {
        let time = self.adef.time_before_next_pregnancy;
        if time > 0 {
            (time as f32 * pregnancy_modifier(env.sandbox.pregnancy_time)) as i32
        } else {
            time
        }
    }

    /// zombie.characters.animals.datas.AnimalData.getLastPregnancyPeriod
    pub fn get_last_pregnancy_period(&self, env: &AnimalEnv) -> Option<String> {
        let wait = self.get_time_before_next_pregnancy(env);
        if wait <= 0 || self.data.last_pregnancy_time <= 0 {
            return None;
        }
        let until = self.data.last_pregnancy_time + i64::from(wait) * ONE_DAY_MILLISECONDS;
        let days = ((until - env.calendar_millis) / ONE_DAY_MILLISECONDS) as i32;
        (days > 0).then(|| days.to_string())
    }

    /// zombie.characters.animals.datas.AnimalData.getLastImpregnatePeriod (its calendar is never read)
    pub fn get_last_impregnate_period(&self) -> i32 {
        if self.adef.min_age_for_baby != 0
            && self.get_days_survived() >= self.get_min_age_for_baby()
        {
            self.data.last_impregnate_time
        } else {
            -1
        }
    }

    /// zombie.characters.animals.datas.AnimalData.getLastTimeMilkedInHour (which gives days)
    pub fn get_last_time_milked_in_hour(&self, env: &AnimalEnv) -> f32 {
        (env.calendar_millis - self.data.last_milk_timer) as f32 / 3_600_000.0 / 24.0
    }

    /// zombie.characters.animals.datas.AnimalData.isInLayingEggPeriod
    pub fn is_in_laying_egg_period(&self, env: &AnimalEnv, month: i32) -> bool {
        !env.sandbox.mating_season
            || (self.adef.lay_egg_period_start > -1 && month + 1 == self.adef.lay_egg_period_start)
    }

    /// zombie.characters.animals.datas.AnimalData.haveLayingEggPeriod
    pub fn have_laying_egg_period(&self, env: &AnimalEnv) -> bool {
        env.sandbox.mating_season && self.adef.lay_egg_period_start > -1
    }

    /// zombie.characters.animals.datas.AnimalData.getInventoryIconTextureName
    pub fn get_inventory_icon_texture_name(&self) -> Option<&str> {
        let breed = &self.data.breed;
        let icon = if self.is_baby() {
            &breed.inv_icon_baby
        } else if self.female {
            &breed.inv_icon_female
        } else {
            &breed.inv_icon_male
        };
        icon.as_deref()
    }

    /// zombie.characters.animals.IsoAnimal.getMinAgeForBaby
    pub fn get_min_age_for_baby(&self) -> i32 {
        let modifier = age_modifier(self.used_value("ageToGrow"));
        (self.adef.min_age_for_baby as f32 * modifier) as i32
    }

    /// zombie.characters.animals.IsoAnimal.isInMatingSeason
    pub fn is_in_mating_season(&self, env: &AnimalEnv) -> bool {
        let (start, end) = (self.adef.mating_period_start, self.adef.mating_period_end);
        // haveMatingSeason
        if !env.sandbox.mating_season || start == 0 || end == 0 {
            return true;
        }
        let month = env.month + 1;
        if start < end {
            month >= start && month < end
        } else {
            month < end || month >= start
        }
    }
}
