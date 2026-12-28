//! IsoGameCharacter.updateFalling's single-player vertical integration.
//! Geometry is supplied by the resident scene, never by a synthetic plane.
use super::player_landing::{FallDamage, ISO_FALL_ACCELERATION};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallingStep {
    pub z: f32,
    pub speed: f32,
    pub fall_time: f32,
    pub falling: bool,
    pub on_ground: bool,
    pub impact: Option<f32>,
}

/// Original acceleration, half-acceleration displacement and interpolated
/// impact speed. height_above_floor is the result of getHeightAboveFloor,
/// not the distance travelled during the tick.
pub fn update_falling(
    z: f32,
    last_speed: f32,
    height_above_floor: f32,
    dt: f32,
    should_fall: bool,
) -> Result<FallingStep, String> {
    if ![z, last_speed, height_above_floor, dt]
        .iter()
        .all(|v| v.is_finite())
        || last_speed < 0.0
        || dt < 0.0
        || (dt == 0.0 && height_above_floor < 0.0)
    {
        return Err("invalid resident fall geometry or time".into());
    }
    if !should_fall {
        return Ok(FallingStep {
            z,
            speed: 0.0,
            fall_time: 0.0,
            falling: false,
            on_ground: true,
            impact: None,
        });
    }
    let speed_delta = ISO_FALL_ACCELERATION * dt;
    let speed = last_speed + speed_delta;
    let delta = last_speed * dt + 2.5005207_f32 * dt * dt;
    let new_z = z - delta;
    let floor_z = z - height_above_floor;
    if new_z < floor_z {
        let fraction = height_above_floor / delta;
        let impact_speed = last_speed + speed_delta * fraction;
        Ok(FallingStep {
            z: floor_z,
            speed: 0.0,
            fall_time: 0.0,
            falling: false,
            on_ground: true,
            impact: Some(impact_speed),
        })
    } else {
        Ok(FallingStep {
            z: new_z,
            speed,
            fall_time: speed / ISO_FALL_ACCELERATION,
            falling: FallDamage::from_speed(speed).is_fall(),
            on_ground: false,
            impact: None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallFloorInputs {
    pub height_above_floor: f32,
    pub min_floor_z: i32,
    pub natural_floor: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standing_has_zero_impact_and_climbing_resets_speed() {
        let standing = update_falling(2.0, 0.0, 0.0, 1.0 / 30.0, true).unwrap();
        assert_eq!(standing.impact, Some(0.0));
        assert_eq!(standing.z, 2.0);
        assert!(standing.on_ground && !standing.falling);
        let climbing = update_falling(2.0, 2.0, 1.0, 1.0 / 30.0, false).unwrap();
        assert_eq!(climbing.z, 2.0);
        assert_eq!(climbing.speed, 0.0);
        assert_eq!(climbing.impact, None);
    }
    #[test]
    fn impact_uses_fraction_of_final_step() {
        let mut z = 1.0;
        let mut speed = 0.0;
        let mut saw_falling = false;
        for _ in 0..60 {
            let s = update_falling(z, speed, z, 1.0 / 30.0, true).unwrap();
            saw_falling |= s.falling;
            z = s.z;
            speed = s.speed;
            if let Some(impact) = s.impact {
                assert!(saw_falling && s.on_ground);
                assert_eq!(z, 0.0);
                assert!((impact - (2.0 * ISO_FALL_ACCELERATION).sqrt()).abs() < 0.005);
                return;
            }
        }
        panic!("fall did not land");
    }
}
