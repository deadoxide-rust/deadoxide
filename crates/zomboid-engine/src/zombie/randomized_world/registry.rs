//! The story objects the world holds (zombie.iso.IsoWorld's randomizedBuildingList, randomizedZoneList,
//! randomizedVehicleStoryList, rbBasic and randomizedWorldBase) and the static state of the story bases
//! (RandomizedBuildingBase.totalChance / rbMap, RBBasic.uniqueRDSSpawned), as one value the world owns.
//!
//! The original's chance maps are `HashMap<story, Integer>` keyed by story objects that do not override hashCode, so
//! their iteration order (which `getRandomStory` walks) is the identity-hash order of one JVM run. PLACEHOLDER: the
//! port keeps them in insertion order (the list order). The weights, the totals and the draws are the original's; only
//! which story a given draw lands on can differ from one particular Java run (see docs/COMPATIBILITY.md).
use super::constructors::construct;
use super::story::RandomizedStory;
use crate::zombie::sandbox_options::SandboxOptions;

/// zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase.maximumRoomCount
pub const MAXIMUM_ROOM_COUNT: i32 = 500;
/// zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase.KBBuildingX / KBBuildingY
pub const KB_BUILDING_X: i32 = 10744;
pub const KB_BUILDING_Y: i32 = 9409;
/// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.baseChance
pub const RVS_BASE_CHANCE: i32 = 25;
/// zombie.randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase.baseChance / zoneStory
pub const RZS_BASE_CHANCE: i32 = 15;
pub const ZONE_STORY: &str = "ZoneStory";

/// Which of IsoWorld's three story lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoryList {
    Building,
    Vehicle,
    Zone,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RandomizedWorldRegistry {
    /// IsoWorld.randomizedBuildingList
    pub randomized_building_list: Vec<RandomizedStory>,
    /// IsoWorld.randomizedZoneList
    pub randomized_zone_list: Vec<RandomizedStory>,
    /// IsoWorld.randomizedVehicleStoryList
    pub randomized_vehicle_story_list: Vec<RandomizedStory>,
    /// IsoWorld.rbBasic (`new RBBasic()`, a field initializer)
    pub rb_basic: RandomizedStory,
    /// IsoWorld.randomizedWorldBase (`new RandomizedWorldBase()`, a field initializer)
    pub randomized_world_base: RandomizedStory,
    /// RandomizedBuildingBase.totalChance (static, never reset)
    pub rb_total_chance: i32,
    /// RandomizedBuildingBase.rbMap: (index into randomized_building_list, weight), insertion order (PLACEHOLDER order)
    pub rb_map: Vec<(usize, i32)>,
    /// RandomizedZoneStoryBase.totalChance (static)
    pub rzs_total_chance: i32,
    /// RandomizedZoneStoryBase.rzsMap: (index into randomized_zone_list, weight), insertion order (PLACEHOLDER order)
    pub rzs_map: Vec<(usize, i32)>,
    /// RBBasic.uniqueRDSSpawned (static)
    pub unique_rds_spawned: Vec<String>,
}

impl Default for RandomizedWorldRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl RandomizedWorldRegistry {
    /// zombie.iso.IsoWorld's field initializers for the stories: empty lists, `rbBasic = new RBBasic()`,
    /// `randomizedWorldBase = new RandomizedWorldBase()`; the static maps empty and totals 0.
    pub fn new() -> Self {
        RandomizedWorldRegistry {
            randomized_building_list: Vec::new(),
            randomized_zone_list: Vec::new(),
            randomized_vehicle_story_list: Vec::new(),
            rb_basic: construct("RBBasic").unwrap_or_else(|| unreachable!("RBBasic is generated")),
            randomized_world_base: construct("RandomizedWorldBase")
                .unwrap_or_else(|| unreachable!("RandomizedWorldBase is generated")),
            rb_total_chance: 0,
            rb_map: Vec::new(),
            rzs_total_chance: 0,
            rzs_map: Vec::new(),
            unique_rds_spawned: Vec::new(),
        }
    }

    /// `this.<list>.add(new <class>())` of zombie.iso.IsoWorld.init. Err for a class that is not a story class.
    pub fn add(&mut self, list: StoryList, simple_name: &str) -> Result<(), String> {
        let story = construct(simple_name)
            .ok_or_else(|| format!("not ported: randomizedWorld class {simple_name}"))?;
        match list {
            StoryList::Building => self.randomized_building_list.push(story),
            StoryList::Vehicle => self.randomized_vehicle_story_list.push(story),
            StoryList::Zone => self.randomized_zone_list.push(story),
        }
        Ok(())
    }

    /// zombie.iso.IsoWorld.getRandomizedZoneStoryByName: the first whose name equals `name` ignoring case.
    pub fn get_randomized_zone_story_by_name(&self, name: &str) -> Option<usize> {
        by_name(&self.randomized_zone_list, name)
    }

    /// zombie.iso.IsoWorld.getRandomizedVehicleStoryByName
    pub fn get_randomized_vehicle_story_by_name(&self, name: &str) -> Option<usize> {
        by_name(&self.randomized_vehicle_story_list, name)
    }

    /// zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase.initAllRBMapChance: adds every building
    /// story's `getChance()` to the static total (which it never resets) and puts it in rbMap (a key already there
    /// keeps its place and takes the new weight). `getChance()` is `getChance(null)`: the looted chance of no square.
    pub fn init_all_rb_map_chance(
        &mut self,
        sandbox: &SandboxOptions,
        world_age_days_since_begin: f64,
    ) {
        let rat = sandbox.get_current_rat_index(world_age_days_since_begin);
        let looted = sandbox.get_current_looted_chance(world_age_days_since_begin);
        for i in 0..self.randomized_building_list.len() {
            let chance = self.randomized_building_list[i].get_chance(rat, looted);
            self.rb_total_chance = self.rb_total_chance.wrapping_add(chance);
            put(&mut self.rb_map, i, chance);
        }
    }
}

fn by_name(list: &[RandomizedStory], name: &str) -> Option<usize> {
    list.iter().position(|s| {
        s.get_name()
            .is_some_and(|n| crate::java::equals_ignore_case(n, name))
    })
}

/// `HashMap.put` on a chance map kept in insertion order.
pub(super) fn put(map: &mut Vec<(usize, i32)>, key: usize, value: i32) {
    if let Some(e) = map.iter_mut().find(|e| e.0 == key) {
        e.1 = value;
    } else {
        map.push((key, value));
    }
}

/// The `getRandomStory` of RandomizedBuildingBase, RandomizedZoneStoryBase and RandomizedVehicleStoryBase: one draw
/// `Rand.Next(totalChance)`, then the first key of the map (in its iteration order) whose running sum of weights
/// passes the draw.
pub fn get_random_story<R: crate::java::JavaRandom>(
    rand: &mut crate::zombie::core::random::rand_abstract::RandAbstract<R>,
    total_chance: i32,
    map: &[(usize, i32)],
) -> Option<usize> {
    let choice = rand.next(total_chance);
    let mut sub_total = 0i32;
    for &(key, weight) in map {
        sub_total = sub_total.wrapping_add(weight);
        if choice < sub_total {
            return Some(key);
        }
    }
    None
}
