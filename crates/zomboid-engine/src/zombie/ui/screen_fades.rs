//! The black over the screen that zombie.ui.UIManager keeps: its own fade (`FadeIn`, `FadeOut`, `renderFadeOverlay`) and
//! the one of each player (UIManager.FadeInfo, which sleeping uses).

/// zombie.ui.UIManager.FadeInfo
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FadeInfo {
    pub fade_before_ui: bool,
    pub fade_alpha: f32,
    pub fade_time: i32,
    pub fade_time_max: i32,
    pub fading_out: bool,
}

impl Default for FadeInfo {
    fn default() -> Self {
        FadeInfo {
            fade_before_ui: false,
            fade_alpha: 0.0,
            fade_time: 2,
            fade_time_max: 2,
            fading_out: false,
        }
    }
}

impl FadeInfo {
    /// zombie.ui.UIManager.FadeInfo.FadeIn and FadeOut
    pub fn fade(&mut self, seconds: i32, out: bool, lock_fps: i32) {
        let ticks = seconds.wrapping_mul(30) as f32 * (lock_fps as f32 / 30.0);
        self.fade_time_max = ticks as i32;
        self.fade_time = self.fade_time_max;
        self.fading_out = out;
    }

    /// zombie.ui.UIManager.FadeInfo.update
    pub fn update(&mut self) {
        self.fade_time = self.fade_time.wrapping_sub(1);
    }

    /// zombie.ui.UIManager.FadeInfo.render up to its DrawTexture: the black's alpha, None when nothing is drawn
    #[allow(clippy::manual_clamp)] // the original's two tests
    pub fn render(&mut self) -> Option<f32> {
        self.fade_alpha = self.fade_time as f32 / self.fade_time_max as f32;
        if self.fade_alpha > 1.0 {
            self.fade_alpha = 1.0;
        }
        if self.fade_alpha < 0.0 {
            self.fade_alpha = 0.0;
        }
        if self.fading_out {
            self.fade_alpha = 1.0 - self.fade_alpha;
        }
        // `!(getFadeAlpha() <= 0.0F)`: a NaN (0 / 0) is drawn
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        let drawn = !(self.fade_alpha <= 0.0);
        drawn.then_some(self.fade_alpha)
    }
}

/// UIManager's fade statics, as the class leaves them when it loads
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenFades {
    pub fade_alpha: f32,
    pub fade_in_time_max: i32,
    pub fade_in_time: i32,
    pub fading_out: bool,
    pub fade_before_ui: bool,
    pub last_alpha: f32,
    pub player_fade_info: [FadeInfo; 4],
}

impl Default for ScreenFades {
    fn default() -> Self {
        ScreenFades {
            fade_alpha: 1.0,
            fade_in_time_max: 180,
            fade_in_time: 180,
            fading_out: false,
            fade_before_ui: false,
            last_alpha: 10000.0,
            player_fade_info: [FadeInfo::default(); 4],
        }
    }
}

impl ScreenFades {
    /// The fades in zombie.ui.UIManager.init
    pub fn init(&mut self) {
        self.fade_before_ui = false;
        for p in &mut self.player_fade_info {
            p.fade_before_ui = false;
            p.fade_time = 0;
            p.fading_out = false;
        }
    }

    /// zombie.ui.UIManager.FadeIn(double) and FadeOut(double)
    pub fn fade(&mut self, seconds: f64, out: bool, lock_fps: i32) {
        self.fade_in_time_max = (seconds * 30.0 * f64::from(lock_fps as f32 / 30.0)) as i32;
        self.fade_in_time = self.fade_in_time_max.max(0);
        self.fading_out = out;
    }

    /// The fades in zombie.ui.UIManager.update
    pub fn update(&mut self, num_players: usize) {
        self.fade_in_time = self.fade_in_time.wrapping_sub(1).max(0);
        for p in self.player_fade_info.iter_mut().take(num_players) {
            p.update();
        }
    }

    /// zombie.ui.UIManager.setFadeAlpha
    fn set_fade_alpha(&mut self, v: f64) {
        self.fade_alpha = (v as f32).clamp(0.0, 1.0);
    }

    /// zombie.ui.UIManager.renderFadeOverlay up to its DrawTexture: the black's alpha over the whole screen, None when
    /// nothing is drawn (`camera_character` is `IsoCamera.getCameraCharacter() != null`)
    pub fn render_fade_overlay(&mut self, camera_character: bool) -> Option<f32> {
        self.set_fade_alpha(f64::from(
            self.fade_in_time as f32 / self.fade_in_time_max as f32,
        ));
        if self.fading_out {
            self.set_fade_alpha(1.0 - f64::from(self.fade_alpha));
        }
        (camera_character && self.fade_alpha > 0.0).then_some(self.fade_alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_black_leaves_in_the_seconds_asked() {
        // 0.35 s at 60 frames a second: 21 frames, the first at 20 / 21
        let mut f = ScreenFades::default();
        f.fade(f64::from(0.35_f32), false, 60);
        assert_eq!(f.fade_in_time_max, 20);
        let mut frames = 0;
        loop {
            f.update(1);
            if f.render_fade_overlay(true).is_none() {
                break;
            }
            frames += 1;
        }
        assert_eq!(frames, 19);
    }

    #[test]
    fn a_player_fading_out_stays_black() {
        let mut p = FadeInfo::default();
        p.fade(1, true, 30);
        assert_eq!(p.render(), None);
        for _ in 0..40 {
            p.update();
        }
        assert_eq!(p.render(), Some(1.0));
    }
}
