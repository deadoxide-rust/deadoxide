//! Original local ClimbSheetRopeState and ClimbDownSheetRopeState.
//! A validated resident rope column and its destination are supplied by the
//! scene. The controller handles window/fence transitions and registration.
use super::player_runtime::LocalPlayer;
use super::player_wall_climb::{
    add_both_arm_strain, climbing_fail_chance, WallClimbGloves, WallClimbInputs,
};
use crate::java::JavaRandom;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::scripting::objects::moodle_type::MoodleType;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RopeDirection {
    Up,
    Down,
}

/// zombie.ai.states.ClimbSheetRopeState.ClimbStatus. Geometry and a
/// successful window opening, if any, must be resolved on entry by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RopeExit {
    Undefined,
    Blocked,
    OpenWindow,
    WindowFrame,
    Fence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RopeStep {
    Climbing,
    FinishedUp(RopeExit),
    FinishedDown,
    Fell,
}

/// zombie.characters.IsoGameCharacter.getClimbRopeSpeed.
pub fn rope_climb_speed(
    player: &LocalPlayer,
    direction: RopeDirection,
    gloves: WallClimbGloves,
) -> f32 {
    let moodle = |kind| player.moodles.get_moodle_level(kind);
    let mut strength = player
        .perk_level("Strength")
        .max(player.perk_level("Fitness"))
        - (moodle(MoodleType::Drunk) + moodle(MoodleType::Endurance) + moodle(MoodleType::Pain));
    if direction == RopeDirection::Up {
        strength -= moodle(MoodleType::HeavyLoad);
        if player.has_trait("Obese") {
            strength -= 2;
        } else if player.has_trait("Overweight") {
            strength -= 1;
        }
    }
    if player.has_trait("AllThumbs") {
        strength -= 1;
    } else if player.has_trait("Dextrous") {
        strength += 1;
    }
    if player.has_trait("Burglar") {
        strength += 1;
    }
    if player.has_trait("Gymnast") {
        strength += 1;
    }
    match gloves {
        WallClimbGloves::Awkward => strength /= 2,
        WallClimbGloves::Ordinary => strength += 1,
        WallClimbGloves::None => {}
    }
    rope_speed_from_strength(strength)
}

/// IsoGameCharacter.getClimbRopeSpeed: preserve the float addition or
/// subtraction before multiplying by .5, including the jump from 3 to 4.
pub fn rope_speed_from_strength(strength: i32) -> f32 {
    let mut speed = 0.16_f32;
    match strength.clamp(0, 10) {
        0 => speed -= 0.12,
        1 => speed -= 0.11,
        2 => speed -= 0.1,
        3 => speed -= 0.09,
        4 | 5 => {}
        6 => speed += 0.02,
        7 => speed += 0.05,
        8 => speed += 0.07,
        9 => speed += 0.09,
        10 => speed += 0.12,
        _ => unreachable!(),
    }
    speed * 0.5
}

/// zombie.ai.states.ClimbSheetRopeState.setIdealDirection. For a square
/// with multiple rope flags the original uses the last in N,S,W,E order;
/// a bounded ordinary column has one direction supplied by the scene.
pub fn rope_ideal_offset(dir: IsoDirections) -> Result<[f32; 2], String> {
    match dir {
        IsoDirections::N => Ok([0.54, 0.39]),
        IsoDirections::S => Ok([0.118, 0.5756]),
        IsoDirections::W => Ok([0.4, 0.7]),
        IsoDirections::E => Ok([0.5417, 0.3144]),
        _ => Err("sheet rope requires cardinal direction".into()),
    }
}

/// zombie.ai.states.ClimbSheetRopeState.applyIdealDirection.
pub fn rope_align(current: [f32; 2], ideal: [f32; 2]) -> [f32; 2] {
    let mut result = current;
    for axis in 0..2 {
        let base = current[axis].floor();
        let mut offset = current[axis] - base;
        if offset != ideal[axis] {
            offset += (ideal[axis] - offset) / 4.0;
            result[axis] = base + offset;
        }
    }
    result
}

/// zombie.ai.states.ClimbSheetRopeState/ClimbDownSheetRopeState.fallChanceCalculation.
/// The base climbing chance has already been square-rooted and truncated by
/// the original getClimbingFailChanceFloat, despite that method's name.
pub fn rope_fall_chance(direction: RopeDirection, climbing_chance: i32, multiplier: f32) -> f32 {
    let mut chance = climbing_chance as f32 + 1.0;
    chance *= match direction {
        RopeDirection::Up => 100.0,
        RopeDirection::Down => 300.0,
    };
    chance
        / if multiplier < 1.0 {
            1.0
        } else {
            (multiplier as i32) as f32
        }
}

/// ClimbSheetRopeState/ClimbDownSheetRopeState.execute: raw arm muscle strain.
pub fn rope_strain(
    direction: RopeDirection,
    nimble: i32,
    strength: i32,
    fitness: i32,
    heavy_load: i32,
    multiplier: f32,
) -> f32 {
    let skill_factor = (nimble + strength.max(fitness) * 2) as f32 / 3.0;
    let base = match direction {
        RopeDirection::Up => 0.02_f64,
        RopeDirection::Down => 0.007_f64,
    };
    (base * f64::from(multiplier) * f64::from(heavy_load + 1)) as f32
        * ((15.0 - skill_factor) / 10.0)
        * (multiplier / 0.8)
}

#[derive(Clone, Copy, Debug)]
pub struct RopeClimb {
    pub column: (i32, i32),
    pub dir: IsoDirections,
    pub direction: RopeDirection,
    pub target_z: i32,
    pub exit: RopeExit,
    pub ideal: [f32; 2],
    /// Current getClimbRopeSpeed (local, recomputed each execute).
    pub speed: f32,
    pub fall_chance: f32,
    /// The original bClimbing flag gates updateFalling, not the action
    /// state alone. It is cleared as soon as the player falls from the rope.
    pub climbing: bool,
    /// Original ClimbRope animation variable.
    pub climb_rope: bool,
    /// The original calls setCollidable(true) on completion, fall and exit.
    /// Entry does not set it false. The caller owns the collision flag.
    pub restore_collidable: bool,
    pub fall_checks: u32,
    /// True only for the random fallFromRope path, which also sets llz.
    pub fell_from_roll: bool,
}

impl RopeClimb {
    /// Validated same-column source/target. The target is the first top rope
    /// square (up) or first floor/solidtrans square (down) found by original
    /// calculateClimb/calculateClimbDown after admission.
    pub fn new(
        column: (i32, i32),
        dir: IsoDirections,
        direction: RopeDirection,
        target_z: i32,
        exit: RopeExit,
    ) -> Result<Self, String> {
        if !(-32..=31).contains(&target_z) {
            return Err("sheet rope target outside original z range".into());
        }
        if direction == RopeDirection::Down && exit != RopeExit::Undefined {
            return Err("downward sheet rope has no top exit object".into());
        }
        Ok(Self {
            column,
            dir,
            direction,
            target_z,
            exit,
            ideal: rope_ideal_offset(dir)?,
            speed: 0.0,
            fall_chance: 0.0,
            climbing: false,
            climb_rope: false,
            restore_collidable: false,
            fall_checks: 0,
            fell_from_roll: false,
        })
    }

    /// ClimbSheetRopeState.enter / ClimbDownSheetRopeState.enter.
    /// climb_time is the player's persistent climbRopeTime: keep it across
    /// up/down transitions and reset it only outside rope states as in
    /// IsoGameCharacter.updateInternal.
    pub fn enter(
        &mut self,
        player: &mut LocalPlayer,
        multiplier: f32,
        climb_time: &mut f32,
        facts: WallClimbInputs,
    ) -> Result<(), String> {
        self.validate(player, multiplier, *climb_time, facts)?;
        let z = player.base.moving.z.floor() as i32;
        if (self.direction == RopeDirection::Up && self.target_z < z)
            || (self.direction == RopeDirection::Down && self.target_z > z)
        {
            return Err("sheet rope destination is in the wrong direction".into());
        }
        player.ignore_movement = true;
        self.climbing = true;
        self.climb_rope = true;
        self.restore_collidable = false;
        self.speed = rope_climb_speed(player, self.direction, facts.gloves);
        player.base.set_forward_iso_direction(self.dir)?;
        self.apply_alignment(player);
        self.update_chance(player, multiplier, climb_time, facts);
        self.fall_checks = 0;
        self.fell_from_roll = false;
        Ok(())
    }

    /// ClimbSheetRopeState.execute / ClimbDownSheetRopeState.execute.
    /// rope_here is the original current square's rope flag before this
    /// execute (IsoMovingObject.setZ does not change current membership).
    /// No random draw or arm strain occurs on a completion tick.
    #[allow(clippy::too_many_arguments)] // the Java signature plus the state passed explicitly instead of singletons
    pub fn execute<R: JavaRandom>(
        &mut self,
        player: &mut LocalPlayer,
        multiplier: f32,
        climb_time: &mut f32,
        facts: WallClimbInputs,
        rope_here: bool,
        min_level: i32,
        muscle_strain_factor: f64,
        rand: &mut RandAbstract<R>,
    ) -> Result<RopeStep, String> {
        self.validate(player, multiplier, *climb_time, facts)?;
        if !self.climbing || !self.climb_rope {
            return Err("sheet rope execute without active climb".into());
        }
        if self.direction == RopeDirection::Down
            && (!(-32..=31).contains(&min_level) || min_level > self.target_z)
        {
            return Err("invalid resident rope chunk min level".into());
        }
        self.apply_alignment(player);
        self.speed = rope_climb_speed(player, self.direction, facts.gloves);
        let displacement = self.speed / 10.0 * multiplier;
        let current_height = match self.direction {
            RopeDirection::Up => player.base.moving.z + displacement,
            RopeDirection::Down => (player.base.moving.z - displacement).max(min_level as f32),
        };
        set_z(player, current_height);
        let complete = match self.direction {
            // targetFallHeight is Float.MAX_VALUE in the entire original
            // source; the bounded resident column never reaches it.
            RopeDirection::Up => current_height > self.target_z as f32,
            RopeDirection::Down => current_height <= self.target_z as f32,
        };
        if complete {
            set_z(player, self.target_z as f32);
            self.restore_collidable = true;
            return Ok(match self.direction {
                RopeDirection::Up => {
                    // Original finishClimbing sets current to targetGridSquare
                    // and requests the exit action. Undefined leaves ClimbRope
                    // true; it does not invent a transition to idle.
                    player.current_square = Some((self.column.0, self.column.1, self.target_z));
                    RopeStep::FinishedUp(self.exit)
                }
                RopeDirection::Down => {
                    self.climb_rope = false;
                    RopeStep::FinishedDown
                }
            });
        }

        self.update_chance(player, multiplier, climb_time, facts);
        let can_fall_check = *climb_time > self.fall_chance * 10.0;
        // Draw every non-completion tick, even in easy climbing or before
        // the original timer permits the fall to take effect.
        let fall = rand.next_bool(self.fall_chance as i32);
        if can_fall_check {
            self.fall_checks = self.fall_checks.wrapping_add(1);
        }
        self.fell_from_roll = rope_here && can_fall_check && !facts.easy_climbing && fall;
        let fell = !rope_here || self.fell_from_roll;
        if fell {
            self.restore_collidable = true;
            self.climbing = false;
            self.climb_rope = false;
            player.falling = true;
        }
        let pain = rope_strain(
            self.direction,
            player.perk_level("Nimble"),
            player.perk_level("Strength"),
            player.perk_level("Fitness"),
            player.moodles.get_moodle_level(MoodleType::HeavyLoad),
            multiplier,
        );
        add_both_arm_strain(player, pain, muscle_strain_factor)?;
        player.dirty_recalc_grid_stack_time = 2.0;
        Ok(if fell {
            RopeStep::Fell
        } else {
            RopeStep::Climbing
        })
    }

    /// ClimbSheetRopeState.exit / ClimbDownSheetRopeState.exit.
    pub fn exit(&mut self, player: &mut LocalPlayer) {
        self.restore_collidable = true;
        player.ignore_movement = false;
        self.climbing = false;
        self.climb_rope = false;
    }

    fn update_chance(
        &mut self,
        player: &LocalPlayer,
        multiplier: f32,
        climb_time: &mut f32,
        facts: WallClimbInputs,
    ) {
        let chance = climbing_fail_chance(player, facts);
        *climb_time += multiplier;
        self.fall_chance = rope_fall_chance(self.direction, chance, multiplier);
    }

    fn apply_alignment(&self, player: &mut LocalPlayer) {
        let xy = rope_align([player.base.moving.x, player.base.moving.y], self.ideal);
        player.base.moving.x = xy[0];
        player.base.moving.y = xy[1];
        player.next_x = xy[0];
        player.next_y = xy[1];
    }

    fn validate(
        &self,
        player: &LocalPlayer,
        multiplier: f32,
        climb_time: f32,
        facts: WallClimbInputs,
    ) -> Result<(), String> {
        let moving = &player.base.moving;
        if ![
            moving.x,
            moving.y,
            moving.z,
            multiplier,
            climb_time,
            facts.nearby_zombie_penalty,
        ]
        .iter()
        .all(|v| v.is_finite())
            || moving.x.floor() as i32 != self.column.0
            || moving.y.floor() as i32 != self.column.1
            || multiplier < 0.0
            || climb_time < 0.0
            || facts.nearby_zombie_penalty < 0.0
        {
            return Err("invalid local rope column, time or climbing facts".into());
        }
        Ok(())
    }
}

/// zombie.iso.IsoMovingObject.setZ also updates lastZ.
fn set_z(player: &mut LocalPlayer, z: f32) {
    let z = z.clamp(-32.0, 31.0);
    player.base.moving.z = z;
    player.last_z = z;
}

#[cfg(test)]
mod tests {
    use super::super::player_runtime::{BareHandsIdentity, LocalPlayerSpawn};
    use super::super::survivor_desc::SurvivorDesc;
    use super::*;
    use crate::java::Random;
    use crate::zombie::core::skinnedmodel::visual::human_visual::HumanVisual;

    fn player() -> LocalPlayer {
        let mut rand = RandAbstract::new(Random::new(42));
        let mut p = LocalPlayer::new(
            &mut rand,
            LocalPlayerSpawn {
                x: 10,
                y: 20,
                z: 0,
                descriptor: Some(SurvivorDesc::default()),
                last_stand: false,
            },
            &mut 0,
            |r| BareHandsIdentity::create_plain(r, 7, None),
            |_, _| Ok(HumanVisual::default()),
            |_, _| Ok(()),
        )
        .expect("local player fixture");
        p.base.moving.x = 10.5;
        p.base.moving.y = 20.5;
        p.xp.perk_list.clear();
        for moodle in &mut p.moodles.moodles {
            moodle.level = 0;
        }
        p
    }

    fn facts(easy_climbing: bool) -> WallClimbInputs {
        WallClimbInputs {
            easy_climbing,
            nearby_zombie_penalty: 0.0,
            gloves: WallClimbGloves::None,
        }
    }

    #[test]
    fn source_speed_table_includes_strength_three_to_four_jump() {
        assert!((rope_speed_from_strength(0) - 0.02).abs() < 1e-7);
        assert!((rope_speed_from_strength(3) - 0.035).abs() < 1e-7);
        assert_eq!(rope_speed_from_strength(4), 0.08);
        assert_eq!(rope_speed_from_strength(5), 0.08);
        assert!((rope_speed_from_strength(10) - 0.14).abs() < 1e-7);
        assert_eq!(rope_speed_from_strength(-1), rope_speed_from_strength(0));
        assert_eq!(rope_speed_from_strength(11), rope_speed_from_strength(10));
    }

    #[test]
    fn down_speed_ignores_heavy_load_and_uses_max_of_strength_fitness() {
        let mut p = player();
        p.xp.perk_list
            .extend([("Strength".into(), 3), ("Fitness".into(), 7)]);
        p.moodles.moodles[MoodleType::HeavyLoad as usize].level = 4;
        assert!(
            (rope_climb_speed(&p, RopeDirection::Up, WallClimbGloves::None) - 0.035).abs() < 1e-7
        );
        assert!(
            (rope_climb_speed(&p, RopeDirection::Down, WallClimbGloves::None) - 0.105).abs() < 1e-7
        );
    }

    #[test]
    fn direction_alignment_is_quarter_step_with_no_transverse_motion() {
        let p = rope_align(
            [10.5, 20.5],
            rope_ideal_offset(IsoDirections::N).expect("offset"),
        );
        assert!((p[0] - 10.51).abs() < 1e-6);
        assert!((p[1] - 20.4725).abs() < 2e-6);
        assert_eq!(
            rope_ideal_offset(IsoDirections::S).expect("offset"),
            [0.118, 0.5756]
        );
        assert_eq!(
            rope_ideal_offset(IsoDirections::W).expect("offset"),
            [0.4, 0.7]
        );
        assert_eq!(
            rope_ideal_offset(IsoDirections::E).expect("offset"),
            [0.5417, 0.3144]
        );
        assert!(rope_ideal_offset(IsoDirections::NW).is_err());
    }

    #[test]
    fn entering_and_each_incomplete_tick_update_timer_and_roll_even_easy() {
        let mut p = player();
        let mut r = RopeClimb::new(
            (10, 20),
            IsoDirections::N,
            RopeDirection::Up,
            1,
            RopeExit::Fence,
        )
        .expect("rope");
        let mut climb_time = 0.0;
        r.enter(&mut p, 1.0, &mut climb_time, facts(true))
            .expect("enter");
        assert!(r.climbing && r.climb_rope && p.ignore_movement);
        assert_eq!(climb_time, 1.0);
        assert_eq!(r.fall_chance, 100.0);
        let mut rand = RandAbstract::new(Random::new(42));
        assert_eq!(
            r.execute(
                &mut p,
                1.0,
                &mut climb_time,
                facts(true),
                true,
                0,
                1.0,
                &mut rand
            )
            .expect("step"),
            RopeStep::Climbing
        );
        assert_eq!(climb_time, 2.0);
        assert_eq!(rand.id(), 1);
        assert!((p.base.moving.z - 0.002).abs() < 1e-7);
        assert_eq!(p.last_z, p.base.moving.z);
        // Strength=fitness=nimble=0 -> raw .02*1.5*1.25;
        // after arm's 2.5 multiplier, each of six parts is .09375.
        assert!((p.body_damage.body_parts[0].stiffness - 0.09375).abs() < 1e-6);
        assert_eq!(p.dirty_recalc_grid_stack_time, 2.0);
        assert_eq!(
            r.execute(
                &mut p,
                1.0,
                &mut climb_time,
                facts(true),
                false,
                0,
                1.0,
                &mut rand
            )
            .expect("step"),
            RopeStep::Fell
        );
        assert_eq!(rand.id(), 2);
        assert!(!r.climbing && !r.climb_rope && r.restore_collidable && p.falling);
        assert!(!r.fell_from_roll);
        r.exit(&mut p);
        assert!(!p.ignore_movement);
    }

    #[test]
    fn up_and_down_completion_are_asymmetric_and_skip_draws_and_strain() {
        let mut p = player();
        let mut rand = RandAbstract::new(Random::new(42));
        let mut time = 0.0;
        let mut up = RopeClimb::new(
            (10, 20),
            IsoDirections::E,
            RopeDirection::Up,
            1,
            RopeExit::OpenWindow,
        )
        .expect("rope");
        up.enter(&mut p, 1.0, &mut time, facts(false))
            .expect("enter");
        p.base.moving.z = 1.0;
        assert_eq!(
            up.execute(
                &mut p,
                0.0,
                &mut time,
                facts(false),
                true,
                0,
                1.0,
                &mut rand
            )
            .expect("step"),
            RopeStep::Climbing
        );
        assert_eq!(rand.id(), 1);
        assert_eq!(
            up.execute(
                &mut p,
                1.0,
                &mut time,
                facts(false),
                true,
                0,
                1.0,
                &mut rand
            )
            .expect("step"),
            RopeStep::FinishedUp(RopeExit::OpenWindow)
        );
        assert_eq!(rand.id(), 1);
        assert_eq!(p.base.moving.z, 1.0);
        assert_eq!(p.current_square, Some((10, 20, 1)));
        assert!(up.climb_rope && up.climbing && up.restore_collidable);
        up.exit(&mut p);
        let mut down = RopeClimb::new(
            (10, 20),
            IsoDirections::E,
            RopeDirection::Down,
            0,
            RopeExit::Undefined,
        )
        .expect("rope");
        down.enter(&mut p, 1.0, &mut time, facts(false))
            .expect("enter");
        assert_eq!(time, 2.0);
        p.base.moving.z = 0.001;
        assert_eq!(
            down.execute(
                &mut p,
                1.0,
                &mut time,
                facts(false),
                true,
                0,
                1.0,
                &mut rand
            )
            .expect("step"),
            RopeStep::FinishedDown
        );
        assert_eq!(rand.id(), 1);
        assert_eq!(time, 2.0);
        assert_eq!(p.base.moving.z, 0.0);
        assert!(!down.climb_rope && down.restore_collidable);
    }

    #[test]
    fn random_fall_threshold_uses_strict_time_and_integer_multiplier() {
        assert_eq!(rope_fall_chance(RopeDirection::Up, 2, 0.8), 300.0);
        assert_eq!(rope_fall_chance(RopeDirection::Down, 2, 2.9), 450.0);
        assert!((rope_strain(RopeDirection::Down, 0, 0, 0, 0, 0.8) - 0.0084).abs() < 1e-7);
    }
}
