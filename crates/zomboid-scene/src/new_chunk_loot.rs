//! The containers of the map's chunks (zombie.iso.IsoChunk.doLoadGridsquare, see
//! `zomboid_engine::zombie::iso::do_load_gridsquare`): made from the sprites' properties, filled by ItemPickerJava once
//! the chunk's neighbours are loaded, and kept as the bytes a saved chunk would hold, which is what the inventory UI and
//! the chunk writer read.
//!
//! What stays different from the original: see `item_picker_roll::native` (items left out), the radio presets (the
//! channels of ZomboidRadio are not known here), the maps of the stashes, and the stories, which are picked and not run.
//! A freezer stays unexplored and empty: the game fills it from the Lua UI when the player looks into it.
pub mod vehicles;

use anyhow::{anyhow, Result};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use zomboid_engine::java;
use zomboid_engine::java_nio::ByteBufferWriter;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::inventory::inventory_item::ItemKind;
use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use zomboid_engine::zombie::inventory::item_container::ItemContainer;
use zomboid_engine::zombie::inventory::item_picker_roll::native::container_bytes;
use zomboid_engine::zombie::inventory::item_picker_roll::tables::LootTables;
use zomboid_engine::zombie::inventory::item_picker_roll::{
    LootBuilding, LootContainer, LootRoller, LootSquare, LootWorld, StashInfo,
};
use zomboid_engine::zombie::inventory::runtime::world::{Scripts, World};
use zomboid_engine::zombie::iso::do_load_gridsquare::{ChunkList, ChunkStories};
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_chunk_add_vehicles::VehicleSpawner;
use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
use zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid;
use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use zomboid_engine::zombie::iso::world_init::randomized_story_classes;
use zomboid_engine::zombie::load_gridsquare_performance_workaround::LoadGridsquare;
use zomboid_engine::zombie::lua::lua_manager::LuaManager;
use zomboid_engine::zombie::sandbox_options::SandboxOptions;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;

/// The loot tables and what the rolls keep from chunk to chunk.
pub struct NewChunkLoot {
    tables: LootTables,
    stash: StashInfo,
    sandbox: SandboxOptions,
    world: LootWorld,
    buildings: Vec<LootBuilding>,
    building_index: HashMap<usize, usize>,
    moveables_instanced: HashMap<usize, f32>,
    pub stories: ChunkStories,
    /// The chunks done.
    pub(crate) filled: HashSet<(i32, i32)>,
    /// Items the live runtime could not make, by type, with the reason of the first.
    pub skipped: HashMap<String, (usize, String)>,
}

/// What the scene lends for a batch of chunks.
pub(crate) struct Batch<'a> {
    pub chunks: &'a mut [IsoChunk],
    pub sprites: &'a IsoSpriteManager,
    pub alias: &'a TilePropertyAliasMap,
    pub meta_grid: &'a mut IsoMetaGrid,
    pub rand: &'a mut RandAbstract<java::Random>,
    pub scripts: &'a Scripts<'a>,
    pub factory: &'a InventoryItemFactory<'a>,
    pub clock: &'a GameTime,
    pub player: (f32, f32),
}

impl NewChunkLoot {
    /// Runs the game's shared and server Lua for the distribution tables. `sandbox` is the world's,
    /// `scripts` the ScriptManager already loaded (None: loads its own).
    pub fn load(
        root: &Path,
        cache_dir: &str,
        sandbox: SandboxOptions,
        scripts: Option<Arc<ScriptManager>>,
    ) -> Result<Self> {
        let lua = LootTables::lua_state(root, cache_dir, scripts).map_err(|e| anyhow!(e))?;
        Self::from_lua(root, lua, sandbox)
    }

    /// `load` on a state that already ran the Lua (`LootTables::lua_state`).
    pub fn from_lua(root: &Path, lua: LuaManager, sandbox: SandboxOptions) -> Result<Self> {
        let mut tables = LootTables::from_lua(root, lua).map_err(|e| anyhow!(e))?;
        tables.picker.init_sandbox_loot_settings(&sandbox);
        let mut stories = ChunkStories::default();
        for (list, classes) in randomized_story_classes() {
            for class in classes {
                stories
                    .registry
                    .add(list, class)
                    .map_err(|e| anyhow!("story {class}: {e}"))?;
            }
        }
        let rooms = tables.picker.rooms.iter();
        stories.shops = rooms
            .filter(|(_, r)| r.is_shop)
            .map(|(name, _)| name.clone())
            .collect();
        stories.vehicle_spawner = Some(VehicleSpawner {
            types: std::mem::take(&mut tables.vehicle_types),
            ..VehicleSpawner::default()
        });
        Ok(NewChunkLoot {
            // a stash item needs the loaded map definitions: no stash can be picked
            stash: StashInfo {
                possible: 0,
                ..tables.stash.clone()
            },
            world: LootWorld {
                media: tables.media.clone(),
                survivor_names: tables.survivor_names,
                ..LootWorld::default()
            },
            tables,
            sandbox,
            buildings: Vec::new(),
            building_index: HashMap::new(),
            moveables_instanced: HashMap::new(),
            stories,
            filled: HashSet::new(),
            skipped: HashMap::new(),
        })
    }

    /// Makes and fills the containers of the chunks at `ready`, whose neighbours are loaded.
    pub(crate) fn fill(&mut self, b: Batch<'_>, ready: &[(i32, i32)]) -> Result<()> {
        if self.world.moveable_sprites.is_empty() {
            self.world.set_moveable_sprites(b.sprites, b.alias);
        }
        for ch in b.chunks.iter_mut() {
            if ready.contains(&(ch.wx, ch.wy)) {
                take_unexplored(ch)?;
                if never_filled(ch) {
                    make_containers(ch, b.sprites, b.alias)?;
                }
            }
        }
        let rand = std::mem::replace(b.rand, RandAbstract::new(java::Random::new(0)));
        let mut roller = LootRoller::new(
            &self.tables.startup,
            &self.tables.picker,
            &self.sandbox,
            &self.stash,
            rand,
        );
        roller.game_time = b.clock.clone();
        roller.world = std::mem::take(&mut self.world);
        roller.buildings = std::mem::take(&mut self.buildings);
        roller.moveables_instanced = std::mem::take(&mut self.moveables_instanced);
        let mut result = Ok(());
        let mut world = ChunkList::new(b.chunks);
        for at in ready {
            let days = roller.world_age_days().unwrap_or(0.0);
            result = self.stories.chunk_joined(
                &world,
                *at,
                b.sprites,
                b.alias,
                b.meta_grid,
                &self.sandbox,
                days,
                &b.scripts.manager.vehicles,
                &mut roller.rand,
            );
            if result.is_err() {
                break;
            }
            world.set_vehicles(*at, std::mem::take(&mut self.stories.spawned_vehicles));
            world.set_stories(*at, std::mem::take(&mut self.stories.ready_stories));
            let levels = world_levels(&world, *at);
            let mut notes = Vec::new();
            LoadGridsquare {
                sprites: b.sprites,
                alias: b.alias,
                meta_grid: b.meta_grid,
                buildings: &mut self.building_index,
                player: Some(b.player),
            }
            .load_chunk(&mut roller, &mut world, *at, levels, &mut notes);
            for n in notes {
                log::warn!("loot at {n}");
            }
            self.filled.insert(*at);
        }
        drop(world);
        self.world = std::mem::take(&mut roller.world);
        self.buildings = std::mem::take(&mut roller.buildings);
        self.moveables_instanced = std::mem::take(&mut roller.moveables_instanced);
        *b.rand = roller.rand;
        result.map_err(|e| anyhow!("chunk stories: {e}"))?;

        let mut live = World::new(b.scripts, self.sandbox.clone(), 1.0, 0);
        live.game_time = b.clock.clone();
        for ch in b.chunks.iter_mut() {
            if ready.contains(&(ch.wx, ch.wy)) {
                self.keep_bytes(ch, &mut live, b.factory)?;
            }
        }
        Ok(())
    }

    /// ItemPickerJava.fillContainer of a corpse's container: what the outfit and the zombie tables give is put after what
    /// it wore, and the bags it wore are filled.
    pub(crate) fn fill_corpse(
        &mut self,
        body: &mut IsoDeadBody,
        (x, y, z): (i32, i32, i32),
        scripts: &Scripts<'_>,
        factory: &InventoryItemFactory<'_>,
        clock: &GameTime,
        rand: &mut RandAbstract<java::Random>,
    ) -> Result<()> {
        let Some(mut c) = body.container.clone() else {
            return Ok(());
        };
        let square = LootSquare {
            x,
            y,
            z,
            room: None,
        };
        let mut rolled = LootContainer::new(&c.r#type, c.capacity, Some(square));
        // `"Outfit_" + getOutfitName()`, null for a corpse nobody dressed
        let outfit = body.outfit.clone();
        rolled.dead_body = Some(outfit.unwrap_or_else(|| "null".into()));
        let held: Vec<_> = c
            .items
            .iter()
            .map(|i| (i.full_type.as_str(), i.id))
            .collect();
        let draws = std::mem::replace(rand, RandAbstract::new(java::Random::new(0)));
        let mut roller = LootRoller::new(
            &self.tables.startup,
            &self.tables.picker,
            &self.sandbox,
            &self.stash,
            draws,
        );
        roller.game_time = clock.clone();
        roller.world = std::mem::take(&mut self.world);
        roller.moveables_instanced = std::mem::take(&mut self.moveables_instanced);
        let result = if body.was_skeleton {
            Ok(vec![None; held.len()])
        } else {
            roller.fill_corpse(&mut rolled, &held)
        };
        self.world = std::mem::take(&mut roller.world);
        self.moveables_instanced = std::mem::take(&mut roller.moveables_instanced);
        *rand = roller.rand;
        let places = result.map_err(|e| anyhow!("the loot of a corpse: {e}"))?;

        let mut live = World::new(scripts, self.sandbox.clone(), 1.0, 0);
        live.game_time = clock.clone();
        let mut kept = |c: &LootContainer| -> Result<ItemContainer> {
            let (raw, skipped) = container_bytes(&mut live, c).map_err(|e| anyhow!(e))?;
            for (item, why) in skipped {
                self.skipped.entry(item).or_insert((0, why)).0 += 1;
            }
            ItemContainer::from_saved_bytes(&raw, factory).map_err(|e| anyhow!(e))
        };
        let bags = places.iter().enumerate();
        for (own, i) in bags.filter_map(|(own, i)| Some((own, (*i)?))) {
            let inner = rolled.items[i].inner.as_ref();
            if let (Some(inner), ItemKind::Container(bag)) = (
                inner.filter(|b| !b.items.is_empty()),
                &mut c.items[own].kind,
            ) {
                bag.container.items = kept(inner)?.items;
            }
        }
        rolled.items.drain(..places.iter().flatten().count());
        c.items.extend(kept(&rolled)?.items);
        c.explored = true;
        let (worn, attached) = (
            body.places(&body.worn_items),
            body.places(&body.attached_items),
        );
        let mut not_written = Vec::new();
        body.set_container(&c, &worn, &attached, factory, &mut not_written)
            .map_err(|e| anyhow!(e))?;
        for e in not_written {
            log::warn!("a corpse's item is kept as it was: {e}");
        }
        Ok(())
    }

    /// Moves the rolled containers of a chunk to its objects' saved containers.
    fn keep_bytes(
        &mut self,
        ch: &mut IsoChunk,
        live: &mut World<'_>,
        factory: &InventoryItemFactory<'_>,
    ) -> Result<()> {
        for z in ch.get_min_level()..=ch.get_max_level() {
            for i in 0..64 {
                let Some(sq) = ch.get_grid_square_mut(i % 8, i / 8, z) else {
                    continue;
                };
                let at = (sq.x, sq.y, sq.z);
                for o in &mut sq.objects {
                    for c in std::mem::take(&mut o.containers) {
                        let name = &c.type_name;
                        let (raw, skipped) = container_bytes(live, &c)
                            .map_err(|e| anyhow!("container {name} at {at:?}: {e}"))?;
                        for (item, why) in skipped {
                            self.skipped.entry(item).or_insert((0, why)).0 += 1;
                        }
                        let saved = ItemContainer::from_saved_bytes(&raw, factory)
                            .map_err(|e| anyhow!("container {name} at {at:?}: {e}"))?;
                        o.save.get_or_insert_default().containers.push(saved);
                    }
                }
            }
        }
        Ok(())
    }
}

fn world_levels(world: &ChunkList<'_>, at: (i32, i32)) -> (i32, i32) {
    use zomboid_engine::zombie::iso::do_load_gridsquare::LoadedChunks;
    let chunk = world.chunk(at.0, at.1);
    chunk.map_or((0, -1), |c| (c.get_min_level(), c.get_max_level()))
}

/// Does something to every square LoadGridsquarePerformanceWorkaround.LoadGridsquare has not done yet.
fn unfilled_squares(
    ch: &mut IsoChunk,
    mut f: impl FnMut(&mut IsoGridSquare) -> Result<()>,
) -> Result<()> {
    for z in ch.get_min_level()..=ch.get_max_level() {
        for i in 0..64 {
            let sq = ch.get_grid_square_mut(i / 8, i % 8, z);
            if let Some(sq) = sq.filter(|sq| !sq.is_overlay_done()) {
                f(sq)?;
            }
        }
    }
    Ok(())
}

/// Whether the chunk has such squares with something on them.
pub(crate) fn is_unfilled(ch: &IsoChunk) -> bool {
    (ch.get_min_level()..=ch.get_max_level())
        .flat_map(|z| ch.get_squares_for_level(z).iter().flatten())
        .any(|sq| !sq.objects.is_empty() && !sq.is_overlay_done())
}

/// No square of the chunk was done: it did not join a map yet. A square the player added to a filled chunk is not done
/// either, and its objects keep the containers they were given.
fn never_filled(ch: &IsoChunk) -> bool {
    (ch.get_min_level()..=ch.get_max_level())
        .flat_map(|z| ch.get_squares_for_level(z).iter().flatten())
        .all(|sq| !sq.is_overlay_done())
}

/// What CellLoader does to the objects of a chunk made from the map: their containers, empty and not explored. The save
/// keeps them so, and the first load that has the chunk's neighbours fills them.
pub(crate) fn make_unexplored(
    ch: &mut IsoChunk,
    sprites: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) -> Result<()> {
    make_containers(ch, sprites, alias)?;
    unfilled_squares(ch, |sq| {
        for o in &mut sq.objects {
            for c in std::mem::take(&mut o.containers) {
                let mut made = ItemContainer {
                    r#type: c.type_name,
                    capacity: c.capacity,
                    container_position: c.container_position,
                    ..ItemContainer::default()
                };
                let mut raw = ByteBufferWriter::new();
                made.save_plain_items(&mut raw).map_err(|e| anyhow!(e))?;
                made.raw = raw.bytes().to_vec();
                o.save.get_or_insert_default().containers.push(made);
            }
        }
        Ok(())
    })
}

/// The saved containers the loot goes into, as the rolls take them. An object that has something in one, or whose first
/// one was explored, keeps them as they are.
/// shortcut: the original also adds loot to an unexplored container that holds something, do it when a save has one.
fn take_unexplored(ch: &mut IsoChunk) -> Result<()> {
    unfilled_squares(ch, |sq| {
        let (x, y, z) = (sq.x, sq.y, sq.z);
        let room = None;
        for o in &mut sq.objects {
            let Some(s) = o.save.as_mut() else {
                continue;
            };
            if s.containers.first().is_none_or(|c| c.explored)
                || s.containers.iter().any(|c| !c.items.is_empty())
            {
                continue;
            }
            for c in std::mem::take(&mut s.containers) {
                let square = Some(LootSquare { x, y, z, room });
                let mut taken = LootContainer::new(&c.r#type, c.capacity, square);
                taken.explored = c.explored;
                taken.container_position = c.container_position;
                o.containers.push(taken);
            }
        }
        Ok(())
    })
}

/// zombie.iso.IsoObject.createContainersFromSpriteProperties for every object that has none yet: also for the chunks the
/// port saved without them before 2026-12-24.
fn make_containers(
    ch: &mut IsoChunk,
    sprites: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) -> Result<()> {
    unfilled_squares(ch, |sq| {
        let at = (sq.x, sq.y, sq.z);
        for o in &mut sq.objects {
            o.create_containers_from_sprite_properties(sprites, alias, at)
                .map_err(|e| anyhow!("containers at {at:?}: {e}"))?;
        }
        Ok(())
    })
}
