//! zombie.UpdateSchedulerSimulationLevel and what zombie.MovingObjectUpdateScheduler makes of an object: one far away
//! or out of sight is updated every 2nd, 4th, 8th or 16th frame, for that many frames at once.
use crate::zombie::characters::iso_zombie::ZombieState;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SimulationLevel {
    Sixteenth,
    Eighth,
    Quarter,
    Half,
    Full,
}

impl SimulationLevel {
    const VALUES: [Self; 5] = [
        Self::Sixteenth,
        Self::Eighth,
        Self::Quarter,
        Self::Half,
        Self::Full,
    ];

    /// zombie.UpdateSchedulerSimulationLevel.less
    pub fn less(self) -> Self {
        Self::VALUES[(self as usize).saturating_sub(1)]
    }

    /// zombie.UpdateSchedulerSimulationLevel.more
    pub fn more(self) -> Self {
        Self::VALUES[(self as usize + 1).min(4)]
    }

    /// zombie.UpdateSchedulerSimulationLevel.getFrameMod
    pub fn frame_mod(self) -> u64 {
        1 << (4 - self as u64)
    }

    /// State.getMinimumSimulationLevel of the zombie's states
    pub fn minimum_of(state: Option<ZombieState>) -> Self {
        use ZombieState as Z;
        match state {
            Some(Z::Falling | Z::RagdollOnGround) => Self::Full,
            Some(
                Z::Attack
                | Z::Bumped
                | Z::FakeDeadAttack
                | Z::Lunge
                | Z::StaggerBack
                | Z::VehicleCollision
                | Z::VehicleCollisionMinorStagger
                | Z::VehicleCollisionOnGround
                | Z::FallDown
                | Z::HitReaction
                | Z::FloorHitReaction,
            ) => Self::Half,
            Some(Z::ClimbFence | Z::ClimbWindow) => Self::Quarter,
            _ => Self::Sixteenth,
        }
    }

    /// zombie.MovingObjectUpdateScheduler.getUpdateSchedulerSimulationLevelForObject, with one player
    pub fn of_object(min_sim: Self, seen: Option<SeenByPlayer>, average_fps: f32) -> Self {
        let Some(o) = seen.filter(|_| min_sim != Self::Full) else {
            return min_sim;
        };
        let mut sim = Self::Full;
        if o.alpha < 0.25 && o.target_alpha < 0.25 {
            sim = sim.less();
            if o.distance > 10.0 {
                sim = sim.less();
            }
            if o.level_separation > 1 {
                sim = min_sim;
            }
        }
        if o.distance > 30.0 {
            sim = sim.less();
        }
        if o.distance > 60.0 {
            sim = sim.less();
            if average_fps < 20.0 {
                sim = sim.less();
            }
            if average_fps < 10.0 {
                sim = sim.less();
            }
        }
        if o.distance > 80.0 {
            sim = sim.less();
            if average_fps < 20.0 {
                sim = sim.less();
            }
        }
        for fps in [25.0, 35.0, 45.0, 55.0] {
            if average_fps > fps {
                sim = sim.more();
            }
        }
        sim.max(min_sim)
    }
}

/// An object that is rendered and not `isSceneCulled`, from the player.
#[derive(Clone, Copy, Debug)]
pub struct SeenByPlayer {
    /// IsoMovingObject.DistTo: along the two axes
    pub distance: f32,
    pub level_separation: i32,
    pub alpha: f32,
    pub target_alpha: f32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use SimulationLevel as L;

    /// Worked out by hand from MovingObjectUpdateScheduler.java.
    #[test]
    fn far_or_unseen_objects_update_less_often() {
        let at = |distance, alpha, level_separation| {
            Some(SeenByPlayer {
                distance,
                level_separation,
                alpha,
                target_alpha: alpha,
            })
        };
        let min = L::Sixteenth;
        // out of the scene, unless the state asks for more
        assert_eq!(L::of_object(min, None, 60.0).frame_mod(), 16);
        assert_eq!(L::of_object(L::Half, None, 60.0).frame_mod(), 2);
        // seen: full until far away; 60 frames a second leave everything in the scene at full
        assert_eq!(L::of_object(min, at(20.0, 1.0, 0), 20.0), L::Full);
        assert_eq!(L::of_object(min, at(31.0, 1.0, 0), 20.0), L::Half);
        assert_eq!(L::of_object(min, at(90.0, 1.0, 0), 30.0), L::Quarter);
        assert_eq!(L::of_object(min, at(90.0, 1.0, 0), 60.0), L::Full);
        // unseen
        assert_eq!(L::of_object(min, at(5.0, 0.0, 0), 20.0), L::Half);
        assert_eq!(L::of_object(min, at(11.0, 0.0, 0), 30.0), L::Half);
        assert_eq!(L::of_object(min, at(5.0, 0.0, 2), 20.0), L::Sixteenth);
        assert_eq!(L::of_object(L::Full, at(90.0, 0.0, 2), 5.0), L::Full);
    }
}
