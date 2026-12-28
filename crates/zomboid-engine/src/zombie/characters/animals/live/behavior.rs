//! zombie.characters.animals.behavior.BaseAnimalBehavior: what an animal wants to do next, how it gets there, and whom
//! it flees from. The methods are on [`LiveAnimals`], with the animal (`parent`) by key.
use super::ground::{Cx, Effect, ItemKey, ItemKind, Key, Person, Square, Who};
use super::states::AnimalState;
use super::{centre, distance_manhatten, distance_to, square_dist, LiveAnimals};
use crate::java;
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::vector2::Vector2;

/// zombie.characters.animals.behavior.BehaviorAction
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BehaviorAction {
    EatTrough,
    EatGround,
    DrinkGround,
    EatMom,
    Drink,
    Fertilize,
    EnterHutch,
    FightAnimal,
    DrinkFromRiver,
    DrinkFromPuddle,
    EatGrass,
}

/// `behaviorObject`: what the action is done to
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BehaviorObject {
    Trough(Square),
    Item(ItemKey),
    Character(Who),
    Hutch(Square),
    Square(Square),
}

impl BehaviorObject {
    pub fn trough(self) -> Option<Square> {
        match self {
            BehaviorObject::Trough(sq) => Some(sq),
            _ => None,
        }
    }
}

/// The fields of BaseAnimalBehavior
#[derive(Clone, Debug, PartialEq)]
pub struct BaseAnimalBehavior {
    pub wander_mul_mod: f32,
    pub block_movement: bool,
    go_to_mom_timer: f32,
    pub sit_in_time: i32,
    pub sit_out_time: i32,
    pub blocked_for: f32,
    pub attack_animal_timer: f32,
    follow_chr_timer: f32,
    pub last_alerted: f32,
    idle_anim_timer: f32,
    pub behavior_check_timer: f32,
    pub behavior_action: Option<BehaviorAction>,
    pub behavior_object: Option<BehaviorObject>,
    pub is_doing_behavior: bool,
    pub behavior_max_time: f32,
    pub behavior_failsafe: f32,
    pub hutch_path_timer: f32,
    pub enter_hutch_timer_after_destroy: f32,
    pub forced_outside_hutch: i64,
    timer_flee_again: f32,
    pub wild_and_hurt: bool,
    pub wild_drop_dead_timer: f32,
}

impl Default for BaseAnimalBehavior {
    fn default() -> Self {
        BaseAnimalBehavior {
            wander_mul_mod: 0.0,
            block_movement: false,
            go_to_mom_timer: 0.0,
            sit_in_time: 0,
            sit_out_time: 0,
            blocked_for: 0.0,
            attack_animal_timer: 0.0,
            follow_chr_timer: 0.0,
            last_alerted: 0.0,
            idle_anim_timer: 0.0,
            behavior_check_timer: 0.0,
            behavior_action: None,
            behavior_object: None,
            is_doing_behavior: false,
            behavior_max_time: 5000.0,
            behavior_failsafe: 0.0,
            hutch_path_timer: -1.0,
            enter_hutch_timer_after_destroy: 0.0,
            forced_outside_hutch: 0,
            timer_flee_again: 0.0,
            wild_and_hurt: false,
            wild_drop_dead_timer: 0.0,
        }
    }
}

impl BaseAnimalBehavior {
    /// The object of the action left the game: there is no reference here to keep it alive
    pub(super) fn forget(&mut self, gone: &[Key]) {
        if let Some(BehaviorObject::Character(Who::Animal(k))) = self.behavior_object {
            if gone.contains(&k) {
                self.behavior_object = None;
                self.behavior_action = None;
                self.is_doing_behavior = false;
            }
        }
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.setHourBeforeLeavingHutch
    pub fn set_hour_before_leaving_hutch(&mut self, hours: i32, calendar_millis: i64) {
        self.forced_outside_hutch = calendar_millis + 3_600_000 * i64::from(hours) + 1;
    }

    /// `timer = max(0, timer - multiplier)` as the original writes it
    fn count_down(timer: &mut f32, mult: f32) {
        *timer -= mult;
        if *timer < 0.0 {
            *timer = 0.0;
        }
    }
}

impl LiveAnimals {
    /// zombie.characters.animals.behavior.BaseAnimalBehavior.setDoingBehavior
    pub fn set_doing_behavior(&mut self, id: Key, doing: bool) {
        let a = self.m(id);
        a.behavior.is_doing_behavior = doing && a.vehicle.is_none();
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.setBlockMovement
    pub fn set_block_movement(&mut self, id: Key, block: bool, cx: &mut Cx) {
        if block {
            self.stop_all_movement_now(id, cx);
        } else {
            self.m(id).behavior.blocked_for = 0.0;
        }
        self.m(id).behavior.block_movement = block;
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.pickRandomWanderInterval
    pub fn pick_random_wander_interval(&mut self, id: Key, cx: &mut Cx) -> f32 {
        let a = self.a(id);
        let modifier = a.behavior.wander_mul_mod;
        (a.animal).pick_random_wander_interval(&cx.tick.env, modifier, cx.rand)
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.wanderIdle
    pub fn wander_idle(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        let mult = cx.mult();
        let a = self.m(id);
        if a.behavior.block_movement {
            a.behavior.blocked_for += mult;
            if a.behavior.blocked_for >= 8000.0 {
                a.behavior.block_movement = false;
                a.behavior.blocked_for = 0.0;
            }
        }
        if a.behavior.is_doing_behavior
            || a.behavior.block_movement
            || a.alerted
            || a.animal.data.going_to_mom
            || a.is_animal_eating()
            || a.is_animal_moving()
            || a.last_sound.is_some()
            || a.walk_to_char_luring
            || a.drink_from_trough.is_some()
            || a.eat_from_trough.is_some()
            || a.eat_from_ground.is_some()
        {
            return Ok(());
        }
        let Some(current) = a.current else {
            return Ok(());
        };
        if a.on_fire && !a.is_animal_moving() {
            a.set_running(true);
            let x = cx.rand.next_range(current.0 - 10, current.0 + 10);
            let y = cx.rand.next_range(current.1 - 10, current.1 + 10);
            self.path_to_location(id, (x, y, current.2), cx);
            return Ok(());
        }
        if a.animal.state_event_delay_timer < -1000.0 && a.is_animal_moving() {
            a.animal.state_event_delay_timer = 0.0;
            self.stop_all_movement_now(id, cx);
        }
        if self.a(id).animal.adef.sit_randomly {
            self.check_sit(id, cx);
        }
        let adef = self.a(id).animal.adef.clone();
        if self.a(id).is_animal_sitting() {
            if cx.rand.next_bool(adef.idle_emote_chance)
                && self.a(id).vars.string("sittingAnim").is_empty()
                && adef.sitting_type_nbr > 0
            {
                let n = cx.rand.next_range(1, adef.sitting_type_nbr + 1);
                self.m(id).set_str("sittingAnim", &format!("sit{n}"));
            }
            return Ok(());
        }
        let mother = (self.a(id).mother).and_then(|m| self.get(m)?.current);
        if let Some(mom) = mother.filter(|sq| self.can_go_there(id, *sq, cx)) {
            let a = self.m(id);
            if a.behavior.go_to_mom_timer > 0.0 {
                a.behavior.go_to_mom_timer -= mult;
            } else {
                let dist = square_dist(current, mom);
                if dist >= 6.0 && a.state == AnimalState::Idle {
                    a.set_running(true);
                    a.behavior.go_to_mom_timer = 300.0;
                    self.path_to_location(id, mom, cx);
                    return Ok(());
                }
            }
        }
        let a = self.m(id);
        if a.behavior.idle_anim_timer > 0.0 {
            BaseAnimalBehavior::count_down(&mut a.behavior.idle_anim_timer, mult);
        }
        if cx.rand.next_bool(adef.idle_emote_chance)
            && a.vars.string("idleAction").is_empty()
            && a.behavior.idle_anim_timer == 0.0
        {
            if a.animal.stress_level < 10.0 && adef.happy_anim > 0 && cx.rand.next_bool(3) {
                let n = cx.rand.next_range(1, adef.happy_anim + 1);
                a.set_str("idleAction", &format!("happy{n}"));
            } else if adef.idle_type_nbr > 0 {
                let n = cx.rand.next_range(1, adef.idle_type_nbr + 1);
                a.set_str("idleAction", &format!("idle{n}"));
            }
            a.behavior.idle_anim_timer = 1500.0;
        }
        if a.moving_to_food.is_some() {
            let interval = self.pick_random_wander_interval(id, cx);
            self.m(id).animal.state_event_delay_timer = interval;
        }
        if self.a(id).animal.state_event_delay_timer > 0.0 {
            return Ok(());
        }
        self.check_behavior(id, cx)?;
        let mother = (self.a(id).mother).and_then(|m| self.get(m)?.current);
        let a = self.m(id);
        a.set_running(false);
        let mut reference = (a.animal.x as i32, a.animal.y as i32);
        if let Some(player) = a.attached_player {
            let p = cx.ground.person(Who::Player(player));
            let p = p.ok_or("IsoAnimal.wanderIdle: the attached player is gone")?;
            reference = (pz_math::fastfloor(p.x), pz_math::fastfloor(p.y));
        } else if let Some(tree) = a.animal.data.attached_tree {
            reference = tree;
        } else if let Some(mom) = mother {
            reference = (mom.0, mom.1);
        }
        let interval = self.pick_random_wander_interval(id, cx);
        let a = self.m(id);
        a.animal.state_event_delay_timer = interval;
        if a.hunger() > 0.3 {
            a.animal.state_event_delay_timer = 200.0;
        }
        // eating beside it may have taken the animal off its square (a hutch)
        let z = a.current.map_or(current.2, |sq| sq.2);
        let mut x = reference.0 + cx.rand.next(16) - 8;
        let mut y = reference.1 + cx.rand.next(16) - 8;
        if a.d_zone.is_some() && a.hunger() < 0.9 && a.thirst() < 0.9 {
            let connected = a.connected_d_zone.clone();
            let mut zone = self.zone_at((x, y, z));
            let mut tries = 0;
            while zone.is_none() && tries < 100 {
                x = reference.0 + cx.rand.next(16) - 8;
                y = reference.1 + cx.rand.next(16) - 8;
                zone = self.zone_at((x, y, z));
                tries += 1;
            }
            if cx.tick.env.raining && f64::from(cx.tick.rain_intensity) > 0.05 {
                let mut roofed = Vec::new();
                for z in connected {
                    if self.zone(z).is_some_and(|d| !d.roof_areas.is_empty())
                        && !roofed.contains(&z)
                    {
                        roofed.push(z);
                    }
                }
                if !roofed.is_empty() {
                    let i = cx.rand.next_range(0, roofed.len() as i32) as usize;
                    if let Some(zone) = self.zone(roofed[i]) {
                        let areas = &zone.roof_areas;
                        let at = areas[cx.rand.next_range(0, areas.len() as i32) as usize];
                        (x, y) = (at.0, at.1);
                    }
                }
            }
        }
        let zi = self.a(id).tile().2;
        if cx.ground.loaded((x, y, zi)) && cx.ground.is_free((x, y, zi), true) {
            if adef.periodic_run && cx.rand.next_bool(5) {
                self.m(id).set_running(true);
            }
            self.path_to_location(id, (x, y, zi), cx);
        }
        Ok(())
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.walkedOnSpot
    pub fn walked_on_spot(&mut self, id: Key) {
        let a = self.m(id);
        a.moving = false;
        a.reset_path();
        a.animal.state_event_delay_timer = 200.0;
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.goAttack
    pub fn go_attack(&mut self, id: Key, opponent: Option<Who>, cx: &mut Cx) {
        let a = self.a(id);
        if a.behavior.block_movement
            || a.behavior.behavior_action == Some(BehaviorAction::FightAnimal)
        {
            return;
        }
        let target = opponent.and_then(|w| Some((w, self.person(w, cx)?)));
        let fit = target.filter(|(_, p)| !p.dead && p.square.is_some() && p.exists);
        let Some((who, _)) = fit.filter(|(_, p)| !p.in_vehicle) else {
            let a = self.m(id);
            a.fighting_opponent = None;
            a.behavior.attack_animal_timer = 0.0;
            return;
        };
        let a = self.m(id);
        a.behavior.behavior_action = Some(BehaviorAction::FightAnimal);
        a.behavior.behavior_object = Some(BehaviorObject::Character(who));
        self.set_doing_behavior(id, true);
        self.stop_all_movement_now(id, cx);
        self.path_to_character(id, who, cx);
        if let Who::Animal(other) = who {
            let o = self.m(other);
            o.fighting_opponent = Some(Who::Animal(id));
            o.behavior.block_movement = true;
        }
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.checkSit
    pub fn check_sit(&mut self, id: Key, cx: &mut Cx) {
        let raining = cx.tick.env.raining;
        let seconds = cx.tick.env.calendar_millis / 1000;
        let a = self.m(id);
        let stand = |a: &mut super::LiveAnimal| {
            a.vars.clear("idleAction");
            a.behavior.sit_in_time = 0;
            a.behavior.sit_out_time = 0;
        };
        if a.hunger() > 0.2 || a.attached_player.is_some() {
            stand(a);
        }
        let Some(sq) = a.current else {
            return;
        };
        let roof = cx.ground.have_roof(sq);
        if raining && cx.tick.rain_intensity > 0.05 && !roof {
            stand(a);
        }
        if a.hunger() > 0.3 || a.attached_player.is_some() || raining && !roof {
            return;
        }
        let b = &mut a.behavior;
        if b.sit_in_time == 0 && b.sit_out_time == 0 {
            b.sit_in_time = (seconds as i32).wrapping_add(cx.rand.next_range(10800, 25200));
            b.sit_out_time = b.sit_in_time.wrapping_add(cx.rand.next_range(3600, 7200));
        }
        if a.behavior.sit_in_time > 0 && seconds > i64::from(a.behavior.sit_in_time) {
            a.set_str("idleAction", "sit");
            a.behavior.sit_in_time = 0;
        }
        if a.behavior.sit_out_time > 0 && seconds > i64::from(a.behavior.sit_out_time) {
            a.vars.clear("idleAction");
            a.behavior.sit_out_time = 0;
        }
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.update
    pub fn update_behavior(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        let mult = cx.mult();
        self.flee_from_attacker(id, cx)?;
        self.flee_from_chr(id, cx)?;
        self.follow_chr(id, cx);
        let b = &mut self.m(id).behavior;
        if b.attack_animal_timer > 0.0 {
            BaseAnimalBehavior::count_down(&mut b.attack_animal_timer, mult);
        }
        self.update_acceptance(id, cx);
        self.update_going_to_hutch(id, cx);
        let a = self.m(id);
        if a.behavior.behavior_check_timer > 150.0 && (a.hunger() > 0.5 || a.thirst() > 0.5) {
            a.behavior.behavior_check_timer = 150.0;
        }
        if a.behavior.behavior_check_timer > 0.0 {
            BaseAnimalBehavior::count_down(&mut a.behavior.behavior_check_timer, mult);
        } else {
            a.behavior.behavior_check_timer = 500.0;
            self.check_behavior(id, cx)?;
        }
        let b = &mut self.m(id).behavior;
        if b.is_doing_behavior {
            b.behavior_failsafe += mult;
            if b.behavior_failsafe > b.behavior_max_time {
                b.behavior_failsafe = 0.0;
                b.is_doing_behavior = false;
                b.behavior_action = None;
                b.behavior_object = None;
            }
        }
        Ok(())
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.updateGoingToHutch
    fn update_going_to_hutch(&mut self, id: Key, cx: &mut Cx) {
        let b = &mut self.m(id).behavior;
        if !b.is_doing_behavior || b.behavior_action != Some(BehaviorAction::EnterHutch) {
            return;
        }
        let Some(BehaviorObject::Hutch(sq)) = b.behavior_object else {
            return;
        };
        if b.hutch_path_timer > -1.0 {
            b.hutch_path_timer -= cx.mult();
            if b.hutch_path_timer <= 0.0 {
                self.stop_all_movement_now(id, cx);
                if let Some(h) = self.hutches.get(&sq) {
                    let to = (sq.0 + h.def.enter_spot.0, sq.1 + h.def.enter_spot.1, sq.2);
                    self.path_to_location(id, to, cx);
                }
                self.m(id).behavior.hutch_path_timer = -1.0;
            }
        }
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.doBehaviorAction
    pub fn do_behavior_action(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        if self.a(id).behavior.is_doing_behavior {
            self.set_doing_behavior(id, false);
            let Some(action) = self.a(id).behavior.behavior_action else {
                return Ok(());
            };
            let object = self.a(id).behavior.behavior_object;
            match (action, object) {
                (BehaviorAction::EatTrough, Some(BehaviorObject::Trough(sq))) => {
                    if self.start_eating(id, Some(sq), cx) {
                        self.m(id).eat_from_trough = Some(sq);
                    } else {
                        self.m(id).ignored_trough.push(sq);
                    }
                }
                (BehaviorAction::Drink, Some(BehaviorObject::Trough(sq))) => {
                    if self.start_eating(id, Some(sq), cx) {
                        self.m(id).drink_from_trough = Some(sq);
                    } else {
                        self.m(id).ignored_trough.push(sq);
                    }
                }
                (
                    BehaviorAction::EatGround | BehaviorAction::DrinkGround,
                    Some(BehaviorObject::Item(item)),
                ) => {
                    let sq = cx.ground.item(item, None).and_then(|f| f.square);
                    if self.start_eating(id, sq, cx) {
                        self.m(id).eat_from_ground = Some(item);
                    }
                }
                (BehaviorAction::EatMom, _) => self.eat_from_mom(id)?,
                (
                    BehaviorAction::Fertilize,
                    Some(BehaviorObject::Character(Who::Animal(female))),
                ) => self.fertilize_female(id, female, cx)?,
                (BehaviorAction::EnterHutch, Some(BehaviorObject::Hutch(sq))) => {
                    self.enter_hutch(id, sq, cx)?;
                }
                (BehaviorAction::FightAnimal, _) => self.fight_animal(id, cx),
                (BehaviorAction::DrinkFromRiver, Some(BehaviorObject::Square(sq))) => {
                    if self.start_eating(id, Some(sq), cx) {
                        self.m(id).drink_from_river = Some(sq);
                    }
                }
                (BehaviorAction::DrinkFromPuddle, Some(BehaviorObject::Square(sq))) => {
                    if self.start_eating(id, Some(sq), cx) {
                        self.m(id).drink_from_puddle = Some(sq);
                    }
                }
                (BehaviorAction::EatGrass, _) => {
                    self.stop_all_movement_now(id, cx);
                    self.start_eating(id, None, cx);
                    let a = self.m(id);
                    a.behavior.wander_mul_mod = 0.0;
                    a.animal.data.eating_grass = true;
                }
                (action, object) => {
                    return Err(format!(
                        "java.lang.ClassCastException: {action:?} of {object:?}"
                    ))
                }
            }
            self.reset_behavior_action(id);
        }
        self.m(id).behavior.timer_flee_again = 0.0;
        Ok(())
    }

    /// The part eatFromTrough, drinkFromTrough, eatFromGround, drinkFromGround, drinkFromRiver, drinkFromPuddle and
    /// eatGrass share: false when what it eats of is too far, else the animal bends down
    fn start_eating(&mut self, id: Key, from: Option<Square>, cx: &mut Cx) -> bool {
        let a = self.m(id);
        if let (Some(at), Some(from)) = (a.current, from) {
            if square_dist(at, from) > a.animal.adef.dist_to_eat {
                return false;
            }
        }
        a.set_str("idleAction", "eat");
        let kinds = a.animal.adef.eating_type_nbr;
        if kinds > 0 {
            let n = cx.rand.next_range(1, kinds + 1);
            a.set_str("eatingAnim", &format!("eat{n}"));
        }
        true
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.fightAnimal
    fn fight_animal(&mut self, id: Key, cx: &mut Cx) {
        let opponent = self.a(id).fighting_opponent;
        let target = opponent.and_then(|w| Some((w, self.person(w, cx)?)));
        if let Some((who, p)) = target.filter(|(_, p)| !p.dead && p.square.is_some() && p.exists) {
            if self.dist_to_proper(id, &p) <= self.a(id).animal.adef.attack_dist as f32 {
                self.stop_all_movement_now(id, cx);
                let a = self.m(id);
                a.face((p.x, p.y));
                a.atk_target = Some(who);
                a.behavior.attack_animal_timer = a.animal.adef.attack_timer as f32;
                if let Who::Animal(other) = who {
                    let o = self.m(other);
                    o.atk_target = Some(Who::Animal(id));
                    o.behavior.attack_animal_timer = o.animal.adef.attack_timer as f32;
                    o.behavior.block_movement = true;
                } else {
                    a.behavior.attack_animal_timer = 1500.0;
                }
            }
        }
        if let Some(Who::Animal(other)) = opponent {
            if let Some(o) = self.get_mut(other) {
                o.fighting_opponent = None;
            }
        }
        self.m(id).fighting_opponent = None;
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.enterHutch
    fn enter_hutch(&mut self, id: Key, sq: Square, cx: &mut Cx) -> Result<(), String> {
        let (Some(hutch), Some(at)) = (self.hutches.get(&sq), self.a(id).current) else {
            return Ok(());
        };
        if hutch.open
            && (hutch.animal_inside.len() as i32) < hutch.def.max_animals
            && square_dist(sq, at) < 2.0
            && self.add_animal_inside(sq, id, cx)?
        {
            if let Some(hutch) = self.hutches.get_mut(&sq) {
                hutch.animal_outside.retain(|k| *k != id);
            }
            self.remove_from_world(id);
        }
        Ok(())
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.resetBehaviorAction
    pub fn reset_behavior_action(&mut self, id: Key) {
        let a = self.m(id);
        a.turn_delta = a.animal.adef.turn_delta;
        a.behavior.behavior_action = None;
        a.behavior.behavior_object = None;
        a.fighting_opponent = None;
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.fertilize
    fn fertilize_female(&mut self, id: Key, female: Key, cx: &mut Cx) -> Result<(), String> {
        self.m(female).behavior.block_movement = false;
        let places = (self.a(female).current, self.a(id).current);
        if matches!(places, (Some(f), Some(p)) if square_dist(f, p) >= 3.0) {
            self.reset_behavior_action(id);
            Ok(())
        } else {
            self.fertilize(female, Some(id), false, cx)
        }
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.eatFromMom
    fn eat_from_mom(&mut self, id: Key) -> Result<(), String> {
        let mother = self.a(id).mother;
        let mother = mother.ok_or("java.lang.NullPointerException: IsoAnimal.mother")?;
        self.m(mother).behavior.block_movement = false;
        let at = self.a(mother).at();
        let a = self.m(id);
        a.face(at);
        a.set_str("idleAction", "eat");
        a.set_str("eatingAnim", "feed");
        Ok(())
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.checkBehavior
    pub fn check_behavior(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        if self.a(id).behavior.is_doing_behavior {
            return Ok(());
        }
        let a = self.m(id);
        if !a.behavior.block_movement {
            a.fighting_opponent = None;
        }
        // clearIdleAction
        if a.vars.string("idleAction").starts_with("idle") {
            a.vars.clear("idleAction");
        }
        if a.vehicle.is_some() {
            a.behavior.is_doing_behavior = false;
            a.lured_by = None;
            a.behavior.block_movement = false;
            a.vars.clear("idleAction");
        }
        if a.vehicle.is_none() && !a.exists()
            || a.lured_by.is_some()
            || a.behavior.block_movement
            || a.behavior.is_doing_behavior
            || !a.vars.string("idleAction").is_empty()
        {
            return Ok(());
        }
        let found = self.check_drink_behavior(id, cx)?
            || self.check_eat_behavior(id, cx)?
            || self.check_fertilize_female(id, cx)
            || self.call_to_hutch(id, None, false, cx)
            || self.check_attack_behavior(id, cx);
        if found && self.a(id).vehicle.is_none() {
            self.set_doing_behavior(id, true);
            self.m(id).turn_delta = 0.9;
        }
        Ok(())
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.checkAttackBehavior
    fn check_attack_behavior(&mut self, id: Key, cx: &mut Cx) -> bool {
        let a = self.a(id);
        if a.animal.female
            || a.animal.is_baby()
            || a.animal.adef.dont_attack_other_male
            || !a.can_do_action()
            || a.has_hit_reaction()
            || a.behavior.attack_animal_timer > 0.0
            || !a.animal.is_in_mating_season(&cx.tick.env)
            || a.animal.data.age < a.animal.get_min_age_for_baby()
        {
            return false;
        }
        let kind = a.animal.kind.clone().unwrap_or_default();
        for zone in a.connected_d_zone.clone() {
            for other in self.animals_connected(zone) {
                let o = self.a(other);
                if !o.animal.female
                    && other != id
                    && o.fighting_opponent.is_none()
                    && (o.animal.kind.as_deref())
                        .is_some_and(|k| java::equals_ignore_case(k, &kind))
                    && o.animal.data.age >= o.animal.get_min_age_for_baby()
                    && !o.behavior.is_doing_behavior
                    && !o.is_animal_eating()
                {
                    self.go_attack(id, Some(Who::Animal(other)), cx);
                    self.m(id).fighting_opponent = Some(Who::Animal(other));
                    return true;
                }
            }
        }
        false
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.callToHutch
    pub fn call_to_hutch(
        &mut self,
        id: Key,
        hutch: Option<Square>,
        force: bool,
        cx: &mut Cx,
    ) -> bool {
        let a = self.m(id);
        if a.behavior.enter_hutch_timer_after_destroy > 0.0 {
            BaseAnimalBehavior::count_down(
                &mut a.behavior.enter_hutch_timer_after_destroy,
                cx.mult(),
            );
            return false;
        }
        let adef = &a.animal.adef;
        let may = force
            || a.exists()
                && adef.enter_hutch_time != 0
                && adef.exit_hutch_time != 0
                && adef.hutches.is_some()
                && adef.is_inside_hutch_time(None, cx.tick.env.hour)
                && a.hutch.is_none();
        if !may {
            return false;
        }
        let Some(target) = hutch.or_else(|| self.get_region_hutch(id)) else {
            return false;
        };
        if force {
            (self.m(id).behavior).forced_outside_hutch = cx.tick.env.calendar_millis + 7_200_001;
        }
        if hutch.is_some() {
            return self.can_go_to_hutch(id, target, force, cx);
        }
        for zone in self.a(id).connected_d_zone.clone() {
            let hutchs = self.zone(zone).map(|z| z.hutchs.clone());
            for hutch in hutchs.unwrap_or_default() {
                if self.can_go_to_hutch(id, hutch, force, cx) {
                    return true;
                }
            }
        }
        false
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.canGoToHutch
    fn can_go_to_hutch(&mut self, id: Key, sq: Square, force: bool, cx: &mut Cx) -> bool {
        let Some(hutch) = self.hutches.get(&sq) else {
            return false;
        };
        if hutch.animal_inside.len() as i32 >= hutch.def.max_animals {
            return false;
        }
        if force && !hutch.open {
            self.toggle_hutch_door(sq);
            self.call_animals_to_hutch(sq, cx);
        }
        if !self.hutches[&sq].open {
            return false;
        }
        let a = self.m(id);
        if a.behavior.hutch_path_timer <= -1.0 {
            a.behavior.hutch_path_timer = if a.animal.is_baby() {
                cx.rand.next_float(10.0, 30.0)
            } else if a.animal.female {
                cx.rand.next_float(350.0, 500.0)
            } else {
                cx.rand.next_float(950.0, 1000.0)
            };
        }
        if force {
            a.behavior.hutch_path_timer = 1.0;
        }
        self.set_doing_behavior(id, true);
        let b = &mut self.m(id).behavior;
        b.behavior_action = Some(BehaviorAction::EnterHutch);
        b.behavior_object = Some(BehaviorObject::Hutch(sq));
        true
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.checkFertilizeFemale
    fn check_fertilize_female(&mut self, id: Key, cx: &mut Cx) -> bool {
        self.find_female_to_inseminate(id, None, cx);
        let females = &self.a(id).animal_to_inseminate;
        if females.is_empty() {
            return false;
        }
        let female = females[cx.rand.next_range(0, females.len() as i32) as usize];
        self.m(female).behavior.block_movement = true;
        self.stop_all_movement_now(female, cx);
        self.stop_all_movement_now(id, cx);
        let a = self.m(id);
        a.behavior.behavior_action = Some(BehaviorAction::Fertilize);
        a.behavior.behavior_object = Some(BehaviorObject::Character(Who::Animal(female)));
        if let Some(i) = a.animal_to_inseminate.iter().position(|k| *k == female) {
            a.animal_to_inseminate.remove(i);
        }
        self.path_to_character(id, Who::Animal(female), cx);
        true
    }

    /// The end every `try...` of the behaviour shares: go to the place when it is more than a tile away, else do it now
    /// (`anywhere`: also in a vehicle)
    fn reach(
        &mut self,
        id: Key,
        action: BehaviorAction,
        object: BehaviorObject,
        to: Option<Square>,
        anywhere: bool,
        cx: &mut Cx,
    ) -> Result<bool, String> {
        let b = &mut self.m(id).behavior;
        b.behavior_action = Some(action);
        b.behavior_object = Some(object);
        let far = match (to, self.a(id).current) {
            (Some(to), Some(at)) if square_dist(to, at) > 1.0 => Some(to),
            _ => None,
        };
        if let Some(to) = far {
            self.stop_all_movement_now(id, cx);
            match object {
                BehaviorObject::Trough(sq) => self.path_to_trough(id, sq, cx),
                _ => self.path_to_location(id, to, cx),
            }
        } else if anywhere || self.a(id).vehicle.is_none() {
            self.set_doing_behavior(id, true);
            self.do_behavior_action(id, cx)?;
        }
        Ok(true)
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.shuffleList and shuffleListSq
    fn shuffle_list(&mut self, list: &mut [Square]) {
        let n = list.len();
        self.shuffle.next_int();
        for i in 0..n {
            let change = i + self.shuffle.next_int_bound((n - i) as i32) as usize;
            list.swap(i, change);
        }
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.getNearestWaterSquare
    pub fn get_nearest_water_square(sq: Square, cx: &Cx) -> Option<Square> {
        for x in sq.0 - 1..sq.0 + 2 {
            for y in sq.1 - 1..sq.1 + 2 {
                if cx.ground.has_water((x, y, sq.2)) {
                    return Some((x, y, sq.2));
                }
            }
        }
        None
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.tryDrinkFromRiver
    fn try_drink_from_river(&mut self, id: Key, cx: &mut Cx) -> Result<bool, String> {
        let Some(zone) = self.a(id).d_zone else {
            return Ok(false);
        };
        let mut rivers = self.near_water_squares_connected(zone);
        if rivers.is_empty() {
            return Ok(false);
        }
        self.shuffle_list(&mut rivers);
        let near = rivers[0];
        let b = &mut self.m(id).behavior;
        b.behavior_action = Some(BehaviorAction::DrinkFromRiver);
        let Some(river) = Self::get_nearest_water_square(near, cx) else {
            return Ok(false);
        };
        b.behavior_object = Some(BehaviorObject::Square(river));
        let a = self.a(id);
        if a.current.is_some_and(|at| square_dist(near, at) <= 1.0) {
            if a.vehicle.is_none() {
                self.set_doing_behavior(id, true);
                self.do_behavior_action(id, cx)?;
            }
        } else {
            self.stop_all_movement_now(id, cx);
            self.path_to_location(id, near, cx);
        }
        Ok(true)
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.checkDrinkBehavior
    fn check_drink_behavior(&mut self, id: Key, cx: &mut Cx) -> Result<bool, String> {
        let a = self.a(id);
        if a.animal.is_baby()
            || a.thirst() < a.animal.adef.thirst_hunger_trigger
            || a.fighting_opponent.is_some()
        {
            return Ok(false);
        }
        if self.try_drink_from_river(id, cx)? || self.try_drink_from_puddle(id, cx)? {
            return Ok(true);
        }
        // tryDrinkFromGround
        for zone in self.a(id).connected_d_zone.clone() {
            let food = self.zone(zone).map(|z| z.food_on_ground.clone());
            for item in food.unwrap_or_default() {
                let Some(f) = cx.ground.item(item, None).filter(|f| f.pure_water) else {
                    continue;
                };
                let object = BehaviorObject::Item(item);
                return self.reach(id, BehaviorAction::DrinkGround, object, f.square, false, cx);
            }
        }
        // tryDrinkFromTrough
        for trough in self.get_random_trough_list(id) {
            // canDrinkFromTrough
            if !self.a(id).ignored_trough.contains(&trough) && cx.ground.trough_water(trough) > 0.0
            {
                let object = BehaviorObject::Trough(trough);
                return self.reach(id, BehaviorAction::Drink, object, Some(trough), false, cx);
            }
        }
        Ok(false)
    }

    /// The first square around the animal, itself first, that `want` accepts in one of its zones
    /// (tryAndGetPuddle, tryAndGetGrassFloor)
    fn search_around(
        &self,
        id: Key,
        radius: i32,
        cx: &Cx,
        want: impl Fn(&Cx, Square) -> bool,
    ) -> Option<Square> {
        let a = self.a(id);
        let at = a.current?;
        if want(cx, at) {
            return Some(at);
        }
        for x in at.0 - radius..=at.0 + radius {
            for y in at.1 - radius..=at.1 + radius {
                let sq = (x, y, at.2);
                // `getConnectedDZone().contains(null)` is false
                let in_zone =
                    (self.zone_at(sq)).is_some_and(|zone| a.connected_d_zone.contains(&zone));
                if in_zone && cx.ground.loaded(sq) && want(cx, sq) {
                    return Some(sq);
                }
            }
        }
        None
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.tryAndGetPuddle: a radius of 0 is the animal's own
    pub fn try_and_get_puddle(&self, id: Key, radius: i32, cx: &Cx) -> Option<Square> {
        let radius = if radius <= 0 {
            self.a(id).search_radius
        } else {
            radius
        };
        self.search_around(id, radius, cx, |cx, sq| cx.ground.has_puddle(sq))
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.tryAndGetGrassFloor
    pub fn try_and_get_grass_floor(&self, id: Key, cx: &Cx) -> Option<Square> {
        let radius = self.a(id).search_radius;
        self.search_around(id, radius, cx, |cx, sq| cx.ground.has_grass(sq))
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.tryDrinkFromPuddle
    fn try_drink_from_puddle(&mut self, id: Key, cx: &mut Cx) -> Result<bool, String> {
        if self.a(id).vehicle.is_some() || self.a(id).current.is_none() {
            return Ok(false);
        }
        let Some(sq) = self.try_and_get_puddle(id, 0, cx) else {
            let a = &mut self.m(id).animal;
            if a.state_event_delay_timer > 50.0 {
                a.state_event_delay_timer = 50.0;
            }
            return Ok(false);
        };
        let object = BehaviorObject::Square(sq);
        self.reach(
            id,
            BehaviorAction::DrinkFromPuddle,
            object,
            Some(sq),
            false,
            cx,
        )
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.canEatThis
    pub fn can_eat_this(&self, id: Key, item: &super::ground::ItemFacts) -> bool {
        let Some(types) = &self.a(id).animal.adef.eat_type_trough else {
            return false;
        };
        let has = |t: &str| types.iter().any(|e| e == t);
        has("All")
            || has(&item.full_type)
            || item.feed_type.as_deref().is_some_and(has)
            || matches!(&item.kind, ItemKind::Food { food_type: Some(t), .. } if has(t))
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.checkEatBehavior
    pub fn check_eat_behavior(&mut self, id: Key, cx: &mut Cx) -> Result<bool, String> {
        let a = self.a(id);
        if a.hunger() < a.animal.adef.thirst_hunger_trigger || a.fighting_opponent.is_some() {
            return Ok(false);
        }
        if a.vehicle.is_some() {
            return self.eat_from_vehicle(id, cx);
        }
        if a.animal.is_baby() && self.try_to_eat_from_mom(id, true, cx) {
            return Ok(true);
        }
        // tryEatFromGround
        for zone in self.a(id).connected_d_zone.clone() {
            let food = self.zone(zone).map(|z| z.food_on_ground.clone());
            for item in food.unwrap_or_default() {
                let facts = cx.ground.item(item, None);
                let Some(f) = facts.filter(|f| self.can_eat_this(id, f)) else {
                    continue;
                };
                let object = BehaviorObject::Item(item);
                return self.reach(id, BehaviorAction::EatGround, object, f.square, true, cx);
            }
        }
        // tryEatFromTrough
        for trough in self.get_random_trough_list(id) {
            if !self.a(id).ignored_trough.contains(&trough)
                && self.can_eat_from_trough(id, trough, cx).is_some()
            {
                let object = BehaviorObject::Trough(trough);
                let action = BehaviorAction::EatTrough;
                return self.reach(id, action, object, Some(trough), true, cx);
            }
        }
        // tryEatGrass
        if self.a(id).animal.adef.eat_grass && self.a(id).current.is_some() {
            if let Some(sq) = self.try_and_get_grass_floor(id, cx) {
                let object = BehaviorObject::Square(sq);
                return self.reach(id, BehaviorAction::EatGrass, object, Some(sq), false, cx);
            }
        }
        let a = &mut self.m(id).animal;
        if a.state_event_delay_timer <= 50.0 {
            a.state_event_delay_timer = 50.0;
        }
        Ok(false)
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.forceEatFromMom
    pub fn force_eat_from_mom(&mut self, id: Key, cx: &mut Cx) {
        self.stop_all_movement_now(id, cx);
        self.try_to_eat_from_mom(id, false, cx);
        self.m(id).behavior.behavior_check_timer = 500.0;
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.tryToEatFromMom
    fn try_to_eat_from_mom(&mut self, id: Key, call_other_babies: bool, cx: &mut Cx) -> bool {
        let Some(mother) = self.a(id).mother else {
            return false;
        };
        let mom = self.a(mother);
        let (true, Some(at)) = (
            !mom.behavior.is_doing_behavior
                && mom.exists()
                && mom.animal.have_enough_milk_to_feed_from()
                && mom.state == AnimalState::Idle,
            mom.current,
        ) else {
            return false;
        };
        self.stop_all_movement_now(id, cx);
        self.m(mother).behavior.block_movement = true;
        self.stop_all_movement_now(mother, cx);
        self.path_to_location(id, at, cx);
        let b = &mut self.m(id).behavior;
        b.behavior_object = Some(BehaviorObject::Character(Who::Animal(mother)));
        b.behavior_action = Some(BehaviorAction::EatMom);
        self.set_doing_behavior(id, true);
        if call_other_babies {
            for baby in self.a(mother).babies.clone().unwrap_or_default() {
                if baby != id {
                    self.force_eat_from_mom(baby, cx);
                }
            }
        }
        true
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.getRandomTroughList
    pub fn get_random_trough_list(&mut self, id: Key) -> Vec<Square> {
        let mut result = Vec::new();
        for zone in &self.a(id).connected_d_zone {
            if let Some(zone) = self.zone(*zone) {
                result.extend_from_slice(&zone.troughs);
            }
        }
        self.shuffle_list(&mut result);
        result
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.eatFromVehicle
    fn eat_from_vehicle(&mut self, id: Key, cx: &mut Cx) -> Result<bool, String> {
        let a = self.a(id);
        if a.animal.is_baby() && a.animal.adef.need_mom {
            let mother = a.mother;
            if let Some(mom) = mother.filter(|m| self.a(*m).animal.have_enough_milk_to_feed_from())
            {
                let a = self.m(id);
                a.animal.stats.remove(CharacterStat::Hunger, 0.2);
                a.animal.stats.remove(CharacterStat::Thirst, 0.2);
                let boost = a.animal.adef.hunger_boost;
                let drunk = cx.rand.next_float(0.2 / boost, 0.5 / boost);
                let mom = &mut self.m(mom).animal;
                let left = mom.data.milk_qty - drunk;
                mom.set_milk_quantity(&cx.tick.env, left, cx.rand);
                return Ok(true);
            }
        }
        self.eat_from_trailer(id, cx)
    }

    /// The acceptance of a player goes up by a draw between `from` and `to`, less with stress; as
    /// updateAcceptance and spotted write it
    fn accept_more(&mut self, id: Key, online_id: i16, (from, to): (f32, f32), cx: &mut Cx) -> f32 {
        let a = &mut self.m(id).animal;
        let mut level = a.get_acceptance_level(online_id, cx.rand);
        level += cx.rand.next_float(from, to)
            * ((100.0 - a.stress_level) / 100.0)
            * cx.tick.env.multiplier;
        level = java::math_min_f32(100.0, level);
        a.set_debug_acceptance(online_id, level);
        level
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.updateAcceptance
    fn update_acceptance(&mut self, id: Key, cx: &mut Cx) {
        let held_by = self.a(id).held_by.map(Who::Player);
        if let Some(p) = held_by.and_then(|w| cx.ground.person(w)) {
            self.accept_more(id, p.online_id, (0.002, 0.005), cx);
        }
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.followChr
    fn follow_chr(&mut self, id: Key, cx: &mut Cx) {
        let a = self.m(id);
        if a.behavior.block_movement || a.eat_from_trough.is_some() || a.eat_from_ground.is_some() {
            return;
        }
        let Some(player) = a.attached_player else {
            a.set_float("animalSpeed", 1.0);
            a.behavior.follow_chr_timer = 0.0;
            return;
        };
        if a.behavior.follow_chr_timer > 0.0 {
            a.behavior.follow_chr_timer -= cx.mult();
            return;
        }
        a.behavior.follow_chr_timer = 150.0;
        let Some(p) = cx.ground.person(Who::Player(player)) else {
            return;
        };
        let dist = distance_to(self.a(id).at(), (p.x, p.y));
        if p.moving && dist > 2.0 {
            self.walk_to_chr(id, &p, cx);
        }
        if dist < 4.0 && !self.a(id).moving {
            return;
        }
        if dist >= 4.0 && !p.moving {
            self.walk_to_chr(id, &p, cx);
        }
        if dist >= 15.0 {
            self.effects.push(Effect::Detached { player, animal: id });
            self.set_attached_player(id, None);
        }
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.walkToChr (its `pushedLength` is not read)
    fn walk_to_chr(&mut self, id: Key, chr: &Person, cx: &mut Cx) {
        let a = self.m(id);
        a.set_float("animalSpeed", 1.2);
        let (x, y) = a.at();
        let mut v = Vector2::new(chr.x - x, chr.y - y);
        v.set_length(v.get_length() + -1.0);
        let to = (
            pz_math::fastfloor(x + v.x),
            pz_math::fastfloor(y + v.y),
            pz_math::fastfloor(chr.z),
        );
        self.path_to_location(id, to, cx);
        self.m(id).set_running(v.get_length() > 5.0);
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.wildAnimalFLeeFromAttacker
    fn wild_animal_flee_from_attacker(&mut self, id: Key, cx: &mut Cx) {
        let a = self.m(id);
        if !a.behavior.wild_and_hurt {
            return;
        }
        a.behavior.wild_drop_dead_timer -= cx.mult();
        if let Some(sq) = a.current {
            if cx.rand.next_bool(5) {
                self.blood_splats(sq, 1, 20, cx);
                for _ in 0..2 {
                    if cx.rand.next_bool(2) {
                        self.blood_splats(sq, 1, 20, cx);
                    }
                }
            }
        }
        let a = self.m(id);
        if a.behavior.wild_drop_dead_timer <= 0.0 {
            a.animal.set_health(0.0);
        }
    }

    /// The run of fleeFromAttacker, fleeFromChr and forceFleeFromChr: `go` tiles away, twice as in the original when the
    /// first path did not start
    fn flee_to(&mut self, id: Key, away: &Vector2, cx: &mut Cx) {
        let (x, y, z) = self.a(id).tile();
        let to = (
            x + pz_math::fastfloor(away.x),
            y + pz_math::fastfloor(away.y),
            z,
        );
        if self.a(id).animal.dir != IsoDirections::from_angle_xy(away.x, away.y) {
            self.path_to_location(id, to, cx);
        }
        if !self.a(id).is_animal_moving() {
            self.path_to_location(id, to, cx);
        }
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.fleeFromAttacker
    fn flee_from_attacker(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        let attacker = self.a(id).attacked_by;
        let attacker = attacker.and_then(|w| Some((w, self.person(w, cx)?)));
        let opponent = self
            .a(id)
            .fighting_opponent
            .and_then(|w| self.person(w, cx));
        let a = self.m(id);
        // IsoMovingObject.DistTo is the Manhattan distance, 0 to nobody
        let far = opponent.is_some_and(|p| distance_manhatten(a.at(), (p.x, p.y)) > 40.0);
        let timeout = cx.tick.env.calendar_millis - a.attacked_timer > 1_100_000;
        let Some((who, p)) = attacker.filter(|_| !timeout && !far) else {
            a.attacked_by = None;
            a.attacked_timer = -1;
            return Ok(());
        };
        if let Some(player) = a.attached_player {
            self.effects.push(Effect::Detached { player, animal: id });
            self.set_attached_player(id, None);
        }
        self.set_attached_tree(id, None);
        let a = self.m(id);
        if a.animal.adef.attack_back && matches!(who, Who::Player(_)) {
            a.fighting_opponent = (!p.invisible && !p.ghost).then_some(who);
            return Ok(());
        }
        let mut away = Vector2::new(a.animal.x - p.x, a.animal.y - p.y);
        away.set_length(java::math_max_f32(20.0, 20.0 - away.get_length()));
        a.set_running(true);
        if !a.is_animal_moving() && !a.is_animal_attacking() {
            self.reset_behavior_action(id);
            self.flee_to(id, &away, cx);
        }
        if self.a(id).animal.wild {
            self.wild_animal_flee_from_attacker(id, cx);
        }
        Ok(())
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.fleeFromChr
    pub fn flee_from_chr(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        let Some(who) = self.a(id).spotted_chr else {
            return Ok(());
        };
        let a = self.a(id);
        if a.atk_target == Some(who)
            || a.attached_player.map(Who::Player) == Some(who)
            || a.fighting_opponent == Some(who)
        {
            return Ok(());
        }
        let Some(p) = self.person(who, cx) else {
            self.m(id).spotted_chr = None;
            return Ok(());
        };
        let mult = cx.mult();
        let a = self.m(id);
        if a.behavior.timer_flee_again > 0.0 {
            BaseAnimalBehavior::count_down(&mut a.behavior.timer_flee_again, mult);
        }
        let craven = a.animal.has_disorder("craven");
        let wild = a.animal.wild;
        let is_player = matches!(who, Who::Player(_));
        if !craven && !wild && is_player && !a.animal.adef.always_flee_humans {
            if !p.moving {
                return Ok(());
            }
            let mut base_chance = (a.animal.stress_level / 2.2) as i32;
            let accept = a.animal.get_acceptance_level(p.online_id, cx.rand);
            base_chance -= (accept / 2.0) as i32;
            if accept < 70.0 {
                // IsoMovingObject.DistTo: the Manhattan distance
                base_chance += (distance_manhatten(a.at(), (p.x, p.y)) * 5.0) as i32;
            }
            if p.running {
                base_chance *= 4;
            }
            base_chance = base_chance.max(0);
            if base_chance == 0
                || accept >= 40.0 && a.animal.stress_level < 70.0
                || cx.rand.next(10000) > base_chance
            {
                return Ok(());
            }
        }
        if !(craven
            || a.lured_by.is_some()
            || wild
            || !matches!(who, Who::Zombie(_))
            || a.animal.adef.flee_zombies)
        {
            return Ok(());
        }
        let mut away = Vector2::new(a.animal.x - p.x, a.animal.y - p.y);
        away.set_length(java::math_max_f32(10.0, 10.0 - away.get_length()));
        if wild {
            away.set_length(java::math_max_f32(30.0, 30.0 - away.get_length()));
        }
        let (go_x, go_y) = (pz_math::fastfloor(away.x), pz_math::fastfloor(away.y));
        a.set_running(go_y.abs() > 5 || go_x.abs() > 5);
        if wild {
            a.set_running(true);
        }
        if !wild && is_player && a.animal.get_acceptance_level(p.online_id, cx.rand) > 50.0 {
            a.set_running(false);
        }
        if a.animal.stress_level > 50.0 {
            a.set_running(true);
        }
        if !a.is_animal_moving() && a.behavior.timer_flee_again == 0.0 && !a.is_animal_attacking() {
            self.reset_behavior_action(id);
            self.m(id).behavior.timer_flee_again = 200.0;
            self.play_stressed_sound(id);
            self.flee_to(id, &away, cx);
        }
        Ok(())
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.forceFleeFromChr
    pub fn force_flee_from_chr(
        &mut self,
        id: Key,
        from: (f32, f32),
        cx: &mut Cx,
    ) -> Result<(), String> {
        let a = self.m(id);
        let mut away = Vector2::new(a.animal.x - from.0, a.animal.y - from.1);
        away.set_length(java::math_max_f32(10.0, 10.0 - away.get_length()));
        a.set_running(true);
        self.reset_behavior_action(id);
        self.m(id).behavior.timer_flee_again = 200.0;
        self.play_stressed_sound(id);
        self.flee_to(id, &away, cx);
        Ok(())
    }

    /// zombie.characters.animals.behavior.BaseAnimalBehavior.spotted
    pub fn spotted(&mut self, id: Key, who: Who, dist: f32, cx: &mut Cx) -> Result<(), String> {
        let mult = cx.mult();
        let a = self.m(id);
        a.spotted_chr = None;
        if a.behavior.last_alerted > 0.0 {
            a.behavior.last_alerted -= mult;
        }
        if a.behavior.last_alerted < 0.0 {
            a.behavior.last_alerted = 0.0;
        }
        let (Some(current), Some(p)) = (self.a(id).current, self.person(who, cx)) else {
            return Ok(());
        };
        let Some(other_square) = p.square else {
            return Ok(());
        };
        let player = match who {
            Who::Player(i) => Some(i),
            _ => None,
        };
        if cx.ground.has_smoke(current) || player.is_some() && p.ghost || p.dead {
            return Ok(());
        }
        let wild = self.a(id).animal.wild;
        if player.is_some() && !wild && dist < 10.0 {
            let accept = self.accept_more(id, p.online_id, (5.0E-4, 6.0E-4), cx);
            let a = self.m(id);
            if (p.running || p.sprinting) && p.moving && accept < 70.0 {
                a.animal.change_stress(mult / 1000.0);
            }
            if !a.is_animal_moving()
                && a.fighting_opponent.is_none()
                && a.animal.adef.attack_if_stressed
                && a.animal.stress_level > 80.0
                && accept < 30.0
                && !a.behavior.is_doing_behavior
                && a.atk_target.is_none()
                && a.behavior.attack_animal_timer == 0.0
                && cx.rand.next_bool(300 - a.animal.stress_level as i32)
            {
                a.fighting_opponent = Some(who);
                a.set_running(true);
                self.go_attack(id, Some(who), cx);
                return Ok(());
            }
        }
        let is_zombie = matches!(who, Who::Zombie(_));
        if is_zombie && !self.a(id).animal.adef.flee_zombies {
            return Ok(());
        }
        if wild && dist < 3.0 {
            self.m(id).spotted_chr = Some(who);
            return self.flee_from_chr(id, cx);
        }
        let mut spotted = false;
        let spotting_dist = self.a(id).animal.adef.spotting_dist as f32;
        if let Some(player) = player.filter(|_| wild && p.moving) {
            let chance = self.spotting_chance(id, &p, dist, current, other_square);
            let bound = cx.adjust_for_framerate(25000);
            if cx.rand.next(bound) > chance as i32 {
                let tracking = self.a(id).animal.adef.add_tracking_xp;
                if p.sneaking && p.outside && dist <= spotting_dist && tracking {
                    self.stalking_xp(player, &p, cx);
                }
                return Ok(());
            }
            spotted = true;
        }
        if is_zombie && dist <= 10.0 {
            spotted = true;
            let a = &mut self.m(id).animal;
            a.stress_level += cx.rand.next_float(5.0E-5, 9.0E-5) * mult / (14.0 - dist);
            if a.stress_level > 100.0 {
                a.stress_level = 100.0;
            }
            if dist <= 6.0 {
                self.m(id).spotted_chr = Some(who);
                return self.flee_from_chr(id, cx);
            }
        }
        if dist < spotting_dist && spotted {
            let a = self.m(id);
            if a.animal.adef.can_be_alerted && a.behavior.last_alerted <= 0.0 {
                a.alerted = true;
                a.alerted_chr = Some(who);
            } else {
                a.spotted_chr = Some(who);
                self.flee_from_chr(id, cx)?;
            }
        }
        Ok(())
    }

    /// The `baseChance` of zombie.characters.animals.behavior.BaseAnimalBehavior.spotted for a wild animal and a player
    /// who moves
    fn spotting_chance(
        &self,
        id: Key,
        p: &Person,
        dist: f32,
        current: Square,
        other: Square,
    ) -> f32 {
        let a = self.a(id);
        let spotting_dist = a.animal.adef.spotting_dist as f32;
        let mut chance = 8000.0f32;
        if p.sneaking {
            chance = 800.0;
        }
        if p.running {
            chance = 500_000.0;
        }
        if dist <= spotting_dist {
            chance *= 1.0 + (spotting_dist - dist);
        }
        chance /= (p.perks.tracking + 2) as f32 * 0.5;
        chance /= (p.perks.sneak + 2) as f32 * 0.3;
        chance /= (p.perks.lightfoot + 2) as f32 * 0.25;
        chance /= (p.perks.nimble + 2) as f32 * 0.25;
        if other.2 != current.2 {
            chance /= ((other.2 - current.2).abs() * 5 + 1) as f32;
        }
        let mut to = Vector2::new(p.x - a.animal.x, p.y - a.animal.y);
        to.normalize();
        let cos_angle = a.forward.x * to.x + a.forward.y * to.y;
        if cos_angle < -0.4 {
            chance / 16.0
        } else if cos_angle < -0.2 {
            chance / 3.0
        } else if cos_angle < 0.2 {
            chance / 1.5
        } else if cos_angle <= 0.4 {
            chance * 3.0
        } else if cos_angle <= 0.6 {
            chance * 11.0
        } else if cos_angle <= 0.8 {
            chance * 24.0
        } else {
            chance * 44.0
        }
    }

    /// The experience of a player who sneaks near a wild animal, in
    /// zombie.characters.animals.behavior.BaseAnimalBehavior.spotted
    fn stalking_xp(&mut self, player: i32, p: &Person, cx: &mut Cx) {
        let mut chances = vec![("Tracking", 200)];
        if p.sneaking && p.moving {
            chances.extend([("Sneak", 385), ("Nimble", 385), ("Lightfoot", 385)]);
        }
        for (perk, chance) in chances {
            let bound = cx.adjust_for_framerate(chance);
            if cx.rand.next_bool(bound) {
                let amount = cx.rand.next_float(1.0, 3.0);
                self.effects.push(Effect::Xp {
                    player,
                    perk,
                    amount,
                });
            }
        }
    }

    /// The straight distance between the animal and a square's centre, for the callers that hold one
    pub fn dist_to_square(&self, id: Key, sq: Square) -> f32 {
        distance_to(self.a(id).at(), centre(sq))
    }
}
