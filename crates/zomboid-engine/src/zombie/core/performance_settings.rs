//! zombie.core.PerformanceSettings: the static settings with their initialisers (the ones options.ini reads and
//! writes, and `newRoofHiding`), and the instance methods the Lua calls through `getPerformance()`. The setters that
//! also touch IsoWater/IsoPuddles (setWaterQuality, setPuddlesQuality) are in `lua/exposed_game.rs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerformanceSettings {
    /// `lockFps = 60`, read through `getLockFPS()`.
    pub lock_fps: i32,
    /// `uncappedFps`, read through `instance.isFramerateUncapped()`.
    pub uncapped_fps: bool,
    pub water_quality: i32,
    pub puddles_quality: i32,
    /// `lightingFps = 15`.
    pub lighting_fps: i32,
    pub fog_quality: i32,
    /// `viewConeOpacity = 3`.
    pub view_cone_opacity: i32,
    /// `newRoofHiding = true`.
    pub new_roof_hiding: bool,
}

impl Default for PerformanceSettings {
    /// The static initialisers.
    fn default() -> Self {
        PerformanceSettings {
            lock_fps: 60,
            uncapped_fps: false,
            water_quality: 0,
            puddles_quality: 0,
            lighting_fps: 15,
            fog_quality: 0,
            view_cone_opacity: 3,
            new_roof_hiding: true,
        }
    }
}

impl PerformanceSettings {
    /// zombie.core.PerformanceSettings.setLightingFPS: clamped to 1..120. Returns the line the original prints with
    /// System.out.println (`"LightingFPS set to " + lightingFps`), for the caller to print.
    pub fn set_lighting_fps(&mut self, fps: i32) -> String {
        self.lighting_fps = 1.max(120.min(fps));
        format!("LightingFPS set to {}", self.lighting_fps)
    }

    /// zombie.core.PerformanceSettings.getUIRenderFPS: `UIManager.useUiFbo ? Core.getOptionUIRenderFPS() : lockFps`;
    /// `useUiFbo` is false in the port (see zombie::lua::exposed_ui::ui_manager_render), so the lock.
    pub fn get_ui_render_fps(&self) -> i32 {
        self.lock_fps
    }

    /// zombie.core.PerformanceSettings.setFogQuality: `PZMath.clamp(fogQuality, 0, 2)`.
    pub fn set_fog_quality(&mut self, fog_quality: i32) {
        self.fog_quality = fog_quality.clamp(0, 2);
    }

    /// zombie.core.PerformanceSettings.setViewConeOpacity: `PZMath.clamp(viewConeOpacity, 0, 5)`.
    pub fn set_view_cone_opacity(&mut self, view_cone_opacity: i32) {
        self.view_cone_opacity = view_cone_opacity.clamp(0, 5);
    }
}
