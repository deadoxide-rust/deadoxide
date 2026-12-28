//! The exercise clips with the player's bone bindings, paired with tests/original_probe/ExercisePoseProbe.java.
use std::{fmt::Write, path::Path};
use zomboid_engine::zombie::{
    core::skinnedmodel::{
        advancedanimation::animation_variable_source::AnimationVariableSource,
        animation::{
            animation_clips::AnimationClips, animation_player::AnimationPlayer,
            animation_track::AnimationTrack,
        },
    },
    iso::vector2::Vector2,
    zomboid_file_system::ZomboidFileSystem,
};

fn exercisepose(root: &Path) -> Result<String, String> {
    let fs = ZomboidFileSystem::init(root)?;
    let (clips, _) = AnimationClips::load_with_keyframes(&fs, "Human")?;
    let vars = AnimationVariableSource::default();
    let mut out = String::new();
    for name in [
        "Bob_Burpees",
        "Bob_PushUp_Loop",
        "Bob_SitUp_Loop",
        "Bob_SquatLoop",
    ] {
        let clip = clips.get_full_required(name)?;
        for degrees in [0.0f32, 10.0] {
            let mut player = AnimationPlayer::default();
            player.enable_player_pose_adjustments();
            player.update_forward_direction(Vector2::new(1.0, 0.0), degrees != 0.0, 0.75);
            player.shoulder_twist_angle = (std::f64::consts::PI / 180.0) as f32 * degrees;
            let mut t = AnimationTrack::alloc(0);
            t.start_clip(clip.clone(), true, 5.0);
            t.set_blend_weight(1.0);
            let mut tracks = [t];
            let mut frame = 0;
            while frame as f32 / 30.0 < clip.duration {
                tracks[0].move_current_time_value_to(frame as f32 / 30.0);
                tracks[0].update_keyframes(0.0, &vars, false)?;
                let pose = player.update_standard_pose_from_clips(&clips, &tracks, true)?;
                writeln!(out, "POSE {name} {:x} {frame}", degrees.to_bits()).unwrap();
                for (i, m) in pose.model_transforms.iter().enumerate() {
                    write!(out, "model {i}").unwrap();
                    for v in m.to_array() {
                        write!(out, " {:x}", v.to_bits()).unwrap();
                    }
                    out.push('\n');
                }
                frame += 1;
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("exercisepose") if a.len() == 3 => exercisepose(Path::new(&a[2])),
        _ => return None,
    })
}
