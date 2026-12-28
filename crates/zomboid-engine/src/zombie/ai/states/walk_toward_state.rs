//! zombie.ai.states.WalkTowardState
use crate::zombie::characters::iso_zombie::{IsoZombie, ZombieWorld};
use crate::zombie::characters::iso_zombie_sp::SpRead;
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::vector2::Vector2;

/// IsoUtils.DistanceTo(fromX, fromY, toX, toY): `(float) Math.sqrt(Math.pow(dx, 2.0) + Math.pow(dy, 2.0))`.
fn distance_to(from_x: f32, from_y: f32, to_x: f32, to_y: f32) -> f32 {
    let dx = f64::from(to_x - from_x);
    let dy = f64::from(to_y - from_y);
    (dx * dx + dy * dy).sqrt() as f32
}

impl IsoZombie {
    pub fn enable_live_pathfinding(&mut self) {
        self.path.live_enabled = true;
    }

    /// On admitted spottedNew success, record last seen tile regardless of
    /// repath delay. Host owns the source's allowRepathDelay / Rand.Next(5)
    /// spotting gate and calls request_live_player_path only when admitted.
    pub fn record_live_path_observation(&mut self, player: [f32; 3]) {
        self.path.live_last_seen = Some(player.map(pz_math::fastfloor));
    }

    pub fn request_live_player_path(
        &mut self,
        world: &ZombieWorld,
        squares: &dyn GetSquare,
        player: [f32; 3],
    ) -> Result<(), String> {
        if !self.path.live_enabled {
            return Err("live pathfinding not enabled".into());
        }
        let sp = world
            .sp
            .as_ref()
            .ok_or("live player path requires single-player world")?;
        let rd = SpRead::new(squares, sp);
        self.record_live_path_observation(player);
        let m = &self.character.moving;
        if !player.iter().all(|v| v.is_finite())
            || pz_math::fastfloor(m.z) != pz_math::fastfloor(player[2])
            || !sp
                .has_chunk_for_square(pz_math::fastfloor(player[0]), pz_math::fastfloor(player[1]))
        {
            return Err("live player path requires resident same-level target".into());
        }
        self.path.path_to_character((m.x, m.y, m.z), player);
        self.path_to_aux(player[0], player[1], player[2], &rd)?;
        rd.check()
    }

    pub(crate) fn path_to_last_seen_live(&mut self, rd: &SpRead) -> Result<bool, String> {
        let Some([x, y, z]) = self.path.live_last_seen else {
            return Ok(false);
        };
        let (tx, ty, tz) = (x as f32 + 0.5, y as f32 + 0.5, z as f32);
        if self.path.is_target_location(tx, ty, tz) {
            return Ok(false);
        }
        let m = &self.character.moving;
        self.path.path_to_location((m.x, m.y, m.z), x, y, z);
        self.path_to_aux(tx, ty, tz, rd)?;
        Ok(true)
    }

    /// zombie.ai.states.WalkTowardState.enter: the state's params (`IGNORE_OFFSET` false the first time; one that is
    /// true compares against the wall clock, `Err`: set after a collision), `TICK_COUNT` 0, `walkingOnTheSpot.reset(x, y)`. (`isUseless()` is
    /// false for a zombie of this port; `getNetworkCharacterAI().extraUpdate()` is the network sync, UNKNOWN.)
    pub(crate) fn walk_toward_enter(&mut self) -> Result<(), String> {
        match self.sp.walk_toward_ignore_offset {
            None => self.sp.walk_toward_ignore_offset = Some(false),
            Some(true) if self.path.live_enabled => {
                // Java compares IGNORE_TIME against 3000 ms at enter.
                // The runtime's fixed 30 Hz simulation clock supplies this
                // elapsed interval, not a process-global wall clock.
                if self.path.live_ticks.saturating_sub(self.path.live_ignore_offset_since)>90 {
                    self.sp.walk_toward_ignore_offset=Some(false);
                }
            },
            Some(true) => {
                return Err(
                    "WalkTowardState.enter: IGNORE_OFFSET is true and its age is the wall clock (not ported)"
                        .into(),
                )
            }
            Some(false) => {}
        }
        self.sp.walk_toward_tick_count = 0;
        let (x, y) = (self.character.moving.x, self.character.moving.y);
        self.path.walking_on_the_spot.reset(x, y);
        Ok(())
    }

    /// zombie.ai.states.WalkTowardState.execute; the target is the player stand-in on foot (pathing to the last seen
    /// location is not ported: `Err`). No vehicle exists, so `isCollidedWithVehicle()` is false.
    pub(crate) fn walk_toward_execute(
        &mut self,
        world: &ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        if !self.crawling {
            self.sp_set_bool("bOnFloor", false)?;
        }
        if self.sp.target {
            if self.is_target_location_known() {
                // the target is a character (the player stand-in) in no vehicle
                let m = &self.character.moving;
                let p = &rd.world.player;
                self.path
                    .path_to_character((m.x, m.y, m.z), [p.x, p.y, p.z]);
            } else if self.sp.last_target_seen_x != -1 {
                if !self.path.live_enabled {
                    return Err(
                        "WalkTowardState.execute: pathing to the last seen location is not ported"
                            .into(),
                    );
                }
                self.path_to_last_seen_live(rd)?;
            }
        }
        let (mx, my, mz) = (
            self.character.moving.x,
            self.character.moving.y,
            self.character.moving.z,
        );
        // owner.getPathTargetX() == fastfloor(x) && owner.getPathTargetY() == fastfloor(y)
        if pz_math::fastfloor(self.path.target_x) == pz_math::fastfloor(mx)
            && pz_math::fastfloor(self.path.target_y) == pz_math::fastfloor(my)
        {
            if !self.sp.target {
                self.sp_set_bool("bPathfind", false)?;
                self.sp_set_bool("bMoving", false)?;
                return Ok(());
            }
            // the target's z is the player stand-in's
            if pz_math::fastfloor(rd.world.player.z) != pz_math::fastfloor(mz) {
                self.sp_set_bool("bPathfind", true)?;
                self.sp_set_bool("bMoving", false)?;
                return Ok(());
            }
        }
        // the target is in no vehicle, so none it is adjacent to clears `isCollidedWithVehicle()`
        let with_vehicle = self.sp.collided_with_vehicle;
        let mut collided = self.sp.collided_this_frame;
        if collided && self.sp.walk_toward_ignore_offset == Some(false) {
            // IGNORE_TIME is `System.currentTimeMillis()`: only a later `enter` reads it
            self.sp.walk_toward_ignore_offset = Some(true);
            if self.path.live_enabled {
                self.path.live_ignore_offset_since = self.path.live_ticks;
            }
            collided = !self.walk_toward_is_path_clear(rd)?;
        }
        if collided || with_vehicle {
            self.allow_repath_delay = 0.0;
            let (tx, ty, tz) = (
                pz_math::fastfloor(self.path.target_x),
                pz_math::fastfloor(self.path.target_y),
                pz_math::fastfloor(self.path.target_z),
            );
            // IsoGameCharacter.pathToLocation: PathFindBehavior2.pathToLocation, then pathToAux
            self.path.path_to_location((mx, my, mz), tx, ty, tz);
            self.path_to_aux(tx as f32 + 0.5, ty as f32 + 0.5, tz as f32, rd)?;
            // `!getVariableBoolean("bPathfind")`
            let path_find = self
                .sp
                .plain
                .get_variable("bPathfind")
                .is_some_and(|v| v.get_value_bool());
            if !path_find {
                self.sp_set_bool("bPathfind", true)?;
                self.sp_set_bool("bMoving", false)?;
            }
            return Ok(());
        }
        let target_x = self.path.target_x;
        let target_y = self.path.target_y;
        let mut temp = Vector2::new(target_x - mx, target_y - my);
        let mut dist = temp.get_length();
        if dist < 0.25f32 {
            // setX/setY (each sets the next position too), then setNextX/setNextY
            self.character.moving.x = target_x;
            self.character.moving.y = target_y;
            self.sp.next_x = target_x;
            self.sp.next_y = target_y;
            dist = 0.0;
        }
        if dist < 0.025f32 {
            self.sp_set_bool("bPathfind", false)?;
            self.sp_set_bool("bMoving", false)?;
        } else {
            // !GameServer.server && !crawling && IGNORE_OFFSET == FALSE
            if !self.crawling && self.sp.walk_toward_ignore_offset == Some(false) {
                let dist_scale = (dist / 2.0f32).min(4.0f32);
                // (zomb.getID() + zomb.zombieId) % 20 / 10.0F - 1.0F
                let x =
                    ((rd.world.zombie_object_id + self.zombie_id) % 20) as f32 / 10.0f32 - 1.0f32;
                let y = x;
                let (px, py) = (self.character.moving.x, self.character.moving.y);
                if distance_to(px, py, target_x + x * dist_scale, target_y + y * dist_scale) < dist
                {
                    temp.x = target_x + x * dist_scale - px;
                    temp.y = target_y + y * dist_scale - py;
                }
            }
            self.running = false;
            temp.normalize();
            // a crawler: `if (getVariableString("TurnDirection").isEmpty()) setForwardDirection(temp)`; else
            // setDir(IsoDirections.fromAngle(temp)), then setForwardDirection(temp)
            if !self.crawling || self.turn_direction(rd).is_empty() {
                self.character.set_forward_direction(temp.x, temp.y)?;
            }
            let (px, py) = (self.character.moving.x, self.character.moving.y);
            if !self.sp.is_turning
                && self.path.walking_on_the_spot.check(
                    px,
                    py,
                    world.multiplier,
                    world.thirty_fps_multiplier(),
                )
            {
                self.sp_set_bool("bMoving", false)?;
            }
            if self.sp.walk_toward_tick_count == 2 {
                self.sp.notes.state = crate::zombie::audio::zombie_sounds::ZombieState::Idle;
            }
            self.sp.walk_toward_tick_count += 1;
        }
        Ok(())
    }

    /// zombie.ai.states.WalkTowardState.isPathClear to the path target: false without its chunk, else
    /// `!lineClearCollide(..., flags 1 | 2)`.
    fn walk_toward_is_path_clear(&self, rd: &SpRead) -> Result<bool, String> {
        let (x, y) = (self.path.target_x, self.path.target_y);
        if !rd
            .world
            .has_chunk_for_square(pz_math::fastfloor(x), pz_math::fastfloor(y))
        {
            return Ok(false);
        }
        let m = &self.character.moving;
        Ok(
            !crate::zombie::pathfind::line_clear_collide_main::is_not_clear_old(
                rd.squares,
                &rd.world.alias,
                m.x,
                m.y,
                x,
                y,
                pz_math::fastfloor(m.z),
                3,
            )?,
        )
    }

    /// zombie.ai.states.WalkTowardState.calculateTargetLocation: the point the zombie walks to.
    pub(crate) fn walk_toward_target_location(&self, rd: &SpRead) -> Vector2 {
        let (target_x, target_y) = (self.path.target_x, self.path.target_y);
        let (mx, my) = (self.character.moving.x, self.character.moving.y);
        let dist = Vector2::new(target_x - mx, target_y - my).get_length();
        if dist >= 0.025f32 && !self.crawling && self.sp.walk_toward_ignore_offset == Some(false) {
            let dist_scale = (dist / 2.0f32).min(4.0f32);
            let x = ((rd.world.zombie_object_id + self.zombie_id) % 20) as f32 / 10.0f32 - 1.0f32;
            let y = x;
            if distance_to(mx, my, target_x + x * dist_scale, target_y + y * dist_scale) < dist {
                return Vector2::new(target_x + x * dist_scale, target_y + y * dist_scale);
            }
        }
        Vector2::new(target_x, target_y)
    }

    /// zombie.ai.states.WalkTowardState.exit: `bMoving` false (`extraUpdate()` is the network sync, UNKNOWN).
    pub(crate) fn walk_toward_exit(&mut self) -> Result<(), String> {
        self.sp_set_bool("bMoving", false)
    }
}
