//! zombie.core.physics.RagdollController and RagdollStateData: a character's body in the physics world, the pose that
//! comes back from it, and where the body says the character is. The controller borrows nothing: the character's own
//! fields come in with `RagdollCharacter` and what the original writes to the character goes out as values.
#![allow(clippy::neg_cmp_op_on_partial_ord)] // the original's `!(a > b)`, true for NaN
use std::cell::RefCell;
use std::rc::Rc;

use super::ragdoll_builder::{skeleton_bones, RagdollPhysics};
use crate::java_fdlibm::{cos, sin};
use crate::native::bullet_bridge::RAGDOLL_BONES;
use crate::org::lwjgl::util::vector::quaternion::Quaternion;
use crate::org::lwjgl::util::vector::vector3f::Vector3f;
use crate::org::lwjgl::util::vector::vector4f::Vector4f;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::skinnedmodel::animation::animation_clip::RagdollClip;
use crate::zombie::core::skinnedmodel::animation::animation_player::AnimationPlayer;
use crate::zombie::core::skinnedmodel::animation::pose::BonePose;
use crate::zombie::core::skinnedmodel::model::skinning_data::SkinningData;
use crate::zombie::iso::vector2::Vector2;

/// RagdollController.MovementThreshold
const MOVEMENT_THRESHOLD: f32 = 0.01;
/// RagdollStateData.simulationTimeout of a body that moves
const SIMULATION_TIMEOUT: f32 = 1.5;
/// RagdollController.SimulationState.ISLAND_SLEEPING
const ISLAND_SLEEPING: i32 = 2;
/// SkeletonBone ordinals of the bones RagdollBuilder keeps
const PELVIS: usize = 2;
const HEAD: usize = 6;
const LEFT_UPPER_ARM: usize = 8;
const RIGHT_UPPER_ARM: usize = 14;

type Vec3 = [f32; 3];

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
/// PZMath.cross
fn cross(u: Vec3, v: Vec3) -> Vec3 {
    [
        u[1] * v[2] - u[2] * v[1],
        -(u[0] * v[2] - u[2] * v[0]),
        u[0] * v[1] - u[1] * v[0],
    ]
}
/// zombie.iso.Vector3.normalize
fn normalize(v: Vec3) -> Vec3 {
    let length = f64::from(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() as f32;
    if length == 0.0 {
        [0.0; 3]
    } else {
        v.map(|c| c / length)
    }
}
/// zombie.iso.Vector3.distanceTo
fn distance_to(a: Vec3, b: Vec3) -> f32 {
    let d = sub(b, a).map(|c| f64::from(c) * f64::from(c));
    (d[0] + d[1] + d[2]).sqrt() as f32
}

fn axis_angle(x: f32, y: f32, z: f32, angle: f32) -> Quaternion {
    let mut q = Quaternion::new();
    q.set_from_axis_angle(&Vector4f { x, y, z, w: angle });
    q
}

/// RagdollController.getRagdollLocalRotation
pub fn ragdoll_local_rotation() -> Quaternion {
    let pi = std::f64::consts::PI;
    let result = axis_angle(0.0, 1.0, 0.0, -pi as f32);
    Quaternion::mul(&result, &axis_angle(0.0, 0.0, 1.0, (-pi / 2.0) as f32))
}

/// Model.vectorToWorldCoords
pub fn vector_to_world_coords(at: Vec3, angle: f32, v: Vec3) -> Vec3 {
    let (x, z) = (f64::from(-v[0]), f64::from(v[2]));
    let (s, c) = (sin(f64::from(angle)), cos(f64::from(angle)));
    let (rx, rz) = ((x * c - z * s) as f32, (x * s + z * c) as f32);
    [
        rx * 1.5 + at[0],
        rz * 1.5 + at[1],
        v[1] * 0.612_372_34 + at[2],
    ]
}

/// The character as the controller reads it.
pub struct RagdollCharacter<'a> {
    pub position: Vec3,
    /// IsoGameCharacter.getAnimAngleRadians
    pub anim_angle: f32,
    pub player: &'a AnimationPlayer,
}

impl RagdollCharacter<'_> {
    /// Model.boneToWorldCoords
    fn bone_to_world(&self, bone: usize) -> Option<Vec3> {
        let m = self.player.standard_pose()?.model_transforms.get(bone)?;
        let v = [m.m03, m.m13, m.m23];
        Some(vector_to_world_coords(
            self.position,
            self.player.get_rendered_angle(),
            v,
        ))
    }
    /// Model.boneZDirectionToWorldCoords
    fn bone_z_direction_to_world(&self, bone: usize, length: f32) -> Option<Vec3> {
        let m = self.player.standard_pose()?.model_transforms.get(bone)?;
        let v = [
            m.m02 * length + m.m03,
            m.m12 * length + m.m13,
            m.m22 * length + m.m23,
        ];
        Some(vector_to_world_coords(
            self.position,
            self.player.get_rendered_angle(),
            v,
        ))
    }
}

/// What hit the character: BallisticsTarget.CombatDamageData, with the attacker and the weapon as the impulse needs
/// them.
#[derive(Clone, Debug, PartialEq)]
pub struct CombatDamage {
    /// RagdollBodyPart ordinal
    pub body_part: usize,
    /// handWeapon.getAmmoType(), else getPhysicsObject() of an explosive; `None`: neither, no impulse
    pub source: Option<String>,
    /// The attacker, or the attackTargetSquare of an explosive
    pub from: Vec3,
}

/// zombie.core.physics.RagdollStateData (`lastCollidedVehicle` is the caller's).
#[derive(Clone, Debug, PartialEq)]
pub struct RagdollStateData {
    pub simulation_timeout: f32,
    pub is_simulating: bool,
    pub is_simulation_movement: bool,
    pub is_calculated: bool,
    pub is_contacting_vehicle: bool,
    pub simulation_rendered_angle: f32,
    pub simulation_character_forward_angle: f32,
    pub simulation_direction: Vector2,
    pub pelvis_direction: Vec3,
}

impl Default for RagdollStateData {
    fn default() -> Self {
        RagdollStateData {
            simulation_timeout: SIMULATION_TIMEOUT,
            is_simulating: false,
            is_simulation_movement: false,
            is_calculated: false,
            is_contacting_vehicle: false,
            simulation_rendered_angle: 0.0,
            simulation_character_forward_angle: 0.0,
            simulation_direction: Vector2::new(0.0, 0.0),
            pelvis_direction: [0.0; 3],
        }
    }
}

/// What `postUpdate` writes to the character (`setRagdollFall(true)` goes with it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RagdollFall {
    pub on_floor: bool,
    pub fall_on_front: bool,
}

/// A free controller of `ragdollControllerPool`: what `reset` leaves of the character it had, for the next one
#[derive(Clone, Copy, Debug, Default)]
pub struct ReleasedController {
    head_position: Vec3,
    pelvis_position: Vec3,
    desired_character_position: Vec3,
    was_contacting_vehicle: bool,
}

pub struct RagdollController {
    physics: Rc<RagdollPhysics>,
    /// IsoMovingObject.getID
    id: i32,
    /// AnimationPlayer.ragdollAnimationClip
    clip: Rc<RefCell<RagdollClip>>,
    /// The skeleton's bone per SkeletonBone
    bones: [Option<usize>; RAGDOLL_BONES],
    is_initialized: bool,
    added_to_world_frame_no: i32,
    is_upright: bool,
    is_on_back: bool,
    head_position: Vec3,
    pelvis_position: Vec3,
    desired_character_position: Vec3,
    added_to_world: bool,
    simulation_state: i32,
    was_contacting_vehicle: bool,
    pub state: RagdollStateData,
}

impl std::fmt::Debug for RagdollController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RagdollController({}, {:?})", self.id, self.state)
    }
}

/// RagdollController.onReleased -> reset: the body leaves the world. (The character's own part of `reset` is
/// `IsoZombie::release_ragdoll_controller`.)
impl Drop for RagdollController {
    fn drop(&mut self) {
        self.physics.untrack(self.id);
        self.physics.released.borrow_mut().push(ReleasedController {
            head_position: self.head_position,
            pelvis_position: self.pelvis_position,
            desired_character_position: self.desired_character_position,
            was_contacting_vehicle: self.was_contacting_vehicle,
        });
        // removeFromWorld
        if self.added_to_world {
            let n = &self.physics.number_of_active_simulations;
            n.set(n.get() - 1);
            self.physics.call(|b| b.remove_ragdoll(self.id));
        }
    }
}

impl RagdollController {
    /// RagdollController.alloc and setGameCharacterObject
    pub fn alloc(
        physics: Rc<RagdollPhysics>,
        id: i32,
        clip: Rc<RefCell<RagdollClip>>,
        skin: &SkinningData,
    ) -> Self {
        let left = physics.released.borrow_mut().pop().unwrap_or_default();
        RagdollController {
            physics,
            id,
            clip,
            bones: skeleton_bones(skin),
            is_initialized: false,
            added_to_world_frame_no: -1,
            is_upright: true,
            is_on_back: false,
            head_position: left.head_position,
            pelvis_position: left.pelvis_position,
            desired_character_position: left.desired_character_position,
            added_to_world: false,
            simulation_state: -1,
            was_contacting_vehicle: left.was_contacting_vehicle,
            state: RagdollStateData::default(),
        }
    }

    pub fn is_initialized(&self) -> bool {
        self.is_initialized
    }
    /// RagdollController.isSimulationActive
    pub fn is_simulation_active(&self) -> bool {
        self.state.is_simulating
    }
    pub fn is_upright(&self) -> bool {
        self.is_upright
    }
    pub fn is_on_back(&self) -> bool {
        self.is_on_back
    }
    pub fn pelvis_position(&self) -> Vec3 {
        self.pelvis_position
    }
    pub fn desired_character_position(&self) -> Vec3 {
        self.desired_character_position
    }
    /// RagdollController.isFirstFrame
    pub fn is_first_frame(&self) -> bool {
        self.added_to_world_frame_no == -1
            || self.added_to_world_frame_no >= self.physics.bullet_frame_no.get() - 1
    }
    fn is_simulation_sleeping(&self) -> bool {
        self.simulation_state == ISLAND_SLEEPING
    }

    /// RagdollController.calculateRagdollWorldTransform: in the library's space
    fn world_transform(&self, chr: &RagdollCharacter) -> ([f32; 3], [f32; 4]) {
        let [x, y, z] = chr.position;
        self.physics.track(self.id, chr.position);
        let q = axis_angle(0.0, 1.0, 0.0, -chr.anim_angle);
        ([x, z * 2.44949, y], [q.x, q.y, q.z, q.w])
    }
    /// RagdollController.updateRagdollWorldTransform
    fn update_world_transform(&self, chr: &RagdollCharacter) {
        let (at, rotation) = self.world_transform(chr);
        self.physics
            .call(|b| b.update_ragdoll(self.id, at, rotation));
    }
    fn set_local_rotation(&self) {
        let q = ragdoll_local_rotation();
        let q = [q.x, q.y, q.z, q.w];
        self.physics
            .call(|b| b.set_ragdoll_local_transform_rotation(self.id, q));
    }
    /// RagdollController.setActive
    fn set_active(&self, chr: &RagdollCharacter, active: bool) {
        self.update_world_transform(chr);
        self.physics.call(|b| b.set_ragdoll_active(self.id, active));
    }

    /// RagdollController.initialize (the animation player is ready)
    fn initialize(&mut self, chr: &RagdollCharacter) -> bool {
        self.state = RagdollStateData::default();
        self.state.is_simulating = true;
        self.add_to_world(chr);
        self.update_ragdoll_skeleton(chr);
        self.set_active(chr, true);
        true
    }

    /// RagdollController.addToWorld
    fn add_to_world(&mut self, chr: &RagdollCharacter) {
        if !self.added_to_world {
            let n = &self.physics.number_of_active_simulations;
            n.set(n.get() + 1);
            let (at, rotation) = self.world_transform(chr);
            self.physics.call(|b| b.add_ragdoll(self.id, at, rotation));
            self.added_to_world = true;
            self.added_to_world_frame_no = self.physics.bullet_frame_no.get();
        }
    }

    /// RagdollController.updateRagdollSkeleton
    fn update_ragdoll_skeleton(&self, chr: &RagdollCharacter) {
        self.set_local_rotation();
        self.update_world_transform(chr);
        let transforms = self.bone_transforms_from_animation(chr);
        let id = self.id;
        self.physics
            .call(|b| b.update_ragdoll_skeleton_transforms(id, &transforms));
        let delta_t = pz_math::max(chr.player.bone_transforms_time_delta(), 0.0);
        let velocities = self.bone_velocities_from_animation(chr, delta_t);
        self.physics
            .call(|b| b.update_ragdoll_skeleton_previous_transforms(id, delta_t, &velocities));
    }

    /// RagdollController.getBoneTransformsFromAnimation
    fn bone_transforms_from_animation(&self, chr: &RagdollCharacter) -> [f32; RAGDOLL_BONES * 7] {
        let pose = chr.player.standard_pose();
        let mut out = [0.0; RAGDOLL_BONES * 7];
        for (to, bone) in out.as_chunks_mut::<7>().0.iter_mut().zip(self.bones) {
            let b = bone.and_then(|b| pose?.local_prs.get(b).copied());
            let b = b.unwrap_or_default();
            let (p, q) = (b.position, b.rotation);
            to.copy_from_slice(&[-p.x * 1.5, -p.y * 1.5, -p.z * 1.5, q.x, q.y, q.z, q.w]);
        }
        out
    }

    /// RagdollController.getBoneTransformVelocitiesFromAnimation
    fn bone_velocities_from_animation(
        &self,
        chr: &RagdollCharacter,
        delta_t: f32,
    ) -> [f32; RAGDOLL_BONES * 7] {
        let pose = chr.player.standard_pose();
        let mut out = [0.0; RAGDOLL_BONES * 7];
        for (to, bone) in out.as_chunks_mut::<7>().0.iter_mut().zip(self.bones) {
            let now = bone.and_then(|b| Some((b, *pose?.local_prs.get(b)?)));
            let Some((bone, now)) = now.filter(|_| delta_t > 0.0) else {
                to.copy_from_slice(&[-0.0, -0.0, -0.0, 0.0, 0.0, 0.0, 1.0]);
                continue;
            };
            let before = chr.player.previous_bone_pose(bone);
            let by = 1.0 / delta_t;
            let (p, q) = (now.position, now.rotation);
            let (p0, q0) = (before.position, before.rotation);
            to.copy_from_slice(&[
                -((p.x - p0.x) * by) * 1.5,
                -((p.y - p0.y) * by) * 1.5,
                -((p.z - p0.z) * by) * 1.5,
                (q.x - q0.x) * by,
                (q.y - q0.y) * by,
                (q.z - q0.z) * by,
                (q.w - q0.w) * by,
            ]);
        }
        out
    }

    /// RagdollController.update: true when `hit` was taken (the character's hit reaction is then "").
    pub fn update(&mut self, chr: &RagdollCharacter, hit: Option<&CombatDamage>) -> bool {
        if !self.is_initialized {
            self.added_to_world_frame_no = -1;
            self.is_initialized = self.initialize(chr);
            return false;
        }
        self.simulate_ragdoll(chr);
        hit.is_some_and(|h| {
            self.simulate_hit_reaction(chr, h);
            true
        })
    }

    /// RagdollController.simulateRagdoll, and updateSimulationStateID after it
    fn simulate_ragdoll(&mut self, chr: &RagdollCharacter) {
        self.update_world_transform(chr);
        self.set_local_rotation();
        let id = self.id;
        if let Some(r) = self.physics.call(|b| b.simulate_ragdoll(id)) {
            self.set_bone_transforms_to_animation(&r.skeleton, r.bones);
            self.simulation_state = r.state;
        }
        self.state.simulation_rendered_angle = chr.player.get_rendered_angle();
        self.state.simulation_character_forward_angle = chr.anim_angle;
    }

    /// RagdollController.setBoneTransformsToAnimation
    fn set_bone_transforms_to_animation(&self, floats: &[f32], number_of_bones: i32) {
        if self.is_first_frame() {
            return;
        }
        let mut clip = self.clip.borrow_mut();
        clip.simulation_active = true;
        let count = usize::try_from(number_of_bones).unwrap_or(0);
        for (v, bone) in floats.as_chunks::<7>().0.iter().zip(self.bones).take(count) {
            let Some(bone) = bone else {
                continue;
            };
            let at = |i: usize| -(v[i] / 1.5);
            clip.push(
                bone,
                BonePose {
                    position: Vector3f::of(at(0), at(1), at(2)),
                    rotation: Quaternion::of(v[3], v[4], v[5], v[6]),
                    scale: Vector3f::of(1.0, 1.0, 1.0),
                },
            );
        }
    }

    /// RagdollController.simulateHitReaction, from `physicsHitReaction` on
    fn simulate_hit_reaction(&self, chr: &RagdollCharacter, hit: &CombatDamage) {
        let Some(source) = &hit.source else {
            return;
        };
        let hits = &self.physics.hit_reactions;
        let (impulse, upward) = hits.get_impulses(hit.body_part, source);
        let direction = normalize(sub(chr.position, hit.from));
        let buffer = [
            direction[0] * impulse,
            upward,
            direction[1] * impulse,
            0.0,
            0.0,
            0.0,
        ];
        self.physics
            .call(|b| b.apply_impulse(self.id, hit.body_part as i32, buffer));
    }

    /// RagdollController.postUpdate; `time_delta` is GameTime.getTimeDelta.
    pub fn post_update(
        &mut self,
        chr: &RagdollCharacter,
        delta_t: f32,
        time_delta: f32,
        fully_ragdolling: bool,
        fall_on_front: bool,
    ) -> Option<RagdollFall> {
        let fall = self.calculate_simulation_data(chr, delta_t, fully_ragdolling, fall_on_front);
        // updateSimulationTimeout
        if self.state.simulation_timeout > 0.0 {
            self.state.simulation_timeout -= time_delta;
        }
        let end = !self.state.is_simulation_movement && self.state.simulation_timeout <= 0.0;
        if self.is_simulation_sleeping() && end {
            self.state.is_simulating = false;
            self.set_active(chr, false);
        }
        fall
    }

    /// RagdollController.calculateSimulationData
    fn calculate_simulation_data(
        &mut self,
        chr: &RagdollCharacter,
        delta_t: f32,
        fully_ragdolling: bool,
        fall_on_front: bool,
    ) -> Option<RagdollFall> {
        if self.is_first_frame() {
            return None;
        }
        let mut previous_head = self.head_position;
        let mut previous_pelvis = self.pelvis_position;
        self.head_position = chr.bone_to_world(self.bones[HEAD]?)?;
        self.pelvis_position = chr.bone_to_world(self.bones[PELVIS]?)?;
        if !self.state.is_calculated {
            previous_head = self.head_position;
            previous_pelvis = self.pelvis_position;
            self.desired_character_position = chr.position;
        }
        let moved = sub(self.pelvis_position, previous_pelvis);
        let to = &mut self.desired_character_position;
        *to = [
            to[0] + moved[0],
            to[1] + moved[1],
            pz_math::round_float(to[2] + moved[2], 1),
        ];
        let state = &mut self.state;
        state.is_simulation_movement = false;
        let head_distance = distance_to(previous_head, self.head_position);
        let pelvis_distance = distance_to(previous_pelvis, self.pelvis_position);
        if state.is_contacting_vehicle {
            state.simulation_timeout = SIMULATION_TIMEOUT;
            state.is_contacting_vehicle = false;
        } else if !(head_distance > MOVEMENT_THRESHOLD) && !(pelvis_distance > MOVEMENT_THRESHOLD) {
            if self.simulation_state == ISLAND_SLEEPING {
                state.simulation_timeout -= delta_t * 10.0;
            }
        } else {
            if state.simulation_timeout < SIMULATION_TIMEOUT {
                state.simulation_timeout = SIMULATION_TIMEOUT;
            }
            state.is_simulation_movement = true;
        }
        let ground = chr.bone_to_world(0)?;
        self.is_upright = self.head_position[2] > ground[2] + 0.6 - 0.2;
        state.pelvis_direction = chr.bone_z_direction_to_world(self.bones[PELVIS]?, 0.5)?;
        let left = chr.bone_to_world(self.bones[LEFT_UPPER_ARM]?)?;
        let right = chr.bone_to_world(self.bones[RIGHT_UPPER_ARM]?)?;
        let center: Vec3 = std::array::from_fn(|i| left[i] + (right[i] - left[i]) * 0.5);
        self.is_on_back = !fall_on_front;
        if !self.is_upright && fully_ragdolling {
            let mut shoulder_right = sub(right, center);
            shoulder_right[2] = 0.0;
            let mut pelvis_to_shoulders = sub(center, self.pelvis_position);
            pelvis_to_shoulders[2] = 0.0;
            let forward = normalize(cross(shoulder_right, pelvis_to_shoulders));
            if forward[2].abs() > 0.2 {
                self.is_on_back = forward[2] > 0.0;
            }
        }
        let from = self.pelvis_position;
        state.simulation_direction = if self.is_on_back {
            Vector2::new(from[0] - center[0], from[1] - center[1])
        } else {
            Vector2::new(center[0] - from[0], center[1] - from[1])
        };
        state.is_calculated = true;
        state.simulation_direction.normalize();
        Some(RagdollFall {
            on_floor: !self.is_upright,
            fall_on_front: !self.is_on_back,
        })
    }

    /// RagdollController.vehicleCollision: `collided` is `lastCollidedVehicle.isCollided`, `touching` is
    /// `lastCollidedVehicle.testTouchingVehicle`, both `None` without such a vehicle.
    pub fn vehicle_collision(&mut self, collided: Option<bool>, touching: Option<bool>) {
        if let Some(collided) = collided {
            self.state.is_contacting_vehicle = collided;
        }
        let touching = touching.unwrap_or(false);
        let id = self.id;
        if self.was_contacting_vehicle && !touching {
            self.physics.call(|b| b.reset_ragdoll_body_dynamics(id));
        } else if !self.was_contacting_vehicle && touching {
            let params = self.physics.vehicle_body_dynamics;
            self.physics
                .call(|b| b.set_ragdoll_body_dynamics(id, params));
        }
        self.was_contacting_vehicle = touching;
    }
}
