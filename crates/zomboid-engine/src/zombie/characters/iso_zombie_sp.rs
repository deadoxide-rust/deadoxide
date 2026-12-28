//! zombie.characters.IsoZombie in the single-player game (`GameServer.server` false), as far as a zombie with a target
//! or a wander goal needs it: the variables `registerVariableCallbacks` registers (read lazily, as the original's
//! callback slots are), `updateInternal`, `postUpdateInternal`/`postUpdateAnimating`, `StateMachine.changeState` and the
//! AI states in `zombie::ai::states`.
//!
//! How the original runs headless (measured, oracle `zombieai`): the dedicated-server harness with `GameServer.server`
//! set false before the zombie is built, a player stand-in (an `IsoPlayer` the camera follows) and an `IsoChunkMap`
//! over the loaded chunks, then `preupdate(); update(); postupdate()` per tick.
//!
//! NOT PORTED (UNKNOWN, each carried as an `Err` or a labelled assumption): the deferred (root) movement of the
//! animation tracks and so any walking (`doDeferredMovement`), `separate`, `ensureOnTile`, `RespondToSound` (assumed:
//! no world sound exists), `ZombieGroupManager.update` (a lone zombie), the Lua event `OnZombieUpdate`, line of
//! sight (`canSeeTarget` is false: the squares' `couldSee` is never computed headless; a scenario can force it with
//! `SinglePlayerWorld.could_see`), vehicles.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::action::action_context::ActionContext;
use super::iso_zombie::{IsoZombie, ZombieAnim, ZombieState, ZombieWorld, ANIM_EVENT_HANDLERS};
use super::player_landing::{FallDamage, FallSeverity};
use crate::java::{self, Random};
use crate::zombie::ai::states::attack_state::Bite;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::advancedanimation::advanced_animator::{AnimatorOwner, Env};
use crate::zombie::core::skinnedmodel::advancedanimation::anim_event::{
    AnimEvent, AnimEventKind, AnimEventTime,
};
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_reference::AnimationVariableReference;
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::{
    AnimationVariableSlot, SlotValue,
};
use crate::zombie::core::skinnedmodel::advancedanimation::i_animation_variable_source::IAnimationVariableSource;
use crate::zombie::core::skinnedmodel::animation::animation_player::{
    vector2_get_direction, AnimationPlayer,
};
use crate::zombie::core::skinnedmodel::animation::animation_track::AnimationTrack;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::game_sounds::GameSounds;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::pathfind::collide_with_obstacles::CollidingVehicle;
use crate::zombie::util::string_utils;

/// java.lang.Boolean.parseBoolean: true for the text "true" in any case, false for null
fn parse_boolean(v: Option<&str>) -> bool {
    v.is_some_and(|t| java::equals_ignore_case(t, "true"))
}

/// zombie.characters.IsoPlayer, as much as a zombie reads of the player it targets.
#[derive(Clone, Debug)]
pub struct PlayerStandIn {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// `getWidth()`: the `IsoMovingObject` default (0.24), measured through `distancetotarget`
    pub width: f32,
    /// `getHealth()` (nothing in the ported states changes it: the attack's bite is not ported)
    pub health: f32,
    /// `isCriticalHit()`: the wielder's critical hit flag a melee hit reads (set before the hit)
    pub critical_hit: bool,
    /// `isDead()`: set by the bite that kills the player (the tick's later reads see it)
    pub dead: Rc<std::cell::Cell<bool>>,
}

/// Preserve the source order in the snapshot, plus O(1) membership.
#[derive(Clone, Debug, Default)]
pub struct LoadedChunks {
    ordered: Rc<[(i32, i32)]>,
    membership: Rc<std::collections::HashSet<(i32, i32)>>,
}
impl FromIterator<(i32, i32)> for LoadedChunks {
    fn from_iter<T: IntoIterator<Item = (i32, i32)>>(iter: T) -> Self {
        let ordered: Rc<[(i32, i32)]> = iter.into_iter().collect();
        let membership = Rc::new(ordered.iter().copied().collect());
        Self {
            ordered,
            membership,
        }
    }
}
impl LoadedChunks {
    pub fn iter(&self) -> impl Iterator<Item = &(i32, i32)> {
        self.ordered.iter()
    }
    pub fn contains(&self, p: &(i32, i32)) -> bool {
        self.membership.contains(p)
    }
}
/// Tick snapshot for exact local crowd counts. For small crowds the linear
/// scan is cheaper; large crowds are indexed once, with the original distance
/// predicate still applied to every candidate (including the actor itself).
/// The optional hearing hook of the SP tick (IsoZombie.update's RespondToSound site).
type Hearing<'a> = Option<
    &'a mut dyn FnMut(&mut IsoZombie, &mut ZombieWorld, &dyn GetSquare) -> Result<(), String>,
>;

/// Crowd position indices bucketed by integer cell.
type CrowdBuckets = Rc<std::collections::HashMap<(i32, i32), Vec<usize>>>;

#[derive(Clone, Debug, Default)]
pub struct CrowdPositions {
    positions: Rc<[(f32, f32)]>,
    buckets: Option<CrowdBuckets>,
}
impl FromIterator<(f32, f32)> for CrowdPositions {
    fn from_iter<T: IntoIterator<Item = (f32, f32)>>(iter: T) -> Self {
        let positions: Rc<[(f32, f32)]> = iter.into_iter().collect();
        let buckets = (positions.len() >= 64).then(|| {
            let mut b = std::collections::HashMap::<_, Vec<usize>>::new();
            for (i, &(x, y)) in positions.iter().enumerate() {
                if x.is_finite() && y.is_finite() {
                    b.entry((x.floor() as i32, y.floor() as i32))
                        .or_default()
                        .push(i);
                }
            }
            Rc::new(b)
        });
        Self { positions, buckets }
    }
}
impl From<Vec<(f32, f32)>> for CrowdPositions {
    fn from(value: Vec<(f32, f32)>) -> Self {
        value.into_iter().collect()
    }
}
impl CrowdPositions {
    pub fn count_near(&self, x: f32, y: f32) -> i32 {
        let near = |(px, py): (f32, f32)| {
            let (dx, dy) = (f64::from(px - x), f64::from(py - y));
            ((dx * dx + dy * dy).sqrt() as f32) < 1.5
        };
        if !x.is_finite() || !y.is_finite() {
            return 0;
        }
        if let Some(b) = &self.buckets {
            let (cx, cy) = (x.floor() as i32, y.floor() as i32);
            let mut count = 0;
            for bx in cx.saturating_sub(2)..=cx.saturating_add(2) {
                for by in cy.saturating_sub(2)..=cy.saturating_add(2) {
                    if let Some(ids) = b.get(&(bx, by)) {
                        count += ids.iter().filter(|&&i| near(self.positions[i])).count();
                    }
                }
            }
            count as i32
        } else {
            self.positions.iter().copied().filter(|&p| near(p)).count() as i32
        }
    }
}
#[cfg(test)]
mod snapshot_perf_tests {
    use super::*;
    #[test]
    fn chunk_membership_and_order_share_snapshots() {
        let chunks: LoadedChunks = [(7, 1), (-1, 4), (2, 3)].into_iter().collect();
        let copy = chunks.clone();
        assert!(Rc::ptr_eq(&chunks.ordered, &copy.ordered));
        assert!(Rc::ptr_eq(&chunks.membership, &copy.membership));
        assert_eq!(
            copy.iter().copied().collect::<Vec<_>>(),
            vec![(7, 1), (-1, 4), (2, 3)]
        );
        assert!(copy.contains(&(-1, 4)));
        assert!(!copy.contains(&(0, 4)));
    }
    #[test]
    fn indexed_crowd_matches_exact_native_distance() {
        let points: Vec<_> = (-12..12)
            .flat_map(|x| (-12..12).map(move |y| (x as f32 * 0.31, y as f32 * 0.27)))
            .chain([(0., 0.), (1.5, 0.), (f32::NAN, 0.)])
            .collect();
        let crowd: CrowdPositions = points.iter().copied().collect();
        let linear = CrowdPositions {
            positions: points.into(),
            buckets: None,
        };
        assert!(crowd.buckets.is_some());
        assert!(Rc::ptr_eq(&crowd.positions, &crowd.clone().positions));
        for x in -15..15 {
            for y in -15..15 {
                let (x, y) = (x as f32 * 0.19, y as f32 * 0.21);
                assert_eq!(crowd.count_near(x, y), linear.count_near(x, y));
            }
        }
    }
}

/// The single-player world a zombie lives in: the one player, the chunks of its `IsoChunkMap` (chunk coordinates,
/// `x / 8`, `y / 8`) and the tile property aliases the squares' floor and slope tests need.
#[derive(Clone, Debug)]
pub struct SinglePlayerWorld {
    pub player: PlayerStandIn,
    /// the corpses a zombie may eat
    pub bodies: Rc<[super::iso_zombie_eat::EatableBody]>,
    /// whether the player could see the squares (`isCouldSee`): the lighting a headless run never computes, so false
    /// unless a scenario forces it
    pub could_see: bool,
    /// `Core.soundDisabled` (an eating zombie draws for its sound only with sound)
    pub sound_disabled: bool,
    /// the clothing items of the damage textures `DamageModelDefinitions` puts on a zombie, by script item name
    pub damage_assets: Rc<std::collections::HashMap<String, super::iso_zombie_hit::DamageAsset>>,
    /// `SandboxOptions.instance.clothingDegradation.getValue()` (1..4): the intensity draws of `addBlood`
    pub clothing_degradation: i32,
    pub loaded_chunks: LoadedChunks,
    pub alias: Rc<TilePropertyAliasMap>,
    /// the loaded tile sprites (`IsoObject.isBush` reads the sprite's tileset name and properties)
    pub sprites: Rc<IsoSpriteManager>,
    /// the zombie's `IsoMovingObject.getID()`: the scenario's second moving object (the player stand-in is the first)
    pub zombie_object_id: i32,
    /// `GameSounds` after `ScriptManager.Load`: the sounds a `PlaySound` animation event picks a clip of (`None`: the
    /// sound scripts are not loaded and such an event is an `Err`)
    pub game_sounds: Option<Rc<GameSounds>>,
    /// `SandboxOptions.instance.bloodLevel.getValue()` (1..5, default 3): the blood and giblets of a kill
    pub blood_level: i32,
    /// The corpses `IsoDeadBody(died)` made, in order (the original puts them on the square's static moving objects)
    pub corpses: Rc<Vec<super::iso_zombie_kill::Corpse>>,
    /// the thumped doors and windows, and the changes the squares are to take after the tick
    pub thump: super::iso_zombie_thump::SharedThumpWorld,
    /// `SandboxOptions.instance.lore.thumpNoChasing` and `triggerHouseAlarm`
    pub thump_no_chasing: bool,
    pub trigger_house_alarm: bool,
    /// `SandboxOptions.instance.lore.zombiesFenceLunge`, `fenceThumpersRequired` and `fenceDamageMultiplier`
    pub zombies_fence_lunge: bool,
    pub fence_thumpers_required: i32,
    pub fence_damage_multiplier: f32,
    /// `BrokenFences` and `BentFences` loaded from `BrokenFences.lua` and `BentFences.lua` (`None`: not loaded)
    pub broken_fences: Option<Rc<crate::zombie::iso::broken_fences::BrokenFences>>,
    pub bent_fences: Option<Rc<crate::zombie::iso::bent_fences::BentFences>>,
    /// every tile name `media/lua/server/Items/BentFences.lua` names (`None`: not read, every fence counts as bendable)
    pub bent_fence_tiles: Option<Rc<std::collections::HashSet<String>>>,
    /// the positions of the other zombies of the cell's zombie list that stand by (`getSurroundingThumpers` counts them)
    pub crowd: CrowdPositions,
    /// extra zombies occupying squares in `sq.movingObjects` (`IsoGridSquare.getZombieCount` for `BentFences.getThumpData`)
    pub square_zombies: Rc<[(i32, i32, i32)]>,
    /// Extra attacking zombies for the headless combat probe.
    pub attackers: Vec<(f32, f32)>,
    /// The vehicles of the loaded chunks, which a standing zombie walks around
    pub vehicles: Rc<[CollidingVehicle]>,
    /// the item scripts a broken door or fence drops, each with its `modelIndex` list size (`None`: the item scripts are
    /// not loaded and a door or fence cannot drop items)
    pub dropped_items: Option<Rc<super::iso_zombie_thump::DroppedItems>>,
    /// the physics world the ragdolls live in (`None`: no physics, every fall is an animation)
    pub ragdolls: Option<Rc<crate::zombie::core::physics::ragdoll_builder::RagdollPhysics>>,
}

impl SinglePlayerWorld {
    /// Whether `BentFences` may know the object: its sprite's name is one `BentFences.lua` names (an object whose name
    /// is not there is not a bendable fence).
    pub(crate) fn is_bendable_name(&self, o: &crate::zombie::iso::iso_object::IsoObject) -> bool {
        let Some(name) = o
            .sprite
            .and_then(|s| self.sprites.sprite(s).name.as_deref())
        else {
            return false;
        };
        if let Some(bf) = &self.bent_fences {
            return bf.fence_map.contains_key(name);
        }
        self.bent_fence_tiles
            .as_ref()
            .is_none_or(|t| t.contains(name))
    }

    /// `BentFences` configuration from sandbox options.
    pub(crate) fn bent_fence_config(&self) -> crate::zombie::iso::bent_fences::BentFenceConfig {
        crate::zombie::iso::bent_fences::BentFenceConfig {
            fence_thumpers_required: self.fence_thumpers_required,
            fence_damage_multiplier: self.fence_damage_multiplier,
        }
    }
}

impl SinglePlayerWorld {
    /// `IsoWorld.instance.currentCell.getChunkForGridSquare(x, y, z) != null`
    pub fn has_chunk_for_square(&self, x: i32, y: i32) -> bool {
        self.loaded_chunks
            .contains(&(x.div_euclid(8), y.div_euclid(8)))
    }
}

/// A `GetSquare` over a `&dyn GetSquare` (the squares' generic helpers need a sized type).
pub struct Sq<'a>(pub &'a dyn GetSquare);

impl GetSquare for Sq<'_> {
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.0.get_grid_square(x, y, z)
    }
    fn chunk_min_level(&self, x: i32, y: i32) -> i32 {
        self.0.chunk_min_level(x, y)
    }
}

/// The 169 variables the single-player zombie has at construction (`registerVariableCallbacks` of `IsoGameCharacter`,
/// `BaseGrappleable` and `IsoZombie`, in registration order): name in lower case, slot type and the value read from the
/// original (oracle `zombieai`, the `VAR` lines; "?" is a variable whose getter makes the animation player, which the
/// first animation frame does in the game, so it is not read).
pub const REGISTERED: [(&str, &str, &str); 169] = [
    ("canshovewprimary", "Boolean", "true"),
    ("canshovewsecondary", "Boolean", "true"),
    ("isdraggingcorpse", "Boolean", "false"),
    ("lefthandmask", "String", ""),
    ("righthandmask", "String", ""),
    ("isrendered", "Boolean", "true"),
    ("stateeventdelaytimer", "Float", "0.0"),
    ("hashitreaction", "Boolean", "false"),
    ("hitreaction", "String", ""),
    ("collidetype", "String", "null"),
    ("footinjurytype", "String", ""),
    ("bumptype", "String", ""),
    ("onbed", "Boolean", "false"),
    ("sittingonfurniture", "Boolean", "false"),
    ("sitonground", "Boolean", "false"),
    ("nearwallcrouching", "Boolean", "false"),
    ("canclimbdownrope", "Boolean", "false"),
    ("frombehind", "Boolean", "false"),
    ("fallonfront", "Boolean", "false"),
    ("killedbyfall", "Boolean", "false"),
    ("intrees", "Boolean", "false"),
    ("bumped", "Boolean", "false"),
    ("bumpdone", "Boolean", "false"),
    ("bumpfall", "Boolean", "false"),
    ("bumpfalltype", "String", ""),
    ("bumpstaggered", "Boolean", "false"),
    ("bonfloor", "Boolean", "false"),
    ("isprone", "Boolean", "false"),
    ("isgettingup", "Boolean", "false"),
    ("rangedweaponempty", "Boolean", "false"),
    ("footinjury", "Boolean", "false"),
    ("choptreespeed", "Float", "0.8"),
    ("movedelta", "Float", "1.0"),
    ("turndelta", "Float", "1.0"),
    ("angle", "Float", "-45.000004"),
    ("animangle", "Float", "-45.000004"),
    ("twist", "Float", "0.0"),
    ("targettwist", "Float", "0.0"),
    ("maxtwist", "Float", "15.0"),
    ("shouldertwist", "Float", "0.0"),
    ("excesstwist", "Float", "0.0"),
    ("numtwistbones", "Int", "?"),
    ("anglestepdelta", "Float", "0.0"),
    ("angletwistdelta", "Float", "0.0"),
    ("isturning", "Boolean", "false"),
    ("isturning90", "Boolean", "false"),
    ("isturningaround", "Boolean", "false"),
    ("bmoving", "Boolean", "false"),
    ("beenmovingfor", "Float", "0.0"),
    ("previousstate", "String", "idle"),
    ("momentumscalar", "Float", "0.0"),
    ("hastimedactions", "Boolean", "false"),
    ("isoverencumbered", "Boolean", "false"),
    ("criticalhit", "Boolean", "false"),
    ("bknockeddown", "Boolean", "false"),
    ("bfalling", "Boolean", "false"),
    ("bdead", "Boolean", "false"),
    ("falltime", "Float", "0.0"),
    ("fallspeedseverity", "String", "None"),
    ("bgetupfromknees", "Boolean", "false"),
    ("bgetupfromprone", "Boolean", "false"),
    ("aim", "Boolean", "false"),
    ("baimatfloor", "Boolean", "false"),
    ("aimatflooramount", "Float", "0.0"),
    ("verticalaimangle", "Float", "0.0"),
    ("attackanim", "Boolean", "false"),
    ("shoveanim", "Boolean", "false"),
    ("stompanim", "Boolean", "false"),
    ("isstompanim", "Boolean", "false"),
    ("performinghostileanim", "Boolean", "false"),
    ("firemode", "String", ""),
    ("shouttype", "String", "null"),
    ("shoutitemmodel", "String", "null"),
    ("isanimatingbackwards", "Boolean", "false"),
    ("bdograpple", "Boolean", "false"),
    ("bdocontinuegrapple", "Boolean", "false"),
    ("bisgrappling", "Boolean", "false"),
    ("grappleresult", "String", ""),
    ("sharedgrappletype", "String", ""),
    ("sharedgrappleanimnode", "String", ""),
    ("sharedgrappletime", "Float", "0.0"),
    ("sharedgrapplefraction", "Float", "0.0"),
    ("grappleoffsetforward", "Float", "0.0"),
    ("grappleoffsetbehaviour", "String", "NONE"),
    ("bearingtograppledtarget", "Float", "0.0"),
    ("bbeinggrappled", "Boolean", "false"),
    ("grappledby", "String", ""),
    ("grappledbytype", "String", "None"),
    ("grapplegrabanim", "Boolean", "false"),
    ("grappleanim", "Boolean", "?"),
    ("anygrappleanim", "Boolean", "?"),
    ("grapplethrowoutwindow", "Boolean", "false"),
    ("grapplethrowoverfence", "Boolean", "false"),
    ("grapplethrowintocontainer", "Boolean", "false"),
    ("canragdoll", "Boolean", "?"),
    ("iseditingragdoll", "Boolean", "false"),
    ("isragdoll", "Boolean", "false"),
    ("issimulationactive", "Boolean", "false"),
    ("isupright", "Boolean", "?"),
    ("isonback", "Boolean", "?"),
    ("isragdollfall", "Boolean", "false"),
    ("isvehiclecollision", "Boolean", "false"),
    ("usephysichitreaction", "Boolean", "false"),
    ("useragdollvehiclecollision", "Boolean", "?"),
    ("bheadlookaround", "Boolean", "false"),
    ("lookhorizontal", "Float", "0.0"),
    ("lookvertical", "Float", "0.0"),
    ("hitforce", "Float", "0.0"),
    ("hitdir", "String", "FRONT"),
    ("hitdir.x", "Float", "0.0"),
    ("hitdir.y", "Float", "0.0"),
    ("recoilvarx", "Float", "0.0"),
    ("recoilvary", "Float", "0.0"),
    ("hideequippedhandl", "Boolean", "false"),
    ("hideequippedhandr", "Boolean", "false"),
    ("aimingmode", "String", "NOT_AIMING"),
    ("hastarget", "Boolean", "false"),
    ("isunarmed", "Boolean", "true"),
    ("ismeleeweaponequipped", "Boolean", "false"),
    ("israngedweaponequipped", "Boolean", "false"),
    ("blandlight", "Boolean", "false"),
    ("blandlightmask", "Boolean", "false"),
    ("bhardfall", "Boolean", "false"),
    ("bhardfall2", "Boolean", "false"),
    ("fallimpactseverity", "String", "None"),
    ("bclient", "Boolean", "false"),
    ("bmultiplayer", "Boolean", "false"),
    ("bmovingnetwork", "Boolean", "true"),
    ("hitheadtype", "Int", "0"),
    ("realstate", "String", "idle"),
    ("bisreanimatedforgrappleonly", "Boolean", "false"),
    ("battack", "Boolean", "false"),
    ("isfacingtarget", "Boolean", "false"),
    ("targetseentime", "Float", "0.0"),
    ("battackvehicle", "Boolean", "false"),
    ("beatbodytarget", "Boolean", "false"),
    ("bbecomecrawler", "Boolean", "false"),
    ("bfakedead", "Boolean", "false"),
    ("bhastarget", "Boolean", "false"),
    ("bcanseetarget", "Boolean", "false"),
    ("shouldsprint", "Boolean", "false"),
    ("blunge", "Boolean", "false"),
    ("bstoplunging", "Boolean", "true"),
    ("bpassengerexposed", "Boolean", "false"),
    ("bistargetissmallvehicle", "Boolean", "true"),
    ("breanimate", "Boolean", "false"),
    ("bstaggerback", "Boolean", "false"),
    ("unbalancedlevel", "Float", "0.0"),
    ("bthump", "Boolean", "false"),
    ("bundervehicle", "Boolean", "false"),
    ("bbeingsteppedon", "Boolean", "false"),
    ("distancetotarget", "Float", "-1.0"),
    ("lasttargetseen", "Boolean", "false"),
    ("lungetimer", "Float", "0.0"),
    ("reanimatetimer", "Float", "0.0"),
    ("turndirection", "String", ""),
    ("alerted", "Boolean", "false"),
    ("zombiewalktype", "String", "2"),
    ("crawlertype", "Int", "0"),
    ("bgetupfromcrawl", "Boolean", "false"),
    ("playerattackposition", "String", "null"),
    ("eatspeed", "Float", "1.0"),
    ("issitting", "Boolean", "false"),
    ("bknifedeath", "Boolean", "false"),
    ("bjawstabattach", "Boolean", "false"),
    ("bpathfindprediction", "Boolean", "false"),
    ("bcrawling", "Boolean", "false"),
    ("attackdiddamage", "Boolean", "false"),
    ("attackoutcome", "String", ""),
];

/// The registered variables whose slot has a setter (`this.setVariable(name, getter, setter, ...)`); `setVariable` of
/// any other registered variable only warns and changes nothing.
const SETTABLE_VARIABLES: [&str; 52] = [
    "isrendered",
    "hitreaction",
    "collidetype",
    "bumptype",
    "onbed",
    "sittingonfurniture",
    "sitonground",
    "nearwallcrouching",
    "frombehind",
    "fallonfront",
    "killedbyfall",
    "bumpdone",
    "bumpfall",
    "bumpfalltype",
    "bumpstaggered",
    "bonfloor",
    "rangedweaponempty",
    "movedelta",
    "turndelta",
    "angle",
    "maxtwist",
    "isturning",
    "isturning90",
    "isturningaround",
    "bmoving",
    "momentumscalar",
    "criticalhit",
    "bknockeddown",
    "attackanim",
    "shoveanim",
    "stompanim",
    "isstompanim",
    "isanimatingbackwards",
    "grapplethrowoutwindow",
    "grapplethrowoverfence",
    "grapplethrowintocontainer",
    "iseditingragdoll",
    "isragdollfall",
    "isvehiclecollision",
    "usephysichitreaction",
    "recoilvarx",
    "recoilvary",
    "hideequippedhandl",
    "hideequippedhandr",
    "bbecomecrawler",
    "breanimate",
    "unbalancedlevel",
    "bknifedeath",
    "bjawstabattach",
    "bcrawling",
    "attackdiddamage",
    "attackoutcome",
];

/// The first row of `REGISTERED` with a key.
fn registered(key: &str) -> Option<usize> {
    static ROWS: std::sync::LazyLock<HashMap<&str, usize>> = std::sync::LazyLock::new(|| {
        let rows = REGISTERED.iter().enumerate().rev();
        rows.map(|(i, r)| (r.0, i)).collect()
    });
    ROWS.get(key).copied()
}

/// The two registered variables that are plain slots (`this.setVariable("bGetUpFromKnees", false)`), not callbacks.
const PLAIN_REGISTERED: [&str; 2] = ["bgetupfromknees", "bgetupfromprone"];

/// The String variables whose getter returns null at construction.
const NULL_STRINGS: [&str; 4] = [
    "collidetype",
    "shouttype",
    "shoutitemmodel",
    "playerattackposition",
];

/// What a variable callback reads besides the zombie.
pub struct SpRead<'a> {
    pub squares: &'a dyn GetSquare,
    pub world: &'a SinglePlayerWorld,
    /// the first registered variable whose callback is not ported that was read (the tick then fails)
    pub unported: RefCell<Option<String>>,
}

impl<'a> SpRead<'a> {
    pub fn new(squares: &'a dyn GetSquare, world: &'a SinglePlayerWorld) -> Self {
        SpRead {
            squares,
            world,
            unported: RefCell::new(None),
        }
    }

    fn flag(&self, what: &str) {
        let mut u = self.unported.borrow_mut();
        if u.is_none() {
            *u = Some(what.to_string());
        }
    }

    /// `Err` when something not ported was read since the last check.
    pub fn check(&self) -> Result<(), String> {
        match self.unported.borrow_mut().take() {
            Some(n) => Err(format!("IsoZombie: {n} is not ported")),
            None => Ok(()),
        }
    }
}

fn slot(key: &str, value: SlotValue) -> AnimationVariableSlot {
    AnimationVariableSlot {
        key: key.to_string(),
        value,
        read_only: false,
    }
}

/// `(180.0F / (float) Math.PI) * radians`
fn to_degrees(radians: f32) -> f32 {
    (180.0f32 / PI) * radians
}

const PI: f32 = std::f64::consts::PI as f32;

/// zombie.core.math.PZMath.abs (float): `val * sign(val)`.
fn pz_abs(val: f32) -> f32 {
    val * pz_math::sign(val) as f32
}

/// zombie.iso.Vector2.dot
fn dot(x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    x1 * x2 + y1 * y2
}

impl IsoZombie {
    /// The square at a position (`IsoCell.getGridSquare(floor x, floor y, floor z)`).
    pub(crate) fn sp_square(
        squares: &dyn GetSquare,
        x: f32,
        y: f32,
        z: f32,
    ) -> Option<&IsoGridSquare> {
        squares.get_grid_square(
            pz_math::fastfloor(x),
            pz_math::fastfloor(y),
            pz_math::fastfloor(z),
        )
    }

    /// zombie.characters.IsoGameCharacter.getDirectionAngle
    pub fn direction_angle(&self) -> f32 {
        to_degrees(self.direction_angle_radians())
    }

    /// IsoGameCharacter.getDirectionAngleRadians: `forwardDirection.getDirection()`.
    fn direction_angle_radians(&self) -> f32 {
        vector2_get_direction(
            self.character.forward_direction.x,
            self.character.forward_direction.y,
        )
    }

    /// IsoGameCharacter.getAnimAngleRadians: the animation player's `angle` once `isReady()` and its bone transforms have
    /// had their first frame, else `forwardDirection.getDirection()`. The headless player never gets that first frame
    /// (`boneTransformsNeedFirstFrame` stays true: the corpse angle of five kills equals the forward direction's angle
    /// while `getLookAngleRadians` reads the player's angle).
    pub fn anim_angle_radians(&self) -> f32 {
        match &self.sp.anim_player {
            Some(p) if !p.is_bone_transforms_need_first_frame() => p.angle,
            _ => self.direction_angle_radians(),
        }
    }

    /// IsoGameCharacter.getLookAngleRadians: the animation player's `angle + twistAngle` once it exists (headless it is
    /// ready: measured), else `getDirectionAngleRadians()`.
    pub fn look_angle_radians(&self) -> f32 {
        match &self.sp.anim_player {
            Some(p) => p.look_angle(),
            None => self.direction_angle_radians(),
        }
    }

    /// IsoGameCharacter.getLookVector: `setLengthAndDirection(getLookAngleRadians(), 1.0F)`.
    pub fn look_vector(&self) -> Vector2 {
        let a = f64::from(self.look_angle_radians());
        Vector2::new(
            (crate::java_fdlibm::cos(a) * 1.0) as f32,
            (crate::java_fdlibm::sin(a) * 1.0) as f32,
        )
    }

    /// IsoZombie.isFacingTarget
    pub fn is_facing_target(&self, rd: &SpRead) -> bool {
        if !self.sp.target {
            return false;
        }
        let mut tempo = Vector2::new(
            rd.world.player.x - self.character.moving.x,
            rd.world.player.y - self.character.moving.y,
        );
        tempo.normalize();
        if tempo.get_length() == 0.0 {
            true
        } else {
            let look = self.look_vector();
            dot(tempo.x, tempo.y, look.x, look.y) >= 0.8f32
        }
    }

    /// IsoZombie.isTargetLocationKnown
    pub fn is_target_location_known(&self) -> bool {
        if !self.sp.target {
            false
        } else if self.bonus_spot_time > 0.0 {
            true
        } else {
            self.time_since_seen_flesh < 1.0
        }
    }

    /// The `turndirection` callback of IsoZombie.registerVariableCallbacks: "left" or "right" toward the target (or
    /// the point `WalkTowardState` walks to), "" when already facing it. `getPath2() != null` is never true here.
    pub(crate) fn turn_direction(&self, rd: &SpRead) -> &'static str {
        let v = if self.sp.target && self.sp.vector_to_target.get_length() != 0.0 {
            self.sp.vector_to_target
        } else if self.current_state == Some(ZombieState::WalkToward) {
            let mut v = self.walk_toward_target_location(rd);
            v.x -= self.character.moving.x;
            v.y -= self.character.moving.y;
            v
        } else {
            return "";
        };
        let target_dir = IsoDirections::from_angle_xy(v.x, v.y);
        let forward = self.character.forward_iso_direction();
        if forward == target_dir {
            return "";
        }
        // CrawlingZombieTurnState.calculateDir(owner, targetDir): true turns left
        let diff = target_dir.ordinal() as i32 - forward.ordinal() as i32;
        let left = if diff > 0 { diff <= 4 } else { diff < -4 };
        if left {
            "left"
        } else {
            "right"
        }
    }

    /// zombie.ai.states.CrawlingZombieTurnState.animEvent: TurnSome turns the forward direction part of the way (the
    /// event's time in the clip), TurnComplete snaps to the next direction.
    fn crawling_turn_anim_event(&mut self, event: &AnimEvent) -> Result<(), String> {
        let name = event.event_name.as_deref().unwrap_or("");
        let left = event
            .parameter_value
            .as_deref()
            .is_some_and(|p| java::equals_ignore_case("left", p));
        let forward = self.character.forward_iso_direction();
        let end = if left {
            forward.rot_left()
        } else {
            forward.rot_right()
        };
        if java::equals_ignore_case(name, "TurnSome") {
            let a = forward.to_vector();
            let b = end.to_vector();
            let t = event.time_pc;
            // PZMath.lerp(out, a, b, t)
            self.character
                .set_forward_direction(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)?;
        } else if java::equals_ignore_case(name, "TurnComplete") {
            self.character.set_forward_iso_direction(end)?;
        }
        Ok(())
    }

    /// IsoZombie.getShouldAttack for a plain player on its feet (not in a vehicle, not a ghost, not on the floor) and a
    /// zombie that is not crawling, fake dead or reanimated.
    fn get_should_attack(&self, rd: &SpRead) -> bool {
        if self.sp.dragged.is_some() || !self.sp.target {
            return false;
        }
        let p = &rd.world.player;
        if self.sp.reanimate {
            return false;
        }
        // `Math.abs(target.getZ() - getZ()) >= 0.2F`
        if (p.z - self.character.moving.z).abs() >= 0.2f32 {
            return false;
        }
        // `fakeDead` and a crawler ask the same
        if self.sp.landing.fake_dead || self.crawling {
            // `!isUnderVehicle() && DistTo(target) < 1.3F`: IsoMovingObject.DistTo is the Manhattan distance
            let m = &self.character.moving;
            return !self.is_under_vehicle(rd) && (p.x - m.x).abs() + (p.y - m.y).abs() < 1.3f32;
        }
        let m = &self.character.moving;
        let current = Self::sp_square(rd.squares, m.x, m.y, m.z);
        let target_sq = Self::sp_square(rd.squares, p.x, p.y, p.z);
        if let (Some(c), Some(t)) = (current, target_sq) {
            // `!BentFences.getInstance().isUnbentObject(this.target)`: a player is no bent fence object
            if c.is_something_to(t, &Sq(rd.squares)) {
                return false;
            }
        }
        let attack_range = 0.72f32;
        let len = self.sp.vector_to_target.get_length();
        len <= attack_range
    }

    /// IsoZombie.isSideOfStaircaseBetweenSelfAndTarget: only true with a staircase on either square (`flag`ged then).
    fn side_of_staircase(&self, rd: &SpRead) -> bool {
        if !self.sp.target {
            return false;
        }
        let m = &self.character.moving;
        let p = &rd.world.player;
        let c = Self::sp_square(rd.squares, m.x, m.y, m.z);
        let t = Self::sp_square(rd.squares, p.x, p.y, p.z);
        if let (Some(c), Some(t)) = (c, t) {
            if c.has_stairs() || t.has_stairs() {
                rd.flag("isSideOfStaircaseBetweenSelfAndTarget with stairs");
            }
        }
        false
    }

    /// The `blunge` callback of IsoZombie.registerVariableCallbacks for a plain player target.
    fn get_lunge(&self, rd: &SpRead) -> bool {
        if !self.sp.target {
            return false;
        }
        let m = &self.character.moving;
        let p = &rd.world.player;
        if pz_math::fastfloor(m.z) != pz_math::fastfloor(p.z) {
            return false;
        }
        // (no vehicle, no reanimated corpse, no ghost mode; a player is no bent fence object)
        if self.sp.thump.target.get().is_some() {
            let current = Self::sp_square(rd.squares, m.x, m.y, m.z);
            let target_sq = Self::sp_square(rd.squares, p.x, p.y, p.z);
            if let (Some(c), Some(t)) = (current, target_sq) {
                if t.is_something_to(c, &Sq(rd.squares)) {
                    return false;
                }
            }
        }
        if self.side_of_staircase(rd) {
            return false;
        }
        if self.current_state == Some(ZombieState::TurnAlerted) && !self.is_facing_target(rd) {
            return false;
        }
        let len = self.sp.vector_to_target.get_length();
        if len > 3.5f32 {
            return false;
        }
        match crate::zombie::pathfind::line_clear_collide_main::is_not_clear_old(
            rd.squares,
            &rd.world.alias,
            m.x,
            m.y,
            p.x,
            p.y,
            pz_math::fastfloor(m.z),
            // lineClearCollide(..., ignoreDoors = false, closeToWalls = true)
            2,
        ) {
            Ok(collides) => !collides,
            Err(e) => {
                rd.flag(&format!("blunge ({e})"));
                false
            }
        }
    }

    /// The `bstoplunging` callback.
    fn get_stop_lunging(&self, rd: &SpRead) -> bool {
        if !self.sp.target {
            true
        } else if self.lunge_timer() > 0.0 {
            false
        } else {
            let distance_to_target = self.sp.vector_to_target.get_length()
                - self.character.moving.width
                + rd.world.player.width;
            if self.lunge_timer() <= 0.0 && distance_to_target >= 0.8f32 {
                true
            } else {
                self.side_of_staircase(rd)
            }
        }
    }

    fn lunge_timer(&self) -> f32 {
        self.sp.lunge_timer
    }

    /// The value of a registered variable that is computed from the zombie's state, `None` for a constant one.
    fn dynamic_value(&self, name: &str, rd: &SpRead) -> Option<SlotValue> {
        let b = |v: bool| Some(SlotValue::Bool(v));
        let f = |v: f32| Some(SlotValue::Float(v));
        let s = |v: &str| Some(SlotValue::String(Some(v.to_string())));
        let p = self.sp.anim_player.as_ref();
        if let Some(d) = &self.sp.dragged {
            if name == "bisreanimatedforgrappleonly" {
                return b(true);
            }
            if let Some(v) = d.grapple.variable(name) {
                return Some(v);
            }
        }
        match name {
            "isrendered" => b(!self.sp.thrown.hidden),
            "stateeventdelaytimer" => f(self.character.moving.state_event_delay_timer),
            "bonfloor" => b(self.on_floor),
            "bmoving" => b(self.sp.is_moving),
            "bumptype" => s(&self.sp.bump.bump_type),
            "bumped" => b(self.is_bumped()),
            "bumpdone" => b(self.sp.bump.done),
            "bumpfall" => b(self.sp.bump.fall),
            "bumpfalltype" => s(&self.sp.bump.fall_type),
            "bumpstaggered" => b(self.sp.bump.staggered),
            "bknockeddown" => b(self.sp.knocked_down),
            // IsoGameCharacter.hasHitReaction / getHitReaction, IsoZombie.isStaggerBack, getHitForce, getHitDir
            "hashitreaction" => b(!self.sp.hit_reaction.is_empty()),
            "hitreaction" => s(&self.sp.hit_reaction),
            "hitheadtype" => Some(SlotValue::Float(self.sp.floor_hit_head as f32)),
            "bstaggerback" => b(self.sp.stagger_back),
            "unbalancedlevel" => f(self.sp.unbalanced_level),
            "isvehiclecollision" => b(self.sp.vehicle_collision),
            "beatbodytarget" => {
                // `isForceEatingAnimation()` is false; off a server the read updates the target
                self.update_eat_body_target(rd);
                b(self.sp.eat.get().target.is_some())
            }
            "eatspeed" => f(self.sp.eat.get().speed),
            "hitforce" => f(self.sp.hit_force),
            "hitdir" => s(self.sp.hit_dir_enum),
            "hitdir.x" => f(self.sp.hit_dir.x),
            "hitdir.y" => f(self.sp.hit_dir.y),
            "frombehind" => b(self.sp.hit_from_behind),
            "issitting" => b(self.sp.sit_against_wall),
            "fallonfront" => b(self.sp.fall_on_front),
            "bbecomecrawler" => b(self.sp.become_crawler),
            "breanimate" => b(self.sp.reanimate),
            "reanimatetimer" => f(self.sp.reanimate_timer),
            "usephysichitreaction" => b(self.sp.use_physic_hit_reaction),
            "bbeingsteppedon" => match self.is_being_stepped_on(rd) {
                Ok(v) => b(v),
                Err(e) => {
                    rd.flag(&e);
                    None
                }
            },
            "bcrawling" => b(self.crawling),
            "bthump" => b(self.get_thump(rd)),
            // Lua and the world stories also write it (not ported)
            "crawlertype" => Some(SlotValue::Int(self.sp.landing.crawler_type)),
            "bfakedead" => b(self.sp.landing.fake_dead),
            "bfalling" => b(self.is_falling(rd)),
            "falltime" => f(self.sp.landing.fall_time),
            "fallspeedseverity" => s(&format!(
                "{:?}",
                FallDamage::from_speed(self.sp.landing.last_fall_speed).severity
            )),
            "blandlight" => b(self.sp.landing.damage.damaging),
            "blandlightmask" => b(self.sp.landing.damage.severity == FallSeverity::Light
                && self.sp.landing.damage.damaging),
            "bhardfall" => b(self.sp.landing.damage.severity == FallSeverity::Hard),
            "bhardfall2" => b(self.sp.landing.damage.is_more_than_hard()),
            "fallimpactseverity" => s(&format!("{:?}", self.sp.landing.damage.severity)),
            "bdead" => b(self.character.health <= 0.0),
            "alerted" => b(self.sp.alerted),
            "attackdiddamage" => b(self.sp.attack_did_damage),
            "attackoutcome" => s(&self.sp.attack_outcome),
            "angle" => f(to_degrees(self.direction_angle_radians())),
            "animangle" => f(to_degrees(self.anim_angle_radians())),
            "twist" => f(p.map_or(0.0, |p| to_degrees(p.twist_angle))),
            "targettwist" => f(p.map_or(0.0, |p| to_degrees(p.target_twist_angle))),
            "shouldertwist" => f(p.map_or(0.0, |p| to_degrees(p.shoulder_twist_angle))),
            "excesstwist" => f(p.map_or(0.0, |p| to_degrees(p.excess_twist))),
            "anglestepdelta" => f(p.map_or(0.0, |p| p.angle_step_delta)),
            "angletwistdelta" => f(p.map_or(0.0, |p| p.angle_twist_delta)),
            "maxtwist" => f(self.sp.max_twist),
            "movedelta" => f(self.sp.move_delta),
            "turndelta" => f(self.character.turn_delta_normal),
            "isturning" => b(self.sp.is_turning),
            "isturning90" => b(self.sp.is_turning90),
            "isturningaround" => b(self.sp.is_turning_around),
            "previousstate" => s(&self.sp.previous_action_state),
            "zombiewalktype" => Some(SlotValue::String(self.walk_type.clone())),
            "bhastarget" | "shouldsprint" => b(self.sp.target),
            "bcanseetarget" => b(self.sp.can_see_target),
            "battack" => b(self.get_should_attack(rd)),
            "isfacingtarget" => b(self.is_facing_target(rd)),
            "blunge" => b(self.get_lunge(rd)),
            "bstoplunging" => b(self.get_stop_lunging(rd)),
            "targetseentime" => f(self.sp.target_seen_time),
            "lasttargetseen" => b(self.sp.last_target_seen_x != -1),
            "lungetimer" => f(self.sp.lunge_timer),
            "distancetotarget" => f(if self.sp.target {
                self.sp.vector_to_target.get_length() - self.character.moving.width
                    + rd.world.player.width
            } else {
                -1.0
            }),
            "canragdoll"
            | "useragdollvehiclecollision"
            | "isupright"
            | "isonback"
            | "anygrappleanim"
            | "grappleanim"
            | "numtwistbones" => {
                if p.is_none() {
                    // the Java getters make the animation player (`getAnimationPlayer()`): not reproduced through a
                    // read-only view, the first animation update frame makes it before any state reads these
                    rd.flag(&format!("{name} (before the animation player exists)"));
                    return None;
                }
                match name {
                    // IsoGameCharacter.canRagdoll in the single-player game: no debug option, the default
                    // `usePhysicsHitReaction` option
                    "canragdoll" => b(self.can_ragdoll(rd)),
                    "useragdollvehiclecollision" => {
                        b(self.can_ragdoll(rd) && self.sp.vehicle_collision)
                    }
                    "isupright" => b(self.is_upright(rd)),
                    "isonback" => b(self.is_on_back()),
                    // `isPerformingAnyGrappleAnimation` / `isPerformingGrappleAnimation`: the player is never ready
                    // headless (no model), its track list is empty
                    // (a dragged corpse was answered above)
                    "anygrappleanim" | "grappleanim" => b(false),
                    // AnimationPlayer.getNumTwistBones: the five bones IsoGameCharacter.getAnimationPlayer sets
                    _ => f(5.0),
                }
            }
            "turndirection" => s(self.turn_direction(rd)),
            "bundervehicle" => b(self.is_under_vehicle(rd)),
            "isragdoll" => b(self.is_ragdoll()),
            "issimulationactive" => b(self.is_ragdoll_simulation_active(rd)),
            "isragdollfall" => b(self.sp.ragdoll_fall),
            _ => None,
        }
    }

    /// IsoGameCharacter.getVariable(key) of the single-player zombie (without the action context's own variables): a
    /// registered callback, a plain slot or nothing. A registered callback that is not ported flags `rd` and gives
    /// `None`.
    pub fn sp_get_variable(&self, key: &str, rd: &SpRead) -> Option<AnimationVariableSlot> {
        let lower = java::case_insensitive_key(java::trim(key));
        let Some(idx) = registered(&lower) else {
            return self.sp.plain.get_variable(key).cloned();
        };
        if PLAIN_REGISTERED.contains(&lower.as_str()) {
            return self.sp.plain.get_variable(key).cloned();
        }
        let (name, ty, text) = REGISTERED[idx];
        if let Some(v) = self.dynamic_value(name, rd) {
            return Some(slot(name, v));
        }
        let value = match ty {
            "Boolean" if text != "?" => SlotValue::Bool(text == "true"),
            "Float" => SlotValue::Float(java::parse_float(text).unwrap_or(0.0)),
            // `hitHeadType`: the field `hitHeadWhileOnFloor`, set only by the player's melee targeting (never here)
            "Int" if text != "?" => SlotValue::Int(text.parse().unwrap_or(0)),
            "String" if NULL_STRINGS.contains(&name) => SlotValue::String(None),
            "String" => SlotValue::String(Some(text.to_string())),
            _ => {
                rd.flag(&format!("registered variable {name}"));
                return None;
            }
        };
        Some(slot(name, value))
    }

    /// `gameVars(z)`: the number of the zombie's game variables (the registered ones; the plain ones set later are
    /// counted when present).
    pub fn sp_variable_count(&self) -> usize {
        REGISTERED.len()
            + self
                .sp
                .plain
                .get_game_variables()
                .filter(|s| {
                    !PLAIN_REGISTERED
                        .iter()
                        .any(|r| java::equals_ignore_case(r, &s.key))
                })
                .count()
    }

    /// The `VAR name Type value` lines the probe prints for the zombie's variables, sorted by name (the oracle's
    /// check of the table and the callbacks at construction).
    pub fn sp_variable_dump(&self, rd: &SpRead) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for (name, ty, text) in REGISTERED {
            let value = if text == "?" || ty == "Int" {
                text.to_string()
            } else {
                match self.sp_get_variable(name, rd) {
                    Some(s) => s.get_value_string().unwrap_or_else(|| "null".to_string()),
                    None => "?".to_string(),
                }
            };
            lines.push(format!("VAR {name} {ty} {value}"));
        }
        lines.sort();
        lines
    }

    /// IsoGameCharacter.getVariableBoolean (the action context's variable first): false without a slot.
    pub fn sp_variable_boolean(&self, ctx: Option<&ActionContext>, key: &str, rd: &SpRead) -> bool {
        let s = ctx
            .and_then(|c| c.get_variable(key))
            .or_else(|| self.sp_get_variable(key, rd));
        s.is_some_and(|s| s.get_value_bool())
    }

    /// IsoGameCharacter.getVariableString (the action context's variable first): "" without a slot.
    pub fn sp_variable_string(
        &self,
        ctx: Option<&ActionContext>,
        key: &str,
        rd: &SpRead,
    ) -> Option<String> {
        let s = ctx
            .and_then(|c| c.get_variable(key))
            .or_else(|| self.sp_get_variable(key, rd));
        match s {
            Some(s) => s.get_value_string(),
            None => Some(String::new()),
        }
    }

    /// IsoGameCharacter.setVariable(String, boolean): a registered variable's setter (a registered variable without
    /// one ignores it), else a plain slot.
    pub fn sp_set_bool(&mut self, key: &str, v: bool) -> Result<(), String> {
        let lower = java::case_insensitive_key(java::trim(key));
        let registered =
            registered(&lower).is_some() && !PLAIN_REGISTERED.contains(&lower.as_str());
        if registered {
            match lower.as_str() {
                "bmoving" => self.sp.is_moving = v,
                "bonfloor" => self.on_floor = v,
                "bknockeddown" => self.sp.knocked_down = v,
                "fallonfront" => self.sp.fall_on_front = v,
                "frombehind" => self.sp.hit_from_behind = v,
                "bbecomecrawler" => self.sp.become_crawler = v,
                "breanimate" => self.sp.reanimate = v,
                "usephysichitreaction" => self.sp.use_physic_hit_reaction = v,
                "isragdollfall" => self.sp.ragdoll_fall = v,
                "isvehiclecollision" => self.sp.vehicle_collision = v,
                "attackdiddamage" => self.sp.attack_did_damage = v,
                "bumpdone" => self.sp.bump.done = v,
                "bumpfall" => self.sp.bump.fall = v,
                "bumpstaggered" => self.sp.bump.staggered = v,
                "isrendered" => self.sp.thrown.hidden = !v,
                n if SETTABLE_VARIABLES.contains(&n) => {
                    return Err(format!("setVariable({key}, {v}): the setter is not ported"))
                }
                _ => {}
            }
        } else {
            let sp = &mut self.sp;
            sp.plain.set_variable_bool(&mut sp.pool, key, v);
        }
        Ok(())
    }

    /// IsoGameCharacter.setVariable(String, String)
    pub fn sp_set_string(&mut self, key: &str, v: &str) -> Result<(), String> {
        let lower = java::case_insensitive_key(java::trim(key));
        let registered =
            registered(&lower).is_some() && !PLAIN_REGISTERED.contains(&lower.as_str());
        if registered {
            match lower.as_str() {
                "attackoutcome" => self.sp.attack_outcome = v.to_string(),
                "bumptype" => self.set_bump_type(v),
                "bumpfalltype" => self.sp.bump.fall_type = v.to_string(),
                "bumpdone" => self.sp.bump.done = string_utils::try_parse_boolean(Some(v)),
                "bumpfall" => self.sp.bump.fall = string_utils::try_parse_boolean(Some(v)),
                "attackdiddamage" => {
                    self.sp.attack_did_damage = string_utils::try_parse_boolean(Some(v))
                }
                "bmoving" => self.sp.is_moving = string_utils::try_parse_boolean(Some(v)),
                "bonfloor" => self.on_floor = string_utils::try_parse_boolean(Some(v)),
                "hitreaction" => self.sp.hit_reaction = v.to_string(),
                "frombehind" => self.sp.hit_from_behind = string_utils::try_parse_boolean(Some(v)),
                "fallonfront" => self.sp.fall_on_front = string_utils::try_parse_boolean(Some(v)),
                "bbecomecrawler" => {
                    self.sp.become_crawler = string_utils::try_parse_boolean(Some(v))
                }
                "usephysichitreaction" => {
                    self.sp.use_physic_hit_reaction = string_utils::try_parse_boolean(Some(v))
                }
                "isragdollfall" => self.sp.ragdoll_fall = string_utils::try_parse_boolean(Some(v)),
                "isrendered" => self.sp.thrown.hidden = !string_utils::try_parse_boolean(Some(v)),
                n if SETTABLE_VARIABLES.contains(&n) => {
                    return Err(format!(
                        "setVariable({key}, \"{v}\"): the setter is not ported"
                    ))
                }
                _ => {}
            }
        } else {
            let sp = &mut self.sp;
            sp.plain.set_variable_string(&mut sp.pool, key, v);
        }
        Ok(())
    }

    /// IsoGameCharacter.clearVariable: the slot's `clear()` (a settable callback gets the default of its type through
    /// its setter, a plain slot its zero value, a read-only callback is left alone).
    pub fn sp_clear_variable(&mut self, key: &str) -> Result<(), String> {
        let lower = java::case_insensitive_key(java::trim(key));
        let registered =
            registered(&lower).is_some() && !PLAIN_REGISTERED.contains(&lower.as_str());
        if registered {
            match lower.as_str() {
                "attackdiddamage" => self.sp.attack_did_damage = false,
                "bumptype" => self.set_bump_type(""),
                "bumpfalltype" => self.sp.bump.fall_type = String::new(),
                "bumpdone" => self.sp.bump.done = false,
                "bumpfall" => self.sp.bump.fall = false,
                "bumpstaggered" => self.sp.bump.staggered = false,
                "attackoutcome" => self.sp.attack_outcome = String::new(),
                "bmoving" => self.sp.is_moving = false,
                "bonfloor" => self.on_floor = false,
                "fallonfront" => self.sp.fall_on_front = false,
                "bbecomecrawler" => self.sp.become_crawler = false,
                "breanimate" => self.sp.reanimate = false,
                "usephysichitreaction" => self.sp.use_physic_hit_reaction = false,
                "isragdollfall" => self.sp.ragdoll_fall = false,
                "isrendered" => self.sp.thrown.hidden = true,
                "hitreaction" => self.sp.hit_reaction = String::new(),
                "frombehind" => self.sp.hit_from_behind = false,
                n if SETTABLE_VARIABLES.contains(&n) => {
                    return Err(format!("clearVariable({key}): the setter is not ported"))
                }
                _ => {}
            }
        } else {
            self.sp.plain.clear_variable(key);
        }
        Ok(())
    }
}

impl IsoZombie {
    /// IsoGameCharacter.isTwisting: `abs(getTargetTwist()) > 1.0F`
    fn is_twisting(&self) -> bool {
        let twist = self
            .sp
            .anim_player
            .as_ref()
            .map_or(0.0, |p| to_degrees(p.target_twist_angle));
        pz_abs(twist) > 1.0f32
    }

    fn target_twist_degrees(&self) -> f32 {
        self.sp
            .anim_player
            .as_ref()
            .map_or(0.0, |p| to_degrees(p.target_twist_angle))
    }

    /// IsoGameCharacter.isBehaviourMoving: `currentState.isMoving(this)` (LungeState and WalkTowardState true,
    /// PathFindState `isMoving()`).
    fn is_behaviour_moving(&self) -> bool {
        match self.current_state {
            Some(ZombieState::Lunge) | Some(ZombieState::WalkToward) => true,
            Some(ZombieState::PathFind) => self.sp.is_moving,
            _ => false,
        }
    }

    /// IsoGameCharacter.shouldBeTurning (a zombie: not `blockTurning`, no player movement, `aimAtFloor` false;
    /// `ZombieFallDownState` is not ported).
    pub(crate) fn should_be_turning(&self) -> bool {
        let is_twisting = self.is_twisting();
        if self.current_state == Some(ZombieState::FallDown) || self.sp.block_turning {
            false
        } else if self.is_behaviour_moving() {
            is_twisting
        } else if self.current_state == Some(ZombieState::Attack) {
            // isAttacking(): `!this.aimAtFloor`
            true
        } else {
            let abs_excess_twist = self
                .sp
                .anim_player
                .as_ref()
                .map_or(0.0, |p| pz_abs(to_degrees(p.excess_twist)));
            if abs_excess_twist > 1.0f32 {
                true
            } else if self.sp.is_turning {
                is_twisting
            } else {
                false
            }
        }
    }

    /// IsoGameCharacter.shouldBeTurning90
    fn should_be_turning90(&self) -> bool {
        if !self.sp.is_turning {
            false
        } else if self.sp.is_turning90 {
            true
        } else {
            self.target_twist_degrees().abs() > 65.0f32
        }
    }

    /// IsoGameCharacter.shouldBeTurningAround
    fn should_be_turning_around(&self) -> bool {
        if !self.sp.is_turning {
            false
        } else {
            let target_twist_abs = self.target_twist_degrees().abs();
            if self.sp.is_turning_around {
                target_twist_abs > 45.0f32
            } else {
                target_twist_abs > 110.0f32
            }
        }
    }

    /// IsoGameCharacter.setTurningAround: starting a 180 turn raises the global anim event `Turn180Started`; a turn that
    /// is under way raises `Turn180TargetChanged` (and ends) when the direction moved more than 90 degrees from the one
    /// it started towards.
    fn set_turning_around(
        &mut self,
        anim: &mut ZombieAnim,
        rd: &SpRead,
        rand: &mut RandAbstract<Random>,
        is_turning_around: bool,
    ) -> Result<(), String> {
        let is_different = self.sp.is_turning_around != is_turning_around;
        let was_turning_around = self.sp.is_turning_around;
        if is_different || was_turning_around {
            self.sp.is_turning_around = is_turning_around;
            let previous_target_angle = self.sp.initial_turning_around_target;
            let current_target_angle = to_degrees(self.direction_angle_radians());
            if is_different && is_turning_around {
                self.invoke_global_anim_event(anim, rd, rand, "Turn180Started")?;
                self.sp.initial_turning_around_target = current_target_angle;
            }
            if !is_different && was_turning_around {
                let angle_diff = pz_math::rad_to_deg(pz_math::get_closest_angle(
                    pz_math::deg_to_rad(previous_target_angle),
                    pz_math::deg_to_rad(current_target_angle),
                ));
                if pz_abs(angle_diff) > 90.0f32 {
                    self.invoke_global_anim_event(anim, rd, rand, "Turn180TargetChanged")?;
                    self.sp.is_turning_around = false;
                }
            }
        }
        Ok(())
    }

    /// IsoGameCharacter.invokeGlobalAnimEvent -> AdvancedAnimator.invokeGlobalAnimEvent: `invokeAnimEvent(null, null,
    /// event)` calls the one callback the animator has, the character's `OnAnimEvent`, with no layer.
    fn invoke_global_anim_event(
        &mut self,
        anim: &mut ZombieAnim,
        rd: &SpRead,
        rand: &mut RandAbstract<Random>,
        name: &str,
    ) -> Result<(), String> {
        let event = AnimEvent {
            event_name: Some(name.to_string()),
            time: Some(AnimEventTime::End),
            ..AnimEvent::default()
        };
        let mut owner = SpOwner {
            z: self,
            ctx: &mut anim.action_context,
            rd,
            bite: None,
        };
        owner.on_anim_event(-1, None, None, &event, rand)
    }

    /// `getAnimationPlayer()`: the animation player is made on first use.
    pub(crate) fn sp_ensure_anim_player(&mut self) {
        if self.sp.anim_player.is_none() {
            self.sp.anim_player = Some(AnimationPlayer::default());
        }
    }

    /// IsoGameCharacter.updateForwardDirection of the zombie's animation player: `AnimationPlayer.updateForwardDirection`
    /// (`setTargetDirection(forward)`, `characterAllowsTwist`, `shoulderTwistWeight`).
    pub(crate) fn sp_update_player_forward(&mut self) {
        let fwd = self.character.forward_direction;
        if let Some(p) = self.sp.anim_player.as_mut() {
            // IsoZombie: `isCharacterAllowsTwist` false, shoulderTwistWeight from `getShoulderTwistWeight()`
            p.update_forward_direction(fwd, false, 0.75);
        }
    }

    /// One `preupdate(); update(); postupdate();` of the single-player zombie in the world's update loop.
    pub fn tick_sp(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn GetSquare,
    ) -> Result<(), String> {
        self.tick_sp_update(world, squares)?;
        self.tick_sp_postupdate(world, squares)
    }

    /// zombie.characters.IsoGameCharacter.postUpdateAnimating: evaluate the
    /// visible model using the same tracks that supply deferred movement.
    /// The headless oracle deliberately continues to use tick_sp instead.
    pub fn tick_live_visual_sp(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn GetSquare,
        max_alpha: f32,
    ) -> Result<(), String> {
        self.tick_sp_impl(world, squares, Some(max_alpha), None)
    }

    /// Live hearing integration at IsoZombie.update's RespondToSound site.
    /// The scene owns the sound manager and its independent Math.random
    /// stream; it is consulted only after the original memory/vector stage.
    pub fn tick_live_visual_sp_with_hearing(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn GetSquare,
        max_alpha: f32,
        mut hearing: impl FnMut(&mut IsoZombie, &mut ZombieWorld, &dyn GetSquare) -> Result<(), String>,
    ) -> Result<(), String> {
        self.tick_sp_impl(world, squares, Some(max_alpha), Some(&mut hearing))
    }

    pub fn live_visual_pose(
        &self,
    ) -> Option<&crate::zombie::core::skinnedmodel::animation::pose::SkeletonPose> {
        self.sp.anim_player.as_ref()?.standard_pose()
    }

    pub fn live_visual_angle(&self) -> Option<f32> {
        Some(self.sp.anim_player.as_ref()?.get_rendered_angle())
    }

    fn tick_sp_impl(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn GetSquare,
        alpha: Option<f32>,
        hearing: Hearing<'_>,
    ) -> Result<(), String> {
        let spw = world
            .sp
            .clone()
            .ok_or("IsoZombie.tick_sp: the world has no single-player part")?;
        let rd = SpRead::new(squares, &spw);
        if self.path.live_enabled {
            self.path.live_ticks += 1;
        }
        self.preupdate_with_alpha(world, alpha.unwrap_or(0.0))?;
        self.update_sp(world, &rd, hearing)?;
        rd.check()?;
        self.postupdate_sp(world, &rd, alpha.is_some())?;
        rd.check()
    }

    /// Split tick allows the caller to apply thump edits before postupdate,
    /// and optionally run a custom hearing callback at the `RespondToSound` site.
    #[allow(clippy::type_complexity)]
    pub fn tick_sp_update_with_hearing(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn GetSquare,
        hearing: Option<
            &mut dyn FnMut(&mut IsoZombie, &mut ZombieWorld, &SpRead) -> Result<(), String>,
        >,
    ) -> Result<(), String> {
        let spw = world
            .sp
            .clone()
            .ok_or("IsoZombie.tick_sp: the world has no single-player part")?;
        let rd = SpRead::new(squares, &spw);
        if self.path.live_enabled {
            self.path.live_ticks += 1;
        }
        self.preupdate(world)?;
        self.update_sp_with_sense(world, &rd, None, hearing)?;
        rd.check()
    }

    /// Split tick allows the caller to apply thump edits before postupdate.
    pub fn tick_sp_update(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn GetSquare,
    ) -> Result<(), String> {
        let spw = world
            .sp
            .clone()
            .ok_or("IsoZombie.tick_sp: the world has no single-player part")?;
        let rd = SpRead::new(squares, &spw);
        if self.path.live_enabled {
            self.path.live_ticks += 1;
        }
        self.preupdate(world)?;
        self.update_sp(world, &rd, None)?;
        rd.check()
    }
    pub fn tick_sp_postupdate(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn GetSquare,
    ) -> Result<(), String> {
        let spw = world
            .sp
            .clone()
            .ok_or("IsoZombie.tick_sp: the world has no single-player part")?;
        let rd = SpRead::new(squares, &spw);
        self.postupdate_sp(world, &rd, false)?;
        rd.check()
    }

    /// zombie.characters.IsoZombie.update -> updateInternal for the single-player zombie with a plain player target
    /// (no sounds, no corpses, no other zombies, no vehicles, no doors or windows in reach).
    fn update_sp(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        hearing: Hearing<'_>,
    ) -> Result<(), String> {
        self.update_sp_with_sense(world, rd, hearing, None)
    }

    #[allow(clippy::type_complexity)]
    fn update_sp_with_sense(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        hearing: Hearing<'_>,
        hearing_sp: Option<
            &mut dyn FnMut(&mut IsoZombie, &mut ZombieWorld, &SpRead) -> Result<(), String>,
        >,
    ) -> Result<(), String> {
        let mult = world.multiplier;
        let thirty = world.thirty_fps_multiplier();
        if world.lore.active_only == 1
            && super::iso_zombie::zombie_inactivity_phase(&world.lore)? != self.inactive
        {
            return Err(
                "IsoZombie.makeInactive: the zombie's activity phase changed (not ported)".into(),
            );
        }
        self.update_action_group(world, rd)?;
        if self.sp.thump.timer > 0 {
            self.sp.thump.timer -= 1;
        }
        // doDeferredMovement: the root movement the animation player accumulated goes to the next position
        // (`updateEmitter`, `checkZombieEntersPlayerBuilding`, `updateMovementStatistics`, `OnZombieUpdate` change
        // nothing the oracle shows)
        let updating = self
            .anim
            .as_ref()
            .is_some_and(|a| a.animation_updating_this_frame);
        self.do_deferred_movement(updating, rd);
        self.bonus_spot_time = pz_math::clamp(self.bonus_spot_time - mult, 0.0, f32::MAX);
        self.time_since_seen_flesh =
            pz_math::clamp(self.time_since_seen_flesh + mult, 0.0, f32::MAX);
        self.update_vehicle_collision(world, rd)?;
        // IsoGameCharacter.updateInternal: `if (this.current != null)` guards all of it (a zombie whose corpse was just
        // made by `die()` -> `removeFromSquare()` has no square until the next `postupdate`)
        if self.sp.current.is_none() {
            return Ok(());
        }
        self.update_alpha(world, rd);
        self.update_ballistics_target(world);
        // super.update() = IsoGameCharacter.updateInternal: the state timer, then StateMachine.update
        self.character.moving.state_event_delay_timer -= thirty;
        // IsoGameCharacter.updateInternal / IsoMovingObject.update: `lastX/Y/Z` are where the zombie stands now
        self.sp.last_x = self.character.moving.x;
        self.sp.last_y = self.character.moving.y;
        self.sp.last_z = self.character.moving.z;
        self.update_falling(world, rd)?;
        self.state_execute(world, rd)?;
        let cur = self.current_state;
        // `cur != StaggerBackState && != BurntToDeath && != FakeDeadZombieState && != ZombieFallDownState && !=
        // ZombieOnGroundState && != ZombieHitReactionState && != ZombieGetUpState` guards everything below (the
        // walk animation choice, the thump test, `damageSheetRope`, the target vector, `separate`, the corpse search)
        if matches!(
            cur,
            Some(ZombieState::StaggerBack)
                | Some(ZombieState::FakeDead)
                | Some(ZombieState::FallDown)
                | Some(ZombieState::OnGround)
                | Some(ZombieState::GetUp)
                | Some(ZombieState::FloorHitReaction)
                | Some(ZombieState::HitReaction)
                // `ensureOnTile` and everything after it is skipped while a crawler turns or the zombie climbs
                | Some(ZombieState::CrawlingTurn)
                | Some(ZombieState::ClimbFence)
                | Some(ZombieState::ClimbWindow)
        ) {
            return Ok(());
        }
        // `cur == PathFindState && finder.progress == notyetfound`: PlayAnim("ZombieIdle"), then
        // `def.animFrameIncrease = 0.08F + Rand.Next(1000) / 8000.0F; *= 0.5F`
        if cur == Some(ZombieState::PathFind)
            && self.path.finder_progress
                == crate::zombie::pathfind::path_find_behavior2::PathFindProgress::NotYetFound
            && !self.crawling
        {
            // (a crawler plays "ZombieCrawl" with `animFrameIncrease = 0`: no draw)
            let inc = 0.08f32 + world.rand.next(1000) as f32 / 8000.0f32;
            let _ = inc * 0.5f32;
        }
        self.try_thump(rd)?;
        self.damage_sheet_rope(world, rd.squares)?;
        self.allow_repath_delay = pz_math::clamp(self.allow_repath_delay - mult, 0.0, f32::MAX);
        if self.time_since_seen_flesh > self.memory as f32 && self.sp.target {
            self.sp.target = false;
        }
        if self.sp.target {
            self.sp.vector_to_target.x = rd.world.player.x;
            self.sp.vector_to_target.y = rd.world.player.y;
            self.sp.vector_to_target.x -= self.character.moving.x;
            self.sp.vector_to_target.y -= self.character.moving.y;
            self.update_zombie_tripping(world);
        }
        // Farming plants and campfire checks remain outside this slice.
        // IsoZombie.update: clear lastHeardSound outside the two supported
        // path states or ClimbThroughWindow.
        // The headless/no-hearing tick retains its original behavior.
        if let Some(respond_to_sound) = hearing_sp {
            if !matches!(
                self.current_state,
                Some(ZombieState::PathFind | ZombieState::WalkToward | ZombieState::ClimbWindow)
            ) {
                self.sp.last_heard_sound = None;
            }
            if self.time_since_seen_flesh > 240.0 && self.time_since_respond_to_sound > 5.0 {
                respond_to_sound(self, world, rd)?;
            }
        } else if let Some(respond_to_sound) = hearing {
            if !matches!(
                self.current_state,
                Some(ZombieState::PathFind | ZombieState::WalkToward | ZombieState::ClimbWindow)
            ) {
                self.sp.last_heard_sound = None;
            }
            if self.time_since_seen_flesh > 240.0 && self.time_since_respond_to_sound > 5.0 {
                respond_to_sound(self, world, rd.squares)?;
            }
        } else if self.sp.world_sound_made
            && self.time_since_seen_flesh > 240.0
            && self.time_since_respond_to_sound > 5.0
        {
            return Err("IsoZombie.RespondToSound: a zombie that answers the world sound of a hit is not ported".into());
        }
        // RespondToSound may reset the timer. Increment it afterwards, not
        // before the callback, even in the tick a sound starts a new path.
        self.time_since_respond_to_sound += thirty;
        self.separate(rd)?;
        self.update_search_for_corpse_sp(world, rd, thirty)
    }

    /// IsoGameCharacter.canCurrentStateRagdoll: `IStateFlagsSource.canRagdoll` is true, the two climbing states
    /// refuse a climb that is under way (their variable) and a zombie on the floor.
    pub(super) fn can_current_state_ragdoll(&self) -> bool {
        let under_way = match self.current_state {
            None => return false,
            Some(ZombieState::ClimbFence) => "ClimbingFence",
            Some(ZombieState::ClimbWindow) => "ClimbWindowStarted",
            _ => return true,
        };
        !self
            .sp
            .plain
            .get_variable(under_way)
            .is_some_and(|s| s.get_value_bool())
            && !self.on_floor
    }

    /// IsoZombie.updateZombieTripping: a sprinter that is not bumped and has a target trips with `Rand.NextBool(
    /// Rand.AdjustForFramerate(750))`.
    fn update_zombie_tripping(&mut self, world: &mut ZombieWorld) {
        // RandInterface.AdjustForFramerate off a server: `(int)(chance * (getLockFPS() / 30.0F))`, the lock 60
        let chance = (750.0f32 * (60.0f32 / 30.0f32)) as i32;
        if self.speed_type == 1
            && self.sp.bump.bump_type.is_empty()
            && self.sp.target
            && world.rand.next_bool(chance)
        {
            self.set_bump_type("trippingFromSprint");
        }
    }

    /// IsoZombie.updateInternal: a zombie whose `crawling` does not fit its action group switches to the other one: the
    /// animation set (`OnAnimDataChanged(false)`), `initializeStates()` (the AI state table) and the action group.
    fn update_action_group(&mut self, world: &mut ZombieWorld, rd: &SpRead) -> Result<(), String> {
        let Some(assets) = world.anim_assets.clone() else {
            return Ok(());
        };
        let (group, set) = if self.crawling {
            (assets.crawler_action_group, assets.crawler_anim_set)
        } else {
            (assets.action_group, assets.anim_set)
        };
        let mut anim = self
            .anim
            .take()
            .ok_or("IsoZombie.updateInternal: the zombie was made without the animation assets")?;
        let r = if anim.action_context.is_group(&group) {
            Ok(())
        } else {
            let r = {
                let mut owner = SpOwner {
                    z: self,
                    ctx: &mut anim.action_context,
                    rd,
                    bite: Some(Bite {
                        outfit: &mut world.outfit_rng,
                        combat: world.player_combat.as_deref_mut(),
                        strength: world.lore.strength,
                    }),
                };
                let mut env = Env {
                    owner: &mut owner,
                    rand: &mut world.rand,
                };
                anim.animator.on_anim_data_changed(Some(set), &mut env)
            };
            if r.is_ok() {
                self.sp.crawler_states = self.crawling;
                anim.action_context.set_group(group);
                // `previousState` reads `peekPreviousStateName()` live; the group change pushed the old state
                self.sp.previous_action_state = anim.action_context.peek_previous_state_name();
            }
            r
        };
        self.anim = Some(anim);
        r
    }

    /// getMaxStaggerTime of zombie.ai.states.VehicleCollisionMinorStaggerState (`force_to_time` 3) and
    /// VehicleCollisionOnGroundState (2)
    fn vehicle_collision_stagger_time(&self, world: &ZombieWorld, force_to_time: f32) -> f32 {
        let raw = force_to_time * self.sp.hit_force * self.sp.stagger_time_mod;
        world.multiplier_from_time_delta(pz_math::clamp(raw, 0.1, 0.2))
    }

    /// enter of the two states
    fn vehicle_collision_enter(&mut self, world: &ZombieWorld, force_to_time: f32) {
        let time = self.vehicle_collision_stagger_time(world, force_to_time);
        self.character.moving.state_event_delay_timer = time;
    }

    /// execute of the two states
    fn vehicle_collision_execute(&mut self, world: &ZombieWorld, force_to_time: f32) {
        if self.sp.vehicle_collision {
            let time = self.vehicle_collision_stagger_time(world, force_to_time);
            let timer = &mut self.character.moving.state_event_delay_timer;
            *timer = pz_math::min(time, *timer);
        }
    }

    /// StateMachine.update: the current state's `execute`.
    fn state_execute(&mut self, world: &mut ZombieWorld, rd: &SpRead) -> Result<(), String> {
        match self.current_state {
            None => Ok(()),
            Some(ZombieState::Idle) => self.idle_execute_sp(world, rd),
            Some(ZombieState::PathFind) if self.path.live_enabled => {
                self.path_find_execute_live(world, rd)
            }
            Some(ZombieState::PathFind) => self.path_find_execute(),
            Some(ZombieState::Lunge) => self.lunge_execute(world, rd),
            Some(ZombieState::Attack) => self.attack_execute(world, rd),
            Some(ZombieState::EatBody) => self.eat_body_execute(world, rd),
            Some(ZombieState::FaceTarget) => self.face_target_execute(rd),
            Some(ZombieState::TurnAlerted) => Ok(()), // base State.execute
            Some(ZombieState::WalkToward) => self.walk_toward_execute(world, rd),
            Some(ZombieState::StaggerBack) => {
                self.stagger_back_execute();
                Ok(())
            }
            // ZombieFallDownState and ZombieGetUpState have no execute (the base State's is empty)
            Some(ZombieState::FallDown) | Some(ZombieState::GetUp) => Ok(()),
            Some(ZombieState::OnGround) => self.on_ground_execute(world, rd),
            Some(ZombieState::FloorHitReaction | ZombieState::HitReaction) => {
                self.hit_reaction_execute(world.multiplier)
            }
            // ZombieReanimateState and CrawlingZombieTurnState have no execute
            Some(ZombieState::Reanimate) | Some(ZombieState::CrawlingTurn) => Ok(()),
            Some(ZombieState::Thump) => self.thump_execute(world, rd),
            Some(ZombieState::ClimbFence) => self.climb_fence_execute(world),
            Some(ZombieState::ClimbWindow) => self.climb_window_execute(world, rd),
            Some(ZombieState::ThrownOverFence) => self.thrown_over_fence_execute(world),
            Some(ZombieState::ThrownOutWindow) => self.thrown_out_window_execute(world),
            Some(ZombieState::ThrownIntoContainer) => self.thrown_into_container_execute(world),
            // BumpedState.execute only blocks a player's movement
            Some(ZombieState::Bumped) => Ok(()),
            // ZombieSittingState.execute only repositions network clients.
            Some(ZombieState::Sitting) => Ok(()),
            Some(ZombieState::RagdollOnGround) => self.ragdoll_on_ground_execute(world, rd),
            // ZombieFallingState and FakeDeadAttackState have no execute
            Some(
                ZombieState::Falling | ZombieState::FakeDeadAttack | ZombieState::GenericDefault,
            ) => Ok(()),
            Some(ZombieState::FakeDead) => self.fake_dead_execute(world),
            // zombie.ai.states.VehicleCollisionState.execute is empty
            Some(ZombieState::VehicleCollision) => Ok(()),
            Some(ZombieState::VehicleCollisionMinorStagger) => {
                self.vehicle_collision_execute(world, 3.0);
                Ok(())
            }
            Some(ZombieState::VehicleCollisionOnGround) => {
                self.vehicle_collision_execute(world, 2.0);
                Ok(())
            }
        }
    }

    fn state_enter(
        &mut self,
        state: ZombieState,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        match state {
            ZombieState::Idle => {
                self.idle_enter(world);
                Ok(())
            }
            ZombieState::PathFind => self.path_find_enter(),
            ZombieState::Lunge => {
                self.lunge_enter();
                Ok(())
            }
            ZombieState::Attack => self.attack_enter(),
            ZombieState::FaceTarget => Ok(()),
            ZombieState::TurnAlerted => self.turn_alerted_enter(),
            ZombieState::WalkToward => self.walk_toward_enter(),
            ZombieState::StaggerBack => {
                self.stagger_back_enter();
                Ok(())
            }
            ZombieState::FallDown => {
                self.fall_down_enter(world);
                Ok(())
            }
            ZombieState::OnGround => self.on_ground_enter(world, rd),
            ZombieState::GetUp => self.get_up_enter(),
            ZombieState::FloorHitReaction | ZombieState::HitReaction => self.hit_reaction_enter(),
            ZombieState::CrawlingTurn | ZombieState::GenericDefault => Ok(()),
            ZombieState::Thump => self.thump_enter(world),
            ZombieState::ClimbFence => self.climb_fence_enter(world, rd),
            ZombieState::ClimbWindow => self.climb_window_enter(world, rd),
            ZombieState::ThrownOverFence => self.thrown_over_fence_enter(),
            // the same as the climb's
            ZombieState::ThrownOutWindow => self.climb_window_enter(world, rd),
            ZombieState::ThrownIntoContainer => self.thrown_into_container_enter(),
            ZombieState::Bumped => self.bumped_enter(),
            ZombieState::EatBody => self.eat_body_enter(world),
            ZombieState::Sitting => {
                self.sp.sit_against_wall = true;
                self.on_floor = true;
                self.sp.knocked_down = false;
                Ok(())
            }
            ZombieState::RagdollOnGround => {
                self.ragdoll_on_ground_enter(world, rd);
                Ok(())
            }
            ZombieState::Falling => self.sp_clear_variable("bLandAnimFinished"),
            ZombieState::FakeDead => {
                self.fake_dead_enter(world, rd);
                Ok(())
            }
            ZombieState::FakeDeadAttack => self.fake_dead_attack_enter(world, rd),
            // zombie.ai.states.VehicleCollisionState.enter
            ZombieState::VehicleCollision => {
                self.character.moving.state_event_delay_timer = 0.0;
                Ok(())
            }
            ZombieState::VehicleCollisionMinorStagger => {
                self.vehicle_collision_enter(world, 3.0);
                Ok(())
            }
            ZombieState::VehicleCollisionOnGround => {
                self.vehicle_collision_enter(world, 2.0);
                Ok(())
            }
            ZombieState::Reanimate => {
                self.sp.notes.state = crate::zombie::audio::zombie_sounds::ZombieState::Idle;
                self.sp_clear_variable("ReanimateAnim")
            }
        }
    }

    fn state_exit(
        &mut self,
        state: ZombieState,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        match state {
            ZombieState::ClimbFence => self.climb_fence_exit(),
            ZombieState::ClimbWindow => self.climb_window_exit(),
            ZombieState::ThrownOverFence => self.thrown_over_fence_exit(),
            ZombieState::ThrownOutWindow => self.thrown_out_window_exit(),
            ZombieState::ThrownIntoContainer => self.thrown_into_container_exit(),
            ZombieState::Bumped => self.bumped_exit(rd),
            ZombieState::EatBody => {
                self.eat_body_exit();
                Ok(())
            }
            ZombieState::Idle
            | ZombieState::Lunge
            | ZombieState::FaceTarget
            | ZombieState::FakeDeadAttack
            | ZombieState::GenericDefault
            | ZombieState::Sitting => Ok(()),
            ZombieState::Falling => self.falling_exit(),
            ZombieState::FakeDead => {
                self.set_fake_dead(&mut world.rand, rd, false);
                Ok(())
            }
            ZombieState::TurnAlerted => self.turn_alerted_exit(rd),
            ZombieState::Reanimate => self.sp_clear_variable("ReanimateAnim"),
            ZombieState::Thump => {
                self.thump_exit();
                Ok(())
            }
            ZombieState::CrawlingTurn => {
                self.allow_repath_delay = 0.0;
                Ok(())
            }
            ZombieState::PathFind => self.path_find_exit(),
            ZombieState::Attack => self.attack_exit(),
            ZombieState::WalkToward => self.walk_toward_exit(),
            ZombieState::StaggerBack => {
                self.stagger_back_exit();
                Ok(())
            }
            ZombieState::FallDown => {
                self.fall_down_exit();
                Ok(())
            }
            // ZombieOnGroundState.exit, ZombieRagdollOnGroundState.exit and the vehicle collisions' are empty
            ZombieState::OnGround
            | ZombieState::RagdollOnGround
            | ZombieState::VehicleCollision
            | ZombieState::VehicleCollisionMinorStagger
            | ZombieState::VehicleCollisionOnGround => Ok(()),
            ZombieState::FloorHitReaction | ZombieState::HitReaction => {
                self.hit_reaction_exit(world)
            }
            ZombieState::GetUp => {
                self.get_up_exit();
                Ok(())
            }
        }
    }

    /// zombie.ai.StateMachine.changeRootState(newState, restart = false): leave the current state, remember it as the
    /// previous, enter the new one. (The `OnAIStateChange` Lua event: no handler modelled, UNKNOWN.)
    pub(crate) fn change_root_state(
        &mut self,
        new_state: Option<ZombieState>,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        if self.current_state == new_state {
            return Ok(());
        }
        let previous = self.current_state;
        if let Some(p) = previous {
            self.state_exit(p, world, rd)?;
        }
        self.sp.previous_state = previous;
        self.current_state = new_state;
        if let Some(n) = new_state {
            self.state_enter(n, world, rd)?;
        }
        Ok(())
    }

    /// StateMachineComponent.actionStateChanged: `AdvancedAnimator.setState(root, children)`, then the AI state the
    /// root action state is registered for (`initializeStates`) becomes the state machine's current state.
    fn action_state_changed_sp(
        &mut self,
        anim: &mut ZombieAnim,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let root = anim.action_context.get_current_state_name();
        let children = anim.action_context.get_child_state_names();
        anim.animator.set_state_names(&root, &children)?;
        let ai = super::iso_zombie_states::ai_state_for(&root, self.sp.crawler_states)?;
        let mut subs = Vec::new();
        for child in &children {
            let crawler = self.sp.crawler_states;
            let Some(sub) = super::iso_zombie_states::registered_ai_state(child, crawler)? else {
                // an action state without an AI state (`onground-ragdoll-breathing`)
                continue;
            };
            // the only sub state of the zombie action groups; `state_execute` and `anim_event` know no other
            if sub != ZombieState::CrawlingTurn {
                return Err(format!(
                    "IsoZombie.actionStateChanged: sub state '{child}' is not ported"
                ));
            }
            subs.push(sub);
        }
        self.change_root_state(Some(ai), world, rd)?;
        self.change_sub_states(&subs, world, rd)
    }

    /// zombie.ai.StateMachine.changeState after the root state: `ensureSubstateActive` for each sub state, then
    /// `removeSubstate` for the slots no longer wanted.
    fn change_sub_states(
        &mut self,
        subs: &[ZombieState],
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        let mut active = vec![false; self.sp.sub_states.len()];
        for &sub in subs {
            if Some(sub) == self.current_state {
                continue;
            }
            if let Some(i) = self.sp.sub_states.iter().position(|s| *s == Some(sub)) {
                active[i] = true;
                continue;
            }
            match self.sp.sub_states.iter().position(Option::is_none) {
                Some(i) => {
                    self.sp.sub_states[i] = Some(sub);
                    active[i] = true;
                }
                None => {
                    self.sp.sub_states.push(Some(sub));
                    active.push(true);
                }
            }
            self.state_enter(sub, world, rd)?;
        }
        for (i, active) in active.into_iter().enumerate() {
            if !active {
                if let Some(gone) = self.sp.sub_states[i].take() {
                    self.state_exit(gone, world, rd)?;
                }
            }
        }
        Ok(())
    }

    /// IsoZombie.postupdate -> IsoGameCharacter.postUpdateInternal: on an animation update frame the animation
    /// player, the turning flags, the action context, the animator and the player's angles; then
    /// `canSeeTarget = isTargetVisible()`.
    fn postupdate_sp(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        visual: bool,
    ) -> Result<(), String> {
        let mut anim = self
            .anim
            .take()
            .ok_or("IsoZombie.postupdate: the zombie was made without the animation assets")?;
        // super.postupdate() (IsoMovingObject): the movement is realised before postUpdateAnimating
        if let Err(e) = self.moving_postupdate(world, rd) {
            self.anim = Some(anim);
            return Err(e);
        }
        if self.sp.population_virtualization_pending {
            self.anim = Some(anim);
            return Ok(());
        }
        // the events the movement reported (a collision starting a climb), now that the action context is at hand
        for e in std::mem::take(&mut self.sp.climb.pending_events) {
            anim.action_context.report_event(e);
        }
        let r = if anim.animation_updating_this_frame {
            self.post_update_animating_sp(&mut anim, world, rd, visual)
        } else {
            Ok(())
        };
        self.anim = Some(anim);
        r?;
        self.regain_balance(world.multiplier);
        self.bleed_while_dragged(world);
        self.deposit(world, rd)?;
        // IsoZombie.postUpdateInternal: `current == null`: removeFromWorld, which lets the ragdoll go (a zombie that
        // left its corpse in this tick made a new one in the animation above)
        if self.sp.current.is_none() {
            self.release_ragdoll_controller();
            self.sp.ballistics_target = None;
        }
        // IsoZombie.postUpdateInternal: `canSeeTarget = isTargetVisible()`: `getCurrentSquare().isCouldSee(playerIndex)`;
        if !self.path.live_enabled {
            self.sp.can_see_target =
                self.sp.target && self.sp.current.is_some() && rd.world.could_see;
        }
        // `targetSeenTime > 0 && !canSeeTarget`: reset
        if self.sp.target_seen_time > 0.0 && !self.sp.can_see_target {
            self.sp.target_seen_time = 0.0;
        }
        Ok(())
    }

    /// The place and the look the grapple reads of this corpse
    fn note_grapple_party(&mut self) {
        let angle = self.anim_angle_radians();
        let m = &self.character.moving;
        let position = [m.x, m.y, m.z];
        let (on_floor, fall_on_front) = (self.on_floor, self.sp.fall_on_front);
        if let Some(d) = self.sp.dragged.as_mut() {
            let own = &mut d.grapple.own;
            own.position = position;
            own.forward.set_length_and_direction(angle, 1.0);
            (own.on_floor, own.fall_on_front) = (on_floor, fall_on_front);
        }
    }

    /// What the animator asked of a held corpse: setTargetAndCurrentDirection and setPosition
    fn follow_grapple_anim(&mut self, anim: &ZombieAnim) -> Result<(), String> {
        let Some(d) = self.sp.dragged.as_mut() else {
            return Ok(());
        };
        d.grapple.grapple_anim = anim.animator.tracks().iter().any(|t| t.is_grappler());
        let (turned, moved) = (d.grapple.turned.take(), d.grapple.moved.take());
        if let Some(dir) = turned {
            self.character.set_forward_direction(dir.x, dir.y)?;
            if let Some(p) = self.sp.anim_player.as_mut() {
                p.set_target_and_current_direction(dir.x, dir.y);
            }
        }
        if let Some([x, y, z]) = moved {
            self.set_x(x);
            self.set_y(y);
            self.set_z(z);
        }
        Ok(())
    }

    /// zombie.characters.IsoZombie.postUpdateInternal: a dragged corpse bleeds on the floor
    fn bleed_while_dragged(&mut self, world: &mut ZombieWorld) {
        if !self.held_by().is_some_and(|g| g.other.moving) {
            return;
        }
        if !(self.sp.dragged.as_ref()).is_some_and(|d| d.blood_splat_amount > 0) {
            return;
        }
        let chance = 2.0 * (1.0 / world.multiplier);
        let mut spent = 0;
        if (world.rand.next(chance as i32) as f32) < chance * 0.3 {
            self.splat_blood_floor(world);
            spent += 2;
        }
        if world.rand.next(chance as i32) == 0 {
            self.splat_blood_floor(world);
            spent += 2;
        }
        if let Some(d) = self.sp.dragged.as_mut() {
            d.blood_splat_amount -= spent;
        }
    }

    /// zombie.characters.IsoGameCharacter.splatBloodFloor
    fn splat_blood_floor(&self, world: &mut ZombieWorld) {
        if self.sp.current.is_none() {
            return;
        }
        let m = &self.character.moving;
        let at = [m.x, m.y, m.z];
        let spill = |world: &mut ZombieWorld, kinds: i32| {
            let kind = world.rand.next(kinds);
            world
                .floor_blood
                .push(crate::zombie::iso::floor_blood::Spill { at, kind });
        };
        if self.is_dead() && world.rand.next(10) == 0 {
            spill(world, 20);
        }
        if world.rand.next(14) == 0 {
            spill(world, 8);
        }
        if world.rand.next(50) == 0 {
            spill(world, 20);
        }
    }

    fn post_update_animating_sp(
        &mut self,
        anim: &mut ZombieAnim,
        world: &mut ZombieWorld,
        rd: &SpRead,
        visual: bool,
    ) -> Result<(), String> {
        self.sp_ensure_anim_player();
        self.sp_update_player_forward();
        self.note_grapple_party();
        // updateVerticalAimAngle: current and target are both 0
        let should_be_turning = self.should_be_turning();
        self.sp.is_turning = should_be_turning;
        let t90 = self.should_be_turning90();
        self.sp.is_turning90 = t90;
        let ta = self.should_be_turning_around();
        self.set_turning_around(anim, rd, &mut world.rand, ta)?;
        let changed = {
            let view = SpView { z: self, rd };
            anim.action_context.update(&view)
        };
        rd.check()?;
        self.finish_eat_draws(&mut world.rand);
        if changed {
            self.sp.previous_action_state = anim.action_context.peek_previous_state_name();
            self.action_state_changed_sp(anim, world, rd)?;
        }
        let dt = world.time_delta() * anim.animation_time_scale;
        // `if (this.getCurrentSquare() != null) getAdvancedAnimator().update(animDeltaT)`: a zombie that just became a
        // corpse (`removeFromSquare`) is not animated this tick
        if self.sp.current.is_some() {
            let mut owner = SpOwner {
                z: self,
                ctx: &mut anim.action_context,
                rd,
                bite: Some(Bite {
                    outfit: &mut world.outfit_rng,
                    combat: world.player_combat.as_deref_mut(),
                    strength: world.lore.strength,
                }),
            };
            let mut env = Env {
                owner: &mut owner,
                rand: &mut world.rand,
            };
            anim.animator.update(dt, &mut env)?;
        }
        rd.check()?;
        self.follow_grapple_anim(anim)?;
        for e in [
            "ActiveAnimFinished",
            "ActiveAnimFinishing",
            "ActiveAnimLooped",
        ] {
            anim.action_context.clear_event(e);
        }
        self.apply_deltas();
        // updateAnimPlayer: updateForwardDirection, then AnimationPlayer.Update(deltaT): updateRagdoll, the tracks, then
        // DoAngles
        self.sp_update_player_forward();
        if visual {
            self.update_ragdoll(anim, world, rd)?;
        } else {
            self.release_ragdoll_controller();
        }
        {
            let mut owner = SpOwner {
                z: self,
                ctx: &mut anim.action_context,
                rd,
                bite: Some(Bite {
                    outfit: &mut world.outfit_rng,
                    combat: world.player_combat.as_deref_mut(),
                    strength: world.lore.strength,
                }),
            };
            let mut env = Env {
                owner: &mut owner,
                rand: &mut world.rand,
            };
            anim.animator.update_animation_player(dt, &mut env)?;
        }
        rd.check()?;
        // updateAnimation_NonVisualOnly: DoAngles, then calculateDeferredMovement
        let ragdolling = self.is_ragdoll();
        if let Some(p) = self.sp.anim_player.as_mut() {
            if !ragdolling {
                p.do_angles(dt);
            }
            if visual {
                // IsoGameCharacter.onAnimPlayerCreated registers these Human
                // bindings; player-specific weapon reparenting is not used.
                p.set_counter_rotation_bone("Bip01");
                p.set_twist_bones(&[
                    "Bip01_Pelvis",
                    "Bip01_Spine",
                    "Bip01_Spine1",
                    "Bip01_Neck",
                    "Bip01_Head",
                ]);
                p.set_pose_ragdolling(ragdolling);
                let clips = &world
                    .anim_assets
                    .as_ref()
                    .ok_or("missing zombie visual assets")?
                    .clips;
                let skin = clips
                    .skinning_data()
                    .ok_or("missing zombie animation skinning data")?;
                let normalize = p.standard_pose_needs_first_frame(skin);
                anim.animator
                    .calculate_deferred_movement_with_normalization(p, normalize)?;
                p.update_standard_pose_from_clips(clips, anim.animator.tracks(), true)?;
                p.set_bone_transforms_time_delta(dt);
            } else {
                anim.animator.calculate_deferred_movement(p)?;
            }
        }
        if visual {
            self.post_update_ragdoll(anim, world, dt);
        }
        Ok(())
    }

    /// IsoGameCharacter.applyDeltas: the animation player's step deltas from the character's move and turn deltas
    /// (the ported states' `getDeltaModifiers` change nothing; no path to turn to an obstacle).
    fn apply_deltas(&mut self) {
        let move_delta = self.sp.move_delta;
        let mut turn_delta = self.character.turn_delta_normal;
        let twist_delta = turn_delta * 1.8f32;
        if !self.sp.is_turning {
            turn_delta = 0.0;
        }
        let movement_turn_multiplier = f32::max(1.0f32 - move_delta / 2.0f32, 0.0f32);
        let max_twist = (std::f64::consts::PI / 180.0) as f32 * self.sp.max_twist;
        if let Some(p) = self.sp.anim_player.as_mut() {
            p.angle_step_delta = movement_turn_multiplier * turn_delta;
            p.angle_twist_delta = movement_turn_multiplier * twist_delta;
            p.max_twist_angle = max_twist;
        }
    }

    /// IsoGameCharacter.pathToLocation(int, int, int): the behaviour's goal is the square, then `pathToAux`.
    pub fn path_to_location(&mut self, x: i32, y: i32, z: i32, rd: &SpRead) -> Result<(), String> {
        let m = &self.character.moving;
        let chr = (m.x, m.y, m.z);
        self.path.path_to_location(chr, x, y, z);
        self.path_to_aux(x as f32 + 0.5, y as f32 + 0.5, z as f32, rd)
    }

    /// IsoGameCharacter.setDirectionAngle(getAnimAngle()) as setForwardDirectionFromAnimAngle runs it, from the
    /// radians of that angle: degrees, back to radians, then the direction of their cosine and sine.
    pub(crate) fn set_direction_angle_radians(&mut self, radians: f32) -> Result<(), String> {
        let degrees = (180.0f32 / std::f32::consts::PI) * radians;
        let a = f64::from((std::f64::consts::PI / 180.0) as f32 * degrees);
        self.character.set_forward_direction(
            crate::java_fdlibm::cos(a) as f32,
            crate::java_fdlibm::sin(a) as f32,
        )
    }

    /// IsoGameCharacter.pathToSound(int, int, int): the behaviour's goal is the sound's square, then `pathToAux`.
    pub fn path_to_sound(&mut self, x: i32, y: i32, z: i32, rd: &SpRead) -> Result<(), String> {
        let m = &self.character.moving;
        let chr = (m.x, m.y, m.z);
        self.path.path_to_sound(chr, x, y, z);
        self.path_to_aux(x as f32 + 0.5, y as f32 + 0.5, z as f32, rd)
    }

    /// IsoGameCharacter.pathToAux (single-player, a zombie): the line between the zombie and the goal decides whether it
    /// walks straight (`bPathfind` false, `setMoving(true)`) or needs the path finder (`bPathfind` true,
    /// `setMoving(false)`).
    pub(crate) fn path_to_aux(
        &mut self,
        x: f32,
        y: f32,
        z: f32,
        rd: &SpRead,
    ) -> Result<(), String> {
        let m = &self.character.moving;
        let (mx, my, mz) = (m.x, m.y, m.z);
        let mut b_line_clear = true;
        // IsoUtils.DistanceManhatten: `abs(x1 - x2) + abs(y1 - y2)`
        let manhatten = (x - mx).abs() + (y - my).abs();
        // the chunk test is the nested `if` of the Java, one condition here
        if pz_math::fastfloor(z) == pz_math::fastfloor(mz)
            && manhatten <= 30.0f32
            && rd
                .world
                .has_chunk_for_square(pz_math::fastfloor(x), pz_math::fastfloor(y))
        {
            // flags: 1 (ignore doors) | 2 (close to walls); a zombie has no cost check
            b_line_clear = !crate::zombie::pathfind::line_clear_collide_main::is_not_clear_old(
                rd.squares,
                &rd.world.alias,
                mx,
                my,
                x,
                y,
                pz_math::fastfloor(z),
                3,
            )?;
        }
        if b_line_clear {
            if let Some(cur) = Self::sp_square(rd.squares, mx, my, mz).filter(|c| c.has_stairs()) {
                let to = (
                    pz_math::fastfloor(x),
                    pz_math::fastfloor(y),
                    pz_math::fastfloor(z),
                );
                b_line_clear = cur.is_same_staircase(&Sq(rd.squares), to);
            }
        }
        if b_line_clear {
            // CanUsePathfindState(): !GameServer.server
            self.sp_set_bool("bPathfind", false)?;
            self.sp_set_bool("bMoving", true)
        } else {
            self.sp_set_bool("bPathfind", true)?;
            self.sp_set_bool("bMoving", false)
        }
    }
}

/// The zombie's variables as the action context's conditions read them: the callbacks and the plain variables.
struct SpView<'a> {
    z: &'a IsoZombie,
    rd: &'a SpRead<'a>,
}

impl IAnimationVariableSource for SpView<'_> {
    fn get_variable(&self, key: &str) -> Option<AnimationVariableSlot> {
        self.z.sp_get_variable(key, self.rd)
    }
}

/// The zombie as the animator's character: its action context's state variables first, then its own variables;
/// anim events run the registered handlers, report to the action context and reach the current AI state.
struct SpOwner<'a, 'b> {
    z: &'a mut IsoZombie,
    ctx: &'a mut ActionContext,
    rd: &'a SpRead<'a>,
    /// what a bite needs beside the zombie (`None` where no attack event can come)
    bite: Option<Bite<'b>>,
}

impl SpOwner<'_, '_> {
    /// IsoGameCharacter.OnAnimEvent_PlaySound: `getEmitter().playSoundImpl(file, this)`.
    fn play_sound_impl(
        &mut self,
        file: Option<&str>,
        rand: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        self.z.note_sound(file);
        play_sound_impl(self.rd.world.game_sounds.as_ref(), file, rand)
    }
}

/// CharacterSoundEmitter.playSoundImpl(file, proxy) -> FMODSoundEmitter.playSoundImpl: `GameSounds.getSound(file)` is
/// null for a null or empty name (nothing is played, no draw); else `getRandomClip()` draws `Rand.Next(clips.size())`
/// and `addSound` draws nothing. A sound no script defines is made by `getOrCreateSound` with one clip. The sound's
/// own playing (FMOD) changes no state this port keeps.
pub(crate) fn play_sound_impl(
    game_sounds: Option<&Rc<GameSounds>>,
    file: Option<&str>,
    rand: &mut RandAbstract<Random>,
) -> Result<(), String> {
    let Some(file) = file.filter(|f| !f.is_empty()) else {
        return Ok(());
    };
    let sounds = game_sounds.ok_or("PlaySound: the sound scripts are not loaded")?;
    match sounds.sound_by_name.get(file) {
        Some(&index) => {
            sounds.sound(index).get_random_clip(rand)?;
        }
        None => {
            rand.next(1);
        }
    }
    Ok(())
}

impl IsoZombie {
    /// zombie.characters.IsoGameCharacter.playSound(file), asked for by the live player's side
    pub fn play_live_sound(&mut self, world: &mut ZombieWorld, file: &str) -> Result<(), String> {
        let sounds = world.sp.as_ref().and_then(|sp| sp.game_sounds.clone());
        self.note_sound(Some(file));
        play_sound_impl(sounds.as_ref(), Some(file), &mut world.rand)
    }

    /// The sound of a `play_sound_impl` on the zombie's emitter, for the host
    pub(crate) fn note_sound(&mut self, file: Option<&str>) {
        if let Some(f) = file.filter(|f| !f.is_empty()) {
            self.sp
                .notes
                .push(crate::zombie::audio::zombie_sounds::ZombieCue::Play(
                    f.to_string(),
                ));
        }
    }
}

impl IAnimationVariableSource for SpOwner<'_, '_> {
    fn get_variable(&self, key: &str) -> Option<AnimationVariableSlot> {
        self.ctx
            .get_variable(key)
            .or_else(|| self.z.sp_get_variable(key, self.rd))
    }
}

impl AnimatorOwner for SpOwner<'_, '_> {
    fn is_player_ready(&self) -> bool {
        self.z.sp.anim_player.is_some()
    }

    fn grapple(&mut self) -> Option<&mut super::grapple::Grapple> {
        self.z.sp.dragged.as_mut().map(|d| &mut d.grapple)
    }

    /// IsoGameCharacter.OnAnimEvent: the handler registered for the event's name, then `ActionContext.reportEvent`,
    /// then `StateMachine.stateAnimEvent` (the current state's `animEvent` for the base layer).
    fn on_anim_event(
        &mut self,
        layer_depth: i32,
        layer_state_name: Option<&str>,
        _track: Option<&AnimationTrack>,
        event: &AnimEvent,
        rand: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        let Some(name) = event.event_name.as_deref() else {
            return Ok(());
        };
        if string_utils::is_null_or_whitespace(Some(name)) {
            return Ok(());
        }
        if ANIM_EVENT_HANDLERS
            .iter()
            .any(|h| java::equals_ignore_case(h, name))
        {
            match (&event.kind, name.to_ascii_lowercase().as_str()) {
                (
                    AnimEventKind::SetVariable {
                        variable_reference,
                        set_variable_value,
                    },
                    "setvariable",
                ) => {
                    if variable_reference.sub_variable_source_name.is_some() {
                        return Err("SetVariable: a sub variable source is not ported".into());
                    }
                    self.z
                        .sp_set_string(&variable_reference.name, set_variable_value)?;
                }
                (_, "clearvariable") => {
                    if let Some(p) = event.parameter_value.as_deref() {
                        let r = AnimationVariableReference::from_raw_variable_name(p);
                        if r.sub_variable_source_name.is_some() {
                            return Err("ClearVariable: a sub variable source is not ported".into());
                        }
                        self.z.sp_clear_variable(&r.name)?;
                    }
                }
                // IsoZombie.DoFootstepSound(type): the sound manager's listener test and the zombie footstep manager's
                // queue are the sound host's (no state, no random draw: the oracle's draw counts cover it)
                (_, "footstep") => {
                    self.z
                        .sp
                        .notes
                        .push(crate::zombie::audio::zombie_sounds::ZombieCue::Footstep(
                            event.parameter_value.clone().unwrap_or_default(),
                        ))
                }
                // IsoGameCharacter.OnAnimEvent_PlaySound: `getEmitter().playSoundImpl(file, this)`
                (_, "playsound") => self.play_sound_impl(event.parameter_value.as_deref(), rand)?,
                // OnAnimEvent_PlaySoundNoBlend asks the layer whether it blends: no zombie animation raises it
                (_, "playsoundnoblend") => {
                    return Err(
                        "IsoGameCharacter.OnAnimEvent_PlaySoundNoBlend is not ported".into(),
                    )
                }
                // IsoGameCharacter.OnAnimEvent_FallOnFront / _SetOnFloor / _SetKnockedDown: the boolean listeners
                // (`Boolean.parseBoolean(event.parameterValue)`); `GameClient.client` is false
                (_, "fallonfront") => {
                    self.z.sp.fall_on_front = parse_boolean(event.parameter_value.as_deref())
                }
                (_, "setonfloor") => {
                    self.z.on_floor = parse_boolean(event.parameter_value.as_deref())
                }
                (_, "setknockeddown") => {
                    self.z.sp.knocked_down = parse_boolean(event.parameter_value.as_deref())
                }
                // OnAnimEvent_IsAlmostUp: setOnFloor(false), setKnockedDown(false), setSitOnGround(false)
                (_, "isalmostup") => {
                    self.z.on_floor = false;
                    self.z.sp.knocked_down = false;
                    self.z.sp.sit_against_wall = false;
                }
                _ => {
                    return Err(format!(
                        "IsoGameCharacter.OnAnimEvent: the handler of '{name}' is not ported"
                    ))
                }
            }
        }
        self.ctx.report_event_for_state(layer_state_name, name);
        if layer_depth <= 0 {
            // StateMachine.stateAnimEvent: the current state's animEvent
            if self.z.current_state == Some(ZombieState::Attack) {
                self.z
                    .attack_anim_event(self.ctx, rand, self.bite.as_mut(), self.rd, event)?;
            }
            // ZombieFallingState has only the character's own FallOnFront
            if self.z.current_state == Some(ZombieState::FakeDeadAttack) {
                self.z
                    .fake_dead_attack_anim_event(rand, self.bite.as_mut(), self.rd, event)?;
            }
            // ZombieFallDownState.animEvent: FallOnFront (as the character's listener), PlayDeathSound (a death)
            if self.z.current_state == Some(ZombieState::FallDown) {
                if java::equals_ignore_case(name, "FallOnFront") {
                    self.z.sp.fall_on_front = parse_boolean(event.parameter_value.as_deref());
                }
                if java::equals_ignore_case(name, "PlayDeathSound") {
                    return Err(
                        "ZombieFallDownState.animEvent: PlayDeathSound (a death) is not ported"
                            .into(),
                    );
                }
            }
            if matches!(
                self.z.current_state,
                Some(ZombieState::FloorHitReaction | ZombieState::HitReaction)
            ) {
                self.z.hit_reaction_anim_event(event, self.rd)?;
            }
            if self.z.current_state == Some(ZombieState::CrawlingTurn) {
                self.z.crawling_turn_anim_event(event)?;
            }
            match self.z.current_state {
                Some(ZombieState::ClimbFence) => {
                    self.z.climb_fence_anim_event(rand, self.rd, event)?
                }
                Some(ZombieState::ClimbWindow) => {
                    self.z.climb_window_anim_event(rand, self.rd, event)?
                }
                Some(ZombieState::Bumped) => self.z.bumped_anim_event(event),
                _ => self.z.thrown_anim_event(rand, self.rd, event)?,
            }
            // ZombieReanimateState.animEvent: FallOnFront, ReanimateAnimFinishing
            if self.z.current_state == Some(ZombieState::Reanimate) {
                if java::equals_ignore_case(name, "FallOnFront") {
                    self.z.sp.fall_on_front = parse_boolean(event.parameter_value.as_deref());
                }
                if java::equals_ignore_case(name, "ReanimateAnimFinishing") {
                    self.z.sp.reanimate = false;
                    self.z.sp.fall_on_front = true;
                }
            }
            // StaggerBackState.animEvent: FallOnFront, SetState (an FMOD parameter)
            if self.z.current_state == Some(ZombieState::StaggerBack) {
                if java::equals_ignore_case(name, "FallOnFront") {
                    self.z.sp.fall_on_front = parse_boolean(event.parameter_value.as_deref());
                }
                if java::equals_ignore_case(name, "SetState") {
                    self.z.sp.notes.state =
                        crate::zombie::audio::zombie_sounds::ZombieState::Pushed;
                }
            }
        }
        // the sub states' animEvent, for an event of a sub layer or of no layer
        if layer_depth != 0
            && self
                .z
                .sp
                .sub_states
                .contains(&Some(ZombieState::CrawlingTurn))
        {
            self.z.crawling_turn_anim_event(event)?;
        }
        Ok(())
    }

    /// AnimationVariableReference.setVariable(character, boolean): the character's variable of that name.
    fn set_variable_bool(
        &mut self,
        reference: &AnimationVariableReference,
        value: bool,
    ) -> Result<(), String> {
        if reference.sub_variable_source_name.is_some() {
            return Err(
                "AnimationVariableReference.setVariable: a sub variable source is not ported"
                    .into(),
            );
        }
        if self.ctx.get_variable(&reference.name).is_some() {
            return Err(
                "AnimationVariableReference.setVariable: an action state's variable slot is not ported"
                    .into(),
            );
        }
        self.z.sp_set_bool(&reference.name, value)
    }

    /// IAnimationVariableSlot.setValue(float) of the existing `maxTwist` slot: `setMaxTwist(degrees)`.
    fn set_variable_float(&mut self, key: &str, value: f32) -> Result<(), String> {
        if java::equals_ignore_case(key, "maxTwist") {
            self.z.sp.max_twist = value;
            Ok(())
        } else {
            Err(format!(
                "IAnimationVariableSlot.setValue(float) of '{key}': not ported"
            ))
        }
    }
}
