//! zombie.ai.states.PathFindState
use crate::zombie::characters::iso_zombie::{IsoZombie, ZombieWorld};
use crate::zombie::characters::iso_zombie_sp::{SpRead, Sq};
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::pathfind::{
    path::{Mover, PathFindRequest},
    path_find_behavior2::{BehaviorResult, PathFindProgress},
    polygonal_map2::PolygonalMap2,
};

impl IsoZombie {
    /// Submit/cancel through the shared original PolygonalMap2 request queue.
    /// The host calls update_thread once and routes update_main results by ID.
    pub fn service_live_path_request(&mut self, map: &mut PolygonalMap2) {
        self.path.service_live_request(
            map,
            Mover::Zombie {
                crawling: self.crawling,
                can_crawl_under_vehicle: self.can_crawl_under_vehicle,
                can_walk: !self.crawling,
                has_target: self.sp.target,
            },
        );
    }
    pub fn accept_live_path_result(&mut self, result: &PathFindRequest) -> bool {
        self.path.accept_live_result(result)
    }

    /// PathFindState.execute with resident, ordinary paths. The
    /// path follower uses the same animation deferred movement magnitude as
    /// Java, redirected along the path; no independent locomotion speed.
    pub(crate) fn path_find_execute_live(
        &mut self,
        world: &ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let result = self.update_live_path(world, rd)?;
        match result {
            BehaviorResult::Working => {
                if self.sp.path_find_tick_count == 2 {
                    self.sp.notes.state = crate::zombie::audio::zombie_sounds::ZombieState::Idle;
                }
                self.sp.path_find_tick_count += 1;
            }
            BehaviorResult::Failed => {
                self.path.path_index = -1;
                self.sp_set_bool("bPathfind", false)?;
                self.sp_set_bool("bMoving", false)?;
            }
            BehaviorResult::Succeeded => {
                self.sp_set_bool("bPathfind", false)?;
                let resident = rd.world.has_chunk_for_square(
                    pz_math::fastfloor(self.path.target_x),
                    pz_math::fastfloor(self.path.target_y),
                );
                self.sp_set_bool("bMoving", !resident)?;
                if resident {
                    self.path.live_path_attached = false;
                }
            }
        }
        Ok(())
    }

    fn update_live_path(
        &mut self,
        world: &ZombieWorld,
        rd: &SpRead,
    ) -> Result<BehaviorResult, String> {
        let m = &self.character.moving;
        let (x, y, z) = (m.x, m.y, m.z);
        let deferred = self
            .sp
            .anim_player
            .as_ref()
            .map_or(Vector2::default(), |a| a.deferred_movement);
        match self.path.finder_progress {
            PathFindProgress::NotRunning | PathFindProgress::NotYetFound => {
                if self.path.finder_progress == PathFindProgress::NotRunning {
                    self.path.finder_progress = PathFindProgress::NotYetFound;
                    self.path.walking_on_the_spot.reset(x, y);
                }
                // updateWhileRunningPathfind: retain previous pathNext while a
                // replacement request is pending. moveToPoint uses no cap.
                if let Some([tx, ty]) = self.path.live_next {
                    let mut dir = Vector2::new(tx - x, ty - y);
                    if tx.floor() != x.floor() || ty.floor() != y.floor() || dir.get_length() > 0.1
                    {
                        self.running = world.lore.speed == 1;
                        let speed = deferred.get_length();
                        if speed > 0.0 {
                            dir.normalize();
                            self.move_unmodded(dir.x * speed, dir.y * speed, rd);
                            self.character.set_forward_direction(dir.x, dir.y)?;
                        }
                    }
                }
                return Ok(BehaviorResult::Working);
            }
            PathFindProgress::Failed => return Ok(BehaviorResult::Failed),
            PathFindProgress::Found => {}
        }
        // checkCrawlingTransition: a crawler here cannot walk (`isCanWalk`), so it never stands up on its way.
        // NOT PORTED: a walking zombie that gets down to crawl under a vehicle (`ZombieGetDownState`)
        if self.path.walking_on_the_spot.check(
            x,
            y,
            world.multiplier,
            world.thirty_fps_multiplier(),
        ) {
            return Ok(BehaviorResult::Failed);
        }
        self.sp_set_bool("bMoving", true)?;
        self.path.live_path_attached = true;
        let zi = pz_math::fastfloor(z);
        // For adjacent projected squares the original ghost zombie still checks the static collision matrix and
        // special objects.
        let permits = |px: f64, py: f64| {
            let (sx, sy) = (pz_math::fastfloor(x), pz_math::fastfloor(y));
            let (dx, dy) = (px.floor() as i32 - sx, py.floor() as i32 - sy);
            if (dx == 0 && dy == 0) || dx.abs() > 1 || dy.abs() > 1 {
                return true;
            }
            let Some(a) = rd.squares.get_grid_square(sx, sy, zi) else {
                return true;
            };
            let Some(b) = rd.squares.get_grid_square(sx + dx, sy + dy, zi) else {
                return true;
            };
            a.collide_matrix != -1
                && a.collide_matrix & (1 << ((dx + 1) + (dy + 1) * 3 + 9)) == 0
                && a.test_collide_special_objects(
                    &rd.world.sprites,
                    &rd.world.alias,
                    Some(b),
                    &Sq(rd.squares),
                )
                .is_none()
        };
        // PolygonalMap2.getApparentZ(IsoGridSquare)
        let apparent_z = |n: &crate::zombie::pathfind::path::PathNode| {
            use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;
            let at = [n.x, n.y, n.z].map(pz_math::fastfloor);
            let Some(sq) = rd.squares.get_grid_square(at[0], at[1], at[2]) else {
                return n.z;
            };
            let any = |a, b| sq.has_type(a) || sq.has_type(b);
            sq.z as f32
                + if any(T::stairsTW, T::stairsTN) {
                    0.75f32
                } else if any(T::stairsMW, T::stairsMN) {
                    0.5f32
                } else if any(T::stairsBW, T::stairsBN) {
                    0.25f32
                } else {
                    0.0
                }
        };
        let closest = self
            .path
            .closest_live_segment((x, y, z), permits, apparent_z);
        let Some((mut index, u)) = closest else {
            return Ok(BehaviorResult::Failed);
        };
        let last = self.path.live_path.nodes.len() - 1;
        self.path.path_index = index as i32;
        if index == last - 1 {
            let node = self.path.live_path.nodes[last];
            let mut dir = Vector2::new(node.x - x, node.y - y);
            let dist = dir.get_length();
            if dist <= 0.05 {
                if deferred.get_length() <= 0.0 {
                    self.path.path_next_is_set = false;
                    self.path.live_next = None;
                    return Ok(BehaviorResult::Succeeded);
                }
                self.sp_set_bool("bMoving", false)?;
                dir.set_length(dist.min(0.005 * world.multiplier));
                self.move_unmodded(dir.x, dir.y, rd);
                self.path.stopping = true;
                return Ok(BehaviorResult::Working);
            }
            self.path.stopping = false;
        } else if u > 0.999 {
            index += 1;
            self.path.path_index = index as i32;
        }
        let node = self.path.live_path.nodes[index + 1];
        self.path.live_next = Some([node.x, node.y]);
        self.path.path_next_is_set = true;
        let mut dir = Vector2::new(node.x - x, node.y - y);
        let dist = dir.get_length();
        dir.normalize();
        let mut speed = if self
            .anim
            .as_ref()
            .is_some_and(|a| a.animation_updating_this_frame)
        {
            deferred.get_length()
        } else {
            0.0
        };
        self.running = world.lore.speed == 1;
        if speed >= dist {
            speed = dist;
            self.path.path_index += 1;
        }
        if speed <= 0.0 {
            self.path.walking_on_the_spot.reset(x, y);
            return Ok(BehaviorResult::Working);
        }
        // PathFindBehavior2.shouldBeMoving: !stopping &&
        // (!allowTurnAnimation || !chr.shouldBeTurning()).
        if !self.path.stopping && (self.path.started_moving || !self.should_be_turning()) {
            self.move_unmodded(dir.x * speed, dir.y * speed, rd);
            self.path.started_moving = true;
        }
        self.character.set_forward_direction(dir.x, dir.y)?;
        Ok(BehaviorResult::Working)
    }

    /// zombie.ai.states.PathFindState.enter: `bPathfind` true, `bMoving` false (the `extraUpdate` of the network AI only
    /// queues the zombie for the network simulator), the tick counter reset.
    pub(crate) fn path_find_enter(&mut self) -> Result<(), String> {
        self.sp_set_bool("bPathfind", true)?;
        self.sp_set_bool("bMoving", false)?;
        self.sp.path_find_tick_count = 0;
        Ok(())
    }

    /// zombie.ai.states.PathFindState.execute: `PathFindBehavior2.update()`. A request that never completes (measured:
    /// the polygonal map's thread does not answer headless) leaves the zombie here counting ticks (the tick-2 audio
    /// parameter `ParameterZombieState.Idle` is not modelled). `Failed` and `Succeeded` need a finished search: `Err`.
    pub(crate) fn path_find_execute(&mut self) -> Result<(), String> {
        match self.path.update()? {
            BehaviorResult::Failed => Err(
                "PathFindState.execute: a failed path search is not ported (the request never completes headless)"
                    .into(),
            ),
            BehaviorResult::Succeeded => Err(
                "PathFindState.execute: a found path is not ported (the request never completes headless)"
                    .into(),
            ),
            BehaviorResult::Working => {
                if self.sp.path_find_tick_count == 2 {
                    self.sp.notes.state =
                        crate::zombie::audio::zombie_sounds::ZombieState::Idle;
                }
                self.sp.path_find_tick_count += 1;
                Ok(())
            }
        }
    }

    /// zombie.ai.states.PathFindState.exit: `allowRepathDelay` 0, the path variables cleared, the request cancelled,
    /// the finder `notrunning`, no path.
    pub(crate) fn path_find_exit(&mut self) -> Result<(), String> {
        self.allow_repath_delay = 0.0;
        self.sp_set_bool("bPathfind", false)?;
        self.sp_set_bool("bMoving", false)?;
        self.sp_set_bool("ShouldBeCrawling", false)?;
        self.path.cancel_request();
        Ok(())
    }
}
