//! Standalone desktop climate owner; no second clock and no interior-light guesses.
use crate::desktop_player::DesktopPlayer;
use std::path::Path;
use zomboid_engine::{
    java::JavaRandom,
    zombie::{
        core::random::rand_abstract::RandAbstract,
        iso::weather::{
            climate_live::{ClimateSight, LiveClimate},
            climate_manager::{ClimateEnv, COLOR_GLOBAL_LIGHT, FLOAT_GLOBAL_LIGHT_INTENSITY},
        },
        sandbox_options::SandboxOptions,
    },
};
use zomboid_scene::{scene::SceneState, sim::GameClock};

/// The caller supplies the actual world sandbox and save folder, if loaded.
/// Renderer-specific weather shader/fog quality are explicit, not guessed.
#[allow(clippy::too_many_arguments)]
pub fn init_desktop_climate<R: JavaRandom>(
    root: &Path,
    st: &SceneState,
    clock: Option<&GameClock>,
    sandbox: &SandboxOptions,
    save_dir: Option<&Path>,
    game_mode: &str,
    fog_quality: i32,
    weather_shader: bool,
    rand: &mut RandAbstract<R>,
) -> Result<LiveClimate, String> {
    let option = |name: &str| {
        sandbox
            .get_int(name)
            .ok_or_else(|| format!("missing climate sandbox option {name}"))
    };
    let env = ClimateEnv {
        server: false,
        client: false,
        debug: false,
        rain_modifier: option("Rain")?,
        climate_cycle: option("ClimateCycle")?,
        fog_cycle: option("FogCycle")?,
        day_night_cycle: option("DayNightCycle")?,
        fog_quality,
        weather_shader,
        no_players: false,
        disable_lightning_during_storms: false,
    };
    let lua_path = root.join("media/lua/server/Climate/ClimateMain.lua");
    let lua =
        std::fs::read_to_string(&lua_path).map_err(|e| format!("{}: {e}", lua_path.display()))?;
    let bytes = match save_dir {
        Some(dir) => {
            let path = dir.join("map_t.bin");
            Some(std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?)
        }
        None => None,
    };
    let meta = &st.world.meta_grid;
    let mut gt = DesktopPlayer::inventory_clock(clock);
    if let Some(c) = clock {
        gt.fps_multiplier = c.effective_multiplier / 0.8;
    }
    LiveClimate::new(
        gt,
        env,
        option("Temperature")?,
        [meta.min_x, meta.max_x, meta.min_y, meta.max_y],
        game_mode,
        &lua,
        bytes.as_deref(),
        rand,
    )
}

/// Tick after the scene clock advances. Paused callers must not invoke this.
pub fn tick_desktop_climate<R: JavaRandom>(
    climate: &mut LiveClimate,
    clock: &GameClock,
    rand: &mut RandAbstract<R>,
) -> ClimateSight {
    // the session's ClimateManager.instance is the game's one
    if let Some((serial, time)) = crate::session_ui::world_time() {
        return climate.follow(serial, &time);
    }
    climate.sync_clock(
        clock.time,
        clock.year,
        i32::from(clock.month),
        i32::from(clock.day),
        clock.nights_survived,
        clock.minutes_per_day,
        clock.effective_multiplier,
        rand,
    )
}

/// Approximation only: global exterior climate RGB * global light intensity.
/// The native LightingJNI per-square shadows, lamps, doors and windows are
/// not reconstructed. Interior squares are explicitly unsupported, not dark
/// or bright by fiat. Use only for the bounded outdoor sight bridge.
pub fn exterior_light_proxy(climate: &LiveClimate, exterior: bool) -> Option<[f32; 3]> {
    if !exterior {
        return None;
    }
    let cm = &climate.manager;
    let colour = cm
        .get_climate_color(COLOR_GLOBAL_LIGHT)
        .final_value
        .exterior;
    let intensity = cm
        .get_climate_float(FLOAT_GLOBAL_LIGHT_INTENSITY)
        .get_final_value();
    Some([colour[0], colour[1], colour[2]].map(|v| (v * intensity).clamp(0.0, 1.0)))
}
