//! A zombie eating in the single-player game: `IsoZombie.setEatBodyTarget`/`updateEatBodyTarget` (the
//! `bEatBodyTarget` variable runs it when a transition reads it), `updateSearchForCorpse` and
//! `zombie.ai.states.ZombieEatBodyState`.
//!
//! The giblets the eating throws are made (their draws) and never updated, the floor splats are not kept (their
//! draws) and the blood the zombie gets on its `HumanVisual` is not kept (`OutfitRNG` draws).
use std::cell::Cell;

use super::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use super::iso_zombie_kill::make_giblets;
use super::iso_zombie_sp::{SpRead, Sq};
use crate::java::Random;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
use crate::zombie::iso::floor_blood::Spill;
use crate::zombie::iso::vector2::Vector2;

/// `IsoZombie.eatBodyTarget`: the player, or one of the scenario's corpses (`SinglePlayerWorld.bodies`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EatTarget {
    Player,
    Body(usize),
}

/// An `IsoDeadBody` a zombie may eat, on its square.
#[derive(Clone, Debug)]
pub struct EatableBody {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// `isZombie()`: the search for a corpse passes a zombie's by
    pub zombie: bool,
    /// the other zombies in its `getEatingZombies()`
    pub others: i32,
    /// `getStaticMovingObjectIndex() == -1`: it is on no square any more
    pub gone: bool,
}

/// The eating fields. The `bEatBodyTarget` variable changes them while the action context reads it, so they are a
/// `Cell`; the `eatSpeed` draws such a change makes are noted and made right after the transitions are done (nothing
/// draws in between).
#[derive(Clone, Copy, Debug)]
pub struct EatFields {
    pub target: Option<EatTarget>,
    pub speed: f32,
    pub body_to_eat: Option<usize>,
    /// the target whose `eatingZombies` holds this zombie
    pub listed: Option<EatTarget>,
    /// ZombieEatBodyState's `BODY` parameter
    pub state_body: Option<usize>,
    pending_draws: u32,
    /// the pending draw (1-based) whose value is the new `eatSpeed`
    pending_speed: u32,
}

impl Default for EatFields {
    fn default() -> Self {
        EatFields {
            target: None,
            speed: 1.0,
            body_to_eat: None,
            listed: None,
            state_body: None,
            pending_draws: 0,
            pending_speed: 0,
        }
    }
}

/// `Rand.Next(0.64F, 0.96F)`, the `eatSpeed` argument of the two-argument `setEatBodyTarget`.
const EAT_SPEED: (f32, f32) = (0.64, 0.96);

/// RandInterface.AdjustForFramerate off a server: `(int)(chance * (getLockFPS() / 30.0F))`, the lock 60.
fn adjust_for_framerate(chance: i32) -> i32 {
    (chance as f32 * (60.0f32 / 30.0f32)) as i32
}

/// zombie.characters.IsoZombie.setEatBodyTarget(target, force, eatSpeed) on the fields: whether the speed was taken.
fn assign(
    cell: &Cell<EatFields>,
    rd: Option<&SpRead>,
    target: Option<EatTarget>,
    force: bool,
) -> bool {
    let mut e = cell.get();
    if target == e.target {
        return false;
    }
    // `target.getEatingZombies().size() < 3`
    let room = match target {
        Some(EatTarget::Body(i)) => rd.is_none_or(|rd| {
            rd.world.bodies.get(i).map_or(0, |b| b.others) + i32::from(e.listed == target) < 3
        }),
        _ => true,
    };
    if !(force || target.is_none() || room) {
        return false;
    }
    if e.target.is_some() && e.listed == e.target {
        e.listed = None;
    }
    e.target = target;
    let taken = target.is_some();
    if taken {
        e.listed = target;
    }
    cell.set(e);
    taken
}

impl IsoZombie {
    /// A story's `setEatBodyTarget(body, true)`.
    pub fn eat_body(&mut self, rand: &mut RandAbstract<Random>, body: usize) {
        self.set_eat_body_target(rand, Some(EatTarget::Body(body)), true);
    }

    /// The corpse whose `getEatingZombies()` has this zombie
    pub fn eaten_body(&self) -> Option<usize> {
        match self.sp.eat.get().listed {
            Some(EatTarget::Body(i)) => Some(i),
            _ => None,
        }
    }

    /// Every corpse this zombie still points at
    pub fn known_bodies(&self) -> impl Iterator<Item = usize> {
        let e = self.sp.eat.get();
        let of = |t: Option<EatTarget>| match t {
            Some(EatTarget::Body(i)) => Some(i),
            _ => None,
        };
        [of(e.target), of(e.listed), e.body_to_eat, e.state_body]
            .into_iter()
            .flatten()
    }

    /// zombie.characters.IsoZombie.setEatBodyTarget(target, force): the speed is drawn whatever happens. Only the
    /// forced and the clearing calls come here (the one with a corpse and no force is the variable's).
    pub(crate) fn set_eat_body_target(
        &mut self,
        rand: &mut RandAbstract<Random>,
        target: Option<EatTarget>,
        force: bool,
    ) {
        let speed = rand.next_float(EAT_SPEED.0, EAT_SPEED.1);
        if assign(&self.sp.eat, None, target, force) {
            let mut e = self.sp.eat.get();
            e.speed = speed;
            self.sp.eat.set(e);
        }
    }

    /// The same call made while a variable is read: the draw waits for `finish_eat_draws`.
    fn set_eat_body_target_reading(&self, rd: &SpRead, target: Option<EatTarget>) {
        let taken = assign(&self.sp.eat, Some(rd), target, false);
        let mut e = self.sp.eat.get();
        e.pending_draws += 1;
        if taken {
            e.pending_speed = e.pending_draws;
        }
        self.sp.eat.set(e);
    }

    /// Makes the draws the variable's changes of the eat target left.
    pub(crate) fn finish_eat_draws(&mut self, rand: &mut RandAbstract<Random>) {
        let mut e = self.sp.eat.get();
        for n in 1..=e.pending_draws {
            let speed = rand.next_float(EAT_SPEED.0, EAT_SPEED.1);
            if n == e.pending_speed {
                e.speed = speed;
            }
        }
        e.pending_draws = 0;
        e.pending_speed = 0;
        self.sp.eat.set(e);
    }

    /// Where the player or a corpse stands.
    fn eat_position(rd: &SpRead, target: EatTarget) -> Option<(f32, f32, f32)> {
        match target {
            EatTarget::Player => Some((rd.world.player.x, rd.world.player.y, rd.world.player.z)),
            EatTarget::Body(i) => rd.world.bodies.get(i).map(|b| (b.x, b.y, b.z)),
        }
    }

    /// IsoMovingObject.DistToSquared
    fn dist_sq(&self, x: f32, y: f32) -> f32 {
        let (dx, dy) = (self.character.moving.x - x, self.character.moving.y - y);
        dx * dx + dy * dy
    }

    /// zombie.characters.IsoZombie.updateEatBodyTarget. The player is never reanimated, on the floor or reacting to a hit.
    pub(crate) fn update_eat_body_target(&self, rd: &SpRead) {
        let e = self.sp.eat.get();
        if let Some(body) = e.body_to_eat {
            if let Some((x, y, z)) = Self::eat_position(rd, EatTarget::Body(body)) {
                if self.current_state == Some(ZombieState::Idle)
                    && self.dist_sq(x, y) <= 1.0
                    && pz_math::fastfloor(self.character.moving.z) == pz_math::fastfloor(z)
                {
                    self.set_eat_body_target_reading(rd, Some(EatTarget::Body(body)));
                    let mut e = self.sp.eat.get();
                    e.body_to_eat = None;
                    self.sp.eat.set(e);
                }
            }
        }
        if self.sp.eat.get().target.is_none() {
            return;
        }
        if let Some(EatTarget::Body(i)) = self.sp.eat.get().target {
            if rd.world.bodies.get(i).is_some_and(|b| b.gone) {
                self.set_eat_body_target_reading(rd, None);
            }
        }
        // `target != null && !target.isOnFloor() && target != eatBodyTarget`
        if self.sp.target && self.sp.eat.get().target != Some(EatTarget::Player) {
            self.set_eat_body_target_reading(rd, None);
        }
        if self.sp.eat.get().target == Some(EatTarget::Player) && !rd.world.player.dead.get() {
            self.set_eat_body_target_reading(rd, None);
        }
        if self.current_state != Some(ZombieState::EatBody) {
            if let Some(t) = self.sp.eat.get().target {
                if Self::eat_position(rd, t).is_some_and(|(x, y, _)| self.dist_sq(x, y) > 1.0) {
                    self.set_eat_body_target_reading(rd, None);
                }
            }
        }
        if let Some(t) = self.sp.eat.get().target {
            let there = Self::eat_position(rd, t)
                .and_then(|(x, y, z)| Self::sp_square(rd.squares, x, y, z));
            let current = self
                .sp
                .current
                .and_then(|(x, y, z)| rd.squares.get_grid_square(x, y, z));
            if let (Some(there), Some(current)) = (there, current) {
                if current.is_something_to(there, &Sq(rd.squares)) {
                    self.set_eat_body_target_reading(rd, None);
                }
            }
        }
    }

    /// zombie.characters.IsoZombie.updateSearchForCorpse: without a target and nothing to eat the timer counts down;
    /// at its end one of the corpses within ten squares the zombie can walk straight to is picked, and an idle zombie
    /// walks to it.
    pub(crate) fn update_search_for_corpse_sp(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        thirty: f32,
    ) -> Result<(), String> {
        let mut e = self.sp.eat.get();
        if self.crawling || self.sp.target || e.target.is_some() {
            self.check_for_corpse_timer = 10000.0;
            e.body_to_eat = None;
            self.sp.eat.set(e);
            return Ok(());
        }
        if let Some(i) = e.body_to_eat {
            let count = rd.world.bodies.get(i).map_or(0, |b| b.others)
                + i32::from(e.listed == Some(EatTarget::Body(i)));
            if rd.world.bodies.get(i).is_some_and(|b| b.gone)
                || e.listed != Some(EatTarget::Body(i)) && count >= 3
            {
                e.body_to_eat = None;
            }
        }
        let (mx, my, mz) = {
            let m = &self.character.moving;
            (m.x, m.y, m.z)
        };
        if e.body_to_eat.is_none() {
            self.check_for_corpse_timer -= thirty;
            if self.check_for_corpse_timer <= 0.0 {
                self.check_for_corpse_timer = 10000.0;
                let mut found = Vec::new();
                for x in -10..10 {
                    for y in -10..10 {
                        let square = (
                            pz_math::fastfloor(mx + x as f32),
                            pz_math::fastfloor(my + y as f32),
                            pz_math::fastfloor(mz),
                        );
                        if rd
                            .squares
                            .get_grid_square(square.0, square.1, square.2)
                            .is_none()
                        {
                            continue;
                        }
                        // getDeadBody(): the square's first corpse
                        let Some((i, b)) = rd.world.bodies.iter().enumerate().find(|(_, b)| {
                            !b.gone
                                && (
                                    pz_math::fastfloor(b.x),
                                    pz_math::fastfloor(b.y),
                                    pz_math::fastfloor(b.z),
                                ) == square
                        }) else {
                            continue;
                        };
                        let count = b.others + i32::from(e.listed == Some(EatTarget::Body(i)));
                        if !b.zombie
                            && count < 3
                            && !crate::zombie::pathfind::line_clear_collide_main::is_not_clear_old(
                                rd.squares,
                                &rd.world.alias,
                                mx,
                                my,
                                b.x,
                                b.y,
                                pz_math::fastfloor(mz),
                                // lineClearCollide(..., ignoreDoors = false, closeToWalls = true)
                                2,
                            )?
                        {
                            found.push(i);
                        }
                    }
                }
                if !found.is_empty() {
                    let pick = world.rand.next(found.len() as i32) as usize;
                    e.body_to_eat = Some(found[pick]);
                }
            }
        }
        self.sp.eat.set(e);
        let Some(body) = e.body_to_eat else {
            return Ok(());
        };
        let Some((x, y, z)) = Self::eat_position(rd, EatTarget::Body(body)) else {
            return Ok(());
        };
        if self.current_state == Some(ZombieState::Idle) && self.dist_sq(x, y) > 1.0 {
            let mut v = Vector2::new(mx - x, my - y);
            v.set_length(0.5);
            // IsoZombie.pathToLocationF: `allowRepathDelay` only holds a zombie in PathFindState or WalkTowardState
            self.path
                .path_to_location_f((mx, my, mz), x + v.x, y + v.y, z);
            self.path_to_aux(x + v.x, y + v.y, z, rd)?;
        }
        Ok(())
    }

    /// zombie.ai.states.ZombieEatBodyState.enter
    pub(crate) fn eat_body_enter(&mut self, world: &mut ZombieWorld) -> Result<(), String> {
        self.character.moving.state_event_delay_timer = world.rand.next_float(1800.0, 3600.0);
        let on_knees = world.rand.next(3) != 0;
        self.sp_set_bool("onknees", on_knees)?;
        let mut e = self.sp.eat.get();
        if let Some(EatTarget::Body(i)) = e.target {
            // `!isEatingOther(body)`
            if e.listed != e.target {
                e.state_body = Some(i);
                e.listed = e.target;
                self.sp.eat.set(e);
            }
        }
        Ok(())
    }

    /// zombie.ai.states.ZombieEatBodyState.execute
    pub(crate) fn eat_body_execute(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let target = self.sp.eat.get().target;
        if self.character.moving.state_event_delay_timer <= 0.0 {
            self.set_eat_body_target(&mut world.rand, None, false);
        } else if !rd.world.sound_disabled && world.rand.next(adjust_for_framerate(15)) == 0 {
            self.sp.notes.state = crate::zombie::audio::zombie_sounds::ZombieState::Eating;
        }
        self.time_since_seen_flesh = 0.0;
        // faceThisObject: a corpse is not among its square's objects (`getObjectIndex() == -1`), nothing happens
        if target == Some(EatTarget::Player) {
            self.face_this_object_player(rd)?;
        }
        if world.rand.next(adjust_for_framerate(450)) == 0 {
            let m = &self.character.moving;
            let x = m.x + world.rand.next_float(-0.5, 0.5);
            let y = m.y + world.rand.next_float(-0.5, 0.5);
            let kind = world.rand.next(8);
            world.floor_blood.push(Spill {
                at: [x, y, m.z],
                kind,
            });
            // a giblet of type B or A
            world.rand.next(6);
            let at = [m.x, m.y, m.z + 0.3];
            let vx = world.rand.next_float(-0.2, 0.2) * 1.5;
            let vy = world.rand.next_float(-0.2, 0.2) * 1.5;
            make_giblets(world, at, [vx, vy]);
            if world.rand.next(4) == 0 {
                self.add_blood(
                    &mut world.outfit_rng,
                    rd.world.clothing_degradation,
                    None,
                    true,
                    false,
                    false,
                );
            }
        }
        Ok(())
    }

    /// zombie.ai.states.ZombieEatBodyState.exit
    pub(crate) fn eat_body_exit(&mut self) {
        use crate::zombie::audio::zombie_sounds::ZombieState as Voice;
        if self.sp.notes.state == Voice::Eating {
            self.sp.notes.state = Voice::Idle;
        }
        let mut e = self.sp.eat.get();
        if e.state_body.is_some() && e.listed == e.state_body.map(EatTarget::Body) {
            e.listed = None;
            self.sp.eat.set(e);
        }
    }

    /// IsoGameCharacter.addBlood(part, scratched, bitten, allLayers) of a zombie that wears and holds nothing (the
    /// zombies of this port are made bare): `nbr` splashes (1; 20 bitten; 5 scratched; 8 more for a zombie), each on the
    /// given part or on a drawn one, through `BloodClothingType.addBlood`: the intensity draw of the sandbox's
    /// `ClothingDegradation`, 0.05 on the `HumanVisual`'s part and, for `allLayers`, `OutfitRNG.NextBool` of what is
    /// left to fill (the loop over the worn items is empty).
    pub fn add_blood(
        &mut self,
        outfit: &mut OutfitRng,
        clothing_degradation: i32,
        part: Option<usize>,
        scratched: bool,
        bitten: bool,
        all_layers: bool,
    ) {
        let mut nbr = 1;
        if bitten {
            nbr = 20;
        }
        if scratched {
            nbr = 5;
        }
        nbr += 8;
        for _ in 0..nbr {
            let p = match part {
                Some(p) => p,
                // BloodBodyPartType.MAX is 18; the part is drawn again for every splash
                None => outfit.next_range(0, 18) as usize,
            };
            match clothing_degradation {
                2 => {
                    outfit.next_float(0.001, 0.01);
                }
                3 => {
                    outfit.next_float(0.05, 0.1);
                }
                4 => {
                    outfit.next_float(0.01, 0.05);
                }
                _ => {}
            }
            let visual = &mut self.character.human_visual;
            let current = visual.get_blood(p);
            visual.set_blood(p, current + 0.05f32);
            if all_layers {
                let now = visual.get_blood(p);
                if outfit.next_bool(((now * 100.0f32) as i32 - 100).abs()) {
                    continue;
                }
            }
        }
    }
}
