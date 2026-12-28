//! IsoWorld.init's singletons that hold little more than their first state, on the session: the tile definitions step by
//! step, the climate, the fog, the weather masks and the plants' wind.
use super::exposed_game_time::{self, ClimateReading};
use super::world_init_host::{ChunkTables, Session};
use crate::zombie::game_states::choose_game_info::ChooseGameInfo;
use crate::zombie::game_states::game_loading_state::GameLoadingHost;
use crate::zombie::iso::iso_world::TileDefinitionLoad;
use crate::zombie::iso::objects::object_render_effects::ObjectRenderEffectsStatics;
use crate::zombie::iso::weather::climate_manager::ClimateManager;
use crate::zombie::iso::weather::fog::improved_fog::ImprovedFog;
use crate::zombie::iso::weather::fx::weather_fx_mask::WeatherFxMask;

/// The state those singletons have after the load.
#[derive(Default)]
pub struct WorldStart {
    /// The tile definitions between `IsoSpriteManager.Dispose` and `ScriptManager.PostTileDefinitions` (the chunk
    /// tables take them there)
    pub tiles: Option<TileDefinitionLoad>,
    /// The chunk tables hold these tile definitions, and `IsoWorld.loadedTileDefinitions` has not run on them yet
    pub tiles_to_finish: bool,
    pub weather_fx_mask: WeatherFxMask,
    pub improved_fog: ImprovedFog,
    pub object_render_effects: ObjectRenderEffectsStatics,
    /// GameLoadingState.gameLoadingString
    pub game_loading_string: Option<String>,
}

/// The path and number of `member(sprites, path, number)`.
fn tile_file(label: &str) -> Option<(&str, i32)> {
    let args = label.split_once('(')?.1.strip_suffix(')')?;
    let (path, number) = args.split_once(", ")?.1.rsplit_once(", ")?;
    Some((path, number.parse().ok()?))
}

impl Session<'_> {
    /// The calls this module answers; None for the others.
    pub(super) fn world_start_call(&mut self, label: &str) -> Option<Result<(), String>> {
        if let Some(text) = label.strip_prefix("gameStates.GameLoadingState.gameLoadingString=") {
            self.load.start.game_loading_string = Some(text.to_string());
            return Some(Ok(()));
        }
        let member = label.split('(').next().unwrap_or(label);
        Some(match member {
            "iso.sprite.IsoSpriteManager.Dispose" => {
                *self.load.chunk_tables.borrow_mut() = None;
                *self.load.tables_without_dictionary.borrow_mut() = None;
                self.load.start.tiles = Some(TileDefinitionLoad::new());
                Ok(())
            }
            "iso.IsoWorld.LoadTileDefinitionsPropertyStrings"
            | "iso.IsoWorld.LoadTileDefinitions" => match tile_file(label) {
                Some((path, number)) => self.tile_file_load(member, path, number),
                None => return None,
            },
            "ZomboidFileSystem.loadModTileDefPropertyStrings" => {
                self.mod_tile_defs("iso.IsoWorld.LoadTileDefinitionsPropertyStrings")
            }
            "ZomboidFileSystem.loadModTileDefs" => {
                self.mod_tile_defs("iso.IsoWorld.LoadTileDefinitions")
            }
            "iso.IsoWorld.SetCustomPropertyValues" => match self.load.start.tiles.as_mut() {
                Some(t) => t.set_custom_property_values(),
                None => Ok(()),
            },
            "iso.IsoWorld.GenerateTilePropertyLookupTables" => self.client().map(|client| {
                let shared = client.shared.get();
                if let (Some(t), Some(s)) = (self.load.start.tiles.as_mut(), shared) {
                    t.generate_tile_property_lookup_tables(&s.scripts);
                }
            }),
            "iso.IsoWorld.registerFakeJumboTree" => {
                if let Some(t) = self.load.start.tiles.as_mut() {
                    t.register_fake_jumbo_tree();
                }
                Ok(())
            }
            "iso.IsoWorld.loadedTileDefinitions" => self.loaded_tile_definitions(),
            "iso.weather.fx.WeatherFxMask.init" => {
                let mut mask = std::mem::take(&mut self.load.start.weather_fx_mask);
                self.with_tables(|t| mask.init(&mut t.sprites));
                self.load.start.weather_fx_mask = mask;
                Ok(())
            }
            "iso.objects.ObjectRenderEffects.init" => {
                self.load.start.object_render_effects.init();
                Ok(())
            }
            "iso.weather.fog.ImprovedFog.init" => {
                let fog = exposed_game_time::with_climate(&self.s.lm.statics, |c| {
                    ClimateReading::of(c).fog_intensity
                });
                self.load.start.improved_fog.init(fog.unwrap_or_default());
                Ok(())
            }
            "iso.weather.ClimateManager.init" => self.climate_init(),
            "iso.weather.ClimateManager.postCellLoadSetSnow" => self.post_cell_load_set_snow(),
            _ => return None,
        })
    }

    /// `IsoSpriteManager.instance.AddSprite("media/ui/missing-tile.png")`
    pub(super) fn add_missing_tile_sprite(&mut self) {
        if let Some(t) = self.load.start.tiles.as_mut() {
            t.sprites.add_sprite("media/ui/missing-tile.png");
        }
    }

    /// Runs `f` on this world's tables, with or without their dictionary (a new game's comes later).
    pub(super) fn with_tables<R>(&mut self, f: impl FnOnce(&mut ChunkTables) -> R) -> Option<R> {
        self.ensure_chunk_tables();
        let mut loaded = self.load.chunk_tables.borrow_mut();
        let mut made = self.load.tables_without_dictionary.borrow_mut();
        match (loaded.as_mut(), made.as_mut()) {
            (Some(Ok(t)), _) | (_, Some(t)) => Some(f(t)),
            // the tables' own failure is in the log
            _ => None,
        }
    }

    /// zombie.iso.IsoWorld.LoadTileDefinitionsPropertyStrings / LoadTileDefinitions on one file: an unreadable one is
    /// logged, as any exception there.
    fn tile_file_load(&mut self, member: &str, path: &str, number: i32) -> Result<(), String> {
        let Some(t) = self.load.start.tiles.as_mut() else {
            return Ok(());
        };
        let file = std::path::Path::new(path);
        let r = if member.ends_with("PropertyStrings") {
            t.property_strings(file, path, number)
        } else {
            t.load_tile_definitions(file, path, number)
        };
        self.load.logged.extend(r.err());
        Ok(())
    }

    /// zombie.ZomboidFileSystem.loadModTileDefPropertyStrings / loadModTileDefs: the loaded mods' tile files.
    fn mod_tile_defs(&mut self, member: &str) -> Result<(), String> {
        let client = self.client()?;
        if client.fs.get_mod_ids().is_empty() {
            return Ok(());
        }
        // the mods' details are read into copies: the session's file system is shared and does not change here
        let mut fs = client.fs.clone();
        let mut log = Vec::new();
        let files = fs.mod_tile_defs(
            &mut ChooseGameInfo::new(),
            &mut client.translator.borrow_mut(),
            &mut log,
        );
        self.load.logged.extend(log);
        for (path, number) in files {
            self.tile_file_load(member, &path, number)?;
        }
        Ok(())
    }

    /// zombie.iso.IsoWorld.loadedTileDefinitions: the window sprites, the railings, then
    /// TileGeometryManager.loadedTileDefinitions. NOT PORTED: SpriteModelManager's, TileDepthTextureManager's and the
    /// attachments', and `HasLightOnSprite` (no texture is looked up here).
    fn loaded_tile_definitions(&mut self) -> Result<(), String> {
        if !std::mem::take(&mut self.load.start.tiles_to_finish) {
            return Ok(());
        }
        let root = self.s.lm.loader.borrow().game_root().to_path_buf();
        let r = self.with_tables(|t| {
            t.tile_definitions
                .loaded_tile_definitions(&mut t.sprites, &t.alias, &|_| false)?;
            Ok::<_, String>(crate::zombie::tile_depth::tile_geometry_file::load(
                &root,
                &mut t.sprites,
                &t.alias,
            ))
        });
        let geometry = r.unwrap_or(Ok(Ok(())))?;
        self.load.logged.extend(geometry.err());
        Ok(())
    }

    /// zombie.iso.weather.ClimateManager.init(metaGrid). WorldFlares.Clear: the port has no flares; ClimateHistory.init is
    /// empty.
    fn climate_init(&mut self) -> Result<(), String> {
        let env = self.s.climate_env()?;
        let mode = GameLoadingHost::game_mode(self.s);
        let time = self.s.game_time();
        let g = self
            .load
            .meta_grid
            .as_ref()
            .ok_or("ClimateManager.init before the meta grid")?;
        let bounds = [g.min_x, g.max_x, g.min_y, g.max_y];
        let statics = &self.s.lm.statics;
        let season = statics
            .state
            .erosion
            .borrow()
            .as_ref()
            .map(|e| e.season.clone())
            .ok_or("ClimateManager.init before ErosionGlobals.Boot")?;
        let init = |c: &mut ClimateManager| {
            let [min_x, max_x, min_y, max_y] = bounds;
            c.init(season, min_x, max_x, min_y, max_y, &mode, &time, &env);
        };
        exposed_game_time::with_climate(statics, init).map_err(|_| "no ClimateManager")?;
        Ok(())
    }

    /// zombie.iso.weather.ClimateManager.postCellLoadSetSnow
    fn post_cell_load_set_snow(&mut self) -> Result<(), String> {
        let enabled = matches!(
            self.sandbox()?.0.borrow().get("EnableSnowOnGround"),
            Some(crate::zombie::sandbox_options::Value::Boolean(true))
        );
        let statics = self.s.lm.statics.clone();
        let (frac, winter) = exposed_game_time::with_climate(&statics, |c| {
            (c.snow_frac_now, c.can_do_winter_sprites)
        })
        .map_err(|_| "no ClimateManager")?;
        if let Some(cell) = self.load.grid.borrow_mut().cell.as_mut() {
            cell.set_snow_target((frac * 100.0) as i32, enabled);
        }
        self.with_tables(|t| {
            if let Some(e) = statics.state.erosion.borrow_mut().as_mut() {
                e.ice_queen_set_snow(&mut t.sprites, winter && frac > 0.2);
            }
        });
        Ok(())
    }
}

/// `new ClimateManager()`'s last act and `ClimateManager.setInstance`: OnClimateManagerInit with the new manager.
pub(super) fn new_climate_manager(s: &mut super::client_boot::MenuSession) {
    let client = s.lm.statics.state.client.borrow().clone();
    let climate = match client.as_ref() {
        Some(c) => ClimateManager::new(&mut *c.rand_standard.borrow_mut()),
        None => ClimateManager::default(),
    };
    let object = exposed_game_time::climate_object(climate);
    if let Err(e) = s.fire("OnClimateManagerInit", std::slice::from_ref(&object)) {
        // logged, the manager stays
        eprintln!("{e}");
    }
    exposed_game_time::set_climate_instance(&s.lm.statics, object);
}
