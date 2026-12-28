//! zombie.ui.ScreenFader: a full-screen black quad whose alpha goes 1 -> 0 (or 0 -> 1) over 350 ms of
//! System.currentTimeMillis.
use crate::zombie::core::sprite_renderer::SpriteRenderer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    StartFadeToBlack,
    UpdateFadeToBlack,
    Hold,
    StartFadeFromBlack,
    UpdateFadeFromBlack,
}

/// zombie.ui.ScreenFader
#[derive(Clone, Debug)]
pub struct ScreenFader {
    stage: Stage,
    alpha: f32,
    target_alpha: f32,
    fade_start_ms: i64,
}

impl Default for ScreenFader {
    /// The field initialisers: StartFadeToBlack, alpha 0, targetAlpha 1.
    fn default() -> Self {
        ScreenFader {
            stage: Stage::StartFadeToBlack,
            alpha: 0.0,
            target_alpha: 1.0,
            fade_start_ms: 0,
        }
    }
}

/// `PZMath.clamp((float)(now - start) / 350.0F, 0.0F, 1.0F)`
fn progress(now_ms: i64, start_ms: i64) -> f32 {
    ((now_ms - start_ms) as f32 / 350.0f32).clamp(0.0, 1.0)
}

impl ScreenFader {
    /// zombie.ui.ScreenFader.startFadeToBlack
    pub fn start_fade_to_black(&mut self) {
        self.alpha = 0.0;
        self.stage = Stage::StartFadeToBlack;
    }

    /// zombie.ui.ScreenFader.startFadeFromBlack
    pub fn start_fade_from_black(&mut self) {
        self.alpha = 1.0;
        self.stage = Stage::StartFadeFromBlack;
    }

    /// zombie.ui.ScreenFader.update, `now_ms` being System.currentTimeMillis()
    pub fn update(&mut self, now_ms: i64) {
        match self.stage {
            Stage::StartFadeToBlack => {
                self.target_alpha = 1.0;
                self.stage = Stage::UpdateFadeToBlack;
                self.fade_start_ms = now_ms;
            }
            Stage::UpdateFadeToBlack => {
                self.alpha = progress(now_ms, self.fade_start_ms);
                if self.alpha >= self.target_alpha {
                    self.stage = Stage::Hold;
                }
            }
            Stage::Hold => {}
            Stage::StartFadeFromBlack => {
                self.target_alpha = 0.0;
                self.stage = Stage::UpdateFadeFromBlack;
                self.fade_start_ms = now_ms;
            }
            Stage::UpdateFadeFromBlack => {
                self.alpha = 1.0 - progress(now_ms, self.fade_start_ms);
                if self.alpha <= self.target_alpha {
                    self.stage = Stage::Hold;
                }
            }
        }
    }

    /// zombie.ui.ScreenFader.render: `renderi(null, 0, 0, screenW, screenH, 0, 0, 0, alpha)`
    pub fn render(&self, sr: &mut SpriteRenderer, screen_w: i32, screen_h: i32) {
        sr.renderi(None, 0, 0, screen_w, screen_h, 0.0, 0.0, 0.0, self.alpha);
    }

    /// zombie.ui.ScreenFader.isFading
    pub fn is_fading(&self) -> bool {
        self.stage != Stage::Hold
    }

    /// zombie.ui.ScreenFader.getAlpha
    pub fn get_alpha(&self) -> f32 {
        self.alpha
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// startFadeFromBlack, then updates over the 350 ms: alpha 1 until the first update starts the clock, 0.5 halfway,
    /// 0 and no longer fading at the end.
    #[test]
    fn fade_from_black_takes_350_ms() {
        let mut f = ScreenFader::default();
        f.start_fade_from_black();
        f.update(1000);
        assert!(f.is_fading());
        assert_eq!(f.get_alpha(), 1.0);
        f.update(1175);
        assert_eq!(f.get_alpha(), 0.5);
        f.update(1350);
        assert_eq!(f.get_alpha(), 0.0);
        assert!(!f.is_fading());
    }
}
