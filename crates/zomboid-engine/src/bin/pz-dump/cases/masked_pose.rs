//! Original layered bone-mask and counter-rotation pose oracle (MaskedPoseProbe).
use std::{fmt::Write, rc::Rc};
use zomboid_engine::java::JavaHashMap;
use zomboid_engine::org::lwjgl::util::vector::{
    matrix4f::Matrix4f, quaternion::Quaternion, vector3f::Vector3f,
};
use zomboid_engine::zombie::core::skinnedmodel::{
    advancedanimation::{
        anim_bone_weight::AnimBoneWeight, animation_variable_source::AnimationVariableSource,
    },
    animation::{
        animation_clip::AnimationClip, animation_track::AnimationTrack, bone_axis::BoneAxis,
        keyframe::Keyframe, pose::SkeletonPose,
    },
    model::skinning_data::SkinningData,
};

// Identical fixture to BonePoseProbe.skeleton()/clip(), kept independent of the
// private functions in the shared Rust pz-dump-player module.
fn skeleton() -> Result<SkinningData, String> {
    let mut names = JavaHashMap::default();
    let offsets: Vec<_> = (0..4)
        .map(|i| {
            names.put(format!("Bone{i}"), i);
            Matrix4f {
                m30: -(i as f32),
                m31: i as f32 * 0.5,
                ..Matrix4f::new()
            }
        })
        .collect();
    SkinningData::new(
        JavaHashMap::default(),
        vec![Matrix4f::new(); 4],
        vec![Matrix4f::new(); 4],
        &offsets,
        vec![-1, 0, 1, 0],
        names,
    )
}
fn clip(variant: i32, mixed_root_rotation: bool) -> Rc<AnimationClip> {
    let mut keys = Vec::new();
    for bone in 0..3 {
        for k in 0..3 {
            let q = if mixed_root_rotation && k == 1 && bone == 0 {
                Quaternion::of(0.18257418, 0.36514837, 0.5477226, 0.73029673)
            } else if k == 1 && bone == 1 {
                Quaternion::of(0., 0., 0.70710677, 0.70710677)
            } else {
                Quaternion::new()
            };
            let mut f = Keyframe::with(
                &Vector3f::of(
                    (bone + k + variant) as f32,
                    bone as f32 - k as f32 * 0.5,
                    variant as f32 * 0.25,
                ),
                &q,
                &Vector3f::of(1., 1., 1.),
            );
            f.bone = bone;
            f.bone_name = Some(format!("Bone{bone}"));
            f.time = k as f32 * 0.5;
            keys.push(f);
        }
    }
    Rc::new(AnimationClip::new(
        1.,
        &keys,
        &format!("synthetic{variant}"),
        true,
    ))
}
fn binding(name: &str, weight: f32, include_descendants: bool) -> AnimBoneWeight {
    AnimBoneWeight {
        bone_name: Some(name.to_owned()),
        weight,
        include_descendants,
    }
}

pub fn maskedpose() -> Result<String, String> {
    let vars = AnimationVariableSource::default();
    let mut out = String::new();
    let weights = [
        [0.25, 0.5, 0.75, 0.5, 0.625],
        [0.125, 0.25, 0.375, 0.125, 0.5],
        [0.5, 0.75, 0.875, 0.625, 0.25],
    ];
    let times = [0.125f32, 0.625, 0.875];
    for counter in [-1i32, 1, 0] {
        let skinning = skeleton()?;
        let mut tracks = Vec::new();
        for i in 0..5 {
            let mut t = AnimationTrack::alloc(i as u32);
            t.start_clip(clip(i as i32, counter == 0), true, 5.);
            t.layer_depth = [0, 0, 1, 2, 1][i];
            t.priority = if i == 4 {
                4
            } else if i == 0 {
                1
            } else {
                0
            };
            match i {
                2 => t.init_bone_weights(
                    &skinning,
                    &[
                        binding("Bone1", 0.5, true),
                        binding("Bone2", 0.75, false),
                        binding("Bone1", 0.25, false),
                    ],
                )?,
                3 => t.init_bone_weights(
                    &skinning,
                    &[
                        binding("Bone0", 0.25, false),
                        binding("Bone2", 1., false),
                        binding("Bone3", 0.5, false),
                    ],
                )?,
                4 => t.init_bone_weights(&skinning, &[])?,
                _ => {}
            }
            if counter >= 0 && (i == 1 || i == 2) {
                t.deferred_bone = Some(counter);
                t.deferred_bone_axis = Some(if counter == 1 {
                    BoneAxis::Z
                } else {
                    BoneAxis::Y
                });
                t.use_deferred_rotation = true;
            }
            write!(out, "MASK {counter} {i} {}", t.layer_depth).unwrap();
            for b in 0..4 {
                write!(out, " {:x}", t.get_bone_weight(b)?.to_bits()).unwrap();
            }
            writeln!(out, " {:x}", t.get_deferred_bone_weight()?.to_bits()).unwrap();
            tracks.push(t);
        }
        let mut previous = None;
        for (frame, time) in times.into_iter().enumerate() {
            for (i, t) in tracks.iter_mut().enumerate() {
                t.set_blend_weight(weights[frame][i]);
                t.move_current_time_value_to(time);
                t.update_keyframes(0., &vars, false)?;
            }
            let pose = SkeletonPose::sample_bound_pose(
                &skinning,
                &tracks,
                previous.as_ref(),
                true,
                usize::try_from(counter).ok(),
            )?;
            let skin = pose.skin_transforms(&skinning, &skinning)?;
            writeln!(out, "POSE {counter} {frame} {:x}", time.to_bits()).unwrap();
            for b in 0..4 {
                writeln!(out, "weight {b} {:x}", pose.blend_weights[b].to_bits()).unwrap();
                for (label, m) in [
                    ("local", &pose.local_transforms[b]),
                    ("model", &pose.model_transforms[b]),
                    ("skin", &skin[b]),
                ] {
                    write!(out, "{label} {b}").unwrap();
                    for v in m.to_array() {
                        write!(out, " {:x}", v.to_bits()).unwrap();
                    }
                    out.push('\n');
                }
            }
            previous = Some(pose);
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("maskedpose") if a.len() == 3 => maskedpose(),
        _ => return None,
    })
}
