//! zombie.iso.SearchMode: the search-mode (foraging) overlay's per-player shader values and their fade. One value per
//! session instead of the `instance` singleton; `GameTime.getTimeDelta()` and `IsoPlayer.players[i]`'s square are
//! passed in.
use crate::zombie::core::math::pz_math;

/// zombie.iso.SearchMode
#[derive(Clone, Debug, PartialEq)]
pub struct SearchMode {
    pub fade_time: f32,
    pub plr_modes: [PlayerSearchMode; 4],
}

impl Default for SearchMode {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchMode {
    /// zombie.iso.SearchMode.<init>: four players, each with its default targets.
    pub fn new() -> Self {
        let mut plr_modes = std::array::from_fn(PlayerSearchMode::new);
        for m in &mut plr_modes {
            m.blur.set_targets(1.0, 1.0);
            m.desat.set_targets(0.85, 0.85);
            m.radius.set_targets(4.0, 4.0);
            m.darkness.set_targets(0.0, 0.0);
            m.gradient_width.set_targets(4.0, 4.0);
        }
        Self {
            fade_time: 1.0,
            plr_modes,
        }
    }

    /// zombie.iso.SearchMode.setEnabled: a change of state starts the fade in or out.
    pub fn set_enabled(&mut self, plr_idx: usize, b: bool) {
        let mode = &mut self.plr_modes[plr_idx];
        if b && !mode.enabled {
            mode.enabled = true;
            self.fade_in(plr_idx);
        } else if !b && mode.enabled {
            mode.enabled = false;
            self.fade_out(plr_idx);
        }
    }

    /// zombie.iso.SearchMode.FadeIn
    fn fade_in(&mut self, plr_idx: usize) {
        let m = &mut self.plr_modes[plr_idx];
        m.timer = m.timer.max(0.0);
        m.do_fade_in = true;
        m.do_fade_out = false;
    }

    /// zombie.iso.SearchMode.FadeOut
    fn fade_out(&mut self, plr_idx: usize) {
        let fade_time = self.fade_time;
        let m = &mut self.plr_modes[plr_idx];
        m.timer = m.timer.min(fade_time);
        m.do_fade_in = false;
        m.do_fade_out = true;
    }

    /// zombie.iso.SearchMode.update, `time_delta` being GameTime.getInstance().getTimeDelta()
    pub fn update(&mut self, time_delta: f32) {
        let fade_time = self.fade_time;
        for m in &mut self.plr_modes {
            m.update(fade_time, time_delta);
        }
    }
}

/// zombie.iso.SearchMode.PlayerSearchMode (its `parent` is the owning [`SearchMode`]: its fade time is passed in)
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSearchMode {
    pub plr_index: usize,
    pub r#override: bool,
    pub override_search_manager: bool,
    pub enabled: bool,
    pub radius: SearchModeFloat,
    pub gradient_width: SearchModeFloat,
    pub blur: SearchModeFloat,
    pub desat: SearchModeFloat,
    pub darkness: SearchModeFloat,
    pub timer: f32,
    pub do_fade_out: bool,
    pub do_fade_in: bool,
}

impl PlayerSearchMode {
    /// zombie.iso.SearchMode.PlayerSearchMode.<init>
    pub fn new(index: usize) -> Self {
        Self {
            plr_index: index,
            r#override: false,
            override_search_manager: false,
            enabled: false,
            radius: SearchModeFloat::new(0.0, 50.0, 1.0),
            gradient_width: SearchModeFloat::new(0.0, 20.0, 1.0),
            blur: SearchModeFloat::new(0.0, 1.0, 0.01),
            desat: SearchModeFloat::new(0.0, 1.0, 0.01),
            darkness: SearchModeFloat::new(0.0, 1.0, 0.01),
            timer: 0.0,
            do_fade_out: false,
            do_fade_in: false,
        }
    }

    /// zombie.iso.SearchMode.PlayerSearchMode.isShaderEnabled
    pub fn is_shader_enabled(&self) -> bool {
        self.enabled || self.do_fade_in || self.do_fade_out
    }

    /// zombie.iso.SearchMode.PlayerSearchMode.getShaderBlur, `exterior` being isPlayerExterior() (the player has a
    /// square that is not in a room)
    pub fn get_shader_blur(&self, exterior: bool) -> f32 {
        self.blur.side(exterior)
    }

    /// zombie.iso.SearchMode.PlayerSearchMode.getShaderDesat (see [`Self::get_shader_blur`])
    pub fn get_shader_desat(&self, exterior: bool) -> f32 {
        self.desat.side(exterior)
    }

    /// zombie.iso.SearchMode.PlayerSearchMode.getShaderRadius (see [`Self::get_shader_blur`])
    pub fn get_shader_radius(&self, exterior: bool) -> f32 {
        self.radius.side(exterior)
    }

    /// zombie.iso.SearchMode.PlayerSearchMode.getShaderGradientWidth (see [`Self::get_shader_blur`])
    pub fn get_shader_gradient_width(&self, exterior: bool) -> f32 {
        self.gradient_width.side(exterior)
    }

    /// zombie.iso.SearchMode.PlayerSearchMode.getShaderDarkness (see [`Self::get_shader_blur`])
    pub fn get_shader_darkness(&self, exterior: bool) -> f32 {
        self.darkness.side(exterior)
    }

    /// zombie.iso.SearchMode.PlayerSearchMode.update
    fn update(&mut self, fade_time: f32, time_delta: f32) {
        if self.r#override {
            return;
        }
        if self.do_fade_in || self.do_fade_out {
            if self.do_fade_in {
                self.timer += time_delta;
            } else {
                self.timer -= time_delta;
            }
            self.timer = pz_math::clamp(self.timer, 0.0, fade_time);
            let delta = pz_math::clamp(self.timer / fade_time, 0.0, 1.0);
            self.blur.update(delta);
            self.desat.update(delta);
            self.radius.update(delta);
            self.darkness.update(delta);
            self.gradient_width.equalise();
            if self.do_fade_in {
                if self.timer >= fade_time {
                    self.do_fade_in = false;
                }
            } else if self.timer <= 0.0 {
                self.do_fade_out = false;
            }
        } else if self.enabled {
            self.blur.equalise();
            self.desat.equalise();
            self.radius.equalise();
            self.darkness.equalise();
            self.gradient_width.equalise();
        } else {
            self.blur.reset();
            self.desat.reset();
            self.radius.reset();
            self.darkness.reset();
            self.gradient_width.equalise();
        }
    }
}

/// zombie.iso.SearchMode.SearchModeFloat
#[derive(Clone, Debug, PartialEq)]
pub struct SearchModeFloat {
    pub min: f32,
    pub max: f32,
    pub stepsize: f32,
    pub exterior: f32,
    pub target_exterior: f32,
    pub interior: f32,
    pub target_interior: f32,
}

impl SearchModeFloat {
    /// zombie.iso.SearchMode.SearchModeFloat.<init>
    fn new(min: f32, max: f32, stepsize: f32) -> Self {
        Self {
            min,
            max,
            stepsize,
            exterior: 0.0,
            target_exterior: 0.0,
            interior: 0.0,
            target_interior: 0.0,
        }
    }

    fn side(&self, exterior: bool) -> f32 {
        if exterior {
            self.exterior
        } else {
            self.interior
        }
    }

    /// zombie.iso.SearchMode.SearchModeFloat.set
    pub fn set(
        &mut self,
        exterior: f32,
        target_exterior: f32,
        interior: f32,
        target_interior: f32,
    ) {
        self.exterior = exterior;
        self.target_exterior = target_exterior;
        self.interior = interior;
        self.target_interior = target_interior;
    }

    /// zombie.iso.SearchMode.SearchModeFloat.setAll
    pub fn set_all(&mut self, value: f32) {
        self.set(value, value, value, value);
    }

    /// zombie.iso.SearchMode.SearchModeFloat.setTargets
    pub fn set_targets(&mut self, target_exterior: f32, target_interior: f32) {
        self.target_exterior = target_exterior;
        self.target_interior = target_interior;
    }

    /// zombie.iso.SearchMode.SearchModeFloat.update
    pub fn update(&mut self, delta: f32) {
        self.exterior = delta * self.target_exterior;
        self.interior = delta * self.target_interior;
    }

    /// zombie.iso.SearchMode.SearchModeFloat.equalise: each side lerps 1% toward its target until within 0.001.
    pub fn equalise(&mut self) {
        if !pz_math::equal(self.exterior, self.target_exterior, 0.001) {
            self.exterior = pz_math::lerp(self.exterior, self.target_exterior, 0.01);
        } else {
            self.exterior = self.target_exterior;
        }
        if !pz_math::equal(self.interior, self.target_interior, 0.001) {
            self.interior = pz_math::lerp(self.interior, self.target_interior, 0.01);
        } else {
            self.interior = self.target_interior;
        }
    }

    /// zombie.iso.SearchMode.SearchModeFloat.reset
    pub fn reset(&mut self) {
        self.exterior = 0.0;
        self.interior = 0.0;
    }

    /// zombie.iso.SearchMode.SearchModeFloat.resetAll
    pub fn reset_all(&mut self) {
        self.reset();
        self.target_interior = 0.0;
        self.target_exterior = 0.0;
    }
}
