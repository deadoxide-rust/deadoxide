//! The parts of zombie.iso.IsoChunk.doLoadGridsquare that are ported, in its order, for a chunk that joined the loaded
//! world: AddVehicles (`iso_chunk_add_vehicles`) with the stories of its tail, AddZombieZoneStory and randomizeBuildingsEtc (only their selection: what a
//! story places is NOT PORTED), then loadGridSquareIfNeeded (the containers' loot) on every square.
//!
//! The loot is proven by the `chunkloot` oracle and the selection by `storyselect`, each on its own. UNKNOWN (not
//! compared): the answers `StoryView` reads from real squares, and the draws of the whole method in one go.
//!
//! NOT PORTED here: AddRanchAnimals, CheckGrassRegrowth, the survivors, corpses and blood, the objects'
//! `addToWorld`, the erosion and map object hooks, StashSystem.doBuildingStash, the indoor zombies and the Lua events.
use super::building_def::BuildingDef;
use super::iso_chunk::IsoChunk;
use super::iso_chunk_add_vehicles::VehicleSpawner;
use super::iso_grid_square::IsoGridSquare;
use super::iso_meta_grid::{BuildingRef, IsoMetaGrid, ZoneRef};
use super::sprite::iso_sprite_manager::IsoSpriteManager;
use super::zones::zone::Zone;
use crate::java::JavaRandom;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::stash::stash_system::StashSystem;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::load_gridsquare_performance_workaround::LoadedSquares;
use crate::zombie::lua::vehicles::place_stories::is_place_story;
use crate::zombie::randomized_world::building_story::{
    add_random_dead_survivor_story, BuildingStoryCtx, BuildingStoryWorld, RdsMap,
};
use crate::zombie::randomized_world::chunk_hooks::{
    add_vehicles_random_car_crashes, add_zombie_zone_story, randomize_buildings_stories,
};
use crate::zombie::randomized_world::vehicle_story::{
    is_valid, zone_has_water_square, ReadyStory, RvsMap, StoryBuilding, StoryChunk, StoryRoom,
    StorySquare, VehicleStorySpawnData, VehicleStoryWorld,
};
use crate::zombie::randomized_world::zone_story::ZoneStoryWorld;
use crate::zombie::randomized_world::{RandomizedStory, RandomizedWorldRegistry};
use crate::zombie::sandbox_options::{SandboxOptions, Value};
use crate::zombie::scripting::objects::vehicle_script::VehicleScript;
use crate::zombie::vehicles::spawned_vehicle::SpawnedVehicle;
use std::collections::{BTreeMap, HashMap, HashSet};

/// `IsoCell.getChunk` beside `IsoCell.getGridSquare`.
pub trait LoadedChunks: LoadedSquares {
    fn chunk(&self, wx: i32, wy: i32) -> Option<&IsoChunk>;
}

impl LoadedChunks for HashMap<(i32, i32), IsoChunk> {
    fn chunk(&self, wx: i32, wy: i32) -> Option<&IsoChunk> {
        self.get(&(wx, wy))
    }
}

/// Loaded chunks in a list, found by position.
pub struct ChunkList<'a> {
    chunks: &'a mut [IsoChunk],
    index: HashMap<(i32, i32), usize>,
}

impl<'a> ChunkList<'a> {
    pub fn new(chunks: &'a mut [IsoChunk]) -> Self {
        let index = chunks.iter().enumerate();
        let index = index.map(|(i, c)| ((c.wx, c.wy), i)).collect();
        ChunkList { chunks, index }
    }
    /// `IsoChunk.vehicles` of a chunk of the list.
    pub fn set_vehicles(&mut self, at: (i32, i32), vehicles: Vec<SpawnedVehicle>) {
        if let Some(i) = self.index.get(&at) {
            self.chunks[*i].vehicles = vehicles;
        }
    }
    pub fn set_stories(&mut self, at: (i32, i32), stories: Vec<ReadyStory>) {
        if let Some(i) = self.index.get(&at) {
            self.chunks[*i].ready_stories = stories;
        }
    }
}

impl LoadedSquares for ChunkList<'_> {
    fn square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.chunk(x.div_euclid(8), y.div_euclid(8))?
            .get_grid_square(x.rem_euclid(8), y.rem_euclid(8), z)
    }
    fn square_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut IsoGridSquare> {
        let i = *self.index.get(&(x.div_euclid(8), y.div_euclid(8)))?;
        self.chunks[i].get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
    }
}

impl LoadedChunks for ChunkList<'_> {
    fn chunk(&self, wx: i32, wy: i32) -> Option<&IsoChunk> {
        self.index.get(&(wx, wy)).map(|i| &self.chunks[*i])
    }
}

/// What the story selection keeps between chunks, and the picks it made.
#[derive(Default)]
pub struct ChunkStories {
    pub registry: RandomizedWorldRegistry,
    pub rvs: RvsMap,
    /// `RBBasic.rdsMap`
    pub rds: RdsMap,
    pub stash: StashSystem,
    /// `SpawnPoints.spawnBuildings`
    pub spawn_buildings: HashSet<BuildingRef>,
    /// The building of the local player's square.
    pub player_building: Option<BuildingRef>,
    /// The room names `RoomDef.isShop` is true for (`ItemPickerJava.rooms`).
    pub shops: HashSet<String>,
    /// `IsoChunk.setRandomVehicleStoryToSpawnLater` by chunk, with the zone.
    pub vehicle_stories: BTreeMap<(i32, i32), (ZoneRef, VehicleStorySpawnData)>,
    /// The vehicle and zone stories `chunk_joined` found ready to run.
    pub ready_stories: Vec<ReadyStory>,
    /// AddVehicles, once its types are known (`VehicleTypes.init` over the server Lua); None: no vehicle spawns.
    pub vehicle_spawner: Option<VehicleSpawner>,
    /// The vehicles `chunk_joined` made for its chunk (`IsoChunk.vehicles`), for the caller to put there.
    pub spawned_vehicles: Vec<SpawnedVehicle>,
    /// The story bodies that would have run: `<class> <x> <y>`.
    pub not_run: Vec<String>,
}

/// The loaded world as the story selection reads it (a single player game).
struct StoryView<'a, W> {
    /// The chunk that came
    at: (i32, i32),
    world: &'a W,
    sprites: &'a IsoSpriteManager,
    alias: &'a TilePropertyAliasMap,
    sandbox: &'a SandboxOptions,
    days: f64,
    stash: &'a StashSystem,
    spawn_buildings: &'a HashSet<BuildingRef>,
    player_building: Option<BuildingRef>,
    shops: &'a HashSet<String>,
    /// The zones of the squares that can be asked for, in `getZonesAt` order: the corners of the buildings, or those
    /// around the chunk (a vehicle story looks 150 squares around its "Nav" zone).
    zones: &'a [Zone],
    not_run: Vec<String>,
    /// The zone and building stories to run
    ready: Vec<ReadyStory>,
    /// The buildings RBBasic was picked for
    basic: Vec<BuildingRef>,
}

impl<W: LoadedChunks> StoryView<'_, W> {
    fn floor_property(&self, sq: &IsoGridSquare, name: &str) -> Option<String> {
        let floor = &sq.objects[sq.get_floor(self.sprites)?];
        let props = &self.sprites.sprite(floor.sprite?).properties;
        props.get(self.alias, name).map(str::to_string)
    }

    /// zombie.iso.IsoGridSquare.isWaterSquare
    fn is_water_square(&self, sq: &IsoGridSquare) -> bool {
        self.floor_property(sq, "FloorMaterial").as_deref() == Some("Water")
    }

    /// zombie.iso.IsoChunk.hasWaterSquare: a missing square of the ground floor counts as water.
    fn has_water_square(&self, chunk: &IsoChunk) -> bool {
        (0..8).any(|y| {
            (0..8).any(|x| {
                chunk
                    .get_grid_square(x, y, 0)
                    .is_none_or(|s| self.is_water_square(s))
            })
        })
    }

    /// zombie.iso.IsoMetaGrid.getZonesAt(x, y, z)
    fn zones_at(&self, x: i32, y: i32, z: i32) -> Vec<&Zone> {
        let zones = self.zones.iter();
        let near = |o: &&Zone| x >= o.x && x < o.x + o.w && y >= o.y && y < o.y + o.h;
        zones
            .filter(near)
            .filter(|o| Zone::clone(o).contains(x, y, z))
            .collect()
    }

    /// The name of the first zone of a type on the ground floor (getSquareRegion, getSquareZombiesType).
    fn zone_name(&self, x: i32, y: i32, type_: &str) -> Option<Option<String>> {
        let zones = self.zones_at(x, y, 0);
        let zone = zones.iter().find(|o| o.type_.as_deref() == Some(type_));
        zone.map(|o| o.name.clone())
    }

    /// zombie.iso.IsoGridSquare.getSquareRegion
    fn region(&self, x: i32, y: i32) -> Option<String> {
        let region = self.zone_name(x, y, "Region");
        region.unwrap_or_else(|| Some("General".to_string()))
    }
}

impl<W: LoadedChunks> VehicleStoryWorld for StoryView<'_, W> {
    fn square(&self, x: i32, y: i32, z: i32, zone: &Zone) -> Option<StorySquare> {
        let sq = self.world.square(x, y, z)?;
        let floor = sq.get_floor(self.sprites).map(|i| &sq.objects[i]);
        // IsoMetaChunk.getZoneAt: the last zone, a preferred one first
        let zones = self.zones_at(x, y, z);
        let preferred = zones.iter().rev().find(|o| o.is_preferred_zone_for_square);
        let own = preferred.or(zones.last()).copied();
        let ranch = Some("Ranch");
        Some(StorySquare {
            x,
            y,
            z,
            in_zone: own.is_some_and(|o| o.id == zone.id && o == zone),
            floor_sprite: floor
                .and_then(|o| o.sprite)
                .and_then(|s| self.sprites.sprite(s).name.clone()),
            floor_footstep_material: self.floor_property(sq, "FootstepMaterial"),
            zone_type: own.and_then(|o| o.type_.clone()),
            region: self.region(x, y),
            has_ranch_zone: self
                .zones_at(x, y, 0)
                .iter()
                .any(|o| o.name.as_deref() == ranch || o.type_.as_deref() == ranch),
        })
    }
    fn chunk_has_water_square(&self, wx: i32, wy: i32) -> Option<bool> {
        self.world.chunk(wx, wy).map(|c| self.has_water_square(c))
    }
    fn chunk_loaded(&self, wx: i32, wy: i32) -> bool {
        self.world.chunk(wx, wy).is_some_and(|c| c.loaded)
    }
    fn vehicle_story_chance(&self) -> i32 {
        self.sandbox.get_int("VehicleStoryChance").unwrap_or(3)
    }
    fn world_age_days_since_begin(&self) -> f64 {
        self.days
    }
}

impl<W: LoadedChunks> ZoneStoryWorld for StoryView<'_, W> {
    fn water_square(&mut self, x: i32, y: i32, z: i32) -> Option<bool> {
        let sq = self.world.square(x, y, z)?;
        Some(self.is_water_square(sq))
    }
    fn chunk_loaded(&mut self, cx: i32, cy: i32) -> bool {
        self.world.chunk(cx, cy).is_some_and(|c| c.loaded)
    }
    fn world_age_days_since_begin(&self) -> f64 {
        self.days
    }
    fn zone_story_chance(&self) -> i32 {
        self.sandbox.get_int("ZoneStoryChance").unwrap_or(3)
    }
    fn randomize_zone_story(
        &mut self,
        reg: &RandomizedWorldRegistry,
        story: usize,
        zone: &mut Zone,
    ) -> Result<(), String> {
        let (x, y) = (zone.picked_x_for_zone_story, zone.picked_y_for_zone_story);
        let story = reg.randomized_zone_list[story].clone();
        let half = story
            .zone()
            .map_or((0, 0), |z| (z.min_zone_width / 2, z.min_zone_height / 2));
        self.ready.push(ReadyStory {
            story,
            zone: zone.clone(),
            chunk: StoryChunk {
                wx: x.div_euclid(8),
                wy: y.div_euclid(8),
                has_vehicles: false,
                has_water_square: false,
            },
            // checkCanSpawnStory
            area: [
                x - half.0 - 2,
                y - half.1 - 2,
                x + half.0 + 3,
                y + half.1 + 3,
            ],
            building: None,
        });
        Ok(())
    }
}

impl<W: LoadedChunks> BuildingStoryWorld for StoryView<'_, W> {
    fn is_client(&self) -> bool {
        false
    }
    fn is_server(&self) -> bool {
        false
    }
    fn player_buildings(&self) -> Vec<Option<BuildingRef>> {
        vec![self.player_building]
    }
    fn is_stash_building(&self, def: &BuildingDef) -> bool {
        self.stash.is_stash_building(def)
    }
    fn is_spawn_building(&self, def: BuildingRef) -> bool {
        self.spawn_buildings.contains(&def)
    }
    fn square_exists(&self, x: i32, y: i32, z: i32) -> bool {
        self.world.square(x, y, z).is_some()
    }
    fn square_zombies_type(&self, x: i32, y: i32, _z: i32) -> Option<String> {
        self.zone_name(x, y, "ZombiesType").flatten()
    }
    /// zombie.iso.IsoGridSquare.isRural
    fn square_is_rural(&self, x: i32, y: i32, _z: i32) -> bool {
        self.region(x, y).is_none_or(|r| r == "General")
    }
    fn zombies_enabled(&self) -> bool {
        // `IsoWorld.getZombiesEnabled`: the population of "None" is the last of the option
        self.sandbox.get_int("Zombies") != Some(6)
    }
    fn is_tutorial(&self) -> bool {
        false
    }
    fn chunk_is_new(&self, wx: i32, wy: i32) -> Option<bool> {
        self.world.chunk(wx, wy).map(|c| c.population_new)
    }
    fn room_is_shop(&self, name: &str) -> bool {
        self.shops.contains(name)
    }
    fn world_age_days_since_begin(&self) -> f64 {
        self.days
    }
    fn debug_log(&mut self, line: &str) {
        self.not_run.push(line.to_string());
    }
    fn randomize_building(
        &mut self,
        meta: &mut IsoMetaGrid,
        story: &RandomizedStory,
        def: BuildingRef,
    ) -> Result<(), String> {
        let d = meta.building(def);
        let bounds = [d.x, d.y, d.x2, d.y2];
        let class = story.class_name();
        if class == "RBBasic" {
            self.basic.push(def);
        } else if !is_place_story(class) && !class.starts_with("RDS") {
            let line = format!("{} {} {}", story.class_name(), d.x, d.y);
            self.not_run.push(line);
            return Ok(());
        }
        let rooms = d.rooms.iter().map(|r| {
            let r = meta.room(*r);
            let rects = r.rects.iter();
            StoryRoom {
                name: r.name.clone(),
                z: r.level,
                bounds: [r.x, r.y, r.x2, r.y2],
                rects: rects.map(|q| [q.x, q.y, q.x + q.w, q.y + q.h]).collect(),
            }
        });
        self.ready.push(ReadyStory {
            story: story.clone(),
            zone: Zone::new("", "", d.x, d.y, 0, d.x2 - d.x, d.y2 - d.y),
            chunk: StoryChunk {
                wx: d.x.div_euclid(8),
                wy: d.y.div_euclid(8),
                has_vehicles: false,
                has_water_square: false,
            },
            area: bounds,
            building: Some(StoryBuilding {
                def,
                completed_by: self.at,
                looted: self.sandbox.get_current_looted_chance(self.days),
                spawn: self.spawn_buildings.contains(&def),
                rats: self.sandbox.get_current_rat_index(self.days),
                bounds,
                rooms: rooms.collect(),
            }),
        });
        Ok(())
    }
    fn randomize_dead_survivor(
        &mut self,
        meta: &mut IsoMetaGrid,
        story: &RandomizedStory,
        def: BuildingRef,
    ) -> Result<(), String> {
        self.randomize_building(meta, story, def)
    }
}

impl ChunkStories {
    /// The story steps of zombie.iso.IsoChunk.doLoadGridsquare for the chunk at `at`. `days` is
    /// `GameTime.getWorldAgeDaysSinceBegin()`.
    #[allow(clippy::too_many_arguments)]
    pub fn chunk_joined<W: LoadedChunks, R: JavaRandom>(
        &mut self,
        world: &W,
        at: (i32, i32),
        sprites: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
        meta: &mut IsoMetaGrid,
        sandbox: &SandboxOptions,
        days: f64,
        vehicle_scripts: &[VehicleScript],
        rand: &mut RandAbstract<R>,
    ) -> Result<(), String> {
        self.spawned_vehicles.clear();
        self.ready_stories.clear();
        let Some(chunk) = world.chunk(at.0, at.1) else {
            return Ok(());
        };
        if let Some(s) = self
            .vehicle_spawner
            .as_mut()
            .filter(|_| chunk.population_new)
        {
            self.spawned_vehicles =
                s.add_vehicles(world, chunk, meta, vehicle_scripts, sandbox, rand);
        }
        let refs = meta
            .get_chunk_data(at.0, at.1)
            .map_or_else(Vec::new, |c| c.zones().to_vec());
        let mut zones: Vec<Zone> = refs
            .iter()
            .map(|r| meta.zones[r.0 as usize].clone())
            .collect();
        let around = if chunk.population_new {
            zones_around(meta, at)
        } else {
            zones.clone()
        };
        let mut view = StoryView {
            at,
            world,
            sprites,
            alias,
            sandbox,
            days,
            stash: &self.stash,
            spawn_buildings: &self.spawn_buildings,
            player_building: self.player_building,
            shops: &self.shops,
            zones: &around,
            not_run: Vec::new(),
            ready: Vec::new(),
            basic: Vec::new(),
        };
        if chunk.population_new {
            let story_chunk = StoryChunk {
                wx: at.0,
                wy: at.1,
                has_vehicles: !self.spawned_vehicles.is_empty(),
                has_water_square: view.has_water_square(chunk),
            };
            let spawn = add_vehicles_random_car_crashes(
                &mut self.registry,
                &mut self.rvs,
                &view,
                rand,
                &zones.iter().collect::<Vec<_>>(),
                story_chunk,
                sandbox.get_int("CarSpawnRate").unwrap_or(4),
                sandbox.get("EnableVehicles") != Some(&Value::Boolean(false)),
                false,
            );
            if let Some((i, s)) = spawn {
                self.vehicle_stories.insert(at, (refs[i], s));
            }
        }
        add_zombie_zone_story(
            &mut self.registry,
            &mut view,
            rand,
            &mut zones.iter_mut().collect::<Vec<_>>(),
        )?;
        for (r, z) in refs.iter().zip(zones) {
            meta.zones[r.0 as usize] = z;
        }
        let buildings = buildings_around(meta, at);
        // the buildings' stories ask for the zones at the buildings' corners
        let mut corners = Vec::new();
        for b in &buildings {
            let d = meta.building(meta.iso_buildings[*b].def);
            let (x, y) = (d.x, d.y);
            for z in meta.get_zones_at(x, y, 0) {
                let zone = &meta.zones[z.0 as usize];
                if !corners.contains(zone) {
                    corners.push(zone.clone());
                }
            }
        }
        view.zones = &corners;
        let mut ctx = BuildingStoryCtx {
            meta,
            world: &mut view,
            sandbox,
            rand,
        };
        randomize_buildings_stories(&mut self.registry, &mut ctx, &buildings)?;
        // the end of RBBasic.randomizeBuilding; `setAllExplored(true)` and `alarmed = false` follow where the story runs
        for def in std::mem::take(&mut ctx.world.basic) {
            if ctx.rand.next(100) < 25 {
                add_random_dead_survivor_story(&mut self.registry, &mut ctx, &mut self.rds, def)?;
            }
        }
        self.not_run.append(&mut view.not_run);
        self.ready_stories.append(&mut view.ready);
        self.update_vehicle_stories(world, sprites, alias, meta, sandbox, days);
        Ok(())
    }

    /// zombie.iso.IsoChunk.updateVehicleStory of the chunks that keep a story, with VehicleStorySpawnData.isValid. The
    /// original asks at every update of the chunk; the answer changes when a chunk comes, which is when this runs. A
    /// chunk counts as loaded once it is in the map: `IsoChunk.loaded` is the server's here.
    fn update_vehicle_stories<W: LoadedChunks>(
        &mut self,
        world: &W,
        sprites: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
        meta: &mut IsoMetaGrid,
        sandbox: &SandboxOptions,
        days: f64,
    ) {
        for (at, (zone_ref, spawn)) in std::mem::take(&mut self.vehicle_stories) {
            // the story goes with its chunk
            let Some(chunk) = world.chunk(at.0, at.1) else {
                continue;
            };
            let listed = meta.get_chunk_data(at.0, at.1);
            if !listed.is_some_and(|c| c.zones().contains(&zone_ref)) {
                continue;
            }
            let zone = meta.zones[zone_ref.0 as usize].clone();
            let mut ready = ReadyStory {
                story: self.registry.randomized_vehicle_story_list[spawn.story].clone(),
                zone,
                chunk: StoryChunk {
                    wx: at.0,
                    wy: at.1,
                    has_vehicles: !chunk.vehicles.is_empty(),
                    has_water_square: false,
                },
                area: [spawn.x1, spawn.y1, spawn.x2, spawn.y2],
                building: None,
            };
            if !ready.chunks().all(|(x, y)| world.chunk(x, y).is_some()) {
                self.vehicle_stories.insert(at, (zone_ref, spawn));
                continue;
            }
            let around = zones_around(meta, at);
            let view = StoryView {
                at,
                world,
                sprites,
                alias,
                sandbox,
                days,
                stash: &self.stash,
                spawn_buildings: &self.spawn_buildings,
                player_building: self.player_building,
                shops: &self.shops,
                zones: &around,
                not_run: Vec::new(),
                ready: Vec::new(),
                basic: Vec::new(),
            };
            ready.chunk.has_water_square = view.has_water_square(chunk);
            if !zone_has_water_square(&view, &ready.zone)
                && is_valid(&mut ready.story, &view, &ready.zone, ready.chunk, false)
            {
                let seen = &mut meta.zones[zone_ref.0 as usize].hour_last_seen;
                *seen = seen.wrapping_add(1);
                self.ready_stories.push(ready);
            }
        }
    }
}

/// The zones of the squares the vehicle stories look at from a chunk (`getZonesAt`): the chunk's own first.
fn zones_around(meta: &IsoMetaGrid, at: (i32, i32)) -> Vec<Zone> {
    // 150 squares from the middle of the chunk's part of the zone
    const REACH: i32 = 20;
    let mut refs: Vec<ZoneRef> = Vec::new();
    let mut seen = HashSet::new();
    let own = std::iter::once(at);
    let others = (-REACH..=REACH).flat_map(|y| (-REACH..=REACH).map(move |x| (at.0 + x, at.1 + y)));
    for (x, y) in own.chain(others) {
        let zones = meta.get_chunk_data(x, y).map_or(&[][..], |c| c.zones());
        refs.extend(zones.iter().filter(|z| seen.insert(z.0)));
    }
    let zones = refs.iter().map(|r| meta.zones[r.0 as usize].clone());
    zones.collect()
}

/// The buildings doLoadGridsquare gives to randomizeBuildingsEtc, as indices into `IsoMetaGrid::iso_buildings`: those
/// within a square of the chunk, by the runtime building of their first room. The second search of
/// randomizeBuildingsEtc (rooms, one square less to the south-east) finds no others.
fn buildings_around(meta: &IsoMetaGrid, at: (i32, i32)) -> Vec<usize> {
    let defs = meta.get_buildings_intersecting(at.0 * 8 - 1, at.1 * 8 - 1, 10, 10);
    let mut found = Vec::new();
    for def in defs {
        let d = meta.building(def);
        let Some(first) = d.rooms.first().or(d.emptyoutside.first()) else {
            continue;
        };
        let room = meta.iso_room_by_id.get(&meta.room(*first).id);
        found.extend(room.map(|r| meta.iso_rooms[*r].building));
    }
    found
}
