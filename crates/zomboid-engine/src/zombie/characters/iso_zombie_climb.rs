//! The zombie over a fence, through a window and bumped: zombie.ai.states.ClimbOverFenceState,
//! ClimbThroughWindowState and BumpedState with the `IsoGameCharacter` / `IsoGridSquare` / `IsoWindow` calls that start
//! them.
use super::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use super::iso_zombie_sp::{SpRead, Sq};
use super::iso_zombie_thump::ThumpTarget;
use crate::java;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::skinnedmodel::advancedanimation::anim_event::AnimEvent;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::vector2::Vector2;

/// The `ClimbOverFenceState` parameters of one character (`setParams`).
#[derive(Clone, Copy, Debug)]
pub struct FenceParams {
    pub start: (i32, i32),
    pub z: i32,
    pub end: (i32, i32),
    pub dir: IsoDirections,
    pub zombie_on_floor: bool,
    pub prev_state: Option<ZombieState>,
    pub counter: bool,
    pub solid_floor: bool,
}

/// `ClimbThroughWindowPositioningParams` and the state parameters of `ClimbThroughWindowState`.
#[derive(Clone, Copy, Debug)]
pub struct WindowParams {
    pub start: (i32, i32),
    pub z: i32,
    pub opposite: (i32, i32),
    pub end: (i32, i32),
    pub dir: IsoDirections,
    pub counter: bool,
    pub floor: bool,
    pub zombie_on_floor: bool,
    pub prev_state: Option<ZombieState>,
}

/// What a zombie keeps for the climbing states.
#[derive(Clone, Debug, Default)]
pub struct ClimbFields {
    pub fence: Option<FenceParams>,
    pub window: Option<WindowParams>,
    /// events reported while the action context is lent to the animation update, in their order
    pub pending_events: Vec<&'static str>,
}

/// `Boolean.parseBoolean`
fn parse_boolean(v: Option<&str>) -> bool {
    v.is_some_and(|t| java::equals_ignore_case(t, "true"))
}

fn square<'a>(rd: &'a SpRead, x: i32, y: i32, z: i32) -> Option<&'a IsoGridSquare> {
    rd.squares.get_grid_square(x, y, z)
}

/// IsoObject.isHoppableOrWindowFrame(facing): `getHoppableDirection()` (HoppableN before HoppableW) or
/// `getWindowFrameDirection()` (WindowN before WindowW) is that facing.
fn is_hoppable_or_window_frame(rd: &SpRead, o: &IsoObject, north: bool) -> bool {
    let sm = &*rd.world.sprites;
    let direction = |n: F, w: F| {
        if o.has_property(sm, n) {
            Some(true)
        } else if o.has_property(sm, w) {
            Some(false)
        } else {
            None
        }
    };
    direction(F::HoppableN, F::HoppableW) == Some(north)
        || direction(F::WindowN, F::WindowW) == Some(north)
}

/// IsoGridSquare.getEdgeElementTo(next, pred) returning the matching object's `ThumpTarget`.
fn get_edge_target_to<P>(
    rd: &SpRead,
    this: &IsoGridSquare,
    next: &IsoGridSquare,
    pred: P,
) -> Option<ThumpTarget>
where
    P: Fn(&IsoGridSquare, &IsoObject, bool) -> bool,
{
    #[derive(Clone, Copy)]
    enum Edge {
        North,
        West,
        South,
        East,
    }
    let element = |s: &IsoGridSquare, edge: Edge| -> Option<ThumpTarget> {
        let (sq, north) = match edge {
            Edge::North => (Some(s), true),
            Edge::West => (Some(s), false),
            Edge::South => (square(rd, s.x, s.y + 1, s.z), true),
            Edge::East => (square(rd, s.x + 1, s.y, s.z), false),
        };
        let sq = sq?;
        let index = sq.objects.iter().position(|o| pred(sq, o, north))?;
        Some(ThumpTarget {
            x: sq.x,
            y: sq.y,
            z: sq.z,
            index,
        })
    };
    if (this.x, this.y, this.z) == (next.x, next.y, next.z) {
        return None;
    }
    let sides = [
        (this.x > next.x, (this, Edge::West), (next, Edge::East)),
        (this.x < next.x, (next, Edge::West), (this, Edge::East)),
        (this.y < next.y, (next, Edge::North), (this, Edge::South)),
        (this.y > next.y, (this, Edge::North), (next, Edge::South)),
    ];
    // the conditions of the four sides are joined with `&&`: a side that applies and finds nothing is the end
    let mut found = None;
    for (applies, a, b) in sides {
        if applies {
            found = Some(element(a.0, a.1).or_else(|| element(b.0, b.1))?);
        }
    }
    found
}

/// IsoGridSquare.getHoppableTo(next) returning the object's `ThumpTarget`.
pub(crate) fn get_hoppable_to_target(
    rd: &SpRead,
    this: &IsoGridSquare,
    next: &IsoGridSquare,
) -> Option<ThumpTarget> {
    get_edge_target_to(rd, this, next, |_, o, north| {
        is_hoppable_or_window_frame(rd, o, north)
    })
}

/// IsoGridSquare.getBendableTo(next) returning the unbent bendable fence's `ThumpTarget`.
pub(crate) fn get_bendable_to_target(
    rd: &SpRead,
    this: &IsoGridSquare,
    next: &IsoGridSquare,
) -> Option<ThumpTarget> {
    let bent = rd.world.bent_fences.as_ref()?;
    let g = Sq(rd.squares);
    get_edge_target_to(rd, this, next, |sq, o, north| {
        bent.is_unbent_object_facing(&rd.world.sprites, &g, sq, o, north)
    })
}

/// IsoGridSquare.getHoppableTo(next) -> getEdgeElementTo(next, getHoppableOrWindowFrame): the object on the edge between
/// the squares (a square's own north and west edges, the south and east ones are the neighbours').
pub(crate) fn get_hoppable_to<'a>(
    rd: &'a SpRead,
    this: &'a IsoGridSquare,
    next: &'a IsoGridSquare,
) -> Option<&'a IsoObject> {
    let t = get_hoppable_to_target(rd, this, next)?;
    square(rd, t.x, t.y, t.z)?.objects.get(t.index)
}

/// IsoGridSquare.hasNonHoppableWall(isNorth)
pub(crate) fn has_non_hoppable_wall(
    sm: &crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
    sq: &IsoGridSquare,
    north: bool,
) -> bool {
    sq.objects.iter().any(|o| {
        let Some(s) = o.sprite else { return false };
        if o.is_wall_se(sm) {
            return false;
        }
        if matches!(&o.kind, ObjectKind::IsoWindow(w) if w.north == north) {
            return true;
        }
        let sprite = sm.sprite(s);
        let p = &sprite.properties;
        if north {
            (sprite.cut_n || p.has(F::WallN) || p.has(F::WallNTrans))
                && !p.has(F::HoppableN)
                && !p.has(F::TallHoppableN)
        } else {
            (sprite.cut_w || p.has(F::WallW) || p.has(F::WallWTrans))
                && !p.has(F::HoppableW)
                && !p.has(F::TallHoppableW)
        }
    })
}

impl IsoZombie {
    /// `getActionContext().reportEvent(name)`: kept back while the action context is lent out.
    pub(crate) fn report_zombie_event(&mut self, name: &'static str) {
        match self.anim.as_mut() {
            Some(a) => a.action_context.report_event(name),
            None => self.sp.climb.pending_events.push(name),
        }
    }

    /// A plain variable's `getVariableBoolean`.
    pub(super) fn plain_bool(&self, key: &str) -> bool {
        self.sp
            .plain
            .get_variable(key)
            .is_some_and(|s| s.get_value_bool())
    }

    /// A plain variable's `getVariableString`: "" without a slot.
    pub(super) fn plain_string(&self, key: &str) -> String {
        self.sp
            .plain
            .get_variable(key)
            .and_then(|s| s.get_value_string())
            .unwrap_or_default()
    }

    fn set_float(&mut self, key: &str, v: f32) {
        let sp = &mut self.sp;
        sp.plain.set_variable_float(&mut sp.pool, key, v);
    }

    /// IsoWindow.canClimbThroughHelper(zombie, sq, oppositeSq, north)
    pub(crate) fn can_climb_through_helper(
        &self,
        rd: &SpRead,
        sq: &IsoGridSquare,
        opposite: Option<&IsoGridSquare>,
        north: bool,
    ) -> Result<bool, String> {
        let m = &self.character.moving;
        let (mut test, mut dx, mut dy) = (Some(sq), 0.5f32, 0.5f32);
        if north {
            if m.y >= sq.y as f32 {
                test = opposite;
                dy = 0.7;
            } else {
                dy = 0.3;
            }
        } else if m.x >= sq.x as f32 {
            test = opposite;
            dx = 0.7;
        } else {
            dx = 0.3;
        }
        let Some(test) = test else { return Ok(false) };
        if test.has(F::solid) || test.has(F::water) {
            return Ok(false);
        }
        // `canClimbDownSheetRope(testSquare)`: no sheet rope hangs on a map square without the flags
        if [
            F::climbSheetN,
            F::climbSheetS,
            F::climbSheetW,
            F::climbSheetE,
        ]
        .iter()
        .any(|f| test.has(*f))
        {
            return Err(
                "IsoGameCharacter.canClimbDownSheetRope: a sheet rope is not ported".into(),
            );
        }
        let below_has_stairs =
            square(rd, test.x, test.y, test.z - 1).is_some_and(IsoGridSquare::has_stairs);
        let can_stand = crate::zombie::pathfind::line_clear_collide_main::can_stand_at_old(
            rd.squares,
            &rd.world.alias,
            test.x as f32 + dx,
            test.y as f32 + dy,
            test.z as f32,
            19,
        )?;
        if !below_has_stairs && !can_stand {
            return Ok(!test.treat_as_solid_floor(&rd.world.alias));
        }
        Ok(true)
    }

    /// IsoGameCharacter.climbOverFence(dir) from the current square: when the square next to it can be climbed to,
    /// `BentFences.checkDamageHoppableFence`, `ClimbOverFenceState.setParams` and the event `EventClimbFence` (an action
    /// state without a transition on it loses it).
    pub(crate) fn climb_over_fence(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        dir: IsoDirections,
    ) -> Result<(), String> {
        let Some((x, y, z)) = self.sp.current else {
            return Ok(());
        };
        let current = square(rd, x, y, z).ok_or("IsoGameCharacter.climbOverFence: no square")?;
        let (ex, ey) = (x + dir.dx(), y + dir.dy());
        let opposite = square(rd, ex, ey, z);
        let north = matches!(dir, IsoDirections::N | IsoDirections::S);
        if !self.can_climb_through_helper(rd, current, opposite, north)? {
            return Ok(());
        }
        // IsoGridSquare.isPlayerAbleToHopWallTo(dir, oppositeSq)
        let Some(opposite) = opposite else {
            return Ok(());
        };
        if current.has_stairs() {
            if self.path.live_enabled {
                return Ok(()); // NOT PORTED: the hop from a staircase
            }
            return Err("IsoGridSquare.isPlayerAbleToHopWallTo: on stairs (not ported)".into());
        }
        let wall = match dir {
            IsoDirections::N => has_non_hoppable_wall(&rd.world.sprites, current, true),
            IsoDirections::S => has_non_hoppable_wall(&rd.world.sprites, opposite, true),
            IsoDirections::W => has_non_hoppable_wall(&rd.world.sprites, current, false),
            _ => has_non_hoppable_wall(&rd.world.sprites, opposite, false),
        };
        if wall {
            return Ok(());
        }
        // BentFences.checkDamageHoppableFence: enabled and the hoppable object between them is bendable
        // (in the live world the climb goes on and the fence takes no damage)
        if rd.world.fence_thumpers_required >= 1 && !self.path.live_enabled {
            if let Some(hop) = get_hoppable_to_target(rd, current, opposite) {
                if let (Some(bent), Some(broken)) = (&rd.world.bent_fences, &rd.world.broken_fences)
                {
                    let dropped: &[(String, Option<i32>)] =
                        rd.world.dropped_items.as_deref().map_or(&[], Vec::as_slice);
                    let mut overlay = super::iso_zombie_thump::OverlaySquares::new(rd.squares);
                    let mut ctx = crate::zombie::iso::broken_fences::FenceContext {
                        sm: &rd.world.sprites,
                        alias: &rd.world.alias,
                        dropped_items: dropped,
                        game_sounds: rd.world.game_sounds.as_ref(),
                        server: false,
                        rand: &mut world.rand,
                        log: None,
                    };
                    bent.check_damage_hoppable_fence(
                        &mut overlay,
                        hop.x,
                        hop.y,
                        hop.z,
                        hop.index,
                        rd.world.bent_fence_config(),
                        |qx, qy, qz| self.zombie_count_at(rd, qx, qy, qz),
                        broken,
                        &mut ctx,
                    )?;
                    overlay.push_edits(&rd.world.thump);
                } else if let Some(h) = get_hoppable_to(rd, current, opposite) {
                    if rd.world.is_bendable_name(h) {
                        return Err(
                            "BentFences.checkDamageHoppableFence: BentFences/BrokenFences not loaded"
                                .into(),
                        );
                    }
                }
            }
        }
        // Note: in Java 42.21.0, `IsoGameCharacter.isRunning()` reads `IsoGameCharacter.running` (private), which is
        // never set on `IsoZombie` (`IsoZombie.running` is a separate shadowing field), so `RUN` and `SPRINT` are
        // always `false` for zombies (including sprinters, `speedType == 1`).
        self.sp.climb.fence = Some(FenceParams {
            start: (x, y),
            z,
            end: (ex, ey),
            dir,
            zombie_on_floor: false,
            prev_state: self.current_state,
            counter: opposite.has(F::solidtrans),
            solid_floor: opposite.treat_as_solid_floor(&rd.world.alias),
        });
        self.report_zombie_event("EventClimbFence");
        Ok(())
    }

    /// IsoZombie.shouldDoFenceLunge: the lore option, `!Rand.NextBool(3)`, a target on the zombie's level closer than
    /// 3.9 (`DistTo`: the Manhattan distance).
    fn should_do_fence_lunge(&self, world: &mut ZombieWorld, rd: &SpRead) -> bool {
        if !rd.world.zombies_fence_lunge || world.rand.next(3) == 0 {
            return false;
        }
        let m = &self.character.moving;
        let p = &rd.world.player;
        if !self.sp.target || pz_math::fastfloor(p.z) != pz_math::fastfloor(m.z) {
            return false;
        }
        (m.x - p.x).abs() + (m.y - p.y).abs() < 3.9f32
    }

    /// ClimbOverFenceState / ClimbThroughWindowState.setLungeXVars: `FenceLungeX` from the side and angle of the target
    /// against the forward direction (`getDotWithForwardDirection` uses the look vector).
    fn set_lunge_x_vars(&mut self, rd: &SpRead) {
        if !self.sp.target {
            return;
        }
        self.set_float("FenceLungeX", 0.0);
        self.set_float("FenceLungeY", 0.0);
        let (x, y) = (self.character.moving.x, self.character.moving.y);
        let (fx, fy) = (
            self.character.forward_direction.x,
            self.character.forward_direction.y,
        );
        let (px, py) = (rd.world.player.x, rd.world.player.y);
        // PZMath.testSideOfLine
        let (x2, y2) = (x + fx, y + fy);
        let side = (px - x) * (y2 - y) - (py - y) * (x2 - x);
        let mut to_target = Vector2::new(px - x, py - y);
        to_target.normalize();
        let mut look = self.look_vector();
        look.normalize();
        let dot = to_target.x * look.x + to_target.y * look.y;
        let angle_rad = crate::java_fdlibm::acos(f64::from(dot)) as f32;
        let angle_deg = pz_math::clamp(pz_math::rad_to_deg(angle_rad), 0.0, 90.0);
        let lunge_x = if side > 0.0 {
            -angle_deg / 90.0
        } else if side < 0.0 {
            angle_deg / 90.0
        } else {
            0.0
        };
        self.set_float("FenceLungeX", lunge_x);
    }

    /// ClimbOverFenceState.enter
    pub(crate) fn climb_fence_enter(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let p = self
            .sp
            .climb
            .fence
            .ok_or("ClimbOverFenceState.enter: no parameters were set")?;
        self.set_float("FenceLungeX", 0.0);
        self.set_float("FenceLungeY", 0.0);
        self.sp_set_bool("ClimbingFence", true)?;
        self.sp_set_bool("ClimbFenceStarted", false)?;
        self.sp_set_bool("ClimbFenceFinished", false)?;
        self.sp_set_string(
            "ClimbFenceOutcome",
            if p.counter { "obstacle" } else { "success" },
        )?;
        self.sp_clear_variable("ClimbFenceFlopped")?;
        if !p.counter && self.should_do_fence_lunge(world, rd) {
            self.sp_set_string("ClimbFenceOutcome", "lunge")?;
            self.set_lunge_x_vars(rd);
        }
        if !p.solid_floor {
            self.sp_set_string("ClimbFenceOutcome", "falling")?;
        }
        Ok(())
    }

    /// `slideX` / `slideY` of both climbing states: at most 0.05 per 30 FPS frame towards the value.
    fn slide(&mut self, world: &ZombieWorld, along_x: bool, to: f32) {
        self.slide_by(world, along_x, to, 0.05);
    }

    pub(super) fn slide_by(&mut self, world: &ZombieWorld, along_x: bool, to: f32, step: f32) {
        let mut d = step * world.thirty_fps_multiplier();
        let at = if along_x {
            self.character.moving.x
        } else {
            self.character.moving.y
        };
        d = if to > at {
            pz_math::min(d, to - at)
        } else {
            pz_math::max(-d, to - at)
        };
        if along_x {
            self.set_x(at + d);
            self.sp.next_x = self.character.moving.x;
        } else {
            self.set_y(at + d);
            self.sp.next_y = self.character.moving.y;
        }
    }

    /// The started climb's slide to just past the edge, the same in both states. The decompiled text shows `y++` and
    /// `x++` for south and east; the class file adds `1.1F` (`javap -c`), as the measured positions do.
    fn slide_past_edge(&mut self, world: &ZombieWorld, start: (i32, i32), dir: IsoDirections) {
        let (mut x, mut y) = (start.0 as f32, start.1 as f32);
        match dir {
            IsoDirections::N => y -= 0.1,
            IsoDirections::S => y += 1.1,
            IsoDirections::W => x -= 0.1,
            IsoDirections::E => x += 1.1,
            _ => {}
        }
        if pz_math::fastfloor(self.character.moving.x) != pz_math::fastfloor(x)
            && matches!(dir, IsoDirections::W | IsoDirections::E)
        {
            self.slide(world, true, x);
        }
        if pz_math::fastfloor(self.character.moving.y) != pz_math::fastfloor(y)
            && matches!(dir, IsoDirections::N | IsoDirections::S)
        {
            self.slide(world, false, y);
        }
    }

    /// ClimbOverFenceState.execute
    pub(crate) fn climb_fence_execute(&mut self, world: &mut ZombieWorld) -> Result<(), String> {
        let p = self
            .sp
            .climb
            .fence
            .ok_or("ClimbOverFenceState.execute: no parameters were set")?;
        self.character.set_forward_iso_direction(p.dir)?;
        let outcome = self.plain_string("ClimbFenceOutcome");
        if outcome != "lunge" {
            if matches!(p.dir, IsoDirections::N | IsoDirections::S) {
                let x = pz_math::clamp(
                    self.character.moving.x,
                    p.end.0 as f32 + 0.05,
                    (p.end.0 + 1) as f32 - 0.05,
                );
                self.sp.next_x = x;
                self.set_x(x);
            } else if matches!(p.dir, IsoDirections::W | IsoDirections::E) {
                let y = pz_math::clamp(
                    self.character.moving.y,
                    p.end.1 as f32 + 0.05,
                    (p.end.1 + 1) as f32 - 0.05,
                );
                self.sp.next_y = y;
                self.set_y(y);
            }
        }
        if self.plain_bool("ClimbFenceStarted")
            && !matches!(
                outcome.as_str(),
                "back" | "fallback" | "obstacle" | "obstacleEnd"
            )
            && !java::equals_ignore_case(&outcome, "lunge")
        {
            self.slide_past_edge(world, p.start, p.dir);
        }
        self.on_floor = p.zombie_on_floor;
        self.sp.knocked_down = p.zombie_on_floor;
        self.sp.fall_on_front = p.zombie_on_floor;
        if self.plain_bool("ClimbFenceStarted")
            && java::equals_ignore_case(&self.plain_string("ClimbFenceOutcome"), "fall")
        {
            return Err("ClimbOverFenceState.execute: falling (not ported)".into());
        }
        Ok(())
    }

    /// The end of both states' `exit`: the repath delay, and the walk the zombie was on before the climb.
    fn climb_exit_resume(
        &mut self,
        prev: Option<ZombieState>,
        path_find_variable: &str,
    ) -> Result<(), String> {
        self.allow_repath_delay = 0.0;
        match prev {
            Some(ZombieState::PathFind) => {
                if self.path.has_target_character() {
                    return Err(
                        "ClimbOverFenceState.exit: the path to a target character (not ported)"
                            .into(),
                    );
                }
                self.sp_set_bool(path_find_variable, true)?;
                self.sp_set_bool("bMoving", false)?;
            }
            Some(ZombieState::WalkToward) => {
                self.sp_set_bool("bPathFind", false)?;
                self.sp_set_bool("bMoving", true)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// ClimbOverFenceState.exit
    pub(crate) fn climb_fence_exit(&mut self) -> Result<(), String> {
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
        let prev = self.sp.climb.fence.and_then(|p| p.prev_state);
        self.climb_exit_resume(prev, "bPathfind")
    }

    /// zombie.characters.IsoGameCharacter.attackFromWindowsLunge(zombie), the zombie's side: the same level, no closed door,
    /// wall or window between the squares and the right hand's bone closer than 1. The player's side is
    /// `PlayerController::receive_window_lunge`. The headless stand-in has no such side: a zombie within 2 is an `Err`.
    fn attack_from_windows_lunge(&mut self, rd: &SpRead) -> Result<(), String> {
        if !self.sp.target {
            return Ok(());
        }
        let p = &rd.world.player;
        let m = &self.character.moving;
        let (mx, my, mz) = (m.x, m.y, m.z);
        if pz_math::fastfloor(p.z) != pz_math::fastfloor(mz) || self.is_dead() {
            return Ok(());
        }
        let near = |x: f32, y: f32, reach: f32| {
            let (dx, dy) = (x - p.x, y - p.y);
            dx * dx + dy * dy < reach * reach
        };
        if !self.sp.live_player_attack_contacts {
            return if near(mx, my, 2.0) {
                Err(
                    "IsoGameCharacter.attackFromWindowsLunge: the player stand-in cannot be hit"
                        .into(),
                )
            } else {
                Ok(())
            };
        }
        let Some(current) = Self::sp_square(rd.squares, p.x, p.y, p.z) else {
            return Ok(());
        };
        if let Some(own) = Self::sp_square(rd.squares, mx, my, mz) {
            let g = Sq(rd.squares);
            if current.is_door_blocked_to(own, &g)
                || current.is_wall_to(own, &g)
                || current.is_window_to(own, &g)
            {
                return Ok(());
            }
        }
        // DoSwingCollisionBoneCheck(zombie, "Bip01_R_Hand", 1.0F)
        if self
            .live_bone_world("Bip01_R_Hand", 0.0)
            .is_some_and(|hand| near(hand[0], hand[1], 1.0))
        {
            self.sp.player_lunge_contacts.push(
                crate::zombie::ai::states::attack_state::ZombieAttackContact {
                    position: [mx, my, mz],
                    crawling: self.crawling,
                    inactive: self.inactive,
                    reaction: String::new(),
                    fake_dead: false,
                },
            );
        }
        Ok(())
    }

    /// parameterZombieState.setState(State.valueOf(parameter)); another name changes nothing
    fn note_voice_state(&mut self, parameter: Option<&str>) {
        if let Some(s) =
            parameter.and_then(crate::zombie::audio::zombie_sounds::ZombieState::value_of)
        {
            self.sp.notes.state = s;
        }
    }

    /// `SoundManager.instance.isListenerInRange(x, y, 70)`: the player stand-in is the listener.
    fn listener_in_range(&self, rd: &SpRead) -> bool {
        self.listener_within(rd, 70.0)
    }

    pub(super) fn listener_within(&self, rd: &SpRead, range: f32) -> bool {
        let m = &self.character.moving;
        let p = &rd.world.player;
        let (dx, dy) = (p.x - m.x, p.y - m.y);
        dx * dx + dy * dy < range * range
    }

    /// ClimbOverFenceState's anim event listeners.
    pub(crate) fn climb_fence_anim_event(
        &mut self,
        world_rand: &mut crate::zombie::core::random::rand_abstract::RandAbstract<
            crate::java::Random,
        >,
        rd: &SpRead,
        event: &AnimEvent,
    ) -> Result<(), String> {
        let Some(name) = event.event_name.as_deref() else {
            return Ok(());
        };
        let is = |n: &str| java::equals_ignore_case(name, n);
        let parameter = event.parameter_value.as_deref();
        let mut p = self
            .sp
            .climb
            .fence
            .ok_or("ClimbOverFenceState.animEvent: no parameters were set")?;
        let fence = || {
            let start = square(rd, p.start.0, p.start.1, p.z)?;
            let end = square(rd, p.end.0, p.end.1, p.z)?;
            get_hoppable_to(rd, start, end)
        };
        if is("CheckAttack") {
            self.attack_from_windows_lunge(rd)?;
        } else if is("OnFloor") {
            p.zombie_on_floor = parse_boolean(parameter);
            self.sp.climb.fence = Some(p);
            if p.zombie_on_floor {
                self.set_lunge_x_vars(rd);
                // `countZombiesClimbingOver(fence) >= 2` damages the fence: only this zombie is climbing
                self.sp_set_bool("ClimbFenceFlopped", true)?;
            }
        } else if is("SetState") {
            self.note_voice_state(parameter);
        } else if is("PlayFenceSound") {
            if let Some(object) = fence().filter(|_| self.listener_in_range(rd)) {
                // a zombie's PlayFenceSound takes the trip type
                let w = &rd.world;
                let trip = crate::zombie::audio::player_sounds::FenceObject::of(
                    object, &w.sprites, &w.alias,
                )
                .trip_type();
                self.sp
                    .notes
                    .push(crate::zombie::audio::zombie_sounds::ZombieCue::With(
                        parameter.unwrap_or_default().to_string(),
                        "TripObstacleType",
                        trip,
                    ));
                super::iso_zombie_sp::play_sound_impl(
                    rd.world.game_sounds.as_ref(),
                    parameter,
                    world_rand,
                )?;
            }
        } else if is("VaultSprintFallLanded")
            || is("FallenOnKnees")
            || is("PlayTripSound")
            || is("VaultOverStarted")
        {
            return Err(format!(
                "ClimbOverFenceState.animEvent: {name} is not ported for a zombie"
            ));
        }
        // (SetState is an FMOD parameter, SetCollidable only a stored flag, PlayerVoiceSound a player's)
        Ok(())
    }

    /// IsoGameCharacter.climbThroughWindow(window), the part after `canClimbThrough`: the character is put at its own
    /// offset in the square next to the window, `ClimbThroughWindowState.setParams` and the event `EventClimbWindow`.
    pub(crate) fn climb_through_window_start(
        &mut self,
        rd: &SpRead,
        t: ThumpTarget,
        north: bool,
    ) -> Result<(), String> {
        let (x, y) = (self.character.moving.x, self.character.moving.y);
        let (ox, oy) = (
            x - pz_math::fastfloor(x) as f32,
            y - pz_math::fastfloor(y) as f32,
        );
        let x_modifier = if t.x as f32 > x && !north { -1 } else { 0 };
        let y_modifier = if t.y as f32 > y && north { -1 } else { 0 };
        self.set_x(t.x as f32 + ox + x_modifier as f32);
        self.set_y(t.y as f32 + oy + y_modifier as f32);
        self.sp.climb.window = Some(self.window_params(rd, t, north)?);
        self.report_zombie_event("EventClimbWindow");
        Ok(())
    }

    /// ClimbThroughWindowState.getClimbThroughWindowPositioningParams with the rest of `setParams`
    pub(super) fn window_params(
        &self,
        rd: &SpRead,
        t: ThumpTarget,
        north: bool,
    ) -> Result<WindowParams, String> {
        let (mut start, mut opposite) = ((t.x, t.y), (t.x, t.y));
        let m = &self.character.moving;
        let dir = if north {
            if (t.y as f32) < m.y {
                opposite.1 = t.y - 1;
                IsoDirections::N
            } else {
                start.1 = t.y - 1;
                IsoDirections::S
            }
        } else if (t.x as f32) < m.x {
            opposite.0 = t.x - 1;
            IsoDirections::W
        } else {
            start.0 = t.x - 1;
            IsoDirections::E
        };
        let opposite_square = square(rd, opposite.0, opposite.1, t.z);
        let mut counter = opposite_square.is_some_and(|s| s.has(F::solidtrans));
        let mut end = opposite;
        if let Some(o) = opposite_square.filter(|_| counter) {
            // a zombie climbs on over the obstacle when the square past it is free and nothing stands between
            let past = square(rd, o.x + dir.dx(), o.y + dir.dy(), t.z);
            let free = past.filter(|s| {
                s.treat_as_solid_floor(&rd.world.alias) && !s.has(F::solid) && !s.has(F::solidtrans)
            });
            counter = false;
            if let Some(past) = free {
                if !o.is_something_to(past, &Sq(rd.squares)) {
                    // `getWindowFrameTo` / `getWindowThumpableTo`: a map object with a window frame flag on that edge
                    if get_hoppable_to(rd, o, past).is_some_and(|f| {
                        !f.has_property(&rd.world.sprites, F::HoppableN)
                            && !f.has_property(&rd.world.sprites, F::HoppableW)
                    }) {
                        return Err(
                            "ClimbThroughWindowState.setParams: a window frame behind the obstacle (not ported)"
                                .into(),
                        );
                    }
                    end = (past.x, past.y);
                    counter = true;
                }
            }
        }
        let floor = opposite_square.is_some_and(|s| s.treat_as_solid_floor(&rd.world.alias));
        Ok(WindowParams {
            start,
            z: t.z,
            opposite,
            end,
            dir,
            counter,
            floor,
            zombie_on_floor: false,
            prev_state: self.current_state,
        })
    }

    /// ClimbThroughWindowState.enter
    pub(crate) fn climb_window_enter(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let p = self
            .sp
            .climb
            .window
            .ok_or("ClimbThroughWindowState.enter: no parameters were set")?;
        self.sp_set_bool("ClimbWindowStarted", false)?;
        self.sp_set_bool("ClimbWindowEnd", false)?;
        self.sp_set_bool("ClimbWindowFinished", false)?;
        self.sp_clear_variable("ClimbWindowGetUpBack")?;
        self.sp_clear_variable("ClimbWindowGetUpFront")?;
        self.sp_set_string(
            "ClimbWindowOutcome",
            if p.counter { "obstacle" } else { "success" },
        )?;
        self.sp_clear_variable("ClimbWindowFlopped")?;
        if !p.counter && self.should_do_fence_lunge(world, rd) {
            self.set_lunge_x_vars(rd);
            self.sp_set_string("ClimbWindowOutcome", "lunge")?;
        }
        if !p.floor {
            self.sp_set_string("ClimbWindowOutcome", "fall")?;
        }
        Ok(())
    }

    /// IsoGridSquare.getBrokenGlass of the square is there
    fn has_broken_glass_at(&self, rd: &SpRead, x: i32, y: i32, z: i32) -> bool {
        square(rd, x, y, z).is_some_and(|s| {
            s.objects
                .iter()
                .any(|o| o.special && matches!(o.kind, ObjectKind::IsoBrokenGlass))
        })
    }

    /// ClimbThroughWindowState.execute (`isWindowClosing`: no player is closing the window)
    pub(crate) fn climb_window_execute(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let p = self
            .sp
            .climb
            .window
            .ok_or("ClimbThroughWindowState.execute: no parameters were set")?;
        self.character.set_forward_iso_direction(p.dir)?;
        let outcome = self.plain_string("ClimbWindowOutcome");
        if !self.sp.fall_on_front
            && p.zombie_on_floor
            && self.has_broken_glass_at(rd, p.opposite.0, p.opposite.1, p.z)
        {
            // ClimbThroughWindowState.java:107-118: 5x Head (8), 4x Neck (9), 3x Torso_Upper (6)
            for (part, count) in [(8usize, 5), (9, 4), (6, 3)] {
                for _ in 0..count {
                    self.add_blood(
                        &mut world.outfit_rng,
                        rd.world.clothing_degradation,
                        Some(part),
                        true,
                        true,
                        true,
                    );
                }
            }
        }
        self.on_floor = p.zombie_on_floor;
        self.sp.knocked_down = p.zombie_on_floor;
        self.sp.fall_on_front = p.zombie_on_floor;
        if !self.plain_bool("ClimbWindowStarted") {
            // slideCharacterToWindowOpening
            if matches!(p.dir, IsoDirections::N | IsoDirections::S) {
                let start_x = p.start.0 as f32 + 0.5;
                if self.character.moving.x != start_x {
                    self.slide(world, true, start_x);
                }
            }
            if matches!(p.dir, IsoDirections::W | IsoDirections::E) {
                let start_y = p.start.1 as f32 + 0.5;
                if self.character.moving.y != start_y {
                    self.slide(world, false, start_y);
                }
            }
        }
        if self.plain_bool("ClimbWindowStarted")
            && !matches!(
                outcome.as_str(),
                "back" | "fallback" | "lunge" | "obstacle" | "obstacleEnd"
            )
        {
            self.slide_past_edge(world, p.start, p.dir);
        }
        if self.plain_bool("ClimbWindowStarted")
            && java::equals_ignore_case(&self.plain_string("ClimbWindowOutcome"), "fall")
        {
            return Err("ClimbThroughWindowState.execute: falling (not ported)".into());
        }
        Ok(())
    }

    /// ClimbThroughWindowState.exit
    pub(crate) fn climb_window_exit(&mut self) -> Result<(), String> {
        let outcome = self.plain_string("ClimbWindowOutcome");
        if ["fall", "fallback", "fallfront"]
            .iter()
            .any(|o| java::equals_ignore_case(&outcome, o))
        {
            self.sp.hit_reaction.clear();
        }
        for name in [
            "ClimbWindowFinished",
            "ClimbWindowOutcome",
            "ClimbWindowStarted",
            "ClimbWindowFlopped",
            "PlayerVoiceSound",
        ] {
            self.sp_clear_variable(name)?;
        }
        self.on_floor = false;
        self.sp.knocked_down = false;
        let prev = self.sp.climb.window.and_then(|p| p.prev_state);
        self.climb_exit_resume(prev, "bPathFind")?;
        self.sp.climb.window = None;
        Ok(())
    }

    /// ClimbThroughWindowState.animEvent
    pub(crate) fn climb_window_anim_event(
        &mut self,
        world_rand: &mut crate::zombie::core::random::rand_abstract::RandAbstract<
            crate::java::Random,
        >,
        rd: &SpRead,
        event: &AnimEvent,
    ) -> Result<(), String> {
        let Some(name) = event.event_name.as_deref() else {
            return Ok(());
        };
        let is = |n: &str| java::equals_ignore_case(name, n);
        let parameter = event.parameter_value.as_deref();
        if is("CheckAttack") {
            self.attack_from_windows_lunge(rd)?;
        }
        if is("OnFloor") {
            let on_floor = parse_boolean(parameter);
            let mut p = self
                .sp
                .climb
                .window
                .ok_or("ClimbThroughWindowState.animEvent: no parameters were set")?;
            p.zombie_on_floor = on_floor;
            self.sp.climb.window = Some(p);
            if on_floor {
                self.set_lunge_x_vars(rd);
                // (an IsoThumpable window would take damage here: the zombie only climbs map windows)
                self.sp_set_bool("ClimbWindowFlopped", true)?;
            }
        }
        if is("SetState") {
            self.note_voice_state(parameter);
        }
        if is("PlayWindowSound") && self.listener_in_range(rd) {
            // ObstacleType.WINDOW
            self.sp
                .notes
                .push(crate::zombie::audio::zombie_sounds::ZombieCue::With(
                    parameter.unwrap_or_default().to_string(),
                    "TripObstacleType",
                    9.0,
                ));
            super::iso_zombie_sp::play_sound_impl(
                rd.world.game_sounds.as_ref(),
                parameter,
                world_rand,
            )?;
        }
        Ok(())
    }

    /// `getCurrentState().isIgnoreCollide(owner, from, to)`: during a climb, a step inside the rectangle of the climb's
    /// start and end squares on its level.
    pub(crate) fn is_ignore_collide(&self, from: (i32, i32, i32), to: (i32, i32, i32)) -> bool {
        let (start, end, z) = match self.current_state {
            Some(
                ZombieState::ThrownOverFence
                | ZombieState::ThrownOutWindow
                | ZombieState::ThrownIntoContainer,
            ) => return true,
            Some(ZombieState::ClimbFence) => match self.sp.climb.fence {
                Some(p) => (p.start, p.end, p.z),
                None => return false,
            },
            Some(ZombieState::ClimbWindow) => match self.sp.climb.window {
                Some(p) => (p.start, p.end, p.z),
                None => return false,
            },
            _ => return false,
        };
        z == from.2
            && z == to.2
            && start.0.min(end.0) <= from.0.min(to.0)
            && start.1.min(end.1) <= from.1.min(to.1)
            && start.0.max(end.0) >= from.0.max(to.0)
            && start.1.max(end.1) >= from.1.max(to.1)
    }

    /// BumpedState.enter: the bump is not done, the animation player turns to its target angle and the forward direction
    /// takes the animation angle.
    pub(crate) fn bumped_enter(&mut self) -> Result<(), String> {
        self.sp.bump.done = false;
        self.sp_set_bool("BumpFallAnimFinished", false)?;
        self.sp
            .anim_player
            .as_mut()
            .ok_or("BumpedState.enter: no animation player")?
            .set_target_to_angle();
        let angle = self.anim_angle_radians();
        self.set_direction_angle_radians(angle)?;
        if self.sp.bump.fall {
            return Err(
                "BumpedState.enter: a falling bump (the original casts the zombie to a player)"
                    .into(),
            );
        }
        Ok(())
    }

    /// BumpedState.exit: a zombie with a target paths to the target's square.
    pub(crate) fn bumped_exit(&mut self, rd: &SpRead) -> Result<(), String> {
        for name in [
            "BumpFallType",
            "BumpFallAnimFinished",
            "BumpAnimFinished",
            "PlayerVoiceSound",
        ] {
            self.sp_clear_variable(name)?;
        }
        self.set_bump_type("");
        self.on_floor = false;
        self.sp.bump.fall = false;
        if self.sp.target {
            let p = &rd.world.player;
            let (x, y, z) = (
                pz_math::fastfloor(p.x),
                pz_math::fastfloor(p.y),
                pz_math::fastfloor(p.z),
            );
            self.path_to_location(x, y, z, rd)?;
        }
        Ok(())
    }

    /// BumpedState.animEvent: FallOnFront, FallOnBack
    pub(crate) fn bumped_anim_event(&mut self, event: &AnimEvent) {
        let Some(name) = event.event_name.as_deref() else {
            return;
        };
        let parameter = event.parameter_value.as_deref();
        if java::equals_ignore_case(name, "FallOnFront") {
            self.sp.fall_on_front = parse_boolean(parameter);
            self.on_floor = self.sp.fall_on_front;
        }
        if java::equals_ignore_case(name, "FallOnBack") {
            self.on_floor = parse_boolean(parameter);
        }
    }

    /// IsoGameCharacter.setBumpType: a changed text that changes whether the character is bumped sets `bumpStaggered`.
    pub fn set_bump_type(&mut self, bump_type: &str) {
        if java::equals_ignore_case(&self.sp.bump.bump_type, bump_type) {
            self.sp.bump.bump_type = bump_type.to_string();
        } else {
            let was = self.is_bumped();
            self.sp.bump.bump_type = bump_type.to_string();
            let is = self.is_bumped();
            if is != was {
                self.sp.bump.staggered = is;
            }
        }
    }

    /// IsoGameCharacter.isBumped: the bump type is not blank
    pub(crate) fn is_bumped(&self) -> bool {
        !crate::zombie::util::string_utils::is_null_or_whitespace(Some(&self.sp.bump.bump_type))
    }
}

/// The bump fields of a character.
#[derive(Clone, Debug, Default)]
pub struct BumpFields {
    pub bump_type: String,
    pub done: bool,
    pub fall: bool,
    pub staggered: bool,
    pub fall_type: String,
}
