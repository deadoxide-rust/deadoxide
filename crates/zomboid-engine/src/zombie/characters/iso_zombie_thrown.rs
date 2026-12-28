//! The corpse the player throws over a fence, out of a window or into a container:
//! zombie.ai.states.GrappledThrownOverFenceState, GrappledThrownOutWindowState and GrappledThrownIntoContainerState.
use super::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use super::iso_zombie_climb::{get_hoppable_to, FenceParams};
use super::iso_zombie_sp::SpRead;
use super::iso_zombie_thump::ThumpTarget;
use crate::java;
use crate::zombie::audio::zombie_sounds::ZombieCue;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::advancedanimation::anim_event::AnimEvent;
use crate::zombie::iso::iso_directions::IsoDirections;

/// `GrappledThrownIntoContainerState.setParams`; the container itself is the host's
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContainerParams {
    /// `END_X`, `END_Y`: the square of `ItemContainer.getWorldPosition`
    pub end: (i32, i32),
    /// `DIR_X`, `DIR_Y`: where the corpse faced when it was thrown
    pub dir: (f32, f32),
}

/// What a corpse keeps for the three states.
#[derive(Clone, Copy, Debug, Default)]
pub struct ThrownFields {
    pub container: Option<ContainerParams>,
    /// `isRendered` is false
    pub hidden: bool,
    /// The event DepositInContainer came: the corpse dies at the end of the tick, and its body is the container's
    pub deposit: bool,
    pub deposited: bool,
}

impl IsoZombie {
    /// GrappledThrownOverFenceState.setParams(owner, startSquare, dir)
    pub fn throw_over_fence(&mut self, (x, y, z): (i32, i32, i32), dir: IsoDirections) {
        self.sp.climb.fence = Some(FenceParams {
            start: (x, y),
            z,
            end: (x + dir.dx(), y + dir.dy()),
            dir,
            zombie_on_floor: false,
            prev_state: self.current_state,
            // the state stores these and never reads them
            counter: false,
            solid_floor: true,
        });
    }

    /// GrappledThrownOutWindowState.setParams(owner, windowObject): the sides of the window as the corpse sees them
    pub fn throw_out_window(
        &mut self,
        rd: &SpRead,
        window: ThumpTarget,
        north: bool,
    ) -> Result<(), String> {
        self.sp.climb.window = Some(self.window_params(rd, window, north)?);
        Ok(())
    }

    /// GrappledThrownIntoContainerState.setParams(owner, targetContainer), `to`: the container's world position
    pub fn throw_into_container(&mut self, to: [f32; 2]) {
        let f = self.character.forward_direction;
        self.sp.thrown.container = Some(ContainerParams {
            end: (pz_math::fastfloor(to[0]), pz_math::fastfloor(to[1])),
            dir: (f.x, f.y),
        });
    }

    /// IsoGameCharacter.setForwardDirectionFromAnimAngle
    fn set_forward_direction_from_anim_angle(&mut self) -> Result<(), String> {
        let angle = self.anim_angle_radians();
        self.set_direction_angle_radians(angle)
    }

    /// GrappledThrownOverFenceState.enter
    pub(super) fn thrown_over_fence_enter(&mut self) -> Result<(), String> {
        self.sp_set_bool("ClimbingFence", true)?;
        self.sp_set_bool("ClimbFenceStarted", false)?;
        self.sp_set_bool("ClimbFenceFinished", false)
    }

    /// GrappledThrownOverFenceState.execute
    pub(super) fn thrown_over_fence_execute(&mut self, world: &ZombieWorld) -> Result<(), String> {
        let Some(p) = self.sp.climb.fence else {
            return Ok(());
        };
        let front = self.sp.fall_on_front;
        let dir = if front { p.dir.rot180() } else { p.dir };
        self.character.set_forward_iso_direction(dir)?;
        if !self.plain_bool("ClimbFenceStarted") {
            return Ok(());
        }
        let (x, y) = past_edge(p.start, p.dir);
        let m = &self.character.moving;
        let (xi, yi) = (pz_math::fastfloor(m.x), pz_math::fastfloor(m.y));
        if xi != pz_math::fastfloor(x) && matches!(p.dir, IsoDirections::W | IsoDirections::E) {
            self.slide_by(world, true, x, 0.05);
        } else if xi == p.end.0 {
            let end = p.end.0 as f32;
            self.sp.next_x = pz_math::clamp(self.sp.next_x, end + 0.01, end + 0.99);
        }
        if yi != pz_math::fastfloor(y) && matches!(p.dir, IsoDirections::N | IsoDirections::S) {
            self.slide_by(world, false, y, 0.05);
        } else if yi == p.end.1 {
            let end = p.end.1 as f32;
            self.sp.next_y = pz_math::clamp(self.sp.next_y, end + 0.01, end + 0.99);
        }
        Ok(())
    }

    /// GrappledThrownOverFenceState.exit
    pub(super) fn thrown_over_fence_exit(&mut self) -> Result<(), String> {
        for name in [
            "ClimbingFence",
            "ClimbFenceFinished",
            "ClimbFenceOutcome",
            "ClimbFenceStarted",
            "ClimbFenceFlopped",
            "PlayerVoiceSound",
            "VaultOverSprint",
            "VaultOverRun",
        ] {
            self.sp_clear_variable(name)?;
        }
        if let Some(p) = self
            .sp
            .climb
            .fence
            .filter(|_| self.sp.anim_player.is_some())
        {
            let end = (p.end.0 as f32, p.end.1 as f32);
            let m = &self.character.moving;
            let (x, y) = if p.dir.dy() != 0 {
                let y = pz_math::clamp(m.y, end.1 + 0.01, end.1 + 0.99);
                (end.0 + 0.5, y)
            } else {
                let x = pz_math::clamp(m.x, end.0 + 0.01, end.0 + 0.99);
                (x, end.1 + 0.5)
            };
            self.set_x(x);
            self.sp.next_x = x;
            self.set_y(y);
            self.sp.next_y = y;
            self.face_forward();
        }
        self.set_forward_direction_from_anim_angle()
    }

    /// `getAnimationPlayer().setTargetAndCurrentDirection(getForwardDirection())`
    fn face_forward(&mut self) {
        let f = self.character.forward_direction;
        if let Some(a) = self.sp.anim_player.as_mut() {
            a.set_target_and_current_direction(f.x, f.y);
        }
    }

    /// GrappledThrownOutWindowState.execute (`isWindowClosing`: no player is closing the window)
    pub(super) fn thrown_out_window_execute(&mut self, world: &ZombieWorld) -> Result<(), String> {
        let Some(p) = self.sp.climb.window else {
            return Ok(());
        };
        let started = self.plain_bool("ClimbWindowStarted");
        if started {
            let front = self.sp.fall_on_front;
            let dir = if front { p.dir.rot180() } else { p.dir };
            self.character.set_forward_iso_direction(dir)?;
        }
        let outcome = self.plain_string("ClimbWindowOutcome");
        if self.plain_bool("TransitioningThroughWindow")
            && !matches!(
                outcome.as_str(),
                "back" | "fallback" | "lunge" | "obstacle" | "obstacleEnd"
            )
        {
            let north = matches!(p.dir, IsoDirections::N | IsoDirections::S);
            let west = matches!(p.dir, IsoDirections::W | IsoDirections::E);
            let middle = (p.start.0 as f32 + 0.5, p.start.1 as f32 + 0.5);
            if self.character.moving.x != middle.0 && north {
                self.slide_by(world, true, middle.0, 0.25);
            }
            if self.character.moving.y != middle.1 && west {
                self.slide_by(world, false, middle.1, 0.25);
            }
            let (x, y) = past_edge(p.start, p.dir);
            if pz_math::fastfloor(self.character.moving.x) != pz_math::fastfloor(x) && west {
                self.slide_by(world, true, x, 0.1);
            }
            if pz_math::fastfloor(self.character.moving.y) != pz_math::fastfloor(y) && north {
                self.slide_by(world, false, y, 0.1);
            }
        }
        if started && java::equals_ignore_case(&self.plain_string("ClimbWindowOutcome"), "fall") {
            self.sp.landing.falling = true;
        }
        Ok(())
    }

    /// GrappledThrownOutWindowState.exit
    pub(super) fn thrown_out_window_exit(&mut self) -> Result<(), String> {
        self.climb_window_exit()?;
        self.sp_clear_variable("grappledThrownOutWindow")?;
        self.face_forward();
        Ok(())
    }

    /// GrappledThrownIntoContainerState.enter
    pub(super) fn thrown_into_container_enter(&mut self) -> Result<(), String> {
        self.sp_set_bool("ClimbingContainer", true)?;
        self.sp_set_bool("ClimbContainerStarted", false)?;
        self.sp_set_bool("ClimbContainerFinished", false)?;
        self.sp_set_string("ClimbContainerOutcome", "")
    }

    /// GrappledThrownIntoContainerState.execute
    pub(super) fn thrown_into_container_execute(
        &mut self,
        world: &ZombieWorld,
    ) -> Result<(), String> {
        let p = (self.sp.thrown.container)
            .ok_or("GrappledThrownIntoContainerState.execute: no parameters were set")?;
        let (x, y) = p.dir;
        if self.sp.fall_on_front {
            self.character.set_forward_direction(x, y)?;
        } else {
            self.character.set_forward_direction(-x, -y)?;
        }
        if self.plain_bool("ClimbContainerStarted") {
            self.slide_by(world, true, p.end.0 as f32, 0.05);
            self.slide_by(world, false, p.end.1 as f32, 0.05);
        }
        Ok(())
    }

    /// GrappledThrownIntoContainerState.exit
    pub(super) fn thrown_into_container_exit(&mut self) -> Result<(), String> {
        for name in [
            "ClimbingContainer",
            "ClimbContainerStarted",
            "ClimbContainerFinished",
            "ClimbContainerOutcome",
            "PlayerVoiceSound",
        ] {
            self.sp_clear_variable(name)?;
        }
        self.set_forward_direction_from_anim_angle()
    }

    /// The anim event listeners of the three states (PlayerVoiceSound is a player's)
    pub(super) fn thrown_anim_event(
        &mut self,
        rand: &mut RandAbstract<java::Random>,
        rd: &SpRead,
        event: &AnimEvent,
    ) -> Result<(), String> {
        let Some(name) = event.event_name.as_deref() else {
            return Ok(());
        };
        let is = |n: &str| java::equals_ignore_case(name, n);
        match self.current_state {
            Some(ZombieState::ThrownIntoContainer) if is("DepositInContainer") => {
                self.sp.thrown.deposit = true;
            }
            Some(ZombieState::ThrownOutWindow) => {
                // SoundManager.isListenerInRange(x, y, 10)
                if !is("PlayWindowSound") || self.listener_within(rd, 10.0) {
                    self.climb_window_anim_event(rand, rd, event)?;
                }
            }
            Some(ZombieState::ThrownOverFence)
                if is("PlayFenceSound") && self.listener_within(rd, 10.0) =>
            {
                let Some(p) = self.sp.climb.fence else {
                    return Ok(());
                };
                let square = |(x, y)| rd.squares.get_grid_square(x, y, p.z);
                let (Some(start), Some(end)) = (square(p.start), square(p.end)) else {
                    return Ok(());
                };
                let Some(fence) = get_hoppable_to(rd, start, end) else {
                    return Ok(());
                };
                let w = rd.world;
                let trip = crate::zombie::audio::player_sounds::FenceObject::of(
                    fence, &w.sprites, &w.alias,
                )
                .trip_type();
                let sound = event.parameter_value.as_deref();
                let file = sound.unwrap_or_default().to_string();
                let cue = ZombieCue::With(file, "TripObstacleType", trip);
                self.sp.notes.push(cue);
                super::iso_zombie_sp::play_sound_impl(w.game_sounds.as_ref(), sound, rand)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// IsoGameCharacter.becomeCorpseItem of a corpse that reached its container: `die()`. The body becomes an item where
    /// the container is; one that no longer fits stays where it fell.
    pub(super) fn deposit(&mut self, world: &mut ZombieWorld, rd: &SpRead) -> Result<(), String> {
        if std::mem::take(&mut self.sp.thrown.deposit) {
            self.sp.thrown.deposited = true;
            self.die(world, rd)?;
        }
        Ok(())
    }
}

/// The point just past the edge of `start` on that side. The decompiled text shows `y++` and `x++`; the class files add
/// `1.1F` (`javap -c`), as in the climbing states.
fn past_edge(start: (i32, i32), dir: IsoDirections) -> (f32, f32) {
    let (mut x, mut y) = (start.0 as f32, start.1 as f32);
    match dir {
        IsoDirections::N => y -= 0.1,
        IsoDirections::S => y += 1.1,
        IsoDirections::W => x -= 0.1,
        IsoDirections::E => x += 1.1,
        _ => {}
    }
    (x, y)
}
