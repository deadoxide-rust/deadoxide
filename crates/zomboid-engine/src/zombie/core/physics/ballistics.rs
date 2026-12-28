//! zombie.core.physics.BallisticsTarget and BallisticsController over the game's own library: a gun's ray against the
//! bodies of the characters it may hit. Coordinates of the library: (iso x, iso z * 2.44949, iso y).
use std::rc::Rc;

use super::ragdoll_builder::RagdollPhysics;
use crate::native::bullet_bridge::RAGDOLL_BONES;
use crate::zombie::core::skinnedmodel::animation::pose::SkeletonPose;

const Z_SCALE: f32 = 2.44949;

/// BallisticsController.maxBallisticsTargets, maxBallisticsCameraTargets and maxBallisticsSpreadLocations
const MAX_TARGETS: i32 = 20;
const MAX_CAMERA_TARGETS: i32 = 10;
const MAX_SPREAD_LOCATIONS: i32 = 9;

/// Where a character stands and how it is drawn, as BallisticsTarget reads it.
#[derive(Clone, Copy, Debug)]
pub struct TargetPose<'a> {
    /// getX, getY, getZ; the pelvis of a ragdoll when the target is added
    pub position: [f32; 3],
    /// getDirectionAngle: degrees, which the library is given as they are
    pub direction_angle: f32,
    /// AnimationPlayer.getAngle
    pub anim_angle: f32,
    pub bones: &'a SkeletonPose,
    /// The skeleton's bone of each SkeletonBone
    pub skeleton: &'a [Option<usize>; RAGDOLL_BONES],
}

/// zombie.core.physics.BallisticsTarget, without the damage data (the character keeps it: `combat_damage`)
#[derive(Clone, Debug)]
pub struct BallisticsTarget {
    physics: Rc<RagdollPhysics>,
    id: i32,
    is_initialized: bool,
    added_to_world: bool,
    release_frame: i32,
}

impl BallisticsTarget {
    pub fn alloc(physics: Rc<RagdollPhysics>, id: i32) -> Self {
        BallisticsTarget {
            physics,
            id,
            is_initialized: false,
            added_to_world: false,
            release_frame: 0,
        }
    }

    /// BallisticsTarget.addToWorld
    fn add_to_world(&mut self) -> bool {
        if self.added_to_world {
            return false;
        }
        self.physics.call(|b| b.add_ballistics_target(self.id));
        self.added_to_world = true;
        true
    }

    /// setBallisticsTargetAxis, updateBallisticsTarget and updateSkeleton
    fn place(&self, chr: &TargetPose) {
        use std::f32::consts::{FRAC_PI_2, PI};
        let id = self.id;
        let [x, y, z] = chr.position;
        let half = f64::from(chr.direction_angle * 0.5);
        let rotation = [0.0, half.sin() as f32, 0.0, half.cos() as f32];
        let mut bones = [0.0; RAGDOLL_BONES * 7];
        for (to, bone) in bones.as_chunks_mut::<7>().0.iter_mut().zip(chr.skeleton) {
            // no bone: position 0 and no rotation
            let known = bone.and_then(|b| chr.bones.local_prs.get(b).copied());
            let b = known.unwrap_or_default();
            let (p, q) = (b.position, b.rotation);
            to.copy_from_slice(&[-p.x * 1.5, -p.y * 1.5, -p.z * 1.5, q.x, q.y, q.z, q.w]);
        }
        self.physics.call(|b| {
            b.set_ballistics_target_axis(id, [-FRAC_PI_2, -FRAC_PI_2 + chr.anim_angle, PI])?;
            b.update_ballistics_target(id, [x, z * Z_SCALE, y], rotation)?;
            b.update_ballistics_target_skeleton(id, &bones)
        });
    }

    /// BallisticsTarget.update: true when the target is to be released. `damage_processed`:
    /// getCombatDamageDataProcessed.
    pub fn update(&mut self, chr: Option<&TargetPose>, damage_processed: bool) -> bool {
        if !self.is_initialized {
            // initialize: the animation player has its bones
            self.is_initialized = chr.is_some();
            return false;
        }
        if damage_processed {
            if self.release_frame > 0 {
                self.release_frame -= 1;
            }
            if self.release_frame == 0 {
                return true;
            }
        }
        self.add_to_world();
        if let Some(chr) = chr {
            self.place(chr);
        }
        false
    }

    /// BallisticsTarget.add
    pub fn add(&mut self, chr: &TargetPose) {
        self.release_frame = 2;
        if self.add_to_world() {
            self.place(chr);
        }
    }
}

impl Drop for BallisticsTarget {
    /// BallisticsTarget.releaseTarget
    fn drop(&mut self) {
        if self.added_to_world {
            self.physics.call(|b| b.remove_ballistics_target(self.id));
        }
    }
}

/// One record of the library: whom the ray meets, and where in the world's coordinates
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BallisticsHit {
    pub id: i32,
    pub at: [f32; 3],
    /// RagdollBodyPart ordinal; only the camera's records have it
    pub part: Option<i32>,
}

fn records(count: i32, values: &[f32], size: usize) -> Vec<BallisticsHit> {
    let all = values.chunks_exact(size).take(count.max(0) as usize);
    all.map(|v| BallisticsHit {
        id: v[0] as i32,
        at: [v[1], v[3], v[2] / Z_SCALE],
        part: v.get(4).map(|p| *p as i32),
    })
    .collect()
}

/// zombie.core.physics.BallisticsController: the records of the last question of each kind. The cached copies are the
/// records `post_update` leaves.
#[derive(Debug)]
pub struct BallisticsController {
    physics: Rc<RagdollPhysics>,
    id: i32,
    /// `update` sends the camera once more after its first positions
    camera: std::cell::Cell<Option<[f32; 4]>>,
    pub targets: Vec<BallisticsHit>,
    pub spread: Vec<BallisticsHit>,
    pub camera_targets: Vec<BallisticsHit>,
    cached_targets: Vec<BallisticsHit>,
    cached_spread: Vec<BallisticsHit>,
    cached_camera_targets: Vec<BallisticsHit>,
}

impl BallisticsController {
    pub fn alloc(physics: Rc<RagdollPhysics>, id: i32) -> Self {
        // initialize: pzCameraRotation.rotationYXZ(PI / 4, -PI / 6, 0)
        let (sy, cy) = std::f32::consts::FRAC_PI_8.sin_cos();
        let (sx, cx) = (-std::f32::consts::FRAC_PI_6 * 0.5).sin_cos();
        let camera = [cy * sx, sy * cx, -(sy * sx), cy * cx];
        physics.call(|b| b.update_ballistics_aim_reticle_quaternion(id, camera));
        BallisticsController {
            physics,
            id,
            camera: std::cell::Cell::new(Some(camera)),
            targets: Vec::new(),
            spread: Vec::new(),
            camera_targets: Vec::new(),
            cached_targets: Vec::new(),
            cached_spread: Vec::new(),
            cached_camera_targets: Vec::new(),
        }
    }

    /// BallisticsController.update: the muzzle at the character's plane, its direction (not normalized) and the
    /// reticle on the ground.
    pub fn update(&self, muzzle: [f32; 3], direction: [f32; 3], reticle: [f32; 2]) {
        self.update_reticle(reticle);
        let id = self.id;
        let d = [direction[0], direction[2] * Z_SCALE, direction[1]];
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let d = if length > 0.0 {
            d.map(|v| v / length)
        } else {
            d
        };
        self.physics.call(|b| {
            b.update_ballistics(id, [muzzle[0], muzzle[2] * Z_SCALE, muzzle[1]])?;
            b.update_ballistics_muzzle_aim_direction(id, d)
        });
        if let Some(camera) = self.camera.take() {
            self.physics
                .call(|b| b.update_ballistics_aim_reticle_quaternion(id, camera));
        }
    }

    /// The reticle's part of `update`: the camera's targets need nothing else.
    pub fn update_reticle(&self, [x, y]: [f32; 2]) {
        self.physics
            .call(|b| b.update_ballistics_aim_reticle_position(self.id, [x, 0.0, y]));
    }

    pub fn physics(&self) -> Rc<RagdollPhysics> {
        Rc::clone(&self.physics)
    }

    pub fn works(&self) -> bool {
        self.physics.works()
    }

    pub fn set_range(&self, range: f32) {
        self.physics
            .call(|b| b.set_ballistics_range(self.id, range));
    }

    /// BallisticsController.getTargets
    pub fn get_targets(&mut self, range: f32) {
        let found = self
            .physics
            .call(|b| b.get_ballistics_targets::<80>(self.id, range, MAX_TARGETS));
        self.targets = found.map_or_else(Vec::new, |(n, v)| records(n, &v, 4));
        self.cached_targets.clone_from(&self.targets);
    }

    /// BallisticsController.getSpreadData
    pub fn get_spread_data(&mut self, range: f32, spread: f32, weight_center: f32, bullets: i32) {
        let cone = [range, spread, weight_center];
        let found = self.physics.call(|b| {
            b.get_ballistics_targets_spread_data::<36>(self.id, cone, bullets, MAX_SPREAD_LOCATIONS)
        });
        self.spread = found.map_or_else(Vec::new, |(n, v)| records(n, &v, 4));
        self.cached_spread.clone_from(&self.spread);
    }

    /// BallisticsController.getCameraTargets
    pub fn get_camera_targets(&mut self, range: f32, parts: bool) {
        let found = self.physics.call(|b| {
            b.get_ballistics_camera_targets::<50>(self.id, range, MAX_CAMERA_TARGETS, parts)
        });
        self.camera_targets = found.map_or_else(Vec::new, |(n, v)| records(n, &v, 5));
        self.cached_camera_targets.clone_from(&self.camera_targets);
    }

    /// BallisticsController.isValidTarget or isValidCachedTarget
    pub fn is_valid_target(&self, id: i32) -> bool {
        [
            &self.targets,
            &self.spread,
            &self.camera_targets,
            &self.cached_targets,
            &self.cached_spread,
            &self.cached_camera_targets,
        ]
        .iter()
        .any(|all| all.iter().any(|h| h.id == id))
    }

    /// BallisticsController.getTargetedBodyPart, else getCachedTargetedBodyPart; `None`: BODYPART_COUNT
    pub fn targeted_body_part(&self, id: i32) -> Option<i32> {
        let mut all = self
            .camera_targets
            .iter()
            .chain(&self.cached_camera_targets);
        all.find(|h| h.id == id).and_then(|h| h.part)
    }

    /// BallisticsController.spreadCount
    pub fn spread_count(&self, id: i32) -> usize {
        self.spread.iter().filter(|h| h.id == id).count()
    }

    /// BallisticsController.clearCacheTargets
    pub fn clear_cache_targets(&mut self) {
        self.cached_targets.clear();
        self.cached_spread.clear();
        self.cached_camera_targets.clear();
    }

    /// BallisticsController.postUpdate
    pub fn post_update(&mut self) {
        self.targets.clear();
        self.spread.clear();
        self.camera_targets.clear();
    }
}

impl Drop for BallisticsController {
    /// BallisticsController.releaseController
    fn drop(&mut self) {
        self.physics.call(|b| b.remove_ballistics(self.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_come_back_in_the_world_s_coordinates() {
        let v = [7.0, 10.0, 2.44949, 20.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let hit = BallisticsHit {
            id: 7,
            at: [10.0, 20.0, 1.0],
            part: Some(2),
        };
        assert_eq!(records(1, &v, 5), [hit]);
        assert_eq!(records(0, &v, 5), []);
        assert_eq!(records(-1, &v, 4), []);
    }
}
