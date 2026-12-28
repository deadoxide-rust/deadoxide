//! zombie.randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase's static selection: which zone story a
//! "ZoneStory" zone gets (IsoChunk calls `isValidForStory` for every zone of a newly loaded chunk) and where.
//! Every zone story class uses the base's `isValid`. The stories' `randomizeZoneStory` bodies (what a story places) are
//! in `zone_story_bodies`: the world has them run (`ZoneStoryWorld::randomize_zone_story`).
use super::registry::{get_random_story, put, RandomizedWorldRegistry, ZONE_STORY};
use crate::java::JavaRandom;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::zones::zone::Zone;

/// What the zone story selection reads from the world.
pub trait ZoneStoryWorld {
    /// `IsoWorld.instance.getCell().getGridSquare(x, y, z)`: `None` when there is no square, else its
    /// `isWaterSquare()`.
    fn water_square(&mut self, x: i32, y: i32, z: i32) -> Option<bool>;
    /// `IsoWorld.instance.currentCell.getChunk(cx, cy)` is not null and `loaded`.
    fn chunk_loaded(&mut self, cx: i32, cy: i32) -> bool;
    /// `GameTime.getInstance().getWorldAgeDaysSinceBegin()`
    fn world_age_days_since_begin(&self) -> f64;
    /// `SandboxOptions.instance.zoneStoryChance.getValue()`
    fn zone_story_chance(&self) -> i32;
    /// `zone.pickedRzStory.randomizeZoneStory(zone)` for the story at `story` in IsoWorld's randomizedZoneList
    fn randomize_zone_story(
        &mut self,
        reg: &RandomizedWorldRegistry,
        story: usize,
        zone: &mut Zone,
    ) -> Result<(), String>;
}

/// zombie.randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase.isValidForStory: first spawns the story the
/// zone picked earlier when every chunk around its spot is loaded, then (for a zone not seen before and without
/// construction, of type "ZoneStory") rolls a new pick.
pub fn is_valid_for_story<R: JavaRandom>(
    reg: &mut RandomizedWorldRegistry,
    world: &mut impl ZoneStoryWorld,
    rand: &mut RandAbstract<R>,
    zone: &mut Zone,
    force: bool,
) -> Result<bool, String> {
    if zone.picked_x_for_zone_story > 0 && zone.picked_y_for_zone_story > 0 {
        if let Some(picked) = zone.picked_rz_story {
            if check_can_spawn_story(reg, world, zone, picked) {
                world.randomize_zone_story(reg, picked, zone)?;
                zone.picked_rz_story = None;
                zone.picked_x_for_zone_story = 0;
                zone.picked_y_for_zone_story = 0;
            }
        }
    }
    // the original's two separate early returns, merged
    if !force && (zone.hour_last_seen != 0 || zone.have_construction) {
        Ok(false)
    } else if zone.type_.as_deref() == Some(ZONE_STORY) {
        do_random_story(reg, world, rand, zone);
        Ok(true)
    } else {
        Ok(false)
    }
}

/// zombie.randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase.initAllRZSMapChance
pub fn init_all_rzs_map_chance(
    reg: &mut RandomizedWorldRegistry,
    world: &mut impl ZoneStoryWorld,
    zone: &Zone,
) {
    reg.rzs_total_chance = 0;
    reg.rzs_map.clear();
    let days = world.world_age_days_since_begin();
    for i in 0..reg.randomized_zone_list.len() {
        let valid = is_valid(reg, world, i, zone, false)
            && reg.randomized_zone_list[i].is_time_valid(false, days);
        if valid {
            let chance = zone_fields(reg, i).chance;
            reg.rzs_total_chance = reg.rzs_total_chance.wrapping_add(chance);
            put(&mut reg.rzs_map, i, chance);
        }
    }
}

fn zone_fields(reg: &RandomizedWorldRegistry, story: usize) -> &super::story::ZoneStoryFields {
    reg.randomized_zone_list[story]
        .zone()
        .unwrap_or_else(|| unreachable!("randomizedZoneList holds zone stories only"))
}

/// zombie.randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase.isValid(Zone, boolean): no water square in
/// the zone's rectangle, the zone's name among the story's zone types, and the zone at least the story's size.
pub fn is_valid(
    reg: &RandomizedWorldRegistry,
    world: &mut impl ZoneStoryWorld,
    story: usize,
    zone: &Zone,
    _force: bool,
) -> bool {
    let x = zone.x;
    let y = zone.y;
    let x2 = zone.x.wrapping_add(zone.w);
    let y2 = zone.y.wrapping_add(zone.h);
    for x_del in x..x2 {
        for y_del in y..y2 {
            if world.water_square(x_del, y_del, zone.z) == Some(true) {
                return false;
            }
        }
    }
    let z = zone_fields(reg, story);
    // this.zoneType.get(i).equals(zone.name)
    let zone_valid = z
        .zone_type
        .iter()
        .any(|t| zone.name.as_deref() == Some(t.as_str()));
    zone_valid && zone.w >= z.min_zone_width && zone.h >= z.min_zone_height
}

/// zombie.randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase.doRandomStory: counts the zone as seen, then
/// picks the last always-do story valid here, else (with the sandbox's chance) a weighted random valid story, and a
/// spot in the zone for it.
pub fn do_random_story<R: JavaRandom>(
    reg: &mut RandomizedWorldRegistry,
    world: &mut impl ZoneStoryWorld,
    rand: &mut RandAbstract<R>,
    zone: &mut Zone,
) -> bool {
    zone.hour_last_seen = zone.hour_last_seen.wrapping_add(1);
    let mut chance = 6;
    match world.zone_story_chance() {
        1 => return false,
        // `case 2: chance = 2;` falls through into `case 3: default: break;`
        2 => chance = 2,
        4 => chance = 12,
        5 => chance = 20,
        6 => chance = 40,
        7 => chance = 100,
        _ => {}
    }

    let days = world.world_age_days_since_begin();
    let mut rzs = None;
    for i in 0..reg.randomized_zone_list.len() {
        if zone_fields(reg, i).always_do
            && is_valid(reg, world, i, zone, false)
            && reg.randomized_zone_list[i].is_time_valid(false, days)
        {
            rzs = Some(i);
        }
    }

    if let Some(i) = rzs {
        pick_spot(reg, rand, zone, i);
        true
    } else if rand.next(100) < chance {
        init_all_rzs_map_chance(reg, world, zone);
        match get_random_story(rand, reg.rzs_total_chance, &reg.rzs_map) {
            None => false,
            Some(i) => {
                pick_spot(reg, rand, zone, i);
                true
            }
        }
    } else {
        false
    }
}

/// The spot `doRandomStory` draws for the picked story: x then y, each `Rand.Next(min, max + 1)`.
fn pick_spot<R: JavaRandom>(
    reg: &RandomizedWorldRegistry,
    rand: &mut RandAbstract<R>,
    zone: &mut Zone,
    story: usize,
) {
    let z = zone_fields(reg, story);
    let min_x = zone.x;
    let min_y = zone.y;
    let max_x = zone
        .x
        .wrapping_add(zone.w)
        .wrapping_sub(z.min_zone_width / 2);
    let max_y = zone
        .y
        .wrapping_add(zone.h)
        .wrapping_sub(z.min_zone_height / 2);
    zone.picked_x_for_zone_story = rand.next_range(min_x, max_x.wrapping_add(1));
    zone.picked_y_for_zone_story = rand.next_range(min_y, max_y.wrapping_add(1));
    zone.picked_rz_story = Some(story);
}

/// zombie.randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase.checkCanSpawnStory: every chunk under the
/// picked story's area (its size plus 2 squares each side) is loaded.
fn check_can_spawn_story(
    reg: &RandomizedWorldRegistry,
    world: &mut impl ZoneStoryWorld,
    zone: &Zone,
    picked: usize,
) -> bool {
    let z = zone_fields(reg, picked);
    let min_x = zone.picked_x_for_zone_story - z.min_zone_width / 2 - 2;
    let min_y = zone.picked_y_for_zone_story - z.min_zone_height / 2 - 2;
    let max_x = zone.picked_x_for_zone_story + z.min_zone_width / 2 + 2;
    let max_y = zone.picked_y_for_zone_story + z.min_zone_height / 2 + 2;
    let chunk_min_x = min_x / 8;
    let chunk_min_y = min_y / 8;
    let chunk_max_x = max_x / 8;
    let chunk_max_y = max_y / 8;
    for cy in chunk_min_y..=chunk_max_y {
        for cx in chunk_min_x..=chunk_max_x {
            if !world.chunk_loaded(cx, cy) {
                return false;
            }
        }
    }
    true
}
