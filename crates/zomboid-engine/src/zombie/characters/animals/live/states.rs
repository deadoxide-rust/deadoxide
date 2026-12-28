//! zombie.ai.states.animals: the twelve states of an animal. A state's `animEvent` runs after the animator's step that
//! raised it, not in the middle of it (see [`super::anim`]).
use super::behavior::{BehaviorAction, BehaviorObject};
use super::ground::{Cx, Effect, Key, Square, Thumped, Who};
use super::{distance_to, square_dist, LiveAnimals};
use crate::java;
use crate::zombie::characters::animals::animal_zone::AnimalZone;
use crate::zombie::characters::animals::animal_zone_junction::AnimalZoneJunction;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::pathfind::path_find_behavior2::BehaviorResult;

/// The states IsoAnimal.initializeStates registers
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimalState {
    Idle,
    Eating,
    Attack,
    Walk,
    PathFind,
    FollowWall,
    HitReaction,
    FallDown,
    OnGround,
    Zone,
    Alerted,
    ClimbFence,
}

impl AnimalState {
    /// zombie.ai.State.getName: the simple name of its class
    pub fn name(self) -> &'static str {
        match self {
            AnimalState::Idle => "AnimalIdleState",
            AnimalState::Eating => "AnimalEatState",
            AnimalState::Attack => "AnimalAttackState",
            AnimalState::Walk => "AnimalWalkState",
            AnimalState::PathFind => "AnimalPathFindState",
            AnimalState::FollowWall => "AnimalFollowWallState",
            AnimalState::HitReaction => "AnimalHitReactionState",
            AnimalState::FallDown => "AnimalFalldownState",
            AnimalState::OnGround => "AnimalOnGroundState",
            AnimalState::Zone => "AnimalZoneState",
            AnimalState::Alerted => "AnimalAlertedState",
            AnimalState::ClimbFence => "AnimalClimbOverFenceState",
        }
    }

    /// zombie.characters.animals.IsoAnimal.initializeStates: the state of an action state; the others
    /// (`onhook`, `trailer`) have none
    pub fn of_action_state(name: &str) -> Option<Self> {
        Some(match java::to_lower_case(name).as_str() {
            "idle" => AnimalState::Idle,
            "eating" => AnimalState::Eating,
            "attack" => AnimalState::Attack,
            "walk" => AnimalState::Walk,
            "pathfind" => AnimalState::PathFind,
            "followwall" => AnimalState::FollowWall,
            "hitreaction" => AnimalState::HitReaction,
            "falldown" => AnimalState::FallDown,
            "onground" => AnimalState::OnGround,
            "zone" => AnimalState::Zone,
            "alerted" => AnimalState::Alerted,
            "climbfence" => AnimalState::ClimbFence,
            _ => return None,
        })
    }
}

/// The ZoneState objects of zombie.ai.states.animals.AnimalZoneState
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoneState {
    Eat { start_time: f64 },
    Follow { next_rest_time: f64 },
    MoveFromEat,
    MoveToEat,
    Sleep { wake_time: f64 },
}

/// What the states keep on the animal (`State.Param`)
#[derive(Clone, Debug, PartialEq)]
pub struct StateParams {
    /// AnimalFollowWallState: `REPATHDELAY`, `TIMETOSTOP_FOLLOWING_WALL`, `CW`, `CURRENTDIR`
    pub repath_delay: f32,
    pub time_to_stop_following_wall: f32,
    pub cw: Option<bool>,
    pub current_dir: Option<D>,
    /// AnimalZoneState: `ACTION`, `STATE`
    pub zone_action: Option<String>,
    pub zone_state: ZoneState,
    /// AnimalClimbOverFenceState: `START_X/Y`, `END_X/Y`, `Z`, `DIR`
    pub climb_start: (i32, i32),
    pub climb_end: (i32, i32),
    pub climb_z: i32,
    pub climb_dir: Option<D>,
    /// AnimalIdleState: `PET_SOUND_TIME`
    pub pet_sound_time: i64,
}

impl Default for StateParams {
    fn default() -> Self {
        StateParams {
            repath_delay: 0.0,
            time_to_stop_following_wall: 0.0,
            cw: None,
            current_dir: None,
            zone_action: None,
            zone_state: ZoneState::Follow {
                next_rest_time: -1.0,
            },
            climb_start: (0, 0),
            climb_end: (0, 0),
            climb_z: 0,
            climb_dir: None,
            pet_sound_time: 0,
        }
    }
}

const EAT_GRASS: &str = "AnimalFoleyEatGrass";
const FEED_FROM_MOTHER: &str = "AnimalFoleyFeedFromMother";

impl LiveAnimals {
    /// zombie.ai.StateMachine.changeState(state, null, false)
    pub fn change_state(&mut self, id: Key, state: AnimalState, cx: &mut Cx) {
        if self.a(id).state == state {
            return;
        }
        let old = self.a(id).state;
        if let Err(e) = self.exit_state(id, old, cx) {
            // the state machine logs a state that throws and goes on
            self.state_errors.push(e);
        }
        if self.get(id).is_none() {
            return;
        }
        self.m(id).state = state;
        self.enter_state(id, state, cx);
    }

    fn enter_state(&mut self, id: Key, state: AnimalState, cx: &mut Cx) {
        match state {
            AnimalState::Eating => {
                let a = self.a(id);
                let name = if a.animal.data.eating_grass
                    || a.eat_from_ground.is_some()
                    || a.eat_from_trough.is_some()
                {
                    EAT_GRASS
                } else if a.drink_from_trough.is_none() && a.vars.string("eatingAnim") == "feed" {
                    FEED_FROM_MOTHER
                } else {
                    return;
                };
                self.effects.push(Effect::Sound {
                    animal: id,
                    name: name.to_string(),
                });
            }
            AnimalState::Walk => self.m(id).moving = true,
            AnimalState::PathFind => {
                let a = self.m(id);
                a.set_bool("bPathfind", true);
                a.moving = false;
            }
            AnimalState::FollowWall => {
                let a = self.m(id);
                if let Some(sq) = a.current {
                    let (tx, ty, _) = a.path_target();
                    // DistToProper(int, int) is the Manhattan distance
                    let timer = ((sq.0 - tx).abs() + (sq.1 - ty).abs()) as f32 * 80.0;
                    a.params.repath_delay = 0.0;
                    a.params.time_to_stop_following_wall = timer.max(500.0);
                    a.params.cw = None;
                    a.params.current_dir = None;
                    a.moving = true;
                }
            }
            AnimalState::OnGround => {
                self.m(id).collidable = false;
                if self.a(id).is_dead() {
                    self.die(id);
                }
            }
            AnimalState::Zone => {
                let zone = cx.ground.animal_zone(self.a(id).animal.animal_zone_id);
                let action = zone.and_then(|z| z.action.clone());
                let a = self.m(id);
                a.params.zone_action = action;
                a.params.zone_state = ZoneState::Follow {
                    next_rest_time: -1.0,
                };
            }
            AnimalState::Alerted => {
                self.alerted_for = 0.0;
                let who = self.a(id).alerted_chr;
                let sq = who.and_then(|w| self.person(w, cx)?.square);
                if let Some(sq) = sq {
                    self.alerted_spotted_dist = self.alert_distance(id, sq);
                }
            }
            AnimalState::ClimbFence => {
                let a = self.a(id);
                let to = a.current.zip(a.params.climb_dir);
                let to = to.map(|(sq, dir)| (sq, (sq.0 + dir.dx(), sq.1 + dir.dy(), sq.2)));
                let can = a.animal.adef.can_climb_fences
                    && to.is_some_and(|(sq, to)| {
                        cx.ground.loaded(to) && cx.ground.is_hoppable_to(sq, to)
                    });
                let a = self.m(id);
                if can {
                    a.set_bool("ClimbingFence", true);
                } else {
                    a.vars.clear("climbDown");
                    a.set_bool("ClimbFence", false);
                }
            }
            AnimalState::Idle
            | AnimalState::Attack
            | AnimalState::HitReaction
            | AnimalState::FallDown => {}
        }
    }

    fn exit_state(&mut self, id: Key, state: AnimalState, cx: &mut Cx) -> Result<(), String> {
        match state {
            AnimalState::Eating => {
                for name in [EAT_GRASS, FEED_FROM_MOTHER] {
                    self.effects.push(Effect::StopSound {
                        animal: id,
                        name: name.to_string(),
                    });
                }
            }
            AnimalState::Walk => return self.exit_walk(id, cx),
            AnimalState::PathFind => {
                let a = self.m(id);
                a.set_bool("bPathfind", false);
                a.moving = false;
                a.path.cancel_request();
                return self.do_behavior_action(id, cx);
            }
            AnimalState::FollowWall => {
                let a = self.m(id);
                a.moving = false;
                a.following_wall = false;
                a.should_follow_wall = false;
                return self.do_behavior_action(id, cx);
            }
            AnimalState::HitReaction => self.m(id).hit_reaction = None,
            AnimalState::ClimbFence => {
                let a = self.m(id);
                a.vars.clear("ClimbFence");
                a.vars.clear("climbDown");
                if let Some(dir) = a.params.climb_dir {
                    a.set_dir(dir.rot180());
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// zombie.ai.states.animals.AnimalWalkState.exit
    fn exit_walk(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        self.m(id).moving = false;
        self.do_behavior_action(id, cx)
    }

    /// zombie.ai.StateMachine.update
    pub fn execute_state(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        match self.a(id).state {
            AnimalState::Idle => self.execute_idle(id, cx),
            AnimalState::Eating => {
                self.execute_eat(id, cx);
                Ok(())
            }
            AnimalState::Attack => {
                self.execute_attack(id, cx);
                Ok(())
            }
            AnimalState::Walk => self.execute_walk(id, cx),
            AnimalState::PathFind => self.execute_path_find(id, cx),
            AnimalState::FollowWall => {
                self.execute_follow_wall(id, cx);
                Ok(())
            }
            AnimalState::OnGround => {
                if self.a(id).is_dead() {
                    self.die(id);
                }
                Ok(())
            }
            AnimalState::Zone => self.execute_zone(id, cx),
            AnimalState::Alerted => {
                self.execute_alerted(id, cx);
                Ok(())
            }
            AnimalState::ClimbFence => {
                let a = self.m(id);
                if let Some(dir) = a.params.climb_dir.filter(|d| d.is_cardinal()) {
                    a.set_dir(dir);
                }
                Ok(())
            }
            AnimalState::HitReaction | AnimalState::FallDown => Ok(()),
        }
    }

    /// zombie.characters.IsoGameCharacter.die of an animal: onDied leaves the mother, OnDeath and the body are the
    /// host's
    pub fn die(&mut self, id: Key) {
        if self.a(id).died {
            return;
        }
        self.m(id).died = true;
        if let Some(mother) = self.a(id).mother {
            self.remove_baby(mother, id);
        }
        self.effects.push(Effect::Died { animal: id });
    }

    /// `faceThisObject` of an object of a square
    fn face_square(&mut self, id: Key, sq: Option<Square>) {
        if let Some(sq) = sq {
            self.m(id).face((sq.0 as f32 + 0.5, sq.1 as f32 + 0.5));
        }
    }

    /// zombie.ai.states.animals.AnimalIdleState.execute
    fn execute_idle(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        self.wander_idle(id, cx)?;
        self.face_square(id, self.a(id).eat_from_trough);
        self.face_square(id, self.a(id).drink_from_trough);
        if self.a(id).is_animal_eating() {
            self.change_state(id, AnimalState::Eating, cx);
        }
        if self.a(id).moving {
            self.change_state(id, AnimalState::Walk, cx);
        }
        Ok(())
    }

    /// zombie.ai.states.animals.AnimalEatState.execute
    fn execute_eat(&mut self, id: Key, cx: &mut Cx) {
        self.m(id).animal.state_event_delay_timer = 300.0;
        let a = self.a(id);
        let ground = (a.eat_from_ground).and_then(|item| cx.ground.item(item, None)?.square);
        for sq in [
            a.eat_from_trough,
            ground,
            a.drink_from_trough,
            a.drink_from_river,
            a.drink_from_puddle,
        ] {
            self.face_square(id, sq);
        }
        self.m(id).moving = false;
    }

    /// zombie.ai.states.animals.AnimalAttackState.execute
    fn execute_attack(&mut self, id: Key, cx: &mut Cx) {
        let target = self.a(id).atk_target;
        if let Some(p) = target.and_then(|t| self.person(t, cx)) {
            self.m(id).face((p.x, p.y));
        }
        if let Some(thump) = self.a(id).thump_target {
            self.face_square(id, Some(thump.square));
            let a = self.m(id);
            if (a.current).is_some_and(|sq| square_dist(thump.square, sq) >= 2.0) {
                a.thump_target = None;
            }
        }
    }

    /// `pathToLocation(getPathTargetX(), getPathTargetY(), getPathTargetZ())`
    fn path_again(&mut self, id: Key, cx: &mut Cx) {
        let target = self.a(id).path_target();
        self.path_to_location(id, target, cx);
    }

    /// The vector to the path's target, never zero, as the walking states turn to it
    fn turn_to_target(&mut self, id: Key) -> (f32, f32) {
        let a = self.m(id);
        let dx = a.path.target_x - a.animal.x;
        let mut dy = a.path.target_y - a.animal.y;
        if dx == 0.0 && dy == 0.0 {
            dy = 1.0e-4;
        }
        a.set_forward(dx, dy);
        (dx, dy)
    }

    /// zombie.ai.states.animals.AnimalWalkState.execute
    fn execute_walk(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        if self.a(id).collided_this_frame {
            self.path_again(id, cx);
            let a = self.m(id);
            if !a.vars.bool("bPathfind") {
                a.set_bool("bPathfind", true);
                a.moving = true;
            }
            return Ok(());
        }
        let (dx, dy) = self.turn_to_target(id);
        let a = self.m(id);
        if dx.abs() < 0.5 && dy.abs() < 0.5 {
            a.moving = false;
        }
        let (x, y) = a.at();
        let on_the_spot =
            (a.path.walking_on_the_spot).check(x, y, cx.mult(), cx.tick.thirty_fps_multiplier);
        if on_the_spot && a.spotted_chr.is_none() {
            a.moving = false;
            a.reset_path();
            self.walked_on_spot(id);
        }
        let b = &self.a(id).behavior;
        if b.is_doing_behavior && b.behavior_action == Some(BehaviorAction::FightAnimal) {
            if let Some(BehaviorObject::Character(who)) = b.behavior_object {
                let near = (self.person(who, cx)).is_some_and(|p| {
                    self.dist_to_proper(id, &p) <= self.a(id).animal.adef.attack_dist as f32
                });
                if near {
                    // the state's exit, though the state goes on
                    self.exit_walk(id, cx)?;
                }
            }
        }
        self.wander_idle(id, cx)
    }

    /// zombie.ai.states.animals.AnimalPathFindState.execute
    fn execute_path_find(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        match self.update_path(id, cx) {
            BehaviorResult::Failed => {
                let (x, y, z) = self.a(id).path_target();
                self.path_failed(id, cx);
                let a = self.m(id);
                a.should_follow_wall = true;
                let from = (a.animal.x, a.animal.y, a.animal.z);
                a.path.path_to_location(from, x, y, z);
                a.moving = true;
            }
            BehaviorResult::Succeeded => {
                let a = self.a(id);
                let (tx, ty) = (a.path.target_x as i32, a.path.target_y as i32);
                let loaded = cx.ground.chunk_loaded(tx, ty);
                let a = self.m(id);
                a.set_bool("bPathfind", false);
                a.moving = !loaded;
                if loaded {
                    a.path.cancel_request();
                }
            }
            BehaviorResult::Working => {}
        }
        Ok(())
    }

    /// zombie.ai.states.animals.AnimalFollowWallState.execute
    fn execute_follow_wall(&mut self, id: Key, cx: &mut Cx) {
        let mult = cx.mult();
        // updateParams
        let a = self.m(id);
        let left = a.params.time_to_stop_following_wall - mult;
        if left <= 0.0 {
            a.reset_path();
            a.moving = false;
            a.following_wall = false;
            a.should_follow_wall = false;
        } else {
            a.params.time_to_stop_following_wall = left;
        }
        if a.params.repath_delay > 0.0 {
            a.params.repath_delay -= mult;
            return;
        }
        a.params.repath_delay = 10.0;
        if a.collided_this_frame {
            self.follow_wall(id, cx);
        }
        self.check_no_collide(id, cx);
        self.turn_to_target(id);
    }

    /// `getCurrentSquare().testCollideAdjacent(animal, dx, dy, 0)`
    fn wall(&self, id: Key, dx: i32, dy: i32, cx: &Cx) -> bool {
        (self.a(id).current).is_some_and(|sq| cx.ground.collides(sq, dx, dy, 0))
    }

    /// zombie.ai.states.animals.AnimalFollowWallState.checkNoCollide
    fn check_no_collide(&mut self, id: Key, cx: &mut Cx) {
        if !cx.rand.next_bool(5) {
            return;
        }
        let a = self.a(id);
        let (dir, current) = (a.animal.dir, a.params.current_dir);
        let along_x = dir.dy() == 0
            && (dir.dx() == 1 && current == Some(D::E) || dir.dx() == -1 && current == Some(D::W));
        let along_y = dir.dx() == 0
            && (dir.dy() == 1 && current == Some(D::S) || dir.dy() == -1 && current == Some(D::N));
        let (first, second) = if along_x {
            ((0, -1), (0, 1))
        } else if along_y {
            ((-1, 0), (1, 0))
        } else {
            return;
        };
        if self.wall(id, first.0, first.1, cx) || self.wall(id, second.0, second.1, cx) {
            return;
        }
        let side = if cx.rand.next_bool(2) && !self.wall(id, second.0, second.1, cx) {
            second
        } else if !self.wall(id, first.0, first.1, cx) {
            first
        } else {
            return;
        };
        self.m(id).should_follow_wall = false;
        let (x, y, z) = self.a(id).tile();
        self.path_to_location(id, (x + side.0 * 7, y + side.1 * 7, z), cx);
        self.m(id).moving = true;
    }

    /// zombie.ai.states.animals.AnimalFollowWallState.decideRotation
    fn decide_rotation(&mut self, id: Key, collide: D, cx: &mut Cx) -> bool {
        let a = self.m(id);
        if let Some(cw) = a.params.cw {
            return cw;
        }
        let dir = a.animal.dir;
        let cw = if dir == collide {
            cx.rand.next_bool(2)
        } else {
            match collide {
                D::N => dir == D::NE || dir == D::E,
                D::E => dir == D::SE || dir == D::S,
                D::S => dir == D::SW || dir == D::W,
                D::W => dir == D::NW || dir == D::N,
                _ => false,
            }
        };
        a.params.cw = Some(cw);
        cw
    }

    /// zombie.ai.states.animals.AnimalFollowWallState.followWall and go: for the first of the four sides with a wall,
    /// the way along it (clockwise or not), else back from it
    fn follow_wall(&mut self, id: Key, cx: &mut Cx) {
        /// The side of the wall, then for both ways: the direction, the square that must be free, where to go; last
        /// the way back
        type Way = (D, (i32, i32), (i32, i32));
        #[allow(clippy::type_complexity)]
        const SIDES: [(D, (i32, i32), Way, Way, (i32, i32)); 4] = [
            (
                D::N,
                (0, -1),
                (D::E, (1, 0), (40, 4)),
                (D::W, (-1, 0), (-40, 4)),
                (0, 40),
            ),
            (
                D::E,
                (1, 0),
                // the original tests the square to the south-west here
                (D::S, (-1, 1), (-4, 40)),
                (D::N, (0, -1), (-4, -40)),
                (-40, 0),
            ),
            (
                D::S,
                (0, 1),
                (D::W, (-1, 0), (-40, -4)),
                (D::E, (1, 0), (40, -4)),
                (0, -40),
            ),
            (
                D::W,
                (-1, 0),
                (D::N, (0, -1), (4, -40)),
                (D::S, (0, 1), (4, 40)),
                (40, 0),
            ),
        ];
        self.m(id).following_wall = true;
        let current = self.a(id).params.current_dir;
        for (side, at, clockwise, counter, back) in SIDES {
            if !self.wall(id, at.0, at.1, cx) {
                continue;
            }
            let (dir, free, to) = if self.decide_rotation(id, side, cx) {
                clockwise
            } else {
                counter
            };
            if self.wall(id, free.0, free.1, cx) {
                self.follow_wall_go(id, back);
            } else if current != Some(dir) {
                self.follow_wall_go(id, to);
                self.m(id).params.current_dir = Some(dir);
            }
            return;
        }
    }

    fn follow_wall_go(&mut self, id: Key, by: (i32, i32)) {
        let a = self.m(id);
        a.reset_path();
        let from = (a.animal.x, a.animal.y, a.animal.z);
        let (x, y) = (from.0 as i32 + by.0, from.1 as i32 + by.1);
        let z = a.tile().2;
        a.path.path_to_location(from, x, y, z);
    }

    /// zombie.ai.states.animals.AnimalZoneState.execute: the `update` of the ZoneState
    fn execute_zone(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        let now = cx.tick.world_age_hours;
        let state = self.a(id).params.zone_state;
        match state {
            ZoneState::Eat { start_time } => {
                if now - start_time > 0.03333333333333333 {
                    self.m(id).params.zone_state = ZoneState::MoveFromEat;
                }
            }
            ZoneState::Follow { next_rest_time } => {
                self.move_along_path(id, state, cx)?;
                if self.a(id).params.zone_action.as_deref() == Some("Eat") {
                    self.m(id).params.zone_state = ZoneState::MoveToEat;
                    return Ok(());
                }
                let mut rest = next_rest_time;
                if rest < 0.0 {
                    rest = now + f64::from(cx.rand.next_range(2, 5)) / 60.0;
                }
                self.m(id).params.zone_state = if now > rest {
                    ZoneState::Sleep {
                        wake_time: now + f64::from(cx.rand.next_range(1, 3)) / 60.0,
                    }
                } else {
                    ZoneState::Follow {
                        next_rest_time: rest,
                    }
                };
            }
            ZoneState::MoveFromEat | ZoneState::MoveToEat => {
                return self.move_along_path(id, state, cx)
            }
            ZoneState::Sleep { wake_time } => {
                if now > wake_time {
                    let p = &mut self.m(id).params;
                    p.zone_action = Some("Follow".into());
                    p.zone_state = ZoneState::Follow {
                        next_rest_time: -1.0,
                    };
                }
            }
        }
        Ok(())
    }

    /// `visitJunction` of the ZoneStates
    fn visit_junction(
        &mut self,
        id: Key,
        state: ZoneState,
        (zone, end_point): (&AnimalZone, bool),
        junctions: &[AnimalZoneJunction],
        cx: &mut Cx,
    ) -> Option<AnimalZoneJunction> {
        let action = |j: &AnimalZoneJunction| {
            let other = j.zone_other.and_then(|z| cx.ground.zone_by_ref(z));
            other.and_then(|z| z.action.clone())
        };
        let mut possible = Vec::new();
        let follow = matches!(state, ZoneState::Follow { .. });
        if !follow && state != ZoneState::MoveFromEat {
            return None;
        }
        for j in junctions {
            let action = action(j);
            if follow && action.as_deref() == Some("Eat") {
                return Some(*j);
            }
            if action.as_deref() == Some("Follow") {
                possible.push(*j);
            }
        }
        if follow
            && zone.action.as_deref() == Some("Follow")
            && !end_point
            && cx.rand.next_bool(possible.len() as i32 + 1)
        {
            return None;
        }
        if possible.is_empty() {
            return None;
        }
        let picked = possible[cx.rand.next(possible.len() as i32) as usize];
        if !follow {
            self.m(id).params.zone_state = ZoneState::Follow {
                next_rest_time: -1.0,
            };
        }
        Some(picked)
    }

    /// `reachedEnd` of the ZoneStates: StateMoveToEat eats
    fn reached_end(&mut self, id: Key, state: ZoneState, cx: &Cx) {
        if state == ZoneState::MoveToEat {
            self.m(id).params.zone_state = ZoneState::Eat {
                start_time: cx.tick.world_age_hours,
            };
        }
    }

    /// zombie.ai.states.animals.AnimalZoneState.ZoneState.moveAlongPath
    fn move_along_path(&mut self, id: Key, state: ZoneState, cx: &mut Cx) -> Result<(), String> {
        let distance = cx.tick.thirty_fps_multiplier * 0.2;
        let zone = cx.ground.animal_zone(self.a(id).animal.animal_zone_id);
        let Some(mut zone) = zone.cloned() else {
            self.m(id).animal.animal_zone_id = (0, 0);
            return Ok(());
        };
        let mut pos = [0.0f32; 2];
        let (x, y) = self.a(id).at();
        let t = zone.get_closest_point_on_polyline(x, y, &mut pos);
        let length = zone.get_polyline_length();
        let forward = self.a(id).animal.move_forward_on_zone;
        let mut t2 = if forward {
            t + distance / length
        } else {
            t - distance / length
        };
        let junctions = zone.get_junctions_between(t, t2)?;
        if let Some(first) = junctions.first() {
            let last_point = zone.zone.points.len() as i32 / 2 - 1;
            let end = first.point_index_self == 0 || first.point_index_self == last_point;
            if let Some(j) = self.visit_junction(id, state, (&zone, end), &junctions, cx) {
                let other = j.zone_other.and_then(|z| cx.ground.zone_by_ref(z));
                let other =
                    other.ok_or("java.lang.NullPointerException: AnimalZoneJunction.zoneOther")?;
                zone = other.clone();
                let length = zone.get_polyline_length();
                t2 = zone.get_distance_of_point_from_start(j.point_index_other)? / length;
                let first = j.point_index_other == 0;
                let last = j.point_index_other == zone.zone.points.len() as i32 / 2 - 1;
                let forward = first || !last && cx.rand.next_bool(2);
                t2 = if forward {
                    t2 + 1.0 / length
                } else {
                    t2 - 1.0 / length
                };
                let a = self.m(id);
                a.animal.move_forward_on_zone = forward;
                a.params.zone_action = zone.action.clone();
            }
        }
        if t2 >= 1.0 && forward {
            t2 = 1.0;
            self.m(id).animal.move_forward_on_zone = false;
            self.reached_end(id, state, cx);
        }
        // `moveForwardOnZone` here too, as in the original: walking back never reaches the end
        if t2 <= 0.0 && forward {
            t2 = 0.0;
            self.m(id).animal.move_forward_on_zone = true;
            self.reached_end(id, state, cx);
        }
        zone.get_point_on_polyline(t2, &mut pos);
        let a = self.m(id);
        a.next = (pos[0], pos[1]);
        zone.get_direction_on_polyline(t2, &mut pos);
        if !a.animal.move_forward_on_zone {
            pos = pos.map(|v: f32| -v);
        }
        a.set_forward(pos[0], pos[1]);
        a.animal.animal_zone_id = zone.zone.id.unwrap_or_default();
        Ok(())
    }

    /// `alertedChr.getCurrentSquare().DistToProper((int) x, (int) y)`: the Manhattan distance
    fn alert_distance(&self, id: Key, sq: Square) -> f32 {
        let (x, y) = self.a(id).at();
        ((sq.0 - x as i32).abs() + (sq.1 - y as i32).abs()) as f32
    }

    /// zombie.ai.states.animals.AnimalAlertedState.execute; its two fields are one for all animals, as in the original
    fn execute_alerted(&mut self, id: Key, cx: &mut Cx) {
        let who = self.a(id).alerted_chr;
        let chr = who.and_then(|w| self.person(w, cx));
        let Some((chr, sq)) = chr.and_then(|p| Some((p, p.square?))) else {
            self.change_state(id, AnimalState::Idle, cx);
            return;
        };
        self.set_turn_alerted_values(id, (chr.x, chr.y));
        if self.alerted_for > 1000.0 {
            let a = self.m(id);
            a.alerted = false;
            a.alerted_chr = None;
            self.change_state(id, AnimalState::Idle, cx);
        }
        self.alerted_for += cx.mult();
        if self.a(id).alerted_chr.is_some() {
            let dist = self.alert_distance(id, sq);
            if dist < self.alerted_spotted_dist - 2.0 || dist <= 4.0 {
                let a = self.m(id);
                a.spotted_chr = a.alerted_chr.take();
                a.behavior.last_alerted = 10_000.0;
                a.alerted = false;
            }
        }
    }

    /// zombie.ai.states.animals.AnimalAlertedState.setTurnAlertedValues
    fn set_turn_alerted_values(&mut self, id: Key, chr: (f32, f32)) {
        let a = self.m(id);
        let degrees = |v: Vector2| {
            let dir = v.get_direction_neg();
            let radians = if dir < 0.0 {
                dir.abs()
            } else {
                (std::f64::consts::PI * 2.0 - f64::from(dir)) as f32
            };
            let degrees = f64::from(radians).to_degrees();
            if degrees as i32 == 360 {
                0.0
            } else {
                degrees
            }
        };
        let sound = degrees(Vector2::new(a.animal.x - chr.0, a.animal.y - chr.1));
        let (x, y) = a.animal.dir.rot180().to_vector();
        let mut facing = Vector2::new(x, y);
        facing.normalize();
        let own = degrees(facing);
        let deg_x = if sound > own {
            let mut sum = (sound - own) as i32;
            if sum > 180 {
                sum = 180 - (sum - 180);
                sum as f32 / 180.0 - sum as f32 / 180.0 * 2.0
            } else {
                sum as f32 / 180.0
            }
        } else {
            let sum = (own - sound) as i32;
            sum as f32 / 180.0 - sum as f32 / 180.0 * 2.0
        };
        a.set_float("AlertX", deg_x);
        a.set_float("AlertY", 0.0);
    }

    /// zombie.ai.states.animals.AnimalClimbOverFenceState.setParams (what nothing of an animal reads back is left out)
    pub fn climb_set_params(&mut self, id: Key, dir: D, _cx: &Cx) -> Result<(), String> {
        let a = self.m(id);
        let sq = a.current;
        let (x, y, z) = sq.ok_or("java.lang.NullPointerException: IsoAnimal.getSquare")?;
        if !dir.is_cardinal() {
            return Err("java.lang.IllegalArgumentException: invalid direction".into());
        }
        a.params.climb_start = (x, y);
        a.params.climb_end = (x + dir.dx(), y + dir.dy());
        a.params.climb_z = z;
        a.params.climb_dir = Some(dir);
        Ok(())
    }

    /// zombie.ai.State.isIgnoreCollide, which only AnimalClimbOverFenceState answers
    pub fn is_ignore_collide(&self, id: Key, from: Square, to: Square) -> bool {
        let a = self.a(id);
        let p = &a.params;
        if a.state != AnimalState::ClimbFence || p.climb_z != from.2 || p.climb_z != to.2 {
            return false;
        }
        let (start, end) = (p.climb_start, p.climb_end);
        start.0.min(end.0) <= from.0.min(to.0)
            && start.1.min(end.1) <= from.1.min(to.1)
            && start.0.max(end.0) >= from.0.max(to.0)
            && start.1.max(end.1) >= from.1.max(to.1)
    }

    /// zombie.ai.State.isMoving
    pub fn is_state_moving(&self, id: Key) -> bool {
        let a = self.a(id);
        match a.state {
            AnimalState::Walk | AnimalState::FollowWall => true,
            AnimalState::PathFind | AnimalState::Zone => a.moving,
            _ => false,
        }
    }

    /// zombie.ai.StateMachine.stateAnimEvent: `animEvent` of the current state
    pub fn state_anim_event(
        &mut self,
        id: Key,
        name: &str,
        parameter: Option<&str>,
        cx: &mut Cx,
    ) -> Result<(), String> {
        let is = |other: &str| java::equals_ignore_case(name, other);
        let state = self.a(id).state;
        match state {
            AnimalState::Idle if is("idleActionEnd") => {
                let a = self.m(id);
                if a.vars.string("sittingAnim").is_empty() && a.vars.string("idleAction") != "sit" {
                    a.vars.clear("idleAction");
                }
                a.vars.clear("sittingAnim");
            }
            AnimalState::Eating if is("idleActionEnd") => {
                let a = self.m(id);
                a.vars.clear("eatingAnim");
                a.vars.clear("idleAction");
                if a.drink_from_trough.is_some()
                    || a.drink_from_river.is_some()
                    || a.drink_from_puddle.is_some()
                {
                    self.drink(id, cx);
                    return Ok(());
                }
                let item = a.eat_from_ground.and_then(|i| cx.ground.item(i, None));
                if item.is_some_and(|f| f.pure_water) {
                    return self.drink_from_ground(id, cx);
                }
                return self.eat(id, cx);
            }
            AnimalState::Attack if is("AttackConnect") => return self.attack_connect(id, cx),
            AnimalState::Attack if is("ActiveAnimFinishing") => {
                self.m(id).behavior.block_movement = false;
                if let Some(Who::Animal(target)) = self.a(id).atk_target {
                    self.hit_by_animal(target, id, false, cx);
                    self.m(target).behavior.block_movement = false;
                    let back = self.a(target);
                    if back.is_animal_attacking() && back.atk_target == Some(Who::Animal(id)) {
                        self.hit_by_animal(id, target, false, cx);
                    }
                    self.part_after_fight(id, target, cx);
                }
                self.m(id).atk_target = None;
            }
            AnimalState::FallDown if is("PlayDeathSound") => {
                // playDeadSound; the weapon's part of a close kill is the host's, which knows the weapon
                self.effects.push(Effect::BreedSound {
                    animal: id,
                    id: "death".into(),
                });
            }
            AnimalState::ClimbFence if is("Climbed") => {
                let a = self.m(id);
                a.set_bool("climbDown", true);
                a.params.climb_dir = a.params.climb_dir.map(|d| d.rot_left().rot_left());
            }
            AnimalState::ClimbFence if is("ClimbDone") => {
                let a = self.m(id);
                a.vars.clear("climbDown");
                a.set_bool("ClimbFence", false);
            }
            _ => {}
        }
        // every state but these four passes the breed's sounds on
        if is("PlayBreedSound")
            && !matches!(
                state,
                AnimalState::Eating
                    | AnimalState::OnGround
                    | AnimalState::Zone
                    | AnimalState::Alerted
                    | AnimalState::ClimbFence
            )
        {
            if state == AnimalState::Idle {
                if parameter.is_some_and(|p| java::equals_ignore_case(p, "petting")) {
                    let p = &mut self.m(id).params;
                    if cx.tick.wall_millis - p.pet_sound_time < 5000 {
                        return Ok(());
                    }
                    p.pet_sound_time = cx.tick.wall_millis;
                }
                self.m(id).vars.clear("PlayBreedSound");
            }
            self.effects.push(Effect::BreedSound {
                animal: id,
                id: parameter.unwrap_or_default().to_string(),
            });
        }
        Ok(())
    }

    /// The end of a fight between two animals: each goes its way
    fn part_after_fight(&mut self, id: Key, target: Key, cx: &mut Cx) {
        let (x, y, z) = self.a(target).tile();
        self.path_to_location(id, (x - 3, y, z), cx);
        let (x, y, z) = self.a(id).tile();
        self.path_to_location(target, (x + 3, y, z), cx);
        let t = self.m(target);
        t.behavior.block_movement = false;
        t.atk_target = None;
    }

    /// zombie.ai.states.animals.AnimalAttackState.animEvent: AttackConnect
    fn attack_connect(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        if let Some(target) = self.a(id).thump_target {
            // on an IsoThumpable the blow is animalHit's alone, and the attack ends with the animation; on another
            // object an animal or a player in the way comes first
            if target.is_thumpable || self.a(id).atk_target.is_none() {
                let damage = self.a(id).animal.calc_damage();
                let thumped = cx.ground.thump(target, damage);
                let open = thumped == Thumped::Open;
                if target.is_thumpable || !open {
                    self.effects.push(Effect::ThumpSound { animal: id, target });
                }
                if open || target.is_thumpable && thumped == Thumped::Destroyed {
                    self.m(id).thump_target = None;
                    self.path_again(id, cx);
                }
                if target.is_thumpable || open {
                    return Ok(());
                }
                let a = self.m(id);
                a.behavior.block_movement = false;
                a.atk_target = None;
                return Ok(());
            }
        }
        match self.a(id).atk_target {
            Some(Who::Animal(target)) if self.get(target).is_some() => {
                let t = self.a(target);
                let (to, z) = (t.at(), t.tile().2);
                let blocked = cx.ground.line_collides(self.a(id).at(), to, z, 0);
                if !blocked {
                    self.hit_by_animal(target, id, false, cx);
                }
                self.m(target).behavior.block_movement = false;
                let t = self.a(target);
                if !blocked && t.is_animal_attacking() && t.atk_target == Some(Who::Animal(id)) {
                    self.hit_by_animal(id, target, false, cx);
                }
                self.part_after_fight(id, target, cx);
            }
            Some(Who::Player(player)) => {
                let a = self.a(id);
                let p = cx.ground.person(Who::Player(player));
                let hits = p.is_some_and(|p| {
                    !p.in_vehicle
                        && distance_to((p.x, p.y), a.at()) <= a.animal.adef.attack_dist as f32 + 0.5
                        && !p.invisible
                        && !p.ghost
                        && !cx.ground.line_collides(
                            a.at(),
                            (p.x, p.y),
                            crate::zombie::core::math::pz_math::fastfloor(p.z),
                            0,
                        )
                });
                if !hits {
                    self.m(id).atk_target = None;
                    return Ok(());
                }
                let damage = a.animal.calc_damage();
                self.effects.push(Effect::HitPlayer {
                    player,
                    animal: id,
                    damage,
                });
            }
            _ => {}
        }
        let a = self.m(id);
        a.behavior.block_movement = false;
        a.atk_target = None;
        Ok(())
    }
}
