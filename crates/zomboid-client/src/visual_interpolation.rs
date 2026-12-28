//! Interpolate presentation only. Collision, interaction, streaming, RNG and
//! the original animation event state still advance at the fixed 30 Hz tick.
use crate::desktop_player::DesktopPlayer;
use zomboid_engine::zombie::core::skinnedmodel::animation::pose::SkeletonPose;
use zomboid_engine::zombie::core::skinnedmodel::model::skinning_data::SkinningData;
use zomboid_scene::scene::Mover;

pub struct VisualSample {
    pub position: Mover,
    pub angle: f32,
    pub pose: SkeletonPose,
}
impl VisualSample {
    pub fn capture(player: &DesktopPlayer) -> Option<Self> {
        Some(Self {
            position: player.position(),
            angle: player.angle(),
            pose: player.controller.pose()?.clone(),
        })
    }
    pub fn interpolate(&self, player: &DesktopPlayer, alpha: f32) -> Result<Option<Self>, String> {
        let current = player
            .controller
            .pose()
            .ok_or("missing current visual pose")?;
        self.interpolate_pose(
            player.skinning(),
            player.position(),
            player.angle(),
            current,
            alpha,
        )
    }
    fn interpolate_pose(
        &self,
        skin: &SkinningData,
        p: Mover,
        angle: f32,
        current: &SkeletonPose,
        alpha: f32,
    ) -> Result<Option<Self>, String> {
        // AdvancedAnimator.setState / LiveAnimNode.update retain and blend
        // outgoing tracks. Completed poses remain continuous across ordinary
        // action-state changes; snapping here also jumps the camera ahead.
        // Retain the discontinuity guards for floor changes, teleports and
        // instant turns (IsoGameCharacter.OnAnimEvent_TurnAroundFlipSkeleton).
        let da = shortest_angle(self.angle, angle);
        if self.position.z.floor() != p.z.floor()
            || (self.position.x - p.x).hypot(self.position.y - p.y) > 0.75
            || (self.position.z - p.z).abs() > 0.5
            || da.abs() > std::f32::consts::FRAC_PI_2
        {
            return Ok(None);
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * alpha;
        Ok(Some(Self {
            position: Mover {
                x: lerp(self.position.x, p.x),
                y: lerp(self.position.y, p.y),
                z: lerp(self.position.z, p.z),
            },
            angle: self.angle + da * alpha,
            pose: SkeletonPose::interpolate_render(skin, &self.pose, current, alpha)?,
        }))
    }
}
fn shortest_angle(a: f32, b: f32) -> f32 {
    let pi = std::f32::consts::PI;
    (b - a + pi).rem_euclid(2.0 * pi) - pi
}
#[cfg(test)]
mod tests {
    use super::*;
    use zomboid_engine::org::lwjgl::util::vector::matrix4f::Matrix4f;
    use zomboid_engine::zombie::core::skinnedmodel::animation::pose::BonePose;
    #[test]
    fn rotation_crosses_wrap_on_short_arc() {
        let d = shortest_angle(179f32.to_radians(), (-179f32).to_radians());
        assert!((d.to_degrees() - 2.).abs() < 0.001);
    }
    #[test]
    fn completed_pose_transition_keeps_position_and_skeleton_on_same_timeline() {
        let skin = SkinningData::new(
            Default::default(),
            vec![Matrix4f::new()],
            vec![Matrix4f::new()],
            &[Matrix4f::new()],
            vec![-1],
            Default::default(),
        )
        .unwrap();
        let pose = |x: f32| {
            let mut local = BonePose::default();
            local.position.x = x;
            let matrix = local.matrix();
            SkeletonPose {
                local_prs: vec![local],
                local_transforms: vec![matrix],
                model_transforms: vec![matrix],
                blend_weights: vec![1.],
            }
        };
        let previous = VisualSample {
            position: Mover {
                x: 4.,
                y: 8.,
                z: 0.,
            },
            angle: 0.,
            pose: pose(0.),
        };
        let next = pose(2.);
        // Two completed samples during a walking-to-running or attack blend.
        let target = Mover {
            x: 4.25,
            y: 8.,
            z: 0.,
        };
        let halfway = previous
            .interpolate_pose(&skin, target, 0.2, &next, 0.5)
            .unwrap()
            .unwrap();
        assert_eq!(halfway.position.x, 4.125);
        assert_eq!(halfway.pose.model_transforms[0].m03, 1.);
        assert!((halfway.angle - 0.1).abs() < 1e-6);
        let first = previous
            .interpolate_pose(&skin, target, 0.2, &next, 0.)
            .unwrap()
            .unwrap();
        assert_eq!(first.position.x, 4.);
        assert_eq!(first.pose.model_transforms[0].m03, 0.);
        let last = previous
            .interpolate_pose(&skin, target, 0.2, &next, 1.)
            .unwrap()
            .unwrap();
        assert_eq!(last.position.x, 4.25);
        assert_eq!(last.pose.model_transforms[0].m03, 2.);
        // An original instantaneous 180-degree turn must still snap both
        // the world transform and skeleton together. Floor/teleport guards too.
        assert!(previous
            .interpolate_pose(&skin, target, std::f32::consts::PI, &next, 0.5)
            .unwrap()
            .is_none());
        assert!(previous
            .interpolate_pose(
                &skin,
                Mover {
                    x: 6.,
                    y: 8.,
                    z: 0.
                },
                0.,
                &next,
                0.5
            )
            .unwrap()
            .is_none());
        assert!(previous
            .interpolate_pose(
                &skin,
                Mover {
                    x: 4.,
                    y: 8.,
                    z: 1.
                },
                0.,
                &next,
                0.5
            )
            .unwrap()
            .is_none());
    }
}
