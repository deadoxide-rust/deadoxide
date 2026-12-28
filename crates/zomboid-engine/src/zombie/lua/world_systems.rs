//! IsoWorld.init's systems on the session: the global objects, the fish, the spawn points, the isoregions, the path map,
//! the world map's symbols, the save converter and the starts that leave nothing but their first state.
use std::path::PathBuf;

use super::exposed_global_objects;
use super::world_init_host::Session;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef};
use crate::zombie::characters::iso_zombie::{Lore, ZombieWorld};
use crate::zombie::core::skinnedmodel::animation::debug::animation_player_recorder::AnimationPlayerRecorder;
use crate::zombie::entity::game_entity_manager::GameEntityManager;
use crate::zombie::game_states::game_loading_state::GameLoadingHost;
use crate::zombie::global_objects::global_object_lookup::MetaGridBounds;
use crate::zombie::iso::areas::isoregion::iso_region_worker::IsoRegionWorker;
use crate::zombie::iso::iso_meta_grid::{BuildingRef, RoomRef};
use crate::zombie::iso::spawn_points::SpawnPoints;
use crate::zombie::iso::world_converter::{self, Conversion};
use crate::zombie::pathfind::polygonal_map2::PolygonalMap2;

/// The state those systems have after the load.
#[derive(Default)]
pub struct WorldSystems {
    pub spawn_points: SpawnPoints,
    /// IsoRegions.regionWorker, its jobs applied
    pub iso_regions: IsoRegionWorker,
    /// PathfindNative (PolygonalMap2 with `native`) or PolygonalMap2.instance
    pub path_map: Option<PolygonalMap2>,
    /// ZombiePopulationManager.playerSpawns
    pub player_spawns: Vec<PlayerSpawn>,
    /// GameEntityManager's static state
    pub entities: GameEntityManager,
    pub animation_recorder: AnimationPlayerRecorder,
    /// GameLoadingState.worldVersionError
    pub world_version_error: bool,
}

/// zombie.popman.PlayerSpawns.PlayerSpawn: zombies keep away from this building for ten seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerSpawn {
    pub x: i32,
    pub y: i32,
    /// -1 until PlayerSpawns.update (NOT PORTED: the population manager's own frame)
    pub counter: i64,
    pub building: BuildingRef,
    pub room: RoomRef,
}

impl Session<'_> {
    /// The calls this module answers; None for the others.
    pub(super) fn world_systems_call(&mut self, label: &str) -> Option<Result<(), String>> {
        let member = label.split('(').next().unwrap_or(label);
        Some(match member {
            "globalObjects.GlobalObjectLookup.init" => {
                let bounds = self.grid_bounds()?;
                let bounds = MetaGridBounds {
                    min_x: bounds[0],
                    min_y: bounds[1],
                    width: bounds[2],
                    height: bounds[3],
                };
                let dir = GameLoadingHost::current_save_dir(self.s);
                let mut g = self.s.lm.statics.state.global_objects.borrow_mut();
                g.lookup_init(bounds);
                g.save_dir = PathBuf::from(dir);
                Ok(())
            }
            "iso.FishSchoolManager.init" => {
                let data = self.read_save_file("fishingData.bin");
                self.client().map(|client| {
                    let mut rand = client.rand_standard.borrow_mut();
                    let mut fish = self.s.lm.statics.state.fish.borrow_mut();
                    let r = fish.init(data.as_deref(), &mut |n| rand.next(n));
                    self.load.logged.extend(r.err());
                })
            }
            "iso.SpawnPoints.initSinglePlayer" => self.spawn_points_init(),
            "iso.areas.isoregion.IsoRegions.init" => {
                self.iso_regions_init();
                Ok(())
            }
            "pathfind.nativeCode.PathfindNative.init" | "pathfind.PolygonalMap2.init" => {
                let [x, y, w, h] = self.grid_bounds()?;
                let mut map = PolygonalMap2::new(x, y, w, h);
                map.native = member.contains("Native");
                self.load.systems.path_map = Some(map);
                Ok(())
            }
            "inventory.types.MapItem.LoadWorldMap" => {
                let data = self.read_save_file("map_symbols.bin");
                let item = super::exposed_map_symbols::get_singleton(&self.s.lm.statics);
                let r = item.symbols.borrow_mut().load_world_map(data.as_deref());
                self.load.logged.extend(r.err());
                Ok(())
            }
            "iso.WorldConverter.convert" => self.world_convert(),
            "popman.ZombiePopulationManager.playerSpawnedAt" => {
                self.player_spawned_at(label);
                Ok(())
            }
            "radio.media.RecordedMedia.handleLegacyListenedLines" => {
                self.legacy_listened_lines(!label.ends_with("(null)"));
                Ok(())
            }
            "radio.ZomboidRadio.Init" => {
                let version = label
                    .trim_end_matches(')')
                    .rsplit('(')
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| label.to_string());
                version.and_then(|v| self.radio_init(v))
            }
            "entity.GameEntityManager.Init" => self.game_entity_manager_init(label),
            "core.skinnedmodel.animation.debug.AnimationPlayerRecorder.initMessaging" => {
                self.animation_recorder_init()
            }
            "VirtualZombieManager.init" => self.virtual_zombies_init(),
            "ReanimatedPlayers.loadReanimatedPlayers" => {
                self.load_reanimated_players();
                Ok(())
            }
            "iso.areas.SafeHouse.init" => {
                // clearSafehouseList: the list a save's map_meta.bin fills later
                if let Some(m) = self.load.map_meta.as_mut() {
                    m.safehouses.clear();
                }
                Ok(())
            }
            // PathfindNative.useNativeCode: DebugOptions' own value, which `flag` answers again
            "pathfind.nativeCode.PathfindNative.useNativeCode=true"
            // threads: this port runs the World Streamer's jobs and the light where they are asked for, and
            // MapCollisionData.start only makes its thread in single player (its `start` is a server's)
            | "iso.WorldStreamer.create"
            | "iso.LightingThread.create"
            | "MapCollisionData.start"
            // four empty lists for each player, which only the network and debug menus fill
            | "iso.WorldMarkers.init"
            // the constructor writes nothing: its maps are for a server's vehicles
            | "new vehicles.VehicleManager"
            // an empty method
            | "iso.IsoWorld.PopulateCellWithSurvivors" => Ok(()),
            _ if label.starts_with("vehicles.VehicleManager.instance=")
                // read by the network's chunk requests only
                || label.starts_with("iso.IsoChunk.doServerRequests=")
                // written here and read nowhere
                || label.starts_with("ui.TutorialManager.activeControlZombies=")
                // one player: IsoPlayer.numPlayers is 1 from the start
                || label.starts_with("characters.IsoPlayer.numPlayers=") =>
            {
                Ok(())
            }
            _ => return None,
        })
    }

    /// zombie.entity.GameEntityManager.Init(worldVersion)
    fn game_entity_manager_init(&mut self, label: &str) -> Result<(), String> {
        let version = label
            .split_once('(')
            .and_then(|(_, v)| v.trim_end_matches(')').parse().ok())
            .ok_or("GameEntityManager.Init without a version")?;
        let data = self.read_save_file("entity_data.bin");
        let r = (self.load.systems.entities).init(data.as_deref(), version);
        self.load.logged.extend(r.err());
        Ok(())
    }

    /// AnimationPlayerRecorder.initMessaging, with ZomboidFileSystem.getMessagingDir's folder made.
    fn animation_recorder_init(&mut self) -> Result<(), String> {
        let dir = PathBuf::from(GameLoadingHost::cache_dir(self.s)).join("messaging");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        self.load.systems.animation_recorder.init_messaging(&dir);
        Ok(())
    }

    /// zombie.VirtualZombieManager.init, its random draws taken from the session's Rand and OutfitRNG.
    fn virtual_zombies_init(&mut self) -> Result<(), String> {
        let (lore, zombies, day_night_cycle) = {
            let o = self.sandbox()?;
            let o = o.0.borrow();
            let int = |n: &str| o.get_int(n).ok_or(format!("no sandbox option {n}"));
            (
                Lore::from_sandbox(&o)?,
                int("Zombies")?,
                int("DayNightCycle")?,
            )
        };
        // IsoWorld.getZombiesDisabled
        if zombies == 6 {
            return Ok(());
        }
        let time = self.s.game_time();
        let statics = self.s.lm.statics.clone();
        let (dawn, dusk) = super::exposed_game_time::with_climate(&statics, |c| {
            let season = c.get_season();
            (season.get_dawn(), season.get_dusk())
        })
        .map_err(|_| "no ClimateManager")?;
        let inactive =
            time.is_zombie_inactivity_phase(lore.active_only, day_night_cycle, dawn, dusk);
        let client = self.client()?;
        let state = &statics.state;
        let mut rand = client.rand_standard.borrow_mut();
        let mut outfit_rng = state.outfit_rng.borrow_mut();
        let mut world = ZombieWorld {
            floor_blood: Vec::new(),
            giblets: Vec::new(),
            rand: rand.clone(),
            outfit_rng: outfit_rng.clone(),
            lore,
            survivors: super::exposed_boot::survivor_factory(&statics),
            survivor_id_count: state.survivor_desc_id_count.get(),
            multiplier: 1.0,
            raining: false,
            anim_assets: None,
            sp: None,
            player_combat: None,
        };
        let made = (state.virtual_zombies.borrow_mut()).init(&mut world, inactive);
        *rand = world.rand;
        *outfit_rng = world.outfit_rng;
        state.survivor_desc_id_count.set(world.survivor_id_count);
        made
    }

    /// IsoMetaGrid.getMinX, getMinY, getWidth, getHeight
    fn grid_bounds(&self) -> Option<[i32; 4]> {
        let g = self.load.meta_grid.as_ref()?;
        Some([g.min_x, g.min_y, g.grid_x(), g.grid_y()])
    }

    /// zombie.iso.SpawnPoints.initSpawnRegions, then the rest of initSinglePlayer
    fn spawn_points_init(&mut self) -> Result<(), String> {
        let regions = self.spawn_regions()?;
        let now = GameLoadingHost::current_time_millis(self.s);
        let load = &mut *self.load;
        if let Some(grid) = load.meta_grid.as_ref() {
            let points = &mut load.systems.spawn_points;
            points.init_single_player(regions, grid, now);
            for line in &points.warnings {
                println!("WARN : General {line}");
            }
        }
        Ok(())
    }

    fn spawn_regions(&mut self) -> Result<Option<TableRef>, String> {
        let error = |e| format!("SpawnPoints.initSpawnRegions: {e:?}");
        let key = Object::str("SpawnRegionMgr");
        let manager = KahluaTableImpl::rawget(&self.s.lm.env, &key).map_err(error)?;
        let Object::Table(manager) = manager else {
            println!("ERROR: General SpawnRegionMgr is undefined");
            return Ok(None);
        };
        let f = KahluaTableImpl::rawget(&manager, &Object::str("getSpawnRegions"));
        let r = self.s.lm.thread.pcall_args(&f.map_err(error)?, &[]);
        let r = r.map_err(error)?;
        Ok(match r.get(1) {
            Some(Object::Table(t)) => Some(t.clone()),
            _ => None,
        })
    }

    /// zombie.iso.areas.isoregion.IsoRegions.init: the save's folder and what IsoRegionWorker.load reads of it; the
    /// worker thread's jobs are applied at once. Regions are not made from the flags (IsoRegions' notes).
    fn iso_regions_init(&mut self) {
        let mut worker = IsoRegionWorker::new();
        if self.has_save() {
            let dir = GameLoadingHost::file_in_current_save(self.s, "isoregiondata");
            if !dir.exists() {
                // File.mkdir's false is ignored
                let _ = std::fs::create_dir(&dir);
            }
            self.load.logged.extend(worker.load_folder(&dir).err());
        }
        self.load.systems.iso_regions = worker;
    }

    fn world_convert(&mut self) -> Result<(), String> {
        self.load.systems.world_version_error = false;
        if !self.has_save() {
            return Ok(());
        }
        let save = PathBuf::from(GameLoadingHost::current_save_dir(self.s));
        let name = GameLoadingHost::game_save_world(self.s);
        let Some(mode_dir) = save.parent() else {
            return Ok(());
        };
        let r = world_converter::convert(mode_dir, &name, &mut self.load.logged)?;
        self.load.systems.world_version_error = r == Conversion::WorldVersionError;
        Ok(())
    }

    /// zombie.popman.PlayerSpawns.addSpawn: only a place inside a building counts.
    fn player_spawned_at(&mut self, label: &str) {
        let args = label.split_once('(').map_or("", |(_, a)| a);
        let args = args.trim_end_matches(')').split(", ");
        let v: Vec<i32> = args.filter_map(|a| a.parse().ok()).collect();
        let ([x, y, z], Some(grid)) = (&v[..], self.load.meta_grid.as_ref()) else {
            return;
        };
        let (x, y, z) = (*x, *y, *z);
        let room = grid.get_room_at(x, y, z);
        if let Some((room, building)) = room.and_then(|r| Some((r, grid.room(r).building?))) {
            self.load.systems.player_spawns.push(PlayerSpawn {
                x,
                y,
                counter: -1,
                building,
                room,
            });
        }
    }

    /// zombie.radio.media.RecordedMedia.handleLegacyListenedLines: the lines a version 1 file kept for everyone.
    fn legacy_listened_lines(&mut self, player: bool) {
        let lines =
            self.with_tables(|t| std::mem::take(&mut t.recorded_media.legacy_listened_lines));
        if let (true, Some(p)) = (player, self.load.player0.as_ref()) {
            let lines = lines.unwrap_or_default();
            p.player.borrow_mut().known_media_lines.extend(lines);
        }
    }

    /// zombie.ReanimatedPlayers.loadReanimatedPlayers: `reanimated.bin`. NOT PORTED: IsoZombie.load, so the players who
    /// came back as zombies stay in the file; a save without any is read whole.
    fn load_reanimated_players(&mut self) {
        let Some(data) = self.read_save_file("reanimated.bin") else {
            return;
        };
        let mut bb = crate::java_nio::ByteBuffer::wrap_slice_buffer(&data);
        match bb.get_int().and_then(|_| bb.get_int()) {
            Ok(n) if n > 0 => self.s.not_ported(&format!(
                "ReanimatedPlayers.loadReanimatedPlayers ({n} zombies: IsoZombie.load)"
            )),
            Ok(_) => {}
            Err(e) => self.load.logged.push(e),
        }
    }

    /// zombie.globalObjects.SGlobalObjects.initSystems
    pub(super) fn server_global_objects_init(&mut self) {
        let statics = self.s.lm.statics.clone();
        exposed_global_objects::init_systems(&statics, &mut self.s.lm.thread);
        let mut g = statics.state.global_objects.borrow_mut();
        self.load.logged.append(&mut g.logged);
    }
}
