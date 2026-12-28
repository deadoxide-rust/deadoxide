//! zombie.core.skinnedmodel.shader.Shader: the light uniforms of a character's model (`startCharacter`, `setLights`,
//! `setLight`). Ported from the decompiled text; the uniforms go to the GPU, so no oracle prints them (unit tests use
//! hand-computed values).

use crate::org::lwjgl::util::vector::vector3f::Vector3f;
use crate::zombie::core::skinnedmodel::model::model_instance::EffectLight;

/// `basicEffect.frag`'s light uniforms for one model: `AmbientColour`, `LightNDirection`, `LightNColour` (N = 0..4).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModelLightUniforms {
    pub ambient: [f32; 3],
    pub direction: [[f32; 3]; 5],
    pub colour: [[f32; 3]; 5],
}

/// zombie.core.skinnedmodel.shader.Shader.setLight (the 13-argument form, for a character; a vehicle gets the same
/// vector): the light's direction in the model's space (from the model's position `offset`, turned by
/// `-animPlayerAngle` unless it is NaN, y and z swapped, x negated) and its colour scaled by `1 - dist / rad` clamped to
/// [0, 1]. A black light or one with `rad <= 0` gives the direction (0, 1, 0) and black.
#[allow(clippy::too_many_arguments)]
pub fn set_light(
    x: f32,
    y: f32,
    z: f32,
    r: f32,
    g: f32,
    b: f32,
    rad: f32,
    anim_player_angle: f32,
    offset: [f32; 3],
) -> ([f32; 3], [f32; 3]) {
    if r + g + b == 0.0 || rad <= 0.0 {
        return ([0.0, 1.0, 0.0], [0.0; 3]);
    }
    let mut vec = Vector3f::of(x, y, z);
    if !anim_player_angle.is_nan() {
        vec.x -= offset[0];
        vec.y -= offset[1];
        vec.z -= offset[2];
    }
    let dist = vec.length();
    if dist < 1.0e-4 {
        vec.set(0.0, 0.0, 1.0);
    } else {
        normalise(&mut vec);
    }
    if !anim_player_angle.is_nan() {
        let radians = f64::from(-anim_player_angle);
        let (vx, vy) = (f64::from(vec.x), f64::from(vec.y));
        vec.x = (vx * radians.cos() - vy * radians.sin()) as f32;
        vec.y = (vx * radians.sin() + vy * radians.cos()) as f32;
    }
    std::mem::swap(&mut vec.y, &mut vec.z);
    if vec.length() < 1.0e-4 {
        vec.set(0.0, 1.0, 0.0);
    }
    normalise(&mut vec);
    let del = (1.0 - dist / rad).clamp(0.0, 1.0);
    let colour = [
        (r * del).clamp(0.0, 1.0),
        (g * del).clamp(0.0, 1.0),
        (b * del).clamp(0.0, 1.0),
    ];
    ([-vec.x, vec.y, vec.z], colour)
}

/// org.lwjgl.util.vector.Vector.normalise: scaled by `1 / length` (a zero vector, which the original rejects, stays).
fn normalise(v: &mut Vector3f) {
    let len = v.length();
    if len != 0.0 {
        let l = 1.0 / len;
        v.x *= l;
        v.y *= l;
        v.z *= l;
    }
}

/// zombie.core.skinnedmodel.shader.Shader.startCharacter's light part: `setLights(slotData, 5)` over
/// `ModelSlotRenderData.effectLights` (the player data's `effectLightsMain`) and `setAmbient(ambient * 0.45)`
/// (`ignoreLighting`: white). `position` is `ModelSlotRenderData.x/y/z`, `anim_player_angle` its `animPlayerAngle`
/// (`AnimationPlayer.getRenderedAngle`).
pub fn character_lights(
    effect_lights: &[EffectLight; 5],
    ambient: [f32; 3],
    anim_player_angle: f32,
    position: [f32; 3],
    ignore_lighting: bool,
) -> ModelLightUniforms {
    let mut u = ModelLightUniforms {
        ambient: if ignore_lighting {
            [1.0; 3]
        } else {
            [ambient[0] * 0.45, ambient[1] * 0.45, ambient[2] * 0.45]
        },
        ..Default::default()
    };
    for (i, el) in effect_lights.iter().enumerate() {
        let (d, c) = set_light(
            el.x,
            el.y,
            el.z,
            el.r,
            el.g,
            el.b,
            el.radius as f32,
            anim_player_angle,
            position,
        );
        u.direction[i] = d;
        u.colour[i] = c;
    }
    u
}

/// zombie.core.skinnedmodel.advancedanimation.AnimatedModel.DoRender's lights for a model that never had
/// `setAmbient`/`setLights` called (UI3DModel: the character creation preview): the five lights cleared, no result
/// lights (their radius is 0), `outside` true by default, so lights 3 and 4 sit at the lights' origin (0, 0, 0) +-2
/// one level up with the default white ambient times 1.7 / 4, radius 5000; `setAmbient(ambient * 0.45)`.
pub fn ui_model_lights(anim_player_angle: f32) -> ModelLightUniforms {
    let mut u = ModelLightUniforms {
        ambient: [0.45; 3],
        ..Default::default()
    };
    for i in 0..5 {
        let (d, c) = set_light(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, f32::NAN, [0.0; 3]);
        u.direction[i] = d;
        u.colour[i] = c;
    }
    let ambient = 1.0f32 * 1.7 / 4.0;
    for (i, s) in [(3, -2.0f32), (4, 2.0f32)] {
        let (d, c) = set_light(
            s,
            s,
            1.0,
            ambient,
            ambient,
            ambient,
            5000.0,
            anim_player_angle,
            [0.0; 3],
        );
        u.direction[i] = d;
        u.colour[i] = c;
    }
    u
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white light 2 tiles east of a model facing angle 0, radius 4: model-space direction (-1, 0, 0) after the
    /// x negation, colour 1 - 2/4 = 0.5. Off lights (black or radius <= 0) point up with no colour.
    #[test]
    fn a_light_east_of_the_model() {
        let (d, c) = set_light(12.0, 5.0, 0.0, 1.0, 1.0, 1.0, 4.0, 0.0, [10.0, 5.0, 0.0]);
        assert_eq!(d, [-1.0, 0.0, 0.0]);
        assert_eq!(c, [0.5, 0.5, 0.5]);
        assert_eq!(
            set_light(12.0, 5.0, 0.0, 0.0, 0.0, 0.0, 4.0, 0.0, [10.0, 5.0, 0.0]),
            ([0.0, 1.0, 0.0], [0.0; 3])
        );
        assert_eq!(
            set_light(12.0, 5.0, 0.0, 1.0, 1.0, 1.0, -1.0, 0.0, [10.0, 5.0, 0.0]),
            ([0.0, 1.0, 0.0], [0.0; 3])
        );
    }

    /// A light straight above (iso z up) becomes the model's +y after the y/z swap, whatever the angle; one a full
    /// radius away is black.
    #[test]
    fn above_is_model_up() {
        let (d, c) = set_light(3.0, 4.0, 2.0, 0.5, 0.5, 0.5, 8.0, 1.3, [3.0, 4.0, 0.0]);
        assert!(
            (d[0]).abs() < 1e-6 && (d[1] - 1.0).abs() < 1e-6 && d[2].abs() < 1e-6,
            "{d:?}"
        );
        assert_eq!(c, [0.375, 0.375, 0.375]);
        let (_, c) = set_light(3.0, 12.0, 0.0, 1.0, 1.0, 1.0, 8.0, 0.0, [3.0, 4.0, 0.0]);
        assert_eq!(c, [0.0; 3]);
    }
}
