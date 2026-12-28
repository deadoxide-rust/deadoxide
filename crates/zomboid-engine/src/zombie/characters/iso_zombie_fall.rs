//! The AI states of a zombie that was knocked down: `ZombieFallDownState`, `ZombieOnGroundState` and
//! `ZombieGetUpState`, and the animation events they and `IsoGameCharacter` handle (`FallOnFront`, `SetOnFloor`,
//! `SetKnockedDown`, `IsAlmostUp`).
//!
//! `ZombieOnGroundState.execute` also converts a zombie that is to become a crawler (`setCrawler(true)`,
//! `setCanWalk(false)`, `setReanimate(true)`) once nobody stands on it.
//!
//! NOT PORTED (UNKNOWN, each an `Err`): a reanimated-for-grapple zombie, and the previous AI states
//! of `ZombieGetUpState` other than the ones a hit leads from.
use super::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use super::iso_zombie_sp::SpRead;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// The forward direction of the player stand-in (it faces west).
const WIELDER_FORWARD: (f32, f32) = (-1.0, 0.0);

/// The bone world positions `Model.boneToWorldCoords` gives: the headless animation player never poses its bones
/// (`IsoGameCharacter.updateAnimPlayer` sets `updateBones = false`, so `AnimationPlayer.updateInternal` only does
/// `updateAnimation_NonVisualOnly` and `modelTransforms` stay identity), so every bone's `m03/m13/m23` is 0 and
/// `vectorToWorldCoords` leaves the character's own position.
///
/// zombie.ai.states.ZombieOnGroundState.isCharacterStandingOnOther(standing, prone): the spine (0.32), the left and right
/// calf (0.18) and the head (0.28) are tested in turn by `DoCollisionBoneCheck`; with every bone at the prone zombie's
/// own position they differ only in the length.
fn is_character_standing_on_other(
    standing: &super::iso_zombie_sp::PlayerStandIn,
    bone_x: f32,
    bone_y: f32,
) -> bool {
    [0.32f32, 0.18, 0.18, 0.28]
        .iter()
        .any(|&len| do_collision_bone_check(standing, bone_x, bone_y, len))
}

/// zombie.ai.states.ZombieOnGroundState.DoCollisionBoneCheck: `x / 10.0F` for x in 1..=10, the standing character's
/// position moved by its forward direction * 0.3F * delta, the horizontal distance to the bone under `tempoLengthTest`.
fn do_collision_bone_check(
    standing: &super::iso_zombie_sp::PlayerStandIn,
    bone_x: f32,
    bone_y: f32,
    test: f32,
) -> bool {
    for x in 1..=10 {
        let delta = x as f32 / 10.0f32;
        let tx = standing.x + WIELDER_FORWARD.0 * 0.3f32 * delta;
        let ty = standing.y + WIELDER_FORWARD.1 * 0.3f32 * delta;
        let vx = bone_x - tx;
        let vy = bone_y - ty;
        let len_sq = vx * vx + vy * vy + 0.0f32 * 0.0f32;
        if (f64::from(len_sq).sqrt() as f32) < test {
            return true;
        }
    }
    false
}

impl IsoZombie {
    /// zombie.characters.IsoZombie.isProne. KnockedDown by itself is
    /// not prone.
    pub fn is_prone(&self) -> bool {
        self.on_floor
            || self.crawling
            || self.current_state == Some(ZombieState::EatBody)
            || self.current_state == Some(ZombieState::FakeDead)
            || self.current_state == Some(ZombieState::OnGround)
            || self.sp.sit_against_wall
    }

    /// Model.boneToWorldCoords / CombatManager.getPointAlongBoneXAxis.
    /// Sample the already completed live animation, not a second pose update.
    pub fn live_bone_world(&self, name: &str, offset_x: f32) -> Option<[f32; 3]> {
        let player = self.sp.anim_player.as_ref()?;
        let m = player.standard_bone_transform(name)?;
        let x = -(m.m03 + m.m00 * offset_x);
        let y = m.m13 + m.m10 * offset_x;
        let z = m.m23 + m.m20 * offset_x;
        let (sin, cos) = f64::from(player.get_rendered_angle()).sin_cos();
        let rx = (f64::from(x) * cos - f64::from(z) * sin) as f32;
        let rz = (f64::from(x) * sin + f64::from(z) * cos) as f32;
        let p = &self.character.moving;
        Some([p.x + rx * 1.5, p.y + rz * 1.5, p.z + y * 0.61237234])
    }

    /// IsoGameCharacter.isBeingSteppedOn for the single-player zombie: `false` unless it lies on the floor; then each
    /// character of the 3x3 squares around it that is not on the floor (the player stand-in, when its square is one of
    /// them) is tested by `ZombieOnGroundState.isCharacterStandingOnOther`.
    pub(crate) fn is_being_stepped_on(&self, rd: &SpRead) -> Result<bool, String> {
        if !self.on_floor {
            return Ok(false);
        }
        let p = &rd.world.player;
        let m = &self.character.moving;
        let (zx, zy, zz) = (
            pz_math::fastfloor(m.x),
            pz_math::fastfloor(m.y),
            pz_math::fastfloor(m.z),
        );
        // the squares `getGridSquare(floor(x) + dx, floor(y) + dy, floor(z))`, whose moving objects hold the player
        let in_reach = pz_math::fastfloor(p.z) == zz
            && (pz_math::fastfloor(p.x) - zx).abs() <= 1
            && (pz_math::fastfloor(p.y) - zy).abs() <= 1;
        if !in_reach {
            return Ok(false);
        }
        if let Some(forward) = self.sp.live_player_forward {
            // ZombieOnGroundState.isCharacterStandingOnOther uses these
            // four actual bones and the standing character's current facing.
            for (name, radius) in [
                ("Bip01_Spine", 0.32f32),
                ("Bip01_L_Calf", 0.18),
                ("Bip01_R_Calf", 0.18),
                ("Bip01_Head", 0.28),
            ] {
                let Some(b) = self.live_bone_world(name, 0.0) else {
                    continue;
                };
                for step in 1..=10 {
                    let delta = step as f32 / 10.0;
                    let dx = b[0] - (p.x + forward[0] * 0.3 * delta);
                    let dy = b[1] - (p.y + forward[1] * 0.3 * delta);
                    if dx * dx + dy * dy < radius * radius {
                        return Ok(true);
                    }
                }
            }
            return Ok(false);
        }
        Ok(is_character_standing_on_other(p, m.x, m.y))
    }

    /// zombie.ai.states.ZombieFallDownState.enter
    pub(crate) fn fall_down_enter(&mut self, world: &mut ZombieWorld) {
        self.sp.block_turning = true;
        self.sp.stagger_back = false;
        // `ownerZombie.isAlive()`
        if !self.is_dead() {
            self.sp.hit_reaction = String::new();
        }
        self.set_eat_body_target(&mut world.rand, None, false);
        self.sp.sit_against_wall = false;
    }

    /// zombie.ai.states.ZombieFallDownState.exit
    pub(crate) fn fall_down_exit(&mut self) {
        self.sp.block_turning = false;
        self.on_floor = true;
    }

    /// zombie.ai.states.ZombieOnGroundState.enter
    pub(crate) fn on_ground_enter(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        // setCollidable(false): `IsoZombie.updateInternal` sets it back to true before anything reads it
        if self.is_dead() {
            // `!isDead()` guards `setOnFloor(true)` and the whole branch: `die()` (the corpse)
            return self.die(world, rd);
        }
        self.on_floor = true;
        if self.is_fake_dead(world.lore.disable_fake_dead, rd) {
            return self.die(world, rd);
        }
        self.sp.stagger_back = false;
        self.sp.knocked_down = false;
        self.sp.hit_reaction = String::new();
        self.set_eat_body_target(&mut world.rand, None, false);
        self.sp.sit_against_wall = false;
        if !self.sp.become_crawler {
            // "Tutorial" game mode is not the mode: startReanimateTimer
            start_reanimate_timer(self, &mut world.rand);
            self.sp.notes.state = crate::zombie::audio::zombie_sounds::ZombieState::Idle;
        }
        Ok(())
    }

    /// zombie.ai.states.ZombieOnGroundState.execute
    pub(crate) fn on_ground_execute(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        if self.is_dead() || self.is_fake_dead(world.lore.disable_fake_dead, rd) {
            if self.is_ragdoll_simulation_active(rd) {
                return Ok(());
            }
            return self.die(world, rd);
        }
        if self.sp.dragged.is_some() && self.held_by().is_none() {
            let height = self.height_above_floor(rd);
            if height > 0.0 {
                self.set_z(self.character.moving.z - height);
                self.sp.current = self.find_current_grid_square(rd);
            }
            return self.die(world, rd);
        }
        if self.sp.become_crawler {
            if !self.is_being_stepped_on(rd)? && !self.is_under_vehicle(rd) {
                self.crawling = true;
                self.sp.can_walk = false;
                self.sp.reanimate = true;
                // `!isInvulnerable()` (the zombie is not)
                self.sp.become_crawler = false;
            }
            return Ok(());
        }
        if let Some(p) = self.sp.anim_player.as_mut() {
            p.target_angle = p.angle;
        }
        self.sp.reanimate_timer -= world.thirty_fps_multiplier();
        if self.sp.reanimate_timer <= 2.0 {
            // getReanimatedPlayer() is null
            if self.is_being_stepped_on(rd)? {
                start_reanimate_timer(self, &mut world.rand);
            }
            // `!isLocal() && ...`: the zombie is local
        }
        Ok(())
    }

    /// zombie.ai.states.ZombieGetUpState.enter: remembers the previous AI state, `setOnFloor(true)`.
    pub(crate) fn get_up_enter(&mut self) -> Result<(), String> {
        self.sp.notes.state = crate::zombie::audio::zombie_sounds::ZombieState::GettingUp;
        let previous = self.sp.previous_state;
        match previous {
            Some(
                ZombieState::OnGround
                | ZombieState::FallDown
                | ZombieState::Sitting
                | ZombieState::EatBody
                | ZombieState::RagdollOnGround,
            )
            | None => {}
            Some(other) => {
                return Err(format!(
                    "ZombieGetUpState: getting up from {} is not ported",
                    other.name()
                ))
            }
        }
        self.sp.get_up_prev_state = previous;
        self.on_floor = true;
        Ok(())
    }

    /// zombie.ai.states.ZombieGetUpState.exit
    pub(crate) fn get_up_exit(&mut self) {
        // setCollidable(true)
        self.sp.plain.clear_variable("SprinterTripped");
        self.sp.plain.clear_variable("ShouldStandUp");
        if self.sp.hit_reaction.is_empty() {
            self.sp.sit_against_wall = false;
        }
        self.sp.knocked_down = false;
        self.allow_repath_delay = 0.0;
        // PREV_STATE PathFind / WalkToward: refused on entry
    }
}

/// zombie.ai.states.ZombieOnGroundState.startReanimateTimer: `Rand.Next(60) + 30`
pub(super) fn start_reanimate_timer(
    z: &mut IsoZombie,
    rand: &mut RandAbstract<crate::java::Random>,
) {
    z.sp.reanimate_timer = (rand.next(60) + 30) as f32;
}
