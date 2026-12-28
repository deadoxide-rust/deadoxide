//! What a live animal reads of the world and does to it. The original reaches the cell, the items, the vehicles and
//! the players through singletons; here the host (the Lua session or a test) answers them through [`AnimalGround`],
//! and what only happens to others (blood, sounds, experience, a hurt player) leaves as an [`Effect`].
use super::super::animal_data::AnimalEnv;
use super::super::animal_gene::{AnimalGene, Rand};
use super::super::animal_zone::AnimalZone;
use super::super::iso_animal::AnimalDefs;
use crate::zombie::iso::iso_meta_grid::AnimalZoneRef;

/// A live animal in [`super::LiveAnimals`]: `animalId` is no key, for an animal that grows keeps the id of the one it
/// was.
pub type Key = u32;
/// The place of an IsoGridSquare
pub type Square = (i32, i32, i32);
/// An InventoryItem, by the host's own number (its id)
pub type ItemKey = i64;

/// An `IsoMovingObject` or `IsoGameCharacter` an animal holds on to
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Animal(Key),
    /// By player index
    Player(i32),
    Zombie(u32),
}

/// The perk levels an animal reads of a player
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Perks {
    pub tracking: i32,
    pub sneak: i32,
    pub lightfoot: i32,
    pub nimble: i32,
    pub husbandry: i32,
    pub aiming: i32,
}

/// A player or a zombie as the animals see it
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Person {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// `getCurrentSquare()`
    pub square: Option<Square>,
    pub dead: bool,
    /// `isExistInTheWorld()`
    pub exists: bool,
    pub in_vehicle: bool,
    pub online_id: i16,
    /// `isPlayerMoving()`
    pub moving: bool,
    pub running: bool,
    pub sprinting: bool,
    pub sneaking: bool,
    pub outside: bool,
    pub invisible: bool,
    pub ghost: bool,
    /// `callOut`
    pub call_out: bool,
    /// `isLuringAnimals`
    pub luring: bool,
    /// `isReanimatedForGrappleOnly()` of a zombie
    pub grapple_only: bool,
    /// IsoMovingObject.width
    pub width: f32,
    pub perks: Perks,
}

/// The class of an item an animal may eat
#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    /// Food: `getFoodType`, `isRotten`, `getHungerChange`, `getHungChange`, `getThirstChange`
    Food {
        food_type: Option<String>,
        rotten: bool,
        hunger_change: f32,
        hung_change: f32,
        thirst_change: f32,
    },
    /// DrainableComboItem: `getCurrentUses`
    Drainable {
        uses: i32,
    },
    Other,
}

/// An InventoryItem as the animals see it
#[derive(Clone, Debug, PartialEq)]
pub struct ItemFacts {
    pub full_type: String,
    /// `getAnimalFeedType()`
    pub feed_type: Option<String>,
    pub kind: ItemKind,
    /// `isPureWater(true)`
    pub pure_water: bool,
    /// The square of its IsoWorldInventoryObject; `None` when it lies on no square
    pub square: Option<Square>,
    /// `getFluidContainer()`: its amount when it is pure milk of the animal asked for, 0 otherwise
    pub milk: f32,
}

/// What takes the place of an eaten item
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replacement {
    /// `getReplaceOnUse()`
    OnUse,
    /// `getReplaceOnDeplete()`
    OnDeplete,
}

/// Where an animal looks for food
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    /// The container of the feeding trough whose master object is on this square
    Trough(Square),
    /// The `TrailerAnimalFood` part of a vehicle
    Vehicle(i32),
}

/// What a fertilized egg becomes
#[derive(Clone, Debug, PartialEq)]
pub struct FertileEgg {
    /// `setBaseHunger` and `setHungChange`: the gene of the egg's size
    pub hunger: f32,
    pub time_to_hatch: i32,
    pub animal: String,
    pub breed: String,
    pub genome: super::super::animal_gene::FullGenome,
    pub mother_id: i32,
}

/// What an animal can run against: an IsoDoor, an IsoThumpable or any other object (`thumpTarget`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumpTarget {
    pub square: Square,
    /// `getObjectIndex()`
    pub index: i32,
    /// An IsoThumpable, not an IsoDoor
    pub is_thumpable: bool,
}

/// What a blow left of a thumped object
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thumped {
    Standing,
    /// An open door or gate: nothing was hit
    Open,
    Destroyed,
}

/// What `DesignationZoneAnimal.check` finds on one square
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ZoneSquare {
    pub have_roof: bool,
    /// The objects of the square, in order
    pub objects: Vec<ZoneObject>,
    /// The animal bodies among the static moving objects
    pub corpses: Vec<i32>,
}

/// One object of a square that matters to an animal zone
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneObject {
    /// An IsoWorldInventoryObject: `isItemFood`, `isItemDung`, `isItemFeather`
    Item {
        item: ItemKey,
        food: bool,
        dung: bool,
        feather: bool,
    },
    /// An IsoFeedingTrough with `getLinkedY() == 0`
    Trough,
    /// An IsoHutch that is no slave
    Hutch,
    /// An object with IsoFlagType.water
    Water,
}

/// A sound of zombie.WorldSoundManager.WorldSound an animal heard, with `getSoundAttractAnimal`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeardSound {
    pub x: i32,
    pub y: i32,
    pub radius: i32,
    pub attract: f32,
    /// The source is an IsoRadio or IsoTelevision
    pub from_device: bool,
    /// `sourceIsVehicle()`
    pub from_vehicle: bool,
    /// The source is an IsoPlayer
    pub player: Option<i32>,
}

/// The world of the live animals. Every square is by place; a square not loaded answers false.
pub trait AnimalGround {
    /// IsoCell.getGridSquare(x, y, z) != null
    fn loaded(&self, sq: Square) -> bool;
    /// IsoCell.getChunkForGridSquare != null
    fn chunk_loaded(&self, x: i32, y: i32) -> bool;
    /// IsoGridSquare.isFree(bCountOtherCharacters)
    fn is_free(&self, sq: Square, count_characters: bool) -> bool;
    /// IsoGridSquare.haveRoof
    fn have_roof(&self, sq: Square) -> bool;
    /// `getProperties().has(IsoFlagType.smoke)`
    fn has_smoke(&self, sq: Square) -> bool;
    /// An object of the square has IsoFlagType.water
    fn has_water(&self, sq: Square) -> bool;
    /// IsoGridSquare.getPuddleFloor() != null
    fn has_puddle(&self, sq: Square) -> bool;
    /// The floor has `grassFloor` and IsoGridSquare.checkHaveGrass()
    fn has_grass(&self, sq: Square) -> bool;
    /// IsoGridSquare.removeGrass
    fn remove_grass(&mut self, sq: Square);
    /// IsoGridSquare.isBlockedTo
    fn is_blocked_to(&self, sq: Square, to: Square) -> bool;
    /// IsoGridSquare.isWallTo
    fn is_wall_to(&self, sq: Square, to: Square) -> bool;
    /// IsoGridSquare.isWindowTo
    fn is_window_to(&self, sq: Square, to: Square) -> bool;
    /// IsoGridSquare.isHoppableTo
    fn is_hoppable_to(&self, sq: Square, to: Square) -> bool;
    /// IsoGridSquare.TreatAsSolidFloor
    fn solid_floor(&self, sq: Square) -> bool;
    /// IsoGridSquare.HasStairs, and `isSameStaircase` with the place given
    fn stairs(&self, sq: Square, to: Square) -> Option<bool>;
    /// PolygonalMap2.getApparentZ(IsoGridSquare)
    fn apparent_z(&self, sq: Square) -> f32;
    /// `has(IsoFlagType.HoppableW)`, or HoppableN
    fn hoppable(&self, sq: Square, west: bool) -> bool;
    /// The doors and windows of PathFindBehavior2.checkDoorHoppableWindow: the animal opens a closed door of its way
    /// as the original does; true when what stands between the squares stops it
    fn door_or_window_stops(&mut self, from: Square, to: Square) -> bool;
    /// `getBuilding() != null`
    fn in_building(&self, sq: Square) -> bool;
    /// IsoMovingObject.getGlobalMovementMod(true): the plants of the square and of the feeler's rustle (a draw each),
    /// and 0.75 on stairs
    fn movement_mod(
        &mut self,
        sq: Option<Square>,
        feeler: Option<Square>,
        z: f32,
        rand: &mut Rand,
    ) -> f32;
    /// IsoMovingObject.doStairs and handleSlopedSurface: where it stands after a step that ended on `current`
    fn settle(
        &self,
        last: Option<Square>,
        current: Option<Square>,
        at: (f32, f32, f32),
    ) -> (f32, f32, f32);
    /// IsoMetaGrid's animal zone of an id
    fn animal_zone(&self, id: (i64, i64)) -> Option<&AnimalZone>;
    /// The other zone of a junction
    fn zone_by_ref(&self, zone: AnimalZoneRef) -> Option<&AnimalZone>;
    /// IsoGridSquare.testCollideAdjacent(animal, dx, dy, dz)
    fn collides(&self, sq: Square, dx: i32, dy: i32, dz: i32) -> bool;
    /// PolygonalMap2.lineClearCollide with its flags: true when something is in the way
    fn line_collides(&self, from: (f32, f32), to: (f32, f32), z: i32, flags: i32) -> bool;
    /// PolygonalMap2.resolveCollision against the vehicles: where a step from `at` to `next` ends
    fn slide_along_vehicles(&self, at: (f32, f32, f32), next: (f32, f32)) -> (f32, f32);
    /// zombie.characters.animals.IsoAnimal.getCanAttachAnimalObject: a tree or an object with CanAttachAnimal
    fn can_attach_animal(&self, sq: Square) -> bool;
    /// IsoGridSquare.testCollideSpecialObjects, else getHoppableTo, when it is an IsoThumpable or an IsoDoor
    fn thumpable_between(&self, from: Square, to: Square) -> Option<ThumpTarget>;
    /// The blow of an animal on an object: IsoThumpable.animalHit, or `Damage(100 * damage)` on any other
    fn thump(&mut self, target: ThumpTarget, damage: f32) -> Thumped;

    /// A player or a zombie; `None` once it is gone
    fn person(&self, who: Who) -> Option<Person>;
    /// The players and the zombies of the cell's object list, in its order
    fn people(&self) -> Vec<Who>;
    /// IsoPlayer.CanSee of the animal at a place, from the animal's side
    fn can_see(&self, from: (f32, f32, f32), who: Who) -> bool;

    fn item(&self, item: ItemKey, milk_type: Option<&str>) -> Option<ItemFacts>;
    /// The items of a container, in its order; `None` without the container
    fn items_in(&self, store: Store) -> Option<Vec<ItemKey>>;
    /// The trough whose container holds the item
    fn trough_of(&self, item: ItemKey) -> Option<Square>;
    /// `getFluidContainer().removeFluid(amount)`
    fn remove_fluid(&mut self, item: ItemKey, amount: f32);
    /// `setHungChange` and `setThirstChange` of a food eaten in part
    fn set_food(&mut self, item: ItemKey, hung_change: f32, thirst_change: f32);
    /// DrainableComboItem.Use
    fn use_drainable(&mut self, item: ItemKey) -> Result<(), String>;
    /// The item leaves the ground, or its container with what replaces it (and the player's hand)
    fn eat_up(&mut self, item: ItemKey, on_ground: bool, by: Replacement) -> Result<(), String>;
    /// `trough.getContainer().setDrawDirty(true)` and `checkOverlayAfterAnimalEat()`
    fn trough_eaten(&mut self, trough: Square);

    /// IsoFeedingTrough.getWater
    fn trough_water(&self, trough: Square) -> f32;
    /// IsoFeedingTrough.removeWater, then `OnIsoObjectChangedItself("feedingTrough")`
    fn trough_drink(&mut self, trough: Square, amount: f32);
    /// IsoFeedingTrough.north
    fn trough_north(&self, trough: Square) -> bool;

    /// `InventoryItemFactory.CreateItem(kind)` put on a square with `AddWorldInventoryItem`; `weight` scales its
    /// weight (setWeight, setActualWeight, setCustomWeight)
    fn drop_item(
        &mut self,
        kind: &str,
        weight: Option<f32>,
        sq: Square,
        at: (f32, f32),
    ) -> Result<(), String>;
    /// `InventoryItemFactory.CreateItem(eggType)`: an item that is nowhere yet, `None` for an unknown type
    fn create_egg(&mut self, kind: &str) -> Result<Option<ItemKey>, String>;
    /// `setFertilized(true)` with what hatches of it
    fn fertilize_egg(&mut self, egg: ItemKey, hatch: &FertileEgg) -> Result<(), String>;
    /// `getContainer().addItem(egg)` of the container that holds the animal (by `animalId`)
    fn egg_in_container(&mut self, egg: ItemKey, animal_id: i32) -> Result<(), String>;
    /// `AddWorldInventoryItem(egg, x, y, 0)` with `addToProcessItems`
    fn drop_egg(&mut self, egg: ItemKey, sq: Square, at: (f32, f32)) -> Result<(), String>;
    /// The egg goes to the vehicle's `TrailerAnimalEggs`, else its `TrailerAnimalFood`, else false
    fn egg_in_vehicle(&mut self, egg: ItemKey, vehicle: i32) -> Result<bool, String>;
    /// Food.updateInHutch, its `checkEggHatch(hutch)`: what comes out of the egg now
    fn update_egg(&mut self, egg: ItemKey) -> Result<Option<EggHatch>, String>;

    /// BaseVehicle.getCurrentSpeedKmHour
    fn vehicle_speed(&self, vehicle: i32) -> f32;
    /// `vehicle.getSquare()`
    fn vehicle_square(&self, vehicle: i32) -> Option<Square>;

    /// The square of a designation zone; `None` when it is not loaded
    fn zone_square(&self, sq: Square) -> Option<ZoneSquare>;
    /// WorldSoundManager.getSoundAnimal(animal), with its attraction
    fn sound_heard(&self, at: (f32, f32, f32), wild: bool) -> Option<HeardSound>;
}

/// What Food.checkEggHatch makes the baby of
#[derive(Clone, Debug)]
pub struct EggHatch {
    pub animal: String,
    pub breed: String,
    pub genome: Vec<AnimalGene>,
    pub mother_id: i32,
}

/// What an animal did that the host carries out
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// IsoChunk.addBloodSplat(x, y, z, type)
    Blood { x: f32, y: f32, z: f32, kind: i32 },
    /// IsoGameCharacter.splatBloodFloorBig
    BloodFloorBig { animal: Key },
    /// `getEmitter().playSound(name)`
    Sound { animal: Key, name: String },
    /// `getEmitter().stopOrTriggerSoundByName(name)`
    StopSound { animal: Key, name: String },
    /// IsoAnimal.onPlayBreedSoundEvent(id)
    BreedSound { animal: Key, id: String },
    /// The sound of a thumped object (`AnimalAttackState.playDamageFenceSound`)
    ThumpSound { animal: Key, target: ThumpTarget },
    /// IsoAnimal.playStressedSound
    StressedSound { animal: Key },
    /// The seconds the voice of an animal that was put down waits before each of these sounds
    VoiceWaits {
        animal: Key,
        waits: Vec<(String, i32)>,
    },
    /// `getXp().AddXP(perk, amount)`
    Xp {
        player: i32,
        perk: &'static str,
        amount: f32,
    },
    /// `player.hitConsequences(null, animal, false, damage, false)`
    HitPlayer {
        player: i32,
        animal: Key,
        damage: f32,
    },
    /// The rope between a player and the animal ended (`getAttachedAnimals().remove`)
    Detached { player: i32, animal: Key },
    /// IsoGameCharacter.die: `OnCharacterDeath` and an IsoDeadBody
    Died { animal: Key },
    /// The animal is in the world now (`addToWorld`)
    Added { animal: Key },
    /// The animal left it (`removeFromWorld`)
    Removed { animal: Key },
    /// AnimalPopulationManager.virtualizeAnimal: it follows its path out of the loaded area
    Virtualized { animal: Key },
    /// It grew into another, which has its place in a container or a trailer
    Grown { from: Key, to: Key },
    /// The sprites of a hutch follow its doors
    HutchDoors {
        hutch: Square,
        open: bool,
        egg_hatch: bool,
    },
    /// An IsoDeadBody of the animal lies in a hutch
    DiedInHutch {
        animal: Key,
        hutch: Square,
        position: i32,
    },
}

/// The clock and the sky of a tick
#[derive(Clone, Copy, Debug)]
pub struct Tick {
    pub env: AnimalEnv,
    /// GameTime.getThirtyFPSMultiplier
    pub thirty_fps_multiplier: f32,
    /// GameTime.getWorldAgeHours
    pub world_age_hours: f64,
    /// RainManager.getRainIntensity
    pub rain_intensity: f32,
    /// IsoPuddles.getPuddlesSize
    pub puddles_size: f32,
    /// PerformanceSettings.getLockFPS, for `Rand.AdjustForFramerate`
    pub lock_fps: i32,
    /// `System.currentTimeMillis()` as the host gives it (sounds and the zones' 2.5 s)
    pub wall_millis: i64,
}

/// What every method of the live animals gets
pub struct Cx<'a> {
    pub defs: AnimalDefs<'a>,
    pub rand: &'a mut Rand,
    pub tick: &'a Tick,
    pub ground: &'a mut dyn AnimalGround,
}

impl Cx<'_> {
    /// GameTime.getMultiplier
    pub fn mult(&self) -> f32 {
        self.tick.env.multiplier
    }
    /// zombie.core.random.RandAbstract.AdjustForFramerate
    pub fn adjust_for_framerate(&self, chance: i32) -> i32 {
        crate::zombie::characters::animals::live::adjust_for_framerate(chance, self.tick.lock_fps)
    }
}
