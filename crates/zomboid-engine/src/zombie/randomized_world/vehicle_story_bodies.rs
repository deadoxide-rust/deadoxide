//! What the vehicle stories put on the road: zombie.randomizedWorld.randomizedVehicleStory.VehicleStorySpawner and, for
//! every `RVS*` class, `randomizeVehicleStory`, `initVehicleStorySpawner` and `spawnElement`. The things themselves
//! (vehicles, zombies, corpses, items, animals) are made by the `StoryHost`.
//!
//! The spawner is a singleton in the original; here it is the value of one story's run, with its parameters as fields.
use std::f32::consts::PI;

use super::story::{JavaValue, RandomizedStory};
use super::vehicle_story::{get_spawn_point, StoryChunk};
use crate::java::JavaRandom;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::iso::zones::zone::Zone;

/// `(float) (Math.PI / 6)`
const RAND_ANGLE: f32 = (std::f64::consts::PI / 6.0) as f32;
/// `(float) (Math.PI / 18)`
const BLOCKADE_ANGLE: f32 = (std::f64::consts::PI / 18.0) as f32;
/// `(float) (Math.PI * 2)`
const TWO_PI: f32 = (std::f64::consts::PI * 2.0) as f32;

/// zombie.randomizedWorld.randomizedVehicleStory.VehicleStorySpawner.Element
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Element {
    pub id: &'static str,
    pub position: Vector2,
    pub direction: f32,
    pub width: f32,
    pub height: f32,
    pub z: f32,
}

/// RVSUtilityVehicle.Params
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UtilityParams {
    pub zone_name: Option<&'static str>,
    pub script_name: Option<&'static str>,
    pub outfits: &'static str,
    pub female_chance: Option<i32>,
    pub vehicle_distrib: Option<&'static str>,
    pub items: Option<Clutter>,
    pub nbr_of_item: i32,
    pub add_trailer: bool,
}

/// VehicleStorySpawner: its elements and the parameters the stories set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VehicleStorySpawner {
    pub elements: Vec<Element>,
    pub smashed: bool,
    pub east: bool,
    pub burnt: bool,
    pub remove_right_wheel: bool,
    pub damage_right_wheel: bool,
    pub script: &'static str,
    pub breed: &'static str,
    pub utility: UtilityParams,
}

impl VehicleStorySpawner {
    /// VehicleStorySpawner.addElement
    fn add(&mut self, id: &'static str, x: f32, y: f32, direction: f32, width: f32, height: f32) {
        self.elements.push(Element {
            id,
            position: Vector2::new(x, y),
            direction,
            width,
            height,
            z: 0.0,
        });
    }

    /// VehicleStorySpawner.spawn for one element: where it stands in the world.
    pub fn place(e: &mut Element, world: [f32; 3], angle_radians: f32) {
        let mut v = Vector2::default();
        v.set_length_and_direction(e.direction, 1.0);
        v.x += e.position.x;
        v.y += e.position.y;
        rotate(world[0], world[1], &mut v, angle_radians);
        rotate(world[0], world[1], &mut e.position, angle_radians);
        e.direction = Vector2::direction_of(v.x - e.position.x, v.y - e.position.y);
        e.z = world[2];
    }
}

/// VehicleStorySpawner.rotate
fn rotate(center_x: f32, center_y: f32, v: &mut Vector2, angle_radians: f32) {
    let (vx, vy) = (f64::from(v.x), f64::from(v.y));
    let a = f64::from(angle_radians);
    let (sin, cos) = (crate::java_fdlibm::sin(a), crate::java_fdlibm::cos(a));
    v.x = center_x + (vx * cos - vy * sin) as f32;
    v.y = center_y + (vx * sin + vy * cos) as f32;
}

/// The lists of RandomizedWorldBase the stories pick items from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clutter {
    DeadEnd,
    RichJerk,
    UtilityTool,
    CarpentryTool,
    Bbq,
    BeachParty,
    Hoedown,
    MurderScene,
    NastyMattress,
    OldShelter,
    SadCampsite,
    SurvivalistCampsite,
    VanCamp,
}

/// `addVehicle` of a story: the arguments after the zone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleAsk<'a> {
    pub at: [f32; 3],
    pub direction: f32,
    pub zone_name: Option<&'a str>,
    pub script_name: Option<&'a str>,
    pub specific_container: Option<&'a str>,
    pub crashed: bool,
    /// addVehicleFlipped
    pub flipped: bool,
}

/// `createRandomDeadBody(x, y, z, direction, alignToSquare, blood, crawlerChance, outfit)`
#[derive(Clone, Debug, PartialEq)]
pub struct StoryCorpse {
    pub at: [f32; 3],
    pub direction: f32,
    pub align_to_square: bool,
    pub blood: i32,
    pub crawler_chance: i32,
    pub outfit: Option<String>,
    /// `zombie.setFemaleEtc`
    pub female: Option<bool>,
    /// `IsoGridSquare.createCorpse(true)`, then `setSkinTextureIndex(2)`
    pub skeleton: bool,
    /// RandomizedWorldBase.createBodyFromZombie: a dead person, who never gets up
    pub human: bool,
    /// `addVisualDamage(...)`
    pub wound: Option<&'static str>,
}

/// `zombie.setEatBodyTarget(body, true)` of a story's zombie, which looks at the corpse from beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EatsCorpse {
    /// The number of the corpse among those the story made
    pub corpse: usize,
    /// From the place of the corpse
    pub offset: [f32; 2],
    /// VirtualZombieManager.pickEatingZombieSquare: not made where one cannot stand, or behind a wall
    pub checked: bool,
}

/// A zombie of `addZombiesOnSquare`.
#[derive(Clone, Debug, PartialEq)]
pub struct StoryZombie {
    pub square: (i32, i32, i32),
    pub dir: IsoDirections,
    pub outfit: Option<String>,
    /// `zombie.setFemaleEtc(Rand.Next(100) < femaleChance)`
    pub female: Option<bool>,
    /// `new IsoDeadBody(zombie, false)`: the story made a corpse of it at once
    pub corpse: Option<ZombieCorpse>,
    /// What a zone story changed on it
    pub person: super::zone_story_bodies::StoryPerson,
    pub eats: Option<EatsCorpse>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZombieCorpse {
    /// `setSkeleton(true)`, its skin number 0
    pub skeleton: bool,
    /// `setFakeDead(true)`, crawling, not able to walk
    pub crawler: bool,
}

/// The world a story spawns its things in.
pub trait StoryHost {
    type Rng: JavaRandom;
    type Vehicle: Clone;
    type Error;

    /// Rand
    fn rand<T>(
        &mut self,
        f: impl FnOnce(&mut RandAbstract<Self::Rng>) -> T,
    ) -> Result<T, Self::Error>;
    /// `getCell().getGridSquare(x, y, z) != null`
    fn has_square(&self, at: (i32, i32, i32)) -> bool;
    fn is_water_square(&self, at: (i32, i32, i32)) -> bool;
    /// `square.getVehicleContainer() != null`
    fn has_vehicle(&self, at: (i32, i32, i32)) -> bool;
    /// `square.isFree(true) && !square.isVehicleIntersecting()`
    fn is_free(&self, at: (i32, i32, i32)) -> bool;
    fn zombies_disabled(&self) -> bool;

    /// RandomizedWorldBase.addVehicle and addVehicleFlipped
    fn add_vehicle(&mut self, ask: VehicleAsk<'_>) -> Result<Option<Self::Vehicle>, Self::Error>;
    /// RandomizedWorldBase.addTrailer
    fn add_trailer(
        &mut self,
        v: &Self::Vehicle,
        zone_name: Option<&str>,
        distrib: Option<&str>,
        trailer: &str,
    ) -> Result<Option<Self::Vehicle>, Self::Error>;
    /// `v.getSquare()`
    fn vehicle_square(&self, v: &Self::Vehicle) -> Option<(i32, i32, i32)>;
    fn vehicle_at(&self, v: &Self::Vehicle) -> [f32; 2];
    fn set_smashed(
        &mut self,
        v: Self::Vehicle,
        location: &str,
    ) -> Result<Self::Vehicle, Self::Error>;
    fn set_blood_intensity(&mut self, v: &Self::Vehicle, location: &str, intensity: f32);
    fn set_general_part_condition(
        &mut self,
        v: &Self::Vehicle,
        quality: f32,
        chance: f32,
    ) -> Result<(), Self::Error>;
    fn set_rust(&mut self, v: &Self::Vehicle, rust: f32);
    /// The wheel of `part` is taken off (RVSChangingTire)
    fn remove_tire(&mut self, v: &Self::Vehicle, part: &str) -> Result<(), Self::Error>;
    fn set_part_condition(
        &mut self,
        v: &Self::Vehicle,
        part: &str,
        condition: i32,
    ) -> Result<(), Self::Error>;
    /// `getPartById("GasTank").setContainerContentAmount(0.0F)`
    fn empty_gas_tank(&mut self, v: &Self::Vehicle) -> Result<(), Self::Error>;
    fn add_key_to_world(&mut self, v: &Self::Vehicle) -> Result<(), Self::Error>;
    /// Headlights on without a sound, the lightbar on mode 2, `battery.setLastUpdated(0)`
    fn lights_on(&mut self, v: &Self::Vehicle);
    /// `trailer.setAngles(getAngleX(), y, getAngleZ())`
    fn set_angle_y(&mut self, v: &Self::Vehicle, y: f32);
    /// `getScript().getZombieType()`
    fn zombie_type(&self, v: &Self::Vehicle) -> Option<Vec<String>>;
    /// `getScript().getMechanicType()`
    fn mechanic_type(&self, v: &Self::Vehicle) -> i32;
    fn never_spawn_key(&self, v: &Self::Vehicle) -> bool;

    /// addZombiesOnSquare for one zombie: its number among those of the run
    fn add_zombie(&mut self, z: StoryZombie) -> usize;
    /// `zombie.addItemToSpawnAtDeath(vehicle.createVehicleKey())`
    fn give_vehicle_key(&mut self, zombie: usize, v: &Self::Vehicle) -> Result<(), Self::Error>;
    /// `zombie.addVisualBandage(BodyPartType.getRandom(), true)`: the part is a draw of OutfitRNG
    fn bandage(&mut self, zombie: usize);
    fn zombie_square(&self, zombie: usize) -> (i32, i32, i32);
    fn zombie_corpse(&mut self, zombie: usize, c: ZombieCorpse);
    fn add_corpse(&mut self, c: StoryCorpse);
    /// One `IsoZombieGiblets` of type A
    fn add_giblet(&mut self, at: [f32; 3], velocity: [f32; 2]);
    /// `square.getChunk().addBloodSplat(x, y, z, type)`
    fn add_blood_splat(&mut self, at: [f32; 3], kind: i32);

    fn clutter(&self, list: Clutter) -> Vec<String>;
    /// trySpawnStoryItem, or with no offset addItemOnGround of an item made before: the offset is then
    /// `Rand.Next(0.2F, 0.8F)` twice, drawn once the item is there
    fn spawn_item(
        &mut self,
        item: &str,
        square: (i32, i32, i32),
        offset: Option<[f32; 2]>,
        after: ItemChange,
    ) -> Result<(), Self::Error>;
    /// `square.AddTileObject(IsoObject.getNew(square, sprite, null, false))`
    fn add_tile_object(&mut self, square: (i32, i32, i32), sprite: &str)
        -> Result<(), Self::Error>;
    /// `new IsoAnimal(cell, x, y, z, type, breed)`, then what `state` says
    fn add_animal(
        &mut self,
        at: (i32, i32, i32),
        kind: &str,
        breed: &str,
        state: AnimalState,
    ) -> Result<(), Self::Error>;
    /// RVSAnimalTrailerOnRoad.spawnAnimals
    fn trailer_animals(
        &mut self,
        square: (i32, i32, i32),
        trailer: Option<&Self::Vehicle>,
    ) -> Result<(), Self::Error>;
    /// The Lua function ProfessionVehicles.OnCreateRegion
    fn profession_vehicle(
        &mut self,
        square: (i32, i32, i32),
        dir: IsoDirections,
    ) -> Result<(), Self::Error>;
    /// A part of a story that is not here yet
    fn not_ported(&mut self, what: &str);
}

/// What a story does with an item it put on the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemChange {
    Nothing,
    /// `setItemCapacity(getMaxCapacity())`
    Full,
    /// `setCondition(0, false)`
    Broken,
    /// ItemPickerJava.rollContainerItem of a bag, once more after the ItemSpawner's own
    Rolled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimalState {
    /// addToWorld, randomizeAge
    Live,
    /// The same, then `if (Rand.NextBool(2)) animal.setStateEventDelayTimer(0)`
    Herd,
    /// randomizeAge, setHealth(0)
    Dead,
    /// Live, then `if (Rand.NextBool(3)) animal.setStateEventDelayTimer(0)`
    Escaped,
    /// Live, setStressLevel(100)
    Stressed,
    /// Live, tied to a tree or a stake
    Tied((i32, i32)),
}

fn vector(dir: IsoDirections) -> Vector2 {
    let (x, y) = dir.to_vector();
    Vector2::new(x, y)
}

/// `v = dir.ToVector(); v.rotate(Rand.Next(-angle, angle)); v.getDirection()`
pub(crate) fn turned<R: JavaRandom>(
    dir: IsoDirections,
    angle: f32,
    rand: &mut RandAbstract<R>,
) -> f32 {
    let mut v = vector(dir);
    v.rotate(rand.next_float(-angle, angle));
    v.get_direction()
}

const FARM_BREEDS: [&str; 10] = [
    "rhodeisland",
    "leghorn",
    "angus",
    "simmental",
    "holstein",
    "landrace",
    "largeblack",
    "suffolk",
    "rambouillet",
    "friesian",
];
const LARGE_BREEDS: [&str; 5] = ["angus", "simmental", "holstein", "landrace", "largeblack"];
const SMALL_BREEDS: [&str; 5] = ["appalachian", "cottontail", "swamp", "grey", "meleagris"];

/// breedFemale and breedMale of the stories: (female, male); "grey" is in neither
fn types_of(breed: &str) -> Option<(&'static str, &'static str)> {
    Some(match breed {
        "rhodeisland" | "leghorn" => ("hen", "cockerel"),
        "angus" | "simmental" | "holstein" => ("cow", "bull"),
        "landrace" | "largeblack" => ("sow", "boar"),
        "suffolk" | "rambouillet" | "friesian" => ("ewe", "ram"),
        "appalachian" | "cottontail" | "swamp" => ("rabdoe", "rabbuck"),
        "meleagris" => ("turkeyhen", "gobblers"),
        _ => return None,
    })
}

/// `initVehicleStorySpawner(zone, chunk, false)` of every story. `None`: the class has none.
pub fn init_spawner<R: JavaRandom>(
    class: &str,
    zone_width: i32,
    rand: &mut RandAbstract<R>,
) -> Option<VehicleStorySpawner> {
    use IsoDirections::{E, N, W};
    let mut s = VehicleStorySpawner::default();
    match class {
        "RVSAmbulanceCrash" | "RVSCarCrash" => {
            let d = turned(N, RAND_ANGLE, rand);
            s.add("vehicle1", 0.0, 1.0, d, 2.0, 5.0);
            let east = rand.next_bool(2);
            let d = turned(if east { E } else { W }, RAND_ANGLE, rand);
            s.add("vehicle2", 0.0, -2.5, d, 2.0, 5.0);
            if class == "RVSCarCrash" {
                s.east = east;
                s.smashed = rand.next_bool(3);
            }
        }
        "RVSAnimalOnRoad" => {
            s.add("animal", 0.0, 0.0, 0.0, 1.0, 1.0);
            s.breed = FARM_BREEDS[rand.next(FARM_BREEDS.len() as i32) as usize];
        }
        "RVSBanditRoad" => {
            let d = turned(N, RAND_ANGLE, rand);
            s.add("vehicle1", 0.0, 2.0, d, 2.0, 5.0);
            let east = rand.next_bool(2);
            let d = turned(if east { E } else { W }, RAND_ANGLE, rand);
            s.add("vehicle2", 0.0, -1.5, d, 2.0, 5.0);
            for _ in 0..rand.next_range(3, 6) {
                let x = rand.next_float(-3.0, 3.0);
                let y = rand.next_float(-4.5, 1.5);
                let d = rand.next_float(0.0, TWO_PI);
                s.add("corpse", x, y, d, 1.0, 2.0);
            }
        }
        "RVSBurntCar" | "RVSRegionalProfessionVehicle" => {
            let d = turned(N, RAND_ANGLE, rand);
            s.add("vehicle1", 0.0, 0.0, d, 2.0, 5.0);
        }
        "RVSCrashHorde" | "RVSFlippedCrash" => {
            let d = turned(N, RAND_ANGLE, rand);
            s.add("vehicle1", 0.0, 0.0, d, 2.0, 5.0);
            s.burnt = rand.next_bool(5);
        }
        "RVSCarCrashCorpse" | "RVSCarCrashDeer" | "RVSRoadKill" | "RVSRoadKillSmall" => {
            let d = vector(N).get_direction();
            if class != "RVSRoadKillSmall" {
                s.add("vehicle1", 0.0, 2.5, d, 2.0, 5.0);
            }
            let y = 2.5 - rand.next_range(4, 7) as f32;
            s.add("corpse", 0.0, y, d + PI, 1.0, 2.0);
            let breeds = match class {
                "RVSRoadKill" => LARGE_BREEDS,
                "RVSRoadKillSmall" => SMALL_BREEDS,
                _ => return Some(s),
            };
            s.breed = breeds[rand.next(breeds.len() as i32) as usize];
        }
        "RVSChangingTire" => {
            s.remove_right_wheel = rand.next_bool(2);
            let r = if s.remove_right_wheel { 1.0f32 } else { -1.0 };
            let d = vector(N).get_direction();
            s.add("vehicle1", r * -1.5, 0.0, d, 2.0, 5.0);
            s.add("tire1", r * 0.0, 0.0, 0.0, 1.0, 1.0);
            s.add("tool1", r * 0.8, -0.2, 0.0, 1.0, 1.0);
            s.add("tool2", r * 1.2, 0.2, 0.0, 1.0, 1.0);
            s.add("tire2", r * 2.0, 0.0, 0.0, 1.0, 1.0);
        }
        "RVSConstructionSite" => {
            let r = if rand.next_bool(2) { 1.0f32 } else { -1.0 };
            let d = turned(N, RAND_ANGLE, rand);
            s.add("vehicle1", -r * 2.0, 0.0, d, 2.0, 5.0);
            s.add("manhole", r * 1.5, 1.5, 0.0, 3.0, 3.0);
            for _ in 0..rand.next_range(0, 3) {
                near_the_car(&mut s, "tool", r, rand);
            }
        }
        "RVSDeadEnd" | "RVSPlonkies" | "RVSRichJerk" => {
            let r = if rand.next_bool(2) { 1.0f32 } else { -1.0 };
            s.damage_right_wheel = rand.next_bool(2);
            let d = turned(N, RAND_ANGLE, rand);
            s.add("vehicle1", -r * 2.0, 0.0, d, 2.0, 5.0);
            for _ in 0..rand.next_range(2, 5) {
                near_the_car(&mut s, "bag", r, rand);
            }
            if class == "RVSRichJerk" || class == "RVSDeadEnd" && rand.next_bool(4) {
                near_the_car(&mut s, "bag2", r, rand);
            }
        }
        "RVSPoliceBlockade" | "RVSPoliceBlockadeShooting" => {
            let wide = zone_width >= 10;
            let (x, y) = if wide { (2.5f32, 0.0f32) } else { (1.5, 1.0) };
            let shooting = class == "RVSPoliceBlockadeShooting";
            let barricade_north = shooting && rand.next_bool(2);
            let first = if rand.next_bool(2) { W } else { E };
            let d = turned(first, BLOCKADE_ANGLE, rand);
            s.add("vehicle1", -x, y, d, 2.0, 5.0);
            let d = turned(first.rot180(), BLOCKADE_ANGLE, rand);
            s.add("vehicle2", x, -y, d, 2.0, 5.0);
            if shooting {
                let w = zone_width as f32;
                let by = if barricade_north { -y - 2.5 } else { y + 2.5 };
                s.add("barricade", 0.0, by, vector(N).get_direction(), w, 1.0);
                for _ in 0..rand.next_range(7, 15) {
                    let cx = rand.next_float(-w / 2.0 + 1.0, w / 2.0 - 1.0);
                    let cy = if barricade_north {
                        rand.next_range(-7, -4) as f32 - y
                    } else {
                        rand.next_range(5, 8) as f32 + y
                    };
                    let d = vector(IsoDirections::get_random(rand)).get_direction();
                    s.add("corpse", cx, cy, d, 1.0, 2.0);
                }
            }
            s.script = if rand.next_bool(3) {
                "Base.PickUpVanLightsPolice"
            } else {
                "Base.CarLightsPolice"
            };
        }
        "RVSTrailerCrash" | "RVSAnimalTrailerOnRoad" => {
            let livestock = class == "RVSAnimalTrailerOnRoad";
            let d = turned(N, RAND_ANGLE, rand);
            s.add("vehicle1", 0.0, -1.5, d, 2.0, 5.0);
            if !livestock {
                s.add("trailer", 0.0, 4.0, d, 2.0, 4.0);
            }
            s.east = rand.next_bool(2);
            let d = turned(if s.east { E } else { W }, RAND_ANGLE, rand);
            s.add("vehicle2", 0.0, -5.0, d, 2.0, 5.0);
            if livestock {
                s.add("animals", 0.0, 8.5, d, 2.0, 4.0);
            }
        }
        "RVSUtilityVehicle" => {
            s.utility = utility(rand);
            let d = turned(N, RAND_ANGLE, rand);
            s.add("vehicle1", 0.0, -2.0, d, 2.0, 5.0);
            if s.utility.add_trailer && rand.next_bool(7) {
                s.add("trailer", 0.0, 3.0, d, 2.0, 3.0);
            }
            if s.utility.items.is_some() {
                for _ in 0..s.utility.nbr_of_item {
                    let x = rand.next_float(-3.5, 3.5);
                    let y = rand.next_float(-3.5, 3.5);
                    s.add("tool", x, y, 0.0, 1.0, 1.0);
                }
            }
        }
        _ => return None,
    }
    Some(s)
}

/// `addElement(id, r * Rand.Next(0.0F, 3.0F), -Rand.Next(0.7F, 2.3F), 0.0F, 1.0F, 1.0F)`
fn near_the_car<R: JavaRandom>(
    s: &mut VehicleStorySpawner,
    id: &'static str,
    r: f32,
    rand: &mut RandAbstract<R>,
) {
    let x = r * rand.next_float(0.0, 3.0);
    let y = -rand.next_float(0.7, 2.3);
    s.add(id, x, y, 0.0, 1.0, 1.0);
}

/// RVSUtilityVehicle.initVehicleStorySpawner's `doUtilityVehicle`
fn utility<R: JavaRandom>(rand: &mut RandAbstract<R>) -> UtilityParams {
    let of = |zone_name, outfits, add_trailer| UtilityParams {
        zone_name: Some(zone_name),
        outfits,
        add_trailer,
        ..UtilityParams::default()
    };
    match rand.next_range(0, 7) {
        0 => UtilityParams {
            zone_name: None,
            script_name: Some("Base.VanUtility"),
            outfits: "ConstructionWorker",
            female_chance: Some(0),
            vehicle_distrib: Some("ConstructionWorker"),
            items: Some(Clutter::UtilityTool),
            nbr_of_item: rand.next_range(0, 3),
            add_trailer: true,
        },
        1 => of("police", "Police", false),
        2 => of("fire", "Fireman", false),
        3 => of("ranger", "Ranger", true),
        4 => UtilityParams {
            zone_name: Some("carpenter"),
            script_name: None,
            outfits: "ConstructionWorker",
            female_chance: Some(0),
            vehicle_distrib: Some("Carpenter"),
            items: Some(Clutter::CarpentryTool),
            nbr_of_item: rand.next_range(2, 6),
            add_trailer: true,
        },
        5 => of("postal", "Postal", false),
        _ => of("fossoil", "Fossoil", false),
    }
}

/// `story.randomizeVehicleStory(zone, chunk)`
pub fn randomize_vehicle_story<H: StoryHost>(
    story: &mut RandomizedStory,
    host: &mut H,
    zone: &Zone,
    chunk: StoryChunk,
) -> Result<(), H::Error> {
    let class = story.class_name().to_string();
    if class == "RVSHerdOnRoad" {
        return herd_on_road(story, host, zone, chunk);
    }
    let additional = match &*class {
        "RVSCarCrashCorpse" | "RVSCarCrashDeer" | "RVSChangingTire" | "RVSRoadKill"
        | "RVSRoadKillSmall" => host.rand(|r| r.next_float(-RAND_ANGLE, RAND_ANGLE))?,
        _ => 0.0,
    };
    // callVehicleStorySpawner
    let Some([x, y, d]) = host.rand(|r| get_spawn_point(story, zone, chunk, r))? else {
        return Ok(());
    };
    let fields = story.vehicle().cloned().unwrap_or_default();
    let spawner = host.rand(|r| init_spawner(&class, fields.zone_width, r))?;
    let Some(mut spawner) = spawner else {
        host.not_ported(&class);
        return Ok(());
    };
    let mut angle = d;
    if host.rand(|r| r.next_bool(2))? {
        angle += PI;
    }
    angle += additional;
    // `++angleRadians` in the decompiled text; the class file adds (float) (Math.PI / 2)
    angle += std::f32::consts::FRAC_PI_2;
    let mut run = Run {
        host,
        class: &class,
        horizontal_zone: fields.horizontal_zone,
        zone_z: zone.z,
        key_given: story.base.rvs_vehicle_key_added_to_zombie,
        vehicle1: None,
        trailer: None,
        tools: tools_of(story),
    };
    for i in 0..spawner.elements.len() {
        VehicleStorySpawner::place(&mut spawner.elements[i], [x, y, 0.0], angle);
        let e = spawner.elements[i];
        run.spawn_element(&spawner, &e)?;
    }
    story.base.rvs_vehicle_key_added_to_zombie = run.key_given;
    Ok(())
}

/// RVSConstructionSite.tools, which its constructor fills
fn tools_of(story: &RandomizedStory) -> Vec<String> {
    let lists = story.extra.iter().filter_map(|(_, name, v)| match v {
        JavaValue::List(l) if *name == "tools" => Some(l),
        _ => None,
    });
    lists
        .flatten()
        .filter_map(|v| match v {
            JavaValue::Str(s) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

/// RVSHerdOnRoad.randomizeVehicleStory
fn herd_on_road<H: StoryHost>(
    story: &RandomizedStory,
    host: &mut H,
    zone: &Zone,
    chunk: StoryChunk,
) -> Result<(), H::Error> {
    let i = host.rand(|r| r.next(FARM_BREEDS.len() as i32))?;
    let breed = FARM_BREEDS[i as usize];
    let Some((female, male)) = types_of(breed) else {
        return Ok(());
    };
    // getCenterOfChunk, of which only the place is used
    let min_x = zone.x.max(chunk.wx * 8);
    let min_y = zone.y.max(chunk.wy * 8);
    let max_x = (zone.x + zone.w).min((chunk.wx + 1) * 8);
    let max_y = (zone.y + zone.h).min((chunk.wy + 1) * 8);
    let (x, y) = if story.vehicle().is_some_and(|v| v.horizontal_zone) {
        ((min_x + max_x) / 2, (zone.y + zone.y + zone.h) / 2)
    } else {
        ((zone.x + zone.x + zone.w) / 2, (min_y + max_y) / 2)
    };
    // a null centre is an exception in the original
    if !host.has_square((x, y, zone.z)) {
        return Ok(());
    }
    let add = |host: &mut H, kind: &str| -> Result<(), H::Error> {
        let Some(at) = random_free_unoccupied_square(story, host, zone.z, (x, y))? else {
            return Ok(());
        };
        host.add_animal(at, kind, breed, AnimalState::Herd)
    };
    add(host, male)?;
    for _ in 0..host.rand(|r| r.next_range(1, 6))? {
        add(host, female)?;
    }
    Ok(())
}

/// RandomizedVehicleStoryBase.getRandomFreeUnoccupiedSquare
fn random_free_unoccupied_square<H: StoryHost>(
    story: &RandomizedStory,
    host: &mut H,
    z: i32,
    (x, y): (i32, i32),
) -> Result<Option<(i32, i32, i32)>, H::Error> {
    let v = story.vehicle().cloned().unwrap_or_default();
    let (w, h) = (v.min_zone_width / 2, v.min_zone_height / 2);
    for _ in 0..1000 {
        let rx = host.rand(|r| r.next_range(x - w, x + w))?;
        let ry = host.rand(|r| r.next_range(y - h, y + h))?;
        let all = [(-1, -1), (-1, 0), (0, -1), (0, 0)];
        if all.iter().all(|(i, j)| host.is_free((rx + i, ry + j, z))) {
            return Ok(Some((rx, ry, z)));
        }
    }
    Ok(None)
}

struct Run<'a, H: StoryHost> {
    host: &'a mut H,
    class: &'a str,
    horizontal_zone: bool,
    zone_z: i32,
    /// rvsVehicleKeyAddedToZombie
    key_given: bool,
    /// spawner.getParameter("vehicle1") and ("trailer")
    vehicle1: Option<H::Vehicle>,
    trailer: Option<H::Vehicle>,
    tools: Vec<String>,
}

impl<H: StoryHost> Run<'_, H> {
    /// `story.spawnElement(spawner, element)`
    fn spawn_element(&mut self, s: &VehicleStorySpawner, e: &Element) -> Result<(), H::Error> {
        let (x, y) = (e.position.x, e.position.y);
        let square = (
            pz_math::fastfloor(x),
            pz_math::fastfloor(y),
            pz_math::fastfloor(e.z),
        );
        if !self.host.has_square(square) {
            return Ok(());
        }
        // PZMath.max(element.position.x - square.x, 0.001F)
        let offset = [
            pz_math::max(x - square.0 as f32, 0.001),
            pz_math::max(y - square.1 as f32, 0.001),
        ];
        let side = if s.east { "Right" } else { "Left" };
        match (self.class, e.id) {
            ("RVSAmbulanceCrash", "vehicle1") => {
                let v = self.vehicle(e, None, Some("Base.VanAmbulance"), None, true)?;
                if let Some(v) = v {
                    let n = self.host.rand(|r| r.next_range(1, 3))?;
                    self.zombies(n, Some("AmbulanceDriver"), None, &v)?;
                    let n = self.host.rand(|r| r.next_range(1, 3))?;
                    for z in self.zombies(n, Some("HospitalPatient"), None, &v)? {
                        for _ in 0..7 {
                            if self.host.rand(|r| r.next_bool(2))? {
                                self.host.bandage(z);
                            }
                        }
                    }
                }
            }
            ("RVSAmbulanceCrash", "vehicle2") => {
                self.vehicle(e, Some("bad"), None, None, false)?;
            }
            ("RVSAnimalOnRoad", "animal") => {
                let Some((female, male)) = types_of(s.breed) else {
                    return Ok(());
                };
                let is_male = self.host.rand(|r| r.next_bool(5))?;
                let kind = if is_male { male } else { female };
                self.host
                    .add_animal(square, kind, s.breed, AnimalState::Live)?;
            }
            ("RVSAnimalTrailerOnRoad", "vehicle1") => {
                let script = Some("Base.PickUpVan");
                let Some(v) = self.vehicle(e, None, script, Some("Rancher"), true)? else {
                    return Ok(());
                };
                let v = self.host.set_smashed(v, "Front")?;
                let livestock = self.host.rand(|r| r.next_bool(2))?;
                let trailer = if livestock {
                    "Base.Trailer_Livestock"
                } else {
                    "Base.Trailer_Horsebox"
                };
                self.trailer = self.host.add_trailer(&v, None, None, trailer)?;
                self.vehicle1 = Some(v.clone());
                if self.host.rand(|r| r.next(100))? < 80 {
                    self.zombies(1, Some("Farmer"), None, &v)?;
                }
            }
            ("RVSAnimalTrailerOnRoad" | "RVSTrailerCrash", "vehicle2") => {
                if let Some(v) = self.vehicle(e, Some("bad"), None, None, false)? {
                    let v = self.host.set_smashed(v, side)?;
                    self.host.set_blood_intensity(&v, side, 1.0);
                }
            }
            ("RVSAnimalTrailerOnRoad", "animals") => {
                let trailer = self.trailer.clone();
                self.host.trailer_animals(square, trailer.as_ref())?;
            }
            ("RVSBanditRoad", "corpse") => {
                if let Some(v) = self.vehicle1.clone() {
                    self.corpse([x, y, e.z], e.direction, 6, 0)?;
                    let [vx, vy] = self.host.vehicle_at(&v);
                    let direction = Vector2::direction_of(x - vx, y - vy);
                    self.trail_of_blood(e, direction, 15)?;
                }
            }
            ("RVSBanditRoad", "vehicle1") => {
                if let Some(v) = self.vehicle(e, Some("bad"), None, None, true)? {
                    let v = self.host.set_smashed(v, "Front")?;
                    let n = self.host.rand(|r| r.next_range(3, 6))?;
                    self.zombies(n, Some("Bandit"), None, &v)?;
                    self.vehicle1 = Some(v);
                }
            }
            ("RVSBanditRoad", "vehicle2") => {
                if let Some(v) = self.vehicle(e, Some("bad"), None, None, true)? {
                    let n = self.host.rand(|r| r.next_range(3, 5))?;
                    self.zombies(n, None, None, &v)?;
                }
            }
            ("RVSBurntCar", "vehicle1") => {
                if let Some(v) = self.vehicle(e, Some("normalburnt"), None, None, true)? {
                    self.host.set_smashed(v, "right")?;
                }
            }
            ("RVSCarCrash", "vehicle1" | "vehicle2") => {
                let Some(mut v) = self.vehicle(e, Some("bad"), None, None, true)? else {
                    return Ok(());
                };
                let first = e.id == "vehicle1";
                if s.smashed {
                    let location = if first { "Front" } else { side };
                    v = self.host.set_smashed(v, location)?;
                    self.host.set_blood_intensity(&v, location, 1.0);
                }
                if first && self.host.rand(|r| r.next(10))? < 4 {
                    let outfit = self.random_zombie_type(&v)?.flatten();
                    let n = self.host.rand(|r| r.next_range(2, 5))?;
                    self.zombies(n, outfit.as_deref(), None, &v)?;
                }
            }
            ("RVSCarCrashCorpse" | "RVSCarCrashDeer" | "RVSRoadKill", "vehicle1") => {
                if let Some(v) = self.vehicle(e, Some("bad"), None, None, true)? {
                    let v = self.host.set_smashed(v, "Front")?;
                    self.host.set_blood_intensity(&v, "Front", 1.0);
                    self.vehicle1 = Some(v);
                }
            }
            ("RVSCarCrashCorpse", "corpse") => {
                if self.vehicle1.is_some() {
                    self.corpse([x, y, e.z], e.direction, 35, 30)?;
                    self.trail_of_blood(e, e.direction, 15)?;
                }
            }
            ("RVSCarCrashDeer", "corpse") => {
                if self.vehicle1.is_some() {
                    let buck = self.host.rand(|r| r.next(2))? == 0;
                    let kind = if buck { "buck" } else { "doe" };
                    self.dead_animal(e, kind, "whitetailed", 15)?;
                }
            }
            ("RVSRoadKill", "corpse") => {
                if self.vehicle1.is_some() {
                    let Some((female, male)) = types_of(s.breed) else {
                        return Ok(());
                    };
                    let is_male = self.host.rand(|r| r.next(5))? == 0;
                    self.dead_animal(e, if is_male { male } else { female }, s.breed, 15)?;
                }
            }
            ("RVSRoadKillSmall", "corpse") => {
                let is_male = self.host.rand(|r| r.next_bool(2))?;
                // "grey" has no animal: `can't spawn animal type`
                if let Some((female, male)) = types_of(s.breed) {
                    self.dead_animal(e, if is_male { male } else { female }, s.breed, 1)?;
                }
            }
            ("RVSChangingTire", "tire1" | "tire2") => {
                if let Some(v) = self.vehicle1.clone() {
                    let kind = self.host.mechanic_type(&v);
                    if e.id == "tire1" {
                        let item = format!("Base.ModernTire{kind}");
                        self.host
                            .spawn_item(&item, square, Some(offset), ItemChange::Full)?;
                        self.blood_splat(square)?;
                    } else {
                        let item = format!("Base.OldTire{kind}");
                        self.host
                            .spawn_item(&item, square, Some(offset), ItemChange::Broken)?;
                    }
                }
            }
            ("RVSChangingTire", "tool1") => {
                let wrench = self.host.rand(|r| r.next(2))? == 0;
                let item = if wrench {
                    "Base.LugWrench"
                } else {
                    "Base.TireIron"
                };
                self.host
                    .spawn_item(item, square, Some(offset), ItemChange::Nothing)?;
            }
            ("RVSChangingTire", "tool2") => {
                self.host
                    .spawn_item("Base.Jack", square, Some(offset), ItemChange::Nothing)?;
            }
            ("RVSChangingTire", "vehicle1") => {
                if let Some(v) = self.vehicle(e, Some("good"), None, None, true)? {
                    self.host.set_general_part_condition(&v, 0.7, 40.0)?;
                    self.host.set_rust(&v, 0.0);
                    let part = if s.remove_right_wheel {
                        "TireRearRight"
                    } else {
                        "TireRearLeft"
                    };
                    self.host.remove_tire(&v, part)?;
                    self.zombies(2, None, None, &v)?;
                    self.vehicle1 = Some(v);
                }
            }
            ("RVSConstructionSite", "manhole") => {
                self.host
                    .add_tile_object(square, "street_decoration_01_15")?;
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let at = (square.0 + dx, square.1 + dy, square.2);
                    if self.host.has_square(at) {
                        self.host.add_tile_object(at, "street_decoration_01_26")?;
                    }
                }
            }
            ("RVSConstructionSite", "tool") => {
                let i = self.host.rand(|r| r.next(self.tools.len() as i32))?;
                if let Some(item) = self.tools.get(i as usize) {
                    self.host
                        .spawn_item(item, square, Some(offset), ItemChange::Nothing)?;
                }
            }
            ("RVSConstructionSite", "vehicle1") => {
                let scripts = ["Base.PickUpTruck", "Base.VanUtility"];
                let i = self.host.rand(|r| r.next(2))?;
                let script = Some(scripts[i as usize]);
                let worker = "ConstructionWorker";
                if let Some(v) = self.vehicle(e, None, script, Some(worker), true)? {
                    let outfit = self.random_zombie_type(&v)?;
                    let outfit = outfit.unwrap_or(Some(worker.to_string()));
                    let n = self.host.rand(|r| r.next_range(2, 5))?;
                    self.zombies(n, outfit.as_deref(), Some(0), &v)?;
                    self.zombies(1, Some("Foreman"), Some(0), &v)?;
                }
            }
            ("RVSCrashHorde" | "RVSFlippedCrash", "vehicle1") => self.flipped_crash(s, e)?,
            ("RVSDeadEnd" | "RVSRichJerk" | "RVSPlonkies", "bag" | "bag2") => {
                self.bag(e.id, square)?;
            }
            ("RVSDeadEnd" | "RVSRichJerk" | "RVSPlonkies", "vehicle1") => {
                self.stranded(s, e)?;
            }
            ("RVSPoliceBlockade" | "RVSPoliceBlockadeShooting", "vehicle1" | "vehicle2") => {
                self.police_car(s, e)?;
            }
            ("RVSPoliceBlockadeShooting", "barricade") => self.barricade(e)?,
            ("RVSPoliceBlockadeShooting", "corpse") => {
                if let Some(v) = self.vehicle1.clone() {
                    self.corpse([x, y, self.zone_z as f32], e.direction, 10, 10)?;
                    let [vx, vy] = self.host.vehicle_at(&v);
                    let dir = match self.horizontal_zone {
                        true if x < vx => IsoDirections::W,
                        true => IsoDirections::E,
                        false if y < vy => IsoDirections::N,
                        false => IsoDirections::S,
                    };
                    self.trail_of_blood(e, vector(dir).get_direction(), 5)?;
                }
            }
            ("RVSRegionalProfessionVehicle", "vehicle1") => {
                let dir = IsoDirections::from_angle(e.direction);
                self.host.profession_vehicle(square, dir)?;
            }
            ("RVSTrailerCrash", "vehicle1") => {
                let Some(v) = self.vehicle(e, None, Some("Base.PickUpVan"), None, true)? else {
                    return Ok(());
                };
                let v = self.host.set_smashed(v, "Front")?;
                let kinds = [
                    "Base.Trailer",
                    "Base.TrailerCover",
                    "Base.Trailer_Livestock",
                ];
                let i = self.host.rand(|r| r.next(3))?;
                let mut kind = kinds[i as usize];
                if self.host.rand(|r| r.next_bool(6))? {
                    kind = "Base.TrailerAdvert";
                }
                let trailer = self.host.add_trailer(&v, None, None, kind)?;
                if let Some(t) = trailer {
                    if self.host.rand(|r| r.next_bool(3))? {
                        let y = self.host.rand(|r| r.next_float(90.0, 110.0))?;
                        self.host.set_angle_y(&t, y);
                    }
                }
                if self.host.rand(|r| r.next(10))? < 4 {
                    let n = self.host.rand(|r| r.next_range(2, 5))?;
                    self.zombies(n, None, None, &v)?;
                }
                self.vehicle1 = Some(v);
            }
            ("RVSUtilityVehicle", "vehicle1") => {
                let p = &s.utility;
                let v = self.vehicle(e, p.zone_name, p.script_name, p.vehicle_distrib, true)?;
                if let Some(v) = v {
                    let outfit = self.random_zombie_type(&v)?;
                    let outfit = outfit.unwrap_or(Some(p.outfits.to_string()));
                    let n = self.host.rand(|r| r.next_range(2, 5))?;
                    self.zombies(n, outfit.as_deref(), p.female_chance, &v)?;
                    self.vehicle1 = Some(v);
                }
            }
            ("RVSUtilityVehicle", "trailer") => {
                if let Some(v) = self.vehicle1.clone() {
                    // NextBool(1) is always true
                    let plain = self.host.rand(|r| r.next_bool(1))?;
                    let kind = if plain {
                        "Base.Trailer"
                    } else {
                        "Base.TrailerCover"
                    };
                    let p = &s.utility;
                    self.host
                        .add_trailer(&v, p.zone_name, p.vehicle_distrib, kind)?;
                }
            }
            ("RVSUtilityVehicle", "tool") if self.vehicle1.is_some() => {
                if let Some(item) = self.pick(s.utility.items)? {
                    self.host
                        .spawn_item(&item, square, Some(offset), ItemChange::Nothing)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn vehicle(
        &mut self,
        e: &Element,
        zone_name: Option<&str>,
        script_name: Option<&str>,
        specific_container: Option<&str>,
        crashed: bool,
    ) -> Result<Option<H::Vehicle>, H::Error> {
        self.host.add_vehicle(VehicleAsk {
            at: [e.position.x, e.position.y, e.z],
            direction: e.direction,
            zone_name,
            script_name,
            specific_container,
            crashed,
            flipped: false,
        })
    }

    /// `if (vehicle.getZombieType() != null) outfit = vehicle.getRandomZombieType()`
    #[allow(clippy::type_complexity)]
    fn random_zombie_type(&mut self, v: &H::Vehicle) -> Result<Option<Option<String>>, H::Error> {
        let Some(mut l) = self.host.zombie_type(v) else {
            return Ok(None);
        };
        if l.is_empty() {
            return Ok(Some(None));
        }
        let i = self.host.rand(|r| r.next(l.len() as i32))?;
        Ok(Some(Some(l.swap_remove(i as usize))))
    }

    fn pick(&mut self, list: Option<Clutter>) -> Result<Option<String>, H::Error> {
        match list {
            Some(l) => clutter_item(self.host, l),
            None => Ok(None),
        }
    }

    fn zombies(
        &mut self,
        total: i32,
        outfit: Option<&str>,
        female_chance: Option<i32>,
        vehicle: &H::Vehicle,
    ) -> Result<Vec<usize>, H::Error> {
        zombies_on_vehicle(
            self.host,
            total,
            outfit,
            female_chance,
            vehicle,
            &mut self.key_given,
        )
    }

    /// `createRandomDeadBody(x, y, z, direction, false, blood, crawlerChance, null)`
    fn corpse(
        &mut self,
        at: [f32; 3],
        direction: f32,
        blood: i32,
        crawler_chance: i32,
    ) -> Result<(), H::Error> {
        if !self.host.zombies_disabled() {
            self.host.add_corpse(StoryCorpse {
                at,
                direction,
                align_to_square: false,
                blood,
                crawler_chance,
                outfit: None,
                female: None,
                skeleton: false,
                human: false,
                wound: None,
            });
        }
        Ok(())
    }

    /// `new IsoAnimal(cell, (int) x, (int) y, 0, type, breed)`, dead, and its blood
    fn dead_animal(
        &mut self,
        e: &Element,
        kind: &str,
        breed: &str,
        blood: i32,
    ) -> Result<(), H::Error> {
        let at = (e.position.x as i32, e.position.y as i32, 0);
        self.host.add_animal(at, kind, breed, AnimalState::Dead)?;
        self.trail_of_blood(e, e.direction, blood)
    }

    /// RandomizedWorldBase.addTrailOfBlood at the element
    fn trail_of_blood(&mut self, e: &Element, direction: f32, count: i32) -> Result<(), H::Error> {
        let mut v = Vector2::default();
        for _ in 0..count {
            let velocity = self.host.rand(|r| r.next_float(-0.5, 2.0))?;
            if velocity < 0.0 {
                v.set_length_and_direction(direction + PI, -velocity);
            } else {
                v.set_length_and_direction(direction, velocity);
            }
            self.host
                .add_giblet([e.position.x, e.position.y, e.z + 0.2], [v.x, v.y]);
        }
        Ok(())
    }

    fn blood_splat(&mut self, sq: (i32, i32, i32)) -> Result<(), H::Error> {
        let n = self.host.rand(|r| r.next_range(10, 20))?;
        blood_splat(self.host, sq, n)
    }

    /// RVSCrashHorde and RVSFlippedCrash
    fn flipped_crash(&mut self, s: &VehicleStorySpawner, e: &Element) -> Result<(), H::Error> {
        let horde = self.class == "RVSCrashHorde";
        let v = self.host.add_vehicle(VehicleAsk {
            at: [e.position.x, e.position.y, e.z + 0.25],
            direction: e.direction,
            zone_name: Some(if s.burnt { "normalburnt" } else { "bad" }),
            script_name: None,
            specific_container: None,
            crashed: true,
            flipped: true,
        })?;
        let Some(v) = v else {
            return Ok(());
        };
        let areas = ["Front", "Rear", "Left", "Right"];
        let i = self.host.rand(|r| r.next(4))?;
        let v = self.host.set_smashed(v, areas[i as usize])?;
        let least = if horde { 0.7 } else { 0.3 };
        for area in areas {
            let blood = self.host.rand(|r| r.next_float(least, 1.0))?;
            self.host.set_blood_intensity(&v, area, blood);
        }
        let outfit = if horde {
            self.random_zombie_type(&v)?.flatten()
        } else {
            None
        };
        let n = self.host.rand(|r| r.next_range(2, 4))?;
        for z in self.zombies(n, outfit.as_deref(), None, &v)? {
            let square = self.host.zombie_square(z);
            self.blood_splat(square)?;
            let crawler = !s.burnt && self.host.rand(|r| r.next_bool(10))?;
            let skeleton = s.burnt;
            self.host
                .zombie_corpse(z, ZombieCorpse { skeleton, crawler });
        }
        if horde {
            let n = self.host.rand(|r| r.next_range(12, 20))?;
            self.zombies(n, None, None, &v)?;
        }
        Ok(())
    }

    /// The bags of RVSDeadEnd, RVSRichJerk and RVSPlonkies
    fn bag(&mut self, id: &str, square: (i32, i32, i32)) -> Result<(), H::Error> {
        if self.vehicle1.is_none() {
            return Ok(());
        }
        let item = match (self.class, id) {
            ("RVSPlonkies", _) => Some("Base.Plonkies".to_string()),
            ("RVSDeadEnd", "bag") => self.pick(Some(Clutter::DeadEnd))?,
            ("RVSDeadEnd", _) => Some("FirstAidKit".to_string()),
            (_, "bag") => self.pick(Some(Clutter::RichJerk))?,
            _ => Some("Base.Briefcase_Money".to_string()),
        };
        let plonkies = self.class == "RVSPlonkies";
        let after = if plonkies {
            ItemChange::Nothing
        } else {
            ItemChange::Rolled
        };
        if let Some(item) = item {
            self.host.spawn_item(&item, square, None, after)?;
        }
        if !plonkies {
            self.blood_splat(square)?;
        }
        Ok(())
    }

    /// The car out of petrol of RVSDeadEnd, RVSRichJerk and RVSPlonkies
    fn stranded(&mut self, s: &VehicleStorySpawner, e: &Element) -> Result<(), H::Error> {
        const FAMILY: [&str; 4] = [
            "Base.CarNormal",
            "Base.CarStationWagon",
            "Base.CarStationWagon2",
            "Base.SUV",
        ];
        let (script, distrib) = match self.class {
            "RVSDeadEnd" => {
                let i = self.host.rand(|r| r.next(4))?;
                (FAMILY[i as usize], Some("Evacuee"))
            }
            "RVSRichJerk" => ("CarLuxury", Some("Rich")),
            _ => ("StepVan_Plonkies", None),
        };
        let Some(v) = self.vehicle(e, None, Some(script), distrib, true)? else {
            return Ok(());
        };
        self.host.set_general_part_condition(&v, 0.7, 40.0)?;
        self.host.set_rust(&v, 0.0);
        let tire = if s.damage_right_wheel {
            "TireRearRight"
        } else {
            "TireRearLeft"
        };
        self.host.set_part_condition(&v, tire, 0)?;
        self.host.empty_gas_tank(&v)?;
        match self.class {
            "RVSDeadEnd" => {
                let n = self.host.rand(|r| r.next_range(1, 4))?;
                self.zombies(n, Some("Evacuee"), None, &v)?;
            }
            "RVSRichJerk" => {
                let gaudy = self.host.rand(|r| r.next_bool(2))?;
                let outfit = if gaudy { "Gaudy" } else { "Classy" };
                self.zombies(1, Some(outfit), Some(0), &v)?;
            }
            _ => {
                self.zombies(1, Some("PlonkiesGuy"), Some(0), &v)?;
            }
        }
        self.host.add_key_to_world(&v)?;
        self.vehicle1 = Some(v);
        Ok(())
    }

    /// The cars of RVSPoliceBlockade and RVSPoliceBlockadeShooting
    fn police_car(&mut self, s: &VehicleStorySpawner, e: &Element) -> Result<(), H::Error> {
        let Some(v) = self.vehicle(e, None, Some(s.script), None, true)? else {
            return Ok(());
        };
        if e.id == "vehicle1" {
            self.vehicle1 = Some(v.clone());
        }
        if self.host.rand(|r| r.next_bool(3))? {
            self.host.lights_on(&v);
        }
        if self.class == "RVSPoliceBlockade" {
            let outfit = self.random_zombie_type(&v)?;
            let outfit = outfit.unwrap_or(Some("Police".to_string()));
            let n = self.host.rand(|r| r.next_range(2, 4))?;
            self.zombies(n, outfit.as_deref(), None, &v)?;
        } else {
            // `hasZombieType("Police_SWAT")` compares strings with `==`: never true, so always the riot police
            let n = self.host.rand(|r| r.next_range(2, 4))?;
            self.zombies(n, Some("PoliceRiot"), Some(0), &v)?;
        }
        Ok(())
    }

    /// The barricade of RVSPoliceBlockadeShooting, across the road
    fn barricade(&mut self, e: &Element) -> Result<(), H::Error> {
        let (along, across) = if self.horizontal_zone {
            (e.position.y, e.position.x)
        } else {
            (e.position.x, e.position.y)
        };
        let from = pz_math::fastfloor(along - e.width / 2.0);
        let to = pz_math::fastfloor(along + e.width / 2.0) - 1;
        let line = pz_math::fastfloor(across);
        for i in from..=to {
            let (at, middle) = if self.horizontal_zone {
                ((line, i, self.zone_z), "construction_01_9")
            } else {
                ((i, line, self.zone_z), "construction_01_8")
            };
            if self.host.has_square(at) {
                let end = i == from || i == to;
                let sprite = if end {
                    "street_decoration_01_26"
                } else {
                    middle
                };
                self.host.add_tile_object(at, sprite)?;
            }
        }
        Ok(())
    }
}

/// RandomizedWorldBase.addZombiesOnVehicle
pub(super) fn zombies_on_vehicle<H: StoryHost>(
    host: &mut H,
    mut total: i32,
    outfit: Option<&str>,
    female_chance: Option<i32>,
    vehicle: &H::Vehicle,
    key_given: &mut bool,
) -> Result<Vec<usize>, H::Error> {
    let mut result = Vec::new();
    let Some(sq) = host.vehicle_square(vehicle) else {
        return Ok(result);
    };
    // shortcut: the original tries for ever when no square around is free of vehicles; stop when it has to
    let mut rounds = 0;
    while total > 0 && rounds < 100 {
        rounds += 1;
        for _ in 0..100 {
            let x = host.rand(|r| r.next_range(sq.0 - 4, sq.0 + 4))?;
            let y = host.rand(|r| r.next_range(sq.1 - 4, sq.1 + 4))?;
            let at = (x, y, sq.2);
            if host.has_square(at) && !host.has_vehicle(at) {
                total -= 1;
                result.extend(zombie_on_square(host, at, outfit, female_chance)?);
                break;
            }
        }
    }
    if !*key_given && !result.is_empty() && !host.never_spawn_key(vehicle) {
        let i = host.rand(|r| r.next_range(0, result.len() as i32))?;
        host.give_vehicle_key(result[i as usize], vehicle)?;
        *key_given = true;
    }
    Ok(result)
}

/// RandomizedWorldBase.addZombiesOnSquare, one zombie
pub(crate) fn zombie_on_square<H: StoryHost>(
    host: &mut H,
    square: (i32, i32, i32),
    outfit: Option<&str>,
    female_chance: Option<i32>,
) -> Result<Option<usize>, H::Error> {
    if host.zombies_disabled() || host.is_water_square(square) {
        return Ok(None);
    }
    let dir = host.rand(IsoDirections::get_random)?;
    let female = match female_chance {
        Some(c) => Some(host.rand(|r| r.next(100))? < c),
        None => None,
    };
    Ok(Some(host.add_zombie(StoryZombie {
        square,
        dir,
        outfit: outfit.map(str::to_string),
        female,
        corpse: None,
        person: Default::default(),
        eats: None,
    })))
}

/// RandomizedWorldBase.addBloodSplat
pub(crate) fn blood_splat<H: StoryHost>(
    host: &mut H,
    sq: (i32, i32, i32),
    count: i32,
) -> Result<(), H::Error> {
    for _ in 0..count {
        let x = sq.0 as f32 + host.rand(|r| r.next_float(-0.5, 0.5))?;
        let y = sq.1 as f32 + host.rand(|r| r.next_float(-0.5, 0.5))?;
        let kind = host.rand(|r| r.next(8))?;
        host.add_blood_splat([x, y, sq.2 as f32], kind);
    }
    Ok(())
}

/// An item of one of the lists (`get...ClutterItem`)
pub(super) fn clutter_item<H: StoryHost>(
    host: &mut H,
    list: Clutter,
) -> Result<Option<String>, H::Error> {
    let mut l = host.clutter(list);
    if l.is_empty() {
        return Ok(None);
    }
    let i = host.rand(|r| r.next(l.len() as i32))?;
    Ok(Some(l.swap_remove(i as usize)))
}
