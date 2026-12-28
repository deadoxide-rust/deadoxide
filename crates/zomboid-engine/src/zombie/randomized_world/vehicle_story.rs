//! zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase's selection: whether a "Nav" zone of a
//! newly loaded chunk gets a vehicle story (IsoChunk.AddVehicles -> addRandomCarCrash -> `doRandomStory`), which one
//! (`initAllRVSMapChance`, every story's `isValid`, `getRandomStory`) and where it will spawn (`initSpawnDataForChunk`:
//! the spawn point on the street and VehicleStorySpawner.getAABB).
//!
//! What a story spawns is in `vehicle_story_bodies`; the chunk only keeps the spawn data, as the original's
//! `setRandomVehicleStoryToSpawnLater`.
// The if / else-if chains are the Java's, branch for branch (several return the same value).
#![allow(clippy::if_same_then_else)]
use super::registry::{get_random_story, put, RandomizedWorldRegistry, RVS_BASE_CHANCE};
use super::story::RandomizedStory;
use crate::java::JavaRandom;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::iso_meta_grid::BuildingRef;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::iso::zones::zone::Zone;

/// What `isValid` reads of a square: `sq.getZone() == zone`, its floor (sprite name and the FootstepMaterial
/// property, `None` when the floor's properties have none), `sq.getZoneType()`, `ItemPickerJava.getSquareRegion` and
/// `ItemPickerJava.squareHasZone(sq, "Ranch")`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StorySquare {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub in_zone: bool,
    /// `sq.getFloor()`: `None` when the square has no floor (the original then throws NullPointerException).
    pub floor_sprite: Option<String>,
    pub floor_footstep_material: Option<String>,
    pub zone_type: Option<String>,
    pub region: Option<String>,
    pub has_ranch_zone: bool,
}

/// What the vehicle story selection reads from the world.
pub trait VehicleStoryWorld {
    /// `IsoWorld.instance.getCell().getGridSquare(x, y, z)`
    fn square(&self, x: i32, y: i32, z: i32, zone: &Zone) -> Option<StorySquare>;
    /// The chunk at wx, wy (`ServerMap.instance.getChunk` on a server, else `currentCell.getChunk`): `None` when there
    /// is none, else its `hasWaterSquare()`.
    fn chunk_has_water_square(&self, wx: i32, wy: i32) -> Option<bool>;
    /// That chunk is not null and `loaded` (isChunkLoaded).
    fn chunk_loaded(&self, wx: i32, wy: i32) -> bool;
    /// `SandboxOptions.instance.vehicleStoryChance.getValue()`
    fn vehicle_story_chance(&self) -> i32;
    /// `GameTime.getInstance().getWorldAgeDaysSinceBegin()`
    fn world_age_days_since_begin(&self) -> f64;
}

/// The loaded chunk doRandomStory is called for: its position, `vehicles.isEmpty()` and `hasWaterSquare()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoryChunk {
    pub wx: i32,
    pub wy: i32,
    pub has_vehicles: bool,
    pub has_water_square: bool,
}

/// zombie.randomizedWorld.randomizedVehicleStory.VehicleStorySpawnData (the story is an index into IsoWorld's
/// randomizedVehicleStoryList; the zone is the caller's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleStorySpawnData {
    pub story: usize,
    pub spawn_x: f32,
    pub spawn_y: f32,
    pub direction: f32,
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
}

/// A story whose `VehicleStorySpawnData.isValid` said yes: `randomizeVehicleStory(zone, chunk)` is to be run where the
/// vehicles live. Or a zone story whose squares are loaded: `randomizeZoneStory(zone)`, with the chunk of its spot.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadyStory {
    pub story: RandomizedStory,
    pub zone: Zone,
    pub chunk: StoryChunk,
    /// The box that has to be loaded: x1, y1, x2, y2
    pub area: [i32; 4],
    /// Of a building story: `randomizeBuilding(def)` is to be run, and the zone is none
    pub building: Option<StoryBuilding>,
}

/// zombie.iso.BuildingDef as a building story reads it
#[derive(Clone, Debug, PartialEq)]
pub struct StoryBuilding {
    pub def: BuildingRef,
    /// The chunk that completed the building
    pub completed_by: (i32, i32),
    /// SandboxOptions.getCurrentLootedChance()
    pub looted: i32,
    /// SpawnPoints.isSpawnBuilding
    pub spawn: bool,
    /// SandboxOptions.getCurrentRatIndex
    pub rats: i32,
    /// x, y, x2, y2
    pub bounds: [i32; 4],
    pub rooms: Vec<StoryRoom>,
}

/// zombie.iso.RoomDef, the same
#[derive(Clone, Debug, PartialEq)]
pub struct StoryRoom {
    pub name: String,
    pub z: i32,
    /// x, y, x2, y2
    pub bounds: [i32; 4],
    /// x, y, x2, y2 of each
    pub rects: Vec<[i32; 4]>,
}

impl StoryRoom {
    /// `RoomDef.area`
    pub fn area(&self) -> i32 {
        self.rects
            .iter()
            .map(|[x1, y1, x2, y2]| (x2 - x1) * (y2 - y1))
            .sum()
    }
    pub fn holds(&self, (x, y, z): (i32, i32, i32)) -> bool {
        let holds = |r: &[i32; 4]| r[0] <= x && x < r[2] && r[1] <= y && y < r[3];
        self.z == z && self.rects.iter().any(holds)
    }
}

impl ReadyStory {
    /// The chunks isFullyStreamedIn asks for
    pub fn chunks(&self) -> impl Iterator<Item = (i32, i32)> {
        let [x1, y1, x2, y2] = self.area;
        let xs = x1 / 8..=(x2 - 1) / 8;
        (y1 / 8..=(y2 - 1) / 8).flat_map(move |wy| xs.clone().map(move |wx| (wx, wy)))
    }
}

/// RandomizedVehicleStoryBase's static rvsMap / totalChance.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RvsMap {
    pub total_chance: i32,
    /// (index into randomizedVehicleStoryList, weight), insertion order (PLACEHOLDER order, see registry.rs)
    pub map: Vec<(usize, i32)>,
}

/// zombie.iso.zones.Zone.hasWaterSquare: one of the chunks the zone covers is loaded and has a water square.
pub fn zone_has_water_square(world: &impl VehicleStoryWorld, zone: &Zone) -> bool {
    let wx1 = pz_math::coorddivision(zone.x, 8);
    let wy1 = pz_math::coorddivision(zone.y, 8);
    let wx2 = pz_math::coorddivision(zone.x + zone.w - 1, 8);
    let wy2 = pz_math::coorddivision(zone.y + zone.h - 1, 8);
    for wx in wx1..=wx2 {
        for wy in wy1..=wy2 {
            if world.chunk_has_water_square(wx, wy) == Some(true) {
                return true;
            }
        }
    }
    false
}

/// zombie.iso.IsoChunk.canAddRandomCarCrash: a "Nav" zone not seen before, without construction, long and narrow
/// enough across this chunk.
pub fn can_add_random_car_crash(zone: &Zone, chunk_wx: i32, chunk_wy: i32, force: bool) -> bool {
    if !force && zone.hour_last_seen != 0 {
        false
    } else if !force && zone.have_construction {
        false
    } else if zone.type_.as_deref() != Some("Nav") {
        false
    } else {
        let min_x = zone.x.max(chunk_wx * 8);
        let min_y = zone.y.max(chunk_wy * 8);
        let max_x = (zone.x + zone.w).min((chunk_wx + 1) * 8);
        let max_y = (zone.y + zone.h).min((chunk_wy + 1) * 8);
        if zone.w > 30 && zone.h < 13 {
            max_x - min_x >= 10 && max_y - min_y >= 5
        } else {
            zone.h > 30 && zone.w < 13 && max_x - min_x >= 5 && max_y - min_y >= 10
        }
    }
}

/// zombie.iso.IsoChunk.addRandomCarCrash: for a chunk without vehicles, a "Nav" zone gets `doRandomStory`. Returns the
/// spawn data the chunk keeps (`setRandomVehicleStoryToSpawnLater`), if any.
pub fn add_random_car_crash<R: JavaRandom>(
    reg: &mut RandomizedWorldRegistry,
    rvs: &mut RvsMap,
    world: &impl VehicleStoryWorld,
    rand: &mut RandAbstract<R>,
    zone: &Zone,
    chunk: StoryChunk,
) -> Option<VehicleStorySpawnData> {
    if chunk.has_vehicles || zone.type_.as_deref() != Some("Nav") {
        return None;
    }
    do_random_story(reg, rvs, world, rand, zone, chunk, false).1
}

/// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.doRandomStory: a roll against the
/// sandbox's vehicle story chance, then a story among the valid ones and its spawn data. Returns the result and the
/// data the chunk keeps (`chunk.setRandomVehicleStoryToSpawnLater(spawnData)`, `None` for a null spawnData too).
pub fn do_random_story<R: JavaRandom>(
    reg: &mut RandomizedWorldRegistry,
    rvs: &mut RvsMap,
    world: &impl VehicleStoryWorld,
    rand: &mut RandAbstract<R>,
    zone: &Zone,
    chunk: StoryChunk,
    _force: bool,
) -> (bool, Option<VehicleStorySpawnData>) {
    if chunk.has_vehicles || chunk.has_water_square {
        return (false, None);
    }
    let mut chance = 1000;
    match world.vehicle_story_chance() {
        1 => return (false, None),
        // case 2 falls through to case 3 / default
        2 => chance = 2000,
        4 => chance = 600,
        5 => chance = 350,
        6 => chance = 100,
        7 => chance = 0,
        _ => {}
    }
    let roll = rand.next_range(0, chance);
    if roll > RVS_BASE_CHANCE {
        return (false, None);
    }
    if zone_has_water_square(world, zone) {
        return (false, None);
    }
    init_all_rvs_map_chance(reg, rvs, world, zone, chunk);
    let Some(i) = get_random_story(rand, rvs.total_chance, &rvs.map) else {
        return (false, None);
    };
    let mut story = reg.randomized_vehicle_story_list[i].clone();
    let data = init_spawn_data_for_chunk(&mut story, i, world, rand, zone, chunk);
    reg.randomized_vehicle_story_list[i] = story;
    (true, data)
}

/// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.initAllRVSMapChance
pub fn init_all_rvs_map_chance(
    reg: &mut RandomizedWorldRegistry,
    rvs: &mut RvsMap,
    world: &impl VehicleStoryWorld,
    zone: &Zone,
    chunk: StoryChunk,
) {
    rvs.total_chance = 0;
    rvs.map.clear();
    let days = world.world_age_days_since_begin();
    for i in 0..reg.randomized_vehicle_story_list.len() {
        let story = &mut reg.randomized_vehicle_story_list[i];
        if is_valid(story, world, zone, chunk, false) && story.is_time_valid(false, days) {
            let chance = story.get_chance(0, 0);
            rvs.total_chance = rvs.total_chance.wrapping_add(chance);
            put(&mut rvs.map, i, chance);
        }
    }
}

/// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.getCenterOfChunk
pub fn get_center_of_chunk(
    story: &RandomizedStory,
    world: &impl VehicleStoryWorld,
    zone: &Zone,
    chunk: StoryChunk,
) -> Option<StorySquare> {
    let min_x = zone.x.max(chunk.wx * 8);
    let min_y = zone.y.max(chunk.wy * 8);
    let max_x = (zone.x + zone.w).min((chunk.wx + 1) * 8);
    let max_y = (zone.y + zone.h).min((chunk.wy + 1) * 8);
    let horizontal = story.vehicle().is_some_and(|v| v.horizontal_zone);
    let (x, y) = if horizontal {
        ((min_x + max_x) / 2, (zone.y + zone.y + zone.h) / 2)
    } else {
        ((zone.x + zone.x + zone.w) / 2, (min_y + max_y) / 2)
    };
    world.square(x, y, zone.z, zone)
}

/// The street floors `needsPavement` / `needsDirt` tell apart: a "blends_street" floor that is not one of the six
/// dirt-edged ones.
fn is_pavement(floor: &str) -> bool {
    floor.starts_with("blends_street")
        && !floor.starts_with("blends_street_01_16")
        && !floor.starts_with("blends_street_01_21")
        && !floor.starts_with("blends_street_01_48")
        && !floor.starts_with("blends_street_01_53")
        && !floor.starts_with("blends_street_01_54")
        && !floor.starts_with("blends_street_01_55")
}

/// The nearby-zone scans of `needsFarmland` / `needsRuralVegetation` / `notTown`: squares 10 apart on a 30x30 grid
/// around the centre, at z 0; true at the first whose zone type is in `types` (or, with `ranch`, that has a Ranch zone).
fn any_nearby(
    world: &impl VehicleStoryWorld,
    zone: &Zone,
    centre: &StorySquare,
    types: &[&str],
    ranch: bool,
) -> bool {
    for i in -15..15 {
        for j in -15..15 {
            if let Some(sq) = world.square(centre.x + i * 10, centre.y + j * 10, 0, zone) {
                if let Some(t) = sq.zone_type.as_deref() {
                    if types.contains(&t) || (ranch && sq.has_ranch_zone) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.isValid (and RVSPoliceBlockadeShooting's
/// override: the base's, then a rectangle zone only). Writes horizontalZone, zoneWidth, minX..maxY and debugLine.
pub fn is_valid(
    story: &mut RandomizedStory,
    world: &impl VehicleStoryWorld,
    zone: &Zone,
    chunk: StoryChunk,
    force: bool,
) -> bool {
    let valid = base_is_valid(story, world, zone, chunk, force);
    if story.class_name() == "RVSPoliceBlockadeShooting" {
        valid && zone.is_rectangle()
    } else {
        valid
    }
}

fn base_is_valid(
    story: &mut RandomizedStory,
    world: &impl VehicleStoryWorld,
    zone: &Zone,
    chunk: StoryChunk,
    force: bool,
) -> bool {
    {
        let v = story.vehicle_mut();
        v.horizontal_zone = false;
        v.zone_width = 0;
    }
    story.base.debug_line.clear();
    if !force && zone.hour_last_seen != 0 {
        return false;
    } else if !force && zone.have_construction {
        return false;
    } else if zone.type_.as_deref() != Some("Nav") {
        story.base.debug_line.push_str("Not a 'Nav' zone.");
        return false;
    }
    {
        let v = story.vehicle_mut();
        v.min_x = zone.x.max(chunk.wx * 8);
        v.min_y = zone.y.max(chunk.wy * 8);
        v.max_x = (zone.x + zone.w).min((chunk.wx + 1) * 8);
        v.max_y = (zone.y + zone.h).min((chunk.wy + 1) * 8);
    }
    if !get_spawn_point_check(story, zone, chunk) {
        return false;
    }
    if let Some(centre) = get_center_of_chunk(story, world, zone, chunk) {
        let mut valid = false;
        for i in -5..5 {
            for j in -5..5 {
                if let Some(sq) = world.square(centre.x + i, centre.y + j, centre.z, zone) {
                    if sq.in_zone {
                        // floor.getProperties() / floor.getSprite() of a square without floor throws in the original
                        if matches!(
                            sq.floor_footstep_material.as_deref(),
                            Some("Gravel" | "Sand")
                        ) {
                            valid = true;
                            break;
                        }
                        if sq
                            .floor_sprite
                            .as_deref()
                            .is_some_and(|f| f.contains("street"))
                        {
                            valid = true;
                            break;
                        }
                    }
                }
            }
        }
        if !valid {
            story.base.debug_line = "Requires a paved, gravel or sand road".into();
            return false;
        }
    }
    let v = story.vehicle().cloned().unwrap_or_default();
    if v.needs_pavement {
        let Some(c) = get_center_of_chunk(story, world, zone, chunk) else {
            return false;
        };
        if !is_pavement(c.floor_sprite.as_deref().unwrap_or("")) {
            story.base.debug_line = "Requires pavement".into();
            return false;
        }
    }
    if v.needs_dirt {
        let Some(c) = get_center_of_chunk(story, world, zone, chunk) else {
            return false;
        };
        if is_pavement(c.floor_sprite.as_deref().unwrap_or("")) {
            story.base.debug_line = "Requires dirt".into();
            return false;
        }
    }
    if v.needs_region {
        let Some(c) = get_center_of_chunk(story, world, zone, chunk) else {
            return false;
        };
        if c.region.as_deref() == Some("General") {
            story.base.debug_line = "Requires a municipal region".into();
            return false;
        }
    }
    if v.needs_farmland {
        let fail = match get_center_of_chunk(story, world, zone, chunk) {
            Some(c) => !any_nearby(world, zone, &c, &["Farm", "FarmLand", "Ranch"], true),
            None => true,
        };
        if fail {
            story.base.debug_line = "Requires nearby farmland".into();
            return false;
        }
    }
    if v.needs_rural_vegetation {
        let fail = match get_center_of_chunk(story, world, zone, chunk) {
            Some(c) => !any_nearby(
                world,
                zone,
                &c,
                &["Farm", "FarmLand", "Forest", "DeepForest"],
                false,
            ),
            None => true,
        };
        if fail {
            story.base.debug_line = "Requires nearby rural vegetation".into();
            return false;
        }
    }
    if v.not_town {
        if let Some(c) = get_center_of_chunk(story, world, zone, chunk) {
            if any_nearby(world, zone, &c, &["TownZone", "TrailerPark"], false) {
                story.base.debug_line = "Requires rural location".into();
                return false;
            }
        }
    }
    true
}

/// `getSpawnPoint(zone, chunk, null)`: the checks without a result (no draw).
fn get_spawn_point_check(story: &mut RandomizedStory, zone: &Zone, chunk: StoryChunk) -> bool {
    get_spawn_point_impl::<crate::java::Random>(story, zone, chunk, None).is_some()
}

/// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.getSpawnPoint with a result array: the
/// rectangle spawn point, else the polyline one (`[x, y, direction]`).
pub fn get_spawn_point<R: JavaRandom>(
    story: &mut RandomizedStory,
    zone: &Zone,
    chunk: StoryChunk,
    rand: &mut RandAbstract<R>,
) -> Option<[f32; 3]> {
    match get_spawn_point_impl(story, zone, chunk, Some(rand)) {
        Some(Some(r)) => Some(r),
        _ => None,
    }
}

/// `Some(None)`: valid, no result asked; `Some(Some(xyd))`: valid with the point; `None`: invalid.
fn get_spawn_point_impl<R: JavaRandom>(
    story: &mut RandomizedStory,
    zone: &Zone,
    chunk: StoryChunk,
    rand: Option<&mut RandAbstract<R>>,
) -> Option<Option<[f32; 3]>> {
    if zone.is_rectangle() || zone.is_polyline() && zone.polyline_width > 0 {
        let want = rand.is_some();
        if let Some(r) = get_rectangle_spawn_point(story, zone, chunk, want) {
            return Some(r);
        }
        get_polyline_spawn_point(story, zone, chunk, rand, want)
    } else {
        story
            .base
            .debug_line
            .push_str("Zone isn't a rectangle or a polyline");
        None
    }
}

/// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.getRectangleSpawnPoint: a horizontal
/// street (wider than 30, narrower than 15) or a vertical one, at least the story's minimum zone; the point is on the
/// street's middle line, clamped to the chunk's centre.
fn get_rectangle_spawn_point(
    story: &mut RandomizedStory,
    zone: &Zone,
    chunk: StoryChunk,
    want: bool,
) -> Option<Option<[f32; 3]>> {
    if !zone.is_rectangle() {
        return None;
    }
    let min_zone_width = story.get_min_zone_width();
    let min_zone_height = story.get_min_zone_height();
    if zone.w > 30 && zone.h < 15 {
        {
            let v = story.vehicle_mut();
            v.horizontal_zone = true;
            v.zone_width = zone.h;
        }
        if zone.w < min_zone_height || zone.h < min_zone_width {
            story.base.debug_line = format!(
                "Horizontal street is too small, WxH = {}x{}, required = {}x{}",
                zone.w, zone.h, min_zone_height, min_zone_width
            );
            None
        } else if !want {
            Some(None)
        } else {
            let x1 = zone.x as f32;
            let x2 = (zone.x + zone.w) as f32;
            let y = zone.y as f32 + zone.h as f32 / 2.0;
            let rx = pz_math::clamp(
                (chunk.wx * 8) as f32 + 4.0,
                x1 + min_zone_height as f32 / 2.0,
                x2 - min_zone_height as f32 / 2.0,
            );
            Some(Some([rx, y, Vector2::direction_of(x2 - x1, 0.0)]))
        }
    } else if zone.h > 30 && zone.w < 15 {
        {
            let v = story.vehicle_mut();
            v.horizontal_zone = false;
            v.zone_width = zone.w;
        }
        if zone.w < min_zone_width || zone.h < min_zone_height {
            story.base.debug_line = format!(
                "Vertical street is too small, WxH = {}x{}, required = {}x{}",
                zone.w, zone.h, min_zone_width, min_zone_height
            );
            None
        } else if !want {
            Some(None)
        } else {
            let y1 = zone.y as f32;
            let y2 = (zone.y + zone.h) as f32;
            let x = zone.x as f32 + zone.w as f32 / 2.0;
            let ry = pz_math::clamp(
                (chunk.wy * 8) as f32 + 4.0,
                y1 + min_zone_height as f32 / 2.0,
                y2 - min_zone_height as f32 / 2.0,
            );
            Some(Some([x, ry, Vector2::direction_of(0.0, y1 - y2)]))
        }
    } else {
        story.base.debug_line = "Zone too small or too large".into();
        None
    }
}

/// Java's `"%.2f".formatted(f)` of a float with a '.' separator: java.util.Formatter widens it to double, takes the
/// shortest decimal digits of that double (what Rust's `Display` of f64 prints too) and rounds them HALF_UP.
fn format_2f(f: f32) -> String {
    let s = format!("{}", f64::from(f));
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r.to_string()),
        None => (false, s),
    };
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let mut digits: Vec<u8> = int
        .bytes()
        .chain(frac.bytes().chain(std::iter::repeat(b'0')).take(2))
        .collect();
    if frac.as_bytes().get(2).is_some_and(|d| *d >= b'5') {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let n = digits.len();
    let body = String::from_utf8_lossy(&digits[..n - 2]).into_owned()
        + "."
        + &String::from_utf8_lossy(&digits[n - 2..]);
    if neg {
        format!("-{body}")
    } else {
        body
    }
}

/// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.getPolylineSpawnPoint: the first segment
/// of the polyline crossing the chunk, long enough; the point is a random spot (`Rand.Next(0.0F, 1.0F)`) of the
/// segment's part inside the chunk, kept half the story's minimum length away from the segment's ends.
/// With Core.debug the original takes the spot from the wall clock instead; the port follows the non-debug game.
fn get_polyline_spawn_point<R: JavaRandom>(
    story: &mut RandomizedStory,
    zone: &Zone,
    chunk: StoryChunk,
    rand: Option<&mut RandAbstract<R>>,
    want: bool,
) -> Option<Option<[f32; 3]>> {
    if !(zone.is_polyline() && zone.polyline_width > 0) {
        return None;
    }
    let min_zone_width = story.get_min_zone_width();
    let min_zone_height = story.get_min_zone_height();
    if zone.polyline_width < min_zone_width {
        story.base.debug_line = format!(
            "Polyline zone is too narrow, width={} required={}",
            zone.polyline_width, min_zone_width
        );
        return None;
    }
    let (segment, t1, t2) = zone.get_clipped_segment_of_polyline(
        chunk.wx * 8,
        chunk.wy * 8,
        (chunk.wx + 1) * 8,
        (chunk.wy + 1) * 8,
    )?;
    let dxy = if zone.polyline_width % 2 == 0 {
        0.0f32
    } else {
        0.5
    };
    let zx1 = zone.points[segment * 2] as f32 + dxy;
    let zy1 = zone.points[segment * 2 + 1] as f32 + dxy;
    let zx2 = zone.points[segment * 2 + 2] as f32 + dxy;
    let zy2 = zone.points[segment * 2 + 3] as f32 + dxy;
    let dx = zx2 - zx1;
    let dy = zy2 - zy1;
    let segment_length = f64::from(dx * dx + dy * dy).sqrt() as f32;
    if segment_length < min_zone_height as f32 {
        story.base.debug_line = format!(
            "Polyline segment too short, length: {} required: {}",
            format_2f(segment_length),
            min_zone_height
        );
        return None;
    }
    story.vehicle_mut().zone_width = zone.polyline_width;
    if !want {
        return Some(None);
    }
    let f = min_zone_height as f32 / 2.0 / segment_length;
    let f1 = pz_math::max(t1 as f32 - f, f);
    let f2 = pz_math::min(t2 as f32 + f, 1.0 - f);
    let segment_x1 = zx1 + dx * f1;
    let segment_y1 = zy1 + dy * f1;
    let segment_x2 = zx1 + dx * f2;
    let segment_y2 = zy1 + dy * f2;
    let t = rand.map_or(0.0, |r| r.next_float(0.0, 1.0));
    Some(Some([
        segment_x1 + (segment_x2 - segment_x1) * t,
        segment_y1 + (segment_y2 - segment_y1) * t,
        Vector2::direction_of(dx, dy),
    ]))
}

/// zombie.randomizedWorld.randomizedVehicleStory.VehicleStorySpawner.getAABB: the box of a `width` x `height`
/// rectangle centred on (centerX, centerY) facing `angleRadians`, floored / ceiled to squares.
pub fn get_aabb(
    center_x: f32,
    center_y: f32,
    width: f32,
    height: f32,
    angle_radians: f32,
) -> [i32; 4] {
    let mut vec = Vector2::default();
    vec.set_length_and_direction(angle_radians, 1.0);
    let mut vec2 = vec;
    // Vector2.tangent: rotate by Math.toRadians(90.0), in double
    let r = 90.0f64 * 0.017_453_292_519_943_295;
    let (c, s) = (crate::java_fdlibm::cos(r), crate::java_fdlibm::sin(r));
    let nx = f64::from(vec2.x) * c - f64::from(vec2.y) * s;
    let ny = f64::from(vec2.x) * s + f64::from(vec2.y) * c;
    vec2.x = nx as f32;
    vec2.y = ny as f32;
    vec.x *= height / 2.0;
    vec.y *= height / 2.0;
    vec2.x *= width / 2.0;
    vec2.y *= width / 2.0;
    let fx = center_x + vec.x;
    let fy = center_y + vec.y;
    let bx = center_x - vec.x;
    let by = center_y - vec.y;
    let fx1 = fx - vec2.x;
    let fy1 = fy - vec2.y;
    let fx2 = fx + vec2.x;
    let fy2 = fy + vec2.y;
    let bx1 = bx - vec2.x;
    let by1 = by - vec2.y;
    let bx2 = bx + vec2.x;
    let by2 = by + vec2.y;
    let mn = pz_math::min;
    let mx = pz_math::max;
    let min_x = mn(fx1, mn(fx2, mn(bx1, bx2)));
    let max_x = mx(fx1, mx(fx2, mx(bx1, bx2)));
    let min_y = mn(fy1, mn(fy2, mn(by1, by2)));
    let max_y = mx(fy1, mx(fy2, mx(by1, by2)));
    [
        pz_math::floor(min_x) as i32,
        pz_math::floor(min_y) as i32,
        pz_math::ceil(max_x) as i32,
        pz_math::ceil(max_y) as i32,
    ]
}

/// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.initSpawnDataForChunk
pub fn init_spawn_data_for_chunk<R: JavaRandom>(
    story: &mut RandomizedStory,
    index: usize,
    _world: &impl VehicleStoryWorld,
    rand: &mut RandAbstract<R>,
    zone: &Zone,
    chunk: StoryChunk,
) -> Option<VehicleStorySpawnData> {
    let min_zone_width = story.get_min_zone_width();
    let min_zone_height = story.get_min_zone_height();
    let [cx, cy, d] = get_spawn_point(story, zone, chunk, rand)?;
    let aabb = get_aabb(cx, cy, min_zone_width as f32, min_zone_height as f32, d);
    Some(VehicleStorySpawnData {
        story: index,
        spawn_x: cx,
        spawn_y: cy,
        direction: d,
        x1: aabb[0],
        y1: aabb[1],
        x2: aabb[2],
        y2: aabb[3],
    })
}

/// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.isFullyStreamedIn: every chunk under the
/// square box is loaded.
pub fn is_fully_streamed_in(
    world: &impl VehicleStoryWorld,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
) -> bool {
    let wx1 = x1 / 8;
    let wy1 = y1 / 8;
    let wx2 = (x2 - 1) / 8;
    let wy2 = (y2 - 1) / 8;
    for wy in wy1..=wy2 {
        for wx in wx1..=wx2 {
            if !world.chunk_loaded(wx, wy) {
                return false;
            }
        }
    }
    true
}
