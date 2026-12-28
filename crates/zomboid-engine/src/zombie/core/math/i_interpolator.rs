//! zombie.core.math.IInterpolator
use super::interpolators::lerp_polyline::LerpPolyline;
use super::interpolators::lerp_sequence::LerpSequence;
use super::interpolators::{LerpEaseInQuad, LerpEaseOutInQuad, LerpEaseOutQuad, LerpLinear};

/// zombie.core.math.IInterpolator: the subclasses `InterpolatorSlot` can hold.
#[derive(Clone, Debug, PartialEq)]
pub enum IInterpolator {
    EaseInQuad(LerpEaseInQuad),
    EaseOutInQuad(LerpEaseOutInQuad),
    EaseOutQuad(LerpEaseOutQuad),
    Linear(LerpLinear),
    One,
    Polyline(LerpPolyline),
    Sequence(LerpSequence),
    Zero,
}

impl IInterpolator {
    /// zombie.core.math.IInterpolator.lerp. (`out` null of a sequence's point is a NullPointerException there: the
    /// point then keeps its Linear default here.)
    pub fn lerp(&self, alpha: f32) -> f32 {
        use super::pz_math::{self, lerp};
        match self {
            IInterpolator::EaseInQuad(l) => lerp(
                l.start_value,
                l.end_value,
                pz_math::lerp_func_ease_in_quad(alpha),
            ),
            IInterpolator::EaseOutInQuad(l) => lerp(
                l.start_value,
                l.end_value,
                pz_math::lerp_func_ease_out_in_quad(alpha),
            ),
            IInterpolator::EaseOutQuad(l) => lerp(
                l.start_value,
                l.end_value,
                pz_math::lerp_func_ease_out_quad(alpha),
            ),
            IInterpolator::Linear(l) => lerp(l.start_value, l.end_value, alpha),
            IInterpolator::One => 1.0,
            IInterpolator::Polyline(l) => l.lerp(alpha),
            IInterpolator::Sequence(l) => l.lerp(alpha),
            IInterpolator::Zero => 0.0,
        }
    }

    /// java.lang.Class.getSimpleName of the instance.
    pub fn simple_name(&self) -> &'static str {
        match self {
            IInterpolator::EaseInQuad(_) => "LerpEaseInQuad",
            IInterpolator::EaseOutInQuad(_) => "LerpEaseOutInQuad",
            IInterpolator::EaseOutQuad(_) => "LerpEaseOutQuad",
            IInterpolator::Linear(_) => "LerpLinear",
            IInterpolator::One => "LerpOne",
            IInterpolator::Polyline(_) => "LerpPolyline",
            IInterpolator::Sequence(_) => "LerpSequence",
            IInterpolator::Zero => "LerpZero",
        }
    }
}
