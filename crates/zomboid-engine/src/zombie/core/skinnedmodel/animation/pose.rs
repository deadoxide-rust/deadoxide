//! Standard AnimationPlayer pose slice with resolved sublayer masks, no twist/reparent/parent player.
//! The engine's LWJGL matrices have the game's row-vector convention (translation m03/m13/m23).
use super::animation_track::AnimationTrack;
use crate::org::lwjgl::util::vector::{
    matrix4f::Matrix4f, quaternion::Quaternion, vector3f::Vector3f,
};
use crate::zombie::core::skinnedmodel::{helper_functions, model::skinning_data::SkinningData};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BonePose {
    pub position: Vector3f,
    pub rotation: Quaternion,
    pub scale: Vector3f,
}

impl Default for BonePose {
    fn default() -> Self {
        Self {
            position: Vector3f::of(0.0, 0.0, 0.0),
            rotation: Quaternion::new(),
            scale: Vector3f::of(1.0, 1.0, 1.0),
        }
    }
}

impl BonePose {
    /// zombie.core.skinnedmodel.animation.BoneTransform.validateMatrix -> HelperFunctions.CreateFromQuaternionPositionScale.
    /// Java normalizes the stored quaternion in place only outside the tolerance band.
    pub fn matrix(&mut self) -> Matrix4f {
        let q = &mut self.rotation;
        let len_sq = q.length_squared();
        if (len_sq > 0.0 && len_sq < 0.99999) || len_sq > 1.00001 {
            let inv = 1.0 / (f64::from(len_sq).sqrt() as f32);
            q.x *= inv;
            q.y *= inv;
            q.z *= inv;
            q.w *= inv;
        }
        let (xx, xy, xz, wx) = (q.x * q.x, q.x * q.y, q.x * q.z, q.x * q.w);
        let (yy, yz, wy, zz, wz) = (q.y * q.y, q.y * q.z, q.y * q.w, q.z * q.z, q.z * q.w);
        let mut rot = Matrix4f::new();
        rot.m00 = 1.0 - 2.0 * (yy + zz);
        rot.m10 = 2.0 * (xy - wz);
        rot.m20 = 2.0 * (xz + wy);
        rot.m01 = 2.0 * (xy + wz);
        rot.m11 = 1.0 - 2.0 * (xx + zz);
        rot.m21 = 2.0 * (yz - wx) * 1.0;
        rot.m02 = 2.0 * (xz - wy);
        rot.m12 = 2.0 * (yz + wx);
        rot.m22 = 1.0 - 2.0 * (xx + yy);
        let mut scl = Matrix4f::new();
        scl.m00 = self.scale.x;
        scl.m11 = self.scale.y;
        scl.m22 = self.scale.z;
        let mut result = Matrix4f::mul(&scl, &rot.transpose());
        result.m03 = self.position.x;
        result.m13 = self.position.y;
        result.m23 = self.position.z;
        result
    }
}

#[derive(Clone, Debug)]
pub struct SkeletonPose {
    pub local_prs: Vec<BonePose>,
    pub local_transforms: Vec<Matrix4f>,
    pub model_transforms: Vec<Matrix4f>,
    pub blend_weights: Vec<f32>,
}

impl SkeletonPose {
    /// Presentation-only interpolation between two completed simulation poses.
    /// Blend local TRS, not matrix elements or skin palettes; rebuilding the
    /// hierarchy keeps rigid equipment and skinned meshes in the same pose.
    /// Never feed this result back to AnimationPlayer or root motion.
    pub fn interpolate_render(
        skinning: &SkinningData,
        previous: &Self,
        current: &Self,
        alpha: f32,
    ) -> Result<Self, String> {
        let n = skinning.num_bones();
        if !alpha.is_finite()
            || previous.local_prs.len() != n
            || current.local_prs.len() != n
            || previous.blend_weights.len() != n
            || current.blend_weights.len() != n
        {
            return Err("render interpolation: pose size or alpha mismatch".into());
        }
        if alpha <= 0.0 {
            return Ok(previous.clone());
        }
        if alpha >= 1.0 {
            return Ok(current.clone());
        }
        let lerp = |a: Vector3f, b: Vector3f| {
            Vector3f::of(
                a.x + (b.x - a.x) * alpha,
                a.y + (b.y - a.y) * alpha,
                a.z + (b.z - a.z) * alpha,
            )
        };
        let local = previous
            .local_prs
            .iter()
            .zip(&current.local_prs)
            .map(|(a, b)| BonePose {
                position: lerp(a.position, b.position),
                rotation: helper_functions::slerp(&a.rotation, &b.rotation, alpha),
                scale: lerp(a.scale, b.scale),
            })
            .collect();
        let weights = previous
            .blend_weights
            .iter()
            .zip(&current.blend_weights)
            .map(|(a, b)| a + (b - a) * alpha)
            .collect();
        Self::from_local(skinning, local, weights)
    }
    /// Sample one already-started track (set a nonzero blend weight).
    pub fn sample(skinning: &SkinningData, track: &AnimationTrack) -> Result<Self, String> {
        Self::sample_blended(skinning, std::slice::from_ref(track))
    }

    /// First frame: LiveAnimationTrackEntries.setTracks(..., normalizeFirstLayerTracks=true).
    pub fn sample_blended(
        skinning: &SkinningData,
        tracks: &[AnimationTrack],
    ) -> Result<Self, String> {
        Self::sample_blended_with_previous(skinning, tracks, None, true)
    }

    /// Standard root-layer blend. A previous pose models AnimationPlayer's remaining-weight contribution;
    /// None models boneTransformsNeedFirstFrame. No twist, counter-rotation binding, reparent, ragdoll,
    /// shared skeleton, pose adjustments or sublayer masks are modeled here.
    pub fn sample_blended_with_previous(
        skinning: &SkinningData,
        tracks: &[AnimationTrack],
        previous: Option<&SkeletonPose>,
        interpolate: bool,
    ) -> Result<Self, String> {
        Self::sample_bound_pose(skinning, tracks, previous, interpolate, None)
    }

    /// Standard bone evaluation with the original optional counter-rotation binding.
    pub fn sample_bound_pose(
        skinning: &SkinningData,
        tracks: &[AnimationTrack],
        previous: Option<&SkeletonPose>,
        interpolate: bool,
        counter_rotation_bone: Option<usize>,
    ) -> Result<Self, String> {
        let n = skinning.num_bones();
        if n == 0 || n > super::animation_clip::BONE_INDEX_SLOTS {
            return Err("UNPORTED pose: skeleton outside 1..=60 bones".into());
        }
        if previous.is_some_and(|p| p.local_prs.len() != n) {
            return Err("pose: previous skeleton size mismatch".into());
        }
        let entries = live_entries(tracks, previous.is_none(), counter_rotation_bone)?;
        if entries.is_empty() {
            // AnimationPlayer retains the prior local transforms if no live track remains.
            if let Some(previous) = previous {
                return Self::from_local(
                    skinning,
                    previous.local_prs.clone(),
                    previous.blend_weights.clone(),
                );
            }
            return Self::from_local(skinning, vec![BonePose::default(); n], vec![0.0; n]);
        }
        let mut local = Vec::with_capacity(n);
        let mut weights = Vec::with_capacity(n);
        for bone in 0..n {
            let (key, total) = blend_bone(
                &entries,
                bone,
                previous.map(|p| p.local_prs[bone]),
                counter_rotation_bone,
                |track| track.sample_bone(bone, interpolate),
            )?;
            local.push(key);
            weights.push(total);
        }
        Self::from_local(skinning, local, weights)
    }

    /// The pose of saved bones, `(bone, position xyz, rotation xyzw, scale xyz)`: IsoDeadBody.diedBoneTransforms. None
    /// when they are not this skeleton's.
    pub fn from_saved_bones(skinning: &SkinningData, bones: &[(i32, [f32; 10])]) -> Option<Self> {
        let n = skinning.num_bones();
        if bones.len() != n {
            return None;
        }
        let mut local = vec![BonePose::default(); n];
        for (i, [px, py, pz, qx, qy, qz, qw, sx, sy, sz]) in bones {
            *local.get_mut(usize::try_from(*i).ok()?)? = BonePose {
                position: Vector3f::of(*px, *py, *pz),
                rotation: Quaternion {
                    x: *qx,
                    y: *qy,
                    z: *qz,
                    w: *qw,
                },
                scale: Vector3f::of(*sx, *sy, *sz),
            };
        }
        Self::from_local(skinning, local, vec![1.0; n]).ok()
    }

    pub(super) fn from_local(
        skinning: &SkinningData,
        mut local_prs: Vec<BonePose>,
        blend_weights: Vec<f32>,
    ) -> Result<Self, String> {
        let n = skinning.num_bones();
        let local_transforms: Vec<_> = local_prs.iter_mut().map(BonePose::matrix).collect();
        let mut model_transforms = Vec::with_capacity(n);
        // AnimationPlayer.updateModelTransformsInternal (local * parent in LWJGL convention).
        for (i, local) in local_transforms.iter().enumerate() {
            if i == 0 {
                if skinning.skeleton_hierarchy[i] != -1 {
                    return Err("UNPORTED pose: root bone has parent".into());
                }
                model_transforms.push(*local);
            } else {
                let parent = skinning.skeleton_hierarchy[i];
                if parent < 0 || parent as usize >= i {
                    return Err(
                        "UNPORTED pose: hierarchy not single parent-before-child root".into(),
                    );
                }
                let m = Matrix4f::mul(local, &model_transforms[parent as usize]);
                model_transforms.push(m);
            }
        }
        Ok(Self {
            local_prs,
            local_transforms,
            model_transforms,
            blend_weights,
        })
    }

    /// zombie.core.skinnedmodel.animation.AnimationPlayer.getSkinTransforms + SkinTransformData.checkBoneMap: exact name map,
    /// target boneOffset * source model matrix. Unmapped target bones remain identity in a fresh palette.
    pub fn skin_transforms(
        &self,
        source: &SkinningData,
        target: &SkinningData,
    ) -> Result<Vec<Matrix4f>, String> {
        if self.model_transforms.len() != source.num_bones() {
            return Err("pose: source skeleton size mismatch".into());
        }
        let mut names = vec![None; source.num_bones()];
        for (name, &idx) in source.bone_indices.iter() {
            let slot = names
                .get_mut(idx as usize)
                .ok_or("pose: invalid source bone index")?;
            if slot.replace(name).is_some() {
                return Err("UNPORTED pose: duplicate source bone names for index".into());
            }
        }
        let mut palette = vec![Matrix4f::new(); target.num_bones()];
        for (i, name) in names.into_iter().enumerate() {
            let name = name.ok_or("pose: source bone has no name")?;
            if let Some(&idx) = target.bone_indices.get(name) {
                let slot = palette
                    .get_mut(idx as usize)
                    .ok_or("pose: invalid target bone index")?;
                *slot = target
                    .bone_offset
                    .get(idx as usize)
                    .map_or_else(Matrix4f::new, |offset| {
                        Matrix4f::mul(offset, &self.model_transforms[i])
                    });
            }
        }
        Ok(palette)
    }
}

/// Shared live-entry ordering and first-layer normalization for the standard and adjusted paths.
pub(super) fn live_entries(
    tracks: &[AnimationTrack],
    first_frame: bool,
    counter_rotation_bone: Option<usize>,
) -> Result<Vec<(&AnimationTrack, f32)>, String> {
    // LiveAnimationTrackEntries.java:23-113: sort ascending priority then weight, stable ties,
    // truncate to 32, and normalize first root layer only if sum is less than one.
    let mut entries = Vec::new();
    for track in tracks {
        let weight = track.get_blend_weight();
        if !weight.is_finite() {
            return Err("pose: non-finite track weight".into());
        }
        if weight < 0.001
            || !(0..16).contains(&track.layer_depth)
            || (track.layer_depth > 0 && track.is_finished())
        {
            continue;
        }
        if track.bone_mask_unported
            || (track.use_deferred_rotation && counter_rotation_bone.is_none())
        {
            return Err("UNPORTED pose: mask or deferred counter-rotation".into());
        }
        let clip = track.current_clip.as_ref().ok_or("pose: missing clip")?;
        if clip.get_keyframes().is_empty() && !clip.is_ragdoll {
            return Err("UNPORTED pose: duration-only clip; load full keyframes".into());
        }
        entries.push((track, weight));
    }
    entries.sort_by(|a, b| {
        a.0.layer_depth
            .cmp(&b.0.layer_depth)
            .then_with(|| a.0.priority.cmp(&b.0.priority))
            .then_with(|| a.1.partial_cmp(&b.1).expect("finite weight"))
    });
    entries.truncate(32);
    if first_frame && !entries.is_empty() {
        let total: f32 = entries
            .iter()
            .filter(|e| e.0.layer_depth == 0)
            .map(|e| e.1)
            .sum();
        let first_layer = entries[0].0.layer_depth;
        if total > 0.0 && total < 1.0 {
            for entry in entries
                .iter_mut()
                .take_while(|e| e.0.layer_depth == first_layer)
            {
                entry.1 /= total;
            }
        }
        if total == 0.0 && first_layer != 0 {
            // No live track in layer zero: 1.0F / layerTrackCount is 1.0F / 0, so the top track of
            // the lowest live layer takes the whole pose.
            for entry in entries
                .iter_mut()
                .take_while(|e| e.0.layer_depth == first_layer)
            {
                entry.1 = f32::INFINITY;
            }
        }
    }
    Ok(entries)
}

/// Shared per-bone blend; the adjusted path substitutes Java getTrackTransform for reparented bones.
pub(super) fn blend_bone(
    entries: &[(&AnimationTrack, f32)],
    bone: usize,
    previous: Option<BonePose>,
    counter_rotation_bone: Option<usize>,
    mut sample: impl FnMut(&AnimationTrack) -> Result<BonePose, String>,
) -> Result<(BonePose, f32), String> {
    let mut key = BonePose::default();
    let mut total = 0.0;
    let mut remaining = 1.0f32;
    let mut first = true;
    // AnimationPlayer.updateBoneAnimationTransform_Internal: consume highest entries first.
    for &(track, track_weight) in entries.iter().rev() {
        if remaining <= 0.001 {
            break;
        }
        let bone_weight = track.get_bone_weight(bone)?;
        if bone_weight <= 0.001 {
            continue;
        }
        let raw = track_weight * bone_weight;
        if raw <= 0.001 {
            continue;
        }
        let weight = raw.clamp(0.0, remaining);
        remaining = (remaining - raw).max(0.0);
        let mut p = sample(track)?;
        let is_ragdoll = track.is_ragdoll();
        if counter_rotation_bone == Some(bone) && !is_ragdoll && track.use_deferred_rotation {
            p.rotation = counter_rotation(p.rotation);
        }
        if !is_ragdoll && track.get_deferred_movement_bone_idx() == bone as i32 {
            let c = track.deferred_counter_position();
            p.position.x += c.x;
            p.position.y += c.y;
            p.position.z += c.z;
        }
        if first {
            key.position = Vector3f::of(
                p.position.x * weight,
                p.position.y * weight,
                p.position.z * weight,
            );
            key.rotation = p.rotation;
            total = weight;
            first = false;
        } else {
            let rotation_weight = weight / (weight + total);
            total += weight;
            add_scaled(&mut key.position, p.position, weight);
            key.rotation = helper_functions::slerp(&key.rotation, &p.rotation, rotation_weight);
        }
        // The original does not accumulate the sampled scale in this loop.
    }
    if remaining > 0.0 {
        if let Some(p) = previous {
            add_scaled(&mut key.position, p.position, remaining);
            key.rotation = helper_functions::slerp(&p.rotation, &key.rotation, total);
            let (x, y, z) = helper_functions::lerp3(
                (p.scale.x, p.scale.y, p.scale.z),
                (key.scale.x, key.scale.y, key.scale.z),
                total,
            );
            key.scale = Vector3f::of(x, y, z);
        }
    }
    Ok((key, total))
}

/// Preserve roll/pitch, replace yaw by PI/2 in the normal counter-rotation branch.
/// HelperFunctions.ToEulerAngles uses float products widened to double.
fn counter_rotation(q: Quaternion) -> Quaternion {
    use crate::java_fdlibm::{asin, atan2, cos, sin};
    let roll = atan2(
        2.0 * f64::from(q.w * q.x + q.y * q.z),
        1.0 - 2.0 * f64::from(q.x * q.x + q.y * q.y),
    ) as f32;
    let sinp = 2.0 * f64::from(q.w * q.y - q.z * q.x);
    let pitch = if sinp.abs() >= 1.0 {
        (std::f32::consts::FRAC_PI_2).copysign(sinp as f32)
    } else {
        asin(sinp) as f32
    };
    let (cy, sy) = (
        cos(f64::from(std::f32::consts::FRAC_PI_2) * 0.5),
        sin(f64::from(std::f32::consts::FRAC_PI_2) * 0.5),
    );
    let (cp, sp) = (cos(f64::from(pitch) * 0.5), sin(f64::from(pitch) * 0.5));
    let (cr, sr) = (cos(f64::from(roll) * 0.5), sin(f64::from(roll) * 0.5));
    Quaternion::of(
        (cy * cp * sr - sy * sp * cr) as f32,
        (sy * cp * sr + cy * sp * cr) as f32,
        (sy * cp * cr - cy * sp * sr) as f32,
        (cy * cp * cr + sy * sp * sr) as f32,
    )
}

fn add_scaled(a: &mut Vector3f, b: Vector3f, w: f32) {
    a.x += b.x * w;
    a.y += b.y * w;
    a.z += b.z * w;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::JavaHashMap;
    use crate::zombie::core::skinnedmodel::animation::{
        animation_clip::AnimationClip, bone_axis::BoneAxis, keyframe::Keyframe,
    };
    use std::rc::Rc;

    fn skeleton(names: &[&str], parents: Vec<i32>, offsets: Vec<Matrix4f>) -> SkinningData {
        let mut indices = JavaHashMap::default();
        for (i, name) in names.iter().enumerate() {
            indices.put(name.to_string(), i as i32);
        }
        SkinningData::new(
            JavaHashMap::default(),
            vec![Matrix4f::new(); names.len()],
            vec![Matrix4f::new(); names.len()],
            &offsets,
            parents,
            indices,
        )
        .unwrap()
    }

    fn frame(bone: i32, time: f32, p: Vector3f, q: Quaternion, s: Vector3f) -> Keyframe {
        let mut k = Keyframe::with(&p, &q, &s);
        k.bone = bone;
        k.time = time;
        k
    }

    fn track(frames: &[Keyframe], time: f32, weight: f32) -> AnimationTrack {
        let mut t = AnimationTrack::alloc(1);
        t.start_clip(
            Rc::new(AnimationClip::new(2.0, frames, "test", true)),
            true,
            5.0,
        );
        t.move_current_time_value_to(time);
        t.set_blend_weight(weight);
        t
    }

    fn v(x: f32, y: f32, z: f32) -> Vector3f {
        Vector3f::of(x, y, z)
    }
    fn pos_frame(bone: i32, time: f32, x: f32) -> Keyframe {
        frame(
            bone,
            time,
            v(x, 0.0, 0.0),
            Quaternion::new(),
            v(1.0, 1.0, 1.0),
        )
    }

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-5, "{a} != {b}");
    }

    #[test]
    fn track_sampling_interpolates_extrapolates_and_defaults() {
        let frames = [
            frame(
                0,
                0.25,
                v(2.0, 0.0, 0.0),
                Quaternion::new(),
                v(1.0, 2.0, 1.0),
            ),
            frame(
                0,
                1.25,
                v(6.0, 0.0, 0.0),
                Quaternion::of(0.0, 0.0, 1.0, 0.0),
                v(3.0, 4.0, 1.0),
            ),
        ];
        let mut t = track(&frames, 0.75, 1.0);
        let p = t.sample_bone(0, true).unwrap();
        near(p.position.x, 4.0);
        near(p.scale.x, 2.0);
        near(p.scale.y, 3.0);
        near(p.rotation.z, std::f32::consts::FRAC_1_SQRT_2);
        near(p.rotation.w, std::f32::consts::FRAC_1_SQRT_2);
        assert_eq!(t.sample_bone(0, false).unwrap().position.x, 6.0);
        assert_eq!(t.sample_bone(1, true).unwrap(), BonePose::default());
        t.move_current_time_value_to(0.125);
        assert_eq!(t.sample_bone(0, true).unwrap().position.x, 2.0);
        t.move_current_time_value_to(1.75);
        assert_eq!(t.sample_bone(0, true).unwrap().position.x, 8.0);
        t.reverse = true;
        assert_eq!(t.sample_bone(0, true).unwrap().position.x, 2.0);
    }

    #[test]
    fn hierarchy_and_skin_palette_follow_java_matrix_order() {
        let source = skeleton(&["root", "child"], vec![-1, 0], vec![Matrix4f::new(); 2]);
        let q = Quaternion::of(
            0.0,
            0.0,
            std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        );
        let frames = [
            frame(0, 0.0, v(10.0, 0.0, 0.0), q, v(2.0, 2.0, 2.0)),
            pos_frame(1, 0.0, 2.0),
        ];
        let pose = SkeletonPose::sample(&source, &track(&frames, 0.0, 1.0)).unwrap();
        // Java blends position/rotation, but not the sampled scale.
        assert_eq!(pose.local_prs[0].scale, v(1.0, 1.0, 1.0));
        near(pose.local_transforms[0].m03, 10.0);
        near(pose.model_transforms[1].m03, 10.0);
        near(pose.model_transforms[1].m13, 2.0);
        let mut offset = Matrix4f::new();
        offset.m03 = -1.0;
        let target = skeleton(
            &["child", "root", "unmapped"],
            vec![-1, 0, 0],
            vec![offset, Matrix4f::new(), Matrix4f::new()],
        );
        let palette = pose.skin_transforms(&source, &target).unwrap();
        near(palette[0].m03, 10.0);
        near(palette[0].m13, 1.0);
        assert_eq!(palette[1], pose.model_transforms[0]);
        assert_eq!(palette[2], Matrix4f::new());
    }

    #[test]
    fn turn_around_flip_skeleton_preserves_track_scope_and_rebuilds_descendants() {
        use crate::zombie::core::skinnedmodel::animation::animation_player::AnimationPlayer;
        use std::sync::Arc;
        let skin = Arc::new(skeleton(
            &["Dummy01", "Bip01", "Bip01_Pelvis", "Translation_Data"],
            vec![-1, 0, 1, 0],
            vec![Matrix4f::new(); 4],
        ));
        let frames = [
            pos_frame(0, 0., 0.),
            pos_frame(1, 0., 2.),
            pos_frame(2, 0., 3.),
            pos_frame(3, 0., 7.),
        ];
        let mut t = track(&frames, 0., 1.);
        let other = track(&frames, 0., 1.);
        let mut p = AnimationPlayer::default();
        p.update_standard_pose(&skin, std::slice::from_ref(&t), true)
            .unwrap();
        near(p.standard_pose().unwrap().model_transforms[2].m03, 5.);
        p.set_target_and_current_direction(-1., 0.);
        p.turn_around_flip_skeleton(&mut t, "Bip01").unwrap();
        let flipped = p.standard_pose().unwrap();
        near(flipped.local_transforms[1].m00, -1.);
        near(flipped.local_transforms[1].m11, 1.);
        near(flipped.local_transforms[1].m22, -1.);
        near(flipped.local_transforms[1].m03, 2.);
        near(flipped.model_transforms[2].m03, -1.);
        near(flipped.model_transforms[3].m03, 7.);
        near(p.angle.abs(), std::f32::consts::PI);
        assert_eq!(p.target_twist_angle, 0.);
        let adjusted = t.sample_bone(1, true).unwrap();
        near(adjusted.rotation.y.abs(), 1.);
        near(adjusted.position.x, 2.);
        assert_eq!(
            other.sample_bone(1, true).unwrap().rotation,
            Quaternion::new()
        );
        assert_eq!(t.sample_bone(2, true).unwrap().rotation, Quaternion::new());
        // On the next visual frame the adjusted track keeps the outgoing pose
        // flipped. A fresh clip resets the adjustment, without touching others.
        p.update_standard_pose(&skin, std::slice::from_ref(&t), true)
            .unwrap();
        near(p.standard_pose().unwrap().model_transforms[2].m03, -1.);
        t.start_clip(
            Rc::new(AnimationClip::new(2., &frames, "reset", true)),
            true,
            5.,
        );
        assert_eq!(t.sample_bone(1, true).unwrap().rotation, Quaternion::new());
    }

    #[test]
    fn track_pose_adjustment_replaces_and_extracts_unit_scale() {
        let mut t = track(
            &[frame(
                1,
                0.,
                v(2., 3., 4.),
                Quaternion::new(),
                v(2., 2., 2.),
            )],
            0.,
            1.,
        );
        let a = BonePose {
            position: v(1., 0., 0.),
            ..BonePose::default()
        };
        t.set_bone_pose_adjustment(1, a).unwrap();
        assert_eq!(t.sample_bone(1, true).unwrap().position, v(4., 3., 4.));
        assert_eq!(t.sample_bone(1, true).unwrap().scale, v(1., 1., 1.));
        t.set_bone_pose_adjustment(1, BonePose::default()).unwrap();
        assert_eq!(t.sample_bone(1, true).unwrap().position, v(2., 3., 4.));
        assert_eq!(t.sample_bone(1, true).unwrap().scale, v(1., 1., 1.));
    }

    #[test]
    fn blend_normalizes_first_frame_then_uses_previous_pose() {
        let skin = skeleton(&["root"], vec![-1], vec![Matrix4f::new()]);
        let a = track(&[pos_frame(0, 0.0, 4.0)], 0.0, 0.2);
        let b = track(&[pos_frame(0, 0.0, 12.0)], 0.0, 0.3);
        let first = SkeletonPose::sample_blended(&skin, &[a.clone(), b.clone()]).unwrap();
        near(first.local_prs[0].position.x, 8.8);
        near(first.blend_weights[0], 1.0);
        let second =
            SkeletonPose::sample_blended_with_previous(&skin, &[a], Some(&first), true).unwrap();
        near(second.local_prs[0].position.x, 0.2 * 4.0 + 0.8 * 8.8);
        near(second.blend_weights[0], 0.2);
        let mut high = b;
        high.priority = 1;
        high.set_blend_weight(0.75);
        let low = track(&[pos_frame(0, 0.0, 4.0)], 0.0, 0.9);
        let over = SkeletonPose::sample_blended(&skin, &[high, low]).unwrap();
        near(over.local_prs[0].position.x, 10.0);
    }

    #[test]
    fn render_interpolation_rebuilds_parent_and_preserves_endpoints() {
        let skin = skeleton(&["root", "child"], vec![-1, 0], vec![Matrix4f::new(); 2]);
        let a = SkeletonPose::from_local(
            &skin,
            vec![
                BonePose {
                    position: v(0., 0., 0.),
                    ..BonePose::default()
                },
                BonePose {
                    position: v(2., 0., 0.),
                    ..BonePose::default()
                },
            ],
            vec![1.; 2],
        )
        .unwrap();
        let b = SkeletonPose::from_local(
            &skin,
            vec![
                BonePose {
                    position: v(4., 0., 0.),
                    ..BonePose::default()
                },
                BonePose {
                    position: v(2., 0., 0.),
                    ..BonePose::default()
                },
            ],
            vec![1.; 2],
        )
        .unwrap();
        let half = SkeletonPose::interpolate_render(&skin, &a, &b, 0.5).unwrap();
        near(half.model_transforms[1].m03, 4.);
        assert_eq!(
            SkeletonPose::interpolate_render(&skin, &a, &b, 0.)
                .unwrap()
                .model_transforms,
            a.model_transforms
        );
        assert_eq!(
            SkeletonPose::interpolate_render(&skin, &a, &b, 1.)
                .unwrap()
                .model_transforms,
            b.model_transforms
        );
        assert!(SkeletonPose::interpolate_render(&skin, &a, &b, f32::NAN).is_err());
    }

    #[test]
    fn root_motion_counter_and_unsupported_tracks() {
        use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::AnimationVariableSource;
        let skin = skeleton(&["root"], vec![-1], vec![Matrix4f::new()]);
        let mut t = track(
            &[frame(
                0,
                0.0,
                v(3.0, 2.0, -4.0),
                Quaternion::new(),
                v(1.0, 1.0, 1.0),
            )],
            0.0,
            1.0,
        );
        t.deferred_bone = Some(0);
        t.deferred_bone_axis = Some(BoneAxis::Y);
        t.update_keyframes(0.0, &AnimationVariableSource::default(), false)
            .unwrap();
        let pose = SkeletonPose::sample(&skin, &t).unwrap();
        // Preserve Java's axis convention literally: (-x,0,+z).
        assert_eq!(pose.local_prs[0].position, v(0.0, 2.0, -8.0));
        t.bone_mask_unported = true;
        assert!(SkeletonPose::sample(&skin, &t)
            .unwrap_err()
            .contains("UNPORTED"));
    }
}
