//! zombie.characters.BodyDamage.BodyPart: the wound, bandage and infection state of one body part, with the setters
//! `BodyDamage.load` calls in their original order, side effects and `Rand` draws.
use super::body_part_type;
use crate::java;
use crate::java::JavaRandom;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::inventory::inventory_item::not_ported;

/// The sandbox options the setters read (`SandboxOptions.instance`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodySandbox {
    /// ZombieLore.Transmission
    pub transmission: i32,
    /// ZombieLore.Mortality
    pub mortality: i32,
    /// InjurySeverity
    pub injury_severity: i32,
}

/// zombie.characters.BodyDamage.BodyPart, the fields `load` reads or its setters change.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyPart {
    /// `BodyPartType` ordinal.
    pub index: i32,
    pub health: f32,
    pub bandaged: bool,
    pub bitten: bool,
    pub bleeding: bool,
    pub is_bleeding_stemmed: bool,
    pub is_cauterized: bool,
    pub scratched: bool,
    pub stitched: bool,
    pub deep_wounded: bool,
    pub is_infected: bool,
    pub is_fake_infected: bool,
    pub bandage_life: f32,
    pub scratch_time: f32,
    pub bite_time: f32,
    pub alcoholic_bandage: bool,
    pub stiffness: f32,
    pub wound_infection_level: f32,
    pub infected_wound: bool,
    pub bleeding_time: f32,
    pub deep_wound_time: f32,
    pub have_glass: bool,
    pub stitch_time: f32,
    pub alcohol_level: f32,
    pub additional_pain: f32,
    pub bandage_type: Option<String>,
    pub get_bandage_xp: bool,
    pub get_stitch_xp: bool,
    pub get_splint_xp: bool,
    pub fracture_time: f32,
    pub splint: bool,
    pub splint_factor: f32,
    pub have_bullet: bool,
    pub burn_time: f32,
    pub need_burn_wash: bool,
    pub last_time_burn_wash: f32,
    pub splint_item: Option<String>,
    pub plantain_factor: f32,
    pub comfrey_factor: f32,
    pub garlic_factor: f32,
    pub cut_time: f32,
    pub cut: bool,
    pub wetness: f32,
    /// `damageScaler`: field initialiser 0.0057142857F, times 5 for the neck
    pub damage_scaler: f32,
    /// `manipulatingUsername`: who is treating the part now (not saved)
    pub manipulating_username: Option<String>,
}

type R = Result<(), String>;

impl BodyPart {
    /// Takes over the fields that differ between `before` and `now`, the same part at two moments of another copy of the
    /// body.
    pub fn take_changes(&mut self, before: &BodyPart, now: &BodyPart) {
        macro_rules! take {
            ($($field:ident),*) => {
                // every field: a new one does not compile until it is here
                let BodyPart { index: _, $($field),* } = now;
                $(if *$field != before.$field {
                    self.$field.clone_from($field);
                })*
            };
        }
        take!(
            health,
            bandaged,
            bitten,
            bleeding,
            is_bleeding_stemmed,
            is_cauterized,
            scratched,
            stitched,
            deep_wounded,
            is_infected,
            is_fake_infected,
            bandage_life,
            scratch_time,
            bite_time,
            alcoholic_bandage,
            stiffness,
            wound_infection_level,
            infected_wound,
            bleeding_time,
            deep_wound_time,
            have_glass,
            stitch_time,
            alcohol_level,
            additional_pain,
            bandage_type,
            get_bandage_xp,
            get_stitch_xp,
            get_splint_xp,
            fracture_time,
            splint,
            splint_factor,
            have_bullet,
            burn_time,
            need_burn_wash,
            last_time_burn_wash,
            splint_item,
            plantain_factor,
            comfrey_factor,
            garlic_factor,
            cut_time,
            cut,
            wetness,
            damage_scaler,
            manipulating_username
        );
    }

    /// zombie.characters.BodyDamage.BodyPart.SetScratchedWindow: glass injury, with all Rand draws
    /// including the first bleeding generation in generateDeepShardWound.
    pub fn set_scratched_window<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        fast_healer: bool,
        slow_healer: bool,
        injury_severity: i32,
    ) {
        self.set_bandaged(false, 0.0);
        self.reopen_stitches(rand);
        if rand.next(7) == 0 {
            self.generate_deep_shard_wound(rand, fast_healer, slow_healer, injury_severity);
        } else {
            self.scratched = true;
            let mut time = rand.next_float(12.0, 20.0);
            if fast_healer {
                time = rand.next_float(5.0, 10.0);
            } else if slow_healer {
                time = rand.next_float(20.0, 30.0);
            }
            self.set_scratch_time(injury_time(time, injury_severity));
        }
        self.generate_bleeding_with_rand(rand, injury_severity);
    }

    /// BodyPart.setStitched(false), including the original wound-reopening draws.
    fn reopen_stitches<R: JavaRandom>(&mut self, rand: &mut RandAbstract<R>) {
        if self.stitched {
            self.stitched = false;
            if self.stitch_time < 40.0 {
                self.deep_wound_time = rand.next_float(10.0, self.stitch_time);
                self.set_bleeding_time(rand.next_float(10.0, self.stitch_time));
                self.stitch_time = 0.0;
                self.set_deep_wounded(true);
            } else {
                self.set_scratch_time(rand.next_float(2.0, self.stitch_time - 40.0));
                self.scratched = true;
                self.stitch_time = 0.0;
            }
        }
    }

    /// BodyPart.generateDeepShardWound. Unlike SetScratchedWindow, this
    /// method has no direct health loss or second bleeding generation.
    pub fn generate_deep_shard_wound<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        fast_healer: bool,
        slow_healer: bool,
        injury_severity: i32,
    ) {
        let mut time = rand.next_float(15.0, 20.0);
        if fast_healer {
            time = rand.next_float(11.0, 15.0);
        } else if slow_healer {
            time = rand.next_float(20.0, 32.0);
        }
        self.deep_wound_time = injury_time(time, injury_severity);
        self.have_glass = true;
        self.set_deep_wounded(true);
        self.generate_bleeding_with_rand(rand, injury_severity);
    }

    /// zombie.characters.BodyDamage.BodyPart.generateDeepWound, without a glass shard.
    pub fn generate_deep_wound<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        fast_healer: bool,
        slow_healer: bool,
        injury_severity: i32,
    ) {
        let mut time = rand.next_float(15.0, 20.0);
        if fast_healer {
            time = rand.next_float(11.0, 15.0);
        } else if slow_healer {
            time = rand.next_float(20.0, 32.0);
        }
        self.deep_wound_time = injury_time(time, injury_severity);
        self.set_deep_wounded(true);
        self.generate_bleeding_with_rand(rand, injury_severity);
    }

    /// zombie.characters.BodyDamage.BodyPart.generateFractureNew, with
    /// boneFracture enabled. The caller accounts for the new-fracture sound draw.
    pub fn generate_fracture_new(
        &mut self,
        mut time: f32,
        fast_healer: bool,
        slow_healer: bool,
        injury_severity: i32,
    ) {
        if fast_healer {
            time *= 0.6;
        } else if slow_healer {
            time *= 1.8;
        }
        self.fracture_time = injury_time(time, injury_severity);
    }

    /// BodyPart.setCut(true, true), the non-zombie-infectious foot injury path.
    pub fn set_foot_cut<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        fast_healer: bool,
        slow_healer: bool,
        injury_severity: i32,
    ) {
        self.cut = true;
        self.reopen_stitches(rand);
        self.set_bandaged(false, 0.0);
        let mut time = rand.next_float(10.0, 20.0);
        if fast_healer {
            time = rand.next_float(5.0, 10.0);
        } else if slow_healer {
            time = rand.next_float(20.0, 30.0);
        }
        self.set_cut_time(injury_time(time, injury_severity));
        self.generate_bleeding_with_rand(rand, injury_severity);
    }

    /// BodyPart.setScratched(true, true), the non-zombie-infectious foot injury path.
    pub fn set_foot_scratch<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        fast_healer: bool,
        slow_healer: bool,
        injury_severity: i32,
    ) {
        self.scratched = true;
        self.reopen_stitches(rand);
        self.set_bandaged(false, 0.0);
        let mut time = rand.next_float(7.0, 15.0);
        if fast_healer {
            time = rand.next_float(4.0, 10.0);
        } else if slow_healer {
            time = rand.next_float(15.0, 25.0);
        }
        self.set_scratch_time(injury_time(time, injury_severity));
    }

    /// BodyPart.generateZombieInfection: always consumes a roll, even in saliva-only/no-transmission games.
    fn generate_zombie_infection<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        chance: i32,
        sb: BodySandbox,
    ) {
        if rand.next(100) < chance {
            self.is_infected = true;
        }
        if sb.transmission == 2 || sb.transmission == 4 {
            self.is_infected = false;
            self.is_fake_infected = false;
        }
        if self.is_infected && sb.mortality == 7 {
            self.is_infected = false;
            self.is_fake_infected = true;
        }
    }
    /// BodyDamage.SetScratched -> BodyPart.setScratched(true,false).
    pub fn zombie_scratch<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        fast: bool,
        slow: bool,
        sb: BodySandbox,
    ) {
        self.set_foot_scratch(rand, fast, slow, sb.injury_severity);
        self.generate_zombie_infection(rand, 7, sb);
    }
    /// BodyDamage.SetCut -> BodyPart.setCut(true,false).
    pub fn zombie_laceration<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        fast: bool,
        slow: bool,
        sb: BodySandbox,
    ) {
        self.set_foot_cut(rand, fast, slow, sb.injury_severity);
        self.generate_zombie_infection(rand, 25, sb);
    }
    /// BodyPart.SetBitten(true): bite time is not scaled by InjurySeverity.
    pub fn zombie_bite<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        fast: bool,
        slow: bool,
        sb: BodySandbox,
    ) {
        self.bitten = true;
        self.bleeding = true;
        self.is_bleeding_stemmed = false;
        self.is_cauterized = false;
        self.bandaged = false;
        self.infected_wound = true;
        self.bite_time = rand.next_float(50.0, 80.0);
        if fast {
            self.bite_time = rand.next_float(30.0, 50.0);
        } else if slow {
            self.bite_time = rand.next_float(80.0, 150.0);
        }
        if sb.transmission != 4 {
            self.is_infected = true;
            self.is_fake_infected = false;
        }
        if self.is_infected && sb.mortality == 7 {
            self.is_infected = false;
            self.is_fake_infected = true;
        }
        self.generate_bleeding_with_rand(rand, sb.injury_severity);
    }

    /// zombie.characters.BodyDamage.BodyPart.generateBleeding: accumulate each active wound in order.
    pub fn generate_bleeding_with_rand<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        injury_severity: i32,
    ) {
        let mut time = 0.0f32;
        if self.scratched {
            time = rand.next_float(self.scratch_time * 0.3, self.scratch_time * 0.6);
        }
        if self.cut {
            time += rand.next_float(self.cut_time * 0.7, self.cut_time * 1.0);
        }
        if self.burn_time > 0.0 {
            time += rand.next_float(self.burn_time * 0.3, self.burn_time * 0.6);
        }
        if self.deep_wounded {
            time += rand.next_float(self.deep_wound_time * 0.7, self.deep_wound_time);
        }
        if self.have_glass {
            time += rand.next_float(5.0, 10.0);
        }
        if self.have_bullet {
            time += rand.next_float(5.0, 10.0);
        }
        if self.bitten {
            time += rand.next_float(7.5, 15.0);
        }
        time = injury_time(time, injury_severity);
        time *= body_part_type::get_bleeding_time_modifyer(self.index);
        self.set_bleeding_time(time);
    }

    /// zombie.characters.BodyDamage.BodyPart(BodyPartType, IsoGameCharacter): the field initialisers.
    pub fn new(index: i32) -> Self {
        BodyPart {
            index,
            // the constructor ends in RestoreToFullHealth
            health: 100.0,
            bandaged: false,
            bitten: false,
            bleeding: false,
            is_bleeding_stemmed: false,
            is_cauterized: false,
            scratched: false,
            stitched: false,
            deep_wounded: false,
            is_infected: false,
            is_fake_infected: false,
            bandage_life: 0.0,
            scratch_time: 0.0,
            bite_time: 0.0,
            alcoholic_bandage: false,
            stiffness: 0.0,
            wound_infection_level: 0.0,
            infected_wound: false,
            bleeding_time: 0.0,
            deep_wound_time: 0.0,
            have_glass: false,
            stitch_time: 0.0,
            alcohol_level: 0.0,
            additional_pain: 0.0,
            bandage_type: None,
            get_bandage_xp: true,
            get_stitch_xp: true,
            get_splint_xp: true,
            fracture_time: 0.0,
            splint: false,
            splint_factor: 0.0,
            have_bullet: false,
            burn_time: 0.0,
            need_burn_wash: false,
            last_time_burn_wash: 0.0,
            splint_item: None,
            plantain_factor: 0.0,
            comfrey_factor: 0.0,
            garlic_factor: 0.0,
            cut_time: 0.0,
            cut: false,
            wetness: 0.0,
            damage_scaler: if index == body_part_type::NECK as i32 {
                0.0057142857f32 * 5.0
            } else {
                0.0057142857f32
            },
            manipulating_username: None,
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.setScratched (boolean, boolean)
    pub fn set_scratched(&mut self, scratched: bool) -> R {
        self.scratched = scratched;
        if !scratched {
            self.set_bleeding(false);
            Ok(())
        } else {
            Err(not_ported("BodyPart.setScratched(true): Rand scratch time"))
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.setBandaged (boolean, float) = (bandaged, life, false, null)
    pub fn set_bandaged(&mut self, bandaged: bool, bandage_life: f32) {
        self.set_bandaged_with(bandaged, bandage_life, false, None);
    }

    /// zombie.characters.BodyDamage.BodyPart.setBandaged (boolean, float, boolean, String)
    pub fn set_bandaged_with(
        &mut self,
        bandaged: bool,
        bandage_life: f32,
        is_alcoholic: bool,
        bandage_type: Option<String>,
    ) {
        if bandaged {
            if self.bleeding {
                self.bleeding = false;
            }
            self.bitten = false;
            self.scratched = false;
            self.cut = false;
            self.alcoholic_bandage = is_alcoholic;
            self.stitched = false;
            self.deep_wounded = false;
            self.bandage_type = bandage_type;
            self.get_bandage_xp = false;
        } else {
            if self.scratch_time > 0.0 {
                self.scratched = true;
            }
            if self.cut_time > 0.0 {
                self.cut = true;
            }
            if self.bleeding_time > 0.0 {
                self.bleeding = true;
            }
            if self.bite_time > 0.0 {
                self.bitten = true;
            }
            if self.stitch_time > 0.0 {
                self.stitched = true;
            }
            if self.deep_wound_time > 0.0 {
                self.deep_wounded = true;
            }
            self.bandage_type = None;
            // resetPoulticeFactors
            self.set_comfrey_factor(0.0);
            self.set_garlic_factor(0.0);
            self.set_plantain_factor(0.0);
        }
        self.set_bandage_life(bandage_life);
        self.bandaged = bandaged;
    }

    /// zombie.characters.BodyDamage.BodyPart.setBleeding
    pub fn set_bleeding(&mut self, bleeding: bool) {
        self.bleeding = bleeding;
    }

    /// zombie.characters.BodyDamage.BodyPart.setDeepWounded
    pub fn set_deep_wounded(&mut self, wounded: bool) {
        self.deep_wounded = wounded;
        if wounded {
            self.bleeding = true;
            self.is_bleeding_stemmed = false;
            self.is_cauterized = false;
            self.bandaged = false;
            self.stitched = false;
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.setBandageLife
    pub fn set_bandage_life(&mut self, bandage_life: f32) {
        self.bandage_life = bandage_life;
        if self.bandage_life <= 0.0 {
            self.alcoholic_bandage = false;
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.setWoundInfectionLevel
    pub fn set_wound_infection_level(&mut self, level: f32) {
        self.wound_infection_level = level;
        if self.wound_infection_level <= 0.0 {
            self.infected_wound = false;
            if self.wound_infection_level < -2.0 {
                self.wound_infection_level = -2.0;
            }
        } else {
            self.infected_wound = true;
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.setCutTime: at most 100.
    pub fn set_cut_time(&mut self, cut_time: f32) {
        self.cut_time = java::math_min_f32(100.0, cut_time);
    }

    /// zombie.characters.BodyDamage.BodyPart.setScratchTime: at most 100.
    pub fn set_scratch_time(&mut self, scratch_time: f32) {
        self.scratch_time = java::math_min_f32(100.0, scratch_time);
    }

    /// zombie.characters.BodyDamage.BodyPart.setBleedingTime: an unbandaged part bleeds while the time is positive.
    pub fn set_bleeding_time(&mut self, bleeding_time: f32) {
        self.bleeding_time = bleeding_time;
        if !self.bandaged {
            self.set_bleeding(bleeding_time > 0.0);
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.setStitched
    pub fn set_stitched(&mut self, stitched: bool) -> R {
        if stitched {
            self.set_bleeding_time(0.0);
            self.set_bleeding(false);
            self.deep_wound_time = 0.0;
            self.set_deep_wounded(false);
            self.get_stitch_xp = false;
        } else if self.stitched {
            return Err(not_ported(
                "BodyPart.setStitched(false) of a stitched part: Rand times",
            ));
        }
        self.stitched = stitched;
        Ok(())
    }

    /// zombie.characters.BodyDamage.BodyPart.setStitched, with the draws of a wound that opens again
    pub fn set_stitched_with_rand<R: JavaRandom>(
        &mut self,
        stitched: bool,
        rand: &mut RandAbstract<R>,
    ) {
        if stitched {
            self.set_bleeding_time(0.0);
            self.set_bleeding(false);
            self.deep_wound_time = 0.0;
            self.set_deep_wounded(false);
            self.get_stitch_xp = false;
        } else {
            self.reopen_stitches(rand);
        }
        self.stitched = stitched;
    }

    /// zombie.characters.BodyDamage.BodyPart.setHaveBullet: taking one out leaves a deep wound
    pub fn set_have_bullet<R: JavaRandom>(
        &mut self,
        have_bullet: bool,
        doctor_level: i32,
        rand: &mut RandAbstract<R>,
        (fast, slow): (bool, bool),
        injury_severity: i32,
    ) {
        if self.have_bullet && !have_bullet {
            let less = (doctor_level / 2) as f32;
            let mut time = rand.next_float(17.0, 23.0) - less;
            if fast {
                time = rand.next_float(12.0, 18.0) - less;
            } else if slow {
                time = rand.next_float(22.0, 28.0) - less;
            }
            self.deep_wound_time = injury_time(time, injury_severity);
            self.set_deep_wounded(true);
            self.have_bullet = false;
            self.generate_bleeding_with_rand(rand, injury_severity);
        } else if have_bullet {
            self.have_bullet = true;
            self.generate_bleeding_with_rand(rand, injury_severity);
        }
        self.have_bullet = have_bullet;
    }

    /// zombie.characters.BodyDamage.BodyPart.setBurned
    pub fn set_burned<R: JavaRandom>(&mut self, rand: &mut RandAbstract<R>, injury_severity: i32) {
        self.burn_time = injury_time(rand.next_float(50.0, 100.0), injury_severity);
        self.set_need_burn_wash(true);
        self.last_time_burn_wash = 0.0;
    }

    /// zombie.characters.BodyDamage.BodyPart.SetBitten (boolean)
    pub fn set_bitten<R: JavaRandom>(
        &mut self,
        bitten: bool,
        rand: &mut RandAbstract<R>,
        (fast, slow): (bool, bool),
        sb: BodySandbox,
    ) {
        self.bitten = bitten;
        if bitten {
            return self.zombie_bite(rand, fast, slow, sb);
        }
        if sb.transmission != 4 {
            self.is_infected = true;
            self.is_fake_infected = false;
        }
        if self.is_infected && sb.mortality == 7 {
            self.is_infected = false;
            self.is_fake_infected = true;
        }
        self.generate_bleeding_with_rand(rand, sb.injury_severity);
    }

    /// zombie.characters.BodyDamage.BodyPart.SetBitten (boolean, boolean): no draws and no times
    pub fn set_bitten_infected(&mut self, bitten: bool, mut infected: bool, sb: BodySandbox) {
        self.bitten = bitten;
        if sb.transmission == 4 {
            self.is_infected = false;
            self.is_fake_infected = false;
            infected = false;
        }
        if bitten {
            self.bleeding = true;
            self.is_bleeding_stemmed = false;
            self.is_cauterized = false;
            self.bandaged = false;
            if infected {
                self.is_infected = true;
            }
            self.is_fake_infected = false;
            if self.is_infected && sb.mortality == 7 {
                self.is_infected = false;
                self.is_fake_infected = true;
            }
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.setCut (boolean, boolean)
    pub fn set_cut<R: JavaRandom>(
        &mut self,
        cut: bool,
        force_no_infection: bool,
        rand: &mut RandAbstract<R>,
        (fast, slow): (bool, bool),
        sb: BodySandbox,
    ) {
        self.cut = cut;
        if !cut {
            self.set_bleeding(false);
        } else if force_no_infection {
            self.set_foot_cut(rand, fast, slow, sb.injury_severity);
        } else {
            self.zombie_laceration(rand, fast, slow, sb);
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.setScratched (boolean, boolean)
    pub fn set_scratched_with_rand<R: JavaRandom>(
        &mut self,
        scratched: bool,
        force_no_infection: bool,
        rand: &mut RandAbstract<R>,
        (fast, slow): (bool, bool),
        sb: BodySandbox,
    ) {
        self.scratched = scratched;
        if !scratched {
            self.set_bleeding(false);
        } else if force_no_infection {
            self.set_foot_scratch(rand, fast, slow, sb.injury_severity);
        } else {
            self.zombie_scratch(rand, fast, slow, sb);
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.SetScratchedWeapon
    pub fn set_scratched_weapon<R: JavaRandom>(
        &mut self,
        scratched: bool,
        rand: &mut RandAbstract<R>,
        (fast, slow): (bool, bool),
        injury_severity: i32,
    ) {
        self.scratched = scratched;
        if !scratched {
            self.set_bleeding(false);
            return;
        }
        self.set_stitched_with_rand(false, rand);
        self.set_bandaged(false, 0.0);
        let mut time = rand.next_float(5.0, 10.0);
        if fast {
            time = rand.next_float(1.0, 5.0);
        } else if slow {
            time = rand.next_float(10.0, 20.0);
        }
        self.set_scratch_time(injury_time(time, injury_severity));
        self.generate_bleeding_with_rand(rand, injury_severity);
    }

    /// zombie.characters.BodyDamage.BodyPart.setSplint
    pub fn set_splint(&mut self, splint: bool, splint_factor: f32) {
        self.splint = splint;
        self.splint_factor = splint_factor;
        if splint {
            self.get_splint_xp = false;
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.setHaveBullet, over a part without a bullet
    pub(super) fn load_have_bullet<R: JavaRandom>(
        &mut self,
        have_bullet: bool,
        sb: &BodySandbox,
        rand: &mut RandAbstract<R>,
    ) {
        self.have_bullet = have_bullet;
        if have_bullet {
            self.generate_bleeding_with_rand(rand, sb.injury_severity);
        }
    }

    /// The wound setters BodyDamage.load calls first, `setCut(cut, false)`, `SetBitten(bitten)` and
    /// `setScratched(scratched, false)`: they draw as for a new wound (of a character whose traits are not loaded yet),
    /// and the saved times overwrite most of what they set.
    pub(super) fn load_wounds<R: JavaRandom>(
        &mut self,
        (cut, bitten, scratched): (bool, bool, bool),
        sb: &BodySandbox,
        rand: &mut RandAbstract<R>,
    ) {
        self.cut = cut;
        if cut {
            self.zombie_laceration(rand, false, false, *sb);
        } else {
            self.set_bleeding(false);
        }
        self.bitten = bitten;
        if bitten {
            self.zombie_bite(rand, false, false, *sb);
        } else {
            if sb.transmission != 4 {
                self.is_infected = true;
                self.is_fake_infected = false;
            }
            if self.is_infected && sb.mortality == 7 {
                self.is_infected = false;
                self.is_fake_infected = true;
            }
            self.generate_bleeding_with_rand(rand, sb.injury_severity);
        }
        self.scratched = scratched;
        if scratched {
            self.zombie_scratch(rand, false, false, *sb);
        } else {
            self.set_bleeding(false);
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.setNeedBurnWash
    pub fn set_need_burn_wash(&mut self, need_burn_wash: bool) {
        if self.need_burn_wash && !need_burn_wash {
            self.last_time_burn_wash = self.burn_time;
        }
        self.need_burn_wash = need_burn_wash;
    }

    /// zombie.characters.BodyDamage.BodyPart.setWetness: clamped to [0, 100].
    pub fn set_wetness(&mut self, wetness: f32) {
        self.wetness = pz_math::clamp(wetness, 0.0, 100.0);
    }

    /// zombie.characters.BodyDamage.BodyPart.setStiffness: clamped to [0, 100].
    pub fn set_stiffness(&mut self, stiffness: f32) {
        self.stiffness = pz_math::clamp(stiffness, 0.0, 100.0);
    }

    /// zombie.characters.BodyDamage.BodyPart.setComfreyFactor: clamped to [0, 100].
    pub fn set_comfrey_factor(&mut self, f: f32) {
        self.comfrey_factor = pz_math::clamp(f, 0.0, 100.0);
    }

    /// zombie.characters.BodyDamage.BodyPart.setGarlicFactor: clamped to [0, 100].
    pub fn set_garlic_factor(&mut self, f: f32) {
        self.garlic_factor = pz_math::clamp(f, 0.0, 100.0);
    }

    /// zombie.characters.BodyDamage.BodyPart.setPlantainFactor: clamped to [0, 100].
    pub fn set_plantain_factor(&mut self, f: f32) {
        self.plantain_factor = pz_math::clamp(f, 0.0, 100.0);
    }
}

fn injury_time(time: f32, severity: i32) -> f32 {
    match severity {
        1 => time * 0.5,
        3 => time * 1.5,
        _ => time,
    }
}

impl BodyPart {
    /// zombie.characters.BodyDamage.BodyPart.AddHealth
    pub fn add_health(&mut self, val: f32) {
        self.health = pz_math::clamp(self.health + val, 0.0, 100.0);
    }

    /// zombie.characters.BodyDamage.BodyPart.ReduceHealth
    pub fn reduce_health(&mut self, val: f32) {
        self.health = pz_math::clamp(self.health - val, 0.0, 100.0);
    }

    /// zombie.characters.BodyDamage.BodyPart.getAdditionalPain (boolean includeStiffness)
    pub fn get_additional_pain(&self, include_stiffness: bool) -> f32 {
        if include_stiffness {
            self.additional_pain + self.stiffness / 3.5
        } else {
            self.additional_pain
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.getPain
    pub fn get_pain(&self, injury_severity: i32) -> f32 {
        let mut result = 0.0f32;
        if self.scratch_time > 0.0 {
            result += self.scratch_time * 1.7;
        }
        if self.cut_time > 0.0 {
            result += self.cut_time * 2.5;
        }
        if self.bite_time > 0.0 {
            if self.bandaged {
                result += 30.0;
            } else {
                result += 50.0;
            }
        }
        if self.deep_wound_time > 0.0 {
            result += self.deep_wound_time * 3.7;
        }
        if self.stitch_time > 0.0 && self.stitch_time < 35.0 {
            if self.bandaged {
                result += (35.0 - self.stitch_time) / 2.0;
            } else {
                result += 35.0 - self.stitch_time;
            }
        }
        if self.fracture_time > 0.0 {
            if self.splint_factor > 0.0 {
                result += self.fracture_time / 2.0;
            } else {
                result += self.fracture_time;
            }
        }
        if self.have_bullet {
            result += 50.0;
        }
        if self.have_glass {
            result += 10.0;
        }
        if self.burn_time > 0.0 {
            result += self.burn_time;
        }
        if self.bandaged {
            result /= 1.5;
        }
        if self.wound_infection_level > 0.0 {
            result += self.wound_infection_level;
        }
        result += self.get_additional_pain(true);
        match injury_severity {
            1 => result *= 0.7,
            3 => result *= 1.3,
            _ => {}
        }
        result
    }

    /// zombie.characters.BodyDamage.BodyPart.resetPoulticeFactors
    pub fn reset_poultice_factors(&mut self) {
        self.set_comfrey_factor(0.0);
        self.set_garlic_factor(0.0);
        self.set_plantain_factor(0.0);
    }

    /// zombie.characters.BodyDamage.BodyPart.RestoreToFullHealth
    pub fn restore_to_full_health(&mut self) {
        self.health = 100.0;
        self.additional_pain = 0.0;
        self.alcoholic_bandage = false;
        self.alcohol_level = 0.0;
        self.bleeding = false;
        self.bandaged = false;
        self.bandage_life = 0.0;
        self.bite_time = 0.0;
        self.bitten = false;
        self.bleeding_time = 0.0;
        self.burn_time = 0.0;
        self.comfrey_factor = 0.0;
        self.deep_wounded = false;
        self.deep_wound_time = 0.0;
        self.fracture_time = 0.0;
        self.garlic_factor = 0.0;
        self.have_bullet = false;
        self.have_glass = false;
        self.infected_wound = false;
        self.is_bleeding_stemmed = false;
        self.is_cauterized = false;
        self.is_fake_infected = false;
        self.is_infected = false;
        self.last_time_burn_wash = 0.0;
        self.need_burn_wash = false;
        self.plantain_factor = 0.0;
        self.scratched = false;
        self.scratch_time = 0.0;
        self.splint = false;
        self.splint_factor = 0.0;
        self.splint_item = None;
        self.stitched = false;
        self.stitch_time = 0.0;
        self.wound_infection_level = 0.0;
        self.cut_time = 0.0;
        self.cut = false;
        self.stiffness = 0.0;
    }
}
