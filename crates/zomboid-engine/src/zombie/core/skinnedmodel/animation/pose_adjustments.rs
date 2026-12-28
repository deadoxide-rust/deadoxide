//! The opt-in Human twist and reparent stages of AnimationPlayer's standard animation path.
//! Java :1013-1038 skips reparented bones, :871-988 twists, :1184-1195 reblends
//! reparented bones in registration order, :1456-1463 finally builds model transforms.
use super::super::{
    animation_track::AnimationTrack,
    pose::{blend_bone, live_entries, BonePose, SkeletonPose},
};
use crate::org::lwjgl::util::vector::{
    matrix4f::Matrix4f, quaternion::Quaternion, vector3f::Vector3f,
};
use crate::zombie::core::{
    math::pz_math,
    skinnedmodel::{helper_functions, model::skinning_data::SkinningData},
};

pub const PLAYER_TWIST_BONES: [&str; 5] = [
    "Bip01_Pelvis",
    "Bip01_Spine",
    "Bip01_Spine1",
    "Bip01_Neck",
    "Bip01_Head",
];
pub const PLAYER_REPARENT_BONES: [(&str, &str); 6] = [
    ("Bip01_L_Thigh", "Bip01"),
    ("Bip01_R_Thigh", "Bip01"),
    ("Bip01_L_Clavicle", "Bip01_Spine1"),
    ("Bip01_R_Clavicle", "Bip01_Spine1"),
    ("Bip01_Prop1", "Bip01_R_Hand"),
    ("Bip01_Prop2", "Bip01_L_Hand"),
];

#[derive(Clone, Debug, Default)]
pub struct PoseAdjustments {
    pub twist_bones: Vec<String>,
    pub reparent_bones: Vec<(String, String)>,
    pub aiming: bool,
    /// AnimationPlayer.isRagdolling
    pub ragdolling: bool,
}

impl PoseAdjustments {
    pub fn player() -> Self {
        Self {
            twist_bones: PLAYER_TWIST_BONES.iter().map(|s| (*s).to_owned()).collect(),
            reparent_bones: PLAYER_REPARENT_BONES
                .iter()
                .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                .collect(),
            aiming: false,
            ragdolling: false,
        }
    }
}

fn index(skin: &SkinningData, name: &str) -> Result<usize, String> {
    skin.bone_indices
        .get(name)
        .copied()
        .filter(|&i| i >= 0 && (i as usize) < skin.num_bones())
        .map(|i| i as usize)
        .ok_or_else(|| format!("pose adjustment: missing bone {name}"))
}
fn parent(skin: &SkinningData, i: usize) -> Result<usize, String> {
    let p = skin.skeleton_hierarchy[i];
    if p < 0 || p as usize >= i {
        return Err(format!("pose adjustment: bone {i} has no valid parent"));
    }
    Ok(p as usize)
}

fn model_chain(
    skin: &SkinningData,
    i: usize,
    mut local: impl FnMut(usize) -> Result<Matrix4f, String>,
) -> Result<Matrix4f, String> {
    // The original on-demand getter associates left to right up the ancestor chain,
    // unlike the final top-down model transforms. This distinction affects float bits.
    let mut result = Matrix4f::new();
    let mut bone = i;
    loop {
        result = Matrix4f::mul(&result, &local(bone)?);
        if bone == 0 {
            break;
        }
        bone = parent(skin, bone)?;
    }
    Ok(result)
}
pub(in crate::zombie::core::skinnedmodel::animation) fn prs(m: &Matrix4f) -> BonePose {
    let mut rotation = Quaternion::new();
    rotation.set_from_matrix(m);
    BonePose {
        position: Vector3f::of(m.m03, m.m13, m.m23),
        rotation,
        scale: Vector3f::of(1., 1., 1.),
    }
}
pub(super) fn axis_angle(axis: Vector3f, angle: f32) -> Quaternion {
    let n = axis.length();
    let s = (crate::java_fdlibm::sin(0.5 * f64::from(angle)) / f64::from(n)) as f32;
    Quaternion::of(
        axis.x * s,
        axis.y * s,
        axis.z * s,
        crate::java_fdlibm::cos(0.5 * f64::from(angle)) as f32,
    )
}
fn cross(a: Vector3f, b: Vector3f) -> Vector3f {
    Vector3f::of(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}
fn dot(a: Vector3f, b: Vector3f) -> f32 {
    a.x * b.x + a.y * b.y + a.z * b.z
}
fn normalize(v: Vector3f) -> Result<Vector3f, String> {
    let len = v.length();
    if len == 0. || !len.is_finite() {
        return Err("pose adjustment: degenerate direction".into());
    }
    // LWJGL Vector.normalise -> scale(1.0F/length).
    let s = 1. / len;
    Ok(Vector3f::of(v.x * s, v.y * s, v.z * s))
}
fn transform_q(mut q: Quaternion, p: Vector3f) -> Result<Vector3f, String> {
    q.normalise()?;
    let v = Vector3f::of(q.x, q.y, q.z);
    let s = q.w;
    let s2 = s * s;
    let v2 = v.x * v.x + v.y * v.y + v.z * v.z;
    let c = cross(v, p);
    let d = dot(p, v);
    Ok(Vector3f::of(
        (s2 - v2) * p.x + 2. * s * c.x + 2. * v.x * d,
        (s2 - v2) * p.y + 2. * s * c.y + 2. * v.y * d,
        (s2 - v2) * p.z + 2. * s * c.z + 2. * v.z * d,
    ))
}
pub(super) fn rotation_matrix(mut q: Quaternion) -> Matrix4f {
    // HelperFunctions.CreateFromQuaternion, not CreateFromQuaternionPositionScale.
    let n = q.length_squared();
    if (n > 0. && n < 0.99999) || n > 1.00001 {
        let s = 1. / (f64::from(n).sqrt() as f32);
        q.x *= s;
        q.y *= s;
        q.z *= s;
        q.w *= s;
    }
    let (xx, xy, xz, wx) = (q.x * q.x, q.x * q.y, q.x * q.z, q.x * q.w);
    let (yy, yz, wy, zz, wz) = (q.y * q.y, q.y * q.z, q.y * q.w, q.z * q.z, q.w * q.z);
    Matrix4f {
        m00: 1. - 2. * (yy + zz),
        m10: 2. * (xy - wz),
        m20: 2. * (xz + wy),
        m01: 2. * (xy + wz),
        m11: 1. - 2. * (xx + zz),
        m21: 2. * (yz - wx) * 1.,
        m02: 2. * (xz - wy),
        m12: 2. * (yz + wx),
        m22: 1. - 2. * (xx + yy),
        ..Matrix4f::new()
    }
    .transpose()
}

fn desired_twist(
    skin: &SkinningData,
    local: &[Matrix4f],
    head: usize,
    angle: f32,
) -> Result<Quaternion, String> {
    let parent_model = model_chain(skin, parent(skin, head)?, |i| Ok(local[i]))?;
    if Matrix4f::invert(&parent_model).is_none() {
        return Ok(Quaternion::new());
    }
    let head_model = model_chain(skin, head, |i| Ok(local[i]))?;
    let desired = transform_q(
        axis_angle(Vector3f::of(0., 1., 0.), angle),
        Vector3f::of(0., 0., 1.),
    )?;
    let current = normalize(Vector3f::of(
        head_model.m00 * 0. + head_model.m01 * 0. + -head_model.m02,
        0.,
        head_model.m20 * 0. + head_model.m21 * 0. + -head_model.m22,
    ))?;
    let axis = cross(desired, current);
    if pz_math::equal_default(axis.length_squared(), 0.) {
        return Ok(Quaternion::new());
    }
    let axis = normalize(axis)?;
    let angle =
        crate::java_fdlibm::acos(f64::from(pz_math::clamp(dot(desired, current), -1., 1.))) as f32;
    Ok(axis_angle(axis, -angle))
}

fn apply_twist(
    skin: &SkinningData,
    pose: &mut SkeletonPose,
    bone: usize,
    step: Quaternion,
) -> Result<(), String> {
    let parent_model = model_chain(skin, parent(skin, bone)?, |i| Ok(pose.local_transforms[i]))?;
    let Some(inv) = Matrix4f::invert(&parent_model) else {
        return Ok(());
    };
    let mut m = model_chain(skin, bone, |i| Ok(pose.local_transforms[i]))?;
    let (x, y, z) = (m.m03, m.m13, m.m23);
    m.m03 = 0.;
    m.m13 = 0.;
    m.m23 = 0.;
    m = Matrix4f::mul(&m, &rotation_matrix(step));
    m.m03 = x;
    m.m13 = y;
    m.m23 = z;
    let local = Matrix4f::mul(&m, &inv);
    // BoneTransform.mul keeps this matrix valid. Decompose for later getPRS/blending,
    // but do not reconstruct the matrix from its quaternion (rounding would differ).
    pose.local_transforms[bone] = local;
    pose.local_prs[bone] = prs(&local);
    Ok(())
}

fn reparent_sample(
    skin: &SkinningData,
    local: &[Matrix4f],
    bone: usize,
    new_parent: usize,
    track: &AnimationTrack,
    interpolate: bool,
) -> Result<BonePose, String> {
    // Original getTrackTransform special-cases SkeletonBone.Bip01 (index 0).
    if bone == 0 {
        return track.sample_bone(bone, interpolate);
    }
    let old_parent = parent(skin, bone)?;
    let sample =
        |i| -> Result<Matrix4f, String> { Ok(track.sample_bone(i, interpolate)?.matrix()) };
    let pa = sample(bone)?;
    let ma = model_chain(skin, old_parent, |i| Ok(local[i]))?;
    let ma_inv = Matrix4f::invert(&ma).ok_or("pose reparent: singular current parent")?;
    let mb = model_chain(skin, new_parent, |i| Ok(local[i]))?;
    let uma = model_chain(skin, old_parent, sample)?;
    let umb = model_chain(skin, new_parent, sample)?;
    let umb_inv = Matrix4f::invert(&umb).ok_or("pose reparent: singular unweighted new parent")?;
    let result = Matrix4f::mul(&pa, &uma);
    let result = Matrix4f::mul(&result, &umb_inv);
    let result = Matrix4f::mul(&result, &mb);
    let result = Matrix4f::mul(&result, &ma_inv);
    Ok(prs(&result))
}

/// SkeletonBone.Bip01.index()
const BIP01: usize = 1;

/// AnimationPlayer.getTrackTransform of a bone that is not reparented. A track that starts while the character ragdolls
/// keeps Bip01 where it is first seen at the origin (`KeepAtOrigin`, a debug option that is on), for its whole life.
fn track_transform(
    skin: &SkinningData,
    track: &AnimationTrack,
    bone: usize,
    interpolate: bool,
    ragdolling: bool,
) -> Result<BonePose, String> {
    let mut pose = track.sample_bone(bone, interpolate)?;
    if bone == BIP01 && !track.is_ragdoll() {
        let adjustment = match track.initial_adjustment.get() {
            Some(a) => a,
            None => {
                let mut a = Vector3f::of(0.0, 0.0, 0.0);
                if ragdolling {
                    let m = model_chain(skin, BIP01, |i| {
                        Ok(track.sample_bone(i, interpolate)?.matrix())
                    })?;
                    a = Vector3f::of(a.x - m.m03, a.y - m.m13, a.z - m.m23);
                }
                track.initial_adjustment.set(Some(a));
                a
            }
        };
        pose.position.x += adjustment.x;
        pose.position.y -= adjustment.z;
    }
    Ok(pose)
}

/// The ordinary blend and both visual stages, in the original order. Missing
/// configured bindings and singular reparent inverses are explicit errors.
/// No ragdoll/parent player/debug override or per-bone diagnostic twist scalar.
#[allow(clippy::too_many_arguments)] // the Java signature plus the state passed explicitly instead of singletons
pub fn sample_adjusted_pose(
    skin: &SkinningData,
    tracks: &[AnimationTrack],
    previous: Option<&SkeletonPose>,
    interpolate: bool,
    counter: Option<usize>,
    adjustments: &PoseAdjustments,
    allows_twist: bool,
    shoulder_angle: f32,
    shoulder_weight: f32,
) -> Result<SkeletonPose, String> {
    let n = skin.num_bones();
    if n == 0
        || n > 60
        || skin.skeleton_hierarchy[0] != -1
        || previous.is_some_and(|p| {
            p.local_prs.len() != n || p.local_transforms.len() != n || p.blend_weights.len() != n
        })
    {
        return Err("pose adjustment: invalid skeleton/history".into());
    }
    for i in 1..n {
        parent(skin, i)?;
    }
    let pairs = adjustments
        .reparent_bones
        .iter()
        .map(|(a, b)| Ok((index(skin, a)?, index(skin, b)?)))
        .collect::<Result<Vec<_>, String>>()?;
    let entries = live_entries(tracks, previous.is_none(), counter)?;
    let mut pose = match previous {
        Some(p) => p.clone(),
        None => SkeletonPose::from_local(skin, vec![BonePose::default(); n], vec![0.; n])?,
    };
    if !entries.is_empty() {
        for i in 0..n {
            if pairs.iter().any(|&(a, _)| a == i) {
                continue;
            }
            let (mut key, w) = blend_bone(
                &entries,
                i,
                previous.map(|p| p.local_prs[i]),
                counter,
                |t| track_transform(skin, t, i, interpolate, adjustments.ragdolling),
            )?;
            pose.local_transforms[i] = key.matrix();
            pose.local_prs[i] = key;
            pose.blend_weights[i] = w;
        }
    }
    if allows_twist && !adjustments.twist_bones.is_empty() {
        if adjustments.twist_bones.len() < 2
            || !shoulder_angle.is_finite()
            || !shoulder_weight.is_finite()
        {
            return Err("pose adjustment: invalid player twist chain/angle/weight".into());
        }
        let bones = adjustments
            .twist_bones
            .iter()
            .map(|name| index(skin, name))
            .collect::<Result<Vec<_>, _>>()?;
        let head = bones.len() - 1;
        let shoulder = adjustments
            .twist_bones
            .iter()
            .position(|name| name.eq_ignore_ascii_case("Bip01_Spine1"))
            .unwrap_or_else(|| head.checked_sub(2).unwrap_or(head));
        let desired = desired_twist(skin, &pose.local_transforms, bones[head], shoulder_angle)?;
        let step =
            helper_functions::slerp(&Quaternion::new(), &desired, shoulder_weight / head as f32);
        for &i in &bones[..head] {
            apply_twist(skin, &mut pose, i, step)?;
        }
        apply_twist(
            skin,
            &mut pose,
            bones[if adjustments.aiming { shoulder } else { head }],
            step,
        )?;
    }
    // Java clears boneTransformsNeedFirstFrame immediately after the base pass.
    // Reparent blend therefore uses the still-existing local transform even on
    // the first active frame. The current pose (including twist) feeds each pair.
    for (bone, new_parent) in pairs {
        let prior = if previous.is_some() || !entries.is_empty() {
            Some(pose.local_prs[bone])
        } else {
            None
        };
        let (mut key, w) = blend_bone(&entries, bone, prior, counter, |t| {
            reparent_sample(
                skin,
                &pose.local_transforms,
                bone,
                new_parent,
                t,
                interpolate,
            )
        })?;
        pose.local_transforms[bone] = key.matrix();
        pose.local_prs[bone] = key;
        pose.blend_weights[bone] = w;
    }
    pose.model_transforms[0] = pose.local_transforms[0];
    for i in 1..n {
        pose.model_transforms[i] = Matrix4f::mul(
            &pose.local_transforms[i],
            &pose.model_transforms[parent(skin, i)?],
        );
    }
    Ok(pose)
}

#[cfg(test)]
mod tests {
    use super::super::super::{animation_clip::AnimationClip, keyframe::Keyframe};
    use super::*;
    use crate::java::JavaHashMap;
    use std::rc::Rc;

    fn skeleton() -> SkinningData {
        let mut names = JavaHashMap::default();
        for (i, name) in ["root", "shoulder", "head", "prop"].into_iter().enumerate() {
            names.put(name.to_owned(), i as i32);
        }
        SkinningData::new(
            JavaHashMap::default(),
            vec![Matrix4f::new(); 4],
            vec![Matrix4f::new(); 4],
            &[Matrix4f::new(); 4],
            vec![-1, 0, 1, 0],
            names,
        )
        .unwrap()
    }
    fn track() -> AnimationTrack {
        let keys: Vec<_> = (0..4)
            .map(|bone| {
                let mut k = Keyframe::with(
                    &Vector3f::of(0., bone as f32, 0.),
                    &Quaternion::new(),
                    &Vector3f::of(1., 1., 1.),
                );
                k.bone = bone;
                k.time = 0.;
                k
            })
            .collect();
        let mut t = AnimationTrack::alloc(0);
        t.start_clip(
            Rc::new(AnimationClip::new(1., &keys, "test", true)),
            true,
            5.,
        );
        t.set_blend_weight(1.);
        t
    }
    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{a} != {b}");
    }

    #[test]
    fn twist_preserves_model_pivot_and_aiming_changes_final_bone() {
        let skin = skeleton();
        let tracks = [track()];
        let mut cfg = PoseAdjustments {
            twist_bones: vec!["shoulder".into(), "head".into(), "prop".into()],
            ..Default::default()
        };
        let mut pose = SkeletonPose::sample_blended(&skin, &tracks).unwrap();
        let before = model_chain(&skin, 1, |i| Ok(pose.local_transforms[i])).unwrap();
        apply_twist(
            &skin,
            &mut pose,
            1,
            axis_angle(Vector3f::of(0., 1., 0.), 0.4),
        )
        .unwrap();
        let after = model_chain(&skin, 1, |i| Ok(pose.local_transforms[i])).unwrap();
        near(before.m03, after.m03);
        near(before.m13, after.m13);
        near(before.m23, after.m23);
        assert!((after.m02 - before.m02).abs() > 0.1);
        let normal =
            sample_adjusted_pose(&skin, &tracks, None, true, None, &cfg, true, 0.5, 0.5).unwrap();
        cfg.aiming = true;
        let aimed =
            sample_adjusted_pose(&skin, &tracks, None, true, None, &cfg, true, 0.5, 0.5).unwrap();
        // Fallback shoulder = head index - 2, i.e. "shoulder". Aiming
        // applies the last step there instead of the last bone ("prop").
        assert!((normal.local_transforms[3].m02 - aimed.local_transforms[3].m02).abs() > 0.01);
        assert!((normal.local_transforms[1].m02).abs() > 0.01);
    }

    #[test]
    fn reparent_tracks_original_relative_transform_to_twisted_parent() {
        let skin = skeleton();
        let t = track();
        let plain = SkeletonPose::sample(&skin, &t).unwrap();
        let mut local = plain.local_transforms.clone();
        // Current blended new parent moved by +2 along X, old parent unchanged.
        local[1].m03 += 2.;
        let sample = reparent_sample(&skin, &local, 3, 1, &t, true).unwrap();
        near(sample.position.x, 2.);
        near(sample.position.y, 3.);
        let cfg = PoseAdjustments {
            reparent_bones: vec![("prop".into(), "shoulder".into())],
            ..Default::default()
        };
        let result =
            sample_adjusted_pose(&skin, &[t], None, true, None, &cfg, false, 0., 1.).unwrap();
        near(result.local_prs[3].position.y, 3.);
        assert_eq!(result.blend_weights[3], 1.);
    }
}
