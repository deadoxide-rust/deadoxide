//! The player a zombie bites in the single-player game: what `AttackState` asks of its `IsoPlayer` target
//! (`IsoGameCharacter.testDotSide`, `isBehind`, `testDefense`, `getSurroundingAttackingZombies`), the damage
//! (`BodyDamage.AddRandomDamageFromZombie` with the `BodyPart` wound setters) and `BodyDamage.Update` after it.
//!
//! The stand-in is a newly made `IsoPlayer` that wears and holds nothing: no clothing defends it, no part is spiked,
//! no hat falls, and its blood lands on its `HumanVisual` only (`OutfitRNG` draws). Its sounds go to the game's
//! `DummyCharacterSoundEmitter`, whose `playSoundImpl` draws nothing (`Rand.Next(Long.MAX_VALUE)` narrows to -1).
//!
//! NOT PORTED (UNKNOWN): a player that wears or holds anything, the `Chainsaw` and `KnifeDeath` hit reactions (the
//! player's `ZombieHitReaction` variable is never set), the player's own states and animation.
use std::cell::RefCell;
use std::rc::Rc;

use super::body_damage::body_part_type;
use super::body_damage::body_sim::PlayerBody;
use super::iso_zombie::{IsoZombie, ZombieState};
use super::stats::CharacterStat;
use crate::java::{self, JavaRandom, Random};
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::scripting::objects::moodle_type::MoodleType;

/// `BloodBodyPartType.MAX`: the body part types and `Back`
const BLOOD_PARTS: usize = 18;

/// The zombie world's `Rand`, shared with the body simulation while the player's code runs.
struct LentRandom(Rc<RefCell<Random>>);

impl JavaRandom for LentRandom {
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        self.0.borrow_mut().next_int_bound(bound)
    }
    fn next_float(&mut self) -> f32 {
        self.0.borrow_mut().next_float()
    }
}

/// the sides `zombie.characters.IsoGameCharacter.testDotSideEnum` returns
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Front,
    Behind,
    Right,
    Left,
}

/// What of the player changes when zombies reach it.
pub struct PlayerCombat {
    /// the body, stats, moodles and the facts the body simulation reads
    pub body: PlayerBody,
    /// `getForwardDirection()` and `getLookAngleRadians()` of the player as it was made (it never turns)
    pub forward: Vector2,
    pub look_angle: f32,
    /// `hitReaction`
    pub hit_reaction: String,
    /// `IsoGameCharacter.bDeathDragDown`
    pub death_drag_down: bool,
    /// `HumanVisual.blood`, one byte for each `BloodBodyPartType`
    pub blood: [u8; BLOOD_PARTS],
    /// `IsoGameCharacter.slowFactor` and `slowTimer`: a sprinter's bite slows its target (the player's own update that
    /// lets them run down is not ported: the stand-in is never updated)
    pub slow_factor: f32,
    pub slow_timer: f32,
    /// The types of the blood spilled under the player, for the owner of the chunks to take
    pub floor_blood: Vec<i32>,
}

impl PlayerCombat {
    /// The stand-in as the probe's `new IsoPlayer(cell, new SurvivorDesc(), x, y, 0)` is: facing west.
    pub fn new(body: PlayerBody) -> Self {
        PlayerCombat {
            body,
            forward: Vector2::new(-1.0, 0.0),
            look_angle: -std::f32::consts::PI,
            hit_reaction: String::new(),
            death_drag_down: false,
            blood: [0; BLOOD_PARTS],
            slow_factor: 0.0,
            slow_timer: 0.0,
            floor_blood: Vec::new(),
        }
    }

    /// IsoGameCharacter.isDead: no health left, or a body without any.
    pub fn is_dead(&self) -> bool {
        self.body.ch.health <= 0.0 || self.body.body.overall_body_health <= 0.0
    }

    /// Runs the player's code with the zombie world's `Rand` (one generator in the game).
    pub(crate) fn with_rand<T>(
        &mut self,
        rand: &mut RandAbstract<Random>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let shared = Rc::new(RefCell::new(rand.rand.clone()));
        self.body.world.rand =
            RandAbstract::with_id(Box::new(LentRandom(shared.clone())), rand.id());
        let out = f(self);
        rand.rand = shared.borrow().clone();
        rand.set_id(self.body.world.rand.id());
        out
    }

    /// zombie.characters.IsoGameCharacter.testDotSideEnum of the player, of what stands at `(tx, ty)`.
    pub fn test_dot_side(&self, x: f32, y: f32, tx: f32, ty: f32) -> Side {
        let mut look = Vector2::default();
        look.set_length_and_direction(self.look_angle, 1.0);
        let mut to_target = Vector2::new(tx - x, ty - y);
        to_target.normalize();
        let dot = to_target.x * look.x + to_target.y * look.y;
        if f64::from(dot) > 0.7 {
            Side::Front
        } else if dot < 0.0 && f64::from(dot) < -0.5 {
            Side::Behind
        } else {
            let x2 = x + look.x;
            let y2 = y + look.y;
            let d = (tx - x) * (y2 - y) - (ty - y) * (x2 - x);
            if d > 0.0 {
                Side::Right
            } else {
                Side::Left
            }
        }
    }

    /// IsoGameCharacter.isBehind(player), asked by the zombie at `(zx, zy)`: its direction to the player lies within
    /// the player's forward direction.
    pub fn is_behind(&self, zx: f32, zy: f32, x: f32, y: f32) -> bool {
        let mut to = Vector2::new(x - zx, y - zy);
        let mut dir = self.forward;
        to.normalize();
        dir.normalize();
        to.x * dir.x + to.y * dir.y > 0.6
    }

    fn moodle(&self, t: MoodleType) -> i32 {
        self.body.moodles.moodles[t as usize].level
    }

    /// zombie.characters.IsoGameCharacter.testDefense(zombie): `surrounding` is
    /// `getSurroundingAttackingZombies()`; the defence needs the zombie in front, on its feet.
    pub(crate) fn test_defense(
        &mut self,
        side: Side,
        crawling: bool,
        surrounding: i32,
        strength: i32,
        player_hit_reaction: &str,
    ) -> bool {
        if side != Side::Front || crawling || surrounding > 3 {
            return false;
        }
        // `ZombieHitReaction` is never "KnifeDeath"; getWeaponLevel() without a weapon is 0
        let mut chance = 0;
        chance += self.body.ch.perk_fitness * 2;
        chance += self.body.ch.perk_strength * 2;
        chance -= surrounding * 5;
        chance -= self.moodle(MoodleType::Endurance) * 2;
        chance -= self.moodle(MoodleType::HeavyLoad) * 2;
        chance -= self.moodle(MoodleType::Tired) * 3;
        chance -= self.moodle(MoodleType::Drunk) * 2;
        if strength == 1 {
            chance -= 7;
        }
        if strength == 3 {
            chance += 7;
        }
        if self.body.world.rand.next(100) < chance {
            // setAttackedBy(zombie): the stand-in's field, not read
            self.hit_reaction = format!("{player_hit_reaction}Defended");
            true
        } else {
            false
        }
    }

    /// zombie.characters.IsoGameCharacter.splatBloodFloorBig: a floor splat of `Rand.Next(20)` under the player.
    fn splat_blood_floor_big(&mut self) {
        if self.body.ch.current_square.is_some() {
            let kind = self.body.world.rand.next(20);
            self.floor_blood.push(kind);
        }
    }

    /// zombie.characters.IsoGameCharacter.addBlood(part, scratched, bitten, allLayers) of a player with empty hands
    /// and no worn items: `BloodClothingType.addBlood` on the `HumanVisual`.
    pub(crate) fn add_blood(
        &mut self,
        outfit: &mut OutfitRng,
        part: i32,
        scratched: bool,
        bitten: bool,
        all_layers: bool,
    ) {
        let mut nbr = 1;
        if bitten {
            nbr = 20;
        }
        if scratched {
            nbr = 5;
        }
        let part = (part.max(0) as usize).min(BLOOD_PARTS - 1);
        for _ in 0..nbr {
            // the intensity only goes to worn clothing
            match self.body.world.sandbox_int("ClothingDegradation") {
                2 => {
                    outfit.next_float(0.001, 0.01);
                }
                3 => {
                    outfit.next_float(0.05, 0.1);
                }
                4 => {
                    outfit.next_float(0.01, 0.05);
                }
                _ => {}
            }
            // HumanVisual.getBlood / setBlood: a byte of 1/255ths
            let current = f32::from(self.blood[part]) / 255.0;
            let amount = java::math_max_f32(0.0, java::math_min_f32(1.0, current + 0.05));
            self.blood[part] = (amount * 255.0) as i32 as u8;
            if all_layers {
                let now = f32::from(self.blood[part]) / 255.0;
                // `return` ends only the clothing walk, of which there is none
                outfit.next_bool(((now * 100.0) as i32 - 100).abs());
            }
        }
    }

    /// zombie.characters.BodyDamage.BodyPart.generateBleeding
    fn generate_bleeding(&mut self, ix: usize) {
        let severity = self.body.world.sandbox_int("InjurySeverity");
        let p = &self.body.body.body_parts[ix];
        let (scratched, cut, deep, glass, bullet, bitten) = (
            p.scratched,
            p.cut,
            p.deep_wounded,
            p.have_glass,
            p.have_bullet,
            p.bitten,
        );
        let (scratch_time, cut_time, burn_time, deep_time) =
            (p.scratch_time, p.cut_time, p.burn_time, p.deep_wound_time);
        let rand = &mut self.body.world.rand;
        let mut time = 0.0f32;
        if scratched {
            time = rand.next_float(scratch_time * 0.3, scratch_time * 0.6);
        }
        if cut {
            time += rand.next_float(cut_time * 0.7, cut_time * 1.0);
        }
        if burn_time > 0.0 {
            time += rand.next_float(burn_time * 0.3, burn_time * 0.6);
        }
        if deep {
            time += rand.next_float(deep_time * 0.7, deep_time);
        }
        if glass {
            time += rand.next_float(5.0, 10.0);
        }
        if bullet {
            time += rand.next_float(5.0, 10.0);
        }
        if bitten {
            time += rand.next_float(7.5, 15.0);
        }
        match severity {
            1 => time *= 0.5,
            3 => time *= 1.5,
            _ => {}
        }
        let part = &mut self.body.body.body_parts[ix];
        time *= body_part_type::get_bleeding_time_modifyer(part.index);
        part.set_bleeding_time(time);
    }

    /// zombie.characters.BodyDamage.BodyPart.generateZombieInfection
    fn generate_zombie_infection(&mut self, ix: usize, base_chance: i32) {
        let draw = self.body.world.rand.next(100);
        let transmission = self.body.world.sandbox_int("ZombieLore.Transmission");
        let mortality = self.body.world.sandbox_int("ZombieLore.Mortality");
        let part = &mut self.body.body.body_parts[ix];
        if draw < base_chance {
            part.is_infected = true;
        }
        if transmission == 2 || transmission == 4 {
            part.is_infected = false;
            part.is_fake_infected = false;
        }
        if part.is_infected && mortality == 7 {
            part.is_infected = false;
            part.is_fake_infected = true;
        }
    }

    /// A healing time of a new wound: the trait's range, scaled by the injury severity.
    fn wound_time(&mut self, normal: (f32, f32), fast: (f32, f32), slow: (f32, f32)) -> f32 {
        let mut time = self.body.world.rand.next_float(normal.0, normal.1);
        if self.body.ch.has_trait("FastHealer") {
            time = self.body.world.rand.next_float(fast.0, fast.1);
        } else if self.body.ch.has_trait("SlowHealer") {
            time = self.body.world.rand.next_float(slow.0, slow.1);
        }
        match self.body.world.sandbox_int("InjurySeverity") {
            1 => time *= 0.5,
            3 => time *= 1.5,
            _ => {}
        }
        time
    }

    /// zombie.characters.BodyDamage.BodyPart.setScratched(true, false)
    fn set_scratched(&mut self, ix: usize) -> Result<(), String> {
        let part = &mut self.body.body.body_parts[ix];
        part.scratched = true;
        part.set_stitched(false)?;
        part.set_bandaged(false, 0.0);
        let time = self.wound_time((7.0, 15.0), (4.0, 10.0), (15.0, 25.0));
        self.body.body.body_parts[ix].set_scratch_time(time);
        self.generate_zombie_infection(ix, 7);
        Ok(())
    }

    /// zombie.characters.BodyDamage.BodyPart.setCut(true, false)
    fn set_cut(&mut self, ix: usize) -> Result<(), String> {
        let part = &mut self.body.body.body_parts[ix];
        part.cut = true;
        part.set_stitched(false)?;
        part.set_bandaged(false, 0.0);
        let time = self.wound_time((10.0, 20.0), (5.0, 10.0), (20.0, 30.0));
        self.body.body.body_parts[ix].set_cut_time(time);
        self.generate_bleeding(ix);
        self.generate_zombie_infection(ix, 25);
        Ok(())
    }

    /// zombie.characters.BodyDamage.BodyPart.SetBitten(true)
    fn set_bitten(&mut self, ix: usize) {
        {
            let part = &mut self.body.body.body_parts[ix];
            part.bitten = true;
            part.bleeding = true;
            part.is_bleeding_stemmed = false;
            part.is_cauterized = false;
            part.bandaged = false;
            part.infected_wound = true;
        }
        let time = self.body.world.rand.next_float(50.0, 80.0);
        self.body.body.body_parts[ix].bite_time = time;
        if self.body.ch.has_trait("FastHealer") {
            let time = self.body.world.rand.next_float(30.0, 50.0);
            self.body.body.body_parts[ix].bite_time = time;
        } else if self.body.ch.has_trait("SlowHealer") {
            let time = self.body.world.rand.next_float(80.0, 150.0);
            self.body.body.body_parts[ix].bite_time = time;
        }
        let transmission = self.body.world.sandbox_int("ZombieLore.Transmission");
        let mortality = self.body.world.sandbox_int("ZombieLore.Mortality");
        let part = &mut self.body.body.body_parts[ix];
        if transmission != 4 {
            part.is_infected = true;
            part.is_fake_infected = false;
        }
        if part.is_infected && mortality == 7 {
            part.is_infected = false;
            part.is_fake_infected = true;
        }
        self.generate_bleeding(ix);
    }

    /// zombie.characters.BodyDamage.BodyDamage.AddRandomDamageFromZombie(zombie, hitReaction, -1). `side` is
    /// `testDotSide(zombie)`, `surrounding` and `drag_down` are `getSurroundingAttackingZombies()` without the
    /// crawlers and with them as the sandbox says. Returns whether the zombie did its damage.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_random_damage_from_zombie(
        &mut self,
        zombie: &mut IsoZombie,
        outfit: &mut OutfitRng,
        strength: i32,
        hit_reaction: &str,
        side: Side,
        surrounding: i32,
        drag_down: i32,
    ) -> Result<bool, String> {
        let hit_reaction = if hit_reaction.is_empty() {
            "Bite"
        } else {
            hit_reaction
        };
        // setVariable("hitpvp", false): the stand-in's variable
        let mut pain_type = 0;
        // getMeleeCombatMod() of weapon level 0
        let mut base_chance = 15 - 5;
        let mut bite_chance = 85;
        let mut laceration_chance = 65;
        let is_behind = side == Side::Behind;
        let is_left_or_right = side == Side::Left || side == Side::Right;
        let attacking = surrounding.max(1);
        base_chance -= (attacking - 1) * 10;
        bite_chance -= (attacking - 1) * 30;
        laceration_chance -= (attacking - 1) * 15;
        let mut needed_to_drag_down = 3;
        if strength == 1 {
            needed_to_drag_down = 2;
        }
        if strength == 3 {
            needed_to_drag_down = 6;
        }
        if self.body.ch.has_trait("ThickSkinned") {
            base_chance = (f64::from(base_chance) * 1.3) as i32;
        }
        if self.body.ch.has_trait("ThinSkinned") {
            base_chance = (f64::from(base_chance) / 1.3) as i32;
        }
        if self.hit_reaction != "EndDeath" {
            if drag_down >= needed_to_drag_down
                && self.body.world.sandbox_bool("ZombieLore.ZombiesDragDown")
                && !self.body.ch.sitting
            {
                bite_chance = 0;
                laceration_chance = 0;
                base_chance = 0;
                self.hit_reaction = "EndDeath".to_string();
                self.death_drag_down = true;
            } else {
                self.hit_reaction = hit_reaction.to_string();
            }
        }
        let vulnerability = self.body.world.sandbox_int("RearVulnerability");
        if is_behind {
            base_chance -= 15;
            bite_chance -= 25;
            laceration_chance -= 35;
            if vulnerability == 1 {
                base_chance += 15;
                bite_chance += 25;
                laceration_chance += 35;
            }
            if vulnerability == 2 {
                base_chance += 7;
                bite_chance += 17;
                laceration_chance += 23;
            }
            if attacking > 2 {
                bite_chance -= 15;
                laceration_chance -= 15;
            }
        }
        if is_left_or_right {
            base_chance -= 30;
            bite_chance -= 7;
            laceration_chance -= 27;
            if vulnerability == 1 {
                base_chance += 30;
                bite_chance += 7;
                laceration_chance += 27;
            }
            if vulnerability == 2 {
                base_chance += 15;
                bite_chance += 4;
                laceration_chance += 15;
            }
        }
        let head = body_part_type::HEAD as i32;
        let neck = body_part_type::NECK as i32;
        // BodyPartType ordinals: Torso_Lower 7, Groin 10, UpperLeg_L 11, MAX 17
        let (torso_lower, groin, upper_leg_l, max) = (
            body_part_type::TORSO_LOWER as i32,
            10,
            11,
            body_part_type::MAX as i32,
        );
        let hand_l = body_part_type::HAND_L as i32;
        let part;
        {
            let rand = &mut self.body.world.rand;
            if !zombie.crawling {
                let mut p = if rand.next(10) == 0 {
                    rand.next_range(hand_l, groin + 1)
                } else {
                    rand.next_range(hand_l, neck + 1)
                };
                let mut chance_to_get_neck = 10.0f32 * attacking as f32;
                if is_behind {
                    chance_to_get_neck += 5.0;
                }
                if is_left_or_right {
                    chance_to_get_neck += 2.0;
                }
                if is_behind && (rand.next(100) as f32) < chance_to_get_neck {
                    p = neck;
                }
                if p == head || p == neck {
                    let mut percent = 70;
                    if is_behind {
                        percent = 90;
                    }
                    if is_left_or_right {
                        percent = 80;
                    }
                    if rand.next(100) > percent {
                        loop {
                            p = rand.next(torso_lower + 1);
                            if p != head && p != neck && p != groin {
                                break;
                            }
                        }
                    }
                }
                part = p;
            } else {
                if rand.next(2) != 0 {
                    return Ok(false);
                }
                part = if rand.next(10) == 0 {
                    rand.next_range(groin, max)
                } else {
                    rand.next_range(upper_leg_l, max)
                };
            }
        }
        let ix = part as usize;
        if zombie.inactive {
            base_chance += 20;
            bite_chance += 20;
            laceration_chance += 20;
        }
        let mut damage = self.body.world.rand.next(1000) as f32 / 1000.0;
        damage *= (self.body.world.rand.next(10) + 10) as f32;
        let mut hole_done = false;
        if self.body.world.rand.next(100) > base_chance {
            // no part is spiked; `helmetFall` finds nothing worn
            let mut scratch = true;
            let mut laceration = false;
            if self.body.world.rand.next(100) > laceration_chance {
                scratch = false;
                laceration = true;
            }
            // `cantBite()`: the zombie wears no mask
            if self.body.world.rand.next(100) > bite_chance {
                scratch = false;
                laceration = false;
            }
            if !scratch && !laceration {
                // the bite sound's name takes the zombie's voice (a draw the first time)
                if self.body.body.overall_body_health > 0.0 {
                    zombie.voice_choice(&mut self.body.world.rand);
                }
            }
            // getBodyPartClothingDefense is 0: the draw never stops the wound
            self.body.world.rand.next(100);
            // addHole(part, true): a hole in the skin, nothing worn
            hole_done = true;
            pain_type = if scratch || laceration { 1 } else { 2 };
            self.body.body.body_parts[ix].reduce_health(damage);
            if scratch {
                self.set_scratched(ix)?;
                self.add_blood(outfit, part, true, false, true);
            } else if laceration {
                self.set_cut(ix)?;
                self.add_blood(outfit, part, true, false, true);
            } else {
                self.set_bitten(ix);
                if part == neck {
                    self.add_blood(outfit, part, false, true, true);
                    self.add_blood(outfit, part, false, true, true);
                    let torso_upper = body_part_type::TORSO_UPPER as i32;
                    self.add_blood(outfit, torso_upper, false, true, false);
                    for _ in 0..3 {
                        self.splat_blood_floor_big();
                    }
                }
                self.add_blood(outfit, part, false, true, true);
                for _ in 0..3 {
                    self.splat_blood_floor_big();
                }
            }
        }
        if !hole_done {
            // addHoleFromZombieAttacks: no item covers the part, so the draw against 0 fails
            self.body.world.rand.next(100);
        }
        let b = &self.body.body;
        let pain = match pain_type {
            0 => b.initial_thump_pain,
            1 => b.initial_scratch_pain,
            _ => b.initial_bite_pain,
        } * body_part_type::get_pain_modifyer(part);
        self.body.stats.add(CharacterStat::Pain, pain);
        Ok(true)
    }
}

impl IsoZombie {
    /// zombie.characters.IsoZombie.getVoiceSoundName (`part` "Voice") and getBiteSoundName ("Bite")
    pub fn voice_name<R: JavaRandom>(&mut self, rand: &mut RandAbstract<R>, part: &str) -> String {
        let choice = self.voice_choice(rand);
        let prefix = self
            .character
            .descriptor
            .as_ref()
            .map_or("", |d| d.voice_prefix.as_str());
        crate::zombie::audio::zombie_sounds::voice_name(prefix, self.speed_type, choice, part)
    }

    /// zombie.characters.IsoZombie.getVoiceChoice: drawn once, a sprinter never the third voice.
    pub fn voice_choice<R: JavaRandom>(&mut self, rand: &mut RandAbstract<R>) -> i32 {
        if self.speed_type == -1 {
            return 1;
        }
        if self.sp.voice_choice == -1 {
            self.sp.voice_choice = rand.next(if self.speed_type == 1 { 2 } else { 3 }) + 1;
        }
        if self.speed_type == 1 && self.sp.voice_choice == 3 {
            self.sp.voice_choice = rand.next(2) + 1;
        }
        self.sp.voice_choice
    }

    /// zombie.characters.IsoGameCharacter.getSurroundingAttackingZombies(includeCrawlers) of the player at `(x, y, z)`:
    /// this zombie plus any extra attacking zombies in `attackers` (the crowd and the corpses' zombies have no target).
    pub(crate) fn surrounding_attacking(
        &self,
        attackers: &[(f32, f32)],
        x: f32,
        y: f32,
        z: f32,
        crawlers: bool,
    ) -> i32 {
        let (px, py, pz) = (
            pz_math::fastfloor(x),
            pz_math::fastfloor(y),
            pz_math::fastfloor(z),
        );
        // the moving objects of the player's square and its eight neighbours
        let near = self
            .sp
            .current
            .is_some_and(|(sx, sy, sz)| (sx - px).abs() <= 1 && (sy - py).abs() <= 1 && sz == pz);
        let (dx, dy) = (x - self.character.moving.x, y - self.character.moving.y);
        let attacking = matches!(
            self.current_state,
            Some(ZombieState::Attack) | Some(ZombieState::Lunge)
        );
        let mut count = i32::from(
            near && self.sp.target
                && dx * dx + dy * dy < 0.80999994
                && (!self.crawling || crawlers)
                && attacking,
        );
        for &(ax, ay) in attackers {
            let (asx, asy) = (pz_math::fastfloor(ax), pz_math::fastfloor(ay));
            let (adx, ady) = (x - ax, y - ay);
            if (asx - px).abs() <= 1
                && (asy - py).abs() <= 1
                && pz == 0
                && adx * adx + ady * ady < 0.80999994
            {
                count += 1;
            }
        }
        count
    }
}
