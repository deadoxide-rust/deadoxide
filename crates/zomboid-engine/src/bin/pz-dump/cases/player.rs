//! Differential dumps for the local-player work.
use std::fmt::Write;
use std::rc::Rc;
use zomboid_engine::java::JavaHashMap;
use zomboid_engine::org::lwjgl::util::vector::{
    matrix4f::Matrix4f, quaternion::Quaternion, vector3f::Vector3f,
};
use zomboid_engine::zombie::core::skinnedmodel::{
    advancedanimation::animation_variable_source::AnimationVariableSource,
    animation::{
        animation_clip::AnimationClip, animation_track::AnimationTrack, keyframe::Keyframe,
        pose::SkeletonPose,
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
    for bone in 0..3 {
        for k in 0..3 {
            let q = if k == 1 && bone == 1 {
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

pub fn bonepose() -> Result<String, String> {
    let mut out = String::new();
    let vars = AnimationVariableSource::default();
    for time in [0., 0.125, 0.25, 0.5, 0.75, 0.999] {
        for blend in [false, true] {
            let data = skeleton()?;
            let mut tracks = Vec::new();
            for v in 0..if blend { 2 } else { 1 } {
                let mut t = AnimationTrack::alloc(v as u32);
                t.start_clip(clip(v), true, 5.);
                t.set_blend_weight(if blend {
                    if v == 0 {
                        0.25
                    } else {
                        0.5
                    }
                } else {
                    1.
                });
                t.move_current_time_value_to(time);
                t.update_keyframes(0., &vars, false)?;
                tracks.push(t);
            }
            let p = SkeletonPose::sample_blended(&data, &tracks)?;
            let skin = p.skin_transforms(&data, &data)?;
            writeln!(out, "POSE {:x} {}", time.to_bits(), i32::from(blend))
                .map_err(|e| e.to_string())?;
            for i in 0..4 {
                for (name, m) in [
                    ("local", &p.local_transforms[i]),
                    ("model", &p.model_transforms[i]),
                    ("skin", &skin[i]),
                ] {
                    write!(out, "{name} {i}").map_err(|e| e.to_string())?;
                    for v in m.to_array() {
                        write!(out, " {:x}", v.to_bits()).map_err(|e| e.to_string())?;
                    }
                    out.push('\n');
                }
            }
        }
    }
    Ok(out)
}

pub fn skinning() -> Result<String, String> {
    use zomboid_engine::zombie::core::skinnedmodel::model::software_skinning::skin_vertex;
    let a = Matrix4f::new();
    let b = Matrix4f {
        m00: 0.,
        m01: -1.,
        m10: 1.,
        m11: 0.,
        m03: 2.,
        m13: -3.,
        ..a
    };
    let c = Matrix4f {
        m00: 2.,
        m11: 0.5,
        m22: -1.,
        m23: 4.,
        ..a
    };
    let mut out = String::new();
    for k in 0..20 {
        let weights = match k % 5 {
            0 => [1., 0., 0., 0.],
            1 => [0.25, 0.5, 0.125, 0.125],
            2 => [0.; 4],
            3 => [-0.5, 0.2, 0.4, 0.],
            _ => [0.1, 0.2, 0.3, 0.4],
        };
        let (p, n) = skin_vertex(
            Vector3f::of(k as f32 * 0.125, -(k as f32) * 0.25, 1.5),
            Vector3f::of(0.5, 0.75, -0.25),
            weights,
            [0, 1, 2, 1],
            &[a, b, c],
        )?;
        writeln!(
            out,
            "VERTEX {k} {:x} {:x} {:x} {:x} {:x} {:x}",
            p.x.to_bits(),
            p.y.to_bits(),
            p.z.to_bits(),
            n.x.to_bits(),
            n.y.to_bits(),
            n.z.to_bits()
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Shared constructor fields from the empty-descriptor headless Java fixture.
/// Registry number and visual/Lua side effects are outside this fixture's comparison.
pub fn playerinit() -> Result<String, String> {
    use zomboid_engine::java::Random;
    use zomboid_engine::zombie::characters::{
        player_runtime::{BareHandsIdentity, LocalPlayer, LocalPlayerSpawn},
        survivor_desc::SurvivorDesc,
    };
    use zomboid_engine::zombie::core::{
        random::rand_abstract::RandAbstract, skinnedmodel::visual::human_visual::HumanVisual,
    };
    let mut out = String::new();
    for seed in [0, 1, 42, 12345, -1] {
        for female in [false, true] {
            let mut rng = RandAbstract::new(Random::new(seed));
            let descriptor = SurvivorDesc {
                female,
                ..Default::default()
            };
            let p = LocalPlayer::new(
                &mut rng,
                LocalPlayerSpawn {
                    x: 8280,
                    y: 11670,
                    z: 0,
                    descriptor: Some(descriptor),
                    last_stand: false,
                },
                &mut 0,
                |r| BareHandsIdentity::create_plain(r, 0, None),
                |_, _| Ok(HumanVisual::default()),
                |_, _| Ok(()),
            )?;
            let m = &p.base.moving;
            let f = |v: f32| format!("{:x}", v.to_bits());
            let c = |i: usize| f(p.speak_colour[i] as f32 / 255.0);
            writeln!(
                out,
                "INIT {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} Base.BareHands",
                seed,
                i32::from(p.base.female),
                rng.id(),
                p.base.patience,
                f(m.x),
                f(m.y),
                f(m.z),
                f(p.next_x),
                f(p.next_y),
                f(p.last_x),
                f(p.last_y),
                f(p.base.health),
                p.base.forward_iso_direction().name(),
                f(p.base.forward_direction.x),
                f(p.base.forward_direction.y),
                c(0),
                c(1),
                c(2),
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerinit") if a.len() == 3 => playerinit(),
        Some("bonepose") if a.len() == 3 => bonepose(),
        Some("skinning") if a.len() == 3 => skinning(),
        _ => return None,
    })
}
