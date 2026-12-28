//! Local ClimbOverWallState, for an already admitted ordinary cardinal wall.
//! The scene owns floor, roof, wall and standability admission. The controller
//! owns the original action group, root motion, animation and model visibility.
use super::body_damage::body_part_type;
use super::player_runtime::LocalPlayer;
use super::stats::CharacterStat;
use crate::java::JavaRandom;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::scripting::objects::moodle_type::MoodleType;

type Square = (i32, i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallClimbGloves {
    None,
    Ordinary,
    Awkward,
}

#[derive(Clone, Copy, Debug)]
pub struct WallClimbInputs {
    pub easy_climbing: bool,
    /// Result of nearbyZombieClimbPenalty on the current square; zero for an
    /// empty square. No inferred nearby threat radius.
    pub nearby_zombie_penalty: f32,
    pub gloves: WallClimbGloves,
}

/// zombie.characters.IsoGameCharacter.nearbyZombieClimbPenalty: only zombies
/// on the current square, each marked whether targeting this player in AttackState.
pub fn nearby_zombie_climb_penalty(attacking_player: impl IntoIterator<Item = bool>) -> f32 {
    let mut penalty = 0.0;
    for attacking in attacking_player {
        penalty += if attacking { 25.0 } else { 7.0 };
    }
    penalty
}

/// zombie.characters.IsoGameCharacter.getClimbingFailChanceFloat/Int.
/// Despite the method name, the returned integer is the inverse chance.
/// The original adds the positive nearby-zombie penalty before the square root.
pub fn climbing_fail_chance(player: &LocalPlayer, inputs: WallClimbInputs) -> i32 {
    let perk = |name| player.perk_level(name) as f32;
    let moodle = |kind| player.moodles.get_moodle_level(kind) as f32;
    let mut chance = 0.0_f32;
    chance += perk("Fitness") * 2.0;
    chance += perk("Strength") * 2.0;
    chance += perk("Nimble") * 2.0;
    chance += moodle(MoodleType::Endurance) * -5.0;
    chance += moodle(MoodleType::Drunk) * -8.0;
    chance += moodle(MoodleType::HeavyLoad) * -8.0;
    chance += moodle(MoodleType::Pain) * -5.0;
    if player.has_trait("Obese") {
        chance += -25.0;
    } else if player.has_trait("Overweight") {
        chance += -15.0;
    }
    if player.has_trait("Clumsy") {
        chance /= 2.0;
    }
    match inputs.gloves {
        WallClimbGloves::None => {}
        WallClimbGloves::Awkward => chance /= 2.0,
        WallClimbGloves::Ordinary => chance += 4.0,
    }
    if player.has_trait("AllThumbs") {
        chance += -4.0;
    } else if player.has_trait("Dextrous") {
        chance += 4.0;
    }
    if player.has_trait("Burglar") {
        chance += 4.0;
    }
    if player.has_trait("Gymnast") {
        chance += 4.0;
    }
    chance += inputs.nearby_zombie_penalty;
    f64::from(chance.max(0.0)).sqrt() as i32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallClimbRoll {
    pub success: bool,
    pub struggle: bool,
}

/// zombie.ai.states.ClimbOverWallState.setParams: exact short circuit order.
/// Rand.NextBool(0) is true without a generator draw. Tutorial overrides the
/// struggle result only, after its roll; it does not guarantee success.
pub fn roll_wall_climb<R: JavaRandom>(
    chance: i32,
    strength: i32,
    heavy_load: i32,
    easy_climbing: bool,
    tutorial: bool,
    rand: &mut RandAbstract<R>,
) -> WallClimbRoll {
    if easy_climbing {
        return WallClimbRoll {
            success: true,
            struggle: false,
        };
    }
    let mut struggle = rand.next_bool(chance / 2);
    if tutorial {
        struggle = false;
    }
    let success = if chance > 0 {
        !rand.next_bool(chance)
    } else if heavy_load == 0 {
        rand.next(100) <= strength.max(1)
    } else {
        false
    };
    WallClimbRoll { success, struggle }
}

/// zombie.ai.states.ClimbOverWallState.getFenceType.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum WallFenceType {
    Wood = 0,
    Metal = 1,
    MetalBars = 2,
}

impl WallFenceType {
    pub fn from_property(value: Option<&str>) -> Self {
        match value {
            Some("Metal") => Self::Metal,
            Some("MetalGate") => Self::MetalBars,
            _ => Self::Wood,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WallClimb {
    pub start: Square,
    pub end: Square,
    pub dir: IsoDirections,
    pub success: bool,
    /// Animation variable ClimbFenceStruggle (cleared at the end of the
    /// struggle clip). Initial decision is retained separately.
    pub struggle: bool,
    pub initial_struggle: bool,
    pub started: bool,
    pub finished: bool,
    pub ready_to_run: bool,
    pub voice_played: bool,
    pub strain: f32,
}

impl WallClimb {
    /// zombie.ai.states.ClimbOverWallState.setParams: after admission and
    /// dropHeavyItems, before reporting EventClimbWall.
    pub fn new<R: JavaRandom>(
        start: Square,
        end: Square,
        player: &LocalPlayer,
        inputs: WallClimbInputs,
        rand: &mut RandAbstract<R>,
    ) -> Result<Self, String> {
        let dir = match (
            end.0.checked_sub(start.0),
            end.1.checked_sub(start.1),
            start.2 == end.2,
        ) {
            (Some(0), Some(-1), true) => IsoDirections::N,
            (Some(0), Some(1), true) => IsoDirections::S,
            (Some(-1), Some(0), true) => IsoDirections::W,
            (Some(1), Some(0), true) => IsoDirections::E,
            _ => {
                return Err(
                    "wall climb requires adjacent cardinal squares on the same level".into(),
                )
            }
        };
        if !inputs.nearby_zombie_penalty.is_finite() || inputs.nearby_zombie_penalty < 0.0 {
            return Err("invalid wall climb zombie penalty".into());
        }
        let roll = roll_wall_climb(
            climbing_fail_chance(player, inputs),
            player.perk_level("Strength"),
            player.moodles.get_moodle_level(MoodleType::HeavyLoad),
            inputs.easy_climbing,
            player.tutorial,
            rand,
        );
        Ok(Self {
            start,
            end,
            dir,
            success: roll.success,
            struggle: roll.struggle,
            initial_struggle: roll.struggle,
            started: false,
            finished: false,
            ready_to_run: false,
            voice_played: false,
            strain: 0.0,
        })
    }

    /// The source uses the local success result to set the animation outcome.
    pub fn outcome(self) -> &'static str {
        if self.success {
            "success"
        } else {
            "fail"
        }
    }

    /// zombie.ai.states.ClimbOverWallState.enter: no bClimbing flag.
    /// The adapter hides the weapon model and reports the local music event.
    pub fn enter(&mut self, player: &mut LocalPlayer, running_endurance_reduce: f64) {
        player.ignore_movement = true;
        player.stats.remove(
            CharacterStat::Endurance,
            (running_endurance_reduce * 1200.0) as f32,
        );
        if self.initial_struggle {
            player.stats.remove(
                CharacterStat::Endurance,
                (running_endurance_reduce * 500.0) as f32,
            );
        }
        self.started = false;
        self.finished = false;
        self.struggle = self.initial_struggle;
        self.strain = 0.0;
        if !self.success {
            // Original resets/cancels PathFindBehavior2 and clears path2.
            player.has_path = false;
        }
    }

    /// zombie.ai.states.ClimbOverWallState.execute: apply arm strain every
    /// tick, then the pre-Started alignment. setX/setY overwrite both next
    /// coordinates even on the transverse axis; after Started root is left alone.
    pub fn execute(
        &mut self,
        player: &mut LocalPlayer,
        game_multiplier: f32,
        thirty_fps_multiplier: f32,
        muscle_strain_factor: f64,
    ) -> Result<([f32; 2], [f32; 2]), String> {
        player.base.set_forward_iso_direction(self.dir)?;
        let nimble = player.perk_level("Nimble");
        let strength = player.perk_level("Strength");
        let heavy_load = player.moodles.get_moodle_level(MoodleType::HeavyLoad);
        let pain_factor = wall_climb_pain_factor(nimble, strength, heavy_load, game_multiplier);
        add_both_arm_strain(player, pain_factor, muscle_strain_factor)?;
        self.strain += pain_factor;
        let mut current = [player.base.moving.x, player.base.moving.y];
        let mut next = [player.next_x, player.next_y];
        if !self.started {
            current = self.align(current, thirty_fps_multiplier);
            next = current;
            player.base.moving.x = current[0];
            player.base.moving.y = current[1];
            player.next_x = next[0];
            player.next_y = next[1];
        }
        Ok((current, next))
    }

    /// zombie.ai.states.ClimbOverWallState.execute alignment only.
    pub fn align(&self, current: [f32; 2], thirty_fps_multiplier: f32) -> [f32; 2] {
        if self.started {
            return current;
        }
        let mut ideal = current;
        match self.dir {
            IsoDirections::N => ideal[1] = self.start.1 as f32 + 0.15,
            IsoDirections::S => ideal[1] = self.start.1 as f32 + 1.0 - 0.15,
            IsoDirections::W => ideal[0] = self.start.0 as f32 + 0.15,
            IsoDirections::E => ideal[0] = self.start.0 as f32 + 1.0 - 0.15,
            _ => unreachable!("WallClimb::new admits cardinal directions only"),
        }
        let mult = thirty_fps_multiplier / 8.0;
        [
            current[0] + (ideal[0] - current[0]) * mult,
            current[1] + (ideal[1] - current[1]) * mult,
        ]
    }

    /// zombie.ai.states.ClimbOverWallState.isIgnoreCollide. State ownership
    /// must be checked by the adapter before calling; failed climbs never
    /// ignore even the fence itself.
    pub fn ignore_collide(&self, from: Square, to: Square) -> bool {
        self.success
            && from.2 == self.start.2
            && to.2 == self.start.2
            && self.start.0.min(self.end.0) <= from.0.min(to.0)
            && self.start.1.min(self.end.1) <= from.1.min(to.1)
            && self.start.0.max(self.end.0) >= from.0.max(to.0)
            && self.start.1.max(self.end.1) >= from.1.max(to.1)
    }

    /// AnimSets/player/climbwall: original SetVariable events.
    /// Returns false for a variable outside this state.
    pub fn set_animation_variable(&mut self, name: &str, value: bool) -> bool {
        if name.eq_ignore_ascii_case("ClimbFenceStarted") {
            self.started = value;
        } else if name.eq_ignore_ascii_case("ClimbFenceFinished") {
            self.finished = value;
        } else if name.eq_ignore_ascii_case("ClimbFenceStruggle") {
            self.struggle = value;
        } else if name.eq_ignore_ascii_case("ClimbFenceReadyToRun") {
            self.ready_to_run = value;
        } else {
            return false;
        }
        true
    }

    /// zombie.ai.states.ClimbOverWallState.animEvent: state-specific sounds.
    /// None means getFence returned null; Some supplies its FenceTypeHigh
    /// material. Dummy emitter has no audible output; preserve its Rand call.
    /// Global PlaySound (LandHeavy) is handled by the controller separately.
    pub fn anim_event<R: JavaRandom>(
        &mut self,
        name: &str,
        fence: Option<WallFenceType>,
        rand: &mut RandAbstract<R>,
    ) -> bool {
        if name.eq_ignore_ascii_case("PlayFenceSound") {
            if fence.is_some() {
                let _ = rand.next_long(i64::MAX);
            }
        } else if name.eq_ignore_ascii_case("PlayerVoiceSound") {
            // Only first event sets the latch; playVocals consumes no Rand.
            if !self.voice_played {
                self.voice_played = true;
            }
        } else {
            return false;
        }
        true
    }

    /// zombie.ai.states.ClimbOverWallState.exit. State variables are removed
    /// by dropping this state; the adapter restores model visibility. The
    /// processOnExit delegated strain hook belongs to network state replay,
    /// not this local exit.
    pub fn exit(&self, player: &mut LocalPlayer) {
        player.ignore_movement = false;
    }
}

/// zombie.ai.states.ClimbOverWallState.execute: Java double promotion for
/// the first product, then float operations in the remaining factors.
pub fn wall_climb_pain_factor(nimble: i32, strength: i32, heavy_load: i32, multiplier: f32) -> f32 {
    let skill_factor = (nimble + strength * 2) as f32 / 3.0;
    (0.02_f64 * f64::from(multiplier) * f64::from(heavy_load + 1)) as f32
        * ((15.0 - skill_factor) / 10.0)
        * (multiplier / 0.8)
}

/// zombie.characters.IsoGameCharacter.addBothArmMuscleStrain:
/// right arm then left, each with the same 2.5 and sandbox factor.
pub(super) fn add_both_arm_strain(
    player: &mut LocalPlayer,
    mut pain_factor: f32,
    factor: f64,
) -> Result<(), String> {
    if factor > 0.0 {
        if player.body_damage.body_parts.len() != body_part_type::MAX {
            return Err("invalid wall climb body parts".into());
        }
        pain_factor *= 2.5;
        pain_factor = (f64::from(pain_factor) * factor) as f32;
        for index in [1, 3, 5, 0, 2, 4] {
            let part = &mut player.body_damage.body_parts[index];
            part.set_stiffness(part.stiffness + pain_factor);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::player_runtime::{BareHandsIdentity, LocalPlayerSpawn};
    use super::super::survivor_desc::SurvivorDesc;
    use super::*;
    use crate::java::Random;
    use crate::zombie::core::skinnedmodel::visual::human_visual::HumanVisual;
    use crate::zombie::scripting::objects::resource_location::ResourceLocation;

    fn player() -> LocalPlayer {
        let mut rand = RandAbstract::new(Random::new(42));
        LocalPlayer::new(
            &mut rand,
            LocalPlayerSpawn {
                x: 10,
                y: 20,
                z: 1,
                descriptor: Some(SurvivorDesc::default()),
                last_stand: false,
            },
            &mut 0,
            |r| BareHandsIdentity::create_plain(r, 7, None),
            |_, _| Ok(HumanVisual::default()),
            |_, _| Ok(()),
        )
        .expect("local player fixture")
    }

    fn state(success: bool, dir: IsoDirections) -> WallClimb {
        let end = match dir {
            IsoDirections::N => (10, 19, 1),
            IsoDirections::S => (10, 21, 1),
            IsoDirections::W => (9, 20, 1),
            IsoDirections::E => (11, 20, 1),
            _ => unreachable!(),
        };
        WallClimb {
            start: (10, 20, 1),
            end,
            dir,
            success,
            struggle: false,
            initial_struggle: false,
            started: false,
            finished: false,
            ready_to_run: false,
            voice_played: false,
            strain: 0.0,
        }
    }

    #[test]
    fn easy_and_encumbered_zero_chance_consume_no_generator_draws() {
        let mut rand = RandAbstract::new(Random::new(42));
        assert_eq!(
            roll_wall_climb(0, 0, 4, true, false, &mut rand),
            WallClimbRoll {
                success: true,
                struggle: false
            }
        );
        assert_eq!(
            roll_wall_climb(0, 10, 1, false, false, &mut rand),
            WallClimbRoll {
                success: false,
                struggle: true
            }
        );
        assert_eq!(
            roll_wall_climb(0, 10, 1, false, true, &mut rand),
            WallClimbRoll {
                success: false,
                struggle: false
            }
        );
        assert_eq!(rand.id(), 0);
    }

    #[test]
    fn zero_chance_bonus_and_positive_chance_preserve_draw_order() {
        // java.util.Random(42).nextInt(100) = 30: bonus max(1,10) fails.
        let mut rand = RandAbstract::new(Random::new(42));
        assert_eq!(
            roll_wall_climb(0, 10, 0, false, false, &mut rand),
            WallClimbRoll {
                success: false,
                struggle: true
            }
        );
        assert_eq!(rand.id(), 1);
        // Java seed 42: nextInt(2) = 1, nextInt(4) = 0.
        let mut rand = RandAbstract::new(Random::new(42));
        assert_eq!(
            roll_wall_climb(4, 5, 0, false, false, &mut rand),
            WallClimbRoll {
                success: false,
                struggle: false
            }
        );
        assert_eq!(rand.id(), 2);
        // NextBool(0) has no draw, but NextBool(1) does.
        let mut rand = RandAbstract::new(Random::new(42));
        assert_eq!(
            roll_wall_climb(1, 5, 0, false, false, &mut rand),
            WallClimbRoll {
                success: false,
                struggle: true
            }
        );
        assert_eq!(rand.id(), 1);
    }

    #[test]
    fn correction_only_approaches_wall_before_started() {
        let position = [10.5, 20.5];
        for (dir, axis, edge) in [
            (IsoDirections::N, 1, 20.15_f32),
            (IsoDirections::S, 1, 20.85),
            (IsoDirections::W, 0, 10.15),
            (IsoDirections::E, 0, 10.85),
        ] {
            let mut s = state(true, dir);
            let p = s.align(position, 8.0);
            assert!((p[axis] - edge).abs() < 0.00001);
            assert_eq!(p[1 - axis], position[1 - axis]);
            assert!(s.set_animation_variable("ClimbFenceStarted", true));
            assert_eq!(s.align(position, 8.0), position);
        }
    }

    #[test]
    fn success_collision_exception_is_bounded_and_failure_has_none() {
        for dir in [
            IsoDirections::N,
            IsoDirections::S,
            IsoDirections::W,
            IsoDirections::E,
        ] {
            let mut s = state(true, dir);
            assert!(s.ignore_collide(s.start, s.end));
            assert!(s.ignore_collide(s.end, s.start));
            assert!(s.ignore_collide(s.start, s.start));
            assert!(!s.ignore_collide(s.start, (s.end.0, s.end.1, 2)));
            assert!(!s.ignore_collide(s.start, (s.end.0 + 2, s.end.1, 1)));
            s.success = false;
            assert!(!s.ignore_collide(s.start, s.end));
        }
    }

    #[test]
    fn wall_climb_strain_and_animation_events() {
        // At multiplier 0.8, skill 0 and no heavy load: .016 * 1.5 * 1.
        assert!((wall_climb_pain_factor(0, 0, 0, 0.8) - 0.024).abs() < 1e-7);
        // At max skill and heavy load level 3: .064 * .5 * 1.
        assert!((wall_climb_pain_factor(10, 10, 3, 0.8) - 0.032).abs() < 1e-7);
        let mut s = state(true, IsoDirections::N);
        s.struggle = true;
        assert!(s.set_animation_variable("ClimbFenceStruggle", false));
        assert!(!s.struggle);
        assert!(s.set_animation_variable("ClimbFenceReadyToRun", true));
        assert!(s.ready_to_run);
        assert!(s.set_animation_variable("ClimbFenceFinished", true));
        assert!(s.finished);
        assert!(!s.set_animation_variable("unrelated", true));
        assert_eq!(nearby_zombie_climb_penalty([true, false, true]), 57.0);
    }

    #[test]
    fn original_chance_order_and_local_enter_execute_exit() {
        let mut p = player();
        p.xp.perk_list.clear();
        p.xp.perk_list.extend([
            ("Fitness".to_owned(), 10),
            ("Strength".to_owned(), 10),
            ("Nimble".to_owned(), 10),
        ]);
        for moodle in &mut p.moodles.moodles {
            moodle.level = 0;
        }
        p.moodles.moodles[MoodleType::Endurance as usize].level = 1;
        p.moodles.moodles[MoodleType::HeavyLoad as usize].level = 1;
        for trait_id in ["Overweight", "Clumsy", "Dextrous", "Burglar", "Gymnast"] {
            p.traits
                .set(ResourceLocation::of(trait_id).expect("trait id"), true);
        }
        let facts = WallClimbInputs {
            easy_climbing: false,
            nearby_zombie_penalty: 7.0,
            gloves: WallClimbGloves::Awkward,
        };
        // (((60 - 5 - 8 - 15) / 2) / 2) + 4 + 4 + 4 + 7 = 27.
        assert_eq!(climbing_fail_chance(&p, facts), 5);
        let mut s = state(false, IsoDirections::N);
        s.initial_struggle = true;
        p.stats.set(CharacterStat::Endurance, 1.0);
        p.has_path = true;
        s.enter(&mut p, 0.0001);
        assert!(p.ignore_movement && !p.has_path);
        assert!((p.stats.get(CharacterStat::Endurance) - 0.83).abs() < 1e-6);
        p.base.moving.x = 10.5;
        p.base.moving.y = 20.5;
        p.next_x = 10.6;
        p.next_y = 20.4;
        let (current, next) = s.execute(&mut p, 0.8, 1.0, 1.0).expect("execute");
        assert_eq!(current, next);
        assert!((current[1] - 20.45625).abs() < 1e-5);
        // Skill 10, load level 1, multiplier .8 -> raw pain .016.
        assert!((s.strain - 0.016).abs() < 1e-7);
        for part in &p.body_damage.body_parts[..6] {
            assert!((part.stiffness - 0.04).abs() < 1e-6);
        }
        assert_eq!(p.body_damage.body_parts[6].stiffness, 0.0);
        s.started = true;
        p.next_x = 10.6;
        p.next_y = 20.4;
        let (unchanged, root) = s.execute(&mut p, 0.8, 1.0, 0.0).expect("execute");
        assert_eq!(unchanged, current);
        assert_eq!(root, [10.6, 20.4]);
        assert!((s.strain - 0.032).abs() < 1e-7);
        s.exit(&mut p);
        assert!(!p.ignore_movement);
    }
}
