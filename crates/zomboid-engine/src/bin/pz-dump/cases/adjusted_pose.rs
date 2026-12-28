//! Differential companion of AdjustedPoseProbe.java.
use std::{fmt::Write, rc::Rc};
use zomboid_engine::java::JavaHashMap;
use zomboid_engine::org::lwjgl::util::vector::{
    matrix4f::Matrix4f, quaternion::Quaternion, vector3f::Vector3f,
};
use zomboid_engine::zombie::core::skinnedmodel::{
    advancedanimation::animation_variable_source::AnimationVariableSource,
    animation::{
        animation_clip::AnimationClip,
        animation_player::pose_adjustments::{sample_adjusted_pose, PoseAdjustments},
        animation_track::AnimationTrack,
        keyframe::Keyframe,
    },
    model::skinning_data::SkinningData,
};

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
fn clip(variant: i32) -> Rc<AnimationClip> {
    let mut keys = Vec::new();
    for bone in 0..4 {
        for k in 0..3 {
            let q = if bone == 1 && k == 1 {
                Quaternion::of(0., 0.38268343, 0., 0.9238795)
            } else if bone == 2 && (k == 1 || variant == 1) {
                Quaternion::of(0.18257418, 0.36514837, 0.5477226, 0.73029673)
            } else {
                Quaternion::new()
            };
            let mut f = Keyframe::with(
                &Vector3f::of(
                    bone as f32 * 0.25 + variant as f32 * 0.5,
                    bone as f32 * 0.5 + k as f32 * 0.25,
                    k as f32 * 0.125 - variant as f32 * 0.25,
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
        &format!("adjusted{variant}"),
        true,
    ))
}
pub fn adjustedpose() -> Result<String, String> {
    let mut out = String::new();
    let vars = AnimationVariableSource::default();
    let times = [0.125f32, 0.375, 0.625];
    let weights = [[0.25, 0.5], [0.125, 0.25], [0.75, 0.5]];
    let angles = [0.35f32, -0.4, 0.75];
    for mode in 0..3 {
        let skinning = skeleton()?;
        let cfg = PoseAdjustments {
            twist_bones: if mode != 1 {
                vec!["Bone1".into(), "Bone2".into()]
            } else {
                vec![]
            },
            reparent_bones: if mode != 0 {
                vec![("Bone3".into(), "Bone2".into())]
            } else {
                vec![]
            },
            aiming: false,
            ragdolling: false,
        };
        let mut tracks = Vec::new();
        for i in 0..2 {
            let mut t = AnimationTrack::alloc(i as u32);
            t.start_clip(clip(i), true, 5.);
            tracks.push(t);
        }
        let mut previous = None;
        for (frame, time) in times.into_iter().enumerate() {
            for (i, t) in tracks.iter_mut().enumerate() {
                t.set_blend_weight(weights[frame][i]);
                t.move_current_time_value_to(time);
                t.update_keyframes(0., &vars, false)?;
            }
            let pose = sample_adjusted_pose(
                &skinning,
                &tracks,
                previous.as_ref(),
                true,
                None,
                &cfg,
                true,
                angles[frame],
                0.65,
            )?;
            let skin = pose.skin_transforms(&skinning, &skinning)?;
            writeln!(
                out,
                "POSE {mode} {frame} {:x} {:x}",
                time.to_bits(),
                angles[frame].to_bits()
            )
            .unwrap();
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
        Some("adjustedpose") if a.len() == 3 => adjustedpose(),
        _ => return None,
    })
}
