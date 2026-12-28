//! zombie.ui.UITransition: a fade's progress. Its clock is the static `currentTimeMS`/`elapsedTimeMS` pair
//! (`TransitionClock`) that `UpdateAll` advances once a frame from System.currentTimeMillis (UIManager.render).
#[derive(Clone, Debug, PartialEq)]
pub struct UITransition {
    pub duration: f32,
    pub elapsed: f32,
    pub frac: f32,
    pub fade_out: bool,
    pub ignore_update_time: bool,
    pub update_time_ms: i64,
}

/// UITransition's statics `currentTimeMS` and `elapsedTimeMS` (0 before the first UpdateAll).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransitionClock {
    pub current_time_ms: i64,
    pub elapsed_time_ms: i64,
}

impl TransitionClock {
    /// zombie.ui.UITransition.UpdateAll, `now_ms` being System.currentTimeMillis()
    pub fn update_all(&mut self, now_ms: i64) {
        self.elapsed_time_ms = now_ms - self.current_time_ms;
        self.current_time_ms = now_ms;
    }
}

impl Default for UITransition {
    fn default() -> Self {
        UITransition {
            duration: 100.0,
            elapsed: 0.0,
            frac: 0.0,
            fade_out: false,
            ignore_update_time: false,
            update_time_ms: 0,
        }
    }
}

impl UITransition {
    /// zombie.ui.UITransition.init
    pub fn init(&mut self, duration: f32, fade_out: bool) {
        self.duration = duration.max(1.0);
        if self.frac >= 1.0 {
            self.elapsed = 0.0;
        } else if self.fade_out != fade_out {
            self.elapsed = (1.0 - self.frac) * self.duration;
        } else {
            self.elapsed = self.frac * self.duration;
        }
        self.fade_out = fade_out;
    }

    /// zombie.ui.UITransition.update
    pub fn update(&mut self, clock: TransitionClock) {
        if !self.ignore_update_time && self.update_time_ms != 0 {
            let ms_duration = self.duration as i64;
            if self.update_time_ms + ms_duration < clock.current_time_ms {
                self.elapsed = self.duration;
            }
        }
        self.update_time_ms = clock.current_time_ms;
        self.frac = self.elapsed / self.duration;
        self.elapsed = (self.elapsed + clock.elapsed_time_ms as f32).min(self.duration);
    }

    /// zombie.ui.UITransition.fraction
    pub fn fraction(&self) -> f32 {
        if self.fade_out {
            1.0 - self.frac
        } else {
            self.frac
        }
    }

    /// zombie.ui.UITransition.setFadeIn
    pub fn set_fade_in(&mut self, fade_in: bool) {
        if fade_in {
            if self.fade_out {
                self.init(100.0, false);
            }
        } else if !self.fade_out {
            self.init(200.0, true);
        }
    }
}
