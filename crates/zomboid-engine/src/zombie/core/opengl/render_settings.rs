//! zombie.core.opengl.RenderSettings: the per-player render settings (colour modifiers, ambient, night, desaturation) the
//! original derives from the climate every frame, and `zombie.GameTime.getSkyLightLevel`, which packs them into the sky colour
//! that `LightingJNI.stateEndFrame` hands to `Lighting64.dll` (`lighting_colour::colour_pass`'s `sky` argument).
//!
//! Ported from the decompiled text; no oracle covers it (the headless probes have no climate). PLACEHOLDER inputs the caller
//! cannot give yet: the lightning flash (`ThunderStorm.applyLightningForPlayer`) and the world flares
//! (`WorldFlares.applyFlaresForPlayer`) are not applied, `isAlwaysDayCheat` is not read.

/// `ClimateColorInfo.getExterior()`: r, g, b, a.
pub type Rgba = [f32; 4];

/// What `PlayerRenderSettings.updateRenderSettings` reads besides the player.
#[derive(Clone, Copy, Debug)]
pub struct RenderSettingsInput {
    /// `ClimateManager.getGlobalLight().getExterior()` (the settings force `isExterior = true`)
    pub global_light_exterior: Rgba,
    /// `ClimateManager.getAmbient()`
    pub ambient: f32,
    /// `ClimateManager.getNightStrength()`
    pub night_strength: f32,
    /// `ClimateManager.getDesaturation()`
    pub desaturation: f32,
    /// `ClimateManager.getDayLightStrength()`
    pub day_light_strength: f32,
    /// `ClimateManager.getViewDistance()`
    pub view_distance: f32,
    /// `ClimateManager.getFogIntensity()`
    pub fog_intensity: f32,
    /// `SandboxOptions.instance.nightDarkness.getValue()` (1..=4)
    pub night_darkness: i32,
    /// `ClimateMoon.getInstance().getMoonFloat()`
    pub moon_float: f32,
    /// `player.hasTrait(CharacterTrait.NIGHT_VISION)`
    pub night_vision_trait: bool,
    /// `player.isWearingNightVisionGoggles()`
    pub night_vision_goggles: bool,
    /// `Core.lastStand`
    pub last_stand: bool,
}

/// The fields of `RenderSettings.PlayerRenderSettings` the lighting and the screen shader read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerRenderSettings {
    pub rmod: f32,
    pub gmod: f32,
    pub bmod: f32,
    pub ambient: f32,
    pub night: f32,
    pub darkness: f32,
    /// the value of the `DesaturationVal` uniform of `screen.frag`
    pub desaturation: f32,
    pub blend_intensity: f32,
    pub view_distance: f32,
    pub fog_mod: f32,
    pub apply_night_vision_goggles: bool,
}

/// zombie.GameTime.Lerp
fn lerp(start: f32, end: f32, delta: f32) -> f32 {
    let delta = delta.clamp(0.0, 1.0);
    let amount = end - start;
    let result = amount * delta;
    start + result
}

/// zombie.core.opengl.RenderSettings.PlayerRenderSettings.updateRenderSettings, the branch of the shipped game (the weather
/// shader and the offscreen buffer exist: `SceneShaderStore.weatherShader != null`).
pub fn update_render_settings(i: &RenderSettingsInput) -> PlayerRenderSettings {
    let mut s = PlayerRenderSettings {
        desaturation: i.desaturation,
        view_distance: i.view_distance,
        apply_night_vision_goggles: i.night_vision_goggles,
        fog_mod: 1.0 - i.fog_intensity * 0.5,
        night: i.night_strength,
        darkness: 1.0 - i.day_light_strength,
        ..PlayerRenderSettings::default()
    };
    // `this.isExterior = true;` follows the computed value in the original, so the exterior colour always applies
    let blend = i.global_light_exterior;
    s.blend_intensity = blend[3];
    s.ambient = i.ambient;
    let mut ambient_min = match i.night_darkness {
        1 => 0.0f32,
        2 => 0.07,
        3 => 0.15,
        4 => 0.25,
        _ => 0.15,
    };
    ambient_min += 0.075f32 * i.moon_float * s.night;
    if s.ambient < 0.2 && i.night_vision_trait {
        s.ambient = 0.2;
    }
    s.ambient = ambient_min + (1.0 - ambient_min) * s.ambient;
    if i.last_stand {
        s.ambient = 0.65;
        s.darkness = 0.25;
        s.night = 0.25;
    }
    if i.night_vision_goggles {
        s.ambient = 1.0;
        s.rmod = lerp(1.0, 0.7, s.darkness);
        s.gmod = lerp(1.0, 0.7, s.darkness);
        s.bmod = lerp(1.0, 0.7, s.darkness);
    } else {
        s.desaturation *= 1.0 - s.darkness;
        // ColorInfo.desaturate on the blend colour
        let (r, g, b) = (blend[0], blend[1], blend[2]);
        let gray = r * 0.3086f32 + g * 0.6094f32 + b * 0.082f32;
        let d = s.desaturation;
        let (r, g, b) = (
            gray * d + r * (1.0 - d),
            gray * d + g * (1.0 - d),
            gray * d + b * (1.0 - d),
        );
        s.rmod = lerp(1.0, r, s.blend_intensity);
        s.gmod = lerp(1.0, g, s.blend_intensity);
        s.bmod = lerp(1.0, b, s.blend_intensity);
    }
    s
}

/// zombie.GameTime.getSkyLightLevel (without the `forceSkyLightLevel` debug option): the sky colour as the int the library
/// stores at state +0x38, `blue | green << 8 | red << 16`, each channel `min(1, clamp(mod * 2 * ambient)) * 255` truncated.
pub fn sky_light_level(s: &PlayerRenderSettings) -> i32 {
    let (mut b, mut g, mut r) = (s.bmod, s.gmod, s.rmod);
    b *= 2.0;
    g *= 2.0;
    r *= 2.0;
    let clamp01 = |v: f32| v.clamp(0.0, 1.0);
    r = clamp01(r * s.ambient);
    g = clamp01(g * s.ambient);
    b = clamp01(b * s.ambient);
    ((b.min(1.0) * 255.0) as i32)
        | (((g.min(1.0) * 255.0) as i32) << 8)
        | (((r.min(1.0) * 255.0) as i32) << 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> RenderSettingsInput {
        RenderSettingsInput {
            global_light_exterior: [0.5, 0.6, 0.7, 0.8],
            ambient: 0.5,
            night_strength: 0.0,
            desaturation: 0.2,
            day_light_strength: 1.0,
            view_distance: 40.0,
            fog_intensity: 0.0,
            night_darkness: 3,
            moon_float: 0.0,
            night_vision_trait: false,
            night_vision_goggles: false,
            last_stand: false,
        }
    }

    #[test]
    fn day_values_follow_the_formulas_by_hand() {
        let s = update_render_settings(&input());
        // ambientMin 0.15: 0.15 + 0.85 * 0.5
        assert!((s.ambient - 0.575).abs() < 1e-6);
        // darkness 0: desaturation stays 0.2; gray = 0.5*0.3086 + 0.6*0.6094 + 0.7*0.082 = 0.57734
        // r = 0.57734*0.2 + 0.5*0.8 = 0.515468, rmod = 1 + (0.515468 - 1) * 0.8 = 0.6123744
        assert!((s.rmod - 0.6123744).abs() < 1e-5, "{}", s.rmod);
        // g = 0.115468 + 0.48 = 0.595468 -> 0.6763744 ; b = 0.115468 + 0.56 = 0.675468 -> 0.7403744
        assert!((s.gmod - 0.6763744).abs() < 1e-5, "{}", s.gmod);
        assert!((s.bmod - 0.7403744).abs() < 1e-5, "{}", s.bmod);
    }

    #[test]
    fn night_darkness_one_has_no_floor_and_moon_adds_light() {
        let mut i = input();
        i.night_darkness = 1;
        i.ambient = 0.0;
        i.night_strength = 1.0;
        i.moon_float = 1.0;
        let s = update_render_settings(&i);
        // ambientMin = 0 + 0.075 * 1 * 1 = 0.075; ambient = 0.075 + 0.925 * 0 = 0.075
        assert!((s.ambient - 0.075).abs() < 1e-6, "{}", s.ambient);
    }

    #[test]
    fn night_vision_trait_lifts_a_dark_ambient_to_a_floor() {
        let mut i = input();
        i.night_darkness = 1;
        i.ambient = 0.1;
        i.night_vision_trait = true;
        let s = update_render_settings(&i);
        assert!((s.ambient - 0.2).abs() < 1e-6);
    }

    #[test]
    fn sky_light_packs_blue_green_red_bytes() {
        let s = PlayerRenderSettings {
            rmod: 0.5,
            gmod: 0.25,
            bmod: 0.1,
            ambient: 1.0,
            ..PlayerRenderSettings::default()
        };
        // r = 1.0 -> 255, g = 0.5 -> 127, b = 0.2 -> 51
        assert_eq!(sky_light_level(&s), 51 | (127 << 8) | (255 << 16));
    }

    #[test]
    fn sky_light_clamps_each_channel() {
        let s = PlayerRenderSettings {
            rmod: 1.0,
            gmod: 1.0,
            bmod: 1.0,
            ambient: 1.0,
            ..PlayerRenderSettings::default()
        };
        assert_eq!(sky_light_level(&s), 0x00FF_FFFF);
    }
}
