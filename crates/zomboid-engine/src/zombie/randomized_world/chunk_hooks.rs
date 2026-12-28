//! The story steps of zombie.iso.IsoChunk.doLoadGridsquare, in its order: AddVehicles (whose tail rolls a vehicle
//! story per zone: `addRandomCarCrash`), AddZombieZoneStory (a zone story per zone, not on a client), AddRanchAnimals,
//! and randomizeBuildingsEtc (`RandomizedBuildingBase.ChunkLoaded` for every building around the chunk).
//!
//! These take the zones / buildings of the chunk as the caller collects them. NOT PORTED around them: the rest of
//! doLoadGridsquare (the client's world streamer calls none of this yet: `ChunkLoadHost::do_load_gridsquare`), the
//! vehicle zones of AddVehicles (traffic jams, parking lots: VehicleType, WorldSimulation), AddRanchAnimals
//! (randomizedRanch), and in randomizeBuildingsEtc the collection of the buildings (IsoMetaGrid.getRoomsIntersecting /
//! getBuildingsIntersecting with their IsoRooms), StashSystem.doBuildingStash / visitedBuilding and the indoor
//! zombies (VirtualZombieManager.addIndoorZombiesToChunk).
use super::building_story::{chunk_loaded, BuildingStoryCtx, BuildingStoryWorld};
use super::registry::RandomizedWorldRegistry;
use super::vehicle_story::{
    add_random_car_crash, RvsMap, StoryChunk, VehicleStorySpawnData, VehicleStoryWorld,
};
use super::zone_story::{is_valid_for_story, ZoneStoryWorld};
use crate::java::JavaRandom;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::zones::zone::Zone;

/// zombie.iso.IsoChunk.AddVehicles, the tail: with vehicles enabled and a car spawn rate other than "none", every zone
/// of the chunk's IsoMetaChunk gets `addRandomCarCrash`. Returns the chunk's vehicleStorySpawnData afterwards (each
/// call that rolls a story replaces it), with the zone's place in `zones`. `car_spawn_rate` is `SandboxOptions.instance.carSpawnRate.getValue()`,
/// `enable_vehicles` `enableVehicles.getValue()`, `client` `GameClient.client`.
#[allow(clippy::too_many_arguments)]
pub fn add_vehicles_random_car_crashes<R: JavaRandom>(
    reg: &mut RandomizedWorldRegistry,
    rvs: &mut RvsMap,
    world: &impl VehicleStoryWorld,
    rand: &mut RandAbstract<R>,
    zones: &[&Zone],
    chunk: StoryChunk,
    car_spawn_rate: i32,
    enable_vehicles: bool,
    client: bool,
) -> Option<(usize, VehicleStorySpawnData)> {
    let mut spawn = None;
    if car_spawn_rate != 1 && !client && enable_vehicles {
        for (i, zone) in zones.iter().enumerate() {
            if let Some(d) = add_random_car_crash(reg, rvs, world, rand, zone, chunk) {
                spawn = Some((i, d));
            }
        }
    }
    spawn
}

/// zombie.iso.IsoChunk.AddZombieZoneStory: `RandomizedZoneStoryBase.isValidForStory(zone, false)` for every zone of
/// the chunk's IsoMetaChunk, in its order.
pub fn add_zombie_zone_story<R: JavaRandom>(
    reg: &mut RandomizedWorldRegistry,
    world: &mut impl ZoneStoryWorld,
    rand: &mut RandAbstract<R>,
    zones: &mut [&mut Zone],
) -> Result<(), String> {
    for zone in zones.iter_mut() {
        is_valid_for_story(reg, world, rand, zone, false)?;
    }
    Ok(())
}

/// zombie.iso.IsoChunk.randomizeBuildingsEtc, the story step: `RandomizedBuildingBase.ChunkLoaded(building)` for every
/// building of the list, in order (`buildings` are indices into `IsoMetaGrid::iso_buildings`).
pub fn randomize_buildings_stories<W: BuildingStoryWorld, R: JavaRandom>(
    reg: &mut RandomizedWorldRegistry,
    ctx: &mut BuildingStoryCtx<'_, W, R>,
    buildings: &[usize],
) -> Result<(), String> {
    for b in buildings {
        chunk_loaded(reg, ctx, *b)?;
    }
    Ok(())
}
