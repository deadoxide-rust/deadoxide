//! pz-dump worldshaders: the GLSL each shader of the world gives the driver, the uniforms it looks up and the texture
//! units it sets (pairs with WorldShadersProbe.java).

use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::zombie::core::scene_shader_store::{ShaderClass, WorldShader, SCENE_SHADERS};
use zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem;

fn worldshaders(root: &Path) -> Result<String, String> {
    let fs = ZomboidFileSystem::init(root)?;
    let files = |file: &str| {
        let path = fs.get_string(file).unwrap_or(file);
        std::fs::read(path).map_err(|e| e.to_string())
    };
    let others = [
        (ShaderClass::Default, "default"),
        (ShaderClass::Puddles, "puddles_lq"),
        (ShaderClass::Puddles, "puddles_mq"),
        (ShaderClass::Puddles, "puddles_hq"),
        (ShaderClass::Water, "water"),
        (ShaderClass::Water, "water_hq"),
        (ShaderClass::SkyBox, "skybox"),
        (ShaderClass::SkyBox, "skybox_hires"),
        // not of the world: they include headers of headers
        (ShaderClass::TileDepth, "vehicle"),
        (ShaderClass::TileDepth, "basicEffect"),
        (ShaderClass::TileDepth, "missing"),
    ];
    let mut out = String::new();
    for (class, name) in SCENE_SHADERS.into_iter().chain(others) {
        let _ = writeln!(out, "== {name}");
        let shader = match WorldShader::new(class, name, &files, "\n") {
            Ok(shader) => shader,
            Err(e) => {
                eprintln!("{e}");
                out.push_str("not compiled\n");
                continue;
            }
        };
        for unit in &shader.program.units {
            let _ = writeln!(out, "SOURCE {:?}\n{}", unit.unit_type, unit.source);
        }
        for name in shader.class.uniforms() {
            let _ = writeln!(out, "UNIFORM {name}");
        }
        for (name, unit) in shader.class.sampler_units() {
            let _ = writeln!(out, "UNIT {name} {unit}");
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, _] if case == "worldshaders" => Some(worldshaders(Path::new(root))),
        _ => None,
    }
}
