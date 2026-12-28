//! The drops that hit the ground: zombie.iso.IsoChunkLevel.updateRainSplashes / renderRainSplashes and
//! zombie.iso.IsoGridSquare.renderRainSplash.
use crate::java::JavaRandom;
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// The splashes of one chunk level (IsoChunkLevel.rainSplashFrame, rainFlags, raining) and the place of each on its
/// square (IsoGridSquare.splashX, splashY). Squares by `x + y * 8`.
#[derive(Clone, Debug)]
pub struct RainSplashes {
    raining: bool,
    frame: [f32; 64],
    new: [bool; 64],
    at: [[f32; 2]; 64],
}

impl Default for RainSplashes {
    fn default() -> Self {
        RainSplashes {
            raining: false,
            frame: [-1.0; 64],
            new: [false; 64],
            at: [[0.0; 2]; 64],
        }
    }
}

impl RainSplashes {
    /// zombie.iso.IsoChunkLevel.updateRainSplashes, once a frame for a level on screen. `intensity`:
    /// RainManager.rainIntensity (0 without rain; IsoCell.rainIntensity, a debug value, is 0). `lock_fps`:
    /// PerformanceSettings.getLockFPS
    pub fn update<R: JavaRandom>(
        &mut self,
        intensity: f32,
        paused: bool,
        lock_fps: i32,
        rand: &mut RandAbstract<R>,
    ) {
        if intensity > 0.0 {
            self.raining = true;
            if !paused {
                let i = ((intensity / 0.2).floor() as i32 + 1).min(5);
                let fps = lock_fps as f32;
                // Rand.AdjustForFramerate
                let chance = (((5.0 / i as f32) as i32 * 100) as f32 * (fps / 30.0)) as i32;
                for (frame, new) in self.frame.iter_mut().zip(&mut self.new) {
                    if *frame < 0.0 {
                        if rand.next_bool(chance) {
                            *frame = 0.0;
                            *new = true;
                        }
                    } else {
                        *frame += 0.08 * (30.0 / fps);
                        if *frame >= 1.0 {
                            *frame = -1.0;
                        }
                    }
                }
            }
        } else if self.raining {
            self.raining = false;
            self.frame = [-1.0; 64];
        }
    }

    /// zombie.iso.IsoChunkLevel.renderRainSplashes with IsoGridSquare.renderRainSplash: `draw(x, y, frame, place on the
    /// square)` for each splash of a square drawn. `shown` is `shouldRenderSquare`, `wet` the test inside
    /// renderRainSplash (could be seen, exterior, solid floor, no vegetation).
    pub fn render<R: JavaRandom>(
        &mut self,
        rand: &mut RandAbstract<R>,
        shown: impl Fn(i32, i32) -> bool,
        wet: impl Fn(i32, i32) -> bool,
        mut draw: impl FnMut(i32, i32, i32, [f32; 2]),
    ) {
        if !self.raining {
            return;
        }
        for i in 0..64 {
            let (x, y) = (i as i32 % 8, i as i32 / 8);
            if self.frame[i] < 0.0 || !shown(x, y) {
                continue;
            }
            if wet(x, y) {
                if self.new[i] {
                    let sx = rand.next_float(0.1, 0.9);
                    self.at[i] = [sx, rand.next_float(0.1, 0.9)];
                }
                draw(x, y, (self.frame[i] * 4.0) as i32, self.at[i]);
            }
            self.new[i] = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::Random;

    #[test]
    fn splashes_only_in_the_rain() {
        let mut rand = RandAbstract::new(Random::new(3));
        let mut s = RainSplashes::default();
        let mut count = |s: &mut RainSplashes, intensity: f32| {
            let mut n = 0;
            for _ in 0..400 {
                s.update(intensity, false, 60, &mut rand);
                s.render(
                    &mut rand,
                    |_, _| true,
                    |x, _| x != 0,
                    |x, _, frame, at| {
                        assert!(x != 0 && (0..4).contains(&frame));
                        assert!(at.iter().all(|v| (0.1..0.9).contains(v)));
                        n += 1;
                    },
                );
            }
            n
        };
        assert_eq!(count(&mut s, 0.0), 0);
        let light = count(&mut s, 0.1);
        let heavy = count(&mut s, 1.0);
        assert!(0 < light && light < heavy, "{light} {heavy}");
        assert_eq!(count(&mut s, 0.0), 0);
    }
}
