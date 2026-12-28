//! The MenuSession as the host of `IsoWorld.init` (single player), for the loading thread's `iso_world_init`.
//! Real: the save's files (`map_ver.bin` → `Core.gameMap`, the world version, `map_worldgen.bin` through
//! `WorldGenParams.load`, `map_sand.bin` through `SandboxOptions.load` into `SandboxOptions.instance` and Lua's
//! `SandboxVars`, `map_t.bin` through `GameTime.load`, `map_meta.bin` through `IsoMetaGrid.load`), the meta grid of the
//! save's map (`IsoMetaGrid.CreateStep1` with every cell's lot header, `CreateStep2` with the loaded sandbox settings),
//! `PlayerDBHelper.isPlayerAlive`, `LoadPlayerForInfo` (`map_p.bin`, else the player's row of `players.db`) with
//! IsoChunkMap's statics it writes, translations, media paths, the clock; `CellLoader.LoadCellBinaryChunk` (the new
//! cell, its chunk maps, the chunk jobs of the World Streamer, run to the end at `WorldStreamer.isBusy`) and
//! `setChunkDirect` for each loaded chunk after `IsoChunk.loadGridSquare.copyTo`. Each chunk job runs
//! `IsoChunk.LoadChunk` (`iso_chunk_load`: the save's `map/<wx>/<wy>.bin`, else a brand-new chunk from the map) and
//! `loadInWorldStreamerThread`, over tables loaded once per Continue (`ChunkTables`: tile definitions, the save's
//! WorldDictionary and recorded media) and the session's `Rand`; every load is also recorded in
//! `WorldLoad::chunk_loads`. `VehiclesDB2.loadChunk` takes each chunk's rows of the save's `vehicles.db`
//! (`WorldLoad::vehicles_loaded`); the `BaseVehicle` made from them is NOT PORTED. `setCache` (no
//! effect in 42.21.0) and `calculateZExtentsForChunkMap` are ported.
//! `VehiclesDB2.init` opens, repairs and indexes that file (made when absent) before any chunk asks for it.
//! For a menu-created save, `OnInitWorld` captures the chosen character and the spawn square from the installed Lua; its
//! traits, levels, recipes and starting items (`new_game_player`) go to the session's players[0]. The world's rules:
//! `SandboxVars` into `SandboxOptions.instance` (`updateFromLua`), ItemPickerJava's tables, ItemConfigurator's ids and
//! the save's `WorldDictionary.bin`. What the world keeps: a new world's basements (drawn from its seed, written to
//! `map_basements.bin`), `processZones`, the persistent outfits (`z_outfits.bin`), vehicle ids, InstanceTracker, MetaTracker and
//! StatisticsManager from their files, and for the Lua (`world_state`) the mod data, text templates and annotated maps.
//! Other unported members answer false / 0 / "" / null, perform no work and are reported once as `not ported: <member>`.
use std::collections::HashMap;
use std::path::Path;

use super::client_boot::MenuSession;
use super::new_game_player;
use crate::java_nio::{read_string, ByteBuffer};
use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef};
use crate::zombie::basements::BasementPlacement;
use crate::zombie::building_rooms::player_rooms_file::PlayerRoomsFile;
use crate::zombie::characters::body_damage::body_part::BodySandbox;
use crate::zombie::characters::iso_player::{player_db, IsoPlayer, PlayerData};
use crate::zombie::characters::zombies_zone_definition::ZombiesZoneDefinition;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::population::outfit_manager::OutfitManager;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::erosion::erosion_data::load_rands;
use crate::zombie::erosion::erosion_main::{ErosionMain, ErosionOptions};
use crate::zombie::game_states::game_loading_state::GameLoadingHost;
use crate::zombie::game_time::{CorePoisonous, GameTime};
use crate::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use crate::zombie::inventory::item_configurator::ItemConfigurator;
use crate::zombie::inventory::item_picker_java::ItemPickerJava;
use crate::zombie::iso::cell_loader;
use crate::zombie::iso::instance_tracker::InstanceTracker;
use crate::zombie::iso::iso_cell::IsoCell;
use crate::zombie::iso::iso_chunk::IsoChunk;
use crate::zombie::iso::iso_chunk_load::{self, ChunkLoadContext};
use crate::zombie::iso::iso_chunk_map::ChunkStatics;
use crate::zombie::iso::iso_meta_grid::{AlarmSettings, IsoMetaGrid};
use crate::zombie::iso::iso_world::{IsoWorld, TileDefinitions};
use crate::zombie::iso::map_animals::MapAnimals;
use crate::zombie::iso::map_meta::{is_missing_stash_block, MapMeta, MetaSide};
use crate::zombie::iso::map_zone::MapZone;
use crate::zombie::iso::meta_tracker::{self, Alarm, Helicopter};
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::iso::world_init::{IsoWorldInit, WorldInitHost};
use crate::zombie::iso::world_streamer::{ChunkLoadHost, WorldStreamer};
use crate::zombie::iso::worldgen::world_gen_params::{LoadResult, WorldGenParams};
use crate::zombie::persistent_outfits::PersistentOutfits;
use crate::zombie::radio::media::recorded_media::RecordedMedia;
use crate::zombie::savefile::player_db_helper;
use crate::zombie::statistics::StatisticsManager;
use crate::zombie::tile_depth::tile_geometry_file;
use crate::zombie::vehicles::vehicle_id_map::VehicleIdMap;
use crate::zombie::vehicles::vehicles_db2::VehiclesDb2;
use crate::zombie::world::dictionary_data::DictionaryData;

/// One vehicle row `VehiclesDB2.loadChunk` took: sqlId, the chunk's wx and wy, and the square vehicleLoaded computes.
pub type LoadedVehicle = (i32, i32, i32, i32, i32);

/// The save directory and starting position passed to the desktop world scene after the loading screen.
/// A new game also carries the character selected in the menu.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldStart {
    pub save_dir: std::path::PathBuf,
    pub game_map: String,
    pub game_time: GameTime,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub character: Option<super::character_spawn::SelectedCharacter>,
    /// `SandboxOptions.instance.save(SliceY.SliceBuffer)` for a new game: what GameWindow.save writes to
    /// `map_sand.bin` right after `map_ver.bin` (None when the world came from a save, which has its own file)
    pub sandbox_bin: Option<Vec<u8>>,
}

/// `WorldLoad::tables_without_dictionary`, shared with the Lua state.
pub type NewGameTables = std::rc::Rc<std::cell::RefCell<Option<Box<ChunkTables>>>>;
/// `WorldLoad::chunk_tables`: loaded by ErosionGlobals.Boot, shared with the Lua state.
pub type SharedTables = std::rc::Rc<std::cell::RefCell<Option<Result<Box<ChunkTables>, String>>>>;

/// The world's squares as the load left them.
#[derive(Default)]
pub struct WorldGrid {
    /// The statics of the chunk load (IsoChunkMap's, IsoChunk's, WorldStreamer.instance) and the chunks it made;
    /// `chunkGridWidth` from GameLoadingState's `IsoChunkMap.CalcChunkWidth`
    pub chunks: ChunkStatics,
    /// IsoWorld.currentCell after `CellLoader.LoadCellBinaryChunk`
    pub cell: Option<IsoCell>,
    /// What Lua reads of IsoMetaGrid's rooms, by their index there (`note_rooms`)
    pub rooms: Vec<SessionRoom>,
    /// SandboxOptions.doesPowerGridExist() when the squares were loaded
    pub power_grid_exists: bool,
}

impl crate::zombie::iso::iso_grid_square::GetSquare for WorldGrid {
    /// IsoCell.getGridSquare
    fn get_grid_square(
        &self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&crate::zombie::iso::iso_grid_square::IsoGridSquare> {
        let map = &self.cell.as_ref()?.chunk_map[0];
        let (min_x, min_y) = map.world_min_tiles(&self.chunks);
        let (sx, sy) = (x - min_x, y - min_y);
        if sx < 0 || sy < 0 {
            return None;
        }
        let c = map.get_chunk(&self.chunks, sx / 8, sy / 8).ok()??;
        let c = self.chunks.chunks.get(c).filter(|c| c.loaded)?;
        c.get_grid_square(x.rem_euclid(8), y.rem_euclid(8), z)
    }
}

/// A zombie.iso.areas.IsoRoom: its definition's name and `building.def.keyId`.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionRoom {
    pub name: String,
    pub building_key: i32,
    /// the room's half of IsoGridSquare.isNoPower: isDerelict or isUserDefinedRoom
    pub no_power: bool,
    /// IsoRoom.isDerelict
    pub derelict: bool,
    /// `building`: its index among the meta grid's
    pub building: usize,
}

impl WorldGrid {
    /// The meta grid's rooms after a chunk load, which makes the IsoRoom of each room it meets.
    pub fn note_rooms(&mut self, g: &IsoMetaGrid) {
        self.rooms = g
            .iso_rooms
            .iter()
            .map(|r| SessionRoom {
                name: g.room(r.def).name.clone(),
                no_power: {
                    let def = g.room(r.def);
                    def.user_defined || def.name.to_lowercase().contains("derelict")
                },
                derelict: g.room(r.def).name.to_lowercase().contains("derelict"),
                building: r.building,
                building_key: g.building(g.iso_buildings[r.building].def).key_id,
            })
            .collect();
    }
    /// The loaded chunk that holds the square, to change it.
    pub fn chunk_mut(
        &mut self,
        x: i32,
        y: i32,
    ) -> Option<&mut crate::zombie::iso::iso_chunk::IsoChunk> {
        let map = &self.cell.as_ref()?.chunk_map[0];
        let (min_x, min_y) = map.world_min_tiles(&self.chunks);
        let (sx, sy) = (x - min_x, y - min_y);
        if sx < 0 || sy < 0 {
            return None;
        }
        let c = map.get_chunk(&self.chunks, sx / 8, sy / 8).ok()??;
        self.chunks.chunks.get_mut(c).filter(|c| c.loaded)
    }
    /// IsoCell.getGridSquare
    pub fn square(
        &self,
        (x, y, z): (i32, i32, i32),
    ) -> Option<&crate::zombie::iso::iso_grid_square::IsoGridSquare> {
        let map = &self.cell.as_ref()?.chunk_map[0];
        let (min_x, min_y) = map.world_min_tiles(&self.chunks);
        let (sx, sy) = (x - min_x, y - min_y);
        if sx < 0 || sy < 0 {
            return None;
        }
        let c = map.get_chunk(&self.chunks, sx / 8, sy / 8).ok()??;
        let c = self.chunks.chunks.get(c).filter(|c| c.loaded)?;
        c.get_grid_square(x.rem_euclid(8), y.rem_euclid(8), z)
    }
    /// IsoCell.getGridSquare, to change the square.
    pub fn square_mut(
        &mut self,
        (x, y, z): (i32, i32, i32),
    ) -> Option<&mut crate::zombie::iso::iso_grid_square::IsoGridSquare> {
        self.chunk_mut(x, y)?
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
    }
}

impl crate::zombie::characters::iso_zombie_thump::SquaresMut for WorldGrid {
    fn get_grid_square_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut crate::zombie::iso::iso_grid_square::IsoGridSquare> {
        self.square_mut((x, y, z))
    }
}

/// What the world load built, kept on the session.
pub struct WorldLoad {
    /// The dead player's corpse (IsoGameCharacter.becomeCorpse), until the host puts it in the scene
    pub corpse: Option<super::player_death::PlacedCorpse>,
    /// zombie.core.Core.initialWidth / initialHeight (statics, 1280.0 / 720.0 until GameLoadingState.enter's
    /// `Core.setInitialSize` copies Core.width / height into them)
    pub core_initial_size: (f32, f32),
    /// IsoWorld's fields and statics `init` wrote
    pub world: IsoWorldInit,
    /// IsoWorld.metaGrid after CreateStep1/CreateStep2
    pub meta_grid: Option<IsoMetaGrid>,
    /// WorldGenParams.INSTANCE after its load
    pub world_gen: WorldGenParams,
    /// The state of the singletons `world_start` answers for
    pub start: super::world_start::WorldStart,
    /// The state of the systems `world_systems` starts
    pub systems: super::world_systems::WorldSystems,
    /// What `IsoMetaGrid.load` read from `map_meta.bin` besides the grid's rooms and buildings (None: no file)
    pub map_meta: Option<MapMeta>,
    /// The save's `map_meta.bin` could not be read: GameWindow.save then leaves the file as it is.
    pub map_meta_unread: bool,
    /// The scene's rooms and buildings the last hot save loaded into `meta_grid` (None: none since a whole save)
    pub hot_rooms: Option<std::rc::Rc<Vec<u8>>>,
    /// The files of this save are written by `chunk_save_worker`
    pub hot_saving: bool,
    /// What `IsoMetaGrid.load("map_zone.bin", loadZone)` read (None: no file)
    pub map_zone: Option<MapZone>,
    /// What `IsoMetaGrid.load("map_animals.bin", loadAnimalZones)` read (None: no file)
    pub map_animals: Option<MapAnimals>,
    /// The player `LoadPlayerForInfo` read: `players.db`'s row (no data), or None
    pub player: Option<PlayerData>,
    /// IsoPlayer.players[0] as `IsoCell.LoadPlayer` loaded it (PlayerDB.loadLocalPlayer), or None. IsoWorldInit's own
    /// `players[0]` stays the oracle probe's view (its LoadPlayer is a redirected call that makes no player).
    pub player0: Option<std::rc::Rc<super::exposed_player::IsoPlayerObject>>,
    /// what `changed_inventory` gave last: the items, the hands and what is worn
    pub inventory_given: Option<super::container_follow::GivenInventory>,
    /// The square of IsoWorld.init's last `currentCell.getGridSquare(x, y, z)` (single player, no saved player): where
    /// `new IsoPlayer(cell, getLuaPlayerDesc(), sq.getX(), sq.getY(), sq.getZ())` puts the new player
    pub spawn_square: Option<(i32, i32, i32)>,
    /// IsoChunkMap's statics `init` and `LoadPlayerForInfo` write (`worldXa`, `worldYa`, `worldZa`, `mpWorldXa`, ...)
    pub chunk_map: HashMap<String, i32>,
    /// IsoChunkMap.SWorldX[0] / SWorldY[0] after `LoadPlayerForInfo`
    pub s_world: Option<(i32, i32)>,
    /// The exceptions the original logs and goes on (`ExceptionLogger.logException`)
    pub logged: Vec<String>,
    /// The chunks and IsoWorld.currentCell, shared with the Lua state (its IsoGridSquare objects read them)
    pub grid: std::rc::Rc<std::cell::RefCell<WorldGrid>>,
    /// Each `IsoChunk.LoadChunk` the World Streamer ran, in order: wx, wy, and whether the save has the chunk's
    /// `map/<wx>/<wy>.bin` (else the original makes it brand new from the map)
    pub chunk_loads: Vec<(i32, i32, bool)>,
    /// Basements.getInstance().basementPlacements after `beforeLoadMetaGrid` (the save's `map_basements.bin`)
    pub basement_placements: Vec<BasementPlacement>,
    /// What the chunk jobs read, loaded at the first job (None: not yet; Err: could not be loaded, the jobs then
    /// leave their chunks empty and report `iso.IsoChunk.LoadChunk` as not ported)
    /// (shared with the Lua state: its squares read the sprites)
    pub chunk_tables: SharedTables,
    /// `chunk_tables` of a new game, whose `WorldDictionary.bin` the world scene writes later (session_world)
    pub tables_without_dictionary: NewGameTables,
    /// What the session reads back of the world the scene saves
    pub follow: super::session_world::SavedWorldFollow,
    /// The chunk files the port's reader could not read for a gap of its own (not in the original's log, `logged`):
    /// "Error loading chunk wx,wy: ... is not ported"; those chunks were made brand new from the map
    pub chunk_gaps: Vec<String>,
    /// VehiclesDB2.instance after its `init` (None before; no store without a save, or when it could not be made)
    pub vehicles_db: Option<VehiclesDb2>,
    /// Each vehicle row `VehiclesDB2.loadChunk` took on the World Streamer thread, in order: sqlId, the chunk's wx and
    /// wy, and the square vehicleLoaded computes (`new BaseVehicle` from there on is NOT PORTED)
    pub vehicles_loaded: Vec<LoadedVehicle>,
    /// ItemPickerJava's statics after `Parse` and `InitSandboxLootSettings`
    pub item_picker: ItemPickerJava,
    /// ItemConfigurator's statics after `Preprocess`
    pub item_configurator: ItemConfigurator,
    /// SpriteConfigManager.hasLoadErrors
    pub sprite_config_errors: bool,
    /// IsoWorld.init read getLuaTraits() once already
    lua_traits_read: bool,
    /// Core.poisonousBerry / poisonousMushroom
    pub poisonous: CorePoisonous,
    /// InstanceTracker's groups, MetaTracker's helicopter and alarms and StatisticsManager.instance after their `load`
    pub instance_tracker: InstanceTracker,
    pub helicopter: Helicopter,
    pub alarms: Vec<Alarm>,
    pub statistics: StatisticsManager,
    /// ZombiesZoneDefinition.s_zoneList and PersistentOutfits.instance after its `init`
    pub zombies_zone_definition: ZombiesZoneDefinition,
    pub persistent_outfits: PersistentOutfits,
    /// VehicleIDMap.instance
    pub vehicle_ids: VehicleIdMap,
    /// PlayerDB.allow
    pub player_db_allow: bool,
}

/// The game's tables the chunk loads read, loaded once per Continue (they are heavy).
pub struct ChunkTables {
    /// IsoSpriteManager.instance, the property alias map and the tile definitions' window sprite maps after the
    /// tile-definition part of IsoWorld.init (`IsoWorld::load_tile_definition_tables`; no texture is looked up, so
    /// no sprite gets `HasLightOnSprite`: the window client's textures are not wired here)
    pub sprites: IsoSpriteManager,
    pub alias: TilePropertyAliasMap,
    pub tile_definitions: TileDefinitions,
    /// WorldDictionary: the save's `WorldDictionary.bin`
    pub dictionary: DictionaryData,
    /// RecordedMedia: the save's `recorded_media.bin`, and media/lua/shared/RecordedMedia/recorded_media.lua
    pub recorded_media: RecordedMedia,
    pub recorded_media_lua: String,
    /// The lotpack CellLoader read last
    pub lotpack_cache: Option<(std::path::PathBuf, Vec<u8>)>,
    /// The item factory of `replace_chunk`, made by its first chunk
    pub item_factory: Option<crate::zombie::inventory::inventory_item_factory::ItemFactoryTables>,
    /// The script lookups of the items the Lua makes, made by its first item
    pub item_scripts: Option<crate::zombie::inventory::runtime::world::ScriptLookups>,
}

impl Default for WorldLoad {
    fn default() -> Self {
        WorldLoad {
            corpse: None,
            core_initial_size: (1280.0, 720.0),
            world: Default::default(),
            meta_grid: None,
            world_gen: Default::default(),
            start: Default::default(),
            systems: Default::default(),
            map_meta: None,
            map_meta_unread: false,
            hot_rooms: None,
            hot_saving: false,
            map_zone: None,
            map_animals: None,
            player: None,
            player0: None,
            inventory_given: None,
            spawn_square: None,
            chunk_map: HashMap::new(),
            s_world: None,
            logged: Vec::new(),
            grid: Default::default(),
            chunk_loads: Vec::new(),
            basement_placements: Vec::new(),
            chunk_tables: Default::default(),
            tables_without_dictionary: Default::default(),
            follow: Default::default(),
            chunk_gaps: Vec::new(),
            vehicles_db: None,
            vehicles_loaded: Vec::new(),
            item_picker: Default::default(),
            item_configurator: Default::default(),
            sprite_config_errors: false,
            lua_traits_read: false,
            poisonous: Default::default(),
            instance_tracker: Default::default(),
            helicopter: Default::default(),
            alarms: Vec::new(),
            statistics: Default::default(),
            zombies_zone_definition: Default::default(),
            persistent_outfits: Default::default(),
            vehicle_ids: Default::default(),
            player_db_allow: false,
        }
    }
}

/// The chunk load's calls out, for the session: what is not ported is collected for `not_ported`.
struct ChunkHost<'a> {
    save_dir: std::path::PathBuf,
    loads: &'a mut Vec<(i32, i32, bool)>,
    not_ported: Vec<&'static str>,
    log: Vec<String>,
    /// What IsoChunk.LoadChunk reads (None outside the World Streamer, or when the tables could not be loaded)
    data: Option<ChunkData<'a>>,
    /// VehiclesDB2.instance (None outside the World Streamer, or no store)
    vehicles: Option<&'a VehiclesDb2>,
    vehicles_loaded: Option<&'a mut Vec<LoadedVehicle>>,
    /// Exceptions the original logs (ExceptionLogger.logException) and goes on, for `WorldLoad::logged`
    exceptions: Vec<String>,
    /// The OnPostMapLoad event due
    post_map_load: Option<(i32, i32)>,
}

/// The tables, the meta grid and `Rand` the World Streamer's chunk loads use.
struct ChunkData<'a> {
    sprites: &'a mut IsoSpriteManager,
    alias: &'a TilePropertyAliasMap,
    tile_definitions: &'a TileDefinitions,
    dictionary: &'a DictionaryData,
    items: InventoryItemFactory<'a>,
    meta_grid: &'a mut crate::zombie::iso::iso_meta_grid::IsoMetaGrid,
    rand: &'a mut RandAbstract<CellularAutomatonRng>,
    logged: &'a mut Vec<String>,
    gaps: &'a mut Vec<String>,
    lotpack_cache: &'a mut Option<(std::path::PathBuf, Vec<u8>)>,
    media: std::path::PathBuf,
    basement_placements: &'a [BasementPlacement],
    locked_houses: i32,
    add_zombie_on_cell_load: bool,
}

impl ChunkHost<'_> {
    fn not_ported(&mut self, m: &'static str) {
        if !self.not_ported.contains(&m) {
            self.not_ported.push(m);
        }
    }
}

impl ChunkHost<'_> {
    fn record_load(&mut self, wx: i32, wy: i32) {
        let disk = self
            .save_dir
            .join("map")
            .join(wx.to_string())
            .join(format!("{wy}.bin"))
            .exists();
        self.loads.push((wx, wy, disk));
    }
}

impl ChunkLoadHost for ChunkHost<'_> {
    /// Without IsoChunkMap's statics (not reached from the World Streamer, which calls `load_chunk_in`): recorded
    /// only, the squares stay empty.
    fn load_chunk(&mut self, _chunk: &mut IsoChunk, wx: i32, wy: i32) -> bool {
        self.record_load(wx, wy);
        self.not_ported("iso.IsoChunk.LoadChunk");
        true
    }
    /// zombie.iso.IsoChunk.LoadChunk(wx, wy, null) on the job's chunk (`iso_chunk_load::load_chunk`).
    fn load_chunk_in(&mut self, st: &mut ChunkStatics, chunk: &mut IsoChunk) -> bool {
        let (wx, wy) = (chunk.wx, chunk.wy);
        self.record_load(wx, wy);
        let Some(d) = self.data.as_mut() else {
            // the tables could not be loaded: the squares stay empty, the chunk is taken as loaded
            self.not_ported("iso.IsoChunk.LoadChunk");
            return true;
        };
        let mut ctx = ChunkLoadContext {
            sprites: &mut *d.sprites,
            alias: d.alias,
            glass_removed_window_sprite_map: &d.tile_definitions.glass_removed_window_sprite_map,
            smashed_window_sprite_map: &d.tile_definitions.smashed_window_sprite_map,
            dictionary: d.dictionary,
            items: &d.items,
            meta_grid: &mut *d.meta_grid,
            rand: &mut *d.rand,
            save_dir: &self.save_dir,
            chunk_store: st,
            logged: &mut *d.logged,
            locked_houses: d.locked_houses,
            add_zombie_on_cell_load: d.add_zombie_on_cell_load,
            do_worldgen: true,
            do_foraging: true,
            media: &d.media,
            basement_placements: d.basement_placements,
            lotpack_cache: &mut *d.lotpack_cache,
            // CellLoader's missing tile names are not kept
            missing_tiles: Vec::new(),
            not_ported: Vec::new(),
            gaps: Vec::new(),
        };
        let loaded = iso_chunk_load::load_chunk(&mut ctx, chunk, wx, wy);
        let mut gaps = std::mem::take(&mut ctx.gaps);
        let not_ported = std::mem::take(&mut ctx.not_ported);
        d.gaps.append(&mut gaps);
        for m in not_ported {
            self.not_ported(m);
        }
        loaded
    }
    /// zombie.vehicles.VehiclesDB2.loadChunk (`VehiclesDb2::load_chunk`): the chunk's rows of the save's vehicles.db
    /// and the square of each; the BaseVehicle vehicleLoaded makes from them is NOT PORTED.
    fn vehicles_load_chunk(&mut self, chunk: &mut IsoChunk) {
        let Some(v) = self.vehicles else {
            return;
        };
        let r = v.load_chunk(Some(chunk));
        if !r.loaded.is_empty() {
            self.not_ported(
                "vehicles.VehiclesDB2$WorldStreamerThread.vehicleLoaded (new BaseVehicle)",
            );
        }
        if let Some(out) = self.vehicles_loaded.as_deref_mut() {
            for l in &r.loaded {
                out.push((l.buffer.id, chunk.wx, chunk.wy, l.square_x, l.square_y));
            }
        }
        if let Some(e) = r.exception {
            self.exceptions.push(e);
        }
    }
    /// zombie.iso.IsoChunk.loadInWorldStreamerThread (`IsoChunk::load_in_world_streamer_thread`)
    fn load_in_world_streamer_thread(&mut self, chunk: &mut IsoChunk) {
        match self.data.as_mut() {
            Some(d) => {
                let rand = &mut *d.rand;
                chunk.load_in_world_streamer_thread(d.sprites, d.meta_grid, d.alias, &mut |n| {
                    rand.next(n)
                })
            }
            None => self.not_ported("iso.IsoChunk.loadInWorldStreamerThread"),
        }
    }
    fn do_load_gridsquare(&mut self, _chunk: &mut IsoChunk) {
        self.not_ported("iso.IsoChunk.doLoadGridsquare");
    }
    /// zombie.iso.IsoChunk.setCache: `IsoCell.setCacheChunk`, which changes nothing in 42.21.0 (`IsoChunk::set_cache`,
    /// proven by the `zextents` oracle); the cell is not at hand here, so nothing is called.
    fn set_cache(&mut self, _chunk: &mut IsoChunk) {}
    fn debug_log(&mut self, line: &str) {
        self.log.push(line.to_string());
    }
    /// LoadCellBinaryChunk's `triggerEvent("OnPostMapLoad", cell, wx, wy)`, its last step: Lua is not at hand here, so
    /// `Session::load_cell_binary_chunk` runs it on return.
    fn on_post_map_load(&mut self, wx: i32, wy: i32) {
        self.post_map_load = Some((wx, wy));
    }
}

pub(super) struct Session<'a> {
    pub(super) s: &'a mut MenuSession,
    pub(super) load: &'a mut WorldLoad,
}

fn base(label: &str) -> &str {
    label.split('(').next().unwrap_or(label)
}

impl Session<'_> {
    fn media(&self) -> std::path::PathBuf {
        self.s.lm.loader.borrow().game_root().join("media")
    }
    pub(super) fn read_save_file(&self, name: &str) -> Option<Vec<u8>> {
        crate::vfs::read(&GameLoadingHost::file_in_current_save(self.s, name)).ok()
    }
    /// A file of the current save written whole; an exception is logged. The forced `--loading` preview has no save:
    /// nothing is written.
    fn write_save_file(&mut self, name: &str, data: &[u8]) {
        if !self.has_save() {
            return;
        }
        let path = GameLoadingHost::file_in_current_save(self.s, name);
        if let Err(e) = std::fs::write(path, data) {
            self.load.logged.push(format!("{name}: {e}"));
        }
    }

    /// WorldGenParams.INSTANCE as the Lua sees it (MapSpawnSelect sets a new world's seed there).
    fn world_gen_params(&self) -> Object {
        super::exposed_methods::singleton(
            &self.s.lm.statics,
            super::exposer::class_named("zombie.iso.worldgen.WorldGenParams"),
        )
    }

    /// zombie.iso.BrokenFences.onTileDefinitionsLoaded over the tables of this world.
    fn broken_fences_on_tile_definitions_loaded(&mut self) {
        self.ensure_chunk_tables();
        let fences = super::exposed_methods::singleton(
            &self.s.lm.statics,
            super::exposer::class_named("zombie.iso.BrokenFences"),
        );
        let mut loaded = self.load.chunk_tables.borrow_mut();
        let mut made = self.load.tables_without_dictionary.borrow_mut();
        let t = match (loaded.as_mut(), made.as_mut()) {
            (Some(Ok(t)), _) | (_, Some(t)) => t,
            // the tables' own failure is in the log
            _ => return,
        };
        if let Object::Userdata(u) = &fences {
            if let Some(f) = u
                .as_any()
                .downcast_ref::<super::exposed_world::BrokenFencesObject>()
            {
                let errors =
                    f.0.borrow()
                        .on_tile_definitions_loaded(&mut t.sprites, &t.alias);
                self.load.logged.extend(errors);
            }
        }
    }

    /// zombie.text.templating.TemplateText.Initialize
    fn template_text_initialize(&mut self) -> Result<(), String> {
        let state = self.s.lm.statics.clone();
        let log = state
            .state
            .world_state
            .borrow_mut()
            .template_text
            .initialize();
        self.load.logged.extend(log);
        self.trigger("OnTemplateTextInit", &[])
    }

    /// zombie.world.moddata.GlobalModData.init: the tables of `global_mod_data.bin`, then the event with
    /// `WorldDictionary.isIsNewGame()` (true until something says otherwise).
    fn global_mod_data_init(&mut self) -> Result<(), String> {
        let data = self.read_save_file("global_mod_data.bin");
        let state = self.s.lm.statics.clone();
        let r = {
            let mut w = state.state.world_state.borrow_mut();
            w.mod_data.reset();
            w.mod_data.load_live(data.as_deref())
        };
        if let Err(e) = r {
            self.load.logged.push(e);
            return Err("java.io.IOException: Error loading GlobalModData.".into());
        }
        let new_game = self.s.loading.world_dictionary_is_new_game.unwrap_or(true);
        self.trigger("OnInitGlobalModData", &[Object::Boolean(new_game)])
    }

    /// zombie.PersistentOutfits.init: the outfits of the game's clothing and of the Lua's zone definitions
    /// (`ZombiesZoneDefinition.init` runs again for each world: the original's `dirty` flag only saves that work; the
    /// vehicle stories register none), the seeds drawn, or the save's from `z_outfits.bin`, written back.
    fn persistent_outfits_init(&mut self) -> Result<(), String> {
        let client = self.client()?;
        let manager = OutfitManager::init(&client.root)?
            .ok_or("java.lang.NullPointerException: OutfitManager.instance")?;
        let mut outfits = std::mem::take(&mut self.load.persistent_outfits);
        outfits.init(&manager, false, &mut |n| {
            client.rand_standard.borrow_mut().next(n)
        });
        let global = KahluaTableImpl::rawget(&self.s.lm.env, &Object::str("ZombiesZoneDefinition"))
            .and_then(|t| ZombiesZoneDefinition::init(&t))
            .map_err(|e| format!("ZombiesZoneDefinition: {e:?}"));
        let zones = match global {
            Ok(z) => z,
            Err(e) => {
                self.load.persistent_outfits = outfits;
                return Err(e);
            }
        };
        zones.register_custom_outfits(&mut outfits);
        if let Some(data) = self.read_save_file("z_outfits.bin") {
            self.load.logged.extend(outfits.load(&data).err());
        }
        self.write_save_file("z_outfits.bin", &outfits.save());
        self.load.zombies_zone_definition = zones;
        self.load.persistent_outfits = outfits;
        Ok(())
    }

    /// zombie.buildingRooms.BuildingRoomsEditor.load: the buildings players defined and the map ones they removed
    /// (`player_buildings.bin`). With none there is nothing to apply. NOT PORTED: putting them in the world.
    fn building_rooms_load(&mut self) {
        let Some(data) = self.read_save_file("player_buildings.bin") else {
            return;
        };
        let mut file = PlayerRoomsFile::default();
        self.load.logged.extend(file.load(&data).err());
        if !(file.buildings.is_empty() && file.removed_buildings.is_empty()) {
            self.s.not_ported(
                "buildingRooms.BuildingRoomsEditor.load (applying the buildings of player_buildings.bin)",
            );
        }
    }

    fn game_map(&self) -> String {
        self.s.lm.statics.state.game.borrow().game_map.clone()
    }

    /// SandboxOptions.instance (made on first use, as the Lua sees it).
    pub(super) fn sandbox(
        &mut self,
    ) -> Result<std::rc::Rc<super::exposed_methods::SandboxOptionsObject>, String> {
        let lm = &mut self.s.lm;
        super::exposed_methods::sandbox_options_instance(&lm.statics, &mut lm.thread)
            .map_err(|e| format!("{e:?}"))
    }

    /// zombie.SandboxOptions.load(): `map_sand.bin` into SandboxOptions.instance, then handleOldZombiesFile1,
    /// applySettings and toLua; no file, or an exception (logged), resets it to the defaults and runs updateFromLua.
    fn sandbox_load(&mut self) -> Result<(), String> {
        let o = self.sandbox()?;
        if let Some(data) = self.read_save_file("map_sand.bin") {
            let r = o.0.borrow_mut().load(&data);
            match r {
                Ok(()) => {
                    let zombies = GameLoadingHost::file_in_current_save(self.s, "zombies.ini");
                    o.0.borrow_mut()
                        .handle_old_zombies_file1(&zombies.to_string_lossy());
                    let log = std::mem::take(&mut o.0.borrow_mut().log);
                    self.load.logged.extend(log);
                    super::exposed_game_time::with_game_time(&self.s.lm.statics, |g| {
                        o.0.borrow().apply_settings(g)
                    });
                    return self.sandbox_to_lua(&o);
                }
                Err(e) => self.load.logged.push(e),
            }
        }
        // a new game: the player's choices are in SandboxVars (the creation screen's SandboxOptions.toLua)
        o.0.borrow_mut().reset_to_default();
        let vars = self.sandbox_vars()?;
        let mut r = Ok(());
        super::exposed_game_time::with_game_time(&self.s.lm.statics, |g| {
            r = o.0.borrow_mut().update_from_lua(&vars, g);
        });
        let log = std::mem::take(&mut o.0.borrow_mut().log);
        self.load.logged.extend(log);
        r.map_err(|e| format!("{e:?}"))
    }

    /// `(KahluaTable) LuaManager.env.rawget("SandboxVars")`
    fn sandbox_vars(&self) -> Result<TableRef, String> {
        let env = self.s.lm.statics.env().map_err(|e| format!("{e:?}"))?;
        match KahluaTableImpl::rawget(&env, &Object::str("SandboxVars"))
            .map_err(|e| format!("{e:?}"))?
        {
            Object::Table(t) => Ok(t),
            _ => Err("java.lang.NullPointerException: SandboxVars".into()),
        }
    }

    /// zombie.SandboxOptions.handleOldZombiesFile2: an old save's `zombies.ini` is deleted and `map_sand.bin`, with its
    /// options, written (saveCurrentGameBinFile). An exception is logged.
    fn handle_old_zombies_file2(&mut self) -> Result<(), String> {
        let file = GameLoadingHost::file_in_current_save(self.s, "zombies.ini");
        if !Path::new(&file).exists() {
            return Ok(());
        }
        // `file.delete()`'s failure is not looked at
        let _ = std::fs::remove_file(&file);
        let bytes = self.sandbox()?.0.borrow().save();
        let bin = GameLoadingHost::file_in_current_save(self.s, "map_sand.bin");
        if let Err(e) = std::fs::write(bin, bytes) {
            self.load.logged.push(e.to_string());
        }
        Ok(())
    }

    /// The session's ScriptManager.instance.
    pub(super) fn client(
        &self,
    ) -> Result<std::rc::Rc<crate::zombie::game_window::ClientStartup>, String> {
        let client = self.s.lm.statics.state.client.borrow().clone();
        client
            .filter(|c| c.shared.get().is_some())
            .ok_or_else(|| "ScriptManager.instance before GameWindow.initShared".into())
    }

    /// zombie.inventory.ItemPickerJava.Parse: the loot distributions of the session's Lua.
    fn item_picker_parse(&mut self) -> Result<(), String> {
        let client = self.client()?;
        let env = self.s.lm.env.clone();
        self.load
            .item_picker
            .parse(&env, &client)
            .map_err(|e| format!("{e:?}"))
    }

    /// zombie.ZomboidGlobals.toLua: only looks for the Lua table `ZomboidGlobals`, and says so when it is missing.
    fn zomboid_globals_to_lua(&mut self) -> Result<(), String> {
        let env = self.s.lm.statics.env().map_err(|e| format!("{e:?}"))?;
        let globals = KahluaTableImpl::rawget(&env, &Object::str("ZomboidGlobals"))
            .map_err(|e| format!("{e:?}"))?;
        if globals.is_nil() {
            GameLoadingHost::debug_general(self.s, "ERROR: ZomboidGlobals table undefined in Lua");
        }
        Ok(())
    }

    /// zombie.GameTime.init on GameTime.instance.
    fn game_time_init(&mut self) -> Result<(), String> {
        let helicopter = self
            .sandbox()?
            .0
            .borrow()
            .get_int("Helicopter")
            .unwrap_or(1);
        let client = self.client()?;
        let mut rand = client.rand_standard.borrow_mut();
        super::exposed_game_time::with_game_time(&self.s.lm.statics, |g| {
            g.init(helicopter, &mut |min, max| rand.next_range(min, max))
        });
        Ok(())
    }

    /// zombie.world.WorldDictionary.init: a new world's dictionary is made, a saved one is brought up to the
    /// loaded scripts, and either is written to the save. A world without a save folder (the forced `--loading` preview) writes nothing.
    fn world_dictionary_init(&mut self) -> Result<(), String> {
        use crate::zombie::world::world_dictionary;
        let client = self.client()?;
        let scripts = client
            .shared
            .get()
            .map(|s| &s.scripts)
            .ok_or("no scripts")?;
        if !self.has_save() {
            self.s
                .not_ported("world.WorldDictionary.init (a world without a save folder)");
            return Ok(());
        }
        let dir = GameLoadingHost::current_save_dir(self.s);
        let now = GameLoadingHost::current_time_millis(self.s);
        let time = super::exposed_calendar::format_date("yyyy/MM/dd HH:mm:ss", now)
            .map_err(|e| format!("{e:?}"))?;
        let world = world_dictionary::InitWorld {
            save_dir: Path::new(&dir),
            save_world: &GameLoadingHost::game_save_world(self.s),
            time: &time,
            epoch_second: now.div_euclid(1000),
        };
        let data = world_dictionary::init(&world, scripts)?;
        // the World Streamer reads the world's chunks with it
        if let Some(mut t) = self.load.tables_without_dictionary.take() {
            t.dictionary = data;
            *self.load.chunk_tables.borrow_mut() = Some(Ok(t));
        } else if let Some(Ok(t)) = self.load.chunk_tables.borrow_mut().as_mut() {
            t.dictionary = data;
        }
        Ok(())
    }

    /// Core.gameSaveWorld names a save in a cache folder (not so in the forced `--loading` preview).
    pub(super) fn has_save(&self) -> bool {
        let named = !self
            .s
            .lm
            .statics
            .state
            .game
            .borrow()
            .game_save_world
            .is_empty();
        named && !GameLoadingHost::cache_dir(self.s).is_empty()
    }

    /// zombie.inventory.ItemConfigurator.Preprocess over the meta grid, the scripts and the tiles of this world.
    fn item_configurator_preprocess(&mut self) -> Result<(), String> {
        use crate::zombie::inventory::item_configurator::has_item_configs;
        let client = self.client()?;
        let scripts = client
            .shared
            .get()
            .map(|s| &s.scripts)
            .ok_or("no scripts")?;
        let Some(grid) = self.load.meta_grid.as_ref() else {
            return Err("java.lang.NullPointerException: Preprocess before CreateStep1".into());
        };
        let loaded = self.load.chunk_tables.borrow();
        let made = self.load.tables_without_dictionary.borrow();
        let t = match (loaded.as_ref(), made.as_ref()) {
            (Some(Ok(t)), _) | (_, Some(t)) => t,
            // the tables' own failure is in the log
            _ => return Ok(()),
        };
        self.load
            .item_configurator
            .preprocess(grid, scripts, &t.sprites, &t.alias);
        drop((loaded, made));
        if has_item_configs(scripts) {
            self.s
                .not_ported("scripting.itemConfig.ItemConfig.BuildBuckets");
        }
        Ok(())
    }

    /// zombie.scripting.ScriptManager.hasLoadErrors(boolean): an exception outside a script, else (`only_critical`
    /// false, in debug mode) one in any script; no ScriptType is critical (`isCritical` is false for all).
    fn scripts_have_load_errors(&self, only_critical: bool) -> bool {
        let Ok(client) = self.client() else {
            return false;
        };
        let Some(s) = client.shared.get().map(|s| &s.scripts) else {
            return false;
        };
        let own = s.craft_recipe_post_init_error.is_some()
            || s.craft_recipe_scripts_loaded_error.is_some()
            || s.xui_parse_error.is_some();
        let in_scripts = !(s.item_errors.is_empty()
            && s.craft_recipe_errors.is_empty()
            && s.vehicle_errors.is_empty()
            && s.xui_errors.is_empty()
            && s.sound_errors.is_empty()
            && s.audio_script_errors.is_empty());
        own || !only_critical && in_scripts
    }

    /// zombie.SandboxOptions.toLua: every option writes its value to the Lua global `SandboxVars`.
    fn sandbox_to_lua(
        &mut self,
        o: &super::exposed_methods::SandboxOptionsObject,
    ) -> Result<(), String> {
        let vars = self.sandbox_vars()?;
        let o = o.0.borrow();
        (0..o.get_num_options())
            .try_for_each(|i| o.to_table(i, &vars))
            .map_err(|e| format!("{e:?}"))
    }

    /// The meta grid's sandbox inputs from SandboxOptions.instance: `alarm`, `alarmDecay`, and `doesPowerGridExist()`
    /// (`IsoWorld.getWorldAgeDays()`, GameTime's world age in days as a float, at most `elecShutModifier`).
    fn alarm_settings(&mut self) -> Result<AlarmSettings, String> {
        let o = self.sandbox()?;
        let o = o.0.borrow();
        let int = |name: &str| {
            o.get_int(name)
                .ok_or_else(|| format!("no sandbox option {name}"))
        };
        let hours = self.s.game_time().get_world_age_hours();
        // GameTime.getWorldAgeDaysSinceBegin: hours / 24 + (timeSinceApo - 1) * 30
        let days = (hours / 24.0 + f64::from((int("TimeSinceApo")? - 1) * 30)) as f32;
        Ok(AlarmSettings {
            last_stand: GameLoadingHost::game_mode(self.s) == "LastStand",
            power_grid_exists: days <= int("ElecShutModifier")? as f32,
            alarm: int("Alarm")?,
            alarm_decay: int("AlarmDecay")?,
        })
    }

    /// LuaEventManager.triggerEvent("OnLoadMapZones"): the handlers run with the meta grid lent to Lua
    /// (`exposed_map_zones`), which registers the map's zones, streets, water, spawn origins and basements.
    fn load_map_zones(&mut self) -> Result<(), String> {
        let state = self.s.lm.statics.clone();
        // what WorldMapVisited.getInstance reads of the world
        state.state.map_visited.borrow_mut().world = self.load.meta_grid.as_ref().map(|g| {
            let bounds = crate::zombie::world_map::world_map_visited::GridBounds {
                min_x: g.min_x,
                min_y: g.min_y,
                max_x: g.max_x,
                max_y: g.max_y,
            };
            let file = GameLoadingHost::file_in_current_save(self.s, "map_visited.bin");
            (bounds, file)
        });
        // MapFiles.getCurrentMapFiles, for the world map
        *state.state.map_files.borrow_mut() =
            self.load.meta_grid.as_ref().map_or_else(Vec::new, |g| {
                let files = g
                    .map_files
                    .iter()
                    .map(|m| crate::zombie::iso::map_files::MapFiles {
                        map_directory_name: m.map_directory_name.clone(),
                        map_directory_absolute_path: m.map_directory_absolute_path.clone(),
                        info_headers: Default::default(),
                        info_header_names: Vec::new(),
                        info_file_names: Default::default(),
                        bg_has_cell: m.bg_has_cell.clone(),
                        bg_has_cell300: m.bg_has_cell300.clone(),
                        ..*m
                    });
                files.collect()
            });
        state.state.map_zones.borrow_mut().grid = self.load.meta_grid.take();
        let r = self.trigger("OnLoadMapZones", &[]);
        let mut m = state.state.map_zones.borrow_mut();
        self.load.meta_grid = m.grid.take();
        self.load.logged.append(&mut m.log);
        r
    }

    /// zombie.basements.Basements.beforeLoadMetaGrid: the placements and basement buildings merged into the meta grid
    /// (they are part of the ids `map_meta.bin` names). A saved world has them in `map_basements.bin`; for a new one they
    /// are drawn from the world seed and written there (`writeSavefile`).
    fn basements_before_load(&mut self) -> Result<(), String> {
        use crate::zombie::basements::Basements;
        let media = self.media();
        let seed = self.load.world_gen.get_seed();
        let saved = self.read_save_file("map_basements.bin");
        // what basements.lua and the "Basement" objects registered during OnLoadMapZones
        let per_map = self.s.lm.statics.state.map_zones.borrow().basements.clone();
        let Some(g) = self.load.meta_grid.as_mut() else {
            return Err("java.lang.NullPointerException: Basements before CreateStep1".into());
        };
        let b = match saved {
            Some(saved) => Basements::before_load_meta_grid_from_save_with(per_map, g, &saved)?,
            None => {
                let (b, saved) = Basements::before_load_meta_grid_with(per_map, &media, g, seed)?;
                self.write_save_file("map_basements.bin", &saved);
                b
            }
        };
        self.load.basement_placements = b.basement_placements;
        self.load.logged.extend(b.log);
        Ok(())
    }

    /// zombie.iso.IsoMetaGrid.load(String, BiConsumer): `map_zone.bin` through `loadZone` or `map_animals.bin` through
    /// `loadAnimalZones`, with world version -1 (read from the file); no file is nothing, an exception is logged.
    fn zones_load(&mut self, animals: bool) -> Result<(), String> {
        let name = if animals {
            "map_animals.bin"
        } else {
            "map_zone.bin"
        };
        let Some(data) = self.read_save_file(name) else {
            return Ok(());
        };
        let Some(g) = self.load.meta_grid.as_mut() else {
            return Err(format!(
                "java.lang.NullPointerException: {name} before CreateStep1"
            ));
        };
        let mut b = ByteBuffer::wrap_slice_buffer(&data);
        if animals {
            match g.load_animal_zones(&mut b, -1) {
                Ok(m) => {
                    self.load.logged.extend(m.log.iter().cloned());
                    self.load.map_animals = Some(m);
                }
                Err(e) => self.load.logged.push(e),
            }
        } else {
            match g.load_zone(&mut b, -1) {
                Ok(m) => {
                    self.load.logged.extend(m.log.iter().cloned());
                    self.load.map_zone = Some(m);
                }
                Err(e) => self.load.logged.push(e),
            }
        }
        Ok(())
    }

    /// zombie.iso.IsoMetaGrid.loadCells("metagrid", "metacell_(-?[0-9]+)_(-?[0-9]+)\.bin", IsoMetaCell::load): the
    /// save's `metagrid` folder (files in name order, see `load_metacells`).
    fn metacells_load(&mut self) -> Result<(), String> {
        let dir = GameLoadingHost::current_save_dir(self.s);
        let Some(g) = self.load.meta_grid.as_mut() else {
            return Err("java.lang.NullPointerException: loadCells before CreateStep1".into());
        };
        let log = g.load_metacells(Path::new(&dir));
        self.load.logged.extend(log);
        Ok(())
    }

    /// zombie.iso.IsoMetaGrid.load(): `map_meta.bin` into the meta grid; no file is nothing, an exception is logged.
    /// The `compact()` of the cells' id maps has no counterpart here. A file of this port before 2026-12-24 has no
    /// stash block (the original fails on it): it is read as having the lists StashSystem.init just made.
    fn meta_grid_load(&mut self) -> Result<(), String> {
        let Some(mut data) = self.read_save_file("map_meta.bin") else {
            return Ok(());
        };
        let Some(g) = self.load.meta_grid.as_mut() else {
            return Err(
                "java.lang.NullPointerException: IsoMetaGrid.load before CreateStep1".into(),
            );
        };
        let no_stashes = is_missing_stash_block(&data);
        if no_stashes {
            data.extend([0; 12]);
        }
        let client = self.s.lm.statics.state.client.borrow().clone();
        let client = client.ok_or("IsoMetaGrid.load before Rand.init")?;
        let rand = &mut *client.rand_standard.borrow_mut();
        let input = &mut ByteBuffer::wrap_slice_buffer(&data);
        match g.load(input, MetaSide::SinglePlayer, rand) {
            Ok(m) => {
                self.load.logged.extend(m.log.iter().cloned());
                if let Some(saved) = m.stash_system.as_ref().filter(|_| !no_stashes) {
                    let state = &self.s.lm.statics.state;
                    state.world_state.borrow_mut().stash.load(saved);
                }
                self.load.map_meta = Some(m);
            }
            Err(e) => {
                self.load.map_meta_unread = true;
                self.load.logged.push(e);
            }
        }
        Ok(())
    }

    /// zombie.iso.IsoWorld.LoadPlayerForInfo (single player): `map_p.bin` when it exists ("PLYR" and the server
    /// player id optional, the id string, then worldX, worldY and IsoChunkMap.worldXa/Ya/Za); otherwise
    /// PlayerDB.importPlayersFromVehiclesDB and `loadLocalPlayerInfo(1)`. `IsoWorld.saveoffsetx/y` are 0.
    fn load_player_for_info(&mut self) -> Result<bool, String> {
        if let Some(data) = self.read_save_file("map_p.bin") {
            let mut b = ByteBuffer::wrap_slice_buffer(&data);
            if b.get_bytes(4)? == b"PLYR" {
                b.get_int()?;
            } else {
                b.set_position(0)?;
            }
            read_string(&mut b)?;
            let world = (b.get_int()?, b.get_int()?);
            for name in ["worldXa", "worldYa", "worldZa"] {
                let v = b.get_int()?;
                self.load.chunk_map.insert(name.into(), v);
            }
            self.load.s_world = Some(world);
            return Ok(true);
        }
        let dir = GameLoadingHost::current_save_dir(self.s);
        // VehiclesDB2.importPlayersFromOldDB: only a vehicles.db of the old format has a `localPlayers` table
        let vehicles = Path::new(&dir).join("vehicles.db");
        if vehicles.exists() && player_db::load_local_players(&vehicles).is_ok() {
            self.s
                .not_ported("savefile.PlayerDB.importPlayersFromVehiclesDB");
        }
        self.load_local_player_info(&Path::new(&dir).join("players.db"), 1)
    }

    /// zombie.iso.IsoCell.LoadPlayer (single player): `map_p.bin` (an old save's player file, NOT PORTED) when it
    /// exists, otherwise PlayerDB.importPlayersFromVehiclesDB and `loadLocalPlayer(1)`.
    fn load_player(&mut self) -> Result<bool, String> {
        let dir = GameLoadingHost::current_save_dir(self.s);
        if Path::new(&dir).join("map_p.bin").exists() {
            self.s.not_ported("iso.IsoCell.LoadPlayer (map_p.bin)");
            return Ok(false);
        }
        let vehicles = Path::new(&dir).join("vehicles.db");
        if vehicles.exists() && player_db::load_local_players(&vehicles).is_ok() {
            self.s
                .not_ported("savefile.PlayerDB.importPlayersFromVehiclesDB");
        }
        Ok(self.load_local_player(&Path::new(&dir).join("players.db"), 1))
    }

    /// zombie.savefile.PlayerDB.loadLocalPlayer: `loadPlayer(sqlId, player)` (the row's data through IsoPlayer.load;
    /// a dead row's health set to 0 is NOT PORTED), the player becoming IsoPlayer.players[0]; then the cell's chunk map
    /// centres on its chunk (`IsoWorld.saveoffsetx/y` are 0). An exception is logged and gives false.
    fn load_local_player(&mut self, db: &Path, sql_id: i32) -> bool {
        let Some(player) = self.read_local_player(db, sql_id) else {
            return false;
        };
        let (x, y) = (player.character.moving.x, player.character.moving.y);
        if let Some(cell) = self.load.grid.borrow_mut().cell.as_mut() {
            cell.chunk_map[0].world_x = fastfloor(x / 8.0);
            cell.chunk_map[0].world_y = fastfloor(y / 8.0);
        }
        // `IsoPlayer.getInstance() == null`: the new IsoPlayer is the instance and players[0] (made here once
        // loaded; a failed load leaves none, where the original keeps an unloaded player: NOT PORTED)
        let now = self.s.lm.statics.platform.current_time_millis.get();
        let o = super::exposed_player::IsoPlayerObject::new(player, now);
        let state = &self.s.lm.statics.state;
        if state.iso_player_instance.borrow().is_none() {
            let lua = super::exposed_player::object(&o);
            *state.iso_player_instance.borrow_mut() = Some(lua.clone());
            state.iso_players.borrow_mut()[0] = Some(lua);
        }
        self.load.player0 = Some(o);
        true
    }

    /// PlayerDB.loadPlayer: the row's data through IsoPlayer.load. An exception is logged and gives None.
    fn read_local_player(&mut self, db: &Path, sql_id: i32) -> Option<IsoPlayer> {
        let row = match player_db::load_local_players(db) {
            Ok(rows) => rows.into_iter().find(|p| p.sql_id == sql_id),
            Err(e) => {
                self.load.logged.push(e);
                return None;
            }
        }?;
        let body_sandbox = match self.sandbox() {
            Ok(o) => {
                let o = o.0.borrow();
                let opt = |n: &str| o.get_int(n).unwrap_or(0);
                BodySandbox {
                    transmission: opt("ZombieLore.Transmission"),
                    mortality: opt("ZombieLore.Mortality"),
                    injury_severity: opt("InjurySeverity"),
                }
            }
            Err(e) => {
                self.load.logged.push(e);
                return None;
            }
        };
        let client = self.s.lm.statics.state.client.borrow().clone();
        let scripts = client
            .as_ref()
            .and_then(|c| c.shared.get())
            .map(|s| &s.scripts);
        let tables = self.load.chunk_tables.clone();
        let tables = tables.borrow();
        let rand = client.as_ref().map(|c| &c.rand_standard);
        let loaded = match (tables.as_ref(), scripts, rand) {
            (Some(Ok(t)), Some(scripts), Some(rand)) => {
                let mut items = InventoryItemFactory::new(
                    &t.dictionary,
                    scripts,
                    t.recorded_media.clone(),
                    &t.recorded_media_lua,
                );
                items.set_flatpack_sprites(&t.sprites, &t.alias);
                let mut b = ByteBuffer::wrap(&row.data);
                IsoPlayer::load(
                    &mut b,
                    row.world_version,
                    &items,
                    &t.dictionary,
                    &body_sandbox,
                    &mut *rand.borrow_mut(),
                )
            }
            _ => Err(
                "IsoCell.LoadPlayer: the chunk tables or the scripts are not loaded".to_string(),
            ),
        };
        match loaded {
            Ok(player) => {
                if row.is_dead {
                    self.s
                        .not_ported("savefile.PlayerDB.loadPlayer (a dead player's health)");
                }
                Some(player)
            }
            Err(e) => {
                self.load.logged.push(e);
                None
            }
        }
    }

    /// zombie.savefile.PlayerDB.loadLocalPlayerInfo: the row without its data; worldXa/Ya/Za are the floored
    /// position, SWorldX/Y[0] its chunk (8 squares). A failed read is logged and gives false.
    fn load_local_player_info(&mut self, db: &Path, sql_id: i32) -> Result<bool, String> {
        let p = match player_db::load_everything_except_bytes(db, sql_id) {
            Ok(Some(p)) => p,
            Ok(None) => return Ok(false),
            Err(e) => {
                self.load.logged.push(e);
                return Ok(false);
            }
        };
        for (name, v) in [("worldXa", p.x), ("worldYa", p.y), ("worldZa", p.z)] {
            self.load.chunk_map.insert(name.into(), fastfloor(v));
        }
        self.load.s_world = Some((fastfloor(p.x / 8.0), fastfloor(p.y / 8.0)));
        self.load.player = Some(p);
        Ok(true)
    }

    /// IsoMetaGrid.CreateStep1: the map folders of `Core.gameMap`, then (the loader threads) every cell's lot header.
    fn create_step1(&mut self) -> Result<(), String> {
        let media = self.media();
        let dirs = IsoMetaGrid::lot_directories(&media, &self.game_map());
        let p = &self.load.world_gen;
        let mut g = IsoMetaGrid::default();
        g.create_step1(
            &media,
            &dirs,
            (p.min_x_cell, p.min_y_cell, p.max_x_cell, p.max_y_cell),
        )?;
        // the world generator's Voronoi values are not wired here
        let s = &mut *self.s;
        for e in g.load_all_cells(&mut |n| GameLoadingHost::rand_next(s, n), &mut |_, _| {
            Vec::new()
        }) {
            self.load.logged.push(e);
        }
        let bounds = [g.min_x, g.min_y, g.max_x, g.max_y];
        self.s.lm.statics.state.meta_grid_bounds.set(Some(bounds));
        self.load.meta_grid = Some(g);
        Ok(())
    }

    fn create_step2(&mut self) -> Result<(), String> {
        let Some(mut g) = self.load.meta_grid.take() else {
            return Err(
                "java.lang.NullPointerException: IsoMetaGrid.CreateStep2 before CreateStep1".into(),
            );
        };
        let alarm = self.alarm_settings()?;
        let rand = std::cell::RefCell::new(&mut *self.s);
        g.create_step2(
            &alarm,
            &mut |n| GameLoadingHost::rand_next(*rand.borrow_mut(), n),
            &mut |a, b| a + GameLoadingHost::rand_next(*rand.borrow_mut(), b - a),
        );
        self.load.meta_grid = Some(g);
        Ok(())
    }

    /// GameTime.load(): `map_t.bin` into GameTime.instance and ClimateManager.instance, both made just before by
    /// GameLoadingState (`new_game_time`, `new_climate_manager`); a broken file is logged.
    fn game_time_load(&mut self) {
        let Some(data) = self.read_save_file("map_t.bin") else {
            return;
        };
        let mut gt = self.s.game_time();
        let mut core = std::mem::take(&mut self.load.poisonous);
        let mut log = Vec::new();
        let version = self.load.world.saved_world_version;
        let statics = self.s.lm.statics.clone();
        let r = super::exposed_game_time::with_climate(&statics, |cm| {
            gt.load(
                &data,
                version,
                MetaSide::SinglePlayer,
                &mut core,
                cm,
                &mut log,
            )
        })
        .and_then(|r| r);
        self.load.poisonous = core;
        self.load.logged.extend(log);
        if let Err(e) = r {
            self.load.logged.push(e);
        }
        super::exposed_game_time::set_loaded_game_time(&statics, gt);
    }

    /// zombie.vehicles.VehiclesDB2.init on the save's folder; without a save name (the forced `--loading` preview) as
    /// with Core.isNoSave, so nothing is written. Where the original logs the failure and exits the game, the port logs
    /// it and goes on without a store.
    fn vehicles_db_init(&mut self) {
        let save = self
            .has_save()
            .then(|| std::path::PathBuf::from(GameLoadingHost::current_save_dir(self.s)));
        // the connection of an earlier load goes first (VehiclesDB2.Reset on leaving the game)
        self.load.vehicles_db = None;
        let db = VehiclesDb2::init(save.as_deref(), &mut self.load.logged);
        self.load.vehicles_db = Some(db.unwrap_or_else(|e| {
            eprintln!("{e}");
            self.load.logged.push(e);
            VehiclesDb2::default()
        }));
    }

    /// `LuaEventManager.triggerEvent(name, params)` on the loading thread, which owns the Lua state: run at once.
    pub(super) fn trigger(&mut self, name: &str, params: &[Object]) -> Result<(), String> {
        if let Err(e) = self.s.fire(name, params) {
            eprintln!("{e}");
        }
        Ok(())
    }
}

impl Session<'_> {
    fn chunk_host(&mut self) -> ChunkHost<'_> {
        ChunkHost {
            save_dir: GameLoadingHost::current_save_dir(self.s).into(),
            loads: &mut self.load.chunk_loads,
            not_ported: Vec::new(),
            log: Vec::new(),
            data: None,
            vehicles: None,
            vehicles_loaded: None,
            exceptions: Vec::new(),
            post_map_load: None,
        }
    }

    /// IsoPlayer.instance during IsoWorld.init. The forced `--loading` preview has none (no character was chosen): what
    /// `call` would do to it is reported.
    fn player0(
        &mut self,
        call: &str,
    ) -> Option<std::rc::Rc<super::exposed_player::IsoPlayerObject>> {
        let p = self.load.player0.clone();
        if p.is_none() {
            self.s
                .not_ported(&format!("{call} (a world without a chosen character)"));
        }
        p
    }

    fn with_player(
        &mut self,
        call: &str,
        f: fn(&crate::zombie::game_window::Shared, &super::exposed_player::IsoPlayerObject),
    ) -> Result<(), String> {
        let Some(p) = self.player0(call) else {
            return Ok(());
        };
        let client = self.client()?;
        if let Some(shared) = client.shared.get() {
            f(shared, &p);
        }
        Ok(())
    }

    fn init_poisonous(&mut self, mushroom: bool) -> Result<String, String> {
        let client = self.client()?;
        let mut rand = client.rand_standard.borrow_mut();
        let mut next = |min, max| rand.next_range(min, max);
        Ok(new_game_player::init_poisonous(&mut next, mushroom))
    }

    /// zombie.iso.IsoGridSquare.isFree(false) of the spawn square; None when the cell has no such square.
    fn spawn_square_is_free(&self) -> Result<Option<bool>, String> {
        let grid = self.load.grid.borrow();
        let (Some((x, y, z)), Some(cell)) = (self.load.spawn_square, grid.cell.as_ref()) else {
            return Ok(None);
        };
        let square = cell.chunk_map[0].cell_grid_square(&grid.chunks, x, y, z)?;
        Ok(square.map(|sq| sq.is_free(false, false)))
    }

    /// `sqx.getRoom()`: the RoomDef of the spawn square.
    fn spawn_room(&self) -> Option<crate::zombie::iso::iso_meta_grid::RoomRef> {
        let (x, y, z) = self.load.spawn_square?;
        self.load.meta_grid.as_ref()?.get_room_at(x, y, z)
    }

    /// zombie.iso.areas.IsoBuilding.setAllExplored(true) of the spawn building. NOT PORTED: setHourSeenToCurrent of its
    /// squares (`IsoGridSquare.hourLastSeen` is not kept).
    fn building_all_explored(&mut self) {
        let room = self.spawn_room();
        let Some(g) = self.load.meta_grid.as_mut() else {
            return;
        };
        if let Some(b) = room.and_then(|r| g.room(r).building) {
            g.building_defs[b.0 as usize].alarmed = false;
            for r in g.building(b).rooms.clone() {
                g.room_defs[r.0 as usize].explored = true;
            }
        }
    }

    /// zombie.iso.IsoWorld.setBasementAllExplored: the buildings over the spawn building's rectangle that go below ground
    fn basement_all_explored(&mut self) {
        let room = self.spawn_room();
        let Some(g) = self.load.meta_grid.as_mut() else {
            return;
        };
        let Some(b) = room.and_then(|r| g.room(r).building) else {
            return;
        };
        let (x, y, w, h) = {
            let d = g.building(b);
            (d.x, d.y, d.x2 - d.x, d.y2 - d.y)
        };
        for b in g.get_buildings_intersecting(x, y, w, h) {
            if g.building(b).get_min_level(&g.room_defs) < 0 {
                for r in g.building(b).rooms.clone() {
                    g.room_defs[r.0 as usize].explored = true;
                }
            }
        }
    }

    /// `triggerEvent("OnNewGame", player, sq)`, with the meta grid lent to Lua (`MapZones::grid`): createKeyRing looks
    /// for the building the player stands in.
    fn on_new_game(&mut self) -> Result<(), String> {
        let state = self.s.lm.statics.clone();
        let Some(player) = self.player0("Lua.LuaEventManager.triggerEvent(OnNewGame)") else {
            return Ok(());
        };
        let player = super::exposed_player::object(&player);
        let square = self.load.spawn_square.map_or(Object::Nil, |(x, y, z)| {
            let square = super::exposed_player::square_object(&state.state, x, y, z);
            Object::Userdata(square)
        });
        state.state.map_zones.borrow_mut().grid = self.load.meta_grid.take();
        let r = self.trigger("OnNewGame", &[player, square]);
        self.load.meta_grid = state.state.map_zones.borrow_mut().grid.take();
        r
    }

    /// The tables of `ChunkTables`, loaded once per Continue: the tile definitions over the session's
    /// ScriptManager, the save's `WorldDictionary.bin` and `recorded_media.bin`, and recorded_media.lua. A failure is
    /// logged once.
    /// zombie.erosion.ErosionGlobals.Boot: `new ErosionMain(spriteManager, true)`, from the save's `erosion.ini`, the
    /// sandbox options and the game date; its sprites are made in the world load's sprite manager. The handlers of
    /// `OnInitSeasons` run after the snow sprites are made, not before: they only see the season.
    fn erosion_boot(&mut self) -> Result<(), String> {
        self.ensure_chunk_tables();
        let options = {
            let o = self.sandbox()?;
            let o = o.0.borrow();
            let int = |name: &str| {
                o.get_int(name)
                    .ok_or_else(|| format!("no sandbox option {name}"))
            };
            ErosionOptions {
                erosion_speed: int("ErosionSpeed")?,
                erosion_days: int("ErosionDays")?,
                time_since_apo: int("TimeSinceApo")?,
                temperature_modifier: int("Temperature")?,
            }
        };
        let ini = self.read_save_file("erosion.ini");
        let ini = ini.map(|b| String::from_utf8_lossy(&b).into_owned());
        let root = self.s.lm.loader.borrow().game_root().to_path_buf();
        let rands = load_rands(&root)?;
        let time = self.s.game_time();
        let mut loaded = self.load.chunk_tables.borrow_mut();
        let mut made = self.load.tables_without_dictionary.borrow_mut();
        let t = match (loaded.as_mut(), made.as_mut()) {
            (Some(Ok(t)), _) | (_, Some(t)) => t,
            _ => return Ok(()),
        };
        let mut main = ErosionMain::new(
            options,
            ini.as_deref(),
            &time,
            &mut t.sprites,
            &t.alias,
            rands,
        );
        main.set_debug();
        drop((loaded, made));
        let state = &self.s.lm.statics.state;
        *state.erosion.borrow_mut() = Some(main);
        *state.world_tables.borrow_mut() = Some(self.load.chunk_tables.clone());
        *state.new_world_tables.borrow_mut() = Some(self.load.tables_without_dictionary.clone());
        let season = super::exposed_sprites::season(&self.s.lm.statics);
        self.s.fire("OnInitSeasons", &[season])
    }

    pub(super) fn ensure_chunk_tables(&mut self) {
        if self.load.chunk_tables.borrow().is_some() {
            return;
        }
        let r = self.load_chunk_tables();
        if let Err(e) = &r {
            self.load
                .logged
                .push(format!("the chunk loads' tables: {e}"));
        }
        *self.load.chunk_tables.borrow_mut() = Some(r.map(Box::new));
    }

    fn load_chunk_tables(&mut self) -> Result<ChunkTables, String> {
        let root = self.s.lm.loader.borrow().game_root().to_path_buf();
        let client = self.s.lm.statics.state.client.borrow().clone();
        let scripts = client
            .as_ref()
            .and_then(|c| c.shared.get())
            .map(|s| &s.scripts)
            .ok_or("ScriptManager.instance before GameWindow.initShared")?;
        // IsoWorld.init's own steps up to here, else (a caller that did not go through them) all of them now
        let (sprites, alias, tile_definitions, log) = match self.load.start.tiles.take() {
            Some(mut t) => {
                t.post_tile_definitions(scripts);
                self.load.start.tiles_to_finish = true;
                (t.sprites, t.alias, t.tile_definitions, t.log)
            }
            None => {
                let (mut sprites, alias, definitions, mut log) =
                    IsoWorld::load_tile_definition_tables(&root, scripts, &|_| false)?;
                // TileGeometryManager.loadedTileDefinitions: a server never reads the file (GameWindow.init does)
                log.extend(tile_geometry_file::load(&root, &mut sprites, &alias).err());
                (sprites, alias, definitions, log)
            }
        };
        self.load.sprite_config_errors =
            log.iter().any(|l| l.starts_with("SpriteConfig of entity "));
        self.load.logged.extend(log);
        let dictionary = match self.read_save_file("WorldDictionary.bin") {
            Some(data) => Some(DictionaryData::load_from_byte_buffer(&data)?),
            None => None,
        };
        // RecordedMedia.load: no file leaves the index list empty (and logs it for a world that is not new)
        let recorded_media = match self.read_save_file("recorded_media.bin") {
            Some(data) => RecordedMedia::load(&data)?,
            None => {
                self.load
                    .logged
                    .push("RecordedMedia data file is missing from world folder.".into());
                RecordedMedia::default()
            }
        };
        let lua = root.join("media/lua/shared/RecordedMedia/recorded_media.lua");
        let recorded_media_lua = crate::vfs::read(&lua)
            .map_err(|e| format!("{}: {e}", lua.display()))
            .map(|b| String::from_utf8_lossy(&b).into_owned())?;
        let new_game = dictionary.is_none();
        let tables = ChunkTables {
            sprites,
            alias,
            tile_definitions,
            dictionary: dictionary.unwrap_or_else(DictionaryData::new_empty),
            recorded_media,
            recorded_media_lua,
            lotpack_cache: None,
            item_factory: None,
            item_scripts: None,
        };
        if new_game {
            *self.load.tables_without_dictionary.borrow_mut() = Some(Box::new(tables));
            return Err("no WorldDictionary.bin in the save".into());
        }
        Ok(tables)
    }
    fn chunk_host_done(&mut self, not_ported: Vec<&'static str>, log: Vec<String>) {
        for m in not_ported {
            self.s.not_ported(m);
        }
        for line in log {
            GameLoadingHost::debug_general(self.s, &line);
        }
    }

    /// zombie.iso.CellLoader.LoadCellBinaryChunk(IsoSpriteManager, int, int) on a single-player load: IsoChunkMap's
    /// worldXa/worldYa are what init wrote.
    fn load_cell_binary_chunk(&mut self, label: &str) -> Result<bool, String> {
        let args = label
            .find('(')
            .map_or("", |i| &label[i + 1..label.len() - 1]);
        let n: Vec<i32> = args
            .split(", ")
            .skip(1)
            .filter_map(|a| a.parse().ok())
            .collect();
        let [wx, wy] = n[..] else {
            return Err(format!("LoadCellBinaryChunk: {label}"));
        };
        let mut st = std::mem::take(&mut self.load.grid.borrow_mut().chunks);
        st.world_xa = self
            .load
            .chunk_map
            .get("worldXa")
            .copied()
            .unwrap_or(st.world_xa);
        st.world_ya = self
            .load
            .chunk_map
            .get("worldYa")
            .copied()
            .unwrap_or(st.world_ya);
        let grid = self.load.meta_grid.take();
        let mut h = self.chunk_host();
        let r = cell_loader::load_cell_binary_chunk_cell(
            &mut st,
            &mut h,
            |x, y| grid.as_ref().is_some_and(|g| g.is_valid_chunk(x, y)),
            false,
            false,
            wx,
            wy,
        );
        let post_map_load = h.post_map_load.take();
        let (np, log) = (
            std::mem::take(&mut h.not_ported),
            std::mem::take(&mut h.log),
        );
        if let Some(g) = &grid {
            self.load.grid.borrow_mut().note_rooms(g);
        }
        self.load.meta_grid = grid;
        self.load.grid.borrow_mut().chunks = st;
        self.chunk_host_done(np, log);
        self.load.grid.borrow_mut().cell = Some(r?);
        // `new IsoCell(...)` sets IsoCell.instance; IsoWorld.init makes it currentCell
        *self.s.lm.statics.state.iso_cell.borrow_mut() = Some(super::exposed_player::cell_object());
        *self.s.lm.statics.state.iso_cell_drag.borrow_mut() = Default::default();
        *self.s.lm.statics.state.world_grid.borrow_mut() = Some(self.load.grid.clone());
        *self.s.lm.statics.state.world_tables.borrow_mut() = Some(self.load.chunk_tables.clone());
        if let Some((wx, wy)) = post_map_load {
            let cell = super::exposed_player::cell_object();
            let at = [wx, wy].map(|v| Object::Number(f64::from(v)));
            self.trigger("OnPostMapLoad", &[cell, at[0].clone(), at[1].clone()])?;
        }
        Ok(true)
    }

    /// The World Streamer thread, run until it has no job (the main thread's `isBusy` loop then ends). Its chunk
    /// loads read `ChunkTables`, IsoWorld's meta grid and the session's `Rand` (RandStandard.INSTANCE).
    fn world_streamer_run(&mut self) -> Result<(), String> {
        let mut st = std::mem::take(&mut self.load.grid.borrow_mut().chunks);
        if !st.streamer.is_busy() {
            self.load.grid.borrow_mut().chunks = st;
            return Ok(());
        }
        self.ensure_chunk_tables();
        let media = self.media();
        // SandboxOptions.instance.lockedHouses (default 4)
        let locked_houses = self
            .sandbox()?
            .0
            .borrow()
            .get_int("LockedHouses")
            .unwrap_or(4);
        // Core.addZombieOnCellLoad as Core.setGameMode leaves it
        let mode = GameLoadingHost::game_mode(self.s);
        let add_zombie_on_cell_load = mode != "Tutorial" && mode != "LastStand";
        let save_dir: std::path::PathBuf = GameLoadingHost::current_save_dir(self.s).into();
        let client = self.s.lm.statics.state.client.borrow().clone();
        let mut meta_grid = self.load.meta_grid.take();
        let mut rand = client.as_ref().map(|c| c.rand_standard.borrow_mut());
        let scripts = client
            .as_ref()
            .and_then(|c| c.shared.get())
            .map(|s| &s.scripts);
        let statics = self.s.lm.statics.clone();
        let radio = statics.state.radio.borrow();
        let load = &mut *self.load;
        let tables = load.chunk_tables.clone();
        let mut tables = tables.borrow_mut();
        let data = match (
            tables.as_mut(),
            meta_grid.as_mut(),
            rand.as_deref_mut(),
            scripts,
        ) {
            (Some(Ok(t)), Some(meta_grid), Some(rand), Some(scripts)) => {
                let ChunkTables {
                    sprites,
                    alias,
                    tile_definitions,
                    dictionary,
                    recorded_media,
                    recorded_media_lua,
                    lotpack_cache,
                    item_factory: _,
                    item_scripts: _,
                } = &mut **t;
                let mut items = InventoryItemFactory::new(
                    dictionary,
                    scripts,
                    recorded_media.clone(),
                    recorded_media_lua,
                );
                // the sprites Moveable.ReadFromWorldSprite draws a flatpack colour for, and the channels
                // DeviceData.generatePresets draws for
                items.set_flatpack_sprites(sprites, alias);
                items.set_radio_channels(&radio.radio.names);
                Some(ChunkData {
                    items,
                    sprites,
                    alias,
                    tile_definitions,
                    dictionary,
                    meta_grid,
                    rand,
                    logged: &mut load.logged,
                    gaps: &mut load.chunk_gaps,
                    lotpack_cache,
                    media,
                    basement_placements: &load.basement_placements,
                    locked_houses,
                    add_zombie_on_cell_load,
                })
            }
            _ => None,
        };
        let mut h = ChunkHost {
            save_dir,
            loads: &mut load.chunk_loads,
            not_ported: Vec::new(),
            log: Vec::new(),
            data,
            vehicles: load.vehicles_db.as_ref(),
            vehicles_loaded: Some(&mut load.vehicles_loaded),
            exceptions: Vec::new(),
            post_map_load: None,
        };
        let mut r = Ok(());
        while r.is_ok() && st.streamer.is_busy() {
            // IsoPlayer.players: none yet
            r = WorldStreamer::thread_loop(&mut st, &[None; 4], &mut h);
        }
        let (np, log, exceptions) = (
            std::mem::take(&mut h.not_ported),
            std::mem::take(&mut h.log),
            std::mem::take(&mut h.exceptions),
        );
        drop(h);
        drop(rand);
        self.load.logged.extend(exceptions);
        let power = self.alarm_settings()?.power_grid_exists;
        {
            let mut grid = self.load.grid.borrow_mut();
            grid.power_grid_exists = power;
            if let Some(g) = &meta_grid {
                grid.note_rooms(g);
            }
            grid.chunks = st;
        }
        self.load.meta_grid = meta_grid;
        self.chunk_host_done(np, log);
        r
    }

    /// IsoWorld.init: `IsoChunk.loadGridSquare.copyTo(loaded)`, then `currentCell.chunkMap[0].setChunkDirect(chunk,
    /// false)` for each.
    fn take_loaded_chunks(&mut self) {
        let mut st = std::mem::take(&mut self.load.grid.borrow_mut().chunks);
        let loaded: Vec<usize> = st.load_grid_square.iter().copied().collect();
        let mut cell = self.load.grid.borrow_mut().cell.take();
        let mut h = self.chunk_host();
        if let Some(cell) = cell.as_mut() {
            for c in loaded {
                cell.chunk_map[0].set_chunk_direct(&mut st, &mut h, c);
            }
        }
        let (np, log) = (
            std::mem::take(&mut h.not_ported),
            std::mem::take(&mut h.log),
        );
        self.load.grid.borrow_mut().cell = cell;
        self.load.grid.borrow_mut().chunks = st;
        self.chunk_host_done(np, log);
    }
}

impl WorldInitHost for Session<'_> {
    fn call(&mut self, label: &str) -> Result<(), String> {
        let _t = crate::perf::span(label.to_string());
        if let Some(text) = label.strip_prefix("debug.DebugType.println(") {
            GameLoadingHost::debug_general(self.s, text.strip_suffix(')').unwrap_or(text));
            return Ok(());
        }
        if let Some(map) = label
            .strip_prefix("core.Core.gameMap(")
            .and_then(|s| s.strip_suffix(')'))
        {
            self.s.lm.statics.state.game.borrow_mut().game_map = map.to_string();
            return Ok(());
        }
        if let Some(r) = self.world_start_call(label) {
            return r;
        }
        if let Some(r) = self.world_systems_call(label) {
            return r;
        }
        match label {
            "Lua.LuaEventManager.triggerEvent(OnInitWorld)" => {
                return super::character_spawn::init_world(self.s);
            }
            "Lua.LuaEventManager.triggerEvent(OnPreDistributionMerge)" => {
                return self.trigger("OnPreDistributionMerge", &[]);
            }
            "Lua.LuaEventManager.triggerEvent(OnDistributionMerge)" => {
                return self.trigger("OnDistributionMerge", &[]);
            }
            "Lua.LuaEventManager.triggerEvent(OnPostDistributionMerge)" => {
                return self.trigger("OnPostDistributionMerge", &[]);
            }
            // Also here: ZombiePopulationManager.spawnOrigins and IsoWaterFlow, which the original empties when it leaves
            // a world.
            "basements.Basements.beforeOnLoadMapZones" => {
                *self.s.lm.statics.state.map_zones.borrow_mut() = Default::default();
                return Ok(());
            }
            "Lua.LuaEventManager.triggerEvent(OnLoadMapZones)" => return self.load_map_zones(),
            "Lua.LuaEventManager.triggerEvent(OnLoadedMapZones)" => {
                return self.trigger("OnLoadedMapZones", &[]);
            }
            _ if label
                .starts_with("Lua.LuaEventManager.triggerEvent(OnLoadedTileDefinitions, ") =>
            {
                let sprites = super::exposed_methods::singleton(
                    &self.s.lm.statics,
                    super::exposer::class_named("zombie.iso.sprite.IsoSpriteManager"),
                );
                return self.trigger("OnLoadedTileDefinitions", &[sprites]);
            }
            _ if label.starts_with("Lua.LuaEventManager.triggerEvent(OnNewGame, ") => {
                return self.on_new_game();
            }
            _ if label.starts_with("Lua.LuaEventManager.triggerEvent(") => {
                let event = label
                    .split_once('(')
                    .and_then(|(_, e)| e.split([',', ')']).next())
                    .unwrap_or_default();
                self.s
                    .not_ported(&format!("Lua.LuaEventManager.triggerEvent({event})"));
                return Ok(());
            }
            // BodyDamageSync.instance = null: the port has no such object (only GameClient / GameServer code reads it)
            "network.BodyDamageSync.instance=null" => return Ok(()),
            "vehicles.VehiclesDB2.init" => {
                self.vehicles_db_init();
                return Ok(());
            }
            "iso.IsoMetaGrid.CreateStep1" => return self.create_step1(),
            "iso.IsoMetaGrid.CreateStep2" => return self.create_step2(),
            "SandboxOptions.load" => return self.sandbox_load(),
            "SandboxOptions.handleOldZombiesFile2" => return self.handle_old_zombies_file2(),
            "inventory.ItemPickerJava.Parse" => return self.item_picker_parse(),
            "inventory.ItemPickerJava.InitSandboxLootSettings" => {
                let o = self.sandbox()?;
                let o = o.0.borrow();
                self.load.item_picker.init_sandbox_loot_settings(&o);
                return Ok(());
            }
            "ZomboidGlobals.toLua" => return self.zomboid_globals_to_lua(),
            "inventory.ItemConfigurator.Preprocess" => return self.item_configurator_preprocess(),
            // The collections' OnPostTileDefinitions: SpriteConfigManager.InitScriptsPostTileDef runs with the tile
            // definitions (`IsoWorld::load_tile_definition_tables`); every other collection's is empty.
            "scripting.ScriptManager.PostTileDefinitions" => {
                self.ensure_chunk_tables();
                return Ok(());
            }
            "world.WorldDictionary.init" => return self.world_dictionary_init(),
            // The craft recipes' OnPostWorldDictionaryInit ran when the scripts loaded: it reads scripts only
            // (`ScriptManager::craft_recipes_on_post_world_dictionary_init`). NOT PORTED: FluidFilterScript's and
            // ItemFilterScript's (their scripts are not loaded). WorldDictionary.onWorldLoaded is empty, and
            // VerifyAllCraftRecipesAreLearnable does nothing outside debug mode.
            "scripting.ScriptManager.PostWorldDictionaryInit" => {
                let error = self
                    .client()?
                    .shared
                    .get()
                    .and_then(|s| s.scripts.craft_recipe_post_init_error.clone());
                self.load.logged.extend(error);
                return Ok(());
            }
            "world.WorldDictionary.onWorldLoaded" => return Ok(()),
            "scripting.ScriptManager.VerifyAllCraftRecipesAreLearnable"
                if !GameLoadingHost::debug(self.s) =>
            {
                return Ok(());
            }
            "GameTime.init" => return self.game_time_init(),
            "iso.IsoMetaGrid.load" => return self.meta_grid_load(),
            "basements.Basements.beforeLoadMetaGrid" => return self.basements_before_load(),
            // Basements' own lists only: they went with `Basements` when beforeLoadMetaGrid returned
            "basements.Basements.afterLoadMetaGrid" => return Ok(()),
            "iso.IsoMetaGrid.processZones" => {
                if let Some(g) = self.load.meta_grid.as_ref() {
                    println!("{}", g.process_zones());
                }
                return Ok(());
            }
            "buildingRooms.BuildingRoomsEditor.load" => {
                self.building_rooms_load();
                return Ok(());
            }
            "iso.BrokenFences.onTileDefinitionsLoaded" => {
                self.broken_fences_on_tile_definitions_loaded();
                return Ok(());
            }
            // an empty method
            "iso.BentFences.init" => return Ok(()),
            "text.templating.TemplateText.Initialize" => return self.template_text_initialize(),
            "world.moddata.GlobalModData.init" => return self.global_mod_data_init(),
            "iso.InstanceTracker.load" => {
                let data = self.read_save_file("iTrack.bin");
                let r = self.load.instance_tracker.load(data.as_deref());
                self.load.logged.extend(r.err());
                return Ok(());
            }
            "PersistentOutfits.init" => return self.persistent_outfits_init(),
            "vehicles.VehicleIDMap.Reset" => {
                self.load.vehicle_ids.reset();
                return Ok(());
            }
            "core.stash.StashSystem.init" => {
                return super::world_state::stash_init(&self.s.lm.statics.clone())
                    .map_err(|e| format!("StashSystem.init: {e:?}"));
            }
            "iso.MetaTracker.load" => {
                let data = self.read_save_file("metadata.bin");
                let l = &mut *self.load;
                let r = meta_tracker::load(data.as_deref(), &mut l.helicopter, &mut l.alarms);
                l.logged.extend(r.err());
                let player = self.s.helicopter_quarry(l.player0.as_ref());
                l.helicopter.loaded(player.as_ref());
                return Ok(());
            }
            "statistics.StatisticsManager.load" => {
                let data = self.read_save_file("statistics.bin");
                let r = self.load.statistics.load(data.as_deref());
                self.load.logged.extend(r.err());
                return Ok(());
            }
            "savefile.PlayerDB.setAllow(true)" => {
                self.load.player_db_allow = true;
                return Ok(());
            }
            // read by PlayerDB's saving only, which the client does its own way
            "savefile.PlayerDB.canSavePlayers=true" => return Ok(()),
            "iso.IsoMetaGrid.load(map_zone.bin, _)" => return self.zones_load(false),
            "iso.IsoMetaGrid.load(map_animals.bin, _)" => return self.zones_load(true),
            _ if label.starts_with("erosion.ErosionGlobals.Boot(") => return self.erosion_boot(),
            "GameTime.load" => {
                self.game_time_load();
                return Ok(());
            }
            "util.CappedConcurrentQueue.copyTo(_)" => {
                self.take_loaded_chunks();
                return Ok(());
            }
            // currentCell.chunkMap[0].calculateZExtentsForChunkMap() (`IsoChunkMap::calculate_z_extents_for_chunk_map`)
            "iso.IsoChunkMap.calculateZExtentsForChunkMap" => {
                let mut g = self.load.grid.borrow_mut();
                let g = &mut *g;
                if let Some(cell) = g.cell.as_mut() {
                    cell.chunk_map[0].calculate_z_extents_for_chunk_map(&g.chunks)?;
                    return Ok(());
                }
            }
            // IsoWorld.init: `player = new IsoPlayer(currentCell, getLuaPlayerDesc(), sq.getX(), sq.getY(), sq.getZ())`,
            // then `IsoPlayer.players[0] = player; IsoPlayer.setInstance(player)` (the labels that follow). The
            // descriptor is a copy of the creation screen's SurvivorDesc, the visual that of the descriptor. PLACEHOLDER:
            // it wears nothing (`Dressup`): the client dresses its own simulated player, and the session's players[0]
            // takes that player's state each frame, session_player.rs.
            "new characters.IsoPlayer" => {
                let desc = self
                    .s
                    .lm
                    .statics
                    .state
                    .character_spawn
                    .borrow()
                    .descriptor
                    .as_ref()
                    .and_then(|d| {
                        d.as_any()
                            .downcast_ref::<super::exposed_boot::SurvivorDescObject>()
                            .map(|d| d.0.borrow().clone())
                    });
                let (Some(desc), Some((x, y, z))) = (desc, self.load.spawn_square) else {
                    return Err(
                        "IsoWorld.init: new IsoPlayer without a descriptor or a square".into(),
                    );
                };
                let visual = (&desc.human_visual).into();
                let player = IsoPlayer::new_local(x as f32, y as f32, z as f32, desc, visual);
                let now = self.s.lm.statics.platform.current_time_millis.get();
                self.load.player0 = Some(super::exposed_player::IsoPlayerObject::new(player, now));
                return Ok(());
            }
            "characters.IsoPlayer.applyTraits(_)" => {
                let traits = super::character_spawn::lua_traits(self.s)?;
                let statics = self.s.lm.statics.clone();
                let Some(p) = self.player0("characters.IsoPlayer.applyTraits") else {
                    return Ok(());
                };
                return new_game_player::apply_traits(&statics, &mut self.s.lm.thread, &p, &traits)
                    .map_err(|e| format!("applyTraits: {e:?}"));
            }
            _ if base(label) == "scripting.ScriptManager.checkAutoLearn" => {
                return self.with_player(base(label), new_game_player::check_auto_learn);
            }
            _ if base(label) == "scripting.ScriptManager.checkMetaRecipes" => {
                return self.with_player(base(label), new_game_player::check_meta_recipes);
            }
            "core.Core.initPoisonousBerry" => {
                self.load.poisonous.poisonous_berry = Some(self.init_poisonous(false)?);
                return Ok(());
            }
            "core.Core.initPoisonousMushroom" => {
                self.load.poisonous.poisonous_mushroom = Some(self.init_poisonous(true)?);
                return Ok(());
            }
            "iso.RoomDef.setExplored(true)" => {
                if let (Some(r), Some(g)) = (self.spawn_room(), self.load.meta_grid.as_mut()) {
                    g.room_defs[r.0 as usize].explored = true;
                }
                return Ok(());
            }
            "iso.areas.IsoBuilding.setAllExplored(true)" => {
                self.building_all_explored();
                return Ok(());
            }
            _ if label.starts_with("iso.IsoWorld.setBasementAllExplored(") => {
                self.basement_all_explored();
                return Ok(());
            }
            "characters.IsoPlayer.setDir(SE)" | "characters.IsoPlayer.sqlId=1" => return Ok(()),
            "characters.IsoPlayer.setInstance(_)" => {
                if let Some(o) = self.load.player0.as_ref() {
                    let lua = super::exposed_player::object(o);
                    let state = &self.s.lm.statics.state;
                    *state.iso_player_instance.borrow_mut() = Some(lua.clone());
                    state.iso_players.borrow_mut()[0] = Some(lua);
                }
                return Ok(());
            }
            // IsoMovingObject.setCurrentSquareFromPosition on IsoPlayer.instance: the cell's square at the player's
            // position, else the first one below it down to level 0
            "characters.IsoPlayer.setCurrentSquareFromPosition" => {
                let g = self.load.grid.clone();
                let g = g.borrow();
                if let Some(p) = self.load.player0.as_ref() {
                    let (x, y, z) = {
                        let m = &p.player.borrow().character.moving;
                        (m.x, m.y, m.z)
                    };
                    let current = square_from_position(&g, x, y, z)?;
                    let state = &self.s.lm.statics.state;
                    let square = |(x, y, z)| super::exposed_player::square_object(state, x, y, z);
                    p.set_current(current.map(square));
                    return Ok(());
                }
            }
            "core.logger.ExceptionLogger.logException(_)" => {
                self.load
                    .logged
                    .push("an exception IsoWorld.init caught".into());
                return Ok(());
            }
            _ => {}
        }
        if label.starts_with("iso.IsoMetaGrid.loadCells(metagrid, ") {
            return self.metacells_load();
        }
        if let Some((name, v)) = label
            .strip_prefix("iso.IsoChunkMap.")
            .and_then(|l| l.split_once('='))
        {
            if let Ok(v) = v.parse() {
                self.load.chunk_map.insert(name.to_string(), v);
                return Ok(());
            }
        }
        // the story objects: IsoWorldInit builds them itself (`randomized_world::RandomizedWorldRegistry::add`)
        if label.starts_with("new randomizedWorld.") {
            return Ok(());
        }
        // writes, constructors and the rest: not ported (statics the port keeps elsewhere are not written back)
        let member = if label.starts_with("new ") {
            label
        } else {
            base(label).split('=').next().unwrap_or(label)
        };
        self.s.not_ported(member);
        Ok(())
    }
    fn flag(&mut self, label: &str) -> Result<bool, String> {
        Ok(match base(label) {
            "network.GameClient.client" | "network.GameServer.server" => false,
            "core.Core.tutorial" => GameLoadingHost::tutorial(self.s),
            "core.Core.debug" => GameLoadingHost::debug(self.s),
            "iso.IsoGridSquare.isFree" => self.spawn_square_is_free()?.unwrap_or(true),
            "gameStates.GameLoadingState.worldVersionError" => {
                self.load.systems.world_version_error
            }
            // DebugOptions.pathfindUseNativeCode is true unless a debug menu says otherwise
            "DebugOptions.pathfindUseNativeCode.getValue"
            | "pathfind.nativeCode.PathfindNative.useNativeCode" => true,
            // the camera follows the session's only player; false is for a dummy camera character
            "iso.IsoCamera.setCameraCharacter" => true,
            "savefile.PlayerDB.isAllow" => self.load.player_db_allow,
            "savefile.PlayerDBHelper.isPlayerAlive" => {
                player_db_helper::is_player_alive(&GameLoadingHost::current_save_dir(self.s), 1)
            }
            // the streamer's jobs all run before the main thread looks (it sleeps while the thread works)
            "iso.WorldStreamer.isBusy" => {
                self.world_streamer_run()?;
                false
            }
            // what the original answers here (no weather effects object yet)
            "iso.IsoCell.initWeatherFx" => false,
            "iso.IsoWorld.LoadPlayerForInfo" => self.load_player_for_info()?,
            "SystemDisabler.doPlayerCreation" => true,
            "SandboxOptions.doesPowerGridExist" => self.alarm_settings()?.power_grid_exists,
            "scripting.ScriptManager.hasLoadErrors" => {
                self.scripts_have_load_errors(label.ends_with("(true)"))
            }
            // an entity whose SpriteConfig could not be applied to the tiles
            "entity.components.spriteconfig.SpriteConfigManager.HasLoadErrors" => {
                self.load.sprite_config_errors
            }
            "iso.IsoCell.LoadPlayer" => self.load_player()?,
            "characters.professions.CharacterProfessionDefinition.hasGrantedRecipes" => {
                let p = self.player0(label);
                p.is_some_and(|p| new_game_player::profession_has_recipes(&self.s.lm.statics, &p))
            }
            m => {
                self.s.not_ported(m);
                false
            }
        })
    }
    fn int(&mut self, label: &str) -> Result<i32, String> {
        if let Some(name) = label.strip_prefix("iso.IsoChunkMap.") {
            return Ok(self.load.chunk_map.get(name).copied().unwrap_or(0));
        }
        match base(label) {
            // IsoPlayer.assumedPlayer: no player made yet, so 0
            "characters.IsoPlayer.getPlayerIndex" => Ok(0),
            "characters.IsoPlayer.numPlayers" => Ok(1),
            // the spawn square's getX / getY / getZ (IsoWorld.init's `sqx`)
            "iso.IsoGridSquare.getX" | "iso.IsoGridSquare.getY" | "iso.IsoGridSquare.getZ" => {
                let (x, y, z) = self.load.spawn_square.unwrap_or_default();
                Ok(match label.as_bytes().last() {
                    Some(b'X') => x,
                    Some(b'Y') => y,
                    _ => z,
                })
            }
            "iso.IsoWorld.getLuaPosX" | "iso.IsoWorld.getLuaPosY" | "iso.IsoWorld.getLuaPosZ" => {
                let axis = match label.as_bytes().last() {
                    Some(b'X') => 0,
                    Some(b'Y') => 1,
                    _ => 2,
                };
                Ok(
                    self.s.lm.statics.state.character_spawn.borrow().position[axis]
                        .unwrap_or_default(),
                )
            }
            m => {
                self.s.not_ported(m);
                Ok(0)
            }
        }
    }
    fn float(&mut self, label: &str) -> Result<f32, String> {
        self.s.not_ported(base(label));
        Ok(0.0)
    }
    fn string(&mut self, label: &str) -> Result<Option<String>, String> {
        let arg = label.find('(').map(|i| &label[i + 1..label.len() - 1]);
        Ok(Some(match base(label) {
            "ZomboidFileSystem.getCurrentSaveDir" => GameLoadingHost::current_save_dir(self.s),
            "ZomboidFileSystem.getMediaPath" => self
                .media()
                .join(arg.unwrap_or_default())
                .to_string_lossy()
                .into_owned(),
            "core.Translator.getText" => {
                let key = arg.and_then(|a| a.split(", ").next()).unwrap_or_default();
                GameLoadingHost::get_text(self.s, key, &[])
            }
            "core.Core.gameSaveWorld" => GameLoadingHost::game_save_world(self.s),
            "ServerOptions.seed.getValue" | "ServerOptions.spawnPoint.getValue" => String::new(),
            m => {
                self.s.not_ported(m);
                String::new()
            }
        }))
    }
    fn object(&mut self, label: &str) -> Result<bool, String> {
        match base(label) {
            "SandboxOptions.getInstance" => {
                self.sandbox()?;
                return Ok(true);
            }
            "iso.sprite.IsoSpriteManager.AddSprite" => {
                self.add_missing_tile_sprite();
                return Ok(true);
            }
            "characters.animals.AnimalDefinitions.getAnimalDefs" => {
                super::exposed_animals::ensure_loaded(&self.s.lm.statics)?;
                return Ok(true);
            }
            "iso.IsoGridSquare.getRoom" => return Ok(self.spawn_room().is_some()),
            // nothing in the original adds to IsoRoom.tileList: always null, before any draw
            "iso.areas.IsoRoom.getFreeTile" => return Ok(false),
            // IsoRoom.building and SurvivorDesc's profession are never null here
            "iso.areas.IsoRoom.getBuilding"
            | "characters.IsoPlayer.getDescriptor"
            | "characters.SurvivorDesc.getCharacterProfession"
            | "characters.professions.CharacterProfessionDefinition.getCharacterProfessionDefinition" => {
                return Ok(true)
            }
            // Core.instance and GameTime.instance always exist
            "core.Core.getInstance"
            | "GameTime.getInstance"
            | "basements.Basements.getInstance"
            | "iso.weather.ClimateManager.getInstance"
            | "buildingRooms.BuildingRoomsEditor.getInstance"
            | "iso.BrokenFences.getInstance"
            | "statistics.StatisticsManager.getInstance"
            | "iso.IsoWorld.getMetaGrid"
            | "iso.FishSchoolManager.getInstance"
            | "radio.ZomboidRadio.getInstance"
            | "radio.ZomboidRadio.getRecordedMedia"
            | "characters.animals.AnimalPopulationManager.getInstance" => return Ok(true),
            "savefile.PlayerDB.getInstance" => return Ok(self.load.player_db_allow),
            // no Lua debug scenario
            "se.krka.kahlua.vm.KahluaTable.rawget" => {}
            "iso.CellLoader.LoadCellBinaryChunk" => return self.load_cell_binary_chunk(label),
            // IsoPlayer.instance: set by IsoCell.LoadPlayer (PlayerDB.loadLocalPlayer) or IsoWorld.init's new player
            "characters.IsoPlayer.getInstance" => return Ok(self.load.player0.is_some()),
            // IsoWorld.init, single player without a saved player: the spawn square. Without the chunk
            // loads' tables no chunk was made, and the square counts as present (the original throws "can't create
            // player" for a null one)
            "iso.IsoCell.getGridSquare" => {
                let args = label
                    .find('(')
                    .map(|i| &label[i + 1..label.len() - 1])
                    .unwrap_or_default();
                let v: Vec<i32> = args
                    .split(',')
                    .filter_map(|a| a.trim().parse().ok())
                    .collect();
                if let [x, y, z] = v[..] {
                    self.load.spawn_square = Some((x, y, z));
                    if !matches!(*self.load.chunk_tables.borrow(), Some(Ok(_))) {
                        return Ok(true);
                    }
                    return Ok(self.spawn_square_is_free()?.is_some());
                }
                self.s.not_ported(base(label));
            }
            // IsoWorld.getLuaPlayerDesc: the SurvivorDesc the creation screen gave setLuaPlayerDesc
            "iso.IsoWorld.getLuaPlayerDesc" => {
                return Ok(self
                    .s
                    .lm
                    .statics
                    .state
                    .character_spawn
                    .borrow()
                    .descriptor
                    .is_some())
            }
            m => self.s.not_ported(m),
        }
        Ok(false)
    }
    fn list(&mut self, label: &str) -> Result<(), String> {
        // RBBasic.getUniqueRDSSpawned().clear(): IsoWorldInit clears its registry's list itself
        if base(label) == "randomizedWorld.randomizedBuilding.RBBasic.getUniqueRDSSpawned" {
            return Ok(());
        }
        match base(label) {
            // the first call gives applyTraits its traits, the second adds the recipes they grant
            "iso.IsoWorld.getLuaTraits" => {
                if self.load.lua_traits_read {
                    let traits = super::character_spawn::lua_traits(self.s)?;
                    if let Some(p) = self.player0(label) {
                        new_game_player::add_trait_recipes(&self.s.lm.statics, &p, &traits)
                            .map_err(|e| format!("getGrantedRecipes: {e:?}"))?;
                    }
                }
                self.load.lua_traits_read = true;
            }
            // the cell's object list is the player (`player0`): what else moves lives in the client's simulation
            "characters.IsoPlayer.getKnownRecipes" | "iso.IsoCell.getObjectList" => {}
            "characters.professions.CharacterProfessionDefinition.getGrantedRecipes" => {
                if let Some(p) = self.player0(label) {
                    new_game_player::add_profession_recipes(&self.s.lm.statics, &p)
                        .map_err(|e| format!("getGrantedRecipes: {e:?}"))?;
                }
            }
            m => self.s.not_ported(m),
        }
        Ok(())
    }
    fn ordinal(&mut self, label: &str, _names: &[&str]) -> Result<usize, String> {
        if base(label) != "iso.worldgen.WorldGenParams.load" {
            self.s.not_ported(base(label));
            return Ok(0);
        }
        let data = self.read_save_file("map_worldgen.bin");
        // one object in the original: without a file the seed is the one the map selection's Lua set
        let lua = self.world_gen_params();
        let lua = match &lua {
            Object::Userdata(u) => u
                .as_any()
                .downcast_ref::<super::exposed_world::WorldGenParamsObject>(),
            _ => None,
        };
        if let Some(p) = lua {
            self.load.world_gen = p.0.borrow().clone();
        }
        let (result, error) = self.load.world_gen.load_file(data.as_deref());
        if let Some(p) = lua {
            *p.0.borrow_mut() = self.load.world_gen.clone();
        }
        if let Some(e) = error {
            self.load.logged.push(e);
        }
        Ok(match result {
            LoadResult::NotPresent => 1,
            LoadResult::Done => 2,
        })
    }
    fn present(&mut self, label: &str) -> bool {
        // IsoWorld's meta grid and the sprite manager always exist in the original
        matches!(
            label,
            "iso.IsoWorld.metaGrid" | "iso.sprite.IsoSpriteManager.instance"
        )
    }
    fn file_in_current_save(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.read_save_file(name))
    }
    fn file_exists(&mut self, path: &str) -> bool {
        Path::new(path).exists()
    }
    fn current_time_millis(&mut self) -> i64 {
        GameLoadingHost::current_time_millis(self.s)
    }
    fn sleep(&mut self, _millis: i64) {}
    fn loaded_player_chunk(&mut self) -> Option<(i32, i32)> {
        self.load.s_world
    }
}

/// GameLoadingState's `IsoWorld.instance.init()` on the session.
pub(super) fn iso_world_init(s: &mut MenuSession) -> Result<(), String> {
    while !iso_world_init_step(s)? {}
    Ok(())
}

/// The next part of it; true once it returned.
pub(super) fn iso_world_init_step(s: &mut MenuSession) -> Result<bool, String> {
    let mut load = std::mem::take(&mut s.world_load);
    let mut world = std::mem::take(&mut load.world);
    let r = world.init_step(&mut Session { s, load: &mut load });
    load.world = world;
    s.world_load = load;
    r
}

/// zombie.globalObjects.SGlobalObjects.initSystems after its event
pub(super) fn server_global_objects_init(s: &mut MenuSession) {
    let mut load = std::mem::take(&mut s.world_load);
    Session { s, load: &mut load }.server_global_objects_init();
    s.world_load = load;
}

impl MenuSession {
    /// One call of IsoWorld.init (its label in `iso::world_init`) again on this session's world, for the oracle cases.
    pub fn world_init_call(&mut self, label: &str) -> Result<(), String> {
        let mut load = std::mem::take(&mut self.world_load);
        let mut session = Session {
            s: self,
            load: &mut load,
        };
        let r = session.call(label);
        self.world_load = load;
        r
    }

    /// The player row `sql_id` of `db`, read as IsoCell.LoadPlayer reads it.
    pub(super) fn read_saved_player(&mut self, db: &Path, sql_id: i32) -> Option<IsoPlayer> {
        let mut load = std::mem::take(&mut self.world_load);
        let mut session = Session {
            s: self,
            load: &mut load,
        };
        let r = session.read_local_player(db, sql_id);
        self.world_load = load;
        r
    }
}

/// zombie.iso.IsoChunkMap.processAllLoadGridSquare on the session's world: each chunk polled from
/// `IsoChunk.loadGridSquare` goes to the chunk maps of the first `num_players` players (not ignored) through
/// `setChunkDirect(chunk, false)`; one that none took goes to `WorldReuserThread.addReuseChunk` (NOT PORTED), the
/// others to `doLoadGridsquare` (NOT PORTED). `bSettingChunk` is a lock of the original's threads, not modelled.
pub(super) fn process_all_load_grid_square(s: &mut MenuSession, num_players: i32) {
    let mut load = std::mem::take(&mut s.world_load);
    let grid = load.grid.clone();
    let mut st = std::mem::take(&mut grid.borrow_mut().chunks);
    let mut cell = grid.borrow_mut().cell.take();
    let mut session = Session { s, load: &mut load };
    let mut h = session.chunk_host();
    let mut reuse = false;
    while let Some(c) = st.load_grid_square.pop_front() {
        let mut loaded = false;
        if let Some(cell) = cell.as_mut() {
            for n in 0..num_players.max(0) as usize {
                let Some(cm) = cell.chunk_map.get_mut(n) else {
                    break;
                };
                if !cm.ignore && cm.set_chunk_direct(&mut st, &mut h, c) {
                    loaded = true;
                }
            }
        }
        if loaded {
            h.do_load_gridsquare(&mut st.chunks[c]);
        } else {
            reuse = true;
        }
    }
    let (np, log) = (
        std::mem::take(&mut h.not_ported),
        std::mem::take(&mut h.log),
    );
    drop(h);
    session.chunk_host_done(np, log);
    if reuse {
        session.s.not_ported("iso.WorldReuserThread.addReuseChunk");
    }
    grid.borrow_mut().cell = cell;
    grid.borrow_mut().chunks = st;
    s.world_load = load;
}

/// zombie.characters.IsoPlayer.setCurrentSquareFromPosition's search, player 0: the cell's square at the position's
/// floor, else the first one below it (down to 0); None (null) when the loaded chunks hold none. None also without a
/// cell.
pub(super) fn square_from_position(
    g: &WorldGrid,
    x: f32,
    y: f32,
    z: f32,
) -> Result<Option<(i32, i32, i32)>, String> {
    let Some(cell) = g.cell.as_ref() else {
        return Ok(None);
    };
    let (xi, yi) = (fastfloor(x), fastfloor(y));
    let map = &cell.chunk_map[0];
    let at = |z: i32| -> Result<Option<(i32, i32, i32)>, String> {
        Ok(map
            .cell_grid_square(&g.chunks, xi, yi, z)?
            .map(|s| (s.x, s.y, s.z)))
    };
    let mut current = at(fastfloor(z))?;
    if current.is_none() {
        let mut n = fastfloor(z);
        while n >= 0 {
            current = at(n)?;
            if current.is_some() {
                break;
            }
            n -= 1;
        }
    }
    Ok(current)
}
