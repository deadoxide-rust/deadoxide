//! zombie.iso.sprite.SkyBox: the state its constructor leaves. NOT PORTED: the two 512 x 512 TextureFBOs, `apiId` and
//! the shader program (GL), the averages (zero until `update`), and what runs in the world (`update`, `render`).
use crate::zombie::core::color::Color;
use crate::zombie::core::textures::texture::TextureRef;

/// zombie.iso.sprite.SkyBox (`def`, the IsoSpriteInstance of its null sprite, is null).
#[derive(Clone)]
pub struct SkyBox {
    /// `effect`: the name `new SkyBoxShader(name)` was given
    pub effect: &'static str,
    pub tex_am: Option<TextureRef>,
    pub tex_pm: Option<TextureRef>,
    pub sky_box_time: i32,
    pub param_sun_light: [f32; 3],
    pub param_sun_color: Color,
    pub param_sky_h_colour: Color,
    pub param_sky_l_colour: Color,
    pub param_cloud_light: f32,
    pub param_cloud_count: f32,
    pub param_cloud_size: f32,
    pub param_fog: f32,
    pub param_stars: f32,
    pub param_wind: [f32; 3],
    pub param_wind_int: [f32; 3],
}

impl SkyBox {
    /// zombie.iso.sprite.SkyBox(): `texture` is Texture.getSharedTexture (both halves of the day read `ref_am.png`),
    /// `perf_skybox` Core.getPerfSkybox (0 takes the high-resolution shader).
    pub fn new(texture: &mut dyn FnMut(&str) -> Option<TextureRef>, perf_skybox: i32) -> SkyBox {
        SkyBox {
            tex_am: texture("media/textures/CMVehicleReflection/ref_am.png"),
            tex_pm: texture("media/textures/CMVehicleReflection/ref_am.png"),
            sky_box_time: 0,
            param_sun_light: [0.35, 0.22, 0.3],
            param_sun_color: Color::new_clamped(1.0, 0.86, 0.7, 1.0),
            param_sky_h_colour: Color::new_clamped(0.1, 0.1, 0.4, 1.0),
            param_sky_l_colour: Color::new_clamped(0.1, 0.45, 0.7, 1.0),
            param_cloud_light: 0.99,
            param_cloud_count: 0.3,
            param_cloud_size: 0.2,
            param_fog: 0.0,
            param_stars: 0.0,
            param_wind: [0.0; 3],
            param_wind_int: [0.0; 3],
            effect: if perf_skybox == 0 {
                "skybox_hires"
            } else {
                "skybox"
            },
        }
    }
}
