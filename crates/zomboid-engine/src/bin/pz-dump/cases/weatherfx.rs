//! pz-dump weatherfx: WeatherFxProbe on the port.

use std::fmt::Write as _;

use zomboid_engine::java::Random;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::weather::fx::iso_weather_fx::{FxFrame, FxTexture, IsoWeatherFx};

const RAIN: [f32; 6] = [0.0, 0.2, 0.7, 1.0, 0.4, 0.0];
const WIND: [f32; 6] = [0.0, 0.3, 0.9, 0.5, 1.0, 0.1];
const ANGLE: [f32; 6] = [0.0, 0.3, 0.8, -0.4, -1.0, 0.1];
const FOG: [f32; 6] = [0.0, 0.6, 1.0, 0.0, 0.2, 0.9];
const CLOUD: [f32; 6] = [0.5, 0.0, 1.0, 0.3, 0.0, 0.8];
const ZOOM: [f32; 6] = [1.0, 0.5, 2.5, 1.75, 1.0, 2.0];

/// The sizes the probe gives its textures.
fn size(t: FxTexture) -> (i32, i32) {
    match t {
        FxTexture::Cloud(i) => (200 + i as i32 * 31, 100 + i as i32 * 17),
        FxTexture::Fog(i) => (300 + i as i32 * 13, 150 + i as i32 * 11),
        FxTexture::Snow(i) => (5 + i as i32, 6 + i as i32),
        FxTexture::FogWhite => (32, 32),
        FxTexture::FogCircle => (512, 256),
    }
}

fn weatherfx() -> Result<String, String> {
    let mut out = String::new();
    for limits in 1..=4 {
        let mut rand = RandAbstract::new(Random::new(i64::from(limits) * 77));
        let mut fx = IsoWeatherFx::new(size, &mut rand);
        let _ = writeln!(out, "SCENARIO {limits}");
        dump(&mut out, &fx, -1, rand.id());
        for tick in 0..1200 {
            let at = tick as usize / 200;
            if tick % 200 == 0 {
                fx.set_precipitation_intensity(RAIN[at], limits.min(3));
                fx.set_wind_intensity(WIND[at]);
                fx.set_wind_precip_intensity(WIND[at] * WIND[at]);
                fx.set_wind_angle_intensity(ANGLE[at]);
                fx.set_fog_intensity(FOG[at], limits);
                fx.set_cloud_intensity(CLOUD[at]);
                fx.set_precipitation_is_snow(at == 1 || at == 4);
            }
            let fps: f32 = if limits == 3 { 0.25 } else { 1.6 };
            let frame = FxFrame {
                // GameTime.getMultiplier with everything else at 1
                multiplier: fps * 0.8,
                player_indoors: false,
                has_mask_to_draw: false,
                zoom: ZOOM[at],
                zoom_enabled: true,
                precipitation_speed: if limits == 2 { 0.5 } else { 1.0 },
            };
            fx.update(&frame, &mut rand);
            if tick % 40 == 39 {
                dump(&mut out, &fx, tick, rand.id());
            }
        }
    }
    Ok(out)
}

fn dump(out: &mut String, fx: &IsoWeatherFx, tick: i32, draws: i32) {
    let _ = writeln!(
        out,
        "TICK {tick} wind={:x},{:x} speed={:x},{:x} draws={draws}",
        fx.wind_angle.to_bits(),
        fx.wind_angle_clouds.to_bits(),
        fx.wind_speed.to_bits(),
        fx.wind_speed_fog.to_bits(),
    );
    let names = [
        "cloudParticles",
        "fogParticles",
        "snowParticles",
        "rainParticles",
    ];
    for (name, rect) in names.iter().zip(&fx.rectangles) {
        let _ = writeln!(
            out,
            "{name} render={} alive={}",
            rect.particles_to_render, rect.particles_req_upd_cnt
        );
        let step = if rect.particles.len() > 16 { 64 } else { 1 };
        for (i, p) in rect.particles.iter().enumerate().step_by(step) {
            let [x, y, w, h] = p.bounds;
            let _ = writeln!(
                out,
                "  {i} at={:x},{:x} bounds={x},{y},{w},{h} alpha={:x}",
                p.position[0].to_bits(),
                p.position[1].to_bits(),
                p.render_alpha.to_bits(),
            );
        }
    }
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("weatherfx") if a.len() == 3 => weatherfx(),
        _ => return None,
    })
}
