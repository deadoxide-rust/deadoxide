//! zombie.iso.IsoPuddles: the state its constructor (the client's branch) and `applyPuddlesQuality` leave. NOT PORTED:
//! `apiId`, the vertex buffers and the shader program (GL), RenderData, and everything that runs in the world
//! (`update`, `render`, the network values).
use crate::zombie::core::textures::texture::TextureRef;

/// zombie.iso.IsoPuddles.PuddlesFloat (`min` 0, `max` 1 and `delta` 0.01 are constants).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PuddlesFloat {
    pub final_value: f32,
    pub is_admin_override: bool,
    pub admin_value: f32,
    pub id: i32,
    pub name: String,
}

/// What the drawing and the steps ask of it: wetGround, muddyPuddles, puddlesSize and Core.getPerfPuddles.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PuddlesNow {
    pub wet_ground: f32,
    pub muddy: f32,
    pub size: f32,
    /// 0 everywhere, 1 the ground with the ruts of the roads, 2 the ground alone, 3 nowhere
    pub perf: i32,
}

/// zombie.iso.IsoPuddles.FLOAT_RAIN .. FLOAT_RAININTENSITY's names, the translation keys `setup` reads in order.
const FLOAT_NAMES: [&str; 5] = [
    "IGUI_PuddlesControl_Rain",
    "IGUI_PuddlesControl_WetGround",
    "IGUI_PuddlesControl_MudPuddle",
    "IGUI_PuddlesControl_PuddleSize",
    "IGUI_PuddlesControl_RainIntensity",
];

/// zombie.iso.IsoPuddles
#[derive(Clone, Default)]
pub struct IsoPuddles {
    /// `effect`: the name `new PuddlesShader(name)` was given (None is null)
    pub effect: Option<&'static str>,
    pub puddles_param_wind_int: (f32, f32),
    pub tex_hm: Option<TextureRef>,
    /// `leakingPuddlesInTheRoom` and `isShaderEnable` (statics, false until the first `applyPuddlesQuality`)
    pub leaking_puddles_in_the_room: bool,
    pub is_shader_enable: bool,
    /// `climateFloats`: rain, wetGround, muddyPuddles, puddlesSize, rainIntensity
    pub climate_floats: [PuddlesFloat; 5],
}

impl PuddlesFloat {
    /// setFinalValue, addFinalValue and addFinalValueForMax: `Math.max(0.0F, Math.min(max, f))`
    fn set(&mut self, f: f32, max: f32) {
        self.final_value = f.min(max).max(0.0);
    }

    /// getFinalValue
    pub fn value(&self) -> f32 {
        if self.is_admin_override {
            self.admin_value
        } else {
            self.final_value
        }
    }
}

impl IsoPuddles {
    /// zombie.iso.IsoPuddles(), not on a server: `texture` is Texture.getSharedTexture, `get_text`
    /// Translator.getText; the two numbers as in `apply_puddles_quality`.
    pub fn new(
        texture: &mut dyn FnMut(&str) -> Option<TextureRef>,
        get_text: &dyn Fn(&str) -> String,
        perf_puddles: i32,
        puddles_quality: i32,
    ) -> IsoPuddles {
        let mut puddles = IsoPuddles {
            tex_hm: texture("media/textures/puddles_hm.png"),
            ..Default::default()
        };
        puddles.apply_puddles_quality(perf_puddles, puddles_quality);
        puddles.puddles_param_wind_int = (0.0, 0.0);
        puddles.setup(get_text);
        puddles
    }

    pub fn now(&self, perf: i32) -> PuddlesNow {
        let [_, wet, muddy, size, _] = &self.climate_floats;
        PuddlesNow {
            wet_ground: wet.value(),
            muddy: muddy.value(),
            size: size.value(),
            perf,
        }
    }

    /// zombie.iso.IsoPuddles.update, in single player (no network values): how wet the ground is, its mud and the size
    /// of the puddles, from the climate's rain and temperature. NOT PORTED: the wind's angle and strength and the
    /// puddles' time, which only the drawing reads.
    pub fn update(&mut self, rain_intensity: f32, temperature: f32, thirty_fps_multiplier: f32) {
        let [rain_float, wet, mud, size, shown] = &mut self.climate_floats;
        rain_float.set(rain_intensity, 1.0);
        let time = thirty_fps_multiplier;
        let drying_ground = 2.0E-5f32 * time * temperature;
        let drying_puddles = 2.0E-5f32 * time;
        let particle_deposition = 2.0E-4f32 * time;
        let rain = rain_float.value();
        let rain = rain * rain * 0.05f32 * time;
        shown.set(rain_float.value() * 2.0f32, 1.0);
        wet.set(wet.final_value + rain, 1.0);
        mud.set(mud.final_value + rain * 2.0f32, 1.0);
        size.set(size.final_value + rain * 0.01f32, 0.7);
        if rain == 0.0 {
            wet.set(wet.final_value + -drying_ground, 1.0);
            mud.set(mud.final_value + -particle_deposition, 1.0);
        }
        if wet.value() == 0.0 {
            size.set(size.final_value + -drying_puddles, 1.0);
        }
    }

    /// zombie.iso.IsoPuddles.setup: five new PuddlesFloats with their ids and translated names.
    fn setup(&mut self, get_text: &dyn Fn(&str) -> String) {
        for (id, key) in FLOAT_NAMES.into_iter().enumerate() {
            self.climate_floats[id] = PuddlesFloat {
                id: id as i32,
                name: get_text(key),
                ..Default::default()
            };
        }
    }

    /// zombie.iso.IsoPuddles.applyPuddlesQuality: `perf_puddles` (Core.getPerfPuddles) 0 lets rooms leak and 3 turns
    /// the shader off; otherwise `puddles_quality` (PerformanceSettings.puddlesQuality) 2, 1, 0 picks the program.
    pub fn apply_puddles_quality(&mut self, perf_puddles: i32, puddles_quality: i32) {
        self.leaking_puddles_in_the_room = perf_puddles == 0;
        if perf_puddles == 3 {
            self.is_shader_enable = false;
        } else {
            self.is_shader_enable = true;
            if puddles_quality == 2 {
                self.effect = Some("puddles_lq");
            }
            if puddles_quality == 1 {
                self.effect = Some("puddles_mq");
            }
            if puddles_quality == 0 {
                self.effect = Some("puddles_hq");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// rain 1 for one 30 FPS step: wet 0.05, puddles 0.0005; then dry air at 20 degrees takes 4.0E-4 of the wetness
    #[test]
    fn rain_wets_the_ground_and_it_dries() {
        let mut p = IsoPuddles::default();
        p.update(1.0, 20.0, 1.0);
        assert!((p.climate_floats[1].value() - 0.05).abs() < 1.0e-6);
        assert!((p.climate_floats[3].value() - 0.0005).abs() < 1.0e-7);
        p.update(0.0, 20.0, 1.0);
        assert!((p.climate_floats[1].value() - 0.0496).abs() < 1.0e-6);
    }
}
