//! zombie.characters.animals.IsoAnimal in the world: the object the cell updates, with its behaviour, states, targets,
//! path and animation variables. Ownership restructured: the animals live in [`LiveAnimals`] by key and hold on to
//! each other, to players, items, troughs and hutches by handle; the rest of the world is [`ground::AnimalGround`].
//! What a save holds stays in [`IsoAnimal`](super::iso_animal::IsoAnimal). The branches of a multiplayer game are left
//! out (this is the single-player animal).
pub mod anim;
pub mod behavior;
pub mod ground;
pub mod husbandry;
pub mod hutch;
pub mod interaction;
pub mod movement;
pub mod states;
pub mod zones;

use std::collections::BTreeMap;

use super::iso_animal::IsoAnimal;
use crate::java;
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::{
    AnimationVariableSlot, SlotValue,
};
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::pathfind::path_find_behavior2::{PathFindBehavior2, PathFindProgress};
use behavior::BaseAnimalBehavior;
use ground::{Cx, Effect, HeardSound, ItemKey, Key, Person, Square, ThumpTarget, Who};
use hutch::IsoHutch;
use states::{AnimalState, StateParams};
use zones::DesignationZoneAnimal;

/// `ropeLength` of canGoThere, pathToCharacter and pathToLocation
const ROPE_LENGTH: f32 = 15.0;
/// `MIN_PLAYER_ACCEPTANCE_FOR_SOUND`
const MIN_PLAYER_ACCEPTANCE_FOR_SOUND: f32 = 40.0;

/// zombie.core.random.RandAbstract.AdjustForFramerate off a server: `(int)(chance * (getLockFPS() / 30.0F))`
pub fn adjust_for_framerate(chance: i32, lock_fps: i32) -> i32 {
    (chance as f32 * (lock_fps as f32 / 30.0)) as i32
}

/// zombie.iso.IsoUtils.DistanceTo(fromX, fromY, toX, toY)
pub fn distance_to(from: (f32, f32), to: (f32, f32)) -> f32 {
    let (dx, dy) = (f64::from(to.0 - from.0), f64::from(to.1 - from.1));
    (dx * dx + dy * dy).sqrt() as f32
}

/// zombie.iso.IsoUtils.DistanceManhatten
pub fn distance_manhatten(from: (f32, f32), to: (f32, f32)) -> f32 {
    (to.0 - from.0).abs() + (to.1 - from.1).abs()
}

/// The centre IsoGridSquare.DistToProper measures from
pub fn centre(sq: Square) -> (f32, f32) {
    (sq.0 as f32 + 0.5, sq.1 as f32 + 0.5)
}

/// zombie.iso.IsoGridSquare.DistToProper(IsoGridSquare)
pub fn square_dist(a: Square, b: Square) -> f32 {
    distance_to(centre(a), centre(b))
}

/// The game variables of an animal (`getGameVariablesInternal`): names ignore case, as an AnimationVariableHandle's
#[derive(Clone, Debug, Default)]
pub struct Variables(BTreeMap<String, SlotValue>);

impl Variables {
    fn key(name: &str) -> String {
        java::to_lower_case(java::trim(name))
    }
    pub fn set(&mut self, name: &str, value: SlotValue) {
        self.0.insert(Self::key(name), value);
    }
    /// zombie.core.skinnedmodel.advancedanimation.IAnimationVariableMap.clearVariable
    pub fn clear(&mut self, name: &str) {
        self.0.remove(&Self::key(name));
    }
    pub fn slot(&self, name: &str) -> Option<AnimationVariableSlot> {
        let key = Self::key(name);
        let value = self.0.get(&key)?.clone();
        Some(AnimationVariableSlot {
            key,
            value,
            read_only: false,
        })
    }
    /// getVariableString, a null and a missing variable both empty
    pub fn string(&self, name: &str) -> String {
        let slot = self.slot(name);
        slot.and_then(|s| s.get_value_string()).unwrap_or_default()
    }
    /// getVariableBoolean
    pub fn bool(&self, name: &str) -> bool {
        self.slot(name).is_some_and(|s| s.get_value_bool())
    }
    /// getVariableFloat(name, default)
    pub fn float(&self, name: &str, default: f32) -> f32 {
        self.slot(name).map_or(default, |s| s.get_value_float())
    }
}

/// zombie.characters.animals.IsoAnimal as the cell holds it: the state a save has, and the fields only a live animal
/// needs
pub struct LiveAnimal {
    pub animal: IsoAnimal,
    pub behavior: BaseAnimalBehavior,
    pub vars: Variables,
    pub state: AnimalState,
    pub params: StateParams,
    pub path: PathFindBehavior2,
    pub anim: Option<anim::AnimalAnim>,

    /// `square` and `current`; `None` off the world
    pub current: Option<Square>,
    pub last: Option<Square>,
    pub next: (f32, f32),
    pub last_pos: (f32, f32),
    /// `getForwardDirection()`
    pub forward: Vector2,
    pub width: f32,
    pub turn_delta: f32,
    pub collidable: bool,
    /// `isMoving`
    pub moving: bool,
    pub collided_this_frame: bool,
    /// `getHitReaction()`
    pub hit_reaction: Option<String>,
    pub on_floor: bool,
    /// `die()` ran
    pub died: bool,
    pub on_fire: bool,
    /// In the cell's object list; a deleted animal is swept at the end of the tick
    pub in_world: bool,
    pub deleted: bool,
    /// `getVehicle()`
    pub vehicle: Option<i32>,
    /// It lies in a container as an AnimalInventoryItem
    pub in_container: bool,

    pub spotted_chr: Option<Who>,
    pub alerted_chr: Option<Who>,
    pub atk_target: Option<Who>,
    pub thump_target: Option<ThumpTarget>,
    pub fighting_opponent: Option<Who>,
    pub attacked_by: Option<Who>,
    /// `attackedTimer`
    pub attacked_timer: i64,
    pub search_radius: i32,
    pub eat_from_trough: Option<Square>,
    pub drink_from_trough: Option<Square>,
    pub eat_from_ground: Option<ItemKey>,
    pub drink_from_river: Option<Square>,
    pub drink_from_puddle: Option<Square>,
    pub moving_to_food: Option<ItemKey>,
    /// `hutch`: the square of its master object
    pub hutch: Option<Square>,
    pub nest_box: i32,
    pub egg_timer_in_hutch: i32,
    pub last_sound: Option<HeardSound>,
    pub time_since_flee_from_sound: f32,
    pub held_by: Option<i32>,
    pub lured_by: Option<i32>,
    pub lured_start_timer: f32,
    pub walk_to_char_luring: bool,
    /// `getData().getAttachedPlayer()`
    pub attached_player: Option<i32>,
    /// `mother`
    pub mother: Option<Key>,
    /// `babies`: null until the first
    pub babies: Option<Vec<Key>>,
    pub attach_back_to_mother_timer: f32,
    /// `getData().animalToInseminate`
    pub animal_to_inseminate: Vec<Key>,
    /// `dZone`, by the zone's id
    pub d_zone: Option<zones::ZoneId>,
    pub connected_d_zone: Vec<zones::ZoneId>,
    pub zone_check_timer: f32,
    pub zone_acceptance: f32,
    pub ignored_trough: Vec<Square>,
    pub alerted: bool,
    pub thump_delay: f32,
    pub following_wall: bool,
    /// `altCollide`
    pub alt_collide: bool,
    /// PathFindBehavior2.turningToObstacle
    pub turning_to_obstacle: bool,
    /// `collidedN`, `collidedS`, `collidedW`, `collidedE`
    pub collided: [bool; 4],
    pub should_follow_wall: bool,
    pub last_cell_saved_to: Option<(i32, i32)>,
    /// `getData().troughToCheck`
    pub trough_to_check: Option<Square>,
}

impl LiveAnimal {
    /// The live fields of the constructor `new IsoAnimal(...)`, and `init`'s `pickRandomWanderInterval`, which the
    /// state already drew.
    pub fn new(animal: IsoAnimal) -> Self {
        let forward = animal.dir.to_vector();
        let turn_delta = animal.adef.turn_delta;
        let at = (animal.x, animal.y);
        LiveAnimal {
            behavior: BaseAnimalBehavior::default(),
            vars: Variables::default(),
            state: AnimalState::Idle,
            params: StateParams::default(),
            path: PathFindBehavior2 {
                live_enabled: true,
                ..Default::default()
            },
            anim: None,
            current: None,
            last: None,
            next: at,
            last_pos: at,
            forward: Vector2::new(forward.0, forward.1),
            width: 0.3,
            turn_delta,
            collidable: true,
            moving: false,
            collided_this_frame: false,
            hit_reaction: None,
            on_floor: false,
            died: false,
            on_fire: false,
            in_world: false,
            deleted: false,
            vehicle: None,
            in_container: false,
            spotted_chr: None,
            alerted_chr: None,
            atk_target: None,
            thump_target: None,
            fighting_opponent: None,
            attacked_by: None,
            attacked_timer: -1,
            search_radius: 3,
            eat_from_trough: None,
            drink_from_trough: None,
            eat_from_ground: None,
            drink_from_river: None,
            drink_from_puddle: None,
            moving_to_food: None,
            hutch: None,
            nest_box: -1,
            egg_timer_in_hutch: 0,
            last_sound: None,
            time_since_flee_from_sound: 0.0,
            held_by: None,
            lured_by: None,
            lured_start_timer: -1.0,
            walk_to_char_luring: false,
            attached_player: None,
            mother: None,
            babies: None,
            attach_back_to_mother_timer: 0.0,
            animal_to_inseminate: Vec::new(),
            d_zone: None,
            connected_d_zone: Vec::new(),
            zone_check_timer: 0.0,
            zone_acceptance: 0.0,
            ignored_trough: Vec::new(),
            alerted: false,
            thump_delay: 20_000.0,
            following_wall: false,
            alt_collide: false,
            turning_to_obstacle: false,
            collided: [false; 4],
            should_follow_wall: false,
            last_cell_saved_to: None,
            trough_to_check: None,
            animal,
        }
    }

    /// `getXi()`, `getYi()`, `getZi()`
    pub fn tile(&self) -> Square {
        let a = &self.animal;
        (
            pz_math::fastfloor(a.x),
            pz_math::fastfloor(a.y),
            pz_math::fastfloor(a.z),
        )
    }
    pub fn at(&self) -> (f32, f32) {
        (self.animal.x, self.animal.y)
    }
    pub fn hunger(&self) -> f32 {
        self.animal.stats.get(CharacterStat::Hunger)
    }
    pub fn thirst(&self) -> f32 {
        self.animal.stats.get(CharacterStat::Thirst)
    }
    /// zombie.characters.animals.IsoAnimal.isExistInTheWorld
    pub fn exists(&self) -> bool {
        self.in_world && self.current.is_some()
    }
    pub fn is_dead(&self) -> bool {
        self.animal.is_dead()
    }
    pub fn set_str(&mut self, name: &str, value: &str) {
        (self.vars).set(name, SlotValue::String(Some(value.to_string())));
    }
    pub fn set_bool(&mut self, name: &str, value: bool) {
        // IsoGameCharacter registers bMoving with setMoving
        if java::equals_ignore_case(name, "bMoving") {
            self.moving = value;
            return;
        }
        self.vars.set(name, SlotValue::Bool(value));
    }
    pub fn set_float(&mut self, name: &str, value: f32) {
        self.vars.set(name, SlotValue::Float(value));
    }
    /// `setVariable(AnimationVariableHandles.animalRunning, ...)`
    pub fn set_running(&mut self, running: bool) {
        self.set_bool("animalRunning", running);
    }
    pub fn is_running(&self) -> bool {
        self.vars.bool("animalRunning")
    }

    /// The variables IsoAnimal.registerVariableCallbacks and its parents answer from the fields, before the set ones
    pub fn variable(&self, name: &str) -> Option<AnimationVariableSlot> {
        let key = Variables::key(name);
        let value = match key.as_str() {
            "bdead" => SlotValue::Bool(self.is_dead()),
            "isanimaleating" => SlotValue::Bool(self.is_animal_eating()),
            "isanimalattacking" => SlotValue::Bool(self.is_animal_attacking()),
            "hasanimalzone" => SlotValue::Bool(self.animal.animal_zone_id != (0, 0)),
            "isalerted" => SlotValue::Bool(self.alerted),
            "shouldfollowwall" => SlotValue::Bool(self.should_follow_wall),
            "bonfloor" => SlotValue::Bool(self.on_floor),
            "bmoving" => SlotValue::Bool(self.moving),
            "hashitreaction" => SlotValue::Bool(self.has_hit_reaction()),
            "hitreaction" => SlotValue::String(Some(self.hit_reaction.clone().unwrap_or_default())),
            _ => return self.vars.slot(&key),
        };
        Some(AnimationVariableSlot {
            key,
            value,
            read_only: true,
        })
    }

    /// zombie.characters.IsoGameCharacter.hasHitReaction
    pub fn has_hit_reaction(&self) -> bool {
        self.hit_reaction.as_deref().is_some_and(|h| !h.is_empty())
    }
    /// zombie.characters.animals.IsoAnimal.isAnimalEating
    pub fn is_animal_eating(&self) -> bool {
        self.vars.string("idleAction") == "eat"
    }
    /// zombie.characters.animals.IsoAnimal.isAnimalSitting
    pub fn is_animal_sitting(&self) -> bool {
        self.vars.string("idleAction") == "sit"
    }
    /// zombie.characters.animals.IsoAnimal.isAnimalAttacking
    pub fn is_animal_attacking(&self) -> bool {
        self.atk_target.is_some() || self.animal.adef.can_thump && self.thump_target.is_some()
    }
    /// zombie.characters.animals.IsoAnimal.isAnimalMoving
    pub fn is_animal_moving(&self) -> bool {
        matches!(
            self.state,
            AnimalState::Walk | AnimalState::PathFind | AnimalState::FollowWall
        )
    }
    /// zombie.characters.animals.IsoAnimal.isHappy
    pub fn is_happy(&self) -> bool {
        self.vars.string("idleAction").starts_with("happy")
    }
    /// zombie.characters.animals.IsoAnimal.canDoAction
    pub fn can_do_action(&self) -> bool {
        !self.is_animal_attacking()
            && !self.is_animal_sitting()
            && !self.behavior.block_movement
            && !self.is_animal_moving()
    }
    /// zombie.characters.animals.IsoAnimal.shouldAnimalStressAboveGround
    pub fn should_animal_stress_above_ground(&self) -> bool {
        self.animal.adef.stress_above_ground && self.animal.z > 0.0
    }
    /// zombie.characters.animals.IsoAnimal.shouldStartFollowWall
    pub fn should_start_follow_wall(&self) -> bool {
        self.attached_player.is_some()
            || self.animal.stress_level > 20.0 && self.is_running()
            || self.animal.wild
    }
    /// zombie.characters.animals.IsoAnimal.shouldBreakObstaclesDuringPathfinding
    pub fn should_break_obstacles_during_pathfinding(&self) -> bool {
        self.animal.adef.can_thump && (self.hunger() > 0.8 || self.thirst() > 0.8)
    }
    /// zombie.characters.animals.IsoAnimal.shouldCreateZone
    pub fn should_create_zone(&self) -> bool {
        self.d_zone.is_none()
            && !self.animal.wild
            && self.attached_player.is_none()
            && self.animal.data.attached_tree.is_none()
            && !self.is_running()
    }
    /// zombie.characters.animals.IsoAnimal.attackOtherMales
    pub fn attack_other_males(&self) -> bool {
        let a = &self.animal;
        !a.is_baby() && !a.female && !a.adef.dont_attack_other_male
    }
    /// zombie.characters.animals.IsoAnimal.canBePicked: `cheats` is unlimited carry or god mode
    pub fn can_be_picked(&self, cheats: bool, strength: i32) -> bool {
        let a = &self.animal;
        cheats || a.adef.can_be_picked && a.data.weight < (40 + strength * 7) as f32
    }

    /// zombie.characters.IsoGameCharacter.setForwardDirection
    pub fn set_forward(&mut self, x: f32, y: f32) {
        self.forward = Vector2::new(x, y);
        self.forward.normalize();
        self.animal.dir = IsoDirections::from_angle_xy(x, y);
    }
    /// zombie.iso.IsoObject.setDir of a character: the way it looks follows
    pub fn set_dir(&mut self, dir: IsoDirections) {
        self.animal.dir = dir;
        let (x, y) = dir.to_vector();
        self.forward = Vector2::new(x, y);
    }
    /// zombie.characters.IsoGameCharacter.faceThisObject, for an object at a place
    pub fn face(&mut self, at: (f32, f32)) {
        let mut v = Vector2::new(at.0 - self.animal.x, at.1 - self.animal.y);
        if v.get_length() > 0.0 {
            v.normalize();
            self.set_forward(v.x, v.y);
        }
    }
    /// zombie.pathfind.PathFindBehavior2.reset
    pub fn reset_path(&mut self) {
        let (x, y, z) = (self.animal.x, self.animal.y, self.animal.z);
        self.path.cancel_request();
        (self.path.start_x, self.path.start_y, self.path.start_z) = (x, y, z);
        (self.path.target_x, self.path.target_y, self.path.target_z) = (x, y, z);
        self.path.path_index = 0;
        self.path.finder_progress = PathFindProgress::NotRunning;
        self.path.walking_on_the_spot.reset(x, y);
    }
    /// `getPathTargetX()`, `getPathTargetY()`, `getPathTargetZ()`
    pub fn path_target(&self) -> Square {
        (
            pz_math::fastfloor(self.path.target_x),
            pz_math::fastfloor(self.path.target_y),
            pz_math::fastfloor(self.path.target_z),
        )
    }
}

/// The animals of the cell, with the animal zones and the hutches, which hold animals
pub struct LiveAnimals {
    map: BTreeMap<Key, LiveAnimal>,
    next_key: Key,
    /// DesignationZoneAnimal.designationAnimalZoneList
    pub zones: Vec<DesignationZoneAnimal>,
    /// zombie.iso.objects.IsoHutch: the master objects by square
    pub hutches: BTreeMap<Square, IsoHutch>,
    /// DesignationZone.lastUpdate
    pub zones_last_update: i64,
    pub effects: Vec<Effect>,
    /// `new Random()` of shuffleList, whose seed is the clock's in the original
    shuffle: java::Random,
    /// The fields of the one AnimalAlertedState, which every animal shares
    alerted_for: f32,
    alerted_spotted_dist: f32,
    /// What states threw while they changed
    state_errors: Vec<String>,
}

impl LiveAnimals {
    pub fn new(shuffle_seed: i64) -> Self {
        LiveAnimals {
            map: BTreeMap::new(),
            next_key: 1,
            zones: Vec::new(),
            hutches: BTreeMap::new(),
            zones_last_update: 0,
            effects: Vec::new(),
            shuffle: java::Random::new(shuffle_seed),
            alerted_for: 0.0,
            alerted_spotted_dist: 0.0,
            state_errors: Vec::new(),
        }
    }

    pub fn get(&self, id: Key) -> Option<&LiveAnimal> {
        self.map.get(&id)
    }
    pub fn get_mut(&mut self, id: Key) -> Option<&mut LiveAnimal> {
        self.map.get_mut(&id)
    }
    pub fn keys(&self) -> Vec<Key> {
        self.map.keys().copied().collect()
    }
    pub fn iter(&self) -> impl Iterator<Item = (Key, &LiveAnimal)> {
        self.map.iter().map(|(k, a)| (*k, a))
    }
    /// The animal a method runs on: its key came from this map in the same tick, and a deleted animal stays until
    /// [`Self::sweep`].
    fn a(&self, id: Key) -> &LiveAnimal {
        self.map.get(&id).expect("a live animal")
    }
    fn m(&mut self, id: Key) -> &mut LiveAnimal {
        self.map.get_mut(&id).expect("a live animal")
    }

    /// An animal that is not in the world yet
    pub fn insert(&mut self, animal: IsoAnimal) -> Key {
        let key = self.next_key;
        self.next_key += 1;
        self.map.insert(key, LiveAnimal::new(animal));
        key
    }

    /// The animal with an `animalId` in the world
    pub fn by_animal_id(&self, animal_id: i32) -> Option<Key> {
        let found = self
            .iter()
            .find(|(_, a)| a.animal.animal_id == animal_id && !a.deleted);
        found.map(|(k, _)| k)
    }

    /// Whom a target is, as every animal sees it; an animal's own fields fill the same shape
    pub fn person(&self, who: Who, cx: &Cx) -> Option<Person> {
        let Who::Animal(id) = who else {
            return cx.ground.person(who);
        };
        let a = self.get(id)?;
        Some(Person {
            x: a.animal.x,
            y: a.animal.y,
            z: a.animal.z,
            square: a.current,
            dead: a.is_dead(),
            exists: a.exists(),
            in_vehicle: a.vehicle.is_some(),
            online_id: a.animal.online_id,
            moving: a.moving,
            width: a.width,
            ..Default::default()
        })
    }

    /// zombie.iso.IsoMovingObject.DistToProper
    pub fn dist_to_proper(&self, id: Key, other: &Person) -> f32 {
        distance_to(self.a(id).at(), (other.x, other.y))
    }

    /// zombie.characters.animals.IsoAnimal.addToWorld
    pub fn add_to_world(&mut self, id: Key) {
        let a = self.m(id);
        a.in_world = true;
        a.current = Some(a.tile());
        a.last = a.current;
        a.next = a.at();
        a.last_pos = a.at();
        if a.animal.on_hook {
            a.set_bool("onhook", true);
        }
        self.effects.push(Effect::Added { animal: id });
    }

    /// zombie.characters.animals.IsoAnimal.removeFromWorld (`AnimalManagerMain.removeFromWorld` and
    /// `addToRecentlyRemoved` are the host's, from the effect)
    pub fn remove_from_world(&mut self, id: Key) {
        let (player, zone) = {
            let a = self.a(id);
            (a.attached_player, a.d_zone)
        };
        if let Some(player) = player {
            (self.effects).push(Effect::Detached { player, animal: id });
        }
        for hutch in self.hutches.values_mut() {
            if self.map[&id].hutch == Some(hutch.square) {
                hutch.animal_outside.retain(|k| *k != id);
            }
        }
        if let Some(zone) = zone.and_then(|z| self.zones.iter_mut().find(|d| d.id == z)) {
            zone.animals.retain(|k| *k != id);
        }
        let a = self.m(id);
        a.in_world = false;
        a.current = None;
        if a.animal.on_hook {
            if let Some(hook) = a.animal.hook_square {
                a.animal.attach_back_to_hook = hook;
            }
        }
        a.alerted_chr = None;
        a.atk_target = None;
        a.attacked_by = None;
        a.drink_from_puddle = None;
        a.drink_from_river = None;
        a.drink_from_trough = None;
        a.eat_from_trough = None;
        a.eat_from_ground = None;
        a.fighting_opponent = None;
        a.following_wall = false;
        a.held_by = None;
        a.ignored_trough.clear();
        a.lured_by = None;
        a.lured_start_timer = -1.0;
        a.moving_to_food = None;
        a.should_follow_wall = false;
        a.last_sound = None;
        a.spotted_chr = None;
        a.thump_target = None;
        a.walk_to_char_luring = false;
        self.effects.push(Effect::Removed { animal: id });
    }

    /// zombie.characters.animals.IsoAnimal.delete
    pub fn delete(&mut self, id: Key) {
        self.remove_from_world(id);
        self.m(id).deleted = true;
    }

    /// zombie.characters.animals.IsoAnimal.remove
    pub fn remove(&mut self, id: Key) {
        if let Some(mother) = self.a(id).mother {
            self.remove_baby(mother, id);
        }
        if let Some(player) = self.m(id).attached_player.take() {
            (self.effects).push(Effect::Detached { player, animal: id });
        }
        self.delete(id);
    }

    /// Drops the deleted animals and every handle to them, once nothing of the tick can hold one
    pub fn sweep(&mut self) {
        let gone: Vec<Key> = self
            .iter()
            .filter(|(_, a)| a.deleted)
            .map(|(k, _)| k)
            .collect();
        if gone.is_empty() {
            return;
        }
        self.map.retain(|_, a| !a.deleted);
        let is_gone = |w: Option<Who>| matches!(w, Some(Who::Animal(k)) if gone.contains(&k));
        for a in self.map.values_mut() {
            for target in [
                &mut a.spotted_chr,
                &mut a.alerted_chr,
                &mut a.atk_target,
                &mut a.fighting_opponent,
                &mut a.attacked_by,
            ] {
                if is_gone(*target) {
                    *target = None;
                }
            }
            if a.mother.is_some_and(|m| gone.contains(&m)) {
                a.mother = None;
            }
            if let Some(babies) = &mut a.babies {
                babies.retain(|k| !gone.contains(k));
            }
            a.animal_to_inseminate.retain(|k| !gone.contains(k));
            a.behavior.forget(&gone);
        }
        for zone in &mut self.zones {
            zone.animals.retain(|k| !gone.contains(k));
        }
        for hutch in self.hutches.values_mut() {
            hutch.forget(&gone);
        }
    }

    /// Takes an animal out for good (it goes to a save, an item or a corpse)
    pub fn take(&mut self, id: Key) -> Option<LiveAnimal> {
        self.map.get(&id)?;
        self.delete(id);
        let taken = self.map.remove(&id)?;
        // the handles to it are dropped by the same rules
        self.map.insert(id, LiveAnimal::new(taken.animal.clone()));
        self.m(id).deleted = true;
        self.sweep();
        Some(taken)
    }

    /// zombie.characters.animals.IsoAnimal.setMother
    pub fn set_mother(&mut self, id: Key, mom: Key) {
        let animal_id = self.a(id).animal.animal_id;
        let mom_id = self.a(mom).animal.animal_id;
        let a = self.m(id);
        a.mother = Some(mom);
        a.animal.mother = Some(mom_id);
        let babies = self.a(mom).babies.clone().unwrap_or_default();
        let same = babies
            .iter()
            .position(|k| *k == id || self.a(*k).animal.animal_id == animal_id);
        let babies = self.m(mom).babies.get_or_insert_with(Vec::new);
        if let Some(i) = same {
            babies.remove(i);
        }
        babies.push(id);
    }

    /// zombie.characters.animals.IsoAnimal.removeBaby
    pub fn remove_baby(&mut self, mother: Key, baby: Key) {
        if let Some(babies) = self.get_mut(mother).and_then(|m| m.babies.as_mut()) {
            babies.retain(|k| *k != baby);
        }
    }

    /// zombie.characters.animals.IsoAnimal.reattachBackToMom
    fn reattach_back_to_mom(&mut self, id: Key, cx: &Cx) {
        let a = self.a(id);
        if let Some(vehicle) = a.vehicle.filter(|_| a.animal.attach_back_to_mother > 0) {
            let back_to = a.animal.attach_back_to_mother;
            let mom = self
                .iter()
                .find(|(_, m)| m.vehicle == Some(vehicle) && m.animal.animal_id == back_to);
            if let Some((mom, _)) = mom {
                self.set_mother(id, mom);
            }
        }
        if !self.a(id).exists() {
            return;
        }
        let mother_exists =
            (self.a(id).mother).is_some_and(|m| self.get(m).is_some_and(LiveAnimal::exists));
        let mult = cx.mult();
        let a = self.m(id);
        if a.animal.attach_back_to_mother == 0 && !mother_exists && a.animal.mother_id > 0 {
            a.animal.attach_back_to_mother = a.animal.mother_id;
        }
        if a.animal.attach_back_to_mother > 0 && a.vehicle.is_none() {
            if a.attach_back_to_mother_timer < 50.0 {
                a.attach_back_to_mother_timer += mult;
                return;
            }
            a.attach_back_to_mother_timer = 0.0;
            for zone in self.a(id).connected_d_zone.clone() {
                if self.find_mother_and_attach(id, &self.animals_in_zone(zone)) {
                    return;
                }
            }
            let all: Vec<Key> = self
                .iter()
                .filter(|(_, a)| a.in_world)
                .map(|(k, _)| k)
                .collect();
            self.find_mother_and_attach(id, &all);
        }
    }

    /// zombie.characters.animals.IsoAnimal.findMotherAndAttach
    fn find_mother_and_attach(&mut self, id: Key, animals: &[Key]) -> bool {
        let back_to = self.a(id).animal.attach_back_to_mother;
        let found = animals
            .iter()
            .find(|k| self.get(**k).is_some_and(|a| a.animal.animal_id == back_to));
        let Some(mom) = found.copied() else {
            return false;
        };
        self.set_mother(id, mom);
        let a = self.m(id);
        a.animal.attach_back_to_mother = 0;
        a.animal.mother_id = back_to;
        true
    }

    /// zombie.characters.animals.IsoAnimal.checkZone
    pub fn check_zone(&mut self, id: Key, cx: &mut Cx) {
        let mult = cx.mult();
        let a = self.m(id);
        if a.zone_check_timer > 0.0 {
            a.zone_check_timer -= mult;
            return;
        }
        a.zone_check_timer = 2000.0;
        let zone = self.zone_at(self.a(id).tile());
        self.set_d_zone(id, zone);
        let connected = zone.map_or_else(Vec::new, |z| self.all_d_zones(Vec::new(), z, None));
        let a = self.m(id);
        a.connected_d_zone = connected;
        if !a.connected_d_zone.is_empty() {
            a.animal.set_wild(false, cx.rand);
        }
        // updateZoneAcceptance
        if !a.connected_d_zone.is_empty() && a.zone_acceptance < 100.0 {
            a.zone_acceptance += mult / 1000.0;
            if a.zone_acceptance > 100.0 {
                a.zone_acceptance = 100.0;
            }
        }
    }

    /// zombie.characters.animals.IsoAnimal.setDZone
    pub fn set_d_zone(&mut self, id: Key, zone: Option<zones::ZoneId>) {
        let old = std::mem::replace(&mut self.m(id).d_zone, zone);
        if let Some(old) = self.zones.iter_mut().find(|z| Some(z.id) == old) {
            old.animals.retain(|k| *k != id);
        }
        if let Some(new) = self.zones.iter_mut().find(|z| Some(z.id) == zone) {
            if !new.animals.contains(&id) {
                new.animals.push(id);
            }
        }
    }

    /// zombie.characters.animals.IsoAnimal.getRandomSquareInZone: `None` also for a square not loaded
    pub fn get_random_square_in_zone(&self, id: Key, cx: &mut Cx) -> Option<Square> {
        let connected = &self.a(id).connected_d_zone;
        if connected.is_empty() {
            return None;
        }
        let i = cx.rand.next_range(0, connected.len() as i32) as usize;
        let zone = self.zone(connected[i])?;
        // DesignationZone.getRandomSquare
        let x = cx.rand.next_range(zone.x + 1, zone.x + zone.w - 1);
        let y = cx.rand.next_range(zone.y + 1, zone.y + zone.h - 1);
        Some((x, y, zone.z)).filter(|sq| cx.ground.loaded(*sq))
    }

    /// zombie.characters.animals.IsoAnimal.stopAllMovementNow
    pub fn stop_all_movement_now(&mut self, id: Key, cx: &mut Cx) {
        let a = self.m(id);
        a.moving = false;
        a.reset_path();
        self.change_state(id, AnimalState::Idle, cx);
        self.reset_eating_check(id);
    }

    /// zombie.characters.animals.IsoAnimal.cancelLuring (the player's `luredAnimals` are those whose `lured_by` is it)
    pub fn cancel_luring(&mut self, id: Key, cx: &mut Cx) {
        self.stop_all_movement_now(id, cx);
        let a = self.m(id);
        a.lured_by = None;
        a.walk_to_char_luring = false;
        a.lured_start_timer = -1.0;
    }

    /// zombie.characters.animals.IsoAnimal.updateLured
    fn update_lured(&mut self, id: Key, cx: &mut Cx) {
        let Some(player) = self.a(id).lured_by else {
            return;
        };
        let person = cx.ground.person(Who::Player(player));
        if !person.is_some_and(|p| p.luring) {
            self.cancel_luring(id, cx);
        } else if self.a(id).walk_to_char_luring {
            if !self.a(id).is_animal_moving() {
                self.m(id).set_running(false);
                self.path_to_character(id, Who::Player(player), cx);
            }
        } else {
            let a = self.m(id);
            if a.lured_start_timer > -1.0 {
                a.lured_start_timer -= 1.0;
                if a.lured_start_timer == 0.0 {
                    a.walk_to_char_luring = true;
                }
            }
        }
    }

    /// zombie.characters.animals.IsoAnimal.updateStress
    pub fn update_stress(&mut self, id: Key, cx: &mut Cx) {
        if self.a(id).animal.wild {
            return;
        }
        let mult = cx.mult();
        let mut inc_stress = true;
        if let Some(p) = self.a(id).held_by {
            let person = cx.ground.person(Who::Player(p));
            let a = &mut self.m(id).animal;
            a.change_stress(-(mult / 3000.0));
            if let Some(p) = person {
                a.add_acceptance(p.online_id, p.perks.husbandry, mult / 10000.0, cx.rand);
            }
        }
        if (self.a(id).vehicle).is_some_and(|v| cx.ground.vehicle_speed(v) > 5.0) {
            self.m(id).animal.change_stress(mult / 50000.0);
            inc_stress = false;
        }
        if self.a(id).hunger() > 0.8 || self.a(id).thirst() > 0.8 {
            self.m(id).animal.change_stress(mult / 50000.0);
            inc_stress = false;
        }
        if self.a(id).should_animal_stress_above_ground() {
            self.m(id).animal.change_stress(mult / 10000.0);
            inc_stress = false;
        }
        let in_rain = self.a(id).animal.adef.stress_under_rain && cx.tick.env.raining;
        if in_rain && (self.a(id).current).is_some_and(|sq| !cx.ground.have_roof(sq)) {
            self.m(id).animal.change_stress(mult / 40000.0);
            inc_stress = false;
        }
        if inc_stress {
            self.m(id).animal.change_stress(-(mult / 5500.0));
        }
    }

    /// zombie.characters.animals.IsoAnimal.checkTreeExists
    fn check_tree_exists(&mut self, id: Key, cx: &Cx) {
        let a = self.m(id);
        let Some((x, y)) = a.animal.data.attached_tree else {
            return;
        };
        let sq = (x, y, pz_math::fastfloor(a.animal.z));
        if cx.ground.loaded(sq) && !cx.ground.can_attach_animal(sq) {
            a.animal.data.attached_tree = None;
            a.animal.attach_back_to_tree = None;
        }
    }

    /// zombie.characters.animals.IsoAnimal.reattachToTree
    fn reattach_to_tree(&mut self, id: Key, cx: &Cx) {
        let a = self.m(id);
        if let (Some((x, y)), Some(sq)) = (a.animal.attach_back_to_tree, a.current) {
            let tree = (x, y, sq.2);
            if cx.ground.loaded(tree) && cx.ground.can_attach_animal(tree) {
                a.animal.data.attached_tree = Some((x, y));
                a.animal.attach_back_to_tree = None;
            }
        }
    }

    /// zombie.characters.animals.IsoAnimal.respondToSound
    fn respond_to_sound(&mut self, id: Key, cx: &mut Cx) {
        let a = self.m(id);
        if a.last_sound.is_some() {
            a.time_since_flee_from_sound -= cx.mult();
            if a.time_since_flee_from_sound > 0.0 && a.is_animal_moving() {
                return;
            }
            a.moving = false;
            a.last_sound = None;
        }
        let at = (a.animal.x, a.animal.y, a.animal.z);
        let wild = a.animal.wild;
        let Some(sound) = cx.ground.sound_heard(at, wild) else {
            return;
        };
        if sound.attract <= 0.0 || sound.from_device || !wild && sound.from_vehicle {
            return;
        }
        let caller = sound.player.map(Who::Player);
        if let Some(p) = caller
            .and_then(|w| cx.ground.person(w))
            .filter(|p| p.call_out)
        {
            let accepted = (self.m(id).animal).get_player_acceptance(p.online_id, cx.rand);
            if accepted >= MIN_PLAYER_ACCEPTANCE_FOR_SOUND {
                let to = [p.x, p.y, p.z].map(pz_math::fastfloor);
                self.path_to_location(id, (to[0], to[1], to[2]), cx);
                return;
            }
        }
        let a = self.m(id);
        a.last_sound = Some(sound);
        a.time_since_flee_from_sound = 2000.0 * sound.radius as f32;
        let mut away = Vector2::new(at.0 - sound.x as f32, at.1 - sound.y as f32);
        let mut flee_distance = (sound.radius + 10) as f32;
        if wild {
            flee_distance = sound.radius as f32 * 3.0 + 20.0;
            a.alerted = false;
            a.behavior.last_alerted = 1000.0;
        }
        away.set_length(flee_distance - away.get_length());
        let (go_x, go_y) = (pz_math::fastfloor(away.x), pz_math::fastfloor(away.y));
        a.animal.change_stress(sound.radius as f32 * 0.05);
        a.set_running(true);
        let (x, y, z) = a.tile();
        self.path_to_location(id, (x + go_x, y + go_y, z), cx);
    }

    /// zombie.characters.animals.IsoAnimal.canGoThere
    pub fn can_go_there(&self, id: Key, sq: Square, cx: &Cx) -> bool {
        let a = self.a(id);
        let Some(current) = a.current else {
            return false;
        };
        if cx.ground.is_blocked_to(sq, current) || cx.ground.is_window_to(sq, current) {
            return false;
        }
        let player = (a.attached_player).and_then(|p| cx.ground.person(Who::Player(p))?.square);
        // IsoGridSquare.DistTo is the Manhattan distance
        if player.is_some_and(|p| distance_manhatten(centre(sq), centre(p)) > ROPE_LENGTH) {
            return false;
        }
        !(a.animal.data.attached_tree)
            .is_some_and(|(x, y)| distance_to(centre((x, y, 0)), centre(sq)) > ROPE_LENGTH)
    }

    /// zombie.characters.animals.IsoAnimal.pathToCharacter
    pub fn path_to_character(&mut self, id: Key, target: Who, cx: &mut Cx) {
        let Some(t) = self.person(target, cx) else {
            return;
        };
        let a = self.a(id);
        if let Some(p) = (a.attached_player).and_then(|p| cx.ground.person(Who::Player(p))) {
            if distance_to((p.x, p.y), (t.x, t.y)) > ROPE_LENGTH {
                return;
            }
        }
        if (a.animal.data.attached_tree)
            .is_some_and(|(x, y)| distance_to(centre((x, y, 0)), (t.x, t.y)) > ROPE_LENGTH)
        {
            return;
        }
        let a = self.m(id);
        let from = (a.animal.x, a.animal.y, a.animal.z);
        a.path.path_to_character(from, [t.x, t.y, t.z]);
        self.path_to_aux(id, (t.x, t.y, t.z), cx);
    }

    /// zombie.characters.animals.IsoAnimal.pathToLocation
    pub fn path_to_location(&mut self, id: Key, (x, y, z): Square, cx: &mut Cx) {
        let a = self.a(id);
        let player = (a.attached_player).and_then(|p| cx.ground.person(Who::Player(p))?.square);
        // IsoGridSquare.DistToProper(int, int) is the Manhattan distance
        if player.is_some_and(|p| distance_manhatten(centre((x, y, z)), centre(p)) > ROPE_LENGTH) {
            return;
        }
        if (a.animal.data.attached_tree)
            .is_some_and(|(tx, ty)| distance_to(centre((tx, ty, 0)), centre((x, y, z))) > 15.0)
        {
            return;
        }
        let a = self.m(id);
        let from = (a.animal.x, a.animal.y, a.animal.z);
        a.path.path_to_location(from, x, y, z);
        // without the 0.5 of IsoGameCharacter.pathToLocation
        self.path_to_aux(id, (x as f32, y as f32, z as f32), cx);
    }

    /// zombie.characters.IsoGameCharacter.pathToAux of an animal (`isLocalPlayer`): the flags are 2 and 4, without
    /// the 1 (windows) of a person
    fn path_to_aux(&mut self, id: Key, (x, y, z): (f32, f32, f32), cx: &mut Cx) {
        let mut line_clear = true;
        let at = self.a(id).at();
        let (xi, yi, zi) = (
            pz_math::fastfloor(x),
            pz_math::fastfloor(y),
            pz_math::fastfloor(z),
        );
        if zi == self.a(id).tile().2
            && distance_manhatten((x, y), at) <= 30.0
            && cx.ground.chunk_loaded(xi, yi)
        {
            line_clear = !cx.ground.line_collides(at, (x, y), zi, 2 | 4);
        }
        if line_clear {
            let stairs = (self.a(id).current).and_then(|sq| cx.ground.stairs(sq, (xi, yi, zi)));
            if stairs == Some(false) {
                line_clear = false;
            }
        }
        let a = self.m(id);
        a.set_bool("bPathfind", !line_clear);
        a.moving = line_clear;
    }

    /// zombie.characters.animals.IsoAnimal.pathToTrough
    pub fn path_to_trough(&mut self, id: Key, trough: Square, cx: &mut Cx) {
        let (tx, ty, tz) = trough;
        let around = [
            (tx, ty - 1, tz),
            (tx, ty + 1, tz),
            (tx - 1, ty, tz),
            (tx + 1, ty, tz),
        ];
        if around.iter().any(|sq| !cx.ground.loaded(*sq)) {
            return;
        }
        let [mut sq1, mut sq2, mut sq3, mut sq4] = around;
        if !cx.ground.trough_north(trough) {
            (sq3, sq4) = (sq1, sq2);
            sq1 = (tx + 1, ty, tz);
            sq2 = (tx - 1, ty, tz);
        }
        let free = |sq: Square| {
            cx.ground.is_free(sq, false)
                && !cx.ground.is_wall_to(sq, trough)
                && !cx.ground.is_window_to(sq, trough)
        };
        let at = self.a(id).at();
        let near = |a: Square, b: Square| distance_to(centre(a), at) < distance_to(centre(b), at);
        let mut choosen = None;
        for (a, b) in [(sq1, sq2), (sq3, sq4)] {
            if choosen.is_none() {
                let (a_free, b_free) = (free(a), free(b));
                if a_free && (near(a, b) || !b_free) {
                    choosen = Some(a);
                }
                if b_free && (near(b, a) || !a_free) {
                    choosen = Some(b);
                }
            }
        }
        if let Some(sq) = choosen {
            if !cx.ground.is_free(sq, false) {
                // as in the original, a trough is only added again when it is already there
                if self.a(id).ignored_trough.contains(&trough) {
                    self.m(id).ignored_trough.push(trough);
                }
                return;
            }
            let near_enough = self.a(id).animal.adef.dist_to_eat < 1.0;
            self.path_to_location(id, if near_enough { trough } else { sq }, cx);
        }
    }

    /// zombie.characters.animals.IsoAnimal.pathFailed
    pub fn path_failed(&mut self, id: Key, cx: &mut Cx) {
        let a = self.m(id);
        let troughs = [
            a.eat_from_trough,
            a.drink_from_trough,
            a.behavior.behavior_object.and_then(|o| o.trough()),
        ];
        a.ignored_trough.extend(troughs.into_iter().flatten());
        self.stop_all_movement_now(id, cx);
    }

    /// zombie.characters.animals.IsoAnimal.animalShouldThump
    fn animal_should_thump(&mut self, id: Key, cx: &Cx) -> bool {
        let a = self.m(id);
        if !a.animal.adef.can_thump {
            return false;
        }
        if a.attacked_by.is_some() {
            return true;
        }
        if a.thirst() >= 0.9 || a.hunger() >= 0.9 {
            if a.thump_delay == 0.0 {
                return true;
            }
            a.thump_delay -= cx.mult();
            if a.thump_delay < 0.0 {
                a.thump_delay = 0.0;
            }
        } else {
            a.thump_delay = 20_000.0;
        }
        a.animal.stress_level >= 80.0
    }

    /// zombie.characters.animals.IsoAnimal.tryThump
    pub fn try_thump(&mut self, id: Key, square: Option<Square>, cx: &Cx) -> bool {
        if self.a(id).is_animal_attacking() || !self.animal_should_thump(id, cx) {
            return false;
        }
        let a = self.a(id);
        if !a.is_animal_moving() {
            return false;
        }
        let feeler = square.or_else(|| self.feeler_tile(id, 0.8, cx));
        let (Some(feeler), Some(current)) = (feeler, self.a(id).current) else {
            return false;
        };
        let Some(target) = cx.ground.thumpable_between(current, feeler) else {
            return false;
        };
        let a = self.m(id);
        a.thump_target = Some(target);
        a.path.cancel_request();
        true
    }

    /// zombie.characters.animals.IsoAnimal.updateLOS: whom the animal sees, in the order of the cell's list
    fn update_los(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        for who in cx.ground.people() {
            let Some(p) = cx.ground.person(who) else {
                continue;
            };
            let a = self.a(id);
            if p.grapple_only || (p.z - a.animal.z).abs() > 1.0 || p.square.is_none() {
                continue;
            }
            let dist = distance_to((p.x, p.y), a.at());
            let seen = match who {
                Who::Zombie(_) => true,
                Who::Player(_) => !p.invisible && !p.ghost,
                Who::Animal(_) => false,
            };
            if seen {
                self.spotted(id, who, dist, cx)?;
            }
        }
        Ok(())
    }

    /// zombie.characters.animals.IsoAnimal.alertOtherAnimals
    pub fn alert_other_animals(&mut self, id: Key, alert: bool) {
        let (x, y, z) = {
            let a = &self.a(id).animal;
            (a.x as i32, a.y as i32, pz_math::fastfloor(a.z))
        };
        let (alerted, spotted) = (self.a(id).alerted_chr, self.a(id).spotted_chr);
        for other in self.keys() {
            let o = self.m(other);
            let Some(sq) = o.current.filter(|_| other != id) else {
                continue;
            };
            let near = (x - 5..x + 5).contains(&sq.0) && (y - 5..y + 5).contains(&sq.1);
            if !near || sq.2 != z {
                continue;
            }
            if o.animal.adef.can_be_alerted && o.behavior.last_alerted <= 0.0 && alert {
                o.alerted = true;
                o.alerted_chr = alerted;
            } else {
                o.spotted_chr = spotted;
            }
        }
    }

    /// zombie.characters.animals.IsoAnimal.HitByAnimal
    pub fn hit_by_animal(&mut self, id: Key, by: Key, ignore_damage: bool, cx: &mut Cx) {
        let damage = self.a(by).animal.calc_damage();
        let a = self.m(id);
        a.hit_reaction = Some("default".into());
        if !ignore_damage {
            let loss = a.animal.get_health_loss(Some(0.04));
            a.animal.set_health(a.animal.health - damage * loss);
            if let Some(sq) = a.current {
                self.blood_splats(sq, 10, 8, cx);
            }
        }
        if self.a(id).is_dead() {
            if let Some(Who::Animal(other)) = self.a(id).fighting_opponent {
                if let Some(other) = self.get_mut(other) {
                    other.fighting_opponent = None;
                }
            }
            self.m(id).fighting_opponent = None;
        }
    }

    /// `count` calls of `addBloodSplat(x + Next(-0.8, 0.8), y + Next(-0.8, 0.8), z, Next(kinds))`
    fn blood_splats(&mut self, sq: Square, count: i32, kinds: i32, cx: &mut Cx) {
        for _ in 0..count {
            let x = sq.0 as f32 + cx.rand.next_float(-0.8, 0.8);
            let y = sq.1 as f32 + cx.rand.next_float(-0.8, 0.8);
            let kind = cx.rand.next(kinds);
            self.effects.push(Effect::Blood {
                x,
                y,
                z: sq.2 as f32,
                kind,
            });
        }
    }

    /// zombie.characters.animals.IsoAnimal.hitConsequences: `wielder` is null for the predator of the catch-up
    pub fn hit_consequences(
        &mut self,
        id: Key,
        wielder: Option<Who>,
        ignore_damage: bool,
        damage: f32,
        cx: &mut Cx,
    ) -> Result<(), String> {
        let a = self.m(id);
        if !ignore_damage {
            let loss = a.animal.get_health_loss(Some(0.025));
            a.animal.set_health(a.animal.health - damage * loss);
        }
        if a.animal.wild && !ignore_damage {
            a.behavior.wild_and_hurt = true;
            let max = a.animal.adef.wild_flee_time_until_dead_timer;
            let mut timer = cx.rand.next_float(max / 2.0, max);
            let wielder = wielder.ok_or("java.lang.NullPointerException: IsoGameCharacter")?;
            let aiming = (cx.ground.person(wielder)).map_or(0, |p| p.perks.aiming);
            timer /= 1.0 + aiming as f32 / 10.0;
            a.behavior.wild_drop_dead_timer = timer;
        }
        if !ignore_damage {
            self.effects.push(Effect::BloodFloorBig { animal: id });
        }
        let a = self.m(id);
        a.attacked_by = wielder;
        a.attacked_timer = cx.tick.env.calendar_millis;
        a.hit_reaction = Some("hitreact".into());
        if let Some(Who::Player(_)) = wielder.filter(|_| a.animal.health <= 0.0) {
            self.killed(id, wielder, cx)?;
        }
        let stress = cx.rand.next_range(20, 40) as f32;
        self.m(id).animal.stress_level += stress;
        Ok(())
    }

    /// zombie.characters.animals.IsoAnimal.killed: the others of its zones take fright
    pub fn killed(&mut self, id: Key, by: Option<Who>, cx: &mut Cx) -> Result<(), String> {
        let Some(zone) = self
            .a(id)
            .d_zone
            .filter(|_| self.a(id).animal.health <= 0.0)
        else {
            return Ok(());
        };
        let by = by.and_then(|w| self.person(w, cx).map(|p| (w, p)));
        for other in self.animals_connected(zone) {
            let stress = cx.rand.next_float(10.0, 30.0);
            self.m(other).animal.change_stress(stress);
            if let Some((_, p)) = &by {
                if self.dist_to_proper(other, p) < 10.0 {
                    self.force_flee_from_chr(other, (p.x, p.y), cx)?;
                }
            }
        }
        Ok(())
    }

    /// zombie.characters.animals.IsoAnimal.climbOverFence
    pub fn climb_over_fence(&mut self, id: Key, dir: IsoDirections, cx: &Cx) -> Result<(), String> {
        if self.a(id).current.is_some() && !self.a(id).vars.bool("ClimbFence") {
            self.climb_set_params(id, dir, cx)?;
            self.m(id).set_bool("ClimbFence", true);
        }
        Ok(())
    }

    /// zombie.characters.animals.IsoAnimal.update, then the state machine and the animation (`IsoGameCharacter
    /// .update` and `postupdate`), for one animal
    pub fn update(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        if self.a(id).animal.on_hook {
            // reattachBackToHook and ensureCorrectSkin are the host's, which holds the hook and the model
            return self.update_animation(id, cx);
        }
        if self.a(id).vars.bool("bPathfind") && self.a(id).state != AnimalState::PathFind {
            self.change_state(id, AnimalState::PathFind, cx);
        }
        if self.a(id).current.is_some() {
            self.do_deferred_movement(id);
        }
        if !self.a(id).is_dead() {
            self.update_internal(id, cx)?;
            if let Some(a) = self.get_mut(id) {
                a.turn_delta = if cx.mult() > 10.0 {
                    1.0
                } else {
                    a.animal.adef.turn_delta
                };
            }
        }
        if self.a(id).deleted {
            return Ok(());
        }
        self.execute_state(id, cx)?;
        self.postupdate(id, cx)?;
        self.update_animation(id, cx)
    }

    /// zombie.characters.animals.IsoAnimal.updateInternal
    fn update_internal(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        if self.a(id).animal.from_meta {
            return Ok(());
        }
        self.update_behavior(id, cx)?;
        self.update_data(id, cx)?;
        if self.a(id).is_dead() || self.a(id).deleted {
            return Ok(());
        }
        let a = self.m(id);
        a.width = a.animal.adef.collision_size * a.animal.data.size;
        self.separate(id, cx);
        self.check_tree_exists(id, cx);
        self.reattach_to_tree(id, cx);
        self.check_zone(id, cx);
        self.reattach_back_to_mom(id, cx);
        self.respond_to_sound(id, cx);
        let a = self.m(id);
        if a.animal.pet_timer > 0.0 {
            a.animal.pet_timer -= cx.mult();
            if a.animal.pet_timer < 0.0 {
                a.animal.pet_timer = 0.0;
            }
        }
        self.update_stress(id, cx);
        self.update_lured(id, cx);
        self.try_thump(id, None, cx);
        self.update_los(id, cx)?;
        // `super.update()`: IsoGameCharacter counts the delay of the idle state down
        self.m(id).animal.state_event_delay_timer -= cx.tick.thirty_fps_multiplier;
        Ok(())
    }

    /// One tick of every animal in the world, then of the hutches and the zones. An error in one animal is returned
    /// and does not stop the others.
    pub fn tick(&mut self, cx: &mut Cx) -> Vec<String> {
        let mut errors = Vec::new();
        for id in self.keys() {
            if self.get(id).is_some_and(|a| a.in_world && !a.deleted) {
                if let Err(e) = self.update(id, cx) {
                    let kind = self.a(id).animal.kind.clone().unwrap_or_default();
                    errors.push(format!("{kind}: {e}"));
                }
            }
        }
        for sq in self.hutches.keys().copied().collect::<Vec<_>>() {
            if let Err(e) = self.update_hutch(sq, cx) {
                errors.push(format!("IsoHutch: {e}"));
            }
        }
        if let Err(e) = self.update_zones(cx) {
            errors.push(format!("DesignationZone: {e}"));
        }
        self.sweep();
        errors.append(&mut self.state_errors);
        errors
    }
}

#[cfg(test)]
mod tests;
