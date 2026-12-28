//! Real Human animation asset oracle, paired with tests/original_probe/HumanPoseProbe.java.
use std::{fmt::Write, path::Path};
use zomboid_engine::zombie::{
    core::skinnedmodel::{
        advancedanimation::animation_variable_source::AnimationVariableSource,
        animation::{
            animation_clips::AnimationClips, animation_player::AnimationPlayer,
            animation_track::AnimationTrack,
        },
    },
    zomboid_file_system::ZomboidFileSystem,
};

const HUMAN: &str = "media/models_X/Skinned/MaleBody.x";
const CLIPS: [&str; 3] = ["Bob_Idle", "Bob_Walk", "Bob_Run"];

pub fn humanpose(root: &Path) -> Result<String, String> {
    let fs = ZomboidFileSystem::init(root)?;
    let (clips, _) = AnimationClips::load_with_keyframes(&fs, "Human")?;
    let skinning = clips.skinning_data().ok_or("Human mesh has no skeleton")?;
    let mesh = clips
        .skinned_mesh()
        .ok_or("Human mesh has no skinned geometry")?;
    if mesh.elements.is_empty() {
        return Err("Human mesh has no triangles".into());
    }
    let vars = AnimationVariableSource::default();
    let mut out = String::new();
    writeln!(out, "HUMAN {HUMAN} bones={}", skinning.num_bones()).unwrap();
    for name in CLIPS {
        let clip = clips.get_full_required(name)?;
        for fraction in [0.0f32, 0.25, 0.625] {
            let time = clip.duration * fraction;
            let mut t = AnimationTrack::alloc(0);
            t.start_clip(clip.clone(), true, 5.0);
            t.set_blend_weight(1.0);
            t.move_current_time_value_to(time);
            t.update_keyframes(0.0, &vars, false)?;
            let mut player = AnimationPlayer::default();
            player.update_standard_pose_from_clips(&clips, &[t], true)?;
            let pose = player.standard_pose().ok_or("missing evaluated pose")?;
            let palette = player.standard_skin_transforms(skinning)?;
            writeln!(
                out,
                "POSE {name} {:x} {:x} {:x} frames={}",
                clip.duration.to_bits(),
                fraction.to_bits(),
                time.to_bits(),
                clip.get_keyframes().len()
            )
            .unwrap();
            for i in 0..skinning.num_bones() {
                for (label, m) in [
                    ("local", &pose.local_transforms[i]),
                    ("model", &pose.model_transforms[i]),
                    ("skin", &palette[i]),
                ] {
                    write!(out, "{label} {i}").unwrap();
                    for v in m.to_array() {
                        write!(out, " {:x}", v.to_bits()).unwrap();
                    }
                    out.push('\n');
                }
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("humanpose") if a.len() == 3 => humanpose(Path::new(&a[2])),
        _ => return None,
    })
}
