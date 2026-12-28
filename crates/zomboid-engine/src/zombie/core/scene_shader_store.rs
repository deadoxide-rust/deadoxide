//! The game's world shaders: zombie.core.SceneShaderStore, and what `onCompileSuccess` of each Shader class asks of its
//! program. NOT PORTED: the uniforms' values of each frame (`startMainThread`, `startRenderThread`, the `update...Params`).
use super::opengl::shader_program::{Files, ShaderProgram};

/// A zombie.core.opengl.Shader by its class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderClass {
    CutawayAttached,
    TileDepth,
    TileSeam,
    Weather,
    Blur,
    ChunkRender,
    Default,
    Puddles,
    Water,
    SkyBox,
}

impl ShaderClass {
    /// The uniforms `onCompileSuccess` looks up, in its order.
    pub fn uniforms(self) -> &'static [&'static str] {
        match self {
            // CutawayAttachedShader, TileSeamShader
            ShaderClass::CutawayAttached | ShaderClass::TileSeam => &["DIFFUSE", "DEPTH", "MASK"],
            // TileDepthShader
            ShaderClass::TileDepth => &["DIFFUSE", "DEPTH"],
            // zombie.iso.weather.WeatherShader
            ShaderClass::Weather => &[
                "TimeOfDay",
                "BloomVal",
                "PixelOffset",
                "PixelSize",
                "BlurStrength",
                "bgl_RenderedTextureWidth",
                "bgl_RenderedTextureHeight",
                "timer",
                "TextureSize",
                "Zoom",
                "Light",
                "LightIntensity",
                "NightValue",
                "Exterior",
                "NightVisionGoggles",
                "DesaturationVal",
                "FogMod",
                "SearchMode",
                "ScreenInfo",
                "ParamInfo",
                "VarInfo",
                "DrunkFactor",
                "BlurFactor",
                "timerWrap",
            ],
            // zombie.viewCone.BlurShader
            ShaderClass::Blur => &["ScreenInfo"],
            // zombie.viewCone.ChunkRenderShader: only the sampler units
            ShaderClass::ChunkRender => &[],
            // zombie.core.DefaultShader, after Shader's own (Skinning.Init)
            ShaderClass::Default => &[
                "boneCount",
                "boneMatrices",
                "DIFFUSE",
                "zDepth",
                "useTexture",
            ],
            // zombie.iso.PuddlesShader
            ShaderClass::Puddles => &[
                "WaterGroundTex",
                "WaterTextureReflectionA",
                "WaterTextureReflectionB",
                "PuddlesHM",
                "WTime",
                "WOffset",
                "WViewport",
                "WReflectionParam",
                "PuddlesParams",
            ],
            // zombie.iso.WaterShader
            ShaderClass::Water => &[
                "WaterGroundTex",
                "WaterTextureReflectionA",
                "WaterTextureReflectionB",
                "WTime",
                "WOffset",
                "WViewport",
                "WReflectionParam",
                "WParamWind",
                "WParamWindSpeed",
                "WParamRainIntensity",
            ],
            // zombie.iso.sprite.SkyBoxShader
            ShaderClass::SkyBox => &[
                "SBTime",
                "SBParamCloudCount",
                "SBParamCloudSize",
                "SBParamSunLight",
                "SBParamSunColour",
                "SBParamSkyHColour",
                "SBParamSkyLColour",
                "SBParamCloudLight",
                "SBParamStars",
                "SBParamFog",
                "SBParamWind",
            ],
        }
    }

    /// The texture unit `onCompileSuccess` gives each sampler. The other classes set theirs when they draw.
    pub fn sampler_units(self) -> &'static [(&'static str, i32)] {
        match self {
            ShaderClass::Puddles => &[
                ("WaterGroundTex", 0),
                ("WaterTextureReflectionA", 1),
                ("WaterTextureReflectionB", 2),
                ("PuddlesHM", 3),
            ],
            ShaderClass::Water => &[
                ("WaterGroundTex", 0),
                ("WaterTextureReflectionA", 1),
                ("WaterTextureReflectionB", 2),
            ],
            ShaderClass::ChunkRender => &[("DIFFUSE", 0), ("DEPTH", 1)],
            _ => &[],
        }
    }
}

/// A shader of the world with its program's sources.
#[derive(Clone, Debug)]
pub struct WorldShader {
    pub class: ShaderClass,
    pub program: ShaderProgram,
}

impl WorldShader {
    /// `new <class>(name)` and its first `isCompiled` or `Start`.
    pub fn new(
        class: ShaderClass,
        name: &str,
        files: Files,
        line_separator: &str,
    ) -> Result<WorldShader, String> {
        let program = ShaderProgram::compile(name, false, false, files, line_separator)?;
        Ok(WorldShader { class, program })
    }
}

/// zombie.core.SceneShaderStore.initShaders: its shaders, in the order it makes them.
pub const SCENE_SHADERS: [(ShaderClass, &str); 7] = [
    (ShaderClass::CutawayAttached, "CutawayAttached"),
    (ShaderClass::TileDepth, "opaqueWithDepth"),
    (ShaderClass::TileDepth, "tileWithDepth"),
    (ShaderClass::TileSeam, "seamFix2"),
    (ShaderClass::Weather, "screen"),
    (ShaderClass::Blur, "blur"),
    (ShaderClass::ChunkRender, "chunkShader"),
];
