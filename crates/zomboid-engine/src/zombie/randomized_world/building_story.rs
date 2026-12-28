//! zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase's selection: which building story a building gets
//! when its chunks have streamed in (`ChunkLoaded`, which IsoChunk.randomizeBuildingsEtc calls for every building
//! around a loaded chunk), every story class's `isValid` (RB* and the dead survivor RDS* classes), and RBBasic's dead
//! survivor pick (`initRDSMap` / `addRandomDeadSurvivorStory`).
//!
//! The stories' bodies (`randomizeBuilding`, `randomizeDeadSurvivor`: what a story places in the building) are the
//! world's (`BuildingStoryWorld::randomize_building` / `randomize_dead_survivor`). RBBasic.randomizeBuilding, whose end
//! rolls the dead survivor story, is one of those bodies: its square loop is NOT PORTED, so `add_random_dead_survivor_story`
//! is reached only by a caller that runs that body (the oracle calls it directly, as the original's private method).
// The if / else-if chains are the Java's, branch for branch (several return the same value).
#![allow(clippy::if_same_then_else)]
use super::registry::{
    get_random_story, put, RandomizedWorldRegistry, KB_BUILDING_X, KB_BUILDING_Y,
    MAXIMUM_ROOM_COUNT,
};
use super::story::{JavaValue, RandomizedStory};
use crate::java::JavaRandom;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::building_def::BuildingDef;
use crate::zombie::iso::iso_meta_grid::{BuildingRef, IsoMetaGrid, RoomRef};
use crate::zombie::sandbox_options::SandboxOptions;

/// What the building story selection reads from the world, and the story bodies it runs.
pub trait BuildingStoryWorld {
    /// `GameClient.client`
    fn is_client(&self) -> bool;
    /// `GameServer.server`
    fn is_server(&self) -> bool;
    /// For each player the original looks at (`GameServer.Players` on a server, `IsoPlayer.getInstance()` otherwise),
    /// `player.getSquare().getBuilding().def`: `None` when the player has no square or the square no building.
    fn player_buildings(&self) -> Vec<Option<BuildingRef>>;
    /// zombie.core.stash.StashSystem.isStashBuilding
    fn is_stash_building(&self, def: &BuildingDef) -> bool;
    /// zombie.iso.SpawnPoints.isSpawnBuilding
    fn is_spawn_building(&self, def: BuildingRef) -> bool;
    /// `IsoWorld.instance.currentCell.getGridSquare(x, y, z)` (`IsoCell.getInstance()` for RBTrashed) is not null.
    fn square_exists(&self, x: i32, y: i32, z: i32) -> bool;
    /// zombie.inventory.ItemPickerJava.getSquareZombiesType of the (existing) square at x, y, z.
    fn square_zombies_type(&self, x: i32, y: i32, z: i32) -> Option<String>;
    /// zombie.iso.IsoGridSquare.isRural of the (existing) square at x, y, z.
    fn square_is_rural(&self, x: i32, y: i32, z: i32) -> bool;
    /// zombie.iso.IsoWorld.getZombiesEnabled
    fn zombies_enabled(&self) -> bool;
    /// `Core.getInstance().isTutorial()`
    fn is_tutorial(&self) -> bool;
    /// The chunk at wx, wy (`ServerMap.instance.getChunk` on a server, else `IsoWorld.instance.currentCell.getChunk`):
    /// `None` when there is none, else its `isNewChunk()`.
    fn chunk_is_new(&self, wx: i32, wy: i32) -> Option<bool>;
    /// zombie.iso.RoomDef.isShop: `ItemPickerJava.rooms` has a distribution for the room's name and it is a shop.
    fn room_is_shop(&self, name: &str) -> bool;
    /// `GameTime.getInstance().getWorldAgeDaysSinceBegin()`
    fn world_age_days_since_begin(&self) -> f64;
    /// `DebugLog.log(line)`
    fn debug_log(&mut self, line: &str);
    /// `story.randomizeBuilding(def)`: the body (NOT PORTED here).
    fn randomize_building(
        &mut self,
        meta: &mut IsoMetaGrid,
        story: &RandomizedStory,
        def: BuildingRef,
    ) -> Result<(), String>;
    /// `story.randomizeDeadSurvivor(def)`: the body (NOT PORTED here).
    fn randomize_dead_survivor(
        &mut self,
        meta: &mut IsoMetaGrid,
        story: &RandomizedStory,
        def: BuildingRef,
    ) -> Result<(), String>;
}

/// zombie.iso.BuildingDef.getRoom(String): the first room whose name equals `name` ignoring case.
pub fn get_room(meta: &IsoMetaGrid, def: &BuildingDef, name: &str) -> Option<RoomRef> {
    def.rooms
        .iter()
        .copied()
        .find(|r| crate::java::equals_ignore_case(&meta.room(*r).name, name))
}

/// zombie.iso.BuildingDef.isAllExplored: every room explored (true for a building without rooms).
pub fn is_all_explored(meta: &IsoMetaGrid, def: &BuildingDef) -> bool {
    def.rooms.iter().all(|r| meta.room(*r).explored)
}

/// zombie.iso.BuildingDef.isShop: one of its rooms is a shop (zombie.iso.RoomDef.isShop).
pub fn is_shop(meta: &IsoMetaGrid, world: &impl BuildingStoryWorld, def: &BuildingDef) -> bool {
    def.rooms
        .iter()
        .any(|r| world.room_is_shop(&meta.room(*r).name))
}

/// zombie.iso.BuildingDef.isRural: the square at the building's corner exists and is rural.
pub fn is_rural(world: &impl BuildingStoryWorld, def: &BuildingDef) -> bool {
    world.square_exists(def.x, def.y, 0) && world.square_is_rural(def.x, def.y, 0)
}

/// zombie.iso.BuildingDef.isFullyStreamedIn: every chunk the building overlaps is loaded.
pub fn is_fully_streamed_in(world: &impl BuildingStoryWorld, def: &BuildingDef) -> bool {
    def.overlapped_chunks.chunks(2).all(|c| {
        world
            .chunk_is_new(i32::from(c[0]), i32::from(c[1]))
            .is_some()
    })
}

/// zombie.iso.BuildingDef.isAnyChunkNewlyLoaded: walks the overlapped chunks in order; false at the first one not
/// loaded, true at the first new one.
pub fn is_any_chunk_newly_loaded(world: &impl BuildingStoryWorld, def: &BuildingDef) -> bool {
    for c in def.overlapped_chunks.chunks(2) {
        match world.chunk_is_new(i32::from(c[0]), i32::from(c[1])) {
            None => return false,
            Some(true) => return true,
            Some(false) => {}
        }
    }
    false
}

/// The player loop every `isValid` repeats: some player stands in the building.
fn player_in(world: &impl BuildingStoryWorld, b: BuildingRef) -> bool {
    world.player_buildings().contains(&Some(b))
}

/// The classes of zombie.randomizedWorld.randomizedBuilding / randomizedDeadSurvivor that declare `isValid`.
const IS_VALID_OVERRIDES: &[&str] = &[
    "RandomizedBuildingBase",
    "RBBar",
    "RBBarn",
    "RBBurnt",
    "RBBurntCorpse",
    "RBBurntFireman",
    "RBCafe",
    "RBClinic",
    "RBDorm",
    "RBGunstoreSiege",
    "RBHairSalon",
    "RBHeatBreakAfternoon",
    "RBJackieJaye",
    "RBJoanHartford",
    "RBJudge",
    "RBKateAndBaldspot",
    "RBLooted",
    "RBMayorWestPoint",
    "RBNolans",
    "RBOffice",
    "RBOther",
    "RBPileOCrepe",
    "RBPizzaWhirled",
    "RBPoliceSiege",
    "RBReverend",
    "RBSWATStation",
    "RBSafehouse",
    "RBSchool",
    "RBShopLooted",
    "RBSpiffo",
    "RBStripclub",
    "RBTrashed",
    "RBTwiggy",
    "RBWoodcraft",
    "RandomizedDeadSurvivorBase",
    "RDSBandPractice",
    "RDSBanditRaid",
    "RDSFootballNight",
    "RDSGrouchos",
    "RDSHenDo",
    "RDSHouseParty",
    "RDSPokerNight",
    "RDSRPGNight",
    "RDSRatInfested",
    "RDSRatKing",
    "RDSRatWar",
    "RDSResourceGarage",
    "RDSStagDo",
    "RDSZombiesEating",
];

/// The world, the sandbox and the RNG an `isValid` reads.
pub struct BuildingStoryCtx<'a, W, R: JavaRandom> {
    pub meta: &'a mut IsoMetaGrid,
    pub world: &'a mut W,
    pub sandbox: &'a SandboxOptions,
    pub rand: &'a mut RandAbstract<R>,
}

impl<W: BuildingStoryWorld, R: JavaRandom> BuildingStoryCtx<'_, W, R> {
    fn looted(&self) -> i32 {
        self.sandbox
            .get_current_looted_chance(self.world.world_age_days_since_begin())
    }
    fn max_looted_rooms(&self) -> i32 {
        self.sandbox
            .get_int("MaximumLootedBuildingRooms")
            .unwrap_or(50)
    }
    /// `getChance()` / `getChance(sq)` of a building story (the square only matters through the looted chance, which
    /// the port computes without one: see SandboxOptions::get_current_looted_chance).
    fn chance(&self, story: &RandomizedStory) -> i32 {
        let days = self.world.world_age_days_since_begin();
        story.get_chance(
            self.sandbox.get_current_rat_index(days),
            self.sandbox.get_current_looted_chance(days),
        )
    }
}

/// `story.isValid(def, force)` of a building or dead survivor story: the override of the story's own class, or of
/// the nearest ancestor that declares one. Writes `debugLine` as the original does.
pub fn is_valid<W: BuildingStoryWorld, R: JavaRandom>(
    ctx: &mut BuildingStoryCtx<'_, W, R>,
    story: &mut RandomizedStory,
    def: BuildingRef,
    force: bool,
) -> bool {
    let start = story.chain.len();
    is_valid_from(ctx, story, start, def, force)
}

/// `isValid` as declared by the nearest class of `story.chain[..end]` that declares it (`super.isValid` passes the
/// declaring class's index).
fn is_valid_from<W: BuildingStoryWorld, R: JavaRandom>(
    ctx: &mut BuildingStoryCtx<'_, W, R>,
    story: &mut RandomizedStory,
    end: usize,
    def: BuildingRef,
    force: bool,
) -> bool {
    let Some(at) = story.chain[..end]
        .iter()
        .rposition(|c| IS_VALID_OVERRIDES.contains(c))
    else {
        // RandomizedWorldBase declares none: a building story always reaches RandomizedBuildingBase
        return false;
    };
    let class = story.chain[at];
    let d = ctx.meta.building(def).clone();
    let room = |ctx: &BuildingStoryCtx<'_, W, R>, n: &str| get_room(ctx.meta, &d, n).is_some();
    let rooms = d.rooms.len();
    let stash = ctx.world.is_stash_building(&d);
    let spawn = ctx.world.is_spawn_building(def);
    let explored = is_all_explored(ctx.meta, &d);
    let dl = &mut story.base.debug_line;
    match class {
        // zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase.isValid
        "RandomizedBuildingBase" => {
            dl.clear();
            if ctx.world.is_client() {
                return false;
            } else if stash {
                *dl = "Stash buildings are invalid".into();
                return false;
            } else if explored && !force {
                return false;
            }
            if !force && player_in(ctx.world, def) {
                return false;
            }
            let (mut bedroom, mut kitchen, mut bathroom) = (false, false, false);
            for r in &d.rooms {
                let n = ctx.meta.room(*r).name.as_str();
                if n == "bedroom" {
                    bedroom = true;
                }
                if n == "kitchen" || n == "livingroom" {
                    kitchen = true;
                }
                if n == "bathroom" {
                    bathroom = true;
                }
            }
            if !bedroom {
                dl.push_str("no bedroom ");
            }
            if !bathroom {
                dl.push_str("no bathroom ");
            }
            if !kitchen {
                dl.push_str("no living room or kitchen ");
            }
            bedroom && bathroom && kitchen
        }
        // RBBar.isValid
        "RBBar" => room(ctx, "bar") && !room(ctx, "stripclub") || force,
        // RBBarn.isValid
        "RBBarn" => room(ctx, "barn") || room(ctx, "stables") || room(ctx, "farmstorage"),
        // RBBurnt / RBBurntCorpse / RBBurntFireman / RBSafehouse / RBOther.isValid (RBOther: at most 10 rooms)
        "RBBurnt" | "RBBurntCorpse" | "RBBurntFireman" | "RBOther" | "RBSafehouse" => {
            if !is_valid_from(ctx, story, at, def, force) {
                return false;
            }
            let max = if class == "RBOther" { 10 } else { 20 };
            let dl = &mut story.base.debug_line;
            if rooms > max {
                false
            } else if spawn {
                *dl = "Spawn houses are invalid".into();
                false
            } else if stash {
                *dl = "Stash buildings are invalid".into();
                false
            } else if class != "RBSafehouse" {
                true
            } else if !room(ctx, "derelict") && !room(ctx, "empty") {
                true
            } else {
                *dl = "Buildings with derelict or empty rooms as invalid".into();
                false
            }
        }
        // RBCafe.isValid
        "RBCafe" => room(ctx, "cafe") || force,
        // RBClinic.isValid
        "RBClinic" => room(ctx, "medical") || room(ctx, "clinic") || force,
        // RBDorm.isValid
        "RBDorm" => {
            if !ctx.world.square_exists(d.x, d.y, 0) {
                false
            } else {
                room(ctx, "livingroom")
                    && ctx.world.square_zombies_type(d.x, d.y, 0).as_deref() == Some("University")
            }
        }
        // RBGunstoreSiege.isValid / RBPoliceSiege.isValid
        "RBGunstoreSiege" | "RBPoliceSiege" => {
            if spawn {
                *dl = "Spawn houses are invalid".into();
                false
            } else if class == "RBGunstoreSiege" {
                rooms <= 20 && room(ctx, "gunstore")
            } else {
                rooms <= 30 && room(ctx, "policestorage")
            }
        }
        // RBHairSalon.isValid
        "RBHairSalon" => room(ctx, "aesthetic") || force,
        // RBHeatBreakAfternoon.isValid
        "RBHeatBreakAfternoon" => {
            if spawn {
                *dl = "Spawn houses are invalid".into();
                false
            } else {
                room(ctx, "bank")
            }
        }
        "RBJackieJaye" => room(ctx, "jackiejayestudio"),
        "RBJoanHartford" => room(ctx, "joanstudio"),
        "RBJudge" => room(ctx, "judgematthassset"),
        // RBKateAndBaldspot.isValid
        "RBKateAndBaldspot" => {
            dl.clear();
            if d.x == KB_BUILDING_X && d.y == KB_BUILDING_Y {
                true
            } else {
                *dl = "Need to be the K&B house".into();
                false
            }
        }
        // RBLooted.isValid
        "RBLooted" => {
            if !is_valid_from(ctx, story, at, def, force) {
                return false;
            }
            let dl = &mut story.base.debug_line;
            if spawn {
                *dl = "Spawn houses are invalid".into();
                false
            } else if stash {
                *dl = "Stash buildings are invalid".into();
                false
            } else if ctx.looted() < 1 && !force {
                false
            } else {
                let max = ctx.max_looted_rooms();
                if rooms as i64 > i64::from(max) {
                    *dl = format!("Building is too large, maximum {max} rooms");
                    false
                } else {
                    true
                }
            }
        }
        "RBMayorWestPoint" => room(ctx, "mayorwestpointoffice"),
        "RBNolans" => room(ctx, "nolansoffice"),
        "RBOffice" => room(ctx, "office") || room(ctx, "cardealershipoffice") || force,
        "RBPileOCrepe" => room(ctx, "pileocrepe") || room(ctx, "kitchen_crepe") || force,
        "RBPizzaWhirled" => room(ctx, "pizzawhirled") || room(ctx, "italianrestaurant") || force,
        "RBReverend" => room(ctx, "church"),
        "RBSWATStation" => room(ctx, "policeswat"),
        "RBSchool" => room(ctx, "classroom") || force,
        // RBShopLooted.isValid
        "RBShopLooted" => {
            dl.clear();
            if spawn {
                *dl = "Spawn houses are invalid".into();
                return false;
            } else if stash {
                *dl = "Stash buildings are invalid".into();
                return false;
            } else if rooms < 2 {
                dl.push_str("Not enough rooms");
                return false;
            } else if ctx.world.is_client() {
                return false;
            }
            let days = ctx.world.world_age_days_since_begin();
            if !story.is_time_valid(force, days) {
                return false;
            } else if explored && !force {
                return false;
            }
            if !force {
                let chance = ctx.chance(story);
                if ctx.rand.next(100) > chance {
                    return false;
                }
                if player_in(ctx.world, def) {
                    return false;
                }
            }
            if is_shop(ctx.meta, ctx.world, &d) {
                return true;
            }
            let list: Vec<String> = match story.extra("buildingList") {
                Some(JavaValue::List(l)) => l
                    .iter()
                    .filter_map(|v| match v {
                        JavaValue::Str(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            for r in &d.rooms {
                if list.iter().any(|n| *n == ctx.meta.room(*r).name) {
                    return true;
                }
            }
            let dl = &mut story.base.debug_line;
            if ctx.looted() < 1 && !force {
                false
            } else if rooms as i64 > i64::from(ctx.max_looted_rooms()) {
                *dl = format!(
                    "Building is too large, maximum {} rooms",
                    ctx.max_looted_rooms()
                );
                false
            } else {
                dl.push_str("Not a shop");
                false
            }
        }
        "RBSpiffo" => room(ctx, "spiffo_dining") || room(ctx, "burgerkitchen") || force,
        "RBStripclub" => room(ctx, "stripclub"),
        // RBTrashed.isValid
        "RBTrashed" => {
            dl.clear();
            if ctx.world.is_client() {
                return false;
            } else if stash {
                *dl = "Stash buildings are invalid".into();
                return false;
            } else if spawn {
                *dl = "Spawn houses are invalid".into();
                return false;
            } else if explored && !force {
                return false;
            }
            if !force {
                let chance = ctx.chance(story);
                if ctx.rand.next(100) > chance {
                    return false;
                }
                if player_in(ctx.world, def) {
                    return false;
                }
            }
            let dl = &mut story.base.debug_line;
            if ctx.looted() < 1 && !force {
                false
            } else {
                let max = ctx.max_looted_rooms();
                if rooms as i64 > i64::from(max) {
                    *dl = format!("Building is too large, maximum {max} rooms");
                    false
                } else {
                    true
                }
            }
        }
        "RBTwiggy" => room(ctx, "barcountertwiggy"),
        "RBWoodcraft" => room(ctx, "woodcraftset"),
        // zombie.randomizedWorld.randomizedDeadSurvivor.RandomizedDeadSurvivorBase.isValid
        "RandomizedDeadSurvivorBase" => {
            if !force && player_in(ctx.world, def) {
                return false;
            }
            if spawn {
                *dl = "Spawn houses are invalid".into();
            }
            if stash {
                *dl = "Stash buildings are invalid".into();
                false
            } else {
                !spawn
            }
        }
        // RDSBandPractice / RDSResourceGarage.isValid: a shed or garage of at least 9 squares
        "RDSBandPractice" | "RDSResourceGarage" => {
            dl.clear();
            if ctx.world.is_client() {
                return false;
            } else if explored && !force {
                return false;
            } else if class == "RDSResourceGarage" && !is_rural(ctx.world, &d) {
                *dl = "Needs to be rural".into();
                return false;
            } else if spawn {
                *dl = "Spawn houses are invalid".into();
                return false;
            } else if stash {
                *dl = "Stash buildings are invalid".into();
                return false;
            }
            if !force && player_in(ctx.world, def) {
                return false;
            }
            let mut garage = false;
            for r in &d.rooms {
                let rd = ctx.meta.room(*r);
                let n = rd.name.as_str();
                let kind = n == "garagestorage"
                    || n == "shed"
                    || n == "garage"
                    || (class == "RDSResourceGarage" && n == "farmstorage");
                if kind && rd.area >= 9 {
                    garage = true;
                    break;
                }
            }
            if !garage {
                story.base.debug_line = "No shed/garage or is too small".into();
            }
            garage
        }
        // RDSBanditRaid / RDSRatKing / RDSRatWar.isValid: a kitchen or a bedroom, at most 100 rooms
        "RDSBanditRaid" | "RDSRatKing" | "RDSRatWar" => {
            dl.clear();
            if ctx.world.is_client() {
                return false;
            } else if class == "RDSRatKing" && !force && !ctx.rand.next_bool(100) {
                return false;
            } else if spawn {
                *dl = "Spawn houses are invalid".into();
                return false;
            } else if stash {
                *dl = "Stash buildings are invalid".into();
                return false;
            } else if explored && !force {
                return false;
            } else if !room(ctx, "kitchen") && !room(ctx, "bedroom") {
                return false;
            }
            if !force && player_in(ctx.world, def) {
                return false;
            }
            if rooms > 100 {
                story.base.debug_line = "Building is too large".into();
                false
            } else {
                true
            }
        }
        // RDSFootballNight / RDSGrouchos / RDSHenDo / RDSHouseParty / RDSRPGNight / RDSStagDo (a living room) and
        // RDSPokerNight (a kitchen).isValid
        "RDSFootballNight" | "RDSGrouchos" | "RDSHenDo" | "RDSHouseParty" | "RDSPokerNight"
        | "RDSRPGNight" | "RDSStagDo" => {
            dl.clear();
            if ctx.world.is_client() {
                return false;
            } else if explored && !force {
                return false;
            } else if spawn {
                *dl = "Spawn houses are invalid".into();
                return false;
            } else if stash {
                *dl = "Stash buildings are invalid".into();
                return false;
            }
            if !force && player_in(ctx.world, def) {
                return false;
            }
            let (want, missing) = if class == "RDSPokerNight" {
                ("kitchen", "No kitchen")
            } else {
                ("livingroom", "No living room")
            };
            if room(ctx, want) {
                true
            } else {
                story.base.debug_line = missing.into();
                false
            }
        }
        // RDSRatInfested.isValid
        "RDSRatInfested" => {
            dl.clear();
            if ctx.world.is_client() {
                return false;
            } else if spawn {
                *dl = "Spawn houses are invalid".into();
                return false;
            } else if stash {
                *dl = "Stash buildings are invalid".into();
                return false;
            } else if explored && !force {
                return false;
            }
            if !force && player_in(ctx.world, def) {
                return false;
            }
            if rooms > 100 {
                story.base.debug_line = "Building is too large".into();
            }
            true
        }
        // RDSZombiesEating.isValid
        "RDSZombiesEating" => {
            ctx.world.zombies_enabled() && is_valid_from(ctx, story, at, def, force)
        }
        _ => unreachable!("IS_VALID_OVERRIDES lists {class}"),
    }
}

/// Which story object a building story body runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildingStoryRef {
    /// IsoWorld.randomizedBuildingList[i]
    List(usize),
    /// IsoWorld.rbBasic
    Basic,
}

fn story_mut(reg: &mut RandomizedWorldRegistry, r: BuildingStoryRef) -> &mut RandomizedStory {
    match r {
        BuildingStoryRef::List(i) => &mut reg.randomized_building_list[i],
        BuildingStoryRef::Basic => &mut reg.rb_basic,
    }
}

/// zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase.ChunkLoaded: the first time every chunk of a
/// building with no explored room is loaded (and one of them is new), the stories that always run, the K&B house,
/// then either RBBasic or (with the sandbox's survivor house chance) a story from rbMap.
/// `building` is an index into `IsoMetaGrid::iso_buildings`.
pub fn chunk_loaded<W: BuildingStoryWorld, R: JavaRandom>(
    reg: &mut RandomizedWorldRegistry,
    ctx: &mut BuildingStoryCtx<'_, W, R>,
    building: usize,
) -> Result<(), String> {
    let b = ctx.meta.iso_buildings[building].clone();
    let def = b.def;
    {
        let d = ctx.meta.building(def);
        if ctx.world.is_client() || d.seen || !is_fully_streamed_in(ctx.world, d) {
            return Ok(());
        }
    }
    let room_count = b.rooms.len();
    let too_many_rooms = room_count as i64 > i64::from(MAXIMUM_ROOM_COUNT);
    if ctx.world.is_server() && ctx.world.player_buildings().is_empty() {
        return Ok(());
    }
    for r in &b.rooms {
        let rd = ctx.meta.iso_rooms[*r].def;
        if ctx.meta.room(rd).explored {
            return Ok(());
        }
    }
    ctx.meta.building_defs[def.0 as usize].seen = true;
    if !is_any_chunk_newly_loaded(ctx.world, ctx.meta.building(def)) {
        return Ok(());
    }
    let mut forced_story = Vec::new();
    if !too_many_rooms {
        for ix in 0..reg.randomized_building_list.len() {
            let mut t = reg.randomized_building_list[ix].clone();
            let really = t.base.really_always_force;
            let r = if really && is_valid(ctx, &mut t, def, false) {
                reg.randomized_building_list[ix] = t;
                let s = reg.randomized_building_list[ix].clone();
                ctx.world.randomize_building(ctx.meta, &s, def)?;
                continue;
            } else {
                // `testTable.reallyAlwaysForce && isValid` failed: the else-if calls isValid again only for an always-do story
                t.is_always_do() && is_valid(ctx, &mut t, def, false)
            };
            reg.randomized_building_list[ix] = t;
            if r {
                forced_story.push(ix);
            }
        }
    }
    if too_many_rooms {
        let d = ctx.meta.building(def);
        let line = format!(
            "Building is too large for a  Building Story with {room_count} rooms  at {}, {} and is rejected.",
            d.x, d.y
        );
        ctx.world.debug_log(&line);
        return Ok(());
    }
    {
        let d = ctx.meta.building(def);
        if d.x == KB_BUILDING_X && d.y == KB_BUILDING_Y && ctx.rand.next(100) < 31 {
            let rb = super::constructors::construct("RBKateAndBaldspot")
                .ok_or_else(|| "RBKateAndBaldspot is generated".to_string())?;
            ctx.world.randomize_building(ctx.meta, &rb, def)?;
            return Ok(());
        }
    }
    for ix in forced_story {
        let s = reg.randomized_building_list[ix].clone();
        ctx.world.randomize_building(ctx.meta, &s, def)?;
    }
    if ctx.world.is_spawn_building(def) {
        return Ok(());
    }
    let mut rb = BuildingStoryRef::Basic;
    if ctx.world.is_tutorial() {
        return Ok(());
    }
    let mut chance = 10;
    let shc = ctx.sandbox.get_int("SurvivorHouseChance").unwrap_or(3);
    match shc {
        1 => return Ok(()),
        // case 2 falls through to case 3 / default
        2 => chance -= 5,
        4 => chance += 5,
        5 => chance += 10,
        6 => chance += 20,
        _ => {}
    }
    if shc == 7 || ctx.rand.next(100) <= chance {
        if reg.rb_total_chance == 0 {
            let days = ctx.world.world_age_days_since_begin();
            reg.init_all_rb_map_chance(ctx.sandbox, days);
        }
        match get_random_story(ctx.rand, reg.rb_total_chance, &reg.rb_map) {
            Some(i) => rb = BuildingStoryRef::List(i),
            None => return Ok(()),
        }
    }
    let mut s = story_mut(reg, rb).clone();
    let valid = is_valid(ctx, &mut s, def, false);
    let days = ctx.world.world_age_days_since_begin();
    *story_mut(reg, rb) = s;
    if valid && story_mut(reg, rb).is_time_valid(false, days) {
        let s = story_mut(reg, rb).clone();
        ctx.world.randomize_building(ctx.meta, &s, def)?;
    }
    Ok(())
}

/// RBBasic's dead survivor pick: `totalChanceRds` and `rdsMap` (index into RBBasic's deadSurvivorsStory, weight) in
/// insertion order (PLACEHOLDER order, as rbMap's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RdsMap {
    pub total_chance_rds: i32,
    pub map: Vec<(usize, i32)>,
}

/// RBBasic.deadSurvivorsStory of IsoWorld.rbBasic, as mutable story objects.
fn dead_survivors_mut(reg: &mut RandomizedWorldRegistry) -> Option<&mut Vec<JavaValue>> {
    reg.rb_basic
        .extra
        .iter_mut()
        .rev()
        .find(|e| e.1 == "deadSurvivorsStory")
        .and_then(|e| match &mut e.2 {
            JavaValue::List(l) => Some(l),
            _ => None,
        })
}

/// zombie.randomizedWorld.randomizedBuilding.RBBasic.initRDSMap: every dead survivor story that is valid, in its time
/// window, not a unique one already spawned and (when the sandbox has no rats) not a rat story, weighed by its chance.
pub fn init_rds_map<W: BuildingStoryWorld, R: JavaRandom>(
    reg: &mut RandomizedWorldRegistry,
    ctx: &mut BuildingStoryCtx<'_, W, R>,
    rds: &mut RdsMap,
    def: BuildingRef,
) {
    rds.total_chance_rds = 0;
    rds.map.clear();
    let unique = reg.unique_rds_spawned.clone();
    let no_rats = ctx.sandbox.get_int("MaximumRatIndex").unwrap_or(25) <= 0;
    let days = ctx.world.world_age_days_since_begin();
    let Some(list) = dead_survivors_mut(reg) else {
        return;
    };
    for (i, v) in list.iter_mut().enumerate() {
        let JavaValue::Story(story) = v else {
            continue;
        };
        if is_valid(ctx, story, def, false)
            && story.is_time_valid(false, days)
            && (!story.base.unique || !unique.iter().any(|n| Some(n.as_str()) == story.get_name()))
            && (!no_rats || !story.base.is_rat)
        {
            let chance = ctx.chance(story);
            rds.total_chance_rds = rds.total_chance_rds.wrapping_add(chance);
            put(&mut rds.map, i, chance);
        }
    }
}

/// zombie.randomizedWorld.randomizedBuilding.RBBasic.addRandomDeadSurvivorStory: initRDSMap, one draw, the story the
/// draw lands on runs (`randomizeDeadSurvivor`) and a unique one is remembered. Returns the picked story's index.
pub fn add_random_dead_survivor_story<W: BuildingStoryWorld, R: JavaRandom>(
    reg: &mut RandomizedWorldRegistry,
    ctx: &mut BuildingStoryCtx<'_, W, R>,
    rds: &mut RdsMap,
    def: BuildingRef,
) -> Result<Option<usize>, String> {
    init_rds_map(reg, ctx, rds, def);
    let Some(i) = get_random_story(ctx.rand, rds.total_chance_rds, &rds.map) else {
        return Ok(None);
    };
    let story = match dead_survivors_mut(reg).and_then(|l| l.get(i)) {
        Some(JavaValue::Story(s)) => (**s).clone(),
        _ => return Ok(None),
    };
    ctx.world.randomize_dead_survivor(ctx.meta, &story, def)?;
    if story.base.unique {
        if let Some(n) = story.get_name() {
            reg.unique_rds_spawned.push(n.to_string());
        }
    }
    Ok(Some(i))
}
