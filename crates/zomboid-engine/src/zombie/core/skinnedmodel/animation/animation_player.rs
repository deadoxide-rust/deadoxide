//! zombie.core.skinnedmodel.animation.AnimationPlayer, the body-angle part: `setTargetDirection`, `DoAngles`
//! (`interpolateBodyAngle`, `interpolateBodyTwist`, `interpolateShoulderTwist`) and the fields they keep. The bone
//! transforms of the standard animation path are exposed through SkeletonPose. Human twist/reparent
//! stages are opt-in; shared parent-player poses remain unported (the ragdoll controller is the zombie's own:
//! `iso_zombie_ragdoll`). The deferred (root) movement the tracks
//! produce is accumulated here (`calculateDeferredMovement`, in `AdvancedAnimator`, fills the fields).
use super::{
    animation_clips::AnimationClips,
    animation_track::AnimationTrack,
    pose::{BonePose, SkeletonPose},
};
use crate::org::lwjgl::util::vector::matrix4f::Matrix4f;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::skinnedmodel::model::skinning_data::SkinningData;
use crate::zombie::iso::vector2::Vector2;
use std::sync::Arc;

#[path = "pose_adjustments.rs"]
pub mod pose_adjustments;
use pose_adjustments::PoseAdjustments;

const PI: f32 = std::f64::consts::PI as f32;

/// zombie.iso.Vector2.getDirection(x, y): `PZMath.wrap((float) Math.atan2(y, x), -PI, PI)`.
pub fn vector2_get_direction(x: f32, y: f32) -> f32 {
    let angle = crate::java_fdlibm::atan2(f64::from(y), f64::from(x)) as f32;
    pz_math::wrap(angle, -PI, PI)
}

/// AnimationPlayer angle and optional standard visual pose state (field initialisers: `maxTwistAngle = degToRad(70)`,
/// `shoulderTwistWeight = 1`, `angleStepDelta = angleTwistDelta = 1`).
#[derive(Clone, Debug)]
pub struct AnimationPlayer {
    pub angle: f32,
    pub target_angle: f32,
    pub twist_angle: f32,
    pub shoulder_twist_angle: f32,
    pub shoulder_twist_weight: f32,
    pub target_twist_angle: f32,
    pub max_twist_angle: f32,
    pub excess_twist: f32,
    pub angle_step_delta: f32,
    pub angle_twist_delta: f32,
    target_dir: Vector2,
    /// `deferredRotationWeight` and `deferredAngleDelta` of the last `calculateDeferredMovement`
    pub deferred_rotation_weight: f32,
    pub deferred_angle_delta: f32,
    /// `deferredMovementAccum`: the movement not yet taken by `getDeferredMovement(result, true)`
    pub deferred_movement_accum: Vector2,
    /// `deferredMovement`: the accumulated movement as of the last calculation
    pub deferred_movement: Vector2,
    pub character_allows_twist: bool,
    standard_pose: Option<StandardPoseState>,
    /// AnimatorsBoneTransform.previousTransform of each bone, and their timeDelta
    previous_local: Vec<BonePose>,
    bone_transforms_time_delta: f32,
    /// liveAnimationTrackEntries of the last calculation, while one of them is a ragdoll track: the track's id and the
    /// weight, the topmost last
    pub live_ragdoll_entries: Vec<(u32, f32)>,
    /// `ragdollAnimationWeight`
    pub ragdoll_animation_weight: f32,
    counter_rotation_bone: Option<String>,
    pose_adjustments: Option<PoseAdjustments>,
}

/// Java initSkinningData resets boneTransformsNeedFirstFrame on a change of skeleton
/// identity (not merely bone count). Keep an owned immutable handle to make this test safe.
#[derive(Clone, Debug)]
struct StandardPoseState {
    skinning: Arc<SkinningData>,
    pose: SkeletonPose,
    need_first_frame: bool,
}

impl Default for AnimationPlayer {
    fn default() -> Self {
        AnimationPlayer {
            angle: 0.0,
            target_angle: 0.0,
            twist_angle: 0.0,
            shoulder_twist_angle: 0.0,
            shoulder_twist_weight: 1.0,
            target_twist_angle: 0.0,
            max_twist_angle: pz_math::deg_to_rad(70.0),
            excess_twist: 0.0,
            angle_step_delta: 1.0,
            angle_twist_delta: 1.0,
            target_dir: Vector2::default(),
            deferred_rotation_weight: 0.0,
            deferred_angle_delta: 0.0,
            deferred_movement_accum: Vector2::default(),
            deferred_movement: Vector2::default(),
            character_allows_twist: false,
            standard_pose: None,
            previous_local: Vec::new(),
            bone_transforms_time_delta: -1.0,
            live_ragdoll_entries: Vec::new(),
            ragdoll_animation_weight: 0.0,
            counter_rotation_bone: None,
            pose_adjustments: None,
        }
    }
}

impl AnimationPlayer {
    /// Visual part of Java updateAnimation_StandardAnimation, limited to
    /// updateMultiTrackBoneTransforms -> updateModelTransforms. Tracks must already have
    /// advanced via AnimationTrack.update_keyframes / AdvancedAnimator.update_animation_player,
    /// including their deferred counters, and their clips must have been imported against
    /// this same skeleton. This does not advance time, dispatch events or mutate
    /// the angle/root-motion state. If player adjustments are enabled, call after
    /// DoAngles and deferred movement calculation so twist sees the updated angle.
    ///
    /// On success the resulting pose is retained for subsequent partial-weight blends.
    /// A new skeleton identity starts fresh even if it has the same number of bones.
    /// Its track list must be replaced by the caller, as it is owned by AdvancedAnimator.
    /// An error (including unsupported tracks) leaves the last successful pose intact.
    pub fn update_standard_pose(
        &mut self,
        skinning: &Arc<SkinningData>,
        tracks: &[AnimationTrack],
        interpolate: bool,
    ) -> Result<&SkeletonPose, String> {
        let previous = self
            .standard_pose
            .as_ref()
            .filter(|s| Arc::ptr_eq(&s.skinning, skinning));
        let previous_pose = previous.filter(|s| !s.need_first_frame).map(|s| &s.pose);
        let counter = self
            .counter_rotation_bone
            .as_ref()
            .and_then(|name| skinning.bone_indices.get(name))
            .map(|&i| i as usize);
        let pose = if let Some(adjustments) = &self.pose_adjustments {
            pose_adjustments::sample_adjusted_pose(
                skinning,
                tracks,
                previous_pose,
                interpolate,
                counter,
                adjustments,
                self.character_allows_twist,
                self.shoulder_twist_angle,
                self.shoulder_twist_weight,
            )?
        } else {
            SkeletonPose::sample_bound_pose(skinning, tracks, previous_pose, interpolate, counter)?
        };
        // LiveAnimationTrackEntries includes weights equal to .001; the Java player only
        // clears boneTransformsNeedFirstFrame when at least one live entry exists.
        let has_live_entry = tracks.iter().any(|t| {
            t.get_blend_weight() >= 0.001
                && (0..16).contains(&t.layer_depth)
                && (t.layer_depth == 0 || !t.is_finished())
        });
        let need_first_frame = previous_pose.is_none() && !has_live_entry;
        // AnimatorsBoneTransform.nextFrame
        self.previous_local = match self.standard_pose.take() {
            Some(s) if Arc::ptr_eq(&s.skinning, skinning) => s.pose.local_prs,
            _ => vec![BonePose::default(); skinning.num_bones()],
        };
        self.standard_pose = Some(StandardPoseState {
            skinning: Arc::clone(skinning),
            pose,
            need_first_frame,
        });
        Ok(&self.standard_pose.as_ref().expect("just set").pose)
    }

    /// Use the Human (or other) mesh's exact imported skeleton from the existing clip loader.
    pub fn update_standard_pose_from_clips(
        &mut self,
        clips: &AnimationClips,
        tracks: &[AnimationTrack],
        interpolate: bool,
    ) -> Result<&SkeletonPose, String> {
        let skinning = clips
            .shared_skinning_data()
            .ok_or("AnimationPlayer: visual pose requires AnimationClips::with_keyframes")?;
        self.update_standard_pose(&skinning, tracks, interpolate)
    }

    /// zombie.core.skinnedmodel.animation.AnimationPlayer.setCounterRotationBone.
    /// For human characters IsoGameCharacter.onAnimPlayerCreated binds Bip01.
    pub fn set_counter_rotation_bone(&mut self, name: &str) {
        self.counter_rotation_bone = Some(name.to_owned());
    }

    /// IsoGameCharacter.onAnimPlayerCreated and IsoPlayer.onAnimPlayerCreated:
    /// register the original Human bindings, opt in to the standard visual stages.
    pub fn enable_player_pose_adjustments(&mut self) {
        self.pose_adjustments = Some(PoseAdjustments::player());
        self.set_counter_rotation_bone("Bip01");
    }

    /// AnimationPlayer.setTwistBones, also permits synthetic test skeletons.
    pub fn set_twist_bones(&mut self, names: &[&str]) {
        let settings = self
            .pose_adjustments
            .get_or_insert_with(PoseAdjustments::default);
        if settings.twist_bones.len() != names.len()
            || !settings
                .twist_bones
                .iter()
                .zip(names)
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
        {
            settings.twist_bones = names.iter().map(|name| (*name).to_owned()).collect();
        }
    }

    /// AnimationPlayer.addBoneReparent; preserve the original registration order.
    pub fn add_bone_reparent(&mut self, bone: &str, new_parent: &str) {
        let settings = self
            .pose_adjustments
            .get_or_insert_with(PoseAdjustments::default);
        if !settings
            .reparent_bones
            .iter()
            .any(|(a, b)| a.eq_ignore_ascii_case(bone) && b.eq_ignore_ascii_case(new_parent))
        {
            settings
                .reparent_bones
                .push((bone.to_owned(), new_parent.to_owned()));
        }
    }

    /// The controller supplies IsoGameCharacter.isAiming for the final twist step.
    /// Does not itself opt in to the adjusted pose path.
    pub fn set_pose_aiming(&mut self, aiming: bool) {
        if let Some(settings) = &mut self.pose_adjustments {
            settings.aiming = aiming;
        }
    }

    /// AnimationPlayer.isRagdolling, for the tracks that start in the next pose
    pub fn set_pose_ragdolling(&mut self, ragdolling: bool) {
        if let Some(settings) = &mut self.pose_adjustments {
            settings.ragdolling = ragdolling;
        }
    }

    /// Java boneTransformsNeedFirstFrame before updating this tick's pose and deferred weights.
    pub fn standard_pose_needs_first_frame(&self, skinning: &SkinningData) -> bool {
        self.standard_pose
            .as_ref()
            .is_none_or(|s| !std::ptr::eq(s.skinning.as_ref(), skinning) || s.need_first_frame)
    }

    /// AnimationPlayer.isBoneTransformsNeedFirstFrame
    pub fn is_bone_transforms_need_first_frame(&self) -> bool {
        self.standard_pose
            .as_ref()
            .is_none_or(|s| s.need_first_frame)
    }

    /// AnimatorsBoneTransform.getPreviousTransform
    pub fn previous_bone_pose(&self, bone: usize) -> BonePose {
        self.previous_local.get(bone).copied().unwrap_or_default()
    }

    /// AnimationPlayer.getBoneTransformsTimeDelta: the time of the last pose, -1 before the first.
    pub fn bone_transforms_time_delta(&self) -> f32 {
        self.bone_transforms_time_delta
    }
    pub fn set_bone_transforms_time_delta(&mut self, delta_t: f32) {
        self.bone_transforms_time_delta = delta_t;
    }

    /// The last successfully evaluated standard pose, in animation-mesh bone order.
    pub fn standard_pose(&self) -> Option<&SkeletonPose> {
        self.standard_pose.as_ref().map(|s| &s.pose)
    }

    /// Resolve a bone of the completed simulation pose by its original name.
    pub fn standard_bone_transform(
        &self,
        name: &str,
    ) -> Option<&crate::org::lwjgl::util::vector::matrix4f::Matrix4f> {
        let s = self.standard_pose.as_ref()?;
        let index = *s.skinning.bone_indices.get(name)? as usize;
        s.pose.model_transforms.get(index)
    }

    /// zombie.core.skinnedmodel.animation.AnimationPlayer.transformRootChildBones:
    /// multiply the named bone's current local matrix, then rebuild every model
    /// transform in parent order. Preserve that matrix for the current frame and
    /// the corresponding PRS for the remaining-weight blend on the next frame.
    pub fn transform_root_child_bones(
        &mut self,
        bone_name: &str,
        rotation: crate::org::lwjgl::util::vector::quaternion::Quaternion,
    ) -> Result<(), String> {
        let state = self
            .standard_pose
            .as_mut()
            .ok_or("AnimationPlayer: no standard pose evaluated")?;
        let n = state.skinning.num_bones();
        let mut pose = state.pose.clone();
        if pose.local_transforms.len() != n
            || pose.local_prs.len() != n
            || pose.model_transforms.len() != n
            || n == 0
        {
            return Err("AnimationPlayer.transformRootChildBones: invalid pose size".into());
        }
        let index = state
            .skinning
            .bone_indices
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case(bone_name))
            .map(|(_, &index)| index)
            .min();
        if let Some(index) = index {
            let index = usize::try_from(index)
                .map_err(|_| "AnimationPlayer.transformRootChildBones: invalid bone index")?;
            let local = pose
                .local_transforms
                .get_mut(index)
                .ok_or("AnimationPlayer.transformRootChildBones: invalid bone index")?;
            let matrix = pose_adjustments::rotation_matrix(rotation);
            *local = Matrix4f::mul(&matrix, local);
            pose.local_prs[index] = pose_adjustments::prs(local);
        }
        for i in 0..n {
            let parent = state.skinning.skeleton_hierarchy[i];
            pose.model_transforms[i] = if i == 0 && parent == -1 {
                pose.local_transforms[i]
            } else if parent >= 0 && (parent as usize) < i {
                Matrix4f::mul(
                    &pose.local_transforms[i],
                    &pose.model_transforms[parent as usize],
                )
            } else {
                return Err("AnimationPlayer.transformRootChildBones: invalid hierarchy".into());
            };
        }
        state.pose = pose;
        Ok(())
    }

    /// zombie.characters.IsoGameCharacter.OnAnimEvent_TurnAroundFlipSkeleton:
    /// the visual half of the event; the caller first reverses the character's
    /// forward direction and calls set_target_and_current_direction. The track
    /// uses SkeletonBone's ordinal; the cached pose uses the name lookup.
    pub fn turn_around_flip_skeleton(
        &mut self,
        track: &mut AnimationTrack,
        bone_name: &str,
    ) -> Result<(), String> {
        use super::pose::BonePose;
        use crate::org::lwjgl::util::vector::vector3f::Vector3f;
        // SkeletonBone.java declaration order (case-sensitive Enum.valueOf).
        const BONES: [&str; 36] = [
            "Dummy01",
            "Bip01",
            "Bip01_Pelvis",
            "Bip01_Spine",
            "Bip01_Spine1",
            "Bip01_Neck",
            "Bip01_Head",
            "Bip01_L_Clavicle",
            "Bip01_L_UpperArm",
            "Bip01_L_Forearm",
            "Bip01_L_Hand",
            "Bip01_L_Finger0",
            "Bip01_L_Finger1",
            "Bip01_R_Clavicle",
            "Bip01_R_UpperArm",
            "Bip01_R_Forearm",
            "Bip01_R_Hand",
            "Bip01_R_Finger0",
            "Bip01_R_Finger1",
            "Bip01_BackPack",
            "Bip01_L_Thigh",
            "Bip01_L_Calf",
            "Bip01_L_Foot",
            "Bip01_L_Toe0",
            "Bip01_R_Thigh",
            "Bip01_R_Calf",
            "Bip01_R_Foot",
            "Bip01_R_Toe0",
            "Bip01_DressFront",
            "Bip01_DressFront02",
            "Bip01_DressBack",
            "Bip01_DressBack02",
            "Bip01_Prop1",
            "Bip01_Prop2",
            "Translation_Data",
            "BONE_COUNT",
        ];
        let Some(bone) = BONES.iter().position(|&name| name == bone_name) else {
            // Original logs a warning for an unknown enum and skips the flip.
            return Ok(());
        };
        let rotation = pose_adjustments::axis_angle(Vector3f::of(0., 1., 0.), PI);
        if self.standard_pose.is_none() {
            return Err("AnimationPlayer: no standard pose evaluated".into());
        }
        track.set_bone_pose_adjustment(
            bone,
            BonePose {
                rotation,
                ..BonePose::default()
            },
        )?;
        self.transform_root_child_bones(bone_name, rotation)
    }

    pub fn standard_skinning(&self) -> Option<&SkinningData> {
        self.standard_pose.as_ref().map(|s| s.skinning.as_ref())
    }

    /// Java getSkinTransforms(skinnedTo): map the current animation skeleton into the
    /// supplied body/clothing mesh palette. A missing pose is an explicit error.
    pub fn standard_skin_transforms(&self, target: &SkinningData) -> Result<Vec<Matrix4f>, String> {
        let state = self
            .standard_pose
            .as_ref()
            .ok_or("AnimationPlayer: no standard pose evaluated")?;
        state.pose.skin_transforms(&state.skinning, target)
    }

    /// Discard visual history when resetting/replacing the animator's tracks. The next
    /// evaluation uses Java's first-frame normalization, not a blend with stale bones.
    /// Angle and deferred movement state are not affected.
    pub fn reset_standard_pose(&mut self) {
        self.standard_pose = None;
    }

    /// AnimationPlayer.updateForwardDirection(character): `setTargetDirection(forward)`, `characterAllowsTwist` and
    /// `shoulderTwistWeight` of the character.
    pub fn update_forward_direction(
        &mut self,
        forward: Vector2,
        allows_twist: bool,
        shoulder_twist_weight: f32,
    ) {
        self.set_target_direction(forward.x, forward.y);
        self.character_allows_twist = allows_twist;
        self.shoulder_twist_weight = shoulder_twist_weight;
    }

    /// AnimationPlayer.setTargetDirection
    pub fn set_target_direction(&mut self, dir_x: f32, dir_y: f32) {
        if self.target_dir.x != dir_x || self.target_dir.y != dir_y {
            self.target_angle = vector2_get_direction(dir_x, dir_y);
            self.target_twist_angle = pz_math::get_closest_angle(self.angle, self.target_angle);
            let target_twist_clamped = pz_math::clamp(
                self.target_twist_angle,
                -self.max_twist_angle,
                self.max_twist_angle,
            );
            self.excess_twist =
                pz_math::get_closest_angle(target_twist_clamped, self.target_twist_angle);
            self.target_dir = Vector2::new(dir_x, dir_y);
        }
    }

    /// zombie.core.skinnedmodel.animation.AnimationPlayer.setTargetAndCurrentDirection.
    pub fn set_target_and_current_direction(&mut self, dir_x: f32, dir_y: f32) {
        self.target_angle = vector2_get_direction(dir_x, dir_y);
        self.angle = self.target_angle;
        self.target_twist_angle = 0.0;
        self.target_dir.set(dir_x, dir_y);
    }

    /// AnimationPlayer.getRenderedAngle: `angle + (float) (Math.PI / 2)`.
    pub fn get_rendered_angle(&self) -> f32 {
        self.angle + (std::f64::consts::PI / 2.0) as f32
    }

    /// AnimationPlayer.getDeferredMovement(result, reset): the movement of the last calculation; `reset` clears the
    /// accumulation (not `deferredMovement`).
    pub fn get_deferred_movement(&mut self, reset: bool) -> Vector2 {
        let result = self.deferred_movement;
        if reset {
            self.deferred_movement_accum.set(0.0, 0.0);
        }
        result
    }

    /// AnimationPlayer.applyRotationToDeferredMovement(result, angle): the movement turned to the body's angle and
    /// negated.
    pub fn apply_rotation_to_deferred_movement(result: &mut Vector2, angle: f32) {
        let len = result.normalize();
        result.rotate(angle);
        result.set_length(-len);
    }

    /// AnimationPlayer.setAngleToTarget
    pub(crate) fn set_angle_to_target(&mut self) {
        self.angle = self.target_angle;
    }

    /// AnimationPlayer.DoAngles(deltaT) for a player that is not ragdolling: `GameTime.getMultiplierFromTimeDelta` is
    /// `timeDelta * 0.8F * multiplierBias * 60.0F` (bias 1).
    pub fn do_angles(&mut self, delta_t: f32) {
        let mut angle_scaled_step_base = 0.15f32 * (delta_t * 0.8f32 * 1.0f32 * 60.0f32);
        angle_scaled_step_base = pz_math::min(angle_scaled_step_base, PI);
        self.interpolate_body_angle(angle_scaled_step_base);
        self.interpolate_body_twist(angle_scaled_step_base);
        self.interpolate_shoulder_twist(angle_scaled_step_base);
    }

    fn interpolate_body_angle(&mut self, angle_scaled_step_base: f32) {
        let target_angle = self.target_angle;
        let diff = pz_math::get_closest_angle(self.angle, target_angle);
        if pz_math::equal(diff, 0.0, 0.001) {
            self.set_angle_to_target();
            self.target_twist_angle = 0.0;
        } else {
            let diff_sign = pz_math::sign(diff);
            let angle_step_undeferred =
                angle_scaled_step_base * diff_sign as f32 * self.angle_step_delta;
            let angle_step = if self.deferred_rotation_weight > 0.0 {
                self.deferred_angle_delta * self.deferred_rotation_weight
                    + angle_step_undeferred * (1.0 - self.deferred_rotation_weight)
            } else {
                angle_step_undeferred
            };
            let step_sign = pz_math::sign(angle_step);
            let prev_angle = self.angle;
            let next_angle_unclamped = prev_angle + angle_step;
            let new_diff_unclamped = pz_math::get_closest_angle(next_angle_unclamped, target_angle);
            let new_diff_unclamped_sign = pz_math::sign(new_diff_unclamped);
            if new_diff_unclamped_sign != diff_sign && step_sign == diff_sign {
                self.set_angle_to_target();
                self.target_twist_angle = 0.0;
            } else {
                self.angle = next_angle_unclamped;
                self.target_twist_angle = new_diff_unclamped;
            }
        }
    }

    fn interpolate_body_twist(&mut self, angle_scaled_step_base: f32) {
        let target_twist_unclamped = pz_math::wrap(self.target_twist_angle, -PI, PI);
        let target_twist = pz_math::clamp(
            target_twist_unclamped,
            -self.max_twist_angle,
            self.max_twist_angle,
        );
        self.excess_twist = pz_math::get_closest_angle(target_twist, target_twist_unclamped);
        let twist_diff = pz_math::get_closest_angle(self.twist_angle, target_twist);
        if pz_math::equal(twist_diff, 0.0, 0.001) {
            self.twist_angle = target_twist;
        } else {
            let twist_diff_sign = pz_math::sign(twist_diff);
            let twist_angle_step =
                angle_scaled_step_base * twist_diff_sign as f32 * pz_abs(self.angle_twist_delta);
            let prev_twist = self.twist_angle;
            let next_twist_unclamped = prev_twist + twist_angle_step;
            let new_diff_unclamped = pz_math::get_closest_angle(next_twist_unclamped, target_twist);
            let new_diff_unclamped_sign = pz_math::sign(new_diff_unclamped);
            if new_diff_unclamped_sign == twist_diff_sign {
                self.twist_angle = next_twist_unclamped;
            } else {
                self.twist_angle = target_twist;
            }
        }
    }

    fn interpolate_shoulder_twist(&mut self, angle_scaled_step_base: f32) {
        let target_twist = pz_math::wrap(self.twist_angle, -PI, PI);
        let twist_diff = pz_math::get_closest_angle(self.shoulder_twist_angle, target_twist);
        if pz_math::equal(twist_diff, 0.0, 0.001) {
            self.shoulder_twist_angle = target_twist;
        } else {
            let twist_diff_sign = pz_math::sign(twist_diff);
            let twist_angle_step = angle_scaled_step_base
                * twist_diff_sign as f32
                * pz_abs(self.angle_twist_delta)
                * 0.55f32;
            let prev_twist = self.shoulder_twist_angle;
            let next_twist_unclamped = prev_twist + twist_angle_step;
            let new_diff_unclamped = pz_math::get_closest_angle(next_twist_unclamped, target_twist);
            let new_diff_unclamped_sign = pz_math::sign(new_diff_unclamped);
            if new_diff_unclamped_sign == twist_diff_sign {
                self.shoulder_twist_angle = next_twist_unclamped;
            } else {
                self.shoulder_twist_angle = target_twist;
            }
        }
    }

    /// zombie.core.skinnedmodel.animation.AnimationPlayer.setTargetToAngle
    pub fn set_target_to_angle(&mut self) {
        self.target_angle = self.angle;
    }

    /// AnimationPlayer.getLookAngle's body part: `getAngle() + getTwistAngle()`.
    pub fn look_angle(&self) -> f32 {
        self.angle + self.twist_angle
    }
}

/// zombie.core.math.PZMath.abs (float): `val * sign(val)`.
fn pz_abs(val: f32) -> f32 {
    val * pz_math::sign(val) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::JavaHashMap;
    use crate::org::lwjgl::util::vector::{quaternion::Quaternion, vector3f::Vector3f};
    use crate::zombie::core::skinnedmodel::animation::{
        animation_clip::AnimationClip, keyframe::Keyframe,
    };
    use std::rc::Rc;

    fn skeleton(name: &str) -> Arc<SkinningData> {
        let mut names = JavaHashMap::default();
        names.put(name.to_string(), 0);
        Arc::new(
            SkinningData::new(
                JavaHashMap::default(),
                vec![Matrix4f::new()],
                vec![Matrix4f::new()],
                &[Matrix4f::new()],
                vec![-1],
                names,
            )
            .unwrap(),
        )
    }

    fn track(x: f32, weight: f32) -> AnimationTrack {
        let mut key = Keyframe::with(
            &Vector3f::of(x, 0.0, 0.0),
            &Quaternion::new(),
            &Vector3f::of(1.0, 1.0, 1.0),
        );
        key.time = 0.0;
        let mut t = AnimationTrack::alloc(0);
        t.start_clip(
            Rc::new(AnimationClip::new(1.0, &[key], "test", true)),
            true,
            5.0,
        );
        t.set_blend_weight(weight);
        t
    }

    fn x(player: &AnimationPlayer) -> f32 {
        player.standard_pose().unwrap().local_prs[0].position.x
    }

    #[test]
    fn visual_pose_keeps_first_frame_normalization_until_active_track() {
        let skinning = skeleton("root");
        let mut player = AnimationPlayer::default();
        assert!(player.standard_pose().is_none());
        assert!(player.standard_skin_transforms(&skinning).is_err());
        player.update_standard_pose(&skinning, &[], true).unwrap();
        assert_eq!(x(&player), 0.0);
        player
            .update_standard_pose(&skinning, &[track(8.0, 0.25)], true)
            .unwrap();
        assert_eq!(x(&player), 8.0);
        player
            .update_standard_pose(&Arc::clone(&skinning), &[track(0.0, 0.25)], true)
            .unwrap();
        assert_eq!(x(&player), 6.0);
        player.update_standard_pose(&skinning, &[], true).unwrap();
        assert_eq!(x(&player), 6.0);
        let palette = player.standard_skin_transforms(&skinning).unwrap();
        assert_eq!(palette[0].m03, 6.0);
    }

    #[test]
    fn new_skeleton_and_reset_start_fresh_without_mutating_motion() {
        let a = skeleton("a");
        let b = skeleton("b");
        let mut player = AnimationPlayer {
            angle: 2.0,
            deferred_movement: Vector2::new(1.0, 3.0),
            ..Default::default()
        };
        player
            .update_standard_pose(&a, &[track(8.0, 1.0)], true)
            .unwrap();
        player
            .update_standard_pose(&b, &[track(4.0, 0.25)], true)
            .unwrap();
        assert_eq!(x(&player), 4.0);
        assert_eq!(
            player.standard_skinning().unwrap().bone_indices.get("b"),
            Some(&0)
        );
        player.reset_standard_pose();
        assert!(player.standard_pose().is_none());
        assert!(player.standard_skinning().is_none());
        player
            .update_standard_pose(&b, &[track(2.0, 0.25)], true)
            .unwrap();
        assert_eq!(x(&player), 2.0);
        assert_eq!(player.angle, 2.0);
        assert_eq!(player.deferred_movement.x, 1.0);
        assert_eq!(player.deferred_movement.y, 3.0);
    }

    #[test]
    fn invalid_pose_inputs_do_not_replace_last_valid_pose() {
        let a = skeleton("a");
        let b = skeleton("b");
        let mut player = AnimationPlayer::default();
        player
            .update_standard_pose(&a, &[track(8.0, 1.0)], true)
            .unwrap();
        let mut unsupported = track(0.0, 1.0);
        unsupported.bone_mask_unported = true;
        assert!(player
            .update_standard_pose(&b, &[unsupported], true)
            .is_err());
        assert!(player
            .update_standard_pose_from_clips(&AnimationClips::default(), &[], true)
            .is_err());
        assert_eq!(x(&player), 8.0);
        assert_eq!(
            player.standard_skinning().unwrap().bone_indices.get("a"),
            Some(&0)
        );
    }
}
