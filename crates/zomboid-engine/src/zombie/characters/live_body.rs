//! The body of the simulated player on the game's clock: `IsoPlayer.updateInternal2`'s `nutrition.update()` and the part
//! of `IsoGameCharacter.updateInternal` that `PlayerBody` ports (moodles, medicines, `BodyDamage.Update`,
//! `calculateStats`), proven by the `body` and `playerday` oracle cases.
//!
//! Ownership restructured, values kept: `PlayerBody` takes the state of `LocalPlayer` for the tick and gives it back.
use std::rc::Rc;

use super::body_damage::body_sim::{BodyWorld, PlayerBody, Sneeze, SquareFacts};
use super::iso_game_character::IsoGameCharacter;
use super::player_runtime::LocalPlayer;
use super::stats::{CharacterStat, Stats};
use crate::java::Random;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::game_time::GameTime;
use crate::zombie::iso::weather::climate_manager::ClimateManager;
use crate::zombie::sandbox_options::SandboxOptions;
use crate::zombie::scripting::objects::moodle_type::MoodleType;
use crate::zombie::zomboid_globals::ZomboidGlobals;

/// The medicines' fields of `IsoGameCharacter` and `IsoPlayer`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MedicineEffects {
    pub depress_effect: f32,
    pub depress_first_take_time: f32,
    pub beta_effect: f32,
    pub beta_delta: f32,
    pub pain_effect: f32,
    pub pain_delta: f32,
    pub sleeping_tablet_effect: f32,
    pub sleeping_tablet_delta: f32,
    pub reduce_infection_power: f32,
    pub time_since_last_smoke: f32,
    pub sleeping_pills: SleepingPills,
}

/// The fields of `IsoGameCharacter` that sleeping and resting use and that a save does not hold.
#[derive(Clone, Debug, PartialEq)]
pub struct SleepState {
    pub bed_type: String,
    /// `getBed() != null && getBed().isTent()`
    pub bed_is_tent: bool,
    pub time_of_sleep: f32,
    pub delay_to_actually_sleep: f32,
    pub resting: bool,
    /// `forceAwake()` was called: IsoPlayer.processWakingUp reads it
    pub force_wake_up: bool,
}

impl Default for SleepState {
    fn default() -> Self {
        SleepState {
            bed_type: "averageBed".into(),
            bed_is_tent: false,
            time_of_sleep: 0.0,
            delay_to_actually_sleep: 0.0,
            resting: false,
            force_wake_up: false,
        }
    }
}

/// zombie.characters.IsoPlayer's `sleepingPillsTaken` and `lastPillsTaken`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SleepingPills {
    pub taken: i32,
    /// `GameTime.calender.getTimeInMillis()` of the last one
    pub last: i64,
}

impl SleepingPills {
    /// zombie.characters.IsoPlayer.setSleepingPillsTaken (no god mode)
    pub fn set_taken(&mut self, taken: i32, stats: &Stats, now: i64) {
        self.taken = taken;
        if stats.get(CharacterStat::Intoxication) > 10.0 {
            self.taken += 1;
        }
        self.last = now;
    }

    /// zombie.characters.IsoPlayer.updateSleepingPillsTaken: one pill wears off two hours after the last
    pub fn update(&mut self, stats: &Stats, now: i64) {
        if self.taken > 0 && self.last > 0 && now - self.last > 7_200_000 {
            self.set_taken(self.taken - 1, stats, now);
        }
    }
}

impl Default for MedicineEffects {
    /// The field initialisers.
    fn default() -> Self {
        MedicineEffects {
            depress_effect: 0.0,
            depress_first_take_time: -1.0,
            beta_effect: 0.0,
            beta_delta: 0.0,
            pain_effect: 0.0,
            pain_delta: 0.0,
            sleeping_tablet_effect: 0.0,
            sleeping_tablet_delta: 0.0,
            reduce_infection_power: 0.0,
            time_since_last_smoke: 0.0,
            sleeping_pills: SleepingPills::default(),
        }
    }
}

macro_rules! saved_effects {
    ($m:ident) => {
        $m!(
            depress_effect,
            depress_first_take_time,
            beta_effect,
            beta_delta,
            pain_effect,
            pain_delta,
            sleeping_tablet_effect,
            sleeping_tablet_delta,
            reduce_infection_power,
            time_since_last_smoke
        )
    };
}

impl MedicineEffects {
    /// The effects a character has (a save holds them all but the pills taken).
    pub fn of(c: &IsoGameCharacter) -> MedicineEffects {
        macro_rules! read {
            ($($f:ident),*) => { MedicineEffects { $($f: c.$f,)* sleeping_pills: SleepingPills::default() } };
        }
        saved_effects!(read)
    }

    pub fn give(&self, c: &mut IsoGameCharacter) {
        macro_rules! write {
            ($($f:ident),*) => { $(c.$f = self.$f;)* };
        }
        saved_effects!(write);
    }

    /// What someone else changed from `before` to `now`, over what these became since.
    pub fn take_changes(&mut self, before: &MedicineEffects, now: &MedicineEffects) {
        macro_rules! change {
            ($($f:ident),*) => { $(if before.$f != now.$f { self.$f = now.$f; })* };
        }
        saved_effects!(change);
        if before.sleeping_pills != now.sleeping_pills {
            self.sleeping_pills = now.sleeping_pills;
        }
    }
}

/// What a tick of the body reads of the world around the player.
#[derive(Clone, Debug)]
pub struct BodyFacts {
    /// `GameTime.getInstance()` of this step: its multiplier covers all the time since the last one
    pub game_time: GameTime,
    /// `PerformanceSettings.getLockFPS()`: how many of these steps a real second has
    pub lock_fps: f32,
    pub climate: Rc<ClimateManager>,
    /// `IsoWorld.instance.isHydroPowerOn()`
    pub hydro_power_on: bool,
    /// `IsoPlayer.getHoursSurvived()`
    pub hours_survived: f64,
    pub square: Option<SquareFacts>,
    /// `getRoomSize()`, -1 outside a room
    pub room_size: i32,
    pub in_building: bool,
    pub in_toxic_building: bool,
    pub corpse_count: i32,
    pub in_trees: bool,
    /// `updateDirt`'s `bMuddyFloor` and `getPuddlesInGround()`
    pub muddy_floor: bool,
    pub puddle: f32,
    pub stress_from_sounds: f32,
}

impl BodyFacts {
    /// A quiet square in the open, at ground level.
    pub fn outdoors(game_time: GameTime, lock_fps: f32, climate: Rc<ClimateManager>) -> BodyFacts {
        BodyFacts {
            game_time,
            lock_fps,
            climate,
            hydro_power_on: false,
            hours_survived: 0.0,
            square: Some(SquareFacts::default()),
            room_size: -1,
            in_building: false,
            in_toxic_building: false,
            corpse_count: 0,
            in_trees: false,
            muddy_floor: false,
            puddle: 0.0,
            stress_from_sounds: 0.0,
        }
    }
}

/// What only the controller's states know of the player.
#[derive(Clone, Copy, Debug, Default)]
pub struct BodyActivity {
    /// `isAttacking()`, with `WeaponType.getWeaponType(player)`'s `type`
    pub attacking: Option<&'static str>,
    pub fitness_exercise: bool,
    /// `isCurrentState(SwipeStatePlayer)`
    pub in_swipe_state: bool,
    /// one of `Nutrition.updateCalories`' states: SwipeStatePlayer, ClimbOverFenceState, ClimbThroughWindowState
    pub in_swipe_or_climb_state: bool,
    /// `isSitOnGround() || isSittingOnFurniture()`
    pub sitting: bool,
}

/// The fields of the original's player only this simulation reads, between ticks.
pub struct LiveBody {
    pub body: PlayerBody<Random>,
    /// the square of the last tick (`IsoMovingObject.last`)
    last_square: Option<(i32, i32, i32)>,
    /// IsoPlayer.hypothermiaCache and hyperthermiaCache
    temperature_cache: [i32; 2],
}

impl LiveBody {
    pub fn new(sandbox: SandboxOptions, globals: ZomboidGlobals) -> LiveBody {
        let world = BodyWorld {
            game_time: GameTime::default(),
            sandbox,
            globals,
            climate: Rc::new(ClimateManager::default()),
            hydro_power_on: false,
            server: false,
            lock_fps: 30.0,
            rand: RandAbstract::new(Random::new(
                crate::zombie::core::random::pz_seed_generator::seed(0),
            )),
        };
        LiveBody {
            body: PlayerBody::new(world),
            last_square: None,
            temperature_cache: [-1; 2],
        }
    }

    /// The sneeze or cough that began in the last tick; its owner takes it before the next one.
    pub fn take_sneeze(&mut self) -> Option<Sneeze> {
        self.body.ch.sneeze.take()
    }

    /// The body parts whose bleeding stained the clothes and the skin since the last call.
    pub fn take_bleed_blood(&mut self) -> Vec<i32> {
        std::mem::take(&mut self.body.ch.bleed_blood)
    }

    pub(super) fn spill_floor_blood(&mut self, kinds: impl Iterator<Item = i32>) {
        self.body.ch.floor_blood.extend(kinds);
    }

    /// The types of the blood that dropped on the ground since the last call (IsoGameCharacter.splatBloodFloor).
    pub fn take_floor_blood(&mut self) -> Vec<i32> {
        std::mem::take(&mut self.body.ch.floor_blood)
    }

    /// The state both sides have, exchanged: called once before and once after the tick.
    fn exchange(&mut self, p: &mut LocalPlayer, rand: &mut RandAbstract<Random>) {
        let b = &mut self.body;
        std::mem::swap(&mut b.stats, &mut p.stats);
        std::mem::swap(&mut b.body, &mut p.body_damage);
        std::mem::swap(&mut b.moodles, &mut p.moodles);
        std::mem::swap(&mut b.nutrition, &mut p.nutrition);
        std::mem::swap(&mut b.ch.traits, &mut p.traits);
        std::mem::swap(&mut b.ch.worn, &mut p.worn);
        std::mem::swap(&mut b.world.rand, rand);
    }

    fn take_facts(
        &mut self,
        p: &LocalPlayer,
        facts: BodyFacts,
        a: BodyActivity,
    ) -> Result<(), String> {
        let w = &mut self.body.world;
        w.game_time = facts.game_time;
        w.lock_fps = facts.lock_fps;
        w.climate = facts.climate;
        w.hydro_power_on = facts.hydro_power_on;
        let e = p.effects;
        let c = &mut self.body.ch;
        c.hours_survived = facts.hours_survived;
        c.current_square = facts.square;
        c.square_field_set = facts.square.is_some();
        c.last_square_same = self.last_square == p.current_square;
        self.last_square = p.current_square;
        c.room_size = facts.room_size;
        c.in_building = facts.in_building;
        c.in_toxic_building = facts.in_toxic_building;
        c.corpse_count = facts.corpse_count;
        c.in_trees = facts.in_trees;
        c.muddy_floor = facts.muddy_floor;
        c.puddle = facts.puddle;
        c.stress_from_sounds = facts.stress_from_sounds;
        c.is_local_instance = true;
        c.health = p.base.health;
        c.first_action_calories_modifier = p.action_calories_modifier;
        c.has_actions = p.timed_action_active || p.action_calories_modifier.is_some();
        c.running = p.running;
        c.sprinting = p.sprinting;
        c.walking = p.walking;
        c.sneaking = p.sneaking;
        c.player_moving = p.player_moving;
        c.asleep = p.asleep;
        c.all_players_asleep = p.asleep;
        c.bed_type.clone_from(&p.sleep.bed_type);
        c.bed_is_tent = p.sleep.bed_is_tent;
        c.time_of_sleep = p.sleep.time_of_sleep;
        c.delay_to_actually_sleep = p.sleep.delay_to_actually_sleep;
        c.resting = p.sleep.resting;
        c.force_wake_up = p.sleep.force_wake_up;
        c.allow_sprint = p.allow_sprint && p.can_sprint_equipment;
        c.current_speed = p.current_speed;
        c.capacity_weight = p.inventory.current_carry_weight()?;
        c.max_weight = p.max_weight;
        c.max_weight_delta = p.max_weight_delta;
        c.perk_fitness = p.perk_level("Fitness");
        c.perk_strength = p.perk_level("Strength");
        c.ongoing_stiffness = !p.fitness.bodypart_to_inc_stiffness.is_empty();
        c.moodle_cant_sprint = p.moodle_cant_sprint;
        c.sitting = a.sitting;
        c.in_swipe_state = a.in_swipe_state;
        c.in_swipe_or_climb_state = a.in_swipe_or_climb_state;
        c.attacking = a.attacking.is_some();
        c.attack_weapon = a.attacking.unwrap_or_default();
        c.fitness_exercise = a.fitness_exercise;
        c.depress_effect = e.depress_effect;
        c.depress_first_take_time = e.depress_first_take_time;
        c.beta_effect = e.beta_effect;
        c.beta_delta = e.beta_delta;
        c.pain_effect = e.pain_effect;
        c.pain_delta = e.pain_delta;
        c.sleeping_tablet_effect = e.sleeping_tablet_effect;
        c.sleeping_tablet_delta = e.sleeping_tablet_delta;
        c.reduce_infection_power = e.reduce_infection_power;
        c.time_since_last_smoke = e.time_since_last_smoke;
        c.sleeping_pills_taken = e.sleeping_pills.taken;
        Ok(())
    }

    fn give_back(&mut self, p: &mut LocalPlayer) {
        let c = &self.body.ch;
        p.max_weight = c.max_weight;
        p.moodle_cant_sprint = c.moodle_cant_sprint;
        p.sleep.time_of_sleep = c.time_of_sleep;
        p.sleep.force_wake_up = c.force_wake_up;
        p.effects = MedicineEffects {
            depress_effect: c.depress_effect,
            depress_first_take_time: c.depress_first_take_time,
            beta_effect: c.beta_effect,
            beta_delta: c.beta_delta,
            pain_effect: c.pain_effect,
            pain_delta: c.pain_delta,
            sleeping_tablet_effect: c.sleeping_tablet_effect,
            sleeping_tablet_delta: c.sleeping_tablet_delta,
            reduce_infection_power: c.reduce_infection_power,
            time_since_last_smoke: c.time_since_last_smoke,
            sleeping_pills: p.effects.sleeping_pills,
        };
    }

    /// One update: the nutrition, then `updateInternal`'s body with `autoDrink` in its place. A character that dies in
    /// it drinks nothing.
    pub fn tick(
        &mut self,
        p: &mut LocalPlayer,
        facts: BodyFacts,
        activity: BodyActivity,
        rand: &mut RandAbstract<Random>,
        auto_drink: impl FnOnce(&mut LocalPlayer) -> Result<(), String>,
    ) -> Result<(), String> {
        let now = facts.game_time.calendar_millis();
        p.effects.sleeping_pills.update(&p.stats, now);
        self.take_facts(p, facts, activity)?;
        self.exchange(p, rand);
        self.body.ch.sneeze = None;
        self.body.update_nutrition();
        let done = self.body.update_until_drinking();
        if self.body.ch.sneeze.is_some_and(|s| s.muffled) {
            p.tissues_used += 1;
        }
        self.exchange(p, rand);
        self.give_back(p);
        done?;
        if p.is_dead() {
            p.base.health = 0.0;
            return Ok(());
        }
        auto_drink(p)?;
        self.exchange(p, rand);
        self.body.finish_update();
        self.exchange(p, rand);
        self.update_temperature_check(p);
        Ok(())
    }

    /// zombie.characters.IsoPlayer.OnDeath's `getMoodles().Update()`: only the dead moodle stays.
    pub fn update_moodles_of_dead(&mut self, p: &mut LocalPlayer) -> Result<(), String> {
        let mut rand = self.body.world.rand.clone();
        self.exchange(p, &mut rand);
        self.body.ch.health = p.base.health;
        let done = self.body.update_moodles();
        self.exchange(p, &mut rand);
        done
    }

    /// zombie.characters.IsoPlayer.updateTemperatureCheck: freezing or overheating wakes the player up.
    fn update_temperature_check(&mut self, p: &mut LocalPlayer) {
        let moodles = [MoodleType::Hypothermia, MoodleType::Hyperthermia];
        for (cache, moodle) in self.temperature_cache.iter_mut().zip(moodles) {
            let level = p.moodles.get_moodle_level(moodle);
            if *cache == -1 || *cache != level {
                if level >= 3 && level > *cache && p.asleep {
                    p.sleep.force_wake_up = true;
                }
                *cache = level;
            }
        }
    }
}
