//! zombie.iso.weather.fx.SteppedUpdateFloat: a value that moves to its target by at most a step per update.
use crate::java::{math_max_f32, math_min_f32};

/// zombie.iso.weather.fx.SteppedUpdateFloat
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SteppedUpdateFloat {
    current: f32,
    step: f32,
    target: f32,
    min: f32,
    max: f32,
}

impl SteppedUpdateFloat {
    /// zombie.iso.weather.fx.SteppedUpdateFloat(float current, float step, float min, float max)
    pub fn new(current: f32, step: f32, min: f32, max: f32) -> Self {
        SteppedUpdateFloat {
            current,
            step,
            target: current,
            min,
            max,
        }
    }

    /// zombie.iso.weather.fx.SteppedUpdateFloat.value
    pub fn value(&self) -> f32 {
        self.current
    }

    /// zombie.iso.weather.fx.SteppedUpdateFloat.setTarget: clamped to min..max.
    pub fn set_target(&mut self, target: f32) {
        self.target = math_max_f32(self.min, math_min_f32(self.max, target));
    }

    /// zombie.iso.weather.fx.SteppedUpdateFloat.getTarget
    pub fn get_target(&self) -> f32 {
        self.target
    }

    /// zombie.iso.weather.fx.SteppedUpdateFloat.overrideCurrentValue
    pub fn override_current_value(&mut self, f: f32) {
        self.current = f;
    }

    /// zombie.iso.weather.fx.SteppedUpdateFloat.update
    pub fn update(&mut self, delta: f32) {
        if self.current != self.target {
            if self.target > self.current {
                self.current += self.step * delta;
                if self.current > self.target {
                    self.current = self.target;
                }
            } else if self.target < self.current {
                self.current -= self.step * delta;
                if self.current < self.target {
                    self.current = self.target;
                }
            }
        }
    }
}
