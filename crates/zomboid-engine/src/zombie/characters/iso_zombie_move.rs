//! The single-player zombie's movement: the animation's deferred (root) movement taken by `IsoGameCharacter.
//! doDeferredMovement` and `IsoZombie.moveUnmodded`, and `IsoMovingObject.postupdate`, which turns the requested next
//! position into the position (collision with the squares' walls, `getGlobalMovementMod`, stairs and slopes, the
//! current square).
//!
//! Measured assumptions of the headless world (oracle `zombieai`): no vehicle exists (`PolygonalMap2.resolveCollision`
//! builds its obstacle polygons from squares only when a vehicle polygon is already there, so it returns the position it
//! is given), the player stand-in does not move. A door or window in the way becomes the thump target
//! (`iso_zombie_thump.rs`, oracle `zombiethump`).
//!
//! NOT PORTED (UNKNOWN, each an `Err`): climbing or breaking a fence (`checkHitHoppable`, `checkBreakHoppable`,
//! `checkBreakBendableFence`), stairs and sloped surfaces, `virtualizeZombie`, a zombie without a square.
use super::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use super::iso_zombie_sp::{SpRead, Sq};
use super::iso_zombie_thump::ThumpTarget;
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::pathfind::collide_with_obstacles::resolve_collision;

/// IsoChunkMap.chunkGridWidth (the static default; the dedicated server never calls `CalcChunkWidth`) and the chunk
/// map's centre in the harness (`cm.worldX = 1035`, `cm.worldY = 1458`).
const CHUNK_GRID_WIDTH: i32 = 13;
const CHUNK_MAP_WORLD_X: i32 = 1035;
const CHUNK_MAP_WORLD_Y: i32 = 1458;

type Pos = (i32, i32, i32);

fn pos_of(sq: &IsoGridSquare) -> Pos {
    (sq.x, sq.y, sq.z)
}

impl IsoZombie {
    /// IsoCell.getGridSquare(x, y, z) (single-player: the squares of the loaded chunks).
    fn move_square<'a>(rd: &'a SpRead, p: Pos) -> Option<&'a IsoGridSquare> {
        rd.squares.get_grid_square(p.0, p.1, p.2)
    }

    pub(crate) fn move_current<'a>(&self, rd: &'a SpRead) -> Option<&'a IsoGridSquare> {
        self.sp.current.and_then(|p| Self::move_square(rd, p))
    }

    /// IsoMovingObject.setCurrentSquareFromPosition(x1, y1, z1): the square at the position, else the first square
    /// below it down to level 0.
    fn set_current_square_from_position(&mut self, rd: &SpRead, x1: f32, y1: f32, z1: f32) {
        let xi = pz_math::fastfloor(x1);
        let yi = pz_math::fastfloor(y1);
        let mut cur = rd.squares.get_grid_square(xi, yi, pz_math::fastfloor(z1));
        if cur.is_none() {
            let mut n = pz_math::fastfloor(z1);
            while n >= 0 {
                cur = rd.squares.get_grid_square(xi, yi, n);
                if cur.is_some() {
                    break;
                }
                n -= 1;
            }
        }
        self.sp.current = cur.map(pos_of);
    }

    /// IsoMovingObject.findCurrentGridSquare: the square at the position, else the first one below it.
    pub(super) fn find_current_grid_square(&self, rd: &SpRead) -> Option<Pos> {
        let xi = pz_math::fastfloor(self.character.moving.x);
        let yi = pz_math::fastfloor(self.character.moving.y);
        let mut zi = pz_math::fastfloor(self.character.moving.z);
        let z_sign = pz_math::sign(zi as f32);
        loop {
            let found = rd.squares.get_grid_square(xi, yi, zi);
            zi -= z_sign;
            if found.is_some() || zi == -z_sign {
                return found.map(pos_of);
            }
        }
    }

    /// IsoMovingObject.getFeelerTile(dist): the square `dist` ahead of the zombie along (next - last).
    pub(crate) fn get_feeler_tile(&self, rd: &SpRead, dist: f32) -> Option<Pos> {
        let mut vec = Vector2::new(
            self.sp.next_x - self.sp.last_x,
            self.sp.next_y - self.sp.last_y,
        );
        vec.set_length(dist);
        let m = &self.character.moving;
        rd.squares
            .get_grid_square(
                pz_math::fastfloor(m.x + vec.x),
                pz_math::fastfloor(m.y + vec.y),
                pz_math::fastfloor(m.z),
            )
            .map(pos_of)
    }

    /// IsoGridSquare.testCollideAdjacent(zombie, x, y, z) for a zombie (no `IsoPlayer`, not a server or a client): a
    /// square with `collideMatrix == -1` collides with everything, an offset beyond one square collides, then the
    /// special objects (doors, windows) of the squares (`collideWith`, a collision), then the square's stored collide
    /// matrix (`useSlowCollision` is false).
    fn test_collide_adjacent(
        &mut self,
        rd: &SpRead,
        from: Pos,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<bool, String> {
        let Some(from_sq) = Self::move_square(rd, from) else {
            return Err("IsoGridSquare.testCollideAdjacent: the square is not loaded".into());
        };
        if from_sq.collide_matrix == -1 {
            return Ok(true);
        }
        if !((-1..=1).contains(&x) && (-1..=1).contains(&y) && (-1..=1).contains(&z)) {
            return Ok(true);
        }
        // IsoMetaGrid.isValidChunk((x + dx) / 8, (y + dy) / 8): inside the map (Muldraugh's cells are far from its edge)
        let target = rd
            .squares
            .get_grid_square(from_sq.x + x, from_sq.y + y, from_sq.z + z);
        // shouldIgnoreCollisionWithSquare: `getSitOnFurnitureObject() == null`, `hasPath()` false
        if let Some(t) = target {
            let g = Sq(rd.squares);
            if let Some(o) = from_sq.test_collide_special_objects(
                &rd.world.sprites,
                &rd.world.alias,
                Some(t),
                &g,
            ) {
                // (`setCollidedWithDoor` and `setCollidedObject` are read for players only)
                self.collide_with(
                    rd,
                    ThumpTarget {
                        x: o.0,
                        y: o.1,
                        z: o.2,
                        index: o.3,
                    },
                )?;
                return Ok(true);
            }
        }
        Ok(from_sq.collide_matrix & (1 << ((x + 1) + (y + 1) * 3 + (z + 1) * 9)) != 0)
    }

    /// IsoZombie.shouldSlideHeadAwayFromWalls
    fn should_slide_head_away_from_walls(&self) -> bool {
        let idle_or_staggering = matches!(
            self.current_state,
            Some(ZombieState::Idle | ZombieState::StaggerBack)
        );
        if ((!self.on_floor && !self.sp.knocked_down) || self.sp.sit_against_wall)
            && !idle_or_staggering
        {
            return false;
        }
        // !isCrawling() || path2 == null && !isMoving(): then not climbing a fence or a window
        (!self.crawling || !self.sp.is_moving)
            && !matches!(
                self.current_state,
                Some(ZombieState::ClimbFence) | Some(ZombieState::ClimbWindow)
            )
    }

    /// IsoMovingObject.slideAwayToCollisionPos(collNewPosX, collNewPosY, instant)
    pub(crate) fn slide_away_to_collision_pos(
        &mut self,
        coll_new_pos_x: f32,
        coll_new_pos_y: f32,
        instant: bool,
    ) {
        let x1 = self.character.moving.x;
        let y1 = self.character.moving.y;
        let original_x2 = self.sp.next_x;
        let original_y2 = self.sp.next_y;
        let original_vx = original_x2 - x1;
        let original_vy = original_y2 - y1;
        let original_vx_sign = pz_math::sign(original_vx);
        let original_vy_sign = pz_math::sign(original_vy);
        let mut new_pos_x = coll_new_pos_x;
        let mut new_pos_y = coll_new_pos_y;
        let collided_vx = coll_new_pos_x - x1;
        let collided_vy = coll_new_pos_y - y1;
        let collided_vx_sign = pz_math::sign(collided_vx);
        let collided_vy_sign = pz_math::sign(collided_vy);
        if original_vx_sign == collided_vx_sign {
            let original_vx_abs = original_vx * original_vx_sign as f32;
            let collided_vx_abs = collided_vx * collided_vx_sign as f32;
            new_pos_x =
                x1 + pz_math::max(original_vx_abs, collided_vx_abs) * original_vx_sign as f32;
        }
        if original_vy_sign == collided_vy_sign {
            let original_vy_abs = original_vy * original_vy_sign as f32;
            let collided_vy_abs = collided_vy * collided_vy_sign as f32;
            new_pos_y =
                y1 + pz_math::max(original_vy_abs, collided_vy_abs) * original_vy_sign as f32;
        }
        self.sp.next_x = new_pos_x;
        self.sp.next_y = new_pos_y;
        if instant {
            self.set_x(new_pos_x);
            self.set_y(new_pos_y);
        }
    }

    /// IsoMovingObject.setX: `x`, and `nx` with it.
    pub(crate) fn set_x(&mut self, x: f32) {
        self.character.moving.x = x;
        self.sp.next_x = x;
    }

    /// IsoMovingObject.setY
    pub(crate) fn set_y(&mut self, y: f32) {
        self.character.moving.y = y;
        self.sp.next_y = y;
    }

    /// IsoMovingObject.setZ: clamped to -32..31, `lz` follows.
    pub(crate) fn set_z(&mut self, z: f32) {
        // Math.min(31.0F, Math.max(-32.0F, z)): the original's operand order (NaN semantics) is kept
        #[allow(clippy::manual_clamp)]
        let z = f32::min(31.0, f32::max(-32.0, z));
        self.character.moving.z = z;
        self.sp.last_z = z;
    }

    /// IsoGameCharacter.resolveCollisionWithNeighboringSquares(inRadius, newPos): whether the next position is past a
    /// wall of the square the zombie stands on, and where it is pushed to.
    pub(crate) fn resolve_collision_with_neighboring_squares(
        &mut self,
        rd: &SpRead,
        in_radius: f32,
    ) -> Result<Option<(f32, f32)>, String> {
        let tested = self.test_neighboring_squares(rd, in_radius)?;
        Ok(tested.and_then(|(collided, to)| collided.then_some(to)))
    }

    /// resolveCollisionWithNeighboringSquares as the original gives it: None when it leaves `newPos` alone, else
    /// whether the zombie collided and the new `newPos` (the next position when it did not).
    #[allow(clippy::type_complexity)] // two answers of one method, read at one place
    pub(crate) fn test_neighboring_squares(
        &mut self,
        rd: &SpRead,
        in_radius: f32,
    ) -> Result<Option<(bool, (f32, f32))>, String> {
        let m = &self.character.moving;
        let (current_x, current_y, current_z) = (m.x, m.y, m.z);
        let (next_x, next_y) = (self.sp.next_x, self.sp.next_y);
        let current_square_x = pz_math::fastfloor(current_x);
        let current_square_y = pz_math::fastfloor(current_y);
        let current_square_z = pz_math::fastfloor(current_z);
        let square_center_x = 0.5f32 + current_square_x as f32;
        let square_center_y = 0.5f32 + current_square_y as f32;
        let sqc_to_next_x = next_x - square_center_x;
        let sqc_to_next_y = next_y - square_center_y;
        let sqc_to_next_x_sign = pz_math::sign(sqc_to_next_x);
        let sqc_to_next_y_sign = pz_math::sign(sqc_to_next_y);
        let x2 = next_x + in_radius * sqc_to_next_x_sign as f32;
        let y2 = next_y + in_radius * sqc_to_next_y_sign as f32;
        let next_square_x = pz_math::fastfloor(x2);
        let next_square_y = pz_math::fastfloor(y2);
        if next_square_x == current_square_x && next_square_y == current_square_y {
            return Ok(None);
        }
        // getSquare() (current), else the square at the position
        let mut current_square = self.sp.current;
        if current_square.is_none_or(|c| c.0 != current_square_x || c.1 != current_square_y) {
            current_square = rd
                .squares
                .get_grid_square(current_square_x, current_square_y, current_square_z)
                .map(pos_of);
        }
        let Some(current_square) = current_square else {
            return Ok(None);
        };
        let mut collided = false;
        let (mut new_x, mut new_y) = (next_x, next_y);
        if sqc_to_next_x_sign != 0
            && self.test_collide_adjacent(rd, current_square, sqc_to_next_x_sign, 0, 0)?
        {
            collided = true;
            if sqc_to_next_x_sign == -1 {
                new_x = current_square_x as f32 + in_radius;
            } else if sqc_to_next_x_sign == 1 {
                new_x = current_square_x as f32 + 1.0f32 - in_radius;
            }
        }
        if sqc_to_next_y_sign != 0
            && self.test_collide_adjacent(rd, current_square, 0, sqc_to_next_y_sign, 0)?
        {
            collided = true;
            if sqc_to_next_y_sign == -1 {
                new_y = current_square_y as f32 + in_radius;
            } else if sqc_to_next_y_sign == 1 {
                new_y = current_square_y as f32 + 1.0f32 - in_radius;
            }
        }
        Ok(Some((collided, (new_x, new_y))))
    }

    /// IsoZombie.slideHeadAwayFromWalls(instant): `slideAwayFromWalls(0.15F, instant, false)` for a zombie that is
    /// idle, staggering or on the floor (`DebugOptions.collideWithObstacles.debug.slideAwayFromWalls` defaults true).
    fn slide_head_away_from_walls(&mut self, rd: &SpRead, instant: bool) -> Result<(), String> {
        if self.sp.current.is_none() || !self.should_slide_head_away_from_walls() {
            return Ok(());
        }
        // includePolyCollisions false: only the neighbouring squares
        if let Some((nx, ny)) = self.resolve_collision_with_neighboring_squares(rd, 0.15)? {
            self.slide_away_to_collision_pos(nx, ny, instant);
        }
        Ok(())
    }

    /// postupdate's `if (collidedN || collidedS) { setNextY(getLastY()); DoCollideNorS(); }` and the same for W/E:
    /// whether either happened.
    fn undo_collided_axes(&mut self) -> bool {
        let mut did = false;
        if self.sp.collided_n || self.sp.collided_s {
            self.sp.next_y = self.sp.last_y;
            did = true;
        }
        if self.sp.collided_w || self.sp.collided_e {
            self.sp.next_x = self.sp.last_x;
            did = true;
        }
        did
    }

    /// IsoMovingObject.isInLoadedArea (single-player): the tiles of the player's chunk map.
    fn is_in_loaded_area(x: i32, y: i32) -> bool {
        let x_min = (CHUNK_MAP_WORLD_X - CHUNK_GRID_WIDTH / 2) * 8;
        let y_min = (CHUNK_MAP_WORLD_Y - CHUNK_GRID_WIDTH / 2) * 8;
        let width = CHUNK_GRID_WIDTH * 8;
        x >= x_min && x < x_min + width && y >= y_min && y < y_min + width
    }

    /// IsoMovingObject.checkBreakHoppable + checkHitHoppable + checkBreakBendableFence(current) after a collision
    /// (`last` is the square the zombie was on). A walking zombie that hit a hoppable fence head on climbs it
    /// (`climbOverFence`), a crawler hitting a breakable hoppable fence targets it (`BrokenFences`), and a zombie
    /// hitting an unbent non-hoppable bendable fence targets it (`BentFences`). In the live world neither fence is thumped:
    /// its scene does not take over a fence's damage yet.
    fn check_collision_edge_effects(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let state = self.current_state;
        if matches!(
            state,
            Some(ZombieState::Attack) | Some(ZombieState::StaggerBack)
        ) {
            return Ok(());
        }
        let (n, s, w, e) = (
            self.sp.collided_n,
            self.sp.collided_s,
            self.sp.collided_w,
            self.sp.collided_e,
        );
        let Some(last) = self.sp.last.and_then(|p| Self::move_square(rd, p)) else {
            return Ok(());
        };
        let beside =
            |dx: i32, dy: i32| rd.squares.get_grid_square(last.x + dx, last.y + dy, last.z);
        use IsoDirections as D;
        let head_on_dir = || {
            let mut dir = None;
            if w && !n && !s {
                dir = Some(D::W);
            }
            if n && !e && !w {
                dir = Some(D::N);
            }
            if s && !e && !w {
                dir = Some(D::S);
            }
            if e && !n && !s {
                dir = Some(D::E);
            }
            dir
        };
        // 1. IsoMovingObject.checkBreakHoppable (crawlers)
        if self.crawling && !self.path.live_enabled && state != Some(ZombieState::CrawlingTurn) {
            if let Some(dir) = head_on_dir() {
                if let Some(adj) = beside(dir.dx(), dir.dy()) {
                    if let Some(hop) =
                        super::iso_zombie_climb::get_hoppable_to_target(rd, last, adj)
                    {
                        let thumpable =
                            match rd
                                .squares
                                .get_grid_square(hop.x, hop.y, hop.z)
                                .and_then(|sq| sq.objects.get(hop.index))
                                .map(|o| &o.kind)
                            {
                                Some(crate::zombie::iso::iso_object::ObjectKind::IsoThumpable(
                                    t,
                                )) if !t.is_thumpable => true,
                                _ => self.thumpable_for(rd, hop)?.is_some(),
                            };
                        if thumpable {
                            self.sp.thump.target.set(Some(hop));
                        }
                    }
                }
            }
        }
        // 2. IsoMovingObject.checkHitHoppable (walking zombies)
        let sides = [
            (w && !n && !s, Some(last), beside(-1, 0), false, D::W),
            (n && !e && !w, Some(last), beside(0, -1), true, D::N),
            (s && !e && !w, beside(0, 1), beside(0, 1), true, D::S),
            (e && !n && !s, beside(1, 0), beside(1, 0), false, D::E),
        ];
        let climbing = matches!(
            state,
            Some(ZombieState::ClimbFence) | Some(ZombieState::ClimbWindow)
        );
        if !self.crawling && !climbing {
            for (hit, holder, neighbour, north, dir) in sides {
                if !hit {
                    continue;
                }
                let Some(holder) = holder else { continue };
                let hop = if north { F::HoppableN } else { F::HoppableW };
                let stairs = |sq: &IsoGridSquare| {
                    if north {
                        sq.has_stairs_west()
                    } else {
                        sq.has_stairs_north()
                    }
                };
                if holder.has(hop) && !stairs(last) && !neighbour.is_some_and(stairs) {
                    self.climb_over_fence(world, rd, dir)?;
                }
            }
        }
        // 3. IsoMovingObject.checkBreakBendableFence
        if !self.path.live_enabled
            && state != Some(ZombieState::CrawlingTurn)
            && rd.world.fence_thumpers_required >= 1
        {
            if let Some(dir) = head_on_dir() {
                if let Some(adj) = beside(dir.dx(), dir.dy()) {
                    if rd.world.bent_fences.is_some() {
                        if let Some(bend) =
                            super::iso_zombie_climb::get_bendable_to_target(rd, last, adj)
                        {
                            let thumpable = match rd
                                .squares
                                .get_grid_square(bend.x, bend.y, bend.z)
                                .and_then(|sq| sq.objects.get(bend.index))
                                .map(|o| &o.kind)
                            {
                                Some(crate::zombie::iso::iso_object::ObjectKind::IsoThumpable(
                                    t,
                                )) if !t.is_thumpable => true,
                                _ => self.thumpable_for(rd, bend)?.is_some(),
                            };
                            if thumpable {
                                self.sp.thump.target.set(Some(bend));
                            }
                        }
                    } else {
                        let holder = match dir {
                            D::W | D::N => Some(last),
                            D::S | D::E => Some(adj),
                            _ => None,
                        };
                        if holder
                            .is_some_and(|h| h.objects.iter().any(|o| rd.world.is_bendable_name(o)))
                        {
                            return Err(
                                "IsoMovingObject.checkBreakBendableFence: BentFences not loaded"
                                    .into(),
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// IsoMovingObject.DoCollide(favour): the zombie's next position against the squares' walls. Returns whether it
    /// collided (and sets the `collided*` flags and `current`). `Err` where the original would run a branch not ported.
    fn do_collide(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        favour: i32,
    ) -> Result<bool, String> {
        let (nx, ny, z) = (self.sp.next_x, self.sp.next_y, self.character.moving.z);
        self.set_current_square_from_position(rd, nx, ny, z);
        if self.is_ragdoll_simulation_active(rd) {
            return Ok(false);
        }
        if let Some(cur) = self.move_current(rd) {
            if !cur.treat_as_solid_floor(&rd.world.alias) {
                self.set_current_square_from_position(rd, nx, ny, z);
            }
            if self.sp.current.is_none() {
                return Ok(false);
            }
            self.set_current_square_from_position(rd, nx, ny, z);
        }
        if self.sp.current != self.sp.last && self.sp.last.is_some() && self.sp.current.is_some() {
            let (last, cur) = (
                self.sp.last.unwrap_or_default(),
                self.sp.current.unwrap_or_default(),
            );
            if self.is_ignore_collide(last, cur) {
                return Ok(false);
            }
            let (dx, dy, dz) = (cur.0 - last.0, cur.1 - last.1, cur.2 - last.2);
            if self.test_collide_adjacent(rd, last, dx, dy, dz)? {
                if last.0 < cur.0 {
                    self.sp.collided_e = true;
                }
                if last.0 > cur.0 {
                    self.sp.collided_w = true;
                }
                if last.1 < cur.1 {
                    self.sp.collided_s = true;
                }
                if last.1 > cur.1 {
                    self.sp.collided_n = true;
                }
                self.sp.current = self.sp.last;
                self.check_collision_edge_effects(world, rd)?;
                self.favour_collided_axes(favour);
                self.sp.collided_this_frame = true;
                return Ok(true);
            }
        } else if self.sp.next_x != self.sp.last_x || self.sp.next_y != self.sp.last_y {
            let Some(cur) = self.sp.current else {
                if self.sp.next_x < self.sp.last_x {
                    self.sp.collided_w = true;
                }
                if self.sp.next_x > self.sp.last_x {
                    self.sp.collided_e = true;
                }
                if self.sp.next_y < self.sp.last_y {
                    self.sp.collided_n = true;
                }
                if self.sp.next_y > self.sp.last_y {
                    self.sp.collided_s = true;
                }
                self.sp.next_x = self.sp.last_x;
                self.sp.next_y = self.sp.last_y;
                self.sp.current = self.sp.last;
                self.sp.collided_this_frame = true;
                return Ok(true);
            };
            // chr.getPath2() == null (the headless path finder never finds a path), not sitting on furniture,
            // `chr.isClimbing()` false
            let feeler = self.get_feeler_tile(rd, 0.5);
            if let Some(feeler) = feeler {
                if feeler != cur && self.is_ignore_collide(cur, feeler) {
                    return Ok(false);
                }
                if feeler != cur
                    && self.test_collide_adjacent(
                        rd,
                        cur,
                        feeler.0 - cur.0,
                        feeler.1 - cur.1,
                        feeler.2 - cur.2,
                    )?
                {
                    if self.sp.last.is_some() {
                        if cur.0 < feeler.0 {
                            self.sp.collided_e = true;
                        }
                        if cur.0 > feeler.0 {
                            self.sp.collided_w = true;
                        }
                        if cur.1 < feeler.1 {
                            self.sp.collided_s = true;
                        }
                        if cur.1 > feeler.1 {
                            self.sp.collided_n = true;
                        }
                        self.check_collision_edge_effects(world, rd)?;
                        self.favour_collided_axes(favour);
                    }
                    self.sp.collided_this_frame = true;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// DoCollide's tail: a corner hit (a vertical and a horizontal side at once) keeps the horizontal sides for
    /// `favour == 2` and the vertical ones for `favour == 1`.
    fn favour_collided_axes(&mut self, favour: i32) {
        if favour == 2 {
            if (self.sp.collided_s || self.sp.collided_n)
                && (self.sp.collided_e || self.sp.collided_w)
            {
                self.sp.collided_s = false;
                self.sp.collided_n = false;
            }
        } else if favour == 1
            && (self.sp.collided_s || self.sp.collided_n)
            && (self.sp.collided_e || self.sp.collided_w)
        {
            self.sp.collided_w = false;
            self.sp.collided_e = false;
        }
    }

    /// IsoMovingObject.postupdate for the single-player zombie: slide away from walls, `ensureOnTile`, the next position
    /// (impulses are zero) limited to one tile, the collision passes, the movement modifier, stairs, slopes and the
    /// current square. `Err` where the original would leave the loaded area or take a branch not ported.
    pub(crate) fn moving_postupdate(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        self.slide_head_away_from_walls(rd, true)?;
        // ensureOnTile: `current == null` and not an IsoPlayer: returns
        self.sp.time_since_zombie_attack += 1;
        // lastTargettedBy stays null
        self.sp.collided_this_frame = false;
        self.sp.collided_n = false;
        self.sp.collided_s = false;
        self.sp.collided_w = false;
        self.sp.collided_e = false;
        self.sp.last = self.sp.current;
        // nextX += impulsex (0): a float add of zero changes nothing but -0.0
        let m = self.character.moving.clone();
        let mut tempo = Vector2::new(self.sp.next_x - m.x, self.sp.next_y - m.y);
        if tempo.get_length() > 1.0 {
            tempo.normalize();
            self.sp.next_x = m.x + tempo.x;
            self.sp.next_y = m.y + tempo.y;
        }
        // `thisZombie == null || floor(z) != 0 || getCurrentBuilding() != null || isInLoadedArea(next) ||
        // !(PathFindState || WalkTowardState)`; else the zombie is virtualized
        let in_building = self.move_current(rd).is_some_and(|sq| sq.room.is_some());
        let path_or_walk = matches!(
            self.current_state,
            Some(ZombieState::PathFind) | Some(ZombieState::WalkToward)
        );
        if pz_math::fastfloor(m.z) == 0
            && !in_building
            && !(if self.path.live_enabled {
                rd.world.has_chunk_for_square(
                    pz_math::fastfloor(self.sp.next_x),
                    pz_math::fastfloor(self.sp.next_y),
                )
            } else {
                Self::is_in_loaded_area(
                    pz_math::fastfloor(self.sp.next_x),
                    pz_math::fastfloor(self.sp.next_y),
                )
            })
            && path_or_walk
        {
            if self.sp.population_managed {
                // Java calls virtualizeZombie at the current real position
                // BEFORE realizing nextX/nextY. The host transfers that
                // position, path and native ID, then removes this actor.
                self.sp.population_virtualization_pending = true;
                return Ok(());
            }
            return Err(
                "IsoMovingObject.postupdate: ZombiePopulationManager.virtualizeZombie (not ported)"
                    .into(),
            );
        }
        let from = (m.x, m.y, m.z);
        self.sp.collided_with_vehicle = false;
        if !self.on_floor {
            let square = |x, y| {
                (
                    pz_math::fastfloor(x),
                    pz_math::fastfloor(y),
                    pz_math::fastfloor(m.z),
                )
            };
            let (now, to) = (square(m.x, m.y), square(self.sp.next_x, self.sp.next_y));
            if !self.is_ignore_collide(now, to) {
                // PolygonalMap2.resolveCollision
                let stairs = self.move_current(rd).is_some_and(|q| q.has_stairs());
                let next = (self.sp.next_x, self.sp.next_y);
                let to = resolve_collision(rd.squares, &rd.world.vehicles, from, stairs, next);
                self.sp.collided_with_vehicle = to != next;
                (self.sp.next_x, self.sp.next_y) = to;
            }
        }
        let onx = self.sp.next_x;
        let ony = self.sp.next_y;
        let mut b_did_collide = false;
        // `collidable` is true: the collision passes, the favoured axis alternating from tick to tick
        let alt = self.sp.alt_collide;
        self.do_collide(world, rd, if alt { 2 } else { 1 })?;
        self.undo_collided_axes();
        self.do_collide(world, rd, if alt { 1 } else { 2 })?;
        self.sp.alt_collide = !self.sp.alt_collide;
        if self.undo_collided_axes() {
            b_did_collide = true;
        }
        let len = (self.sp.next_x - self.sp.last_x).abs() + (self.sp.next_y - self.sp.last_y).abs();
        let (lnx, lny) = (self.sp.next_x, self.sp.next_y);
        self.sp.next_x = onx;
        self.sp.next_y = ony;
        if b_did_collide {
            let alt = self.sp.alt_collide;
            self.do_collide(world, rd, if alt { 2 } else { 1 })?;
            self.undo_collided_axes();
            self.do_collide(world, rd, if alt { 1 } else { 2 })?;
            self.undo_collided_axes();
            if (self.sp.next_x - self.sp.last_x).abs() + (self.sp.next_y - self.sp.last_y).abs()
                < len
            {
                self.sp.next_x = lnx;
                self.sp.next_y = lny;
            }
        }
        if self.sp.collided_this_frame {
            self.sp.current = self.sp.last;
        }
        // checkHitWall: only an IsoPlayer reacts
        let mut dx = self.sp.next_x - self.character.moving.x;
        let mut dy = self.sp.next_y - self.character.moving.y;
        // `!(Math.abs(dx) > 0.0F) && !(Math.abs(dy) > 0.0F)` as written (a NaN counts as no movement)
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        let movement_mod = if !(dx.abs() > 0.0) && !(dy.abs() > 0.0) {
            0.0
        } else {
            self.get_global_movement_mod(world, rd)
        };
        if dx.abs() > 0.01 || dy.abs() > 0.01 {
            dx *= movement_mod;
            dy *= movement_mod;
        }
        let new_x = self.character.moving.x + dx;
        self.set_x(new_x);
        let new_y = self.character.moving.y + dy;
        self.set_y(new_y);
        self.do_stairs(world, rd);
        self.handle_sloped_surface(rd);
        self.sp.current = self.find_current_grid_square(rd);
        if self.should_snap_z_to_current_square(rd) {
            self.snap_z_to_current_square(rd);
        }
        // setMovingSquare(current): the moving-object lists matter to `separate`, not ported
        if self.sp.current.is_none() && self.sp.last.is_some() {
            self.sp.current = self.sp.last;
            if let Some(c) = self.sp.current {
                self.set_x(c.0 as f32 + 0.5);
                self.set_y(c.1 as f32 + 0.5);
                if self.should_snap_z_to_current_square(rd) {
                    self.snap_z_to_current_square(rd);
                }
            }
        }
        // ensureOnTile; `square = current`; `firstUpdate = false`
        Ok(())
    }

    /// IsoGameCharacter.getGlobalMovementMod -> IsoMovingObject.getGlobalMovementMod(true): a zombie that is not
    /// climbing (those states are not ported) makes the trees and bushes of its square and of the feeler square rustle
    /// (`setRenderEffect(Vegetation_Rustle)`, which draws `Rand.Next(45.0F, 60.0F)` once per object), then 0.75 on
    /// stairs, else 1. `doTreeNoises` only collects the square for the tree sound manager, which the headless world
    /// never runs.
    fn get_global_movement_mod(&mut self, world: &mut ZombieWorld, rd: &SpRead) -> f32 {
        // IsoGameCharacter.getGlobalMovementMod: 1 while climbing a fence or a window
        if matches!(
            self.current_state,
            Some(ZombieState::ClimbFence) | Some(ZombieState::ClimbWindow)
        ) {
            return 1.0;
        }
        let z = self.character.moving.z;
        if self.sp.current.is_some() && z - (pz_math::fastfloor(z) as f32) < 0.5f32 {
            if let Some(cur) = self.sp.current {
                self.rustle_vegetation(world, rd, cur);
            }
            // `getFeelerTile(this.feelersize)` with feelersize 0.5
            if let Some(feeler) = self.get_feeler_tile(rd, 0.5) {
                if Some(feeler) != self.sp.current {
                    self.rustle_vegetation(world, rd, feeler);
                }
            }
        }
        if self.move_current(rd).is_some_and(|c| c.has_stairs()) {
            0.75
        } else {
            1.0
        }
    }

    /// The body of getGlobalMovementMod for one square: `if (sq.has(tree) || sq.hasBush())` every object from index 1
    /// that is an `IsoTree` or a bush gets `setRenderEffect(RenderEffectType.Vegetation_Rustle)`; with no effect set
    /// yet `ObjectRenderEffects.getNew` draws `Rand.Next(45.0F, 60.0F)` (single-player: `GameServer.server` is false).
    fn rustle_vegetation(&mut self, world: &mut ZombieWorld, rd: &SpRead, p: Pos) {
        let Some(sq) = Self::move_square(rd, p) else {
            return;
        };
        let sm = &*rd.world.sprites;
        let alias = &*rd.world.alias;
        let bush = |o: &crate::zombie::iso::iso_object::IsoObject| {
            o.sprite.is_some_and(|s| {
                let sprite = sm.sprite(s);
                sprite.tileset_name.as_deref() == Some("f_bushes_1")
                    || sprite.properties.get(alias, "Bush").is_some()
            })
        };
        use crate::zombie::iso::iso_object::ObjectKind;
        use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;
        if !(sq.has_type(T::tree) || sq.objects.iter().any(&bush)) {
            return;
        }
        for (i, obj) in sq.objects.iter().enumerate().skip(1) {
            if matches!(obj.kind, ObjectKind::IsoTree(_)) || bush(obj) {
                let key = (p.0, p.1, p.2, i);
                if !self.sp.render_effects.contains(&key) {
                    // ObjectRenderEffects.getNew: `totalMaxTime = Rand.Next(45.0F, 60.0F) * 1.0F`
                    let _ = world.rand.next_float(45.0, 60.0);
                    self.sp.render_effects.push(key);
                }
            }
        }
    }

    /// IsoMovingObject.separate for an IsoZombie in the single-player world (called by IsoZombie.updateInternal after
    /// `wasSeparated = false`): a zombie that is solid (not on the floor, falling or getting up) and pushable (not
    /// thumping, attacking, eating or facing its target) pushes itself out of the player stand-in when that one stands on its own square or on a square of its
    /// `nav` (the neighbours the chunk's `doGridNav` linked: those of the same chunk and level, not blocked by a wall,
    /// window, door or stairs) and `|next - playerNext| < width + playerWidth`: `nextX/nextY -= diff.setLength((len -
    /// twidth) / 8)`, i.e. away from the player by an eighth of the overlap. `collideWith(player)` only raises the Lua
    /// event `OnCharacterCollide` (no handler in the game's Lua; `getThumpableFor` of a player is null).
    pub(crate) fn separate(&mut self, rd: &SpRead) -> Result<(), String> {
        use crate::zombie::iso::vector2::Vector2;
        // IsoZombie.isSolidForSeparate: not in FakeDead, FallDown, OnGround or GetUp, nor in HitReaction
        // unless a sprinter, not sitting against a wall, not a ragdoll; IsoMovingObject.isSolidForSeparate: `current != null`,
        // `solid`, `!isOnFloor`
        if self.sp.current.is_none()
            || self.on_floor
            // IsoGameCharacter.isPushedByForSeparate: not by the one who holds it
            || self.held_by().is_some()
            || self.sp.sit_against_wall
            || self.is_ragdoll()
            || matches!(
                self.current_state,
                Some(ZombieState::FallDown)
                    | Some(ZombieState::OnGround)
                    | Some(ZombieState::GetUp)
                    | Some(ZombieState::FakeDead)
            )
            || (self.speed_type != 1
                && matches!(
                    self.current_state,
                    Some(ZombieState::HitReaction | ZombieState::FloorHitReaction)
                ))
        {
            return Ok(());
        }
        // IsoZombie.isPushableForSeparate (AttackVehicleState is not ported)
        if matches!(
            self.current_state,
            Some(ZombieState::Thump)
                | Some(ZombieState::Attack)
                | Some(ZombieState::EatBody)
                | Some(ZombieState::FaceTarget)
        ) {
            return Ok(());
        }
        let Some(cur) = self.move_current(rd) else {
            return Ok(());
        };
        let p = &rd.world.player;
        let psq = (
            pz_math::fastfloor(p.x),
            pz_math::fastfloor(p.y),
            pz_math::fastfloor(p.z),
        );
        let in_nav = psq != pos_of(cur)
            && psq.2 == cur.z
            && (psq.0 - cur.x).abs() <= 1
            && (psq.1 - cur.y).abs() <= 1
            && psq.0.div_euclid(8) == cur.x.div_euclid(8)
            && psq.1.div_euclid(8) == cur.y.div_euclid(8);
        let Some(player_sq) = Self::move_square(rd, psq) else {
            return Ok(());
        };
        let reachable =
            psq == pos_of(cur) || (in_nav && !cur.is_blocked_to(player_sq, &Sq(rd.squares)));
        if !reachable {
            return Ok(());
        }
        // the stand-in is solid (`IsoPlayer.isSolidForSeparate`), on the same level (`|dz| <= 0.3`)
        if (self.character.moving.z - p.z).abs() > 0.3f32 {
            return Ok(());
        }
        let twidth = self.character.moving.width + p.width;
        let mut diff = Vector2::new(self.sp.next_x - p.x, self.sp.next_y - p.y);
        let len = diff.get_length();
        if len >= twidth {
            return Ok(());
        }
        // `GameServer.server || distToNearestCamCharacter() < 60`: DistTo is the Manhattan distance
        let m = &self.character.moving;
        let dist = (m.x - p.x).abs() + (m.y - p.y).abs();
        if dist < 60.0f32 {
            // isPushedByForSeparate(player): not a hit-reacting zombie, not a client, not an animal
            diff.set_length((len - twidth) / 8.0f32);
            self.sp.next_x -= diff.x;
            self.sp.next_y -= diff.y;
        }
        Ok(())
    }

    /// IsoMovingObject.doStairs: the height from the staircase under the zombie, the whole level after a top stair, and
    /// the zombie kept off the open side of a stairwell. (`math` in the comments: `x - Math.floor(x)` is a double.)
    fn do_stairs(&mut self, world: &ZombieWorld, rd: &SpRead) {
        use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;
        let (Some(mut cur), Some(last)) = (
            self.move_current(rd),
            self.sp.last.and_then(|p| Self::move_square(rd, p)),
        ) else {
            return;
        };
        let sq = |x: i32, y: i32, z: i32| rd.squares.get_grid_square(x, y, z);
        let top = |s: &IsoGridSquare| s.has_type(T::stairsTN) || s.has_type(T::stairsTW);
        let has = |s: Option<&IsoGridSquare>, t: T| s.is_some_and(|s| s.has_type(t));
        let round = |v: f32| (f64::from(v) + 0.5).floor() as f32;
        let frac = |v: f32| f64::from(v) - f64::from(v).floor();
        let (low, high) = (f64::from(0.2f32), f64::from(0.8f32));
        let z = self.character.moving.z;
        if top(cur) && z - (pz_math::fastfloor(z) as f32) < 0.1f32 {
            if let Some(below) = sq(cur.x, cur.y, cur.z - 1).filter(|b| top(b)) {
                cur = below;
            }
        }
        if top(last) {
            self.set_z(round(z));
        }
        let mut z = self.character.moving.z;
        if cur.has_stairs() {
            z = cur.get_apparent_z(
                &rd.world.alias,
                self.character.moving.x - cur.x as f32,
                self.character.moving.y - cur.y as f32,
                true,
            );
        }
        let up = sq(last.x, last.y, last.z + 1);
        if last.has_type(T::stairsTN) && up.is_some_and(|u| u.has(F::WallN)) {
            let x = self.character.moving.x;
            if frac(x) > high && !has(sq(last.x + 1, last.y, last.z), T::stairsTN) {
                self.set_x(x.floor() + 0.8f32);
            }
            if !cur.has_stairs() {
                self.set_y(round(self.character.moving.y));
            }
        }
        if last.has_type(T::stairsTW) && up.is_some_and(|u| u.has(F::WallW)) {
            let y = self.character.moving.y;
            if frac(y) > high && !has(sq(last.x, last.y + 1, last.z), T::stairsTW) {
                self.set_y(y.floor() + 0.8f32);
            }
            if !cur.has_stairs() {
                self.set_x(round(self.character.moving.x));
            }
        }
        let down = |dx: i32, dy: i32| sq(cur.x + dx, cur.y + dy, cur.z - 1);
        if cur.has(F::WallN) && has(down(0, 0), T::stairsTN) {
            let x = self.character.moving.x;
            if frac(x) > high && !has(down(1, 0), T::stairsTN) {
                self.set_x(x.floor() + 0.8f32);
            }
            let x = self.character.moving.x;
            if frac(x) < low && !has(down(-1, 0), T::stairsTN) {
                self.set_x(x.floor() + 0.2f32);
            }
        }
        if cur.has(F::WallW) && has(down(0, 0), T::stairsTW) {
            let y = self.character.moving.y;
            if frac(y) > high && !has(down(0, 1), T::stairsTW) {
                self.set_y(y.floor() + 0.8f32);
            }
            let y = self.character.moving.y;
            if frac(y) < low && !has(down(0, -1), T::stairsTW) {
                self.set_y(y.floor() + 0.2f32);
            }
        }
        let own = self.character.moving.z;
        if matches!(
            self.current_state,
            Some(ZombieState::ClimbFence) | Some(ZombieState::ClimbWindow)
        ) {
            if cur.has_stairs() && own > z {
                self.set_z(z.max(own - 0.075f32 * world.multiplier));
            }
            return;
        }
        if (z - own).abs() < 0.95f32 {
            self.set_z(z);
        }
    }

    /// IsoMovingObject.handleSlopedSurface: the height of the slope under the zombie, the whole level after a slope that
    /// reaches the level above.
    fn handle_sloped_surface(&mut self, rd: &SpRead) {
        let Some(cur) = self.move_current(rd) else {
            return;
        };
        let alias = &rd.world.alias;
        if self.sp.last != self.sp.current {
            if let Some(last) = self.sp.last.and_then(|p| Self::move_square(rd, p)) {
                if last.has_sloped_surface(alias)
                    && last.get_sloped_surface_height_max(alias) == 1.0f32
                {
                    self.set_z((f64::from(self.character.moving.z) + 0.5).floor() as f32);
                }
            }
        }
        let m = &self.character.moving;
        let dz = cur.get_sloped_surface_height_at(alias, m.x % 1.0f32, m.y % 1.0f32);
        if dz > 0.0 {
            self.set_z(cur.z as f32 + dz);
        }
    }

    /// IsoMovingObject.snapZToCurrentSquare: `setZ(setLastZ(min(z, current.z + 0.99999F)))`.
    fn snap_z_to_current_square(&mut self, rd: &SpRead) {
        if let Some(cur) = self.move_current(rd) {
            let z = pz_math::min(self.character.moving.z, cur.z as f32 + 0.99999f32);
            self.sp.last_z = z;
            self.set_z(z);
        }
    }

    /// IsoZombie.moveUnmodded(dirX, dirY): a sprinter in a lunging, attacking or staggering state moves no further than
    /// to its target (`dist` less both widths plus 0.1), then `IsoMovingObject.moveUnmodded` adds the move to the next
    /// position.
    pub(crate) fn move_unmodded(&mut self, dir_x: f32, dir_y: f32, rd: &SpRead) {
        let (dir_x, dir_y) = self.unmodded_step(dir_x, dir_y, &rd.world.player);
        self.sp.next_x += dir_x;
        self.sp.next_y += dir_y;
    }

    fn unmodded_step(
        &self,
        mut dir_x: f32,
        mut dir_y: f32,
        player: &super::iso_zombie_sp::PlayerStandIn,
    ) -> (f32, f32) {
        let lunging_or_attacking = matches!(
            self.current_state,
            Some(ZombieState::Lunge) | Some(ZombieState::Attack) | Some(ZombieState::StaggerBack)
        );
        if self.speed_type == 1 && lunging_or_attacking && self.sp.target {
            let dx = player.x - self.character.moving.x;
            let dy = player.y - self.character.moving.y;
            let mut dist = f64::from(dx * dx + dy * dy).sqrt() as f32;
            dist -= self.character.moving.width + player.width - 0.1f32;
            dist = pz_math::max(0.0, dist);
            let dir_length = f64::from(dir_x * dir_x + dir_y * dir_y).sqrt() as f32;
            if dir_length > dist {
                dir_x = dir_x * dist / dir_length;
                dir_y = dir_y * dist / dir_length;
            }
        }
        (dir_x, dir_y)
    }

    /// getNextX, getNextY after the doDeferredMovement its next update starts with: where a vehicle finds it
    /// (`max_alpha`: of `preupdate_with_alpha`).
    pub fn next_after_step(
        &self,
        world: &super::iso_zombie::ZombieWorld,
        player: &super::iso_zombie_sp::PlayerStandIn,
        max_alpha: f32,
    ) -> [f32; 2] {
        // that update asks the frame delay again
        let updating = self.anim.as_ref().is_some_and(|a| {
            max_alpha.max(self.sp.landing.alpha) >= 0.03
                || a.animation_invisible_frame_delay.clone().update(
                    world.time_delta(),
                    world.multiplier,
                    1.0,
                )
        });
        let (x, y) = match self.sp.anim_player.as_ref().filter(|_| updating) {
            Some(p) => self.deferred_step(p.deferred_movement, player),
            None => (0.0, 0.0),
        };
        // preupdate puts the next position back on the position
        let m = &self.character.moving;
        [m.x + x, m.y + y]
    }

    /// IsoGameCharacter.doDeferredMovement for the single-player zombie on an animation frame: the movement the animation
    /// player accumulated, kept from running past a walk target, goes to `moveUnmodded`.
    pub(crate) fn do_deferred_movement(
        &mut self,
        animation_updating_this_frame: bool,
        rd: &SpRead,
    ) {
        if !animation_updating_this_frame {
            return;
        }
        let Some(player) = self.sp.anim_player.as_mut() else {
            return;
        };
        let d = player.get_deferred_movement(true);
        let (x, y) = self.deferred_step(d, &rd.world.player);
        self.sp.next_x += x;
        self.sp.next_y += y;
        if self.path.live_enabled
            && self.path.live_path_attached
            && self.current_state == Some(ZombieState::WalkToward)
        {
            self.path.live_path_attached = false;
        }
    }

    /// The move of doDeferredMovement
    fn deferred_step(
        &self,
        mut d: Vector2,
        player: &super::iso_zombie_sp::PlayerStandIn,
    ) -> (f32, f32) {
        // attached path2 is moved by PathFindBehavior2.update using the very same deferred magnitude
        if self.path.live_enabled && self.path.live_path_attached {
            return (0.0, 0.0);
        }
        // `getPath2() != null` never holds headless (no path is found); not climbing
        if self.current_state == Some(ZombieState::WalkToward) {
            let target_vec = Vector2::new(
                self.path.target_x - self.character.moving.x,
                self.path.target_y - self.character.moving.y,
            );
            if target_vec.get_length_squared() < d.get_length_squared() {
                d.set_length(target_vec.get_length());
            }
        }
        if let Some(g) = self.held_by() {
            d.x += g.deferred_offset[0];
            d.y += g.deferred_offset[1];
        }
        if !self.sp.deferred_movement_enabled {
            return (0.0, 0.0);
        }
        self.unmodded_step(d.x, d.y, player)
    }
}
