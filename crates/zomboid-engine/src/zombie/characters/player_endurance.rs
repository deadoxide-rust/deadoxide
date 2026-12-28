//! Standing local-human endurance update (IsoPlayer.updateEndurance, 3217-3349).
//! No body tick, moodle refresh, movement update or game-time advance is performed here.
use super::body_damage::nutrition::Nutrition;
use super::moodles::moodles::Moodles;
use super::stats::{CharacterStat, Stats};
use super::traits::character_traits::CharacterTraits;
use crate::zombie::scripting::objects::{
    moodle_type::MoodleType, resource_location::ResourceLocation,
};

/// Facts at the original call site, IsoPlayer.updateInternal2:2473.
/// currentSpeed and isPlayerMoving still belong to the previous movement tick;
/// running/sprinting are the *resolved accessor results* after this tick's input.
/// The caller supplies loaded globals and GameTime, not frame-rate estimates.
#[derive(Clone, Copy, Debug)]
pub struct EnduranceInputs {
    pub current_speed: f32,
    pub running: bool,
    pub sprinting: bool,
    pub player_moving: bool,
    pub sneaking: bool,
    pub dragging_corpse: bool,
    pub sitting: bool,
    pub resting: bool,
    pub in_vehicle: bool,
    pub is_animal: bool,
    pub game_client: bool,
    pub game_server: bool,
    pub fitness_level: i32,
    pub multiplier: f32,
    /// ZomboidGlobals.runningEnduranceReduce (double)
    pub running_endurance_reduce: f64,
    /// ZomboidGlobals.sprintingEnduranceReduce (double)
    pub sprinting_endurance_reduce: f64,
    /// ZomboidGlobals.imobileEnduranceReduce (double)
    pub imobile_endurance_reduce: f64,
    /// ZomboidGlobals.sittingEnduranceMultiplier (double)
    pub sitting_endurance_multiplier: f64,
    /// SandboxOptions.endRegen.getValue(), not its multiplier.
    pub end_regen: i32,
}

fn has_trait(traits: &CharacterTraits, name: &str) -> bool {
    ResourceLocation::of(name).is_ok_and(|id| traits.get(&id))
}

/// IsoGameCharacter.getPacingMod:4518-4541.
pub fn pacing_mod(level: i32) -> f32 {
    match level {
        1 => 0.8,
        2 => 0.75,
        3 => 0.7,
        4 => 0.65,
        5 => 0.6,
        6 => 0.57,
        7 => 0.53,
        8 => 0.49,
        9 => 0.46,
        10 => 0.43,
        _ => 0.9,
    }
}

/// IsoGameCharacter.getHyperthermiaMod:4543-4550.
pub fn hyperthermia_mod(level: i32) -> f32 {
    if level == 4 {
        2.0
    } else {
        1.0
    }
}

/// IsoGameCharacter.getRecoveryMod:4602-4675. Keep the sequential float
/// multiplications and strict nutritional thresholds of the original.
pub fn recovery_mod(level: i32, traits: &CharacterTraits, nutrition: &Nutrition) -> f32 {
    let mut value: f32 = match level {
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
    for (name, multiplier) in [
        ("Obese", 0.4f32),
        ("Overweight", 0.7),
        ("Very Underweight", 0.7),
        ("Emaciated", 0.3),
    ] {
        if has_trait(traits, name) {
            value *= multiplier;
        }
    }
    if nutrition.lipids < -1500.0 {
        value *= 0.2;
    } else if nutrition.lipids < -1000.0 {
        value *= 0.5;
    }
    if nutrition.proteins < -1500.0 {
        value *= 0.2;
    } else if nutrition.proteins < -1000.0 {
        value *= 0.5;
    }
    value
}

/// SandboxOptions.getEnduranceRegenMultiplier:390-398.
pub fn endurance_regen_multiplier(end_regen: i32) -> f64 {
    match end_regen {
        1 => 1.8,
        2 => 1.3,
        4 => 0.7,
        5 => 0.4,
        _ => 1.0,
    }
}

fn expenditure_delta(
    traits: &CharacterTraits,
    fitness: i32,
    hyperthermia: i32,
    factor: f32,
) -> f32 {
    let mut enddelta = 1.4f32;
    if has_trait(traits, "Overweight") {
        enddelta = 2.9;
    }
    if has_trait(traits, "Athletic") {
        enddelta = 0.8;
    }
    enddelta *= factor;
    enddelta *= pacing_mod(fitness);
    enddelta *= hyperthermia_mod(hyperthermia);
    enddelta
}

/// IsoPlayer.updateEndurance:3217-3349. Stats.add/remove clamp after each
/// operation; the moodle levels are the cached levels at entry, not recomputed
/// from endurance after a removal. Java double arithmetic is retained where
/// ZomboidGlobals or an unsuffixed double literal starts the expression.
///
/// Animal/client guards are original no-ops. Vehicle and server execution are outside this port's scope. Dragging's endurance arithmetic is
/// supported given a resolved flag; the actual corpse-dragging system is not here.
pub fn update_endurance(
    stats: &mut Stats,
    moodles: &Moodles,
    traits: &CharacterTraits,
    nutrition: &Nutrition,
    input: EnduranceInputs,
) -> Result<(), String> {
    if input.in_vehicle {
        return Err("not ported: IsoPlayer.updateEnduranceWhileInVehicle".into());
    }
    if input.is_animal || input.game_client {
        return Ok(());
    }
    if input.game_server {
        return Err("not ported: IsoPlayer.updateEndurance server branch".into());
    }
    if input.sitting || input.resting {
        // IsoPlayer.updateEnduranceWhileSitting
        let mut mul = input.sitting_endurance_multiplier as f32;
        mul *= 1.0 - stats.get(CharacterStat::Fatigue) * 0.8;
        mul *= input.multiplier;
        let amount = input.imobile_endurance_reduce
            * endurance_regen_multiplier(input.end_regen)
            * f64::from(recovery_mod(input.fitness_level, traits, nutrition))
            * f64::from(mul);
        stats.add(CharacterStat::Endurance, amount as f32);
        return Ok(());
    }
    let heavy = moodles.get_moodle_level(MoodleType::HeavyLoad);
    let hyperthermia = moodles.get_moodle_level(MoodleType::Hyperthermia);
    let sneak_multiplier = if input.sneaking { 1.5f32 } else { 1.0 };
    let asthma_multiplier = if has_trait(traits, "Asthmatic") {
        1.0f32
    } else {
        0.7
    };

    // 3225-3267: sprinting and corpse dragging both select sprint depletion.
    if input.current_speed > 0.0 && (input.running || input.sprinting || input.dragging_corpse) {
        let reduce = if input.sprinting || input.dragging_corpse {
            input.sprinting_endurance_reduce
        } else {
            input.running_endurance_reduce
        };
        let enddelta = expenditure_delta(traits, input.fitness_level, hyperthermia, 2.3);
        let amount = reduce
            * f64::from(enddelta)
            * 0.5
            * f64::from(asthma_multiplier)
            * f64::from(input.multiplier);
        let amount = if heavy == 0 {
            amount * f64::from(sneak_multiplier)
        } else {
            let weight_delta = match heavy {
                1 => 1.5f32,
                2 => 1.9,
                3 => 2.3,
                _ => 2.8,
            };
            amount * f64::from(weight_delta) * f64::from(sneak_multiplier)
        };
        stats.remove(CharacterStat::Endurance, amount as f32);
    // 3268-3311: walking with heavy load above 2.
    } else if input.current_speed > 0.0 && heavy > 2 {
        let enddelta = expenditure_delta(traits, input.fitness_level, hyperthermia, 3.0);
        let weight_delta = match heavy {
            2 => 1.5f32,
            3 => 1.9,
            4 => 2.3,
            _ => 2.8,
        };
        let amount = input.running_endurance_reduce
            * f64::from(enddelta)
            * 0.5
            * f64::from(asthma_multiplier)
            * f64::from(sneak_multiplier)
            * f64::from(input.multiplier)
            * f64::from(weight_delta)
            / 2.0;
        stats.remove(CharacterStat::Endurance, amount as f32);
    }

    // 3314-3325: independent, including movement transitions with old speed.
    if !input.player_moving {
        let mut mul = 1.0f32;
        mul *= 1.0 - stats.get(CharacterStat::Fatigue) * 0.85;
        mul *= input.multiplier;
        if heavy <= 1 {
            let amount = input.imobile_endurance_reduce
                * endurance_regen_multiplier(input.end_regen)
                * f64::from(recovery_mod(input.fitness_level, traits, nutrition))
                * f64::from(mul);
            stats.add(CharacterStat::Endurance, amount as f32);
        }
    }

    // 3327-3344: not an else-if on idle; exhausted walking's loss has no time multiplier.
    if !input.sprinting && !input.running && input.current_speed > 0.0 {
        let mut mul = 1.0f32;
        mul *= 1.0 - stats.get(CharacterStat::Fatigue);
        mul *= input.multiplier;
        if moodles.get_moodle_level(MoodleType::Endurance) < 2 {
            if heavy <= 1 {
                let amount = input.imobile_endurance_reduce / 4.0
                    * endurance_regen_multiplier(input.end_regen)
                    * f64::from(recovery_mod(input.fitness_level, traits, nutrition))
                    * f64::from(mul);
                stats.add(CharacterStat::Endurance, amount as f32);
            }
        } else {
            stats.remove(
                CharacterStat::Endurance,
                (input.running_endurance_reduce / 7.0 * f64::from(sneak_multiplier)) as f32,
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> EnduranceInputs {
        // Actual 42.21 media/lua/shared/defines.lua:5-7, not production defaults.
        EnduranceInputs {
            current_speed: 0.0,
            running: false,
            sprinting: false,
            player_moving: false,
            sneaking: false,
            dragging_corpse: false,
            sitting: false,
            resting: false,
            in_vehicle: false,
            is_animal: false,
            game_client: false,
            game_server: false,
            fitness_level: 5,
            multiplier: 1.0,
            running_endurance_reduce: 0.0000520,
            sprinting_endurance_reduce: 0.0004550,
            imobile_endurance_reduce: 0.0000930 / 3.0,
            sitting_endurance_multiplier: 5.0,
            end_regen: 3,
        }
    }
    fn stats_at(value: f32) -> Stats {
        let mut stats = Stats::default();
        stats.set(CharacterStat::Endurance, value);
        stats
    }
    fn add_trait(traits: &mut CharacterTraits, name: &str) {
        traits.add(ResourceLocation::of(name).unwrap());
    }
    fn update(stats: &mut Stats, moodles: &Moodles, inputs: EnduranceInputs) {
        update_endurance(
            stats,
            moodles,
            &CharacterTraits::default(),
            &Nutrition::new(),
            inputs,
        )
        .unwrap();
    }

    #[test]
    fn run_sprint_and_heavy_walk_use_original_double_expressions() {
        let mut m = Moodles::new();
        let mut s = stats_at(0.8);
        let mut i = input();
        i.current_speed = 1.0;
        i.running = true;
        i.player_moving = true;
        i.multiplier = 1.7;
        let d = ((1.4f32 * 2.3) * 0.6) * 1.0;
        let loss = (i.running_endurance_reduce
            * f64::from(d)
            * 0.5
            * f64::from(0.7f32)
            * f64::from(i.multiplier)) as f32;
        update(&mut s, &m, i);
        assert_eq!(s.get(CharacterStat::Endurance), 0.8f32 - loss);
        i.sprinting = true;
        i.sneaking = true;
        m.moodles[MoodleType::HeavyLoad as usize].level = 3;
        m.moodles[MoodleType::Hyperthermia as usize].level = 4;
        s = stats_at(0.8);
        let loss = (i.sprinting_endurance_reduce
            * f64::from(d * 2.0)
            * 0.5
            * f64::from(0.7f32)
            * f64::from(i.multiplier)
            * f64::from(2.3f32)
            * 1.5) as f32;
        update(&mut s, &m, i);
        assert_eq!(s.get(CharacterStat::Endurance), 0.8f32 - loss);
        i.running = false;
        i.sprinting = false;
        i.sneaking = false;
        s = stats_at(0.8);
        let d = ((1.4f32 * 3.0) * 0.6) * 2.0;
        let loss = (i.running_endurance_reduce
            * f64::from(d)
            * 0.5
            * f64::from(0.7f32)
            * f64::from(i.multiplier)
            * f64::from(1.9f32)
            / 2.0) as f32;
        update(&mut s, &m, i);
        assert_eq!(s.get(CharacterStat::Endurance), 0.8f32 - loss);
    }

    #[test]
    fn idle_and_walk_are_independent_and_exhausted_walk_ignores_time_multiplier() {
        let mut m = Moodles::new();
        let mut s = stats_at(0.5);
        s.set(CharacterStat::Fatigue, 0.4);
        let mut i = input();
        i.current_speed = 0.5;
        i.end_regen = 2;
        i.multiplier = 1.7;
        let idle = (i.imobile_endurance_reduce
            * 1.3
            * f64::from(1.2f32)
            * f64::from((1.0 - 0.4f32 * 0.85) * i.multiplier)) as f32;
        let walk = (i.imobile_endurance_reduce / 4.0
            * 1.3
            * f64::from(1.2f32)
            * f64::from((1.0 - 0.4f32) * i.multiplier)) as f32;
        update(&mut s, &m, i);
        assert_eq!(s.get(CharacterStat::Endurance), (0.5f32 + idle) + walk);
        m.moodles[MoodleType::Endurance as usize].level = 2;
        i.player_moving = true;
        i.sneaking = true;
        let loss = (i.running_endurance_reduce / 7.0 * 1.5) as f32;
        for mult in [0.0, 1.0, 50.0] {
            i.multiplier = mult;
            s = stats_at(0.5);
            update(&mut s, &m, i);
            assert_eq!(s.get(CharacterStat::Endurance), 0.5f32 - loss);
        }
    }

    #[test]
    fn traits_nutrition_and_guard_branches() {
        let mut t = CharacterTraits::default();
        add_trait(&mut t, "Overweight");
        add_trait(&mut t, "Athletic");
        add_trait(&mut t, "Obese");
        let mut n = Nutrition::new();
        n.lipids = -1500.0;
        n.proteins = -1501.0;
        assert_eq!(
            recovery_mod(5, &t, &n),
            (((1.2f32 * 0.4) * 0.7) * 0.5) * 0.2
        );
        assert_eq!(expenditure_delta(&t, 5, 3, 2.3), (0.8f32 * 2.3) * 0.6);
        assert_eq!(pacing_mod(0), 0.9);
        assert_eq!(pacing_mod(10), 0.43);
        assert_eq!(recovery_mod(11, &t, &n), 0.0);
        let m = Moodles::new();
        let mut s = stats_at(0.5);
        let mut i = input();
        i.game_client = true;
        i.sitting = true;
        update(&mut s, &m, i);
        assert_eq!(s.get(CharacterStat::Endurance), 0.5);
        i.game_client = false;
        // five times the recovery of standing still, with the fatigue's own factor
        s.set(CharacterStat::Fatigue, 0.25);
        let expected = 0.0000930 / 3.0
            * endurance_regen_multiplier(i.end_regen)
            * f64::from(recovery_mod(i.fitness_level, &t, &n))
            * f64::from(5.0f32 * 0.8 * i.multiplier);
        update_endurance(&mut s, &m, &t, &n, i).unwrap();
        assert_eq!(
            s.get(CharacterStat::Endurance),
            0.5 + expected as f32,
            "sitting"
        );
        s.set(CharacterStat::Endurance, 0.5);
        i.sitting = false;
        i.in_vehicle = true;
        assert!(update_endurance(&mut s, &m, &t, &n, i).is_err());
        assert_eq!(s.get(CharacterStat::Endurance), 0.5);
    }

    #[test]
    fn dragging_uses_sprint_rate_then_idle_and_walk_recovery_after_clamp() {
        let m = Moodles::new();
        let mut t = CharacterTraits::default();
        add_trait(&mut t, "Asthmatic");
        let mut i = input();
        i.current_speed = 0.5;
        i.dragging_corpse = true;
        let mut s = stats_at(0.00001);
        update_endurance(&mut s, &m, &t, &Nutrition::new(), i).unwrap();
        // Initial expenditure exceeds the available endurance; each Stats operation clamps.
        let idle = (i.imobile_endurance_reduce * f64::from(1.2f32)) as f32;
        let walk = (i.imobile_endurance_reduce / 4.0 * f64::from(1.2f32)) as f32;
        assert_eq!(s.get(CharacterStat::Endurance), idle + walk);
        i.player_moving = true;
        i.running = true;
        s = stats_at(0.8);
        let loss = (i.sprinting_endurance_reduce * f64::from((1.4f32 * 2.3) * 0.6) * 0.5) as f32;
        update_endurance(&mut s, &m, &t, &Nutrition::new(), i).unwrap();
        assert_eq!(s.get(CharacterStat::Endurance), 0.8f32 - loss);
    }
}
