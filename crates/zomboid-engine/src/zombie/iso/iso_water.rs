//! zombie.iso.IsoWater: the state its constructor and `applyWaterQuality` leave. NOT PORTED: `apiId` and the shader
//! program (GL), RenderData, and everything that runs in the world (`update`, `render`).
use crate::zombie::core::textures::texture::TextureRef;

/// zombie.iso.IsoWater
#[derive(Clone, Default)]
pub struct IsoWater {
    /// `effect`: the name `new WaterShader(name)` was given (None is null)
    pub effect: Option<&'static str>,
    pub water_param_wind_int: (f32, f32),
    pub tex_bottom: Option<TextureRef>,
    /// `isShaderEnable` (a static, false until the first `applyWaterQuality`)
    pub is_shader_enable: bool,
}

impl IsoWater {
    /// zombie.iso.IsoWater(): `texture` is Texture.getSharedTexture, `water_quality` PerformanceSettings.waterQuality.
    pub fn new(
        texture: &mut dyn FnMut(&str) -> Option<TextureRef>,
        water_quality: i32,
    ) -> IsoWater {
        let mut water = IsoWater {
            tex_bottom: texture("media/textures/river_bottom.png"),
            ..Default::default()
        };
        water.apply_water_quality(water_quality);
        water.water_param_wind_int = (0.0, 0.0);
        water
    }

    /// zombie.iso.IsoWater.applyWaterQuality: 2 turns the shader off (the program stays), 1 takes `water`, 0
    /// `water_hq`; any other value changes nothing.
    pub fn apply_water_quality(&mut self, water_quality: i32) {
        if water_quality == 2 {
            self.is_shader_enable = false;
        }
        if water_quality == 1 {
            self.is_shader_enable = true;
            self.effect = Some("water");
        }
        if water_quality == 0 {
            self.is_shader_enable = true;
            self.effect = Some("water_hq");
        }
    }
}
