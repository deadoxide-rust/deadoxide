//! zombie.characters.RagdollBuilder, and the state every `RagdollController` shares: the library, the frame number of
//! `WorldSimulation` and the controllers in use.
use std::cell::{Cell, RefCell};
use std::io;
use std::rc::Rc;

use super::ragdoll_controller::{ragdoll_local_rotation, ReleasedController};
use super::ragdoll_script::{PhysicsHitReactionScript, RagdollScript};
use crate::native::bullet_bridge::{BulletBridge, RAGDOLL_BONES};
use crate::zombie::characters::player_ballistics::BONE_NAMES;
use crate::zombie::core::skinnedmodel::animation::animation_clips::AnimationClips;
use crate::zombie::core::skinnedmodel::model::skinning_data::SkinningData;
use crate::zombie::zomboid_file_system::ZomboidFileSystem;

/// RagdollController.vehicleCollisionFriction
const VEHICLE_COLLISION_FRICTION: f32 = 0.4;

/// `SkinningBoneHierarchy.getBone(SkeletonBone)`: the bone's index in the skeleton, per `SkeletonBone`.
pub fn skeleton_bones(skin: &SkinningData) -> [Option<usize>; RAGDOLL_BONES] {
    BONE_NAMES.map(|name| {
        let i = usize::try_from(*skin.bone_indices.get(name)?).ok()?;
        (i < skin.num_bones()).then_some(i)
    })
}

/// The library as the characters reach it. A call that fails ends the ragdolls (`canRagdoll` is false from then on);
/// the vehicles learn of it at their own next call.
pub struct RagdollPhysics {
    bridge: Rc<RefCell<BulletBridge>>,
    failed: Cell<bool>,
    /// WorldSimulation.bulletFrameNo
    pub bullet_frame_no: Cell<i32>,
    /// RagdollController.numberOfActiveSimulations
    pub number_of_active_simulations: Cell<i32>,
    /// RagdollController.vehicleRagdollBodyDynamicsParams
    pub vehicle_body_dynamics: [f32; 8],
    pub hit_reactions: PhysicsHitReactionScript,
    /// The characters of the controllers in use (`ragdollControllerPool`), by id: where they stand
    in_use: RefCell<Vec<(i32, [f32; 3])>>,
    /// The free controllers of `ragdollControllerPool`, the last released on top
    pub(super) released: RefCell<Vec<ReleasedController>>,
}

impl std::fmt::Debug for RagdollPhysics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RagdollPhysics")
    }
}

impl RagdollPhysics {
    /// RagdollBuilder.Initialize, once the world is there; `scripts` were uploaded before it.
    pub fn initialize(
        bridge: Rc<RefCell<BulletBridge>>,
        scripts: &RagdollScript,
        hit_reactions: PhysicsHitReactionScript,
        clips: &AnimationClips,
    ) -> io::Result<Self> {
        let invalid = |e: String| io::Error::new(io::ErrorKind::InvalidData, e);
        let skin = clips
            .skinning_data()
            .ok_or_else(|| invalid("RagdollBuilder: the clips have no skeleton".into()))?;
        let pose = clips.get_full_required("Bob_TPose").map_err(invalid)?;
        let bones = skeleton_bones(skin);
        // getSkinningDataSkeletonHierarchy: the parent's SkeletonBone index; -1 without the bone or its parent
        let mut hierarchy = vec![0; RAGDOLL_BONES * 7];
        for (to, bone) in hierarchy.iter_mut().zip(bones) {
            let parent = bone.and_then(|b| usize::try_from(skin.skeleton_hierarchy[b]).ok());
            let known = parent.and_then(|p| bones.iter().position(|b| *b == Some(p)));
            *to = known.map_or(-1, |p| p as i32);
        }
        // getBoneTransforms: the second keyframe of each bone
        let mut transforms = [0.0; RAGDOLL_BONES * 7];
        for (to, bone) in transforms.as_chunks_mut::<7>().0.iter_mut().zip(bones) {
            let Some(bone) = bone else {
                to[6] = 1.0;
                continue;
            };
            if pose.bone_frame_count(bone) < 2 {
                return Err(invalid(format!(
                    "Bob_TPose: no second frame of bone {bone}"
                )));
            }
            let k = pose.bone_frame(bone, 1);
            let p = k.position.unwrap_or_default();
            let q = k.rotation.unwrap_or_default();
            to.copy_from_slice(&[-p.x * 1.5, -p.y * 1.5, -p.z * 1.5, q.x, q.y, q.z, q.w]);
        }
        {
            let mut b = bridge.borrow_mut();
            b.initialize_ragdoll_skeleton(&hierarchy)?;
            b.set_ballistics_target_adjusting_shape_scale([0.35, 0.4, 0.35])?;
            let q = ragdoll_local_rotation();
            b.initialize_ragdoll_pose(&transforms, [q.x, q.y, q.z, q.w])?;
        }
        // RagdollController.setVehicleRagdollBodyDynamics(getRagdollBodyDynamicsList().getFirst())
        let mut vehicle = *scripts
            .body_dynamics
            .first()
            .ok_or_else(|| invalid("RagdollBuilder: no ragdoll body dynamics".into()))?;
        vehicle[0] = 11.0; // BODYPART_COUNT
        vehicle[6] = VEHICLE_COLLISION_FRICTION;
        Ok(RagdollPhysics {
            bridge,
            failed: Cell::new(false),
            bullet_frame_no: Cell::new(-1),
            number_of_active_simulations: Cell::new(0),
            vehicle_body_dynamics: vehicle,
            hit_reactions,
            in_use: RefCell::default(),
            released: RefCell::default(),
        })
    }

    /// Reads the scripts and the animations; `clips` has the skeleton the characters are drawn with.
    pub fn read_scripts(
        fs: &ZomboidFileSystem,
    ) -> io::Result<(RagdollScript, PhysicsHitReactionScript)> {
        Ok((
            RagdollScript::load(fs)?,
            PhysicsHitReactionScript::load(fs)?,
        ))
    }

    /// Whether the library still answers
    pub fn works(&self) -> bool {
        !self.failed.get()
    }
    /// The vehicles' side lost the library.
    pub fn close(&self) {
        self.failed.set(true);
    }

    pub(super) fn call<T>(&self, f: impl FnOnce(&mut BulletBridge) -> io::Result<T>) -> Option<T> {
        if self.failed.get() {
            return None;
        }
        match f(&mut self.bridge.borrow_mut()) {
            Ok(v) => Some(v),
            Err(e) => {
                eprintln!("ragdoll: {e}");
                self.failed.set(true);
                None
            }
        }
    }

    pub(super) fn track(&self, id: i32, at: [f32; 3]) {
        let mut all = self.in_use.borrow_mut();
        match all.iter_mut().find(|(i, _)| *i == id) {
            Some(known) => known.1 = at,
            None => all.push((id, at)),
        }
    }
    pub(super) fn untrack(&self, id: i32) {
        self.in_use.borrow_mut().retain(|(i, _)| *i != id);
    }

    /// RagdollController.checkForActiveRagdoll: IsoGridSquare.DistToProper (from the square's centre) is below 1.
    pub fn check_for_active_ragdoll(&self, x: i32, y: i32) -> bool {
        self.in_use.borrow().iter().any(|(_, at)| {
            let dx = f64::from(at[0] - (x as f32 + 0.5));
            let dy = f64::from(at[1] - (y as f32 + 0.5));
            ((dx * dx + dy * dy).sqrt() as f32) < 1.0
        })
    }
}
