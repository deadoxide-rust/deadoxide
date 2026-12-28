//! zombie.characters.BodyDamage.BodyDamage: the body parts, colds, infection and overall health of a character, as a
//! save stores them, with the thermoregulator.
use super::super::stats::{CharacterStat, Stats};
use super::body_part::{BodyPart, BodySandbox};
use super::body_part_type;
pub use super::thermoregulator::{ThermalNode, Thermoregulator};
use crate::java;
use crate::java::JavaRandom;
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// zombie.characters.BodyDamage.BodyDamage, the saved fields.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyDamage {
    pub body_parts: Vec<BodyPart>,
    pub catch_a_cold: f32,
    pub has_a_cold: bool,
    pub cold_strength: f32,
    /// Field initialiser -1; an int in saves since world version 222.
    pub time_to_sneeze_or_cough: f32,
    pub reduce_fake_infection: bool,
    pub health_from_food_timer: f32,
    pub pain_reduction: f32,
    pub cold_reduction: f32,
    pub infection_time: f32,
    pub infection_mortality_duration: f32,
    pub cold_damage_stage: f32,
    pub overall_body_health: f32,
    /// `None` where the save has none (the character keeps its constructed one).
    pub thermoregulator: Option<Thermoregulator>,
    // the fields the save does not hold, at their initialisers in zombie.characters.BodyDamage.BodyDamage
    pub damage_mod_count: i32,
    pub infection_growth_rate: f32,
    pub is_infected: bool,
    pub is_fake_infected: bool,
    pub standard_health_addition: f32,
    pub reduced_health_addition: f32,
    pub severly_reduced_health_addition: f32,
    pub sleeping_health_addition: f32,
    pub health_from_food: f32,
    pub health_reduction_from_severe_bad_moodles: f32,
    pub standard_health_from_food_time: i32,
    pub boredom_decrease_from_reading: f32,
    pub initial_thump_pain: f32,
    pub initial_scratch_pain: f32,
    pub initial_bite_pain: f32,
    pub initial_wound_pain: f32,
    pub continual_pain_increase: f32,
    pub pain_reduction_from_meds: f32,
    pub standard_pain_reduction_when_well: f32,
    pub old_num_zombies_visible: i32,
    pub current_num_zombies_visible: i32,
    pub panic_increase_value: f32,
    pub panic_increase_value_frame: f32,
    pub panic_reduction_value: f32,
    pub drunk_increase_value: f32,
    pub drunk_reduction_value: f32,
    pub is_on_fire: bool,
    pub burnt_to_death: bool,
    pub cold_progression_rate: f32,
    pub mild_cold_sneeze_timer_min: i32,
    pub mild_cold_sneeze_timer_max: i32,
    pub cold_sneeze_timer_min: i32,
    pub cold_sneeze_timer_max: i32,
    pub nasty_cold_sneeze_timer_min: i32,
    pub nasty_cold_sneeze_timer_max: i32,
    pub sneeze_cough_active: i32,
    pub sneeze_cough_time: i32,
    pub sneeze_cough_delay: i32,
    pub was_dragging_corpse: bool,
    pub started_dragging_corpse: bool,
}

impl BodyDamage {
    /// zombie.characters.BodyDamage.BodyDamage.save(ByteBuffer): write each BodyPart, the main fields,
    /// then the optional Thermoregulator in the original order.
    pub fn save(&self, output: &mut ByteBufferWriter) {
        let flag = |value: bool| if value { 1 } else { 0 };
        for part in &self.body_parts {
            output.put(flag(part.cut));
            output.put(flag(part.bitten));
            output.put(flag(part.scratched));
            output.put(flag(part.bandaged));
            output.put(flag(part.bleeding));
            output.put(flag(part.deep_wounded));
            output.put(flag(part.is_fake_infected));
            output.put(flag(part.is_infected));
            output.put_float(part.health);
            if part.bandaged {
                output.put_float(part.bandage_life);
            }
            output.put(flag(part.infected_wound));
            if part.infected_wound {
                output.put_float(part.wound_infection_level);
            }
            output.put_float(part.cut_time);
            output.put_float(part.bite_time);
            output.put_float(part.scratch_time);
            output.put_float(part.bleeding_time);
            output.put_float(part.alcohol_level);
            output.put_float(part.additional_pain);
            output.put_float(part.deep_wound_time);
            output.put(flag(part.have_glass));
            output.put(flag(part.get_bandage_xp));
            output.put(flag(part.stitched));
            output.put_float(part.stitch_time);
            output.put(flag(part.get_stitch_xp));
            output.put(flag(part.get_splint_xp));
            output.put_float(part.fracture_time);
            output.put(flag(part.splint));
            if part.splint {
                output.put_float(part.splint_factor);
            }
            output.put(flag(part.have_bullet));
            output.put_float(part.burn_time);
            output.put(flag(part.need_burn_wash));
            output.put_float(part.last_time_burn_wash);
            write_string(output, part.splint_item.as_deref());
            write_string(output, part.bandage_type.as_deref());
            output.put_float(part.cut_time);
            output.put_float(part.wetness);
            output.put_float(part.stiffness);
            output.put_float(part.comfrey_factor);
            output.put_float(part.garlic_factor);
            output.put_float(part.plantain_factor);
        }
        self.save_main_fields(output);
        output.put(flag(self.thermoregulator.is_some()));
        if let Some(thermoregulator) = &self.thermoregulator {
            thermoregulator.save(output);
        }
    }

    /// zombie.characters.BodyDamage.BodyDamage.saveMainFields(ByteBuffer): write cold, infection and pain fields.
    pub fn save_main_fields(&self, output: &mut ByteBufferWriter) {
        output.put_float(self.catch_a_cold);
        output.put(if self.has_a_cold { 1 } else { 0 });
        output.put_float(self.cold_strength);
        output.put_int(self.time_to_sneeze_or_cough as i32);
        output.put(if self.reduce_fake_infection { 1 } else { 0 });
        output.put_float(self.health_from_food_timer);
        output.put_float(self.pain_reduction);
        output.put_float(self.cold_reduction);
        output.put_float(self.infection_time);
        output.put_float(self.infection_mortality_duration);
        output.put_float(self.cold_damage_stage);
    }

    /// zombie.characters.BodyDamage.BodyDamage.setScratchedWindow: single-player/server path.
    pub fn set_scratched_window<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        fast_healer: bool,
        slow_healer: bool,
        injury_severity: i32,
    ) -> Result<usize, String> {
        let index = rand.next_range(
            body_part_type::HAND_L as i32,
            body_part_type::FORE_ARM_R as i32 + 1,
        ) as usize;
        let part = self
            .body_parts
            .get_mut(index)
            .ok_or("missing glass injury body part")?;
        part.reduce_health(10.0);
        part.set_scratched_window(rand, fast_healer, slow_healer, injury_severity);
        Ok(index)
    }

    /// IsoPlayer.updateFootInjuries: select a foot even when already injured.
    /// An existing deep wound with a shard consumes only the selection draw.
    pub fn generate_foot_glass_injury<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        fast: bool,
        slow: bool,
        severity: i32,
    ) -> Result<Option<usize>, String> {
        // BodyPartType.Foot_L.ordinal() .. Foot_R.ordinal()+1.
        let index = rand.next_range(15, 17) as usize;
        let part = self
            .body_parts
            .get_mut(index)
            .ok_or("missing foot body part")?;
        if !part.deep_wounded || !part.have_glass {
            part.generate_deep_shard_wound(rand, fast, slow, severity);
            Ok(Some(index))
        } else {
            Ok(None)
        }
    }

    /// The independent rough-floor branch of IsoPlayer.updateFootInjuries.
    pub fn generate_foot_terrain_injury<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        fast: bool,
        slow: bool,
        severity: i32,
    ) -> Result<usize, String> {
        let index = rand.next_range(15, 17) as usize;
        let part = self
            .body_parts
            .get_mut(index)
            .ok_or("missing foot body part")?;
        if part.scratch_time > 30.0 {
            if !part.cut {
                part.set_foot_cut(rand, fast, slow, severity);
                part.set_cut_time(rand.next_float(1.0, 3.0));
            } else {
                part.set_cut_time(part.cut_time + rand.next_float(1.0, 3.0));
            }
        } else {
            if !part.scratched {
                part.set_foot_scratch(rand, fast, slow, severity);
                part.set_scratch_time(rand.next_float(1.0, 3.0));
            } else {
                part.set_scratch_time(part.scratch_time + rand.next_float(1.0, 3.0));
            }
            if part.scratch_time > 20.0 && part.bleeding_time == 0.0 {
                part.set_bleeding_time(rand.next_float(3.0, 10.0));
            }
        }
        Ok(index)
    }

    /// ISMoveableSpriteProps.pickUpMoveableInternal's IsoBrokenGlass branch.
    /// Lua ZombRand and BodyPart.setScratched use independent original RNGs.
    /// Called only after the original moveable item has been created.
    pub fn apply_floor_glass_pickup_injury<R: JavaRandom, L: JavaRandom>(
        &mut self,
        gloves: bool,
        fast: bool,
        slow: bool,
        severity: i32,
        rand: &mut RandAbstract<R>,
        lua_rand: &mut RandAbstract<L>,
    ) -> Result<Option<usize>, String> {
        if gloves || lua_rand.next(3) != 0 {
            return Ok(None);
        }
        let index = lua_rand.next_range(
            body_part_type::HAND_L as i32,
            body_part_type::HAND_R as i32 + 1,
        ) as usize;
        let part = self
            .body_parts
            .get_mut(index)
            .ok_or("missing hand body part")?;
        // setScratched(true,true) is identical to the terrain scratch
        // setter, without the later foot-specific timer overwrite.
        part.set_foot_scratch(rand, fast, slow, severity);
        if lua_rand.next(5) == 0 {
            part.have_glass = true;
        }
        Ok(Some(index))
    }

    /// zombie.characters.BodyDamage.BodyDamage.calculateOverallHealth: the
    /// local glass-injury slice has no sleeping pill overdose.
    pub fn refresh_local_injury_health(&mut self) {
        let mut damage = 0.0f32;
        for (index, part) in self.body_parts.iter().enumerate() {
            damage += (100.0 - part.health) * body_part_type::get_damage_modifyer(index as i32);
        }
        self.overall_body_health = 100.0 - damage.min(100.0);
    }

    /// The clothes zombie.characters.IsoGameCharacter.Bandages.update puts on the character: a bandage (bloody when
    /// dirty) and the wounds of each part, by item type. NOT PORTED: the items themselves in the inventory, so an
    /// inventory that holds the bandage model already does not matter here.
    pub fn wound_models(&self, female: bool) -> Vec<String> {
        let gender = if female { "Female" } else { "Male" };
        let mut out: Vec<String> = Vec::new();
        let mut add = |model: String| {
            // the head and the neck share their wounds; an item type is worn once
            if !out.contains(&model) {
                out.push(model);
            }
        };
        for (part, (bandage, wound)) in self.body_parts.iter().zip(body_part_type::WOUND_MODELS) {
            if part.bandaged {
                let dirty = if part.bandage_life <= 0.0 {
                    "_Blood"
                } else {
                    ""
                };
                add(format!("{bandage}{dirty}"));
            }
            let kinds = [
                (part.bitten, "Bite"),
                (part.scratched, "Scratch"),
                (part.cut, "Laceration"),
            ];
            for (_, kind) in kinds.iter().filter(|(on, _)| *on && !wound.is_empty()) {
                add(format!("{wound}{kind}_{gender}"));
            }
        }
        out
    }

    /// zombie.characters.BodyDamage.BodyDamage.ReduceGeneralHealth, after its `forceAwake`
    // NaN goes on, as in the original
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    pub(crate) fn reduce_health_of_all_parts(&mut self, val: f32) {
        if !(val <= 0.0) {
            let per_part = val / body_part_type::MAX as f32;
            for (i, part) in self.body_parts.iter_mut().enumerate() {
                part.reduce_health(per_part / body_part_type::get_damage_modifyer(i as i32));
            }
        }
    }

    /// zombie.characters.BodyDamage.BodyDamage.UpdateTemperatureState for the live player, without the forced awakening
    /// and `setMoveSpeed`. True when the cold killed it (`setHealth(0)`).
    pub fn update_live_temperature_state(&mut self) -> bool {
        if self.cold_damage_stage > 0.0 {
            let max_health = 100.0 - self.cold_damage_stage * 100.0;
            if max_health <= 0.0 {
                return true;
            }
            if self.overall_body_health > max_health {
                self.reduce_health_of_all_parts(self.overall_body_health - max_health);
                self.refresh_local_injury_health();
            }
        }
        false
    }

    /// zombie.characters.BodyDamage.BodyDamage.Update: the no-painkiller
    /// branch of pain accumulation, before DamageUpdate.
    pub fn refresh_local_injury_pain(
        &mut self,
        stats: &mut Stats,
        injury_severity: i32,
        multiplier: f32,
    ) {
        let mut pain = 0.0f32;
        for (index, part) in self.body_parts.iter().enumerate() {
            pain +=
                part.get_pain(injury_severity) * body_part_type::get_pain_modifyer(index as i32);
        }
        pain -= self.pain_reduction;
        let previous = stats.get(CharacterStat::Pain);
        if pain > previous {
            stats.add(CharacterStat::Pain, (pain - previous) / 500.0);
        } else {
            stats.set(CharacterStat::Pain, pain);
        }
        self.pain_reduction = (self.pain_reduction - 0.005 * multiplier).max(0.0);
    }
    /// BodyDamage.Update: food timer countdown and its healing contribution.
    /// Full body healing remains in BodySim; the standing healthy live player
    /// advances the same timer without a second body simulation.
    pub fn advance_food_timer(&mut self, multiplier: f32) -> f32 {
        if self.health_from_food_timer > 0.0 {
            let health = self.health_from_food * multiplier;
            self.health_from_food_timer -= 1.0 * multiplier;
            health
        } else {
            0.0
        }
    }

    /// `new BodyDamage(parent)` of a character: 17 new parts at full health, every field at its initialiser, a
    /// thermoregulator for a player.
    pub fn new(is_player: bool) -> Self {
        BodyDamage {
            body_parts: (0..body_part_type::MAX as i32).map(BodyPart::new).collect(),
            catch_a_cold: 0.0,
            has_a_cold: false,
            cold_strength: 0.0,
            time_to_sneeze_or_cough: -1.0,
            reduce_fake_infection: false,
            health_from_food_timer: 0.0,
            pain_reduction: 0.0,
            cold_reduction: 0.0,
            infection_time: -1.0,
            infection_mortality_duration: -1.0,
            cold_damage_stage: 0.0,
            overall_body_health: 100.0,
            thermoregulator: is_player.then(Thermoregulator::default),
            damage_mod_count: 60,
            infection_growth_rate: 0.001,
            is_infected: false,
            is_fake_infected: false,
            standard_health_addition: 0.002,
            reduced_health_addition: 0.0013,
            severly_reduced_health_addition: 8.0E-4,
            sleeping_health_addition: 0.02,
            health_from_food: 0.015,
            health_reduction_from_severe_bad_moodles: 0.0165,
            standard_health_from_food_time: 1600,
            boredom_decrease_from_reading: 0.5,
            initial_thump_pain: 14.0,
            initial_scratch_pain: 18.0,
            initial_bite_pain: 25.0,
            initial_wound_pain: 80.0,
            continual_pain_increase: 0.001,
            pain_reduction_from_meds: 30.0,
            standard_pain_reduction_when_well: 0.01,
            old_num_zombies_visible: 0,
            current_num_zombies_visible: 0,
            panic_increase_value: 7.0,
            panic_increase_value_frame: 0.035,
            panic_reduction_value: 0.06,
            drunk_increase_value: 400.0,
            drunk_reduction_value: 0.0042,
            is_on_fire: false,
            burnt_to_death: false,
            cold_progression_rate: 0.0112,
            mild_cold_sneeze_timer_min: 600,
            mild_cold_sneeze_timer_max: 800,
            cold_sneeze_timer_min: 300,
            cold_sneeze_timer_max: 600,
            nasty_cold_sneeze_timer_min: 200,
            nasty_cold_sneeze_timer_max: 300,
            sneeze_cough_active: 0,
            sneeze_cough_time: 0,
            sneeze_cough_delay: 25,
            was_dragging_corpse: false,
            started_dragging_corpse: false,
        }
    }

    /// zombie.characters.BodyDamage.BodyDamage.getApparentInfectionLevel
    pub fn get_apparent_infection_level(&self, stats: &Stats) -> f32 {
        let infection_level = java::math_max_f32(
            stats.get(CharacterStat::ZombieFever),
            stats.get(CharacterStat::ZombieInfection),
        );
        java::math_max_f32(stats.get(CharacterStat::FoodSickness), infection_level)
    }

    /// zombie.characters.BodyDamage.BodyDamage.getNumPartsBleeding
    pub fn get_num_parts_bleeding(&self) -> i32 {
        self.body_parts.iter().filter(|p| p.bleeding).count() as i32
    }

    /// zombie.characters.BodyDamage.BodyDamage.isNeckBleeding
    pub fn is_neck_bleeding(&self) -> bool {
        self.body_parts[body_part_type::NECK].bleeding
    }

    /// zombie.characters.BodyDamage.BodyDamage.getNumPartsScratched
    pub fn get_num_parts_scratched(&self) -> i32 {
        self.body_parts.iter().filter(|p| p.scratched).count() as i32
    }

    /// zombie.characters.BodyDamage.BodyDamage.getNumPartsBitten
    pub fn get_num_parts_bitten(&self) -> i32 {
        self.body_parts.iter().filter(|p| p.bitten).count() as i32
    }
}

impl BodyDamage {
    /// zombie.characters.BodyDamage.BodyDamage.load over a fresh BodyDamage (17 new parts), then
    /// `setBodyPartsLastState`, `loadMainFields` and the thermoregulator. `sleeping_pills_taken` is the player's
    /// (`getDamageFromPills`).
    pub fn load<R: JavaRandom>(
        b: &mut ByteBuffer,
        world_version: i32,
        sb: &BodySandbox,
        rand: &mut RandAbstract<R>,
        sleeping_pills_taken: i32,
    ) -> Result<Self, String> {
        let mut parts: Vec<BodyPart> = (0..body_part_type::MAX as i32).map(BodyPart::new).collect();
        for p in &mut parts {
            // the draws of one setter do not depend on the bytes the next ones read
            let wounds = (b.get()? != 0, b.get()? != 0, b.get()? != 0);
            p.load_wounds(wounds, sb, rand);
            p.set_bandaged(b.get()? != 0, 0.0);
            p.set_bleeding(b.get()? != 0);
            p.set_deep_wounded(b.get()? != 0);
            p.is_fake_infected = b.get()? != 0;
            p.is_infected = b.get()? != 0;
            p.health = b.get_float()?;
            if p.bandaged {
                p.set_bandage_life(b.get_float()?);
            }
            p.infected_wound = b.get()? != 0;
            if p.infected_wound {
                p.set_wound_infection_level(b.get_float()?);
            }
            p.set_cut_time(b.get_float()?);
            p.bite_time = b.get_float()?;
            p.set_scratch_time(b.get_float()?);
            p.set_bleeding_time(b.get_float()?);
            p.alcohol_level = b.get_float()?;
            p.additional_pain = b.get_float()?;
            p.deep_wound_time = b.get_float()?;
            p.have_glass = b.get()? != 0;
            p.get_bandage_xp = b.get()? != 0;
            p.set_stitched(b.get()? != 0)?;
            p.stitch_time = b.get_float()?;
            p.get_stitch_xp = b.get()? != 0;
            p.get_splint_xp = b.get()? != 0;
            p.fracture_time = b.get_float()?;
            p.set_splint(b.get()? != 0, 0.0);
            if p.splint {
                p.splint_factor = b.get_float()?;
            }
            p.load_have_bullet(b.get()? != 0, sb, rand);
            p.burn_time = b.get_float()?;
            p.set_need_burn_wash(b.get()? != 0);
            p.last_time_burn_wash = b.get_float()?;
            p.splint_item = Some(read_string(b)?);
            p.bandage_type = Some(read_string(b)?);
            p.set_cut_time(b.get_float()?);
            p.set_wetness(b.get_float()?);
            p.set_stiffness(b.get_float()?);
            if world_version >= 227 {
                p.set_comfrey_factor(b.get_float()?);
                p.set_garlic_factor(b.get_float()?);
                p.set_plantain_factor(b.get_float()?);
            }
        }
        // loadMainFields
        let catch_a_cold = b.get_float()?;
        let has_a_cold = b.get()? != 0;
        let cold_strength = b.get_float()?;
        let time_to_sneeze_or_cough = if world_version >= 222 {
            b.get_int()? as f32
        } else {
            -1.0
        };
        let reduce_fake_infection = b.get()? != 0;
        let health_from_food_timer = b.get_float()?;
        let pain_reduction = b.get_float()?;
        let cold_reduction = b.get_float()?;
        let infection_time = b.get_float()?;
        let infection_mortality_duration = b.get_float()?;
        let cold_damage_stage = b.get_float()?;
        // calculateOverallHealth
        let mut total_damage = 0.0f32;
        for (i, p) in parts.iter().enumerate() {
            total_damage += (100.0 - p.health) * body_part_type::get_damage_modifyer(i as i32);
        }
        total_damage += match sleeping_pills_taken {
            10 => 40.0,
            11 => 80.0,
            n if n >= 12 => 100.0,
            _ => 0.0,
        };
        if total_damage > 100.0 {
            total_damage = 100.0;
        }
        let thermoregulator = if b.get()? != 0 {
            Some(Thermoregulator::load(b, world_version)?)
        } else {
            None
        };
        Ok(BodyDamage {
            thermoregulator,
            overall_body_health: 100.0 - total_damage,
            body_parts: parts,
            catch_a_cold,
            has_a_cold,
            cold_strength,
            time_to_sneeze_or_cough,
            reduce_fake_infection,
            health_from_food_timer,
            pain_reduction,
            cold_reduction,
            infection_time,
            infection_mortality_duration,
            cold_damage_stage,
            ..BodyDamage::new(false)
        })
    }
}

#[cfg(test)]
mod window_injury_tests {
    use super::*;
    use std::collections::VecDeque;

    struct Scripted {
        ints: VecDeque<(i32, i32)>,
        floats: VecDeque<f32>,
    }
    impl JavaRandom for Scripted {
        fn next_int_bound(&mut self, bound: i32) -> i32 {
            let (expected, value) = self.ints.pop_front().expect("unexpected integer draw");
            assert_eq!(bound, expected);
            value
        }
        fn next_float(&mut self) -> f32 {
            self.floats.pop_front().expect("unexpected float draw")
        }
    }

    #[test]
    fn glass_scratch_draws_and_damage() {
        let mut body = BodyDamage::new(true);
        let mut rand = RandAbstract::new(Scripted {
            ints: [(4, 2), (7, 1)].into(),
            floats: [0.5, 0.25].into(),
        });
        assert_eq!(
            body.set_scratched_window(&mut rand, false, false, 2)
                .unwrap(),
            2
        );
        let part = &body.body_parts[2];
        assert_eq!(part.health, 90.0);
        assert!(part.scratched && part.bleeding && !part.have_glass && !part.deep_wounded);
        assert_eq!(part.scratch_time, 16.0);
        assert!((part.bleeding_time - 1.8).abs() < 0.00001);
        assert_eq!(rand.id(), 4);
        assert!(rand.rand.ints.is_empty() && rand.rand.floats.is_empty());
        assert_eq!(
            body.body_parts.iter().filter(|p| p.health < 100.0).count(),
            1
        );
    }

    #[test]
    fn glass_deep_shard_generates_bleeding_twice() {
        let mut body = BodyDamage::new(true);
        let mut rand = RandAbstract::new(Scripted {
            ints: [(4, 0), (7, 0)].into(),
            floats: [0.5, 0.25, 0.75, 0.5, 0.25].into(),
        });
        assert_eq!(
            body.set_scratched_window(&mut rand, false, false, 2)
                .unwrap(),
            0
        );
        let part = &body.body_parts[0];
        assert_eq!(part.health, 90.0);
        assert!(part.have_glass && part.deep_wounded && part.bleeding && !part.scratched);
        assert_eq!(part.deep_wound_time, 17.5);
        assert!((part.bleeding_time - 4.225).abs() < 0.00001);
        assert_eq!(rand.id(), 7);
        assert!(rand.rand.ints.is_empty() && rand.rand.floats.is_empty());
    }

    #[test]
    fn floor_glass_shard_once_and_existing_shard_selection_only() {
        let mut body = BodyDamage::new(true);
        let mut rand = RandAbstract::new(Scripted {
            ints: [(2, 1), (2, 1)].into(),
            floats: [0.5, 0.5, 0.5].into(),
        });
        assert_eq!(
            body.generate_foot_glass_injury(&mut rand, false, false, 2)
                .unwrap(),
            Some(16)
        );
        let part = &body.body_parts[16];
        assert_eq!(part.health, 100.0);
        assert_eq!(part.deep_wound_time, 17.5);
        assert!(part.deep_wounded && part.have_glass && part.bleeding && !part.scratched);
        assert_eq!(rand.id(), 4);
        let before = body.clone();
        assert_eq!(
            body.generate_foot_glass_injury(&mut rand, false, false, 2)
                .unwrap(),
            None
        );
        assert_eq!(rand.id(), 5);
        assert_eq!(body, before);
        assert!(rand.rand.ints.is_empty() && rand.rand.floats.is_empty());
    }

    #[test]
    fn floor_glass_pickup_uses_independent_rng_and_glove_presence() {
        let mut body = BodyDamage::new(true);
        let mut rand = RandAbstract::new(Scripted {
            ints: [].into(),
            floats: [0.5].into(),
        });
        let mut lua = RandAbstract::new(Scripted {
            ints: [(3, 0), (2, 1), (5, 0), (3, 2)].into(),
            floats: [].into(),
        });
        assert_eq!(
            body.apply_floor_glass_pickup_injury(true, false, false, 2, &mut rand, &mut lua)
                .unwrap(),
            None
        );
        assert_eq!((rand.id(), lua.id()), (0, 0));
        assert_eq!(
            body.apply_floor_glass_pickup_injury(false, false, false, 2, &mut rand, &mut lua)
                .unwrap(),
            Some(1)
        );
        assert_eq!((rand.id(), lua.id()), (1, 3));
        let part = &body.body_parts[1];
        assert_eq!(part.health, 100.0);
        assert_eq!(part.scratch_time, 11.0);
        assert!(
            part.scratched
                && part.have_glass
                && !part.deep_wounded
                && !part.bleeding
                && !part.is_infected
        );
        assert_eq!(
            body.apply_floor_glass_pickup_injury(false, false, false, 2, &mut rand, &mut lua)
                .unwrap(),
            None
        );
        assert_eq!((rand.id(), lua.id()), (1, 4));
    }
}
