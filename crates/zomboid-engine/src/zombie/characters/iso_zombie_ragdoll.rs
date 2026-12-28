//! The zombie's ragdoll: what zombie.characters.IsoGameCharacter and zombie.core.skinnedmodel.animation.AnimationPlayer
//! do with the RagdollController of a zombie of the single-player game, and zombie.ai.states.ZombieRagdollOnGroundState.
//! The body in the physics world is `core/physics/ragdoll_controller.rs`.
#![allow(clippy::neg_cmp_op_on_partial_ord)] // NaN answers as in the original
use super::iso_zombie::{IsoZombie, ZombieAnim, ZombieWorld};
use super::iso_zombie_fall::start_reanimate_timer;
use super::iso_zombie_sp::SpRead;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::physics::ballistics::{BallisticsTarget, TargetPose};
use crate::zombie::core::physics::ragdoll_builder::skeleton_bones;
use crate::zombie::core::physics::ragdoll_controller::{RagdollCharacter, RagdollController};
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::pathfind::collide_with_obstacles::resolve_collision_radius;

/// Core.optionMaxActiveRagdolls
const MAX_ACTIVE_RAGDOLLS: i32 = 20;

/// The vehicle a ragdoll touched last (`RagdollStateData.lastCollidedVehicle`), as of the vehicles' last update
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RagdollContact {
    /// BaseVehicle.isCollided
    pub collided: bool,
    /// getX, getY, getZ
    pub at: [f32; 3],
}

impl IsoZombie {
    /// zombie.characters.IsoGameCharacter.canRagdoll. `wornClothingCanRagdoll` stays true: a zombie's clothes are its
    /// visuals until it dies, never worn items. A headless scenario has no physics and answers as if it had; a played
    /// world without physics answers as with the option `usePhysicsHitReaction` off.
    pub(crate) fn can_ragdoll(&self, rd: &SpRead) -> bool {
        match &rd.world.ragdolls {
            None if self.path.live_enabled => return false,
            None => {}
            Some(p) if !p.works() => return false,
            Some(p)
                if self.sp.ragdoll.is_none()
                    && p.number_of_active_simulations.get() >= MAX_ACTIVE_RAGDOLLS =>
            {
                return false;
            }
            Some(_) => {}
        }
        self.can_current_state_ragdoll()
    }

    /// zombie.characters.IsoGameCharacter.isRagdoll
    pub fn is_ragdoll(&self) -> bool {
        let controller = self.sp.ragdoll.as_ref();
        controller.is_some_and(RagdollController::is_initialized)
    }

    /// zombie.characters.IsoGameCharacter.isRagdollSimulationActive
    pub fn is_ragdoll_simulation_active(&self, rd: &SpRead) -> bool {
        let controller = self.sp.ragdoll.as_ref();
        controller.is_some_and(RagdollController::is_simulation_active) && self.can_ragdoll(rd)
    }

    /// zombie.characters.IsoGameCharacter.isUpright
    pub(crate) fn is_upright(&self, rd: &SpRead) -> bool {
        let controller = self.sp.ragdoll.as_ref();
        self.can_ragdoll(rd) && controller.is_some_and(RagdollController::is_upright)
    }

    /// zombie.characters.IsoGameCharacter.isOnBack
    pub(crate) fn is_on_back(&self) -> bool {
        let controller = self.sp.ragdoll.as_ref();
        controller.is_some_and(RagdollController::is_on_back)
    }

    /// zombie.characters.IsoGameCharacter.releaseRagdollController, with the character's part of
    /// RagdollController.reset
    pub fn release_ragdoll_controller(&mut self) {
        if self.sp.ragdoll.take().is_some() {
            self.sp.ragdoll_fall = false;
            self.sp.use_physic_hit_reaction = false;
        }
        if let Some(p) = self.sp.anim_player.as_mut() {
            p.ragdoll_animation_weight = 0.0;
        }
    }

    /// How BallisticsTarget reads the zombie; None without its bones
    fn target_pose<'a>(
        &'a self,
        skeleton: &'a [Option<usize>; crate::native::bullet_bridge::RAGDOLL_BONES],
    ) -> Option<TargetPose<'a>> {
        let m = &self.character.moving;
        Some(TargetPose {
            position: [m.x, m.y, m.z],
            direction_angle: self.direction_angle(),
            anim_angle: self.sp.anim_player.as_ref()?.angle,
            bones: self.live_visual_pose()?,
            skeleton,
        })
    }

    fn target_skeleton(
        world: &ZombieWorld,
    ) -> [Option<usize>; crate::native::bullet_bridge::RAGDOLL_BONES] {
        let clips = world.anim_assets.as_ref().map(|a| &a.clips);
        let skin = clips.and_then(|c| c.skinning_data());
        skin.map_or([None; crate::native::bullet_bridge::RAGDOLL_BONES], |s| {
            skeleton_bones(s)
        })
    }

    /// `ensureExistsBallisticsTarget(target).add()` (CombatManager.processInstantExplosion, processBallisticsTargets)
    pub fn add_ballistics_target(&mut self, world: &ZombieWorld, rd: &SpRead) {
        let Some(physics) = rd.world.ragdolls.clone() else {
            return;
        };
        let mut target = match self.sp.ballistics_target.take() {
            Some(t) => t,
            None => BallisticsTarget::alloc(physics, rd.world.zombie_object_id),
        };
        let skeleton = Self::target_skeleton(world);
        if let Some(mut pose) = self.target_pose(&skeleton) {
            if let Some(c) = &self.sp.ragdoll {
                pose.position = c.pelvis_position();
            }
            target.add(&pose);
        }
        self.sp.ballistics_target = Some(target);
    }

    /// zombie.characters.IsoGameCharacter.updateBallisticsTarget
    pub(crate) fn update_ballistics_target(&mut self, world: &ZombieWorld) {
        let Some(mut target) = self.sp.ballistics_target.take() else {
            return;
        };
        let skeleton = Self::target_skeleton(world);
        let processed = self.sp.combat_damage.is_none();
        if !target.update(self.target_pose(&skeleton).as_ref(), processed) {
            self.sp.ballistics_target = Some(target);
        }
    }

    /// The bones of the corpse: `diedBoneTransforms` of zombie.iso.objects.IsoDeadBody(died), after
    /// IsoGameCharacter.canUseCurrentPoseForCorpse
    pub(crate) fn died_bone_transforms(&self) -> Vec<(i32, [f32; 10])> {
        let player = self.sp.anim_player.as_ref();
        let ready =
            player.filter(|p| self.sp.ragdoll_fall && !p.is_bone_transforms_need_first_frame());
        let Some(pose) = ready.and_then(|p| p.standard_pose()) else {
            return Vec::new();
        };
        let bone = |(i, b): (
            usize,
            &crate::zombie::core::skinnedmodel::animation::pose::BonePose,
        )| {
            let (p, q, s) = (b.position, b.rotation, b.scale);
            (i as i32, [p.x, p.y, p.z, q.x, q.y, q.z, q.w, s.x, s.y, s.z])
        };
        pose.local_prs.iter().enumerate().map(bone).collect()
    }

    /// zombie.characters.IsoGameCharacter.slideAwayFromWalls(radius, instant, true)
    pub(crate) fn slide_away_from_walls(
        &mut self,
        rd: &SpRead,
        radius: f32,
        instant: bool,
    ) -> Result<(), String> {
        let m = &self.character.moving;
        let from = (m.x, m.y, m.z);
        let stairs = self.move_current(rd).is_some_and(|q| q.has_stairs());
        let vehicles = &rd.world.vehicles;
        // shortcut: `move` is left by whoever stepped last in the original; this zombie's own step stands for it, and
        // it only matters at the very corner of an obstacle
        let mut mv = Vector2::new(self.sp.next_x - m.x, self.sp.next_y - m.y);
        mv.normalize();
        let poly = resolve_collision_radius(rd.squares, vehicles, from, stairs, radius, &mv);
        // resolveCollisionWithNeighboringSquares starts over from the next position when it tests anything, and leaves
        // the polygons' answer alone otherwise
        let to = match self.test_neighboring_squares(rd, radius)? {
            Some((collided, to)) => (collided || poly.is_some()).then_some(to),
            None => poly,
        };
        if let Some((x, y)) = to {
            self.slide_away_to_collision_pos(x, y, instant);
        }
        Ok(())
    }

    /// Whether AnimationPlayer.updateRagdoll and postUpdateRagdoll go on; else they release the controller.
    fn has_active_ragdoll_track(anim: &ZombieAnim) -> bool {
        anim.animator.contains_any_ragdoll_tracks()
            && anim.animator.get_active_ragdoll_track().is_some()
    }

    /// zombie.core.skinnedmodel.animation.AnimationPlayer.updateRagdoll of a zombie whose bones are updated
    pub(crate) fn update_ragdoll(
        &mut self,
        anim: &mut ZombieAnim,
        world: &ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        if !self.can_ragdoll(rd) || !Self::has_active_ragdoll_track(anim) {
            self.release_ragdoll_controller();
            return Ok(());
        }
        // getOrCreateRagdollController
        if self.sp.ragdoll.is_none() {
            let Some(physics) = rd.world.ragdolls.clone() else {
                return Ok(());
            };
            let assets = world.anim_assets.as_ref();
            let skin = assets.and_then(|a| a.clips.skinning_data());
            let skin = skin.ok_or("AnimationPlayer.initRagdollController: no skeleton")?;
            let clip = anim.animator.ragdoll_clip().cloned();
            let clip = clip.ok_or("AnimationPlayer.initRagdollController: no ragdoll clip")?;
            let id = rd.world.zombie_object_id;
            // IsoGameCharacter.onRagdollSimulationStarted
            self.slide_away_from_walls(rd, 0.5, true)?;
            self.sp.ragdoll = Some(RagdollController::alloc(physics, id, clip, skin));
        }
        self.update_ragdoll_internal(anim, world, rd)
    }

    /// AnimationPlayer.updateRagdollInternal. `initRagdollTransforms(boneTransforms, true)` of the controller's first
    /// frame does nothing in the original (`!bForce && track.isRagdollFirstFrame()`).
    fn update_ragdoll_internal(
        &mut self,
        anim: &mut ZombieAnim,
        world: &ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let Some(player) = self.sp.anim_player.as_mut() else {
            return Ok(());
        };
        if player.is_bone_transforms_need_first_frame() {
            return Ok(());
        }
        if let Some(pose) = player.standard_pose() {
            anim.animator.init_ragdoll_transforms(&pose.local_prs);
        }
        // updateTotalRagdollWeight
        let tracks = anim.animator.tracks();
        let is_ragdoll = |id: u32| tracks.iter().any(|t| t.id == id && t.is_ragdoll());
        let (mut weight, mut remaining) = (0.0f32, 1.0f32);
        for &(id, blend) in player.live_ragdoll_entries.iter().rev() {
            if !(remaining > 0.0) {
                break;
            }
            if is_ragdoll(id) {
                weight = pz_math::clamp(weight + blend, 0.0, 1.0);
            }
            remaining -= blend;
        }
        player.ragdoll_animation_weight = weight;
        // isSimulationDirectionCalculated && isFullyRagdolling
        let fully = self.is_ragdoll() && self.is_fully_ragdolling();
        if fully
            && self
                .sp
                .ragdoll
                .as_ref()
                .is_some_and(|c| c.state.is_calculated)
        {
            self.deferred_movement_from_ragdoll(anim, world, rd)?;
        }
        let m = &self.character.moving;
        let (position, anim_angle) = ([m.x, m.y, m.z], self.anim_angle_radians());
        if let (Some(c), Some(player)) = (self.sp.ragdoll.as_mut(), self.sp.anim_player.as_ref()) {
            let chr = RagdollCharacter {
                position,
                anim_angle,
                player,
            };
            if c.update(&chr, self.sp.combat_damage.as_ref()) {
                self.sp.combat_damage = None;
                self.sp.hit_reaction = String::new();
            }
        }
        Ok(())
    }

    /// AnimationPlayer.isFullyRagdolling
    fn is_fully_ragdolling(&self) -> bool {
        let controller = self.sp.ragdoll.as_ref();
        let weight = self.sp.anim_player.as_ref();
        controller.is_some_and(|c| c.is_initialized() && c.is_simulation_active())
            && weight.is_some_and(|p| p.ragdoll_animation_weight > 0.9)
    }

    /// AnimationPlayer.calculateDeferredMovementFromRagdolls, then IsoGameCharacter.doDeferredMovementFromRagdoll: the
    /// zombie follows its body.
    fn deferred_movement_from_ragdoll(
        &mut self,
        anim: &ZombieAnim,
        world: &ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let (Some(c), Some(player)) = (self.sp.ragdoll.as_ref(), self.sp.anim_player.as_mut())
        else {
            return Ok(());
        };
        let (mut ragdoll_weight, mut remaining) = (0.0f32, 1.0f32);
        for &(id, blend) in player.live_ragdoll_entries.iter().rev() {
            if remaining <= 0.001 {
                break;
            }
            let track = anim.animator.tracks().iter().find(|t| t.id == id);
            let Some(track) = track.filter(|t| !t.is_finished()) else {
                continue;
            };
            let bone_weight = track.get_deferred_bone_weight()?;
            if bone_weight <= 0.001 {
                continue;
            }
            let raw = blend * bone_weight;
            if raw <= 0.001 {
                continue;
            }
            let anim_weight = pz_math::clamp(raw, 0.0, remaining);
            remaining = f32::max(0.0, remaining - raw);
            if track.is_ragdoll() {
                ragdoll_weight += anim_weight;
            }
        }
        let ragdoll_weight = pz_math::clamp(ragdoll_weight, 0.0, 1.0) * 0.5;
        let weight = pz_math::clamp(ragdoll_weight * world.multiplier, 0.0, 1.0);
        let to = c.desired_character_position();
        let m = &self.character.moving;
        let dx = (to[0] - m.x) * weight;
        let dy = (to[1] - m.y) * weight;
        let dz = (to[2] - m.z) * weight;
        let angle = c.state.simulation_direction.get_direction();
        player.target_angle = pz_math::lerp_angle(player.target_angle, angle, weight);
        player.set_angle_to_target();
        if anim.animation_updating_this_frame {
            self.move_unmodded(dx, dy, rd);
            let (x, y, z) = (self.sp.next_x, self.sp.next_y, self.character.moving.z);
            self.set_x(x);
            self.set_y(y);
            self.set_z(z + dz);
        }
        Ok(())
    }

    /// AnimationPlayer.postUpdateRagdoll, after the pose of the frame
    pub(crate) fn post_update_ragdoll(
        &mut self,
        anim: &ZombieAnim,
        world: &ZombieWorld,
        delta_t: f32,
    ) {
        if !Self::has_active_ragdoll_track(anim) {
            self.release_ragdoll_controller();
            return;
        }
        let m = &self.character.moving;
        let (position, anim_angle) = ([m.x, m.y, m.z], self.anim_angle_radians());
        let fully = self.is_fully_ragdolling();
        let front = self.sp.fall_on_front;
        let (Some(c), Some(player)) = (self.sp.ragdoll.as_mut(), self.sp.anim_player.as_ref())
        else {
            return;
        };
        let chr = RagdollCharacter {
            position,
            anim_angle,
            player,
        };
        if let Some(fall) = c.post_update(&chr, delta_t, world.time_delta(), fully, front) {
            self.on_floor = fall.on_floor;
            self.sp.fall_on_front = fall.fall_on_front;
            self.sp.ragdoll_fall = true;
        }
    }

    /// The `isRagdoll()` part of zombie.characters.IsoZombie.updateInternal: RagdollController.vehicleCollision
    pub(crate) fn update_ragdoll_vehicle_collision(&mut self) {
        let contact = self.sp.ragdoll_contact;
        let m = &self.character.moving;
        let Some(c) = self.sp.ragdoll.as_mut().filter(|c| c.is_initialized()) else {
            return;
        };
        // BaseVehicle.testTouchingVehicle
        let touching = contact.map(|v| {
            !((v.at[0] - m.x).abs() < 0.01)
                && !((v.at[1] - m.y).abs() < 0.01)
                && !(c.pelvis_position()[2] < v.at[2] + 0.25)
        });
        c.vehicle_collision(contact.map(|v| v.collided), touching);
    }

    /// zombie.ai.states.ZombieRagdollOnGroundState.enter
    pub(crate) fn ragdoll_on_ground_enter(&mut self, world: &mut ZombieWorld, rd: &SpRead) {
        if !self.is_dead()
            && !self.is_fake_dead(world.lore.disable_fake_dead, rd)
            && !self.sp.become_crawler
        {
            start_reanimate_timer(self, &mut world.rand);
            self.sp.notes.state = crate::zombie::audio::zombie_sounds::ZombieState::Idle;
        }
    }

    /// zombie.ai.states.ZombieRagdollOnGroundState.execute
    pub(crate) fn ragdoll_on_ground_execute(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        if !self.is_dead()
            && !self.is_fake_dead(world.lore.disable_fake_dead, rd)
            && !self.sp.become_crawler
        {
            self.sp.reanimate_timer -= world.thirty_fps_multiplier();
            if self.sp.reanimate_timer <= 2.0 && self.is_being_stepped_on(rd)? {
                start_reanimate_timer(self, &mut world.rand);
            }
        }
        Ok(())
    }
}
