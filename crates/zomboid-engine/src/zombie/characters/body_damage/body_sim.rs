//! The world and character state the player body simulation (BodyDamage, Nutrition, the stat updates of
//! IsoGameCharacter) reads and writes. The original reads them through `GameTime.getInstance()`,
//! `SandboxOptions.instance`, `Rand` and the `IsoGameCharacter` the body belongs to; the port passes them
//! explicitly, so a headless player needs no cell, square or inventory unless a path asks for one.
use super::super::stats::Stats;
use super::super::traits::character_traits::CharacterTraits;
use super::body_damage::{BodyDamage, Thermoregulator};
use super::body_part_type;
use super::nutrition::Nutrition;
use crate::java::{JavaRandom, Random};
use crate::zombie::characters::clothing_wetness::Worn;
use crate::zombie::characters::moodles::moodle::MoodleCtx;
use crate::zombie::characters::moodles::moodles::Moodles;
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::game_time::GameTime;
use crate::zombie::iso::weather::climate_manager::ClimateManager;
use crate::zombie::iso::weather::temperature;
use crate::zombie::sandbox_options::{SandboxOptions, Value};
use crate::zombie::scripting::objects::moodle_type::MoodleType;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use crate::zombie::zomboid_globals::ZomboidGlobals;
use std::rc::Rc;

impl JavaRandom for Box<dyn JavaRandom> {
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        (**self).next_int_bound(bound)
    }
    fn next_float(&mut self) -> f32 {
        (**self).next_float()
    }
}

/// Original IsoGameCharacter awake needs inputs, captured at the stats tick.
/// `running` is IsoPlayer.IsRunning(), not the effective animation speed;
/// `player_moving` is isPlayerMoving(), a separate predicate.
#[derive(Clone, Copy, Debug, Default)]
pub struct AwakeNeedsInput {
    pub multiplier: f32,
    pub delta_minutes_per_day: f32,
    pub is_local_instance: bool,
    pub running: bool,
    pub player_moving: bool,
    pub in_swipe_state: bool,
    pub sitting: bool,
    pub resting: bool,
}

/// The awake hunger/thirst/fatigue slice of calculateStats for the controlled
/// single-player character. Call only when awake, non-ghost and eligible for
/// the original stats update. No autoDrink, sleep, other stats, moodle update
/// or thermoregulator tick is performed here. The caller supplies the current
/// thermoregulator and the moodles visible at this point in the original tick.
pub fn update_awake_needs(
    stats: &mut Stats,
    traits: &CharacterTraits,
    moodles: &Moodles,
    body: &BodyDamage,
    sandbox: &SandboxOptions,
    globals: &ZomboidGlobals,
    input: AwakeNeedsInput,
) {
    let sdm = stats_decrease_multiplier(sandbox);
    update_thirst_needs(stats, traits, body, globals, input, sdm, false);
    update_awake_fatigue_hunger(stats, traits, moodles, body, globals, input, sdm);
}

/// Local-player stage of updateThirst, immediately before autoDrink.
pub fn update_awake_thirst(
    stats: &mut Stats,
    traits: &CharacterTraits,
    body: &BodyDamage,
    sandbox: &SandboxOptions,
    globals: &ZomboidGlobals,
    input: AwakeNeedsInput,
) {
    update_thirst_needs(
        stats,
        traits,
        body,
        globals,
        input,
        stats_decrease_multiplier(sandbox),
        false,
    );
}

/// Local-player stage of updateStats_Awake, after autoDrink.
pub fn update_awake_hunger_fatigue(
    stats: &mut Stats,
    traits: &CharacterTraits,
    moodles: &Moodles,
    body: &BodyDamage,
    sandbox: &SandboxOptions,
    globals: &ZomboidGlobals,
    input: AwakeNeedsInput,
) {
    update_awake_fatigue_hunger(
        stats,
        traits,
        moodles,
        body,
        globals,
        input,
        stats_decrease_multiplier(sandbox),
    );
}

fn has_trait(traits: &CharacterTraits, name: &str) -> bool {
    ResourceLocation::of(name).is_ok_and(|id| traits.get(&id))
}

/// zombie.SandboxOptions.getStatsDecreaseMultiplier
fn stats_decrease_multiplier(sandbox: &SandboxOptions) -> f64 {
    match sandbox.get_int("StatsDecrease").unwrap_or(0) {
        1 => 2.0,
        2 => 1.6,
        4 => 0.8,
        5 => 0.65,
        _ => 1.0,
    }
}

fn thermo_multiplier(body: &BodyDamage, pick: fn(&Thermoregulator) -> f64) -> f64 {
    body.thermoregulator.as_ref().map_or(1.0, pick)
}

/// IsoGameCharacter.updateThirst (without autoDrink). The sleeping branch
/// remains private and is used by the existing BodySim harness only.
fn update_thirst_needs(
    stats: &mut Stats,
    traits: &CharacterTraits,
    body: &BodyDamage,
    g: &ZomboidGlobals,
    input: AwakeNeedsInput,
    sdm: f64,
    asleep: bool,
) {
    let mut trait_mod = 1.0f32;
    if has_trait(traits, "HighThirst") {
        trait_mod *= 2.0;
    }
    if has_trait(traits, "LowThirst") {
        trait_mod *= 0.5;
    }
    let mult = f64::from(input.multiplier);
    let dmpd = f64::from(input.delta_minutes_per_day);
    let delta = if asleep {
        g.field("thirstSleepingIncrease") * sdm * mult * dmpd * f64::from(trait_mod)
    } else {
        let running = if input.is_local_instance && input.running {
            1.2
        } else {
            1.0
        };
        g.field("thirstIncrease")
            * sdm
            * mult
            * running
            * dmpd
            * f64::from(trait_mod)
            * thermo_multiplier(body, |t| t.fluids_multiplier)
    };
    stats.add(CharacterStat::Thirst, delta as f32);
}

/// IsoGameCharacter.getAppetiteMultiplier
fn appetite_multiplier(stats: &Stats, traits: &CharacterTraits) -> f32 {
    let mut hunger_mult = 1.0 - stats.get(CharacterStat::Hunger);
    if has_trait(traits, "HeartyAppetite") {
        hunger_mult *= 1.5;
    }
    if has_trait(traits, "LightEater") {
        hunger_mult *= 0.75;
    }
    hunger_mult
}

/// IsoGameCharacter.updateStats_Awake: fatigue and hunger only, in Java
/// statement order. Preserve f32 intermediates and left-associated f64
/// multiplication before the final float cast into Stats.add.
fn update_awake_fatigue_hunger(
    stats: &mut Stats,
    traits: &CharacterTraits,
    moodles: &Moodles,
    body: &BodyDamage,
    g: &ZomboidGlobals,
    input: AwakeNeedsInput,
    sdm: f64,
) {
    let mult = f64::from(input.multiplier);
    let dmpd = f64::from(input.delta_minutes_per_day);
    let mut fatiguemod = 1.0 - stats.get(CharacterStat::Endurance);
    if fatiguemod < 0.3 {
        fatiguemod = 0.3;
    }
    let mut mul = 1.0f32;
    if has_trait(traits, "NeedsLessSleep") {
        mul = 0.7;
    }
    if has_trait(traits, "NeedsMoreSleep") {
        mul = 1.3;
    }
    let mut modv = 1.0f32;
    if input.sitting || input.resting {
        modv = 1.5;
    }
    let fatigue = g.field("fatigueIncrease")
        * sdm
        * f64::from(fatiguemod)
        * mult
        * dmpd
        * f64::from(mul)
        * thermo_multiplier(body, |t| t.fatigue_multiplier)
        / f64::from(modv);
    stats.add(CharacterStat::Fatigue, fatigue as f32);
    let hunger_mult = f64::from(appetite_multiplier(stats, traits));
    let food_eaten = moodles.get_moodle_level(MoodleType::FoodEaten);
    // IsoGameCharacter.getHungerMultiplier always returns 1.0.
    let hm = 1.0f64;
    let exercising = input.running && input.player_moving;
    let hunger = if !exercising && !input.in_swipe_state {
        if food_eaten == 0 {
            g.field("hungerIncrease") * sdm * hunger_mult * mult * dmpd * hm
        } else {
            g.field("hungerIncreaseWhenWellFed") * sdm * mult * dmpd * hm
        }
    } else if food_eaten == 0 {
        g.field("hungerIncreaseWhenExercise") / 3.0 * sdm * hunger_mult * mult * dmpd * hm
    } else {
        g.field("hungerIncreaseWhenExercise") * sdm * hunger_mult * mult * dmpd * hm
    };
    stats.add(CharacterStat::Hunger, hunger as f32);
}

/// What a tick of the body reads from the world: `GameTime.getInstance()`, `SandboxOptions.instance` and the
/// standard random generator `Rand` draws from.
pub struct BodyWorld<G: JavaRandom = Box<dyn JavaRandom>> {
    pub game_time: GameTime,
    pub sandbox: SandboxOptions,
    /// `ZomboidGlobals`, as `Load` read them from `defines.lua`
    pub globals: ZomboidGlobals,
    /// `ClimateManager.getInstance()`
    pub climate: Rc<ClimateManager>,
    /// `IsoWorld.instance.isHydroPowerOn()`
    pub hydro_power_on: bool,
    /// `GameServer.server` (true: the body oracle's world), which `Rand.AdjustForFramerate` reads
    pub server: bool,
    /// `PerformanceSettings.getLockFPS()`
    pub lock_fps: f32,
    pub rand: RandAbstract<G>,
}

impl BodyWorld {
    /// A world whose `Rand` is a plain `java.util.Random` of `seed` (the oracle swaps `RandStandard`'s generator for
    /// one the same way).
    pub fn new(
        game_time: GameTime,
        sandbox: SandboxOptions,
        globals: ZomboidGlobals,
        climate: ClimateManager,
        seed: i64,
    ) -> Self {
        BodyWorld {
            game_time,
            sandbox,
            globals,
            climate: Rc::new(climate),
            hydro_power_on: false,
            server: true,
            lock_fps: 60.0,
            rand: RandAbstract::new(Box::new(Random::new(seed))),
        }
    }
}

impl<G: JavaRandom> BodyWorld<G> {
    /// `SandboxOptions.instance.<boolean option>.getValue()`; an option that is not a boolean is false.
    pub fn sandbox_bool(&self, name: &str) -> bool {
        matches!(self.sandbox.get(name), Some(Value::Boolean(true)))
    }

    /// `SandboxOptions.instance.<enum or integer option>.getValue()`.
    pub fn sandbox_int(&self, name: &str) -> i32 {
        self.sandbox.get_int(name).unwrap_or(0)
    }

    /// `SandboxOptions.instance.<double option>.getValue()`.
    pub fn sandbox_double(&self, name: &str) -> f64 {
        match self.sandbox.get(name) {
            Some(Value::Double(v)) => *v,
            _ => 0.0,
        }
    }
}

/// The parts of the `IsoGameCharacter` (an `IsoPlayer`) the body simulation reads or changes.
#[derive(Clone, Debug, Default)]
pub struct CharCtx {
    pub is_dead: bool,
    pub god_mode: bool,
    /// the parts whose bleeding called `addBlood(part, false, false, true)` since the owner last took them
    pub bleed_blood: Vec<i32>,
    /// the types of the blood spilled on the ground since the owner last took them
    pub floor_blood: Vec<i32>,
    /// `Nutrition.update`'s `firstAction` modifier (`getBodyDamage().getThermoregulator()`-less: set by the caller)
    pub first_action_calories_modifier: Option<f32>,
    pub in_swipe_or_climb_state: bool,
    pub running: bool,
    pub sprinting: bool,
    pub player_moving: bool,
    pub asleep: bool,
    pub traits: CharacterTraits,
    /// `Nutrition.setWeight` fell below 35: the character takes the health damage `setWeight` applies.
    pub low_weight_damage_due: bool,
    /// `IsoPlayer.moodleCantSprint`
    pub moodle_cant_sprint: bool,
    /// `getInventory().getCapacityWeight()` and `getMaxWeight()`
    pub capacity_weight: f32,
    pub max_weight: i32,
    /// `getCorpseSicknessRate()`
    pub corpse_sickness_rate: f32,
    /// `getCurrentBuilding() != null`
    pub in_building: bool,
    /// `getCurrentBuilding() != null && getCurrentBuilding().isToxic()`
    pub in_toxic_building: bool,
    /// `getSquare()`: the square the character stands on, as its facts; `None` without one
    pub current_square: Option<SquareFacts>,
    /// whether the `square` field `getAirTemperatureForCharacter` reads is set (`IsoGameCharacter.update` sets it
    /// from the current square; a character that was only placed has none)
    pub square_field_set: bool,
    /// `getVehicle() != null` and its `getInsideTemperature()`
    pub vehicle_inside_temperature: Option<f32>,
    /// `isSitOnGround() || isSittingOnFurniture()`
    pub sitting: bool,
    /// `isResting`
    pub resting: bool,
    /// `isReading()`
    pub reading: bool,
    /// `!characterActions.isEmpty()`
    pub has_actions: bool,
    /// `isWalking()`
    pub walking: bool,
    /// `isCurrentState(SwipeStatePlayer.instance())`
    pub in_swipe_state: bool,
    /// `getCurrentSquare() == getLastSquare()`
    pub last_square_same: bool,
    /// `idleSquareTime`
    pub idle_square_time: f32,
    /// `getPerkLevel(PerkFactory.Perks.Fitness)`
    pub perk_fitness: i32,
    /// `isUnlimitedEndurance()`
    pub unlimited_endurance: bool,
    /// `GameServer.server && (!sleepAllowed || !sleepNeeded)`: the server resets fatigue every tick
    pub sleep_blocked: bool,
    /// `this == IsoPlayer.getInstance()`
    pub is_local_instance: bool,
    /// `IsoPlayer.allPlayersAsleep()` (every living player in `IsoPlayer.players` is asleep)
    pub all_players_asleep: bool,
    /// `timeOfSleep`, `delayToActuallySleep`, `bedType` ("averageBed")
    pub time_of_sleep: f32,
    pub delay_to_actually_sleep: f32,
    pub bed_type: String,
    /// `IsoPlayer.isAllowSprint()`
    pub allow_sprint: bool,
    /// `isSneaking()`
    pub sneaking: bool,
    /// `IsoPlayer.currentSpeed`
    pub current_speed: f32,
    /// `isAttacking()`, and `WeaponType.getWeaponType(player)`'s `type`
    pub attacking: bool,
    pub attack_weapon: &'static str,
    /// `getFitness().getCurrentExe() != null`
    pub fitness_exercise: bool,
    /// `IsoGameCharacter.health` (what `setHealth` writes)
    pub health: f32,
    /// `IsoPlayer.moveSpeed`
    pub move_speed: f32,
    /// `IsoGameCharacter.forceWakeUp`
    pub force_wake_up: bool,
    /// `IsoPlayer.getSleepingPillsTaken()`
    pub sleeping_pills_taken: i32,
    /// `getBetaEffect()` and `getBetaDelta()`
    pub beta_effect: f32,
    pub beta_delta: f32,
    /// `depressEffect`, `depressFirstTakeTime`, `sleepingTabletEffect` and `sleepingTabletDelta`
    pub depress_effect: f32,
    pub depress_first_take_time: f32,
    pub sleeping_tablet_effect: f32,
    pub sleeping_tablet_delta: f32,
    /// `getCurrentSquare().getRoomSize()`: the squares of the room, -1 outside one
    pub room_size: i32,
    /// `isProtectedFromToxic(true)`
    pub protected_from_toxic: bool,
    /// `getTotalBlood()`
    pub total_blood: f32,
    /// `WorldSoundManager.instance.getStressFromSounds` where the character stands
    pub stress_from_sounds: f32,
    /// `isDraggingCorpse()`
    pub dragging_corpse: bool,
    /// the sneeze or cough `TriggerSneezeCough` started since the owner last took it
    pub sneeze: Option<Sneeze>,
    /// the `Sneeze1`/`Sneeze2` animation `DoSneezeText` drew last
    pub sneeze_animation: i32,
    /// `getPuddlesInGround()` of the square, whether its floor is mud (`updateDirt`) and `isInTrees()`
    pub puddle: f32,
    pub muddy_floor: bool,
    pub in_trees: bool,
    /// the `addDirt(null, count, allLayers)` calls of `updateDirt` since the owner last took them
    pub dirt: Vec<(i32, bool)>,
    /// `CorpseCount.instance.getCorpseCount(character)`
    pub corpse_count: i32,
    /// `getHoursSurvived()` (`GameTime.getWorldAgeHours()`)
    pub hours_survived: f64,
    /// `getMaxWeightBase()` (8) and `IsoPlayer.maxWeightDelta` (1.0)
    pub max_weight_base: i32,
    pub max_weight_delta: f32,
    /// `getPerkLevel(PerkFactory.Perks.Strength)`
    pub perk_strength: i32,
    /// `getTimeSinceLastSmoke()`
    pub time_since_last_smoke: f32,
    /// `getNumSurvivorsInVicinity()`
    pub num_survivors_in_vicinity: i32,
    /// `IsSpeaking()` and `callOut`
    pub speaking: bool,
    pub call_out: bool,
    /// `isInCombat()`
    pub currently_in_combat: bool,
    /// `getReduceInfectionPower()`
    pub reduce_infection_power: f32,
    /// `getPainEffect()` and `getPainDelta()`
    pub pain_effect: f32,
    pub pain_delta: f32,
    /// `IsoPlayer.bleedingLevel`
    pub bleeding_level: i8,
    /// `getFitness().onGoingStiffness()`
    pub ongoing_stiffness: bool,
    pub worn: Worn,
    /// `getBed()` is a tent
    pub bed_is_tent: bool,
}

/// What `BodyDamage.TriggerSneezeCough` leaves to the character's owner: a muffled one spends a use of the tissue, an
/// open one is a sound in the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sneeze {
    pub muffled: bool,
    pub radius: i32,
    pub volume: i32,
}

/// What the simulation reads of an `IsoGridSquare`: `isInARoom()`, `haveRoof` and `getZ()`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SquareFacts {
    pub in_room: bool,
    pub have_roof: bool,
    pub z: i32,
}

impl CharCtx {
    /// zombie.iso.weather.Temperature.getWindChillAmountForPlayer
    pub fn wind_chill_amount<G: JavaRandom>(&self, w: &BodyWorld<G>) -> f32 {
        // `player.getSquare()` is the `square` field, which only `IsoGameCharacter.update` sets
        let in_room = self.square_field_set && self.current_square.is_some_and(|s| s.in_room);
        let blocked = self.vehicle_inside_temperature.is_some() || in_room;
        let air = self.air_temperature_for_character(w, true);
        temperature::get_wind_chill_amount_for_player(blocked, air, w.climate.get_temperature())
    }

    /// zombie.iso.weather.ClimateManager.getAirTemperatureForCharacter: the climate's temperature unless the
    /// character's `square` field is set.
    pub fn air_temperature_for_character<G: JavaRandom>(
        &self,
        w: &BodyWorld<G>,
        do_wind_chill: bool,
    ) -> f32 {
        match (self.square_field_set, self.current_square) {
            (true, Some(sq)) => w.climate.get_air_temperature_for_square(
                sq.in_room,
                sq.z,
                w.hydro_power_on,
                self.vehicle_inside_temperature,
                do_wind_chill,
            ),
            _ => w.climate.get_temperature(),
        }
    }

    /// `IsoGameCharacter.hasTrait(CharacterTrait)` of the base trait `name`.
    pub fn has_trait(&self, name: &str) -> bool {
        has_trait(&self.traits, name)
    }

    /// `getCharacterTraits().add(CharacterTrait)` of the base trait `name`.
    pub fn add_trait(&mut self, name: &str) {
        if let Ok(id) = ResourceLocation::of(name) {
            self.traits.add(id);
        }
    }

    /// `getCharacterTraits().remove(CharacterTrait)` of the base trait `name`.
    pub fn remove_trait(&mut self, name: &str) {
        if let Ok(id) = ResourceLocation::of(name) {
            self.traits.remove(id);
        }
    }
}

/// The state of one player's body between ticks: what the original keeps in the `IsoPlayer`'s `Stats`,
/// `Nutrition` and character flags, and the world it ticks in.
pub struct PlayerBody<G: JavaRandom = Box<dyn JavaRandom>> {
    pub stats: Stats,
    pub body: BodyDamage,
    pub moodles: Moodles,
    pub nutrition: Nutrition,
    pub ch: CharCtx,
    pub world: BodyWorld<G>,
}

impl<G: JavaRandom> PlayerBody<G> {
    /// A player with the constructors' defaults (`new Stats()`, `new Nutrition(player)`).
    pub fn new(world: BodyWorld<G>) -> Self {
        PlayerBody {
            stats: Stats::default(),
            body: BodyDamage::new(true),
            moodles: Moodles::new(),
            nutrition: Nutrition::new(),
            ch: CharCtx {
                // the field initialisers of IsoGameCharacter and IsoPlayer
                health: 1.0,
                move_speed: 0.06,
                max_weight: 8,
                max_weight_base: 8,
                max_weight_delta: 1.0,
                allow_sprint: true,
                depress_first_take_time: -1.0,
                room_size: -1,
                ..CharCtx::default()
            },
            world,
        }
    }

    /// zombie.characters.IsoGameCharacter.isDead: `health <= 0 || bodyDamage.getHealth() <= 0`, read live.
    pub fn sync_dead(&mut self) {
        self.ch.is_dead = self.ch.health <= 0.0 || self.body.overall_body_health <= 0.0;
    }

    /// `IsoPlayer.update`'s `nutrition.update()`, with the thermoregulator's energy multiplier.
    pub fn update_nutrition(&mut self) {
        self.sync_dead();
        let energy = self
            .body
            .thermoregulator
            .as_ref()
            .map(|t| t.energy_multiplier);
        self.nutrition.update(&mut self.ch, &self.world, energy);
        // setWeight
        if std::mem::take(&mut self.ch.low_weight_damage_due) {
            let m = self.world.game_time.get_multiplier();
            self.reduce_general_health(self.body.health_reduction_from_severe_bad_moodles * m);
        }
    }

    /// `IsoGameCharacter.update`'s `moodles.Update()`.
    pub fn update_moodles(&mut self) -> Result<(), String> {
        self.sync_dead();
        let wind_chill = self.ch.wind_chill_amount(&self.world);
        let mut c = MoodleCtx {
            stats: &self.stats,
            body: &self.body,
            ch: &mut self.ch,
            wind_chill,
            corpse_health_impact: self.world.sandbox_int("DecayingCorpseHealthImpact"),
        };
        self.moodles.update(&mut c)
    }

    fn mult(&self) -> f64 {
        f64::from(self.world.game_time.get_multiplier())
    }

    fn dmpd(&self) -> f64 {
        f64::from(self.world.game_time.get_delta_minutes_per_day())
    }

    /// zombie.SandboxOptions.getStatsDecreaseMultiplier
    fn stats_decrease_multiplier(&self) -> f64 {
        stats_decrease_multiplier(&self.world.sandbox)
    }

    fn awake_needs_input(&self) -> AwakeNeedsInput {
        AwakeNeedsInput {
            multiplier: self.world.game_time.get_multiplier(),
            delta_minutes_per_day: self.world.game_time.get_delta_minutes_per_day(),
            is_local_instance: self.ch.is_local_instance,
            running: self.ch.running,
            player_moving: self.ch.player_moving,
            in_swipe_state: self.ch.in_swipe_state,
            sitting: self.ch.sitting,
            resting: self.ch.resting,
        }
    }

    /// zombie.characters.IsoGameCharacter.calculateStats (the Lua hook "CalculateStats" is taken as unhooked).
    pub fn calculate_stats(&mut self) -> Result<(), String> {
        self.calculate_stats_until_drinking();
        self.calculate_stats_after_drinking();
        Ok(())
    }

    /// `calculateStats` up to the `autoDrink` that ends `updateThirst`.
    pub fn calculate_stats_until_drinking(&mut self) {
        self.sync_dead();
        if self.ch.sleep_blocked {
            self.stats.reset(CharacterStat::Fatigue);
        }
        self.update_endurance();
        // updateTripping
        if self.stats.tripping {
            self.stats.tripping_rot_angle += 0.06;
        }
        self.update_thirst();
    }

    /// `calculateStats` from the end of `updateThirst` (its `autoDrink`) on.
    pub fn calculate_stats_after_drinking(&mut self) {
        self.update_stress();
        self.update_stats_wake_state();
        self.update_morale();
        self.update_fitness();
    }

    /// IsoGameCharacter.updateEndurance
    fn update_endurance(&mut self) {
        self.stats.last_endurance = self.stats.get(CharacterStat::Endurance);
        if self.ch.unlimited_endurance {
            self.stats.reset(CharacterStat::Endurance);
        }
    }

    /// IsoGameCharacter.updateThirst (`autoDrink` finds no water source in the empty inventory of a headless
    /// character)
    fn update_thirst(&mut self) {
        let input = self.awake_needs_input();
        let sdm = self.stats_decrease_multiplier();
        update_thirst_needs(
            &mut self.stats,
            &self.ch.traits,
            &self.body,
            &self.world.globals,
            input,
            sdm,
            self.ch.asleep,
        );
    }

    /// IsoGameCharacter.updateStress
    fn update_stress(&mut self) {
        let g = &self.world.globals;
        let bite = (g.field("stressFromBiteOrScratch") * self.mult() * self.dmpd()) as f32;
        if !self.ch.has_trait("Deaf") {
            let sounds = self.ch.stress_from_sounds;
            self.stats.add(
                CharacterStat::Stress,
                (f64::from(sounds) * g.field("stressFromSoundsMultiplier")) as f32,
            );
        }
        if self.body.get_num_parts_bitten() > 0 {
            self.stats.add(CharacterStat::Stress, bite);
        }
        if self.body.get_num_parts_scratched() > 0 {
            self.stats.add(CharacterStat::Stress, bite);
        }
        if self.body.is_infected || self.body.is_fake_infected {
            self.stats.add(CharacterStat::Stress, bite);
        }
        if self.ch.has_trait("Hemophobic") {
            let v = f64::from(self.ch.total_blood)
                * g.field("stressFromHemophobic")
                * f64::from(self.world.game_time.get_multiplier() / 0.8)
                * self.dmpd();
            self.stats.add(CharacterStat::Stress, v as f32);
        }
        let anger = (g.field("angerDecrease") * self.mult() * self.dmpd()) as f32;
        self.stats.remove(CharacterStat::Anger, anger);
    }

    /// IsoGameCharacter.updateStats_WakeState
    fn update_stats_wake_state(&mut self) {
        if self.ch.asleep {
            self.update_stats_sleeping();
        } else {
            self.update_stats_awake();
        }
    }

    /// zombie.SandboxOptions.getEnduranceRegenMultiplier
    fn endurance_regen_multiplier(&self) -> f64 {
        match self.world.sandbox_int("EndRegen") {
            1 => 1.8,
            2 => 1.3,
            4 => 0.7,
            5 => 0.4,
            _ => 1.0,
        }
    }

    /// zombie.characters.IsoGameCharacter.getRecoveryMod
    fn get_recovery_mod(&self) -> f32 {
        let mut modv = match self.ch.perk_fitness {
            0 => 0.7,
            1 => 0.8,
            2 => 0.9,
            3 => 1.0,
            4 => 1.1,
            5 => 1.2,
            6 => 1.3,
            7 => 1.4,
            8 => 1.5,
            9 => 1.55,
            10 => 1.6,
            _ => 0.0,
        };
        if self.ch.has_trait("Obese") {
            modv *= 0.4;
        }
        if self.ch.has_trait("Overweight") {
            modv *= 0.7;
        }
        if self.ch.has_trait("Very Underweight") {
            modv *= 0.7;
        }
        if self.ch.has_trait("Emaciated") {
            modv *= 0.3;
        }
        let lipids = self.nutrition.lipids;
        if lipids < -1500.0 {
            modv *= 0.2;
        } else if lipids < -1000.0 {
            modv *= 0.5;
        }
        let proteins = self.nutrition.proteins;
        if proteins < -1500.0 {
            modv *= 0.2;
        } else if proteins < -1000.0 {
            modv *= 0.5;
        }
        modv
    }

    /// zombie.characters.IsoPlayer.updateStats_Sleeping
    fn update_stats_sleeping(&mut self) {
        let mut end_mult = 2.0f32;
        if self.ch.all_players_asleep {
            end_mult *= self.world.game_time.get_delta_minutes_per_day();
        }
        let g = self.world.globals.clone();
        let end = g.field("imobileEnduranceReduce")
            * self.endurance_regen_multiplier()
            * f64::from(self.get_recovery_mod())
            * f64::from(self.world.game_time.get_multiplier())
            * f64::from(end_mult);
        self.stats.add(CharacterStat::Endurance, end as f32);
        if self.stats.is_above_minimum(CharacterStat::Fatigue) {
            let mut mul = 1.0f32;
            if self.ch.has_trait("Insomniac") {
                mul *= 0.5;
            }
            if self.ch.has_trait("NightOwl") {
                mul *= 1.4;
            }
            let mut bed_quality_multiplier = 1.0f32;
            let bed = self.ch.bed_type.as_str();
            if bed == "averageBedPillow" {
                bed_quality_multiplier = 1.05;
            }
            if bed == "goodBed" {
                bed_quality_multiplier = 1.1;
            } else if bed == "goodBedPillow" {
                bed_quality_multiplier = 1.15;
            } else if bed == "badBed" {
                bed_quality_multiplier = 0.9;
            } else if bed == "badBedPillow" {
                bed_quality_multiplier = 0.95;
            } else if bed == "floor" {
                bed_quality_multiplier = 0.6;
            } else if bed == "floorPillow" {
                bed_quality_multiplier = 0.75;
            }
            let elapsed_hours = 1.0 / self.world.game_time.minutes_per_day / 60.0
                * self.world.game_time.get_multiplier()
                / 2.0;
            self.ch.time_of_sleep += elapsed_hours;
            if self.ch.time_of_sleep > self.ch.delay_to_actually_sleep {
                let mut trait_mul = 1.0f32;
                if self.ch.has_trait("NeedsLessSleep") {
                    trait_mul *= 0.75;
                } else if self.ch.has_trait("NeedsMoreSleep") {
                    trait_mul *= 1.18;
                }
                if self.stats.get(CharacterStat::Fatigue) <= 0.3 {
                    let hours_needed = 7.0 * trait_mul;
                    self.stats.remove(
                        CharacterStat::Fatigue,
                        elapsed_hours / hours_needed * 0.3 * mul * bed_quality_multiplier,
                    );
                } else {
                    let hours_needed = 5.0 * trait_mul;
                    self.stats.remove(
                        CharacterStat::Fatigue,
                        elapsed_hours / hours_needed * 0.7 * mul * bed_quality_multiplier,
                    );
                }
            }
        }
        let sdm = self.stats_decrease_multiplier();
        let mult = self.mult();
        let dmpd = self.dmpd();
        let hm = 1.0f64;
        let food_eaten = self.moodles.get_moodle_level(MoodleType::FoodEaten);
        let hunger = if food_eaten == 0 {
            let hunger_mult = f64::from(appetite_multiplier(&self.stats, &self.ch.traits));
            g.field("hungerIncreaseWhileAsleep") * sdm * hunger_mult * mult * dmpd * hm
        } else {
            g.field("hungerIncreaseWhenWellFed")
                * sdm
                * g.field("hungerIncreaseWhileAsleep")
                * sdm
                * mult
                * hm
                * dmpd
        };
        self.stats.add(CharacterStat::Hunger, hunger as f32);
    }

    /// IsoGameCharacter.updateStats_Awake
    fn update_stats_awake(&mut self) {
        let input = self.awake_needs_input();
        let mult = f64::from(input.multiplier);
        let dmpd = f64::from(input.delta_minutes_per_day);
        let sdm = self.stats_decrease_multiplier();
        let g = self.world.globals.clone();
        self.stats.remove(
            CharacterStat::Stress,
            (g.field("stressReduction") * mult * dmpd) as f32,
        );
        update_awake_fatigue_hunger(
            &mut self.stats,
            &self.ch.traits,
            &self.moodles,
            &self.body,
            &g,
            input,
            sdm,
        );
        self.update_idle_square_time();
        let in_combat =
            self.stats.last_very_close_zombies > 0 || self.stats.last_num_chasing_zombies >= 3;
        if in_combat {
            self.stats.reset(CharacterStat::Idleness);
        } else if self.is_currently_idle() && self.ch.current_square.is_some() {
            if self.ch.last_square_same && self.ch.idle_square_time >= 1800.0 {
                let v = f64::from(self.stats.get(CharacterStat::Idleness))
                    + g.field("idleIncreaseRate") * mult * dmpd;
                self.stats.set(CharacterStat::Idleness, v as f32);
            }
            if self.ch.current_square.is_some_and(|s| s.in_room) {
                let v = f64::from(self.stats.get(CharacterStat::Idleness))
                    + g.field("idleIncreaseRate") / 3.0 * mult * dmpd;
                self.stats.set(CharacterStat::Idleness, v as f32);
            }
        } else if !self.ch.sitting {
            let v = f64::from(self.stats.get(CharacterStat::Idleness))
                - g.field("idleDecreaseRate") * mult * dmpd;
            self.stats.set(CharacterStat::Idleness, v as f32);
        }
    }

    /// IsoGameCharacter.updateIdleSquareTime
    fn update_idle_square_time(&mut self) {
        if self.ch.last_square_same {
            if self.ch.idle_square_time <= 3600.0 {
                self.ch.idle_square_time += 1.0
                    * self.world.game_time.get_multiplier()
                    * self.world.game_time.get_delta_minutes_per_day();
            }
        } else {
            self.ch.idle_square_time = 0.0;
        }
    }

    /// The body's part of zombie.characters.IsoGameCharacter.updateInternal for a player outside multiplayer: from the
    /// toxic building to the `autoDrink` in `calculateStats`. Between the medicines and `BodyDamage.Update` the
    /// original runs the character's timed action, which is the caller's; `finish_update` runs the rest.
    pub fn update_until_drinking(&mut self) -> Result<(), String> {
        let thirty = self.world.game_time.get_thirty_fps_multiplier();
        self.update_toxic_building(thirty);
        self.update_fears(thirty);
        self.update_moodles()?;
        self.update_medicines(thirty);
        self.update_sanity();
        self.update_body()?;
        self.calculate_stats_until_drinking();
        Ok(())
    }

    /// The rest of `updateInternal` after `autoDrink`.
    pub fn finish_update(&mut self) {
        self.calculate_stats_after_drinking();
        self.update_idle_square_time();
        self.do_sneeze_text();
        self.update_dirt();
    }

    /// IsoGameCharacter.DoSneezeText: every tick of the sneeze says it again and draws one of its two animations; the
    /// words, the voice and the animation are the owner's (`BodyDamage.sneeze_cough_active`, `CharCtx.sneeze_animation`)
    fn do_sneeze_text(&mut self) {
        if !self.ch.speaking && matches!(self.body.sneeze_cough_active, 1 | 3) {
            self.ch.sneeze_animation = self.world.rand.next(2) + 1;
        }
    }

    /// Rand.NextBool(Rand.AdjustForFramerate(chance))
    fn next_bool_for_framerate(&mut self, chance: i32) -> bool {
        let n = if self.world.server {
            (chance as f32 * 0.33333334) as i32
        } else {
            (chance as f32 * (self.world.lock_fps / 30.0)) as i32
        };
        self.world.rand.next_bool(n)
    }

    /// IsoGameCharacter.updateDirt: when dirt falls on the character; `addDirt` is the owner's (`CharCtx.dirt`)
    fn update_dirt(&mut self) {
        if self.world.server {
            return;
        }
        let mut dirt_nbr = 0;
        if self.is_running() && self.next_bool_for_framerate(3500) {
            dirt_nbr = 1;
        }
        if self.is_sprinting() && self.next_bool_for_framerate(2500) {
            dirt_nbr += self.world.rand.next_range(1, 3);
        }
        let temperature = self.stats.get(CharacterStat::Temperature);
        if temperature > 37.0 && self.next_bool_for_framerate(5000) {
            dirt_nbr += 1;
        }
        if temperature > 38.0 && self.next_bool_for_framerate(3000) {
            dirt_nbr += 1;
        }
        if !self.ch.player_moving {
            return;
        }
        let puddle = self.ch.puddle > 0.09;
        let muddy = self.ch.muddy_floor;
        if (puddle && self.next_bool_for_framerate(1500))
            || (muddy && self.next_bool_for_framerate(3000))
        {
            dirt_nbr += 1;
        }
        if dirt_nbr > 0 {
            self.ch.dirt.push((dirt_nbr, true));
        }
        dirt_nbr = 0;
        if (puddle && self.next_bool_for_framerate(1500))
            || (muddy && self.next_bool_for_framerate(3000))
        {
            dirt_nbr += 1;
        }
        if self.ch.in_trees && self.next_bool_for_framerate(1500) {
            dirt_nbr += 1;
        }
        if dirt_nbr > 0 {
            self.ch.dirt.push((dirt_nbr, false));
        }
    }

    /// updateInternal: the air of a building with a running generator
    fn update_toxic_building(&mut self, thirty: f32) {
        if !self.ch.in_toxic_building || self.ch.protected_from_toxic {
            return;
        }
        let fatigue = self.stats.get(CharacterStat::Fatigue);
        if fatigue < 1.0 {
            self.stats.add(CharacterStat::Fatigue, 1.0E-4 * thirty);
        }
        if fatigue > 0.8 {
            self.body.body_parts[body_part_type::HEAD].reduce_health(0.1 * thirty);
        }
        self.body.body_parts[body_part_type::TORSO_UPPER].reduce_health(0.1 * thirty);
    }

    /// updateInternal: the panic of the agoraphobic, of the claustrophobic and of bleeding
    fn update_fears(&mut self, thirty: f32) {
        let in_room = self.ch.current_square.is_some_and(|s| s.in_room);
        let in_vehicle = self.ch.vehicle_inside_temperature.is_some();
        if self.ch.has_trait("Agoraphobic") && !in_room {
            self.stats.add(CharacterStat::Panic, 0.5 * thirty);
        }
        if self.ch.has_trait("Claustrophobic") && (in_room || in_vehicle) {
            let n = if in_vehicle { 60 } else { self.ch.room_size };
            if n > 0 && n < 70 {
                let del = pz_math::max(0.0, 1.0 - n as f32 / 70.0);
                let panic_inc = 0.6 * del * thirty;
                self.stats.add(CharacterStat::Panic, panic_inc);
            }
        }
        let bleeding = self.body.get_num_parts_bleeding();
        if bleeding > 0 {
            let del = (1.0 - self.body.overall_body_health / 100.0) * bleeding as f32;
            let fear = if self.ch.has_trait("Hemophobic") {
                0.4f32
            } else {
                0.2
            };
            self.stats.add(CharacterStat::Panic, fear * del * thirty);
        }
    }

    /// updateInternal: beta blockers, antidepressants and sleeping tablets wear off. The owner stops the action queue
    /// of a sleeping character (`StopAllActionQueue`).
    fn update_medicines(&mut self, thirty: f32) {
        let ch = &mut self.ch;
        if ch.asleep {
            ch.beta_effect = 0.0;
            ch.sleeping_tablet_effect = 0.0;
        }
        if ch.beta_effect > 0.0 {
            ch.beta_effect -= thirty;
            self.stats.remove(CharacterStat::Panic, 0.6 * thirty);
        } else {
            ch.beta_delta = 0.0;
        }
        if ch.depress_first_take_time > 0.0 || ch.depress_effect > 0.0 {
            ch.depress_first_take_time -= thirty;
            if ch.depress_first_take_time < 0.0 {
                ch.depress_first_take_time = -1.0;
                ch.depress_effect -= thirty;
                self.stats.remove(CharacterStat::Unhappiness, 0.03 * thirty);
            }
        }
        if ch.depress_effect < 0.0 {
            ch.depress_effect = 0.0;
        }
        if ch.sleeping_tablet_effect > 0.0 {
            ch.sleeping_tablet_effect -= thirty;
            let fatigue = 0.0016666667 * ch.sleeping_tablet_delta * thirty;
            self.stats.add(CharacterStat::Fatigue, fatigue);
        } else {
            ch.sleeping_tablet_delta = 0.0;
        }
    }

    /// updateInternal: panic and tiredness against the sanity
    fn update_sanity(&mut self) {
        match self.moodles.get_moodle_level(MoodleType::Panic) {
            2 => {
                self.stats.remove(CharacterStat::Sanity, 3.2E-7);
            }
            3 => {
                self.stats.remove(CharacterStat::Sanity, 4.8000004E-7);
            }
            4 => {
                self.stats.remove(CharacterStat::Sanity, 8.0E-7);
            }
            0 => {
                self.stats.add(CharacterStat::Sanity, 1.0E-7);
            }
            _ => {}
        }
        if self.moodles.get_moodle_level(MoodleType::Tired) == 4 {
            self.stats.remove(CharacterStat::Sanity, 2.0E-6);
        }
    }

    /// IsoGameCharacter.isCurrentlyIdle (a player on a server whose network states are unset)
    pub(super) fn is_currently_idle(&self) -> bool {
        let moving_on_foot =
            self.ch.player_moving && (self.ch.walking || self.ch.running || self.ch.sprinting);
        let tired_sitting =
            self.ch.sitting && self.moodles.get_moodle_level(MoodleType::Endurance) >= 1;
        let panicking = self.moodles.get_moodle_level(MoodleType::Panic) > 1;
        let in_combat =
            self.stats.last_very_close_zombies > 0 || self.stats.last_num_chasing_zombies >= 3;
        !(moving_on_foot
            || self.ch.asleep
            || tired_sitting
            || self.ch.reading
            || self.ch.has_actions
            || panicking
            || in_combat)
    }

    /// IsoGameCharacter.updateMorale
    fn update_morale(&mut self) {
        let mut modv = 1.0 - self.stats.get_nicotine_stress() - 0.5;
        modv *= 1.0E-4;
        if modv > 0.0 {
            modv += 0.5;
        }
        self.stats
            .add(CharacterStat::Morale, pz_math::clamp(modv, 0.0, 1.0));
    }

    /// IsoGameCharacter.updateFitness
    fn update_fitness(&mut self) {
        self.stats.set(
            CharacterStat::Fitness,
            self.ch.perk_fitness as f32 / 5.0 - 1.0,
        );
    }
}

#[cfg(test)]
mod awake_needs_tests {
    use super::*;
    use crate::zombie::zomboid_globals::LOADED;

    fn globals() -> ZomboidGlobals {
        let mut g = ZomboidGlobals::default();
        for (name, value) in [
            ("thirstIncrease", 0.125),
            ("thirstSleepingIncrease", 0.0625),
            ("hungerIncrease", 0.125),
            ("hungerIncreaseWhenWellFed", 0.03125),
            ("hungerIncreaseWhenExercise", 0.75),
            ("fatigueIncrease", 0.125),
            ("stressReduction", 0.5),
        ] {
            let i = LOADED.iter().position(|(field, _)| *field == name).unwrap();
            g.loaded[i] = value;
        }
        g
    }

    fn sandbox(decrease: i32) -> SandboxOptions {
        let mut s = SandboxOptions::new();
        let i = s.get_option_by_name("StatsDecrease").unwrap();
        s.set_value_from_object(
            i,
            &crate::se::krka::kahlua::vm::object::Object::Number(f64::from(decrease)),
        );
        s
    }

    fn input() -> AwakeNeedsInput {
        AwakeNeedsInput {
            multiplier: 1.0,
            delta_minutes_per_day: 1.0,
            is_local_instance: true,
            ..Default::default()
        }
    }

    fn stats() -> Stats {
        let mut stats = Stats::default();
        stats.set(CharacterStat::Endurance, 0.5);
        stats.set(CharacterStat::Hunger, 0.0);
        stats.set(CharacterStat::Thirst, 0.0);
        stats.set(CharacterStat::Fatigue, 0.0);
        stats.set(CharacterStat::Stress, 0.25);
        stats
    }

    #[test]
    fn raw_running_affects_thirst_but_not_stationary_hunger() {
        let mut s = stats();
        let body = BodyDamage::new(false);
        let traits = CharacterTraits::default();
        let moodles = Moodles::default();
        let sandbox = sandbox(3);
        let globals = globals();
        let mut frame = input();
        frame.running = true;
        update_awake_needs(&mut s, &traits, &moodles, &body, &sandbox, &globals, frame);
        assert_eq!(s.get(CharacterStat::Thirst).to_bits(), 0.15f32.to_bits());
        assert_eq!(s.get(CharacterStat::Hunger), 0.125);
        assert_eq!(s.get(CharacterStat::Fatigue), 0.0625);
        assert_eq!(s.get(CharacterStat::Endurance), 0.5);
        assert_eq!(s.get(CharacterStat::Stress), 0.25);
        // The raw running multiplier is only for IsoPlayer.getInstance().
        let mut remote = stats();
        frame.is_local_instance = false;
        update_awake_needs(
            &mut remote,
            &traits,
            &moodles,
            &body,
            &sandbox,
            &globals,
            frame,
        );
        assert_eq!(remote.get(CharacterStat::Thirst), 0.125);
    }

    #[test]
    fn food_eaten_and_swipe_choose_original_hunger_branches() {
        let traits = CharacterTraits::default();
        let mut moodles = Moodles::default();
        let body = BodyDamage::new(false);
        let sandbox = sandbox(3);
        let globals = globals();
        for (fed, running, moving, swipe, expected) in [
            (0, false, false, false, 0.0625),
            (0, true, true, false, 0.125),
            (0, false, false, true, 0.125),
            (1, false, false, false, 0.03125),
            (1, true, false, false, 0.03125),
            (1, true, true, false, 0.375),
            (1, false, false, true, 0.375),
        ] {
            let mut s = stats();
            s.set(CharacterStat::Hunger, 0.5);
            moodles.moodles[MoodleType::FoodEaten as usize].level = fed;
            let frame = AwakeNeedsInput {
                running,
                player_moving: moving,
                in_swipe_state: swipe,
                ..input()
            };
            update_awake_needs(&mut s, &traits, &moodles, &body, &sandbox, &globals, frame);
            assert_eq!(s.get(CharacterStat::Hunger), 0.5 + expected);
        }
    }

    #[test]
    fn traits_thermoregulator_rest_and_sandbox_preserve_float_order() {
        let mut s = stats();
        s.set(CharacterStat::Endurance, 1.0);
        s.set(CharacterStat::Hunger, 0.25);
        let mut body = BodyDamage::new(true);
        let thermo = body.thermoregulator.as_mut().unwrap();
        thermo.fluids_multiplier = 1.25;
        thermo.fatigue_multiplier = 1.75;
        let mut traits = CharacterTraits::default();
        for name in [
            "HighThirst",
            "LowThirst",
            "HeartyAppetite",
            "LightEater",
            "NeedsLessSleep",
            "NeedsMoreSleep",
        ] {
            traits.add(ResourceLocation::of(name).unwrap());
        }
        let frame = AwakeNeedsInput {
            multiplier: 0.8,
            delta_minutes_per_day: 0.5,
            resting: true,
            ..input()
        };
        update_awake_needs(
            &mut s,
            &traits,
            &Moodles::default(),
            &body,
            &sandbox(2),
            &globals(),
            frame,
        );
        // Expected values calculated from the pinned Java arithmetic with
        // these explicit synthetic inputs, not game tuning constants.
        assert_eq!(s.get(CharacterStat::Thirst).to_bits(), 0.1f32.to_bits());
        assert_eq!(
            s.get(CharacterStat::Hunger).to_bits(),
            (0.25f32 + 0.0675f32).to_bits()
        );
        let expected_fatigue = (0.125f64
            * 1.6
            * f64::from(0.3f32)
            * f64::from(0.8f32)
            * 0.5
            * f64::from(1.3f32)
            * 1.75
            / 1.5) as f32;
        assert_eq!(
            s.get(CharacterStat::Fatigue).to_bits(),
            expected_fatigue.to_bits()
        );
    }

    #[test]
    fn legacy_sleep_thirst_ignores_running_and_thermoregulator() {
        let mut s = stats();
        let mut body = BodyDamage::new(true);
        body.thermoregulator.as_mut().unwrap().fluids_multiplier = 4.0;
        let frame = AwakeNeedsInput {
            running: true,
            ..input()
        };
        update_thirst_needs(
            &mut s,
            &CharacterTraits::default(),
            &body,
            &globals(),
            frame,
            2.0,
            true,
        );
        assert_eq!(s.get(CharacterStat::Thirst), 0.125);
        assert_eq!(s.get(CharacterStat::Hunger), 0.0);
        assert_eq!(s.get(CharacterStat::Fatigue), 0.0);
    }
}
