//! How an animal gets from a place to the next: zombie.iso.IsoMovingObject's collision and separation,
//! PathFindBehavior2.update for an IsoAnimal, and the step its animation gives it. The same methods are ported for a
//! zombie in `iso_zombie_move.rs`, over its own fields.
use super::ground::{Cx, Effect, Key, Square, Who};
use super::states::AnimalState;
use super::{distance_manhatten, distance_to, LiveAnimals};
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::pathfind::path_find_behavior2::{BehaviorResult, PathFindProgress};

/// `getFeelersize()`: IsoMovingObject's own collision reads the field `feelersize`, which an animal does not set
const FEELER_SIZE: f32 = 0.5;

const N: usize = 0;
const S: usize = 1;
const W: usize = 2;
const E: usize = 3;

impl LiveAnimals {
    /// zombie.iso.IsoMovingObject.moveUnmodded
    pub fn move_unmodded(&mut self, id: Key, x: f32, y: f32) {
        let a = self.m(id);
        a.next.0 += x;
        a.next.1 += y;
    }

    /// zombie.characters.IsoGameCharacter.doDeferredMovement: with a path, PathFindBehavior2 moves it instead
    pub fn do_deferred_movement(&mut self, id: Key) {
        let a = self.m(id);
        // IsoMovingObject.preupdate
        a.next = a.at();
        a.last_pos = a.at();
        let Some(anim) = a.anim.as_mut() else {
            return;
        };
        let step = anim.player.get_deferred_movement(true);
        if a.path.live_path_attached {
            if a.state == AnimalState::Walk {
                a.path.live_path_attached = false;
            }
            return;
        }
        self.move_unmodded(id, step.x, step.y);
    }

    /// `getDeferredMovement(result)`, without taking it
    fn deferred_length(&self, id: Key) -> f32 {
        let anim = self.a(id).anim.as_ref();
        anim.map_or(0.0, |a| a.player.deferred_movement.get_length())
    }

    /// zombie.iso.IsoMovingObject.getFeelerTile
    pub fn feeler_tile(&self, id: Key, dist: f32, cx: &Cx) -> Option<Square> {
        let a = self.a(id);
        let mut v = Vector2::new(a.next.0 - a.last_pos.0, a.next.1 - a.last_pos.1);
        v.set_length(dist);
        let sq = (
            pz_math::fastfloor(a.animal.x + v.x),
            pz_math::fastfloor(a.animal.y + v.y),
            pz_math::fastfloor(a.animal.z),
        );
        cx.ground.loaded(sq).then_some(sq)
    }

    /// zombie.iso.IsoMovingObject.setCurrentSquareFromPosition(x, y, z)
    fn square_from_position(&self, (x, y): (f32, f32), z: f32, cx: &Cx) -> Option<Square> {
        let (xi, yi, zi) = (
            pz_math::fastfloor(x),
            pz_math::fastfloor(y),
            pz_math::fastfloor(z),
        );
        if cx.ground.loaded((xi, yi, zi)) {
            return Some((xi, yi, zi));
        }
        (0..=zi)
            .rev()
            .map(|n| (xi, yi, n))
            .find(|sq| cx.ground.loaded(*sq))
    }

    /// zombie.iso.IsoMovingObject.separate: it is pushed out of whoever stands too near
    pub fn separate(&mut self, id: Key, cx: &mut Cx) {
        let a = self.a(id);
        let Some(current) = a.current.filter(|_| !a.on_floor) else {
            return;
        };
        // `distToNearestCamCharacter() < 60`
        let at = a.at();
        let camera = cx.ground.people().into_iter().any(|w| {
            matches!(w, Who::Player(_))
                && (cx.ground.person(w)).is_some_and(|p| distance_manhatten((p.x, p.y), at) < 60.0)
        });
        #[allow(clippy::type_complexity)]
        let mut others: Vec<(Square, (f32, f32), f32, f32, bool)> = Vec::new();
        for (k, o) in self.iter() {
            if let Some(sq) = o.current.filter(|_| k != id && !o.on_floor) {
                let pushes = o.animal.adef.collidable && !o.behavior.block_movement;
                others.push((sq, o.next, o.animal.z, o.width, pushes));
            }
        }
        for who in cx.ground.people() {
            if let Some(p) = cx.ground.person(who) {
                // IsoPlayer.isSolidForSeparate
                if let Some(sq) = p.square.filter(|_| !p.ghost && !p.dead) {
                    others.push((sq, (p.x, p.y), p.z, p.width, true));
                }
            }
        }
        let pushed = a.animal.adef.collidable && !a.behavior.block_movement;
        // getSurroundingSquares goes by IsoDirections, then the square itself
        for i in 0..=8 {
            let sq = if i == 8 {
                current
            } else {
                let dir = D::from_index(i);
                (current.0 + dir.dx(), current.1 + dir.dy(), current.2)
            };
            if !others.iter().any(|o| o.0 == sq)
                || sq != current && cx.ground.is_blocked_to(current, sq)
            {
                continue;
            }
            for (_, next, z, width, pushes) in others.iter().filter(|o| o.0 == sq) {
                let a = self.m(id);
                if (a.animal.z - z).abs() > 0.3 {
                    continue;
                }
                let twidth = a.width + width;
                let mut diff = Vector2::new(a.next.0 - next.0, a.next.1 - next.1);
                let len = diff.get_length();
                if len < twidth && camera && pushed && *pushes {
                    diff.set_length((len - twidth) / 8.0);
                    a.next.0 -= diff.x;
                    a.next.1 -= diff.y;
                }
            }
        }
    }

    /// zombie.iso.IsoMovingObject.checkHitHoppableAnimal
    fn check_hit_hoppable(&mut self, id: Key, cx: &Cx) -> Result<(), String> {
        let a = self.a(id);
        if !a.animal.adef.can_climb_fences
            || matches!(a.state, AnimalState::Attack | AnimalState::ClimbFence)
        {
            return Ok(());
        }
        let Some((x, y, z)) = a.last else {
            return Ok(());
        };
        let c = a.collided;
        if c[W] && !c[N] && !c[S] && cx.ground.hoppable((x, y, z), true) {
            self.climb_over_fence(id, D::W, cx)?;
        }
        if c[N] && !c[E] && !c[W] && cx.ground.hoppable((x, y, z), false) {
            self.climb_over_fence(id, D::N, cx)?;
        }
        if c[S] && !c[E] && !c[W] && cx.ground.hoppable((x, y + 1, z), false) {
            self.climb_over_fence(id, D::S, cx)?;
        }
        if c[E] && !c[N] && !c[S] && cx.ground.hoppable((x + 1, y, z), true) {
            self.climb_over_fence(id, D::E, cx)?;
        }
        Ok(())
    }

    /// The sides DoCollide marks for a step between two squares, then its tail: the hoppable fences and the favoured
    /// axis of a corner
    fn hit(
        &mut self,
        id: Key,
        from: Square,
        to: Square,
        favour: i32,
        cx: &Cx,
    ) -> Result<(), String> {
        let c = &mut self.m(id).collided;
        c[E] |= from.0 < to.0;
        c[W] |= from.0 > to.0;
        c[S] |= from.1 < to.1;
        c[N] |= from.1 > to.1;
        self.check_hit_hoppable(id, cx)?;
        let c = &mut self.m(id).collided;
        if (c[S] || c[N]) && (c[E] || c[W]) {
            if favour == 2 {
                (c[S], c[N]) = (false, false);
            } else if favour == 1 {
                (c[W], c[E]) = (false, false);
            }
        }
        Ok(())
    }

    /// zombie.iso.IsoMovingObject.DoCollide
    fn do_collide(&mut self, id: Key, favour: i32, cx: &Cx) -> Result<(), String> {
        let a = self.a(id);
        let current = self.square_from_position(a.next, a.animal.z, cx);
        let a = self.m(id);
        a.current = current;
        if let (Some(last), Some(cur)) = (a.last, current) {
            if cur != last {
                if self.is_ignore_collide(id, last, cur)
                    || !(cx.ground).collides(last, cur.0 - last.0, cur.1 - last.1, cur.2 - last.2)
                {
                    return Ok(());
                }
                self.m(id).current = Some(last);
                self.hit(id, last, cur, favour, cx)?;
                self.m(id).collided_this_frame = true;
                return Ok(());
            }
        }
        if a.next == a.last_pos {
            return Ok(());
        }
        let Some(cur) = current else {
            let c = &mut a.collided;
            c[W] |= a.next.0 < a.last_pos.0;
            c[E] |= a.next.0 > a.last_pos.0;
            c[N] |= a.next.1 < a.last_pos.1;
            c[S] |= a.next.1 > a.last_pos.1;
            a.next = a.last_pos;
            a.current = a.last;
            a.collided_this_frame = true;
            return Ok(());
        };
        let on_path = a.path.live_path_attached;
        if on_path && a.path_target() == a.tile() {
            return Ok(());
        }
        let a = self.a(id);
        let mut feeler = self.feeler_tile(id, FEELER_SIZE, cx);
        // Path.crossesSquare
        if on_path && feeler.is_some_and(|f| f != cur && !crosses_square(&a.path.live_path, f)) {
            feeler = Some(cur);
        }
        let Some(feeler) = feeler.filter(|f| *f != cur) else {
            return Ok(());
        };
        if self.is_ignore_collide(id, cur, feeler)
            || !(cx.ground).collides(cur, feeler.0 - cur.0, feeler.1 - cur.1, feeler.2 - cur.2)
        {
            return Ok(());
        }
        if self.a(id).last.is_some() {
            self.hit(id, cur, feeler, favour, cx)?;
        }
        self.m(id).collided_this_frame = true;
        Ok(())
    }

    /// `if (collidedN || collidedS) ...; if (collidedW || collidedE) ...` of postupdate: the axis that hit does not
    /// move
    fn undo_collided_axes(&mut self, id: Key) -> bool {
        let a = self.m(id);
        let (ns, we) = (
            a.collided[N] || a.collided[S],
            a.collided[W] || a.collided[E],
        );
        if ns {
            a.next.1 = a.last_pos.1;
        }
        if we {
            a.next.0 = a.last_pos.0;
        }
        ns || we
    }

    /// One pair of the collision passes, the favoured axis first
    fn collision_passes(&mut self, id: Key, cx: &Cx) -> Result<bool, String> {
        let alt = self.a(id).alt_collide;
        self.do_collide(id, if alt { 2 } else { 1 }, cx)?;
        self.undo_collided_axes(id);
        self.do_collide(id, if alt { 1 } else { 2 }, cx)?;
        Ok(alt)
    }

    /// zombie.iso.IsoMovingObject.postupdate of an animal: the next place, kept off what it runs into
    pub fn postupdate(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        let a = self.m(id);
        a.collided_this_frame = false;
        a.collided = [false; 4];
        a.last = a.current;
        let (x, y, z) = (a.animal.x, a.animal.y, a.animal.z);
        let mut step = Vector2::new(a.next.0 - x, a.next.1 - y);
        if step.get_length() > 1.0 {
            step.normalize();
            a.next = (x + step.x, y + step.y);
        }
        let in_building = a.current.is_some_and(|sq| cx.ground.in_building(sq));
        let to = (
            pz_math::fastfloor(a.next.0),
            pz_math::fastfloor(a.next.1),
            pz_math::fastfloor(z),
        );
        if a.tile().2 == 0
            && !in_building
            && !cx.ground.chunk_loaded(to.0, to.1)
            && a.state == AnimalState::Zone
        {
            self.effects.push(Effect::Virtualized { animal: id });
            return Ok(());
        }
        let from = self.a(id).tile();
        let a = self.a(id);
        if !a.on_floor
            && a.vehicle.is_none()
            && a.collidable
            && !self.is_ignore_collide(id, from, to)
        {
            let next = cx.ground.slide_along_vehicles((x, y, z), self.a(id).next);
            self.m(id).next = next;
        }
        if self.a(id).collidable {
            let wanted = self.a(id).next;
            let moved = |a: &super::LiveAnimal| {
                (a.next.0 - a.last_pos.0).abs() + (a.next.1 - a.last_pos.1).abs()
            };
            let alt = self.collision_passes(id, cx)?;
            self.m(id).alt_collide = !alt;
            if self.undo_collided_axes(id) {
                let first = self.a(id).next;
                let len = moved(self.a(id));
                self.m(id).next = wanted;
                self.collision_passes(id, cx)?;
                self.undo_collided_axes(id);
                if moved(self.a(id)) < len {
                    self.m(id).next = first;
                }
            } else {
                self.m(id).next = wanted;
            }
        }
        if self.a(id).collided_this_frame {
            let a = self.m(id);
            a.current = a.last;
        }
        let mut dx = self.a(id).next.0 - x;
        let mut dy = self.a(id).next.1 - y;
        if dx.abs() > 0.0 || dy.abs() > 0.0 {
            let feeler = self.feeler_tile(id, FEELER_SIZE, cx);
            let current = self.a(id).current;
            let modifier = cx.ground.movement_mod(current, feeler, z, cx.rand);
            if dx.abs() > 0.01 || dy.abs() > 0.01 {
                dx *= modifier;
                dy *= modifier;
            }
        }
        let a = self.m(id);
        a.animal.x = x + dx;
        a.animal.y = y + dy;
        let at = (a.animal.x, a.animal.y, a.animal.z);
        (a.animal.x, a.animal.y, a.animal.z) = cx.ground.settle(a.last, a.current, at);
        // findCurrentGridSquare
        let a = self.a(id);
        let current = self.square_from_position(a.at(), a.animal.z, cx);
        let a = self.m(id);
        a.current = current;
        if current.is_none() {
            a.current = a.last;
            if let Some((x, y, _)) = a.last {
                a.animal.x = x as f32 + 0.5;
                a.animal.y = y as f32 + 0.5;
            }
        }
        // snapZToCurrentSquare
        if let Some((_, _, z)) = a.current {
            a.animal.z = pz_math::min(a.animal.z, z as f32 + 0.99999);
        }
        Ok(())
    }

    /// zombie.pathfind.PathFindBehavior2.checkDoorHoppableWindow of an animal
    fn check_door_hoppable_window(
        &mut self,
        id: Key,
        (nx, ny, nz): (f32, f32, f32),
        cx: &mut Cx,
    ) -> Result<bool, String> {
        let a = self.m(id);
        a.turning_to_obstacle = false;
        let sq = (
            pz_math::fastfloor(nx),
            pz_math::fastfloor(ny),
            pz_math::fastfloor(nz),
        );
        let Some(cur) = a.current.filter(|c| *c != sq && cx.ground.loaded(sq)) else {
            return Ok(false);
        };
        let (dx, dy) = (sq.0 - cur.0, sq.1 - cur.1);
        if dx != 0 && dy != 0 {
            return Ok(false);
        }
        if cx.ground.door_or_window_stops(cur, sq) {
            return Ok(true);
        }
        let dir = if dx > 0 && cx.ground.hoppable(sq, true) {
            D::E
        } else if dx < 0 && cx.ground.hoppable(cur, true) {
            D::W
        } else if dy < 0 && cx.ground.hoppable(cur, false) {
            D::N
        } else if dy > 0 && cx.ground.hoppable(sq, false) {
            D::S
        } else {
            // climbOverWall of a tall fence tests the strength of a person: an animal never climbs one
            return Ok(false);
        };
        self.m(id).set_dir(dir);
        self.refresh_forward(id);
        if self.should_be_turning(id) {
            self.m(id).turning_to_obstacle = true;
            return Ok(false);
        }
        self.climb_over_fence(id, dir, cx)?;
        Ok(false)
    }

    /// zombie.pathfind.PathFindBehavior2.updateWhileRunningPathfind: it goes on to the last point meanwhile
    fn update_while_running_pathfind(&mut self, id: Key) {
        let a = self.a(id);
        let Some([tx, ty]) = a.path.live_next else {
            return;
        };
        let (x, y) = a.at();
        let mut dir = Vector2::new(tx - x, ty - y);
        if tx.floor() != x.floor() || ty.floor() != y.floor() || dir.get_length() > 0.1 {
            let speed = self.deferred_length(id);
            if speed > 0.0 {
                dir.normalize();
                self.move_unmodded(id, dir.x * speed, dir.y * speed);
                self.m(id).set_forward(dir.x, dir.y);
            }
        }
    }

    /// zombie.pathfind.PathFindBehavior2.update of an animal. The host finds the path that `NotYetFound` asks for.
    pub fn update_path(&mut self, id: Key, cx: &mut Cx) -> BehaviorResult {
        let a = self.m(id);
        let (x, y, z) = (a.animal.x, a.animal.y, a.animal.z);
        match a.path.finder_progress {
            PathFindProgress::NotRunning => {
                // initPathFindRequest
                a.path.finder_progress = PathFindProgress::NotYetFound;
                a.path.walking_on_the_spot.reset(x, y);
                self.update_while_running_pathfind(id);
                return BehaviorResult::Working;
            }
            PathFindProgress::NotYetFound => {
                self.update_while_running_pathfind(id);
                return BehaviorResult::Working;
            }
            PathFindProgress::Failed => return BehaviorResult::Failed,
            PathFindProgress::Found => {}
        }
        if a.vehicle.is_some()
            || (a.path.walking_on_the_spot).check(x, y, cx.mult(), cx.tick.thirty_fps_multiplier)
        {
            return BehaviorResult::Failed;
        }
        a.moving = true;
        a.path.live_path_attached = true;
        let tile = a.tile();
        let ground = &*cx.ground;
        let permits = |px: f64, py: f64| {
            let (dx, dy) = (px.floor() as i32 - tile.0, py.floor() as i32 - tile.1);
            if dx == 0 && dy == 0 || dx.abs() > 1 || dy.abs() > 1 {
                return true;
            }
            !ground.loaded(tile)
                || !ground.loaded((tile.0 + dx, tile.1 + dy, tile.2))
                || !ground.collides(tile, dx, dy, 0)
        };
        let apparent_z = |n: &crate::zombie::pathfind::path::PathNode| {
            let sq = (
                pz_math::fastfloor(n.x),
                pz_math::fastfloor(n.y),
                pz_math::fastfloor(n.z),
            );
            if ground.loaded(sq) {
                ground.apparent_z(sq)
            } else {
                n.z
            }
        };
        let closest = a.path.closest_live_segment((x, y, z), permits, apparent_z);
        let Some((mut index, u)) = closest else {
            return BehaviorResult::Failed;
        };
        let last = a.path.live_path.nodes.len() - 1;
        a.path.path_index = index as i32;
        if index + 1 == last {
            let node = a.path.live_path.nodes[last];
            let end = distance_to((x, y), (node.x, node.y));
            if end <= 0.05 {
                let length_test = a.animal.adef.animal_size;
                if self.deferred_length(id) <= length_test {
                    let a = self.m(id);
                    a.path.path_next_is_set = false;
                    a.path.live_next = None;
                    return BehaviorResult::Succeeded;
                }
                let mut dir = Vector2::new(node.x - x, node.y - y);
                dir.set_length(pz_math::min(end, 0.005 * cx.mult()));
                self.move_unmodded(id, dir.x, dir.y);
                let a = self.m(id);
                a.moving = false;
                a.path.stopping = true;
                return BehaviorResult::Working;
            }
            a.path.stopping = false;
        } else if index + 1 < last && u > 0.999 {
            index += 1;
            a.path.path_index = index as i32;
        }
        let node = a.path.live_path.nodes[index + 1];
        a.path.live_next = Some([node.x, node.y]);
        a.path.path_next_is_set = true;
        let mut dir = Vector2::new(node.x - x, node.y - y);
        let dist_to = distance_to((node.x, node.y), (x, y));
        dir.normalize();
        let mut speed = self.deferred_length(id);
        if speed >= dist_to {
            speed *= dist_to / speed;
            self.m(id).path.path_index += 1;
        }
        if dist_to >= 0.5 {
            let state = self.a(id).state;
            let reach = speed.max(0.5);
            let ahead = (x + dir.x * reach, y + dir.y * reach, z);
            match self.check_door_hoppable_window(id, ahead, cx) {
                Ok(false) => {}
                Ok(true) => return BehaviorResult::Failed,
                Err(e) => {
                    self.state_errors.push(e);
                    return BehaviorResult::Failed;
                }
            }
            if self.a(id).state != state {
                return BehaviorResult::Working;
            }
        }
        // a NaN (no step at a node it stands on) is no step either
        if speed.is_nan() || speed <= 0.0 {
            self.m(id).path.walking_on_the_spot.reset(x, y);
            return BehaviorResult::Working;
        }
        let turning = self.should_be_turning(id);
        let a = self.a(id);
        let allow_turn = !a.path.started_moving || a.turning_to_obstacle;
        if !a.path.stopping && !(allow_turn && turning) {
            dir.set_length(speed);
            self.move_unmodded(id, dir.x, dir.y);
            self.m(id).path.started_moving = true;
        }
        if !(self.a(id).turning_to_obstacle && turning) {
            self.m(id).face((node.x, node.y));
        }
        BehaviorResult::Working
    }
}

/// zombie.pathfind.Path.crossesSquare
fn crosses_square(path: &crate::zombie::pathfind::path::Path, (x, y, z): Square) -> bool {
    let corners = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1), (x, y)];
    let corners = corners.map(|(x, y)| (f64::from(x), f64::from(y)));
    path.nodes.windows(2).any(|n| {
        let at = |i: usize| (f64::from(n[i].x), f64::from(n[i].y));
        (pz_math::fastfloor(n[0].z) == z || pz_math::fastfloor(n[1].z) == z)
            && (corners.windows(2)).any(|side| lines_intersect(at(0), at(1), side[0], side[1]))
    })
}

/// java.awt.geom.Line2D.relativeCCW
fn relative_ccw(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> i32 {
    let (x2, y2) = (b.0 - a.0, b.1 - a.1);
    let (mut px, mut py) = (p.0 - a.0, p.1 - a.1);
    let mut ccw = px * y2 - py * x2;
    if ccw == 0.0 {
        ccw = px * x2 + py * y2;
        if ccw > 0.0 {
            px -= x2;
            py -= y2;
            ccw = px * x2 + py * y2;
            if ccw < 0.0 {
                ccw = 0.0;
            }
        }
    }
    i32::from(ccw > 0.0) - i32::from(ccw < 0.0)
}

/// java.awt.geom.Line2D.linesIntersect
fn lines_intersect(a: (f64, f64), b: (f64, f64), p: (f64, f64), q: (f64, f64)) -> bool {
    relative_ccw(a, b, p) * relative_ccw(a, b, q) <= 0
        && relative_ccw(p, q, a) * relative_ccw(p, q, b) <= 0
}
