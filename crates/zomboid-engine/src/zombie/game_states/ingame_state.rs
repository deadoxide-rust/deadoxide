//! zombie.gameStates.IngameState: the state the game plays in. This port is the class's own control flow; everything it
//! reads or calls outside its fields is the host's `IngameHost`. The class is almost entirely calls out (a `Reach.java`
//! run from `enter`, `update`, `render` or `exit` reaches 7000 to 13000 methods), so a call out is named by the Java
//! member it makes instead of having a trait method each: `call("iso.IsoWorld.update")` (the package without `zombie.`),
//! a one-argument call as `name(value)` with `_` for an object, a static write as `name=value`.
//!
//! ponytail: members are strings; give the host typed methods when a real one implements it.
//!
//! The debug overhead draws are the host's `call`s too: `renderi`/`render`/`renderline null <rect> <colour>` for the
//! SpriteRenderer and `DrawString <x> <y> <text> <colour>` for the TextManager.
//!
//! `createWorld`, `copyWorld`, `copyDirectory` and `countAllFiles` are real file operations.
//!
//! Not ported: what the calls do (the host's); `debugTimes`, a list of `System.nanoTime()` the class only writes.
use std::path::{Path, MAIN_SEPARATOR_STR};

use crate::java::{double_to_string, float_to_string};
use crate::zombie::game_states::game_state_machine::StateAction;
use crate::zombie::iso::building_def::BuildingDef;
use crate::zombie::iso::room_def::RoomDef;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType;
use crate::zombie::ui::screen_fader::ScreenFader;
use crate::zombie::util::string_utils::is_null_or_whitespace;

/// What IngameState reads and calls outside its own fields.
pub trait IngameHost {
    /// A call or static write made for its effect. `Err` is the exception it throws.
    fn call(&mut self, member: &str) -> Result<(), String>;
    /// A boolean the class reads: a field or a method answering boolean; for a reference, whether it is not null.
    fn flag(&mut self, member: &str) -> bool;
    /// An int the class reads.
    fn int(&mut self, member: &str) -> i32;
    /// A float the class reads.
    fn float(&mut self, member: &str) -> f32;
    /// A String the class reads.
    fn string(&mut self, member: &str) -> String;
    /// ExceptionLogger.logException
    fn log_exception(&mut self, error: &str);
    /// System.currentTimeMillis()
    fn current_time_millis(&mut self) -> i64;
    /// Thread.sleep
    fn sleep(&mut self, millis: i64);
    /// SpriteRenderer.instance.renderi(null, 0, 0, w, h, 0, 0, 0, a): ScreenFader.render's quad
    fn render_fader(&mut self, alpha: f32);

    /// UIManager.getUI(), each element's answers
    fn ui_elements(&mut self) -> Vec<UiElement>;

    // debug overhead
    /// cell.getGridSquare(x, y, z)
    fn grid_square(&mut self, x: i32, y: i32, z: i32) -> Option<DebugSquare>;
    /// IsoWorld.instance.metaGrid.getCell(x, y): its buildings with their rooms, None for a null cell
    fn meta_cell(&mut self, x: i32, y: i32) -> Option<Vec<(BuildingDef, Vec<RoomDef>)>>;
    /// currentCell.getGridSquare(x, y, 0).getBuilding().getDef(), None when any of them is null
    fn building_at(&mut self, x: i32, y: i32) -> Option<BuildingDef>;

    // players
    /// IsoPlayer.players[i] != null
    fn has_player(&mut self, i: usize) -> bool;
    /// IsoPlayer.setInstance(IsoPlayer.players[i])
    fn set_player_instance(&mut self, i: usize);
    /// IsoCamera.setCameraCharacter(IsoPlayer.players[i])
    fn set_camera_character(&mut self, i: usize);
    /// Core.getInstance().StartFrame(n, clear)
    fn start_frame(&mut self, n: i32, clear: bool);
    /// Core.getInstance().StartFrameUI()
    fn start_frame_ui(&mut self) -> bool;

    // enter and exit
    /// SteamFriends.UpdateRichPresenceConnectionInfo
    fn rich_presence(&mut self, status: &str, connect: &str);
    /// IsoWorld.instance.currentCell.chunkMap.length
    fn chunk_maps(&mut self) -> usize;
    /// IsoWorld.instance.currentCell.chunkMap[map].getChunk(x, y), as the host's chunk id
    fn get_chunk(&mut self, map: usize, x: i32, y: i32) -> Option<usize>;
    /// The chunk's `refs`: the chunk maps holding it (by their player index, as IsoChunk.refs)
    fn chunk_refs(&mut self, chunk: usize) -> std::cell::RefMut<'_, Vec<i32>>;
}

/// What `renderframetext` asks an element of UIManager.getUI().
#[derive(Clone, Copy, Debug)]
pub struct UiElement {
    /// the host's name for it
    pub id: usize,
    /// `instanceof ActionProgressBar`
    pub progress_bar: bool,
    pub visible: bool,
    pub follow_game_world: bool,
    pub render_this_player_only: i32,
}

/// What the debug overhead asks an IsoGridSquare.
#[derive(Clone, Debug, Default)]
pub struct DebugSquare {
    /// the flags of its properties
    pub flags: Vec<IsoFlagType>,
    /// `hasTypes`, one bit per IsoObjectType
    pub types: u64,
}

/// The statics `renderDebugOverhead2` leaves for the point translations: `draww`, `drawh`, `xPos`, `yPos`, `offx`,
/// `offy`, `zoom`.
#[derive(Clone, Copy, Debug, Default)]
pub struct DebugView {
    pub draw_w: f32,
    pub draw_h: f32,
    pub x_pos: f32,
    pub y_pos: f32,
    pub off_x: f32,
    pub off_y: f32,
    pub zoom: f32,
}

impl DebugView {
    /// zombie.gameStates.IngameState.translatePointX
    pub fn translate_point_x(&self, x: f32, cam_x: f32, zoom: f32, off_x: f32) -> f32 {
        (x - cam_x) * zoom + off_x + self.draw_w / 2.0
    }

    /// zombie.gameStates.IngameState.translatePointY
    pub fn translate_point_y(&self, y: f32, cam_y: f32, zoom: f32, off_y: f32) -> f32 {
        (y - cam_y) * zoom + off_y + self.draw_h / 2.0
    }

    /// zombie.gameStates.IngameState.invTranslatePointX
    pub fn inv_translate_point_x(&self, x: f32, cam_x: f32, zoom: f32, off_x: f32) -> f32 {
        (x - self.draw_w / 2.0 - off_x) / zoom + cam_x
    }

    /// zombie.gameStates.IngameState.invTranslatePointY
    pub fn inv_translate_point_y(&self, y: f32, cam_y: f32, zoom: f32, off_y: f32) -> f32 {
        (y - self.draw_h / 2.0 - off_y) / zoom + cam_y
    }

    /// zombie.gameStates.IngameState.renderRect: a world rectangle, culled to the screen.
    fn render_rect(
        &self,
        h: &mut impl IngameHost,
        [x, y, w, d]: [f32; 4],
        colour: [f32; 4],
    ) -> Result<(), String> {
        let x1 = self.translate_point_x(x, self.x_pos, self.zoom, self.off_x);
        let y1 = self.translate_point_y(y, self.y_pos, self.zoom, self.off_y);
        let x2 = self.translate_point_x(x + w, self.x_pos, self.zoom, self.off_x);
        let y2 = self.translate_point_y(y + d, self.y_pos, self.zoom, self.off_y);
        let width = h.int("core.Core.getScreenWidth") as f32;
        if x1 >= width || x2 < 0.0 {
            return Ok(());
        }
        let height = h.int("core.Core.getScreenHeight") as f32;
        if y1 >= height || y2 < 0.0 {
            return Ok(());
        }
        let rect = [x1, y1, x2 - x1, y2 - y1].map(float_to_string).join(" ");
        h.call(&format!("render null {rect} {}", rgba(colour)))
    }

    /// zombie.gameStates.IngameState.renderLine: a world line, dropped when both ends are past the same screen edge.
    fn render_line(
        &self,
        h: &mut impl IngameHost,
        [x1, y1, x2, y2]: [f32; 4],
        colour: [f32; 4],
    ) -> Result<(), String> {
        let sx1 = self.translate_point_x(x1, self.x_pos, self.zoom, self.off_x);
        let sy1 = self.translate_point_y(y1, self.y_pos, self.zoom, self.off_y);
        let sx2 = self.translate_point_x(x2, self.x_pos, self.zoom, self.off_x);
        let sy2 = self.translate_point_y(y2, self.y_pos, self.zoom, self.off_y);
        let width = h.int("core.Core.getScreenWidth") as f32;
        let height = h.int("core.Core.getScreenHeight") as f32;
        if (sx1 >= width && sx2 >= width)
            || (sy1 >= height && sy2 >= height)
            || (sx1 < 0.0 && sx2 < 0.0)
            || (sy1 < 0.0 && sy2 < 0.0)
        {
            return Ok(());
        }
        let ends = [sx1, sy1, sx2, sy2].map(|v| (v as i32).to_string());
        h.call(&format!(
            "renderline null {} {}",
            ends.join(" "),
            rgba(colour)
        ))
    }
}

fn rgba(colour: [f32; 4]) -> String {
    colour.map(float_to_string).join(" ")
}

fn renderi(h: &mut impl IngameHost, rect: [i32; 4], colour: [f32; 4]) -> Result<(), String> {
    let rect = rect.map(|v| v.to_string()).join(" ");
    h.call(&format!("renderi null {rect} {}", rgba(colour)))
}

fn draw_string(
    h: &mut impl IngameHost,
    x: i32,
    y: i32,
    text: &str,
    colour: [f64; 4],
) -> Result<(), String> {
    let at = [f64::from(x), f64::from(y)].map(double_to_string).join(" ");
    let colour = colour.map(double_to_string).join(" ");
    h.call(&format!("DrawString {at} {text} {colour}"))
}

/// zombie.gameStates.IngameState.renderDebugOverhead: the loaded cell from above, `tilew` pixels a square, with the
/// flags and object types of the square under the mouse.
pub fn render_debug_overhead(
    h: &mut impl IngameHost,
    draw_floor: i32,
    tilew: i32,
    off_x: i32,
    off_y: i32,
) -> Result<(), String> {
    h.call("input.Mouse.update")?;
    let mx = (h.int("input.Mouse.getX") - off_x) / tilew;
    let my = (h.int("input.Mouse.getY") - off_y) / tilew;
    let width = h.int("iso.IsoCell.getWidthInTiles");
    let height = h.int("iso.IsoCell.getHeightInTiles");
    let area = [off_x, off_y, tilew * width, tilew * height];
    renderi(h, area, [0.7, 0.7, 0.7, 1.0])?;
    let min_x = h.int("iso.IsoChunkMap.getWorldXMinTiles");
    let min_y = h.int("iso.IsoChunkMap.getWorldYMinTiles");
    if let Some(square) = h.grid_square(mx + min_x, my + min_y, 0) {
        let (title, item) = ([1.0; 4], [0.6, 0.6, 0.8, 1.0]);
        let mut y = 48;
        draw_string(h, 48, y, "SQUARE FLAGS", title)?;
        y += 20;
        for n in 0..IsoFlagType::MAX.index() {
            let flag = IsoFlagType::from_index(n);
            if square.flags.contains(&flag) {
                draw_string(h, 56, y, flag.name(), item)?;
                y += 18;
            }
        }
        y += 16;
        draw_string(h, 48, y, "SQUARE OBJECT TYPES", title)?;
        y += 20;
        for n in 0..64 {
            if square.types & (1u64 << n) != 0 {
                draw_string(h, 56, y, IsoObjectType::from_index(n).name(), item)?;
                y += 18;
            }
        }
    }

    for x in 0..width {
        for y in 0..height {
            let Some(square) = h.grid_square(x + min_x, y + min_y, draw_floor) else {
                continue;
            };
            let has = |f| square.flags.contains(&f);
            let (px, py) = (off_x + x * tilew, off_y + y * tilew);
            if has(IsoFlagType::solid) || has(IsoFlagType::solidtrans) {
                renderi(h, [px, py, tilew, tilew], [0.5, 0.5, 0.5, 255.0])?;
            } else if !has(IsoFlagType::exterior) {
                renderi(h, [px, py, tilew, tilew], [0.8, 0.8, 0.8, 1.0])?;
            }
            if square.types & (1u64 << IsoObjectType::tree.index()) != 0 {
                renderi(h, [px, py, tilew, tilew], [0.4, 0.8, 0.4, 1.0])?;
            }
            if has(IsoFlagType::collideN) {
                renderi(h, [px, py, tilew, 1], [0.2, 0.2, 0.2, 1.0])?;
            }
            if has(IsoFlagType::collideW) {
                renderi(h, [px, py, 1, tilew], [0.2, 0.2, 0.2, 1.0])?;
            }
        }
    }
    Ok(())
}

/// The state `redirect_state` leaves for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IngameRedirect {
    MainScreen,
    ServerDisconnect,
    DebugGlobalObject,
    DebugChunk,
    AnimationViewer,
    AttachmentEditor,
    EditVehicle,
    SpriteModelEditor,
    TileGeometry,
    WorldMapEditor,
    SeamEditor,
}

impl IngameRedirect {
    /// The Java class's name.
    pub fn class_name(&self) -> &'static str {
        match self {
            IngameRedirect::MainScreen => "zombie.gameStates.MainScreenState",
            IngameRedirect::ServerDisconnect => "zombie.gameStates.ServerDisconnectState",
            IngameRedirect::DebugGlobalObject => "zombie.gameStates.DebugGlobalObjectState",
            IngameRedirect::DebugChunk => "zombie.gameStates.DebugChunkState",
            IngameRedirect::AnimationViewer => "zombie.gameStates.AnimationViewerState",
            IngameRedirect::AttachmentEditor => "zombie.gameStates.AttachmentEditorState",
            IngameRedirect::EditVehicle => "zombie.vehicles.EditVehicleState",
            IngameRedirect::SpriteModelEditor => "zombie.gameStates.SpriteModelEditorState",
            IngameRedirect::TileGeometry => "zombie.gameStates.TileGeometryState",
            IngameRedirect::WorldMapEditor => "zombie.worldMap.editor.WorldMapEditorState",
            IngameRedirect::SeamEditor => "zombie.gameStates.SeamEditorState",
        }
    }
}

/// zombie.gameStates.IngameState; Java's statics are fields here.
#[derive(Debug)]
pub struct IngameState {
    pub wait_mul: i32,
    pub number_ticks: i64,
    pub paused: bool,
    pub save_delay: f32,
    pub redirect: Option<IngameRedirect>,
    pub did_server_disconnect_state: bool,
    pub fps_key_down: bool,
    pub tick_count: i32,
    pub show_animation_viewer: bool,
    pub show_attachment_editor: bool,
    pub show_chunk_debugger: bool,
    pub show_sprite_model_editor: bool,
    pub show_tile_geometry_editor: bool,
    pub show_global_object_debugger: bool,
    pub show_vehicle_editor: Option<String>,
    pub show_world_map_editor: Option<String>,
    pub show_seam_editor: bool,
    pub loading: bool,
    pub debug_view: DebugView,
}

/// `exit`'s stops, after the world streamer is idle.
const EXIT_STOPS: [&str; 5] = [
    "iso.WorldStreamer.stop",
    "iso.LightingThread.stop",
    "MapCollisionData.stop",
    "characters.animals.AnimalPopulationManager.stop",
    "popman.ZombiePopulationManager.stop",
];

/// `exit`'s resets of the world, up to the player database.
const EXIT_WORLD: [&str; 34] = [
    "iso.weather.fx.WeatherFxMask.destroy",
    "iso.areas.isoregion.IsoRegions.reset",
    "iso.weather.Temperature.reset",
    "iso.WorldMarkers.reset",
    "iso.IsoMarkers.reset",
    "iso.SearchMode.reset",
    "radio.ZomboidRadio.Reset",
    "iso.objects.IsoWaveSignal.Reset",
    "entity.GameEntityManager.Reset",
    "entity.components.spriteconfig.SpriteConfigManager.Reset",
    "entity.components.fluids.Fluid.Reset",
    "entity.energy.Energy.Reset",
    "entity.components.crafting.recipe.CraftRecipeManager.Reset",
    "erosion.ErosionGlobals.Reset",
    "iso.objects.IsoGenerator.Reset",
    "core.stash.StashSystem.Reset",
    "LootRespawn.Reset",
    "vehicles.VehicleCache.Reset",
    "vehicles.VehicleIDMap.Reset",
    "iso.IsoWorld.KillCell",
    "inventory.ItemSoundManager.Reset",
    "iso.IsoChunk.Reset",
    "network.ChunkChecksum.Reset",
    "network.ClientServerMap.Reset",
    "spnetwork.SinglePlayerClient.Reset",
    "spnetwork.SinglePlayerServer.Reset",
    "network.PassengerMap.Reset",
    "core.skinnedmodel.DeadBodyAtlas.Reset",
    "core.skinnedmodel.model.WorldItemAtlas.Reset",
    "iso.fboRenderChunk.FBORenderCorpses.Reset",
    "iso.fboRenderChunk.FBORenderItems.Reset",
    "iso.fboRenderChunk.FBORenderChunkManager.Reset",
    "iso.fboRenderChunk.FBORenderCell.Reset",
    "iso.sprite.CorpseFlies.Reset",
];

/// `exit`'s resets after the player database.
const EXIT_DEFINITIONS: [&str; 7] = [
    "vehicles.VehiclesDB2.Reset",
    "worldMap.WorldMap.Reset",
    "characters.animals.AnimalDefinitions.Reset",
    "characters.animals.AnimalZones.Reset",
    "characters.animals.MigrationGroupDefinitions.Reset",
    "iso.areas.DesignationZone.Reset",
    "iso.areas.DesignationZoneAnimal.Reset",
];

/// `exit`'s new singletons and the resets of the game's data, up to the sound update.
const EXIT_DATA: [&str; 65] = [
    "new iso.WorldStreamer",
    "core.physics.WorldSimulation.destroy",
    "new core.physics.WorldSimulation",
    "debug.DebugType.debugln(IngameState.exit 8)",
    "VirtualZombieManager.Reset",
    "new VirtualZombieManager",
    "new ReanimatedPlayers",
    "GameSounds.Reset",
    "vehicles.VehicleType.Reset",
    "vehicles.VirtualVehicleManager.Reset",
    "text.templating.TemplateText.Reset",
    "CombatManager.Reset",
    "iso.weather.ClimateMoon.Reset",
    "iso.weather.ClimateManager.Reset",
    "Lua.LuaEventManager.Reset",
    "Lua.MapObjects.Reset",
    "globalObjects.CGlobalObjects.Reset",
    "globalObjects.SGlobalObjects.Reset",
    "BaseAmbientStreamManager.stop",
    "BaseSoundManager.stop",
    "characters.IsoPlayer.setInstance(_)",
    "iso.IsoCamera.clearCameraCharacter",
    "ui.TutorialManager.stealControl=false",
    "ui.UIManager.init",
    "scripting.objects.RegistryReset.resetAll",
    "scripting.ScriptManager.Reset",
    "core.skinnedmodel.population.ClothingDecals.Reset",
    "core.skinnedmodel.population.BeardStyles.Reset",
    "core.skinnedmodel.population.HairStyles.Reset",
    "core.skinnedmodel.population.OutfitManager.Reset",
    "core.skinnedmodel.advancedanimation.AnimationSet.Reset",
    "GameSounds.Reset",
    "characters.SurvivorFactory.Reset",
    "gameStates.ChooseGameInfo.Reset",
    "characters.AttachedItems.AttachedLocations.Reset",
    "characters.WornItems.BodyLocations.reset",
    "iso.ContainerOverlays.Reset",
    "iso.BentFences.Reset",
    "iso.BrokenFences.Reset",
    "iso.TileOverlays.Reset",
    "Lua.LuaHookManager.Reset",
    "characters.skills.CustomPerks.Reset",
    "characters.skills.PerkFactory.Reset",
    "sandbox.CustomSandboxOptions.Reset",
    "SandboxOptions.Reset",
    "Lua.LuaManager.init",
    "input.JoypadManager.Reset",
    "input.GameKeyboard.doLuaKeyPressed=true",
    "GameWindow.activatedJoyPad=null",
    "GameWindow.okToSaveOnExit=false",
    "GameWindow.loadedAsClient=false",
    "core.Core.challengeId=null",
    "core.Core.tutorial=false",
    "core.Core.setChallenge(false)",
    "core.Core.setForceSnow(false)",
    "core.Core.setZombieGroupSound(true)",
    "core.Core.setFlashIsoCursor(false)",
    "SystemDisabler.Reset",
    "core.textures.Texture.nullTextures.clear",
    "core.textures.NinePatchTexture.Reset",
    "spriteModel.SpriteModelManager.Reset",
    "tileDepth.TileGeometryManager.Reset",
    "tileDepth.TileDepthTextureManager.Reset",
    "seams.SeamManager.Reset",
    "seating.SeatingManager.Reset",
];

impl Default for IngameState {
    fn default() -> Self {
        IngameState {
            wait_mul: 20,
            number_ticks: 0,
            paused: false,
            save_delay: 0.0,
            redirect: None,
            did_server_disconnect_state: false,
            fps_key_down: false,
            tick_count: 0,
            show_animation_viewer: false,
            show_attachment_editor: false,
            show_chunk_debugger: false,
            show_sprite_model_editor: false,
            show_tile_geometry_editor: false,
            show_global_object_debugger: false,
            show_vehicle_editor: None,
            show_world_map_editor: None,
            show_seam_editor: false,
            loading: false,
            debug_view: DebugView::default(),
        }
    }
}

/// The server-only updates of `UpdateStuff`, each with its own catch.
const SERVER_UPDATES: [&str; 4] = [
    "BaseAmbientStreamManager.update",
    "vehicleNetworkSound.server.Manager.update",
    "network.server.AnimEventEmulator.update",
    "network.BodyDamageSync.update",
];

/// Runs `body` as a Java `try` whose catch only logs.
fn logged<H: IngameHost>(h: &mut H, body: impl FnOnce(&mut H) -> Result<(), String>) {
    if let Err(e) = body(h) {
        h.log_exception(&e);
    }
}

/// `str.replace("/", File.separator).replace("\\", File.separator)`, cut at its last separator, back with `/`.
fn save_dir(cache: &str, name: &str) -> String {
    let path = format!("{cache}{MAIN_SEPARATOR_STR}{name}{MAIN_SEPARATOR_STR}")
        .replace('/', MAIN_SEPARATOR_STR)
        .replace('\\', MAIN_SEPARATOR_STR);
    let end = path.rfind(MAIN_SEPARATOR_STR).unwrap_or(path.len());
    path[..end].replace('\\', "/")
}

/// zombie.gameStates.IngameState.createWorld: the directory of the save and `Core.gameSaveWorld`. A failed `mkdirs` is
/// ignored, as the original ignores its false.
pub fn create_world(h: &mut impl IngameHost, world_name: &str) -> Result<(), String> {
    let name = world_name.replace(' ', "_");
    let name = name.trim_matches(|c: char| c <= ' ');
    let dir = save_dir(&h.string("ZomboidFileSystem.getGameModeCacheDir"), name);
    if !Path::new(&dir).exists() {
        let _ = std::fs::create_dir_all(&dir);
    }
    h.call(&format!("core.Core.gameSaveWorld({name})"))
}

/// zombie.gameStates.IngameState.copyWorld
pub fn copy_world(h: &mut impl IngameHost, src: &str, dest: &str) -> Result<(), String> {
    let cache = h.string("ZomboidFileSystem.getGameModeCacheDir");
    let from = save_dir(&cache, src);
    let to = save_dir(&cache, dest);
    if h.flag("gameStates.GameLoadingState.convertingWorld") {
        let count = count_all_files(h, Path::new(&from));
        h.call(&format!(
            "gameStates.GameLoadingState.convertingFileMax={count}"
        ))?;
    }
    logged(h, |h| copy_directory(h, Path::new(&from), Path::new(&to)));
    Ok(())
}

/// zombie.gameStates.IngameState.countAllFiles with its CountFileVisitor: every entry under `dir` that is not a
/// directory (links are not followed); one that cannot be read is logged.
/// zombie.gameStates.IngameState.preVisitDirectory
/// zombie.gameStates.IngameState.visitFile
/// zombie.gameStates.IngameState.visitFileFailed
/// zombie.gameStates.IngameState.postVisitDirectory
fn count_all_files(h: &mut impl IngameHost, dir: &Path) -> i32 {
    match std::fs::symlink_metadata(dir) {
        Ok(m) if !m.is_dir() => 1,
        Ok(_) => match std::fs::read_dir(dir) {
            Ok(entries) => entries
                .map(|entry| match entry {
                    Ok(entry) => count_all_files(h, &entry.path()),
                    Err(e) => {
                        h.log_exception(&format!("java.io.IOException: {e}"));
                        0
                    }
                })
                .sum(),
            Err(e) => {
                h.log_exception(&format!("java.io.IOException: {e}"));
                0
            }
        },
        Err(e) => {
            h.log_exception(&format!("java.io.IOException: {e}"));
            0
        }
    }
}

/// zombie.gameStates.IngameState.copyDirectory: an `Err` is the IOException that ends the copy.
pub fn copy_directory(h: &mut impl IngameHost, from: &Path, to: &Path) -> Result<(), String> {
    let io = |e: std::io::Error| format!("java.io.IOException: {e}");
    if from.is_dir() {
        if !to.exists() {
            let _ = std::fs::create_dir(to);
        }
        for entry in std::fs::read_dir(from).map_err(io)? {
            let name = entry.map_err(io)?.file_name();
            copy_directory(h, &from.join(&name), &to.join(&name))?;
        }
    } else {
        let mut input = std::fs::File::open(from).map_err(io)?;
        let mut output = std::fs::File::create(to).map_err(io)?;
        std::io::copy(&mut input, &mut output).map_err(io)?;
        if h.flag("gameStates.GameLoadingState.convertingWorld") {
            let count = h.int("gameStates.GameLoadingState.convertingFileCount") + 1;
            h.call(&format!(
                "gameStates.GameLoadingState.convertingFileCount={count}"
            ))?;
        }
    }
    Ok(())
}

fn calls(h: &mut impl IngameHost, members: &[&str]) -> Result<(), String> {
    members.iter().try_for_each(|m| h.call(m))
}

/// `DebugType.<any>.debugln(text)`: the type is not told apart.
fn debugln(h: &mut impl IngameHost, text: &str) -> Result<(), String> {
    h.call(&format!("debug.DebugType.debugln({text})"))
}

impl IngameState {
    /// zombie.gameStates.IngameState.IngameState
    pub fn new(h: &mut impl IngameHost) -> Result<Self, String> {
        h.call("characters.IsoPlayer.visitAllPlayers(_)")?;
        Ok(IngameState::default())
    }

    /// zombie.gameStates.IngameState.enter
    pub fn enter(&mut self, h: &mut impl IngameHost) -> Result<(), String> {
        self.loading = true;
        let ui_fbo = h.flag("core.Core.supportsFBO") && h.flag("core.Core.getOptionUIFBO");
        h.call(&format!("ui.UIManager.useUiFbo={ui_fbo}"))?;
        if !h.flag("core.Core.getUseShaders") {
            h.call("core.SceneShaderStore.weatherShader=null")?;
        }

        calls(
            h,
            &[
                "GameSounds.fix3DListenerPosition(false)",
                "characters.IsoPlayer.updateUsername",
                "characters.IsoPlayer.setSceneCulled(false)",
                "inventory.ItemContainer.addItemsToProcessItems",
                "ZombieSpawnRecorder.init",
            ],
        )?;
        if !h.flag("network.GameServer.server") {
            h.call("iso.IsoChunkMap.processAllLoadGridSquare")?;
            h.call("iso.IsoChunkMap.update")?;
            if !h.flag("network.GameClient.client") {
                h.call("vehicles.VehiclesDB2.loadVehiclesInMeta")?;
                h.call("iso.LightingThread.GameLoadingUpdate")?;
            }
        }

        self.loading = false;
        if let Err(e) = h.call("MapCollisionData.startGame") {
            h.log_exception(&e);
        }

        h.call("iso.IsoCell.putInVehicle(_)")?;
        let music = if h.flag("core.Core.isTutorial") {
            "Tutorial"
        } else {
            "InGame"
        };
        h.call(&format!("BaseSoundManager.setMusicState({music})"))?;
        calls(
            h,
            &[
                "iso.weather.ClimateManager.update",
                "BaseAmbientStreamManager.checkHaveElectricity",
                "Lua.LuaEventManager.triggerEvent(OnGameStart)",
                "Lua.LuaEventManager.triggerEvent(OnLoad)",
                "popman.PoolCaps.onLoadingFinished",
            ],
        )?;
        if h.flag("network.GameClient.client") {
            h.call("network.GameClient.sendPlayerConnect(_)")?;
            h.call("debug.DebugLog.log(Waiting for player-connect response from server)")?;
            while h.int("characters.IsoPlayer.onlineId") == -1
                && h.flag("network.GameClient.connection")
            {
                h.sleep(10);
                h.call("network.GameClient.update")?;
            }

            h.call("iso.weather.ClimateManager.update")?;
            h.call("iso.LightingThread.GameLoadingUpdate")?;
        }

        if h.flag("network.GameClient.client") && h.flag("core.znet.SteamUtils.isSteamModeEnabled")
        {
            let ip = h.string("network.GameClient.ip");
            let connect = format!("+connect {ip}:{}", h.int("network.GameClient.port"));
            h.rich_presence("In game", &connect);
        }

        calls(
            h,
            &[
                "iso.fboRenderChunk.FBORenderOcclusion.init",
                "ui.UIManager.setbFadeBeforeUI(false)",
                "ui.UIManager.FadeIn(0.3499999940395355)",
                "org.lwjglx.opengl.Display.addFocusGainedListener(_)",
                "org.lwjglx.opengl.Display.addFocusLostListener(_)",
            ],
        )
    }

    /// zombie.gameStates.IngameState.exit: the fade to black over the world, then every singleton of the played world
    /// stopped or reset and the game's data loaded again for the main menu.
    pub fn exit(&mut self, h: &mut impl IngameHost) -> Result<(), String> {
        debugln(h, "IngameState.exit 1")?;
        h.call("org.lwjglx.opengl.Display.removeFocusGainedListener(_)")?;
        h.call("org.lwjglx.opengl.Display.removeFocusLostListener(_)")?;
        if h.flag("core.znet.SteamUtils.isSteamModeEnabled") {
            h.rich_presence("", "");
        }

        h.call("ui.UIManager.useUiFbo=false")?;
        if h.flag("ui.FPSGraph.instance") {
            h.call("ui.FPSGraph.setVisible(false)")?;
        }

        h.call("ui.UIManager.updateBeforeFadeOut")?;
        h.call("BaseSoundManager.setMusicState(MainMenu)")?;
        let mut fader = ScreenFader::default();
        fader.start_fade_to_black();
        let use_ui_fbo = h.flag("ui.UIManager.useUiFbo");
        h.call("ui.UIManager.useUiFbo=false")?;
        debugln(h, "IngameState.exit 2")?;

        while fader.is_fading() {
            let mut clear = true;
            let mut n = 0;
            while n < h.int("characters.IsoPlayer.numPlayers") {
                if h.has_player(n as usize) {
                    h.set_player_instance(n as usize);
                    h.set_camera_character(n as usize);
                    h.call("iso.sprite.IsoSprite.globalOffsetX=-1.0")?;
                    h.start_frame(n, clear);
                    h.call(&format!("iso.IsoCamera$FrameState.set({n})"))?;
                    h.call("iso.IsoWorld.render")?;
                    h.call(&format!("core.Core.EndFrame({n})"))?;
                    clear = false;
                }
                n += 1;
            }

            h.call("core.Core.RenderOffScreenBuffer")?;
            h.start_frame_ui();
            h.call("ui.UIManager.render")?;
            let now = h.current_time_millis();
            fader.update(now);
            h.render_fader(fader.get_alpha());
            h.call("core.Core.EndFrameUI")?;
            let alpha = float_to_string(fader.get_alpha());
            debugln(h, &format!("IngameState.exit 3 (alpha={alpha})"))?;
            if fader.is_fading() {
                h.sleep(33);
            }
        }

        h.call(&format!("ui.UIManager.useUiFbo={use_ui_fbo}"))?;
        debugln(h, "IngameState.exit 4")?;
        h.call("core.opengl.RenderThread.setWaitForRenderState(false)")?;
        h.call("core.SpriteRenderer.notifyRenderStateQueue")?;
        let time = h.current_time_millis();
        while h.flag("iso.WorldStreamer.isBusy") {
            h.sleep(1);
            if h.current_time_millis() - time > 6000 {
                debugln(h, "IngameState.exit 4A TIMEOUT")?;
                break;
            }
        }

        debugln(h, "IngameState.exit 5")?;
        calls(h, &EXIT_STOPS)?;
        h.call("iso.IsoPuddles.freeHMTextureBuffer")?;
        if h.flag("pathfind.nativeCode.PathfindNative.useNativeCode") {
            h.call("pathfind.nativeCode.PathfindNative.stop")?;
        } else {
            h.call("pathfind.PolygonalMap2.stop")?;
        }

        h.call("popman.animal.AnimalInstanceManager.stop")?;
        debugln(h, "IngameState.exit 6")?;
        for map in 0..h.chunk_maps() {
            let mut nx = 0;
            loop {
                let width = h.int("iso.IsoChunkMap.chunkGridWidth");
                if nx >= width * width {
                    break;
                }
                if let Some(chunk) = h.get_chunk(map, nx % width, nx / width) {
                    let mut refs = h.chunk_refs(chunk);
                    if let Some(at) = refs.iter().position(|&m| m == map as i32) {
                        refs.remove(at);
                        let empty = refs.is_empty();
                        drop(refs);
                        if empty {
                            h.call(&format!("iso.IsoChunk.removeFromWorld {chunk}"))?;
                            h.call(&format!("iso.IsoChunk.doReuseGridsquares {chunk}"))?;
                        }
                    }
                }
                nx += 1;
            }
        }

        h.call("core.skinnedmodel.ModelManager.Reset")?;
        h.call("characters.IsoPlayer.Reset")?;
        h.call("ZombieSpawnRecorder.quit")?;
        debugln(h, "IngameState.exit 7")?;
        h.call("characters.IsoPlayer.numPlayers=1")?;
        h.call("core.textures.MultiTextureFBO2.destroy")?;
        calls(h, &EXIT_WORLD)?;
        if h.flag("savefile.PlayerDB.isAvailable") {
            h.call("savefile.PlayerDB.close")?;
        }

        calls(h, &EXIT_DEFINITIONS)?;
        h.call("popman.animal.HutchManager.clear")?;
        if h.flag("GameWindow.loadedAsClient") {
            h.call("worldMap.network.WorldMapClient.Reset")?;
        }

        calls(h, &EXIT_DATA)?;
        debugln(h, "IngameState.exit 9")?;
        h.call("ZomboidFileSystem.Reset")?;
        h.call("network.WarManager.clear")?;
        if !h.flag("core.Core.soundDisabled") && !h.flag("network.GameServer.server") {
            h.call("fmod.javafmod.FMOD_System_Update")?;
        }

        if let Err(e) = h.call("ZomboidFileSystem.init") {
            h.log_exception(&e);
        }

        h.call("core.Core.optionModsEnabled=true")?;
        debugln(h, "IngameState.exit 10")?;
        h.call("ZomboidFileSystem.loadMods(default)")?;
        h.call("ZomboidFileSystem.loadModPackFiles")?;
        h.call("core.Languages.init")?;
        h.call("core.Translator.loadFiles")?;
        debugln(h, "IngameState.exit 11")?;
        calls(
            h,
            &[
                "characters.skills.CustomPerks.init",
                "characters.skills.CustomPerks.initLua",
                "sandbox.CustomSandboxOptions.init",
                "sandbox.CustomSandboxOptions.initInstance(_)",
                "scripting.objects.ModRegistries.init",
            ],
        )?;
        if let Err(e) = h.call("scripting.ScriptManager.Load") {
            h.log_exception(&e);
        }

        calls(
            h,
            &[
                "spriteModel.SpriteModelManager.init",
                "core.skinnedmodel.ModelManager.initAnimationMeshes(true)",
                "core.skinnedmodel.ModelManager.loadModAnimations",
                "core.skinnedmodel.population.ClothingDecals.init",
                "core.skinnedmodel.population.BeardStyles.init",
                "core.skinnedmodel.population.HairStyles.init",
                "core.skinnedmodel.population.OutfitManager.init",
                "core.skinnedmodel.population.VoiceStyles.init",
                "tileDepth.TileGeometryManager.init",
                "tileDepth.TileDepthTextureAssignmentManager.init",
                "tileDepth.TileDepthTextureManager.init",
                "seams.SeamManager.init",
                "seating.SeatingManager.init",
            ],
        )?;
        debugln(h, "IngameState.exit 12")?;
        if let Err(e) = calls(h, &["ui.TextManager.Init", "Lua.LuaManager.LoadDirBase"]) {
            h.log_exception(&e);
        }

        h.call("ZomboidGlobals.Load")?;
        debugln(h, "IngameState.exit 13")?;
        h.call("Lua.LuaEventManager.triggerEvent(OnGameBoot)")?;
        h.call("BaseSoundManager.resumeSoundAndMusic")?;
        for i in 0..4 {
            if h.has_player(i) {
                h.call(&format!("players[{i}].dirtyRecalcGridStack=true"))?;
            }
        }

        h.call("core.opengl.RenderThread.setWaitForRenderState(true)")?;
        debugln(h, "IngameState.exit 14")
    }

    /// zombie.gameStates.IngameState.UpdateStuff: one tick of the world's managers. Only `Meta`, `ScriptManager`,
    /// `SearchMode`, `RenderSettings` and `GameTime` can throw out of it.
    pub fn update_stuff(&mut self, h: &mut impl IngameHost) -> Result<(), String> {
        h.call("network.GameClient.ingame=true")?;
        self.save_delay += h.float("GameTime.getMultiplier");
        if self.save_delay / 60.0 > 30.0 {
            self.save_delay = 0.0;
        }

        let last = float_to_string(h.float("GameTime.getLastTimeOfDay"));
        h.call(&format!("GameTime.lastLastTimeOfDay={last}"))?;
        let now = float_to_string(h.float("GameTime.getTimeOfDay"));
        h.call(&format!("GameTime.setLastTimeOfDay({now})"))?;
        let asleep = !h.flag("network.GameServer.server")
            && h.flag("characters.IsoPlayer.getInstance")
            && h.flag("characters.IsoPlayer.allPlayersAsleep");
        let faded = asleep && f64::from(h.float("ui.UIManager.getFadeAlpha")) == 1.0;
        h.call(&format!("GameTime.update({faded})"))?;
        if self.paused {
            return Ok(());
        }

        h.call("scripting.ScriptManager.update")?;
        logged(h, |h| h.call("WorldSoundManager.update"));
        logged(h, |h| h.call("iso.objects.IsoFireManager.Update"));
        logged(h, |h| h.call("iso.objects.RainManager.Update"));
        h.call("meta.Meta.update")?;
        logged(h, |h| {
            h.call("VirtualZombieManager.update")?;
            h.call("MapCollisionData.updateMain")?;
            h.call("popman.ZombiePopulationManager.updateMain")?;
            h.call("pathfind.nativeCode.PathfindNative.checkUseNativeCode")?;
            if h.flag("pathfind.nativeCode.PathfindNative.useNativeCode") {
                h.call("pathfind.nativeCode.PathfindNative.updateMain")
            } else {
                h.call("pathfind.PolygonalMap2.updateMain")
            }
        });
        logged(h, |h| h.call("LootRespawn.update"));
        if h.flag("network.GameServer.server") {
            for update in SERVER_UPDATES {
                logged(h, |h| h.call(update));
            }
        }
        if h.flag("network.GameClient.client") {
            logged(h, |h| h.call("vehicleNetworkSound.client.Manager.update"));
        }
        if !h.flag("network.GameClient.client") && !h.flag("network.GameServer.server") {
            logged(h, |h| h.call("vehicles.VirtualVehicleManager.update"));
        }
        if !h.flag("network.GameServer.server") {
            logged(h, |h| {
                calls(
                    h,
                    &[
                        "inventory.ItemSoundManager.update",
                        "audio.LoopedRangedWeaponSounds.update",
                        "FliesSound.update",
                        "iso.sprite.CorpseFlies.update",
                        "worldMap.WorldMapVisited.update",
                    ],
                )
            });
        }

        h.call("iso.SearchMode.update")?;
        h.call("core.opengl.RenderSettings.update")
    }

    /// zombie.gameStates.IngameState.TickMusicDirector
    fn tick_music_director(&self, h: &mut impl IngameHost) -> Result<(), String> {
        if !self.paused && !h.flag("network.GameServer.server") {
            h.call("Lua.LuaManager.call(SadisticMusicDirectorTick)")?;
        }
        Ok(())
    }

    /// zombie.gameStates.IngameState.onTick
    fn on_tick(&self, h: &mut impl IngameHost) -> Result<(), String> {
        let ticks = double_to_string(self.number_ticks as f64);
        h.call(&format!(
            "Lua.LuaEventManager.triggerEvent(OnTick, {ticks})"
        ))
    }

    /// zombie.gameStates.IngameState.updateManagers
    fn update_managers(h: &mut impl IngameHost) -> Result<(), String> {
        calls(
            h,
            &[
                "core.TransactionManager.update",
                "core.ActionManager.update",
                "network.statistics.PingManager.update",
            ],
        )
    }

    /// zombie.gameStates.IngameState.update (updateInternal): saves and leaves when `Core.exiting`, handles a lost
    /// server, opens a debug editor, and otherwise ticks the world.
    pub fn update(&mut self, h: &mut impl IngameHost) -> Result<StateAction, String> {
        self.tick_count = self.tick_count.wrapping_add(1);
        if self.tick_count < 60 {
            let mut i = 0;
            while i < h.int("characters.IsoPlayer.numPlayers") {
                if h.has_player(i as usize) {
                    h.call(&format!("players[{i}].dirtyRecalcGridStackTime=20.0"))?;
                }
                i += 1;
            }
        }

        let ticks = double_to_string(self.number_ticks as f64);
        h.call(&format!(
            "Lua.LuaEventManager.triggerEvent(OnTickEvenPaused, {ticks})"
        ))?;
        h.call("DebugFileWatcher.update")?;
        h.call("core.skinnedmodel.advancedanimation.AdvancedAnimator.checkModifiedFiles")?;
        if h.flag("core.Core.exiting") {
            self.leave(h)?;
            return Ok(StateAction::Continue);
        }
        if h.flag("GameWindow.serverDisconnected") {
            return self.server_disconnected(h);
        }
        if h.flag("core.Core.debug") {
            if let Some(editor) = self.open_editor(h)? {
                self.redirect = Some(editor);
                return Ok(StateAction::Yield);
            }
        }

        match self.tick(h) {
            Ok(Some(action)) => return Ok(action),
            Ok(None) => {}
            Err(e) => {
                h.call("System.err.println(IngameState.update caught an exception.)")?;
                h.log_exception(&e);
            }
        }

        if !h.flag("network.GameServer.server") || h.flag("network.ServerGUI.isCreated") {
            h.call("core.skinnedmodel.ModelManager.update")?;
        }

        if h.flag("ui.FPSGraph.instance") {
            let now = h.current_time_millis();
            h.call(&format!("ui.FPSGraph.addUpdate({now})"))?;
            h.call("ui.FPSGraph.update")?;
        }

        if h.flag("network.GameClient.client") || h.flag("network.GameServer.server") {
            Self::update_managers(h)?;
        }

        Ok(StateAction::Remain)
    }

    /// The `Core.exiting` branch of zombie.gameStates.IngameState.updateInternal.
    fn leave(&mut self, h: &mut impl IngameHost) -> Result<(), String> {
        debugln(h, "IngameState Exiting...")?;
        debugln(h, "IngameState.updateInternal 1")?;
        h.call("core.Core.exiting=false")?;
        if h.flag("network.GameClient.client") {
            h.call("iso.WorldStreamer.stop")?;
            h.call("vehicleNetworkSound.client.Manager.stop")?;
            h.call("network.GameClient.doDisconnect(exiting)")?;
        }

        debugln(h, "IngameState.updateInternal 2")?;
        if h.flag("savefile.PlayerDB.isAllow") {
            h.call("savefile.PlayerDB.saveLocalPlayersForce")?;
            h.call("savefile.PlayerDB.canSavePlayers=false")?;
        }

        logged(h, |h| h.call("GameWindow.save(true)"));
        debugln(h, "IngameState.updateInternal 3")?;
        logged(h, |h| {
            h.call("Lua.LuaEventManager.triggerEvent(OnPostSave)")
        });
        if h.flag("savefile.ClientPlayerDB.isAllow") {
            h.call("savefile.ClientPlayerDB.close")?;
        }

        debugln(h, "IngameState Exiting done.")
    }

    /// The `GameWindow.serverDisconnected` branch of zombie.gameStates.IngameState.updateInternal.
    fn server_disconnected(&mut self, h: &mut impl IngameHost) -> Result<StateAction, String> {
        logged(h, |h| {
            if h.flag("GameWindow.isGameThread") && h.flag("network.GameClient.connection") {
                let ip = h.string("core.raknet.UdpConnection.getIP");
                let port = h.int("network.GameClient.port");
                let user = h.string("network.GameClient.username");
                h.call(&format!(
                    "savefile.SavefileThumbnail.createForMP({ip}, {port}, {user})"
                ))?;
            }
            Ok(())
        });
        h.call("ui.TutorialManager.stealControl=true")?;
        if !self.did_server_disconnect_state {
            self.did_server_disconnect_state = true;
            h.call("new gameStates.ServerDisconnectState")?;
            self.redirect = Some(IngameRedirect::ServerDisconnect);
            Ok(StateAction::Yield)
        } else {
            calls(
                h,
                &[
                    "network.GameClient.connection=null",
                    "network.GameClient.connected=false",
                    "network.GameClient.client=false",
                    "GameWindow.serverDisconnected=false",
                    "network.ConnectionManager.process",
                ],
            )?;
            Ok(StateAction::Continue)
        }
    }

    /// The debug editor keys of zombie.gameStates.IngameState.updateInternal (F2 60, F7 65, F8 66, F9 67; left Ctrl 29,
    /// left Shift 42), in the original's order.
    fn open_editor(&mut self, h: &mut impl IngameHost) -> Result<Option<IngameRedirect>, String> {
        fn pressed(h: &mut impl IngameHost, key: i32) -> bool {
            h.flag(&format!("input.GameKeyboard.isKeyPressed({key})"))
        }
        fn with(h: &mut impl IngameHost, key: i32, modifier: i32) -> bool {
            pressed(h, key) && h.flag(&format!("input.GameKeyboard.isKeyDown({modifier})"))
        }
        fn open(
            h: &mut impl IngameHost,
            name: &str,
            class: &str,
            editor: IngameRedirect,
        ) -> Result<Option<IngameRedirect>, String> {
            debugln(h, &format!("Activating {name}."))?;
            h.call(&format!("{class}.checkInstance"))?;
            Ok(Some(editor))
        }

        if self.show_global_object_debugger || with(h, 60, 29) {
            self.show_global_object_debugger = false;
            debugln(h, "Activating DebugGlobalObjectState.")?;
            h.call("new gameStates.DebugGlobalObjectState")?;
            return Ok(Some(IngameRedirect::DebugGlobalObject));
        }
        if self.show_chunk_debugger || pressed(h, 60) {
            self.show_chunk_debugger = false;
            let class = "gameStates.DebugChunkState";
            return open(h, "DebugChunkState", class, IngameRedirect::DebugChunk);
        }
        if self.show_animation_viewer || with(h, 65, 29) {
            self.show_animation_viewer = false;
            let class = "gameStates.AnimationViewerState";
            return open(
                h,
                "AnimationViewerState",
                class,
                IngameRedirect::AnimationViewer,
            );
        }
        if self.show_attachment_editor || with(h, 65, 42) {
            self.show_attachment_editor = false;
            let class = "gameStates.AttachmentEditorState";
            return open(
                h,
                "AttachmentEditorState",
                class,
                IngameRedirect::AttachmentEditor,
            );
        }
        if self.show_vehicle_editor.is_some() || pressed(h, 65) {
            debugln(h, "Activating EditVehicleState.")?;
            h.call("vehicles.EditVehicleState.checkInstance")?;
            if let Some(script) = self.show_vehicle_editor.take() {
                if !is_null_or_whitespace(Some(&script)) {
                    h.call(&format!("vehicles.EditVehicleState.setScript({script})"))?;
                }
            }
            return Ok(Some(IngameRedirect::EditVehicle));
        }
        if self.show_sprite_model_editor || with(h, 66, 29) {
            self.show_sprite_model_editor = false;
            let class = "gameStates.SpriteModelEditorState";
            return open(
                h,
                "SpriteModelEditorState",
                class,
                IngameRedirect::SpriteModelEditor,
            );
        }
        if self.show_tile_geometry_editor || with(h, 66, 42) {
            self.show_tile_geometry_editor = false;
            let class = "gameStates.TileGeometryState";
            return open(h, "TileGeometryState", class, IngameRedirect::TileGeometry);
        }
        if self.show_world_map_editor.is_some() || pressed(h, 66) {
            h.call("worldMap.editor.WorldMapEditorState.checkInstance")?;
            self.show_world_map_editor = None;
            return Ok(Some(IngameRedirect::WorldMapEditor));
        }
        if self.show_seam_editor || pressed(h, 67) {
            self.show_seam_editor = false;
            let class = "gameStates.SeamEditorState";
            return open(h, "SeamEditorState", class, IngameRedirect::SeamEditor);
        }
        Ok(None)
    }

    /// The outer `try` of zombie.gameStates.IngameState.updateInternal: `Some` returns from `update` at once (the world
    /// threw and was saved to `<name>_crash`).
    fn tick(&mut self, h: &mut impl IngameHost) -> Result<Option<StateAction>, String> {
        if !h.flag("network.GameServer.server") {
            if h.flag("characters.IsoPlayer.getInstance")
                && h.flag("characters.IsoPlayer.allPlayersDead")
            {
                h.call("ui.SpeedControls.SetCurrentGameSpeed(1)")?;
                h.call("iso.IsoCamera.update")?;
            }

            self.wait_mul = 1;
            if h.flag("ui.UIManager.getSpeedControls") {
                if h.int("ui.SpeedControls.getCurrentGameSpeed") == 2 {
                    self.wait_mul = 15;
                }
                if h.int("ui.SpeedControls.getCurrentGameSpeed") == 3 {
                    self.wait_mul = 30;
                }
            }
        }

        if h.flag("network.GameServer.server") {
            self.paused = h.flag("network.GameServer.Players.isEmpty")
                && h.flag("ServerOptions.pauseEmpty")
                && h.flag("popman.ZombiePopulationManager.readyToPause");
        }

        if !self.paused || h.flag("network.GameClient.client") {
            if let Err(e) = self.tick_world(h) {
                h.log_exception(&e);
                self.crash(h)?;
                return Ok(Some(StateAction::Continue));
            }
        }
        Ok(None)
    }

    /// The inner `try` of zombie.gameStates.IngameState.updateInternal.
    fn tick_world(&mut self, h: &mut impl IngameHost) -> Result<(), String> {
        if h.flag("iso.IsoCamera.getCameraCharacter") && h.flag("iso.IsoWorld.doChunkMapUpdate") {
            let mut n = 0;
            while n < h.int("characters.IsoPlayer.numPlayers") {
                let i = n as usize;
                if h.has_player(i)
                    && !h.flag(&format!("iso.IsoChunkMap.ignore[{i}]"))
                    && !h.flag("network.GameServer.server")
                {
                    h.set_camera_character(i);
                    h.set_player_instance(i);
                    h.call("iso.IsoChunkMap.ProcessChunkPos(_)")?;
                }
                n += 1;
            }
        }

        h.call("iso.IsoWorld.update")?;
        // the original's other thread is joined below; the port makes the call here
        let threaded = h.flag("DebugOptions.threadAmbient") && !h.flag("network.GameServer.server");
        if threaded {
            h.call("core.PZForkJoinPool.runAsync(ObjectAmbientEmitters.update)")?;
        }

        h.call("entity.GameEntityManager.Update")?;
        h.call("popman.animal.AnimalController.update")?;
        h.call("radio.ZomboidRadio.update")?;
        self.update_stuff(h)?;
        self.on_tick(h)?;
        logged(h, |h| h.call("audio.FMODAmbientWalls.update"));
        self.tick_music_director(h)?;
        if !threaded {
            h.call("audio.ObjectAmbientEmitters.update")?;
        }

        self.number_ticks = self.number_ticks.wrapping_add(1).max(0);
        Ok(())
    }

    /// The `catch` of zombie.gameStates.IngameState.updateInternal's world tick: the save is copied to `<name>_crash`
    /// and saved there.
    fn crash(&mut self, h: &mut impl IngameHost) -> Result<(), String> {
        if !h.flag("network.GameServer.server") {
            if h.flag("network.GameClient.client") {
                h.call("iso.WorldStreamer.stop")?;
            }

            let old = h.string("core.Core.gameSaveWorld");
            create_world(h, &format!("{old}_crash"))?;
            let new = h.string("core.Core.gameSaveWorld");
            copy_world(h, &old, &new)?;
            if h.flag("network.GameClient.client") && h.flag("savefile.PlayerDB.isAllow") {
                h.call("savefile.PlayerDB.saveLocalPlayersForce")?;
                h.call("savefile.PlayerDB.canSavePlayers=false")?;
            }

            logged(h, |h| h.call("GameWindow.save(true)"));
            if h.flag("network.GameClient.client") {
                logged(h, |h| {
                    h.call("Lua.LuaEventManager.triggerEvent(OnPostSave)")
                });
                if h.flag("savefile.ClientPlayerDB.isAllow") {
                    h.call("savefile.ClientPlayerDB.close")?;
                }
            }
        }

        if h.flag("network.GameClient.client") {
            h.call("network.GameClient.doDisconnect(crash)")?;
        }
        Ok(())
    }

    /// zombie.gameStates.IngameState.render (renderInternal): every player's world, then every player's text, then
    /// the UI.
    /// zombie.gameStates.IngameState.renderInternal
    pub fn render(&mut self, h: &mut impl IngameHost) -> Result<(), String> {
        let mut clear = true;
        let mut n = 0;
        while n < h.int("characters.IsoPlayer.numPlayers") {
            if h.has_player(n as usize) {
                h.set_player_instance(n as usize);
                h.set_camera_character(n as usize);
                h.start_frame(n, clear);
                h.call(&format!("iso.IsoCamera$FrameState.set({n})"))?;
                clear = false;
                h.call("iso.sprite.IsoSprite.globalOffsetX=-1.0")?;
                self.render_frame(h, n)?;
            } else if n == 0 {
                h.call("core.SpriteRenderer.prePopulating")?;
            }
            n += 1;
        }

        h.call("iso.fboRenderChunk.FBORenderObjectHighlight.clearHighlightOnceFlag")?;

        if h.flag("DebugOptions.offscreenBuffer.render") {
            h.call("core.Core.RenderOffScreenBuffer")?;
        }

        let mut n = 0;
        while n < h.int("characters.IsoPlayer.numPlayers") {
            if h.has_player(n as usize) {
                h.set_player_instance(n as usize);
                h.set_camera_character(n as usize);
                h.call(&format!("iso.IsoCamera$FrameState.set({n})"))?;
                h.call(&format!("core.Core.StartFrameText({n})"))?;
                self.render_frame_text(h, n)?;
            }
            n += 1;
        }

        h.call("ui.UIManager.resize")?;
        self.render_frame_ui(h)
    }

    /// zombie.gameStates.IngameState.renderframetext (renderFrameTextInternal): the UI that follows the world.
    /// zombie.gameStates.IngameState.renderFrameTextInternal
    pub fn render_frame_text(
        &mut self,
        h: &mut impl IngameHost,
        player: i32,
    ) -> Result<(), String> {
        h.call("IndieGL.disableAlphaTest")?;
        h.call("IndieGL.disableDepthTest")?;
        for ui in h.ui_elements() {
            if !ui.progress_bar
                && ui.visible
                && ui.follow_game_world
                && (ui.render_this_player_only == -1 || ui.render_this_player_only == player)
            {
                h.call(&format!("ui.UIElementInterface.render {}", ui.id))?;
            }
        }

        if h.flag(&format!("ui.UIManager.getProgressBar({player})"))
            && h.flag("ui.ActionProgressBar.isVisible")
        {
            h.call("ui.ActionProgressBar.render")?;
        }

        h.call("iso.WorldMarkers.render")?;
        h.call("iso.IsoMarkers.render")?;
        h.call(&format!("ui.TextDrawObject.RenderBatch({player})"))?;
        h.call(&format!("chat.ChatElement.RenderBatch({player})"))?;
        if h.flag("DebugOptions.character.debug.render.fmodRoomType") {
            h.call("audio.parameters.ParameterRoomTypeEx.renderRoomTones")?;
        }

        if h.flag("DebugOptions.zombieRenderThump") {
            h.call("characters.ThumpDamageRender.render")?;
        }

        // `catch (Exception var5) {}`
        let _ = h.call(&format!("core.Core.EndFrameText({player})"));
        Ok(())
    }

    /// zombie.gameStates.IngameState.renderframe (renderFrameInternal): one player's view of the world.
    /// zombie.gameStates.IngameState.renderFrameInternal
    pub fn render_frame(&mut self, h: &mut impl IngameHost, player: i32) -> Result<(), String> {
        if !h.flag("characters.IsoPlayer.getInstance") {
            h.set_player_instance(0);
            h.set_camera_character(0);
        }

        h.call(&format!(
            "core.opengl.RenderSettings.applyRenderSettings({player})"
        ))?;
        if h.flag(&format!("ui.UIManager.getProgressBar({player})")) {
            h.call(&format!("ui.ActionProgressBar.update({player})"))?;
        }

        h.call("IndieGL.disableAlphaTest")?;
        h.call("IndieGL.disableDepthTest")?;
        if h.flag("characters.IsoPlayer.getInstance") && !h.flag("characters.IsoPlayer.isAsleep")
            || h.float(&format!("ui.UIManager.getFadeAlpha({player})")) < 1.0
        {
            h.call(&format!(
                "core.skinnedmodel.model.ModelOutlines.startFrameMain({player})"
            ))?;
            h.call("iso.IsoWorld.render")?;
            h.call(&format!(
                "core.skinnedmodel.model.ModelOutlines.endFrameMain({player})"
            ))?;
            h.call(&format!(
                "core.opengl.RenderSettings.legacyPostRender({player})"
            ))?;
            h.call("Lua.LuaEventManager.triggerEvent(OnPostRender)")?;
        }

        h.call("debug.LineDrawer.clear")?;
        if h.flag("core.Core.debug")
            && h.flag("input.GameKeyboard.isKeyPressed(TOGGLE_ANIMATION_TEXT)")
        {
            let shown = h.flag("DebugOptions.animation.debug");
            h.call(&format!("DebugOptions.animation.debug={}", !shown))?;
        }

        // `catch (Exception var4) {}`
        let _ = h.call(&format!("core.Core.EndFrame({player})"));
        Ok(())
    }

    /// zombie.gameStates.IngameState.renderframeui (renderFrameUI): the screen UI, the FPS graph's key and the sleeping
    /// players' tick.
    /// zombie.gameStates.IngameState.renderFrameUI
    pub fn render_frame_ui(&mut self, h: &mut impl IngameHost) -> Result<(), String> {
        if h.start_frame_ui() {
            calls(
                h,
                &[
                    "ui.TextManager.DrawTextFromGameWorld",
                    "iso.sprite.SkyBox.draw",
                    "ui.UIManager.render",
                    "radio.ZomboidRadio.render",
                ],
            )?;
            if h.flag("core.Core.debug")
                && h.flag("characters.IsoPlayer.getInstance")
                && h.flag("characters.IsoPlayer.isGhostMode")
            {
                h.call("iso.IsoChunkMap.drawDebugChunkMap")?;
            }

            h.call("core.skinnedmodel.DeadBodyAtlas.renderUI")?;
            h.call("core.skinnedmodel.model.WorldItemAtlas.renderUI")?;
            if h.flag("input.GameKeyboard.isKeyDown(DISPLAY_FPS)") {
                if !self.fps_key_down {
                    self.fps_key_down = true;
                    if !h.flag("ui.FPSGraph.instance") {
                        h.call("new ui.FPSGraph")?;
                        h.call("ui.FPSGraph.instance=true")?;
                    }

                    let visible = h.flag("ui.FPSGraph.isVisible");
                    h.call(&format!("ui.FPSGraph.setVisible({})", !visible))?;
                }
            } else {
                self.fps_key_down = false;
            }

            if h.flag("ui.FPSGraph.instance") {
                h.call("ui.FPSGraph.render")?;
            }

            if !h.flag("network.GameServer.server") {
                let mut i = 0;
                while i < h.int("characters.IsoPlayer.numPlayers") {
                    let p = i as usize;
                    if h.has_player(p)
                        && !h.flag(&format!("players[{p}].isDead"))
                        && h.flag(&format!("players[{p}].isAsleep"))
                    {
                        let hours = if h.flag("network.GameClient.fastForward") {
                            h.float("GameTime.serverTimeOfDay")
                        } else {
                            h.float("GameTime.getTimeOfDay")
                        };
                        h.call(&format!(
                            "Lua.LuaEventManager.triggerEvent(OnSleepingTick, {}, {})",
                            double_to_string(f64::from(i)),
                            double_to_string(f64::from(hours))
                        ))?;
                    }
                    i += 1;
                }
            }

            h.call("modding.ActiveMods.renderUI")?;
            h.call("input.JoypadManager.renderUI")?;
        }

        if h.flag("core.Core.debug")
            && h.flag("DebugOptions.animation.animRenderPicker")
            && h.has_player(0)
        {
            h.call("core.skinnedmodel.advancedanimation.AdvancedAnimator.render")?;
        }

        h.call("core.Core.EndFrameUI")
    }

    /// zombie.gameStates.IngameState.renderDebugOverhead2: the zoomable overhead of the loaded squares, the meta cells
    /// and their buildings (rooms past zoom 0.8).
    #[allow(clippy::too_many_arguments)]
    pub fn render_debug_overhead2(
        &mut self,
        h: &mut impl IngameHost,
        draw_floor: i32,
        zoom: f32,
        off_x: i32,
        off_y: i32,
        x_pos: f32,
        y_pos: f32,
        draw_w: i32,
        draw_h: i32,
    ) -> Result<(), String> {
        self.debug_view = DebugView {
            draw_w: draw_w as f32,
            draw_h: draw_h as f32,
            x_pos,
            y_pos,
            off_x: off_x as f32,
            off_y: off_y as f32,
            zoom,
        };
        let view = self.debug_view;
        let min_x = h.int("iso.IsoChunkMap.getWorldXMinTiles");
        let min_y = h.int("iso.IsoChunkMap.getWorldYMinTiles");
        let (start_x, start_y) = (min_x as f32, min_y as f32);
        let width = h.int("iso.IsoCell.getWidthInTiles");
        let height = h.int("iso.IsoCell.getHeightInTiles");
        let area = [start_x, start_y, width as f32, width as f32];
        view.render_rect(h, area, [0.7, 0.7, 0.7, 1.0])?;

        for lx in 0..width {
            for ly in 0..height {
                let square = h.grid_square(lx + min_x, ly + min_y, draw_floor);
                let (x, y) = (lx as f32 + start_x, ly as f32 + start_y);
                let Some(square) = square else {
                    continue;
                };
                let has = |f| square.flags.contains(&f);
                let tile = [x, y, 1.0, 1.0];
                if has(IsoFlagType::solid) || has(IsoFlagType::solidtrans) {
                    view.render_rect(h, tile, [0.5, 0.5, 0.5, 1.0])?;
                } else if !has(IsoFlagType::exterior) {
                    view.render_rect(h, tile, [0.8, 0.8, 0.8, 1.0])?;
                }
                if square.types & (1u64 << IsoObjectType::tree.index()) != 0 {
                    view.render_rect(h, tile, [0.4, 0.8, 0.4, 1.0])?;
                }
                if has(IsoFlagType::collideN) {
                    view.render_rect(h, [x, y, 1.0, 0.2], [0.2, 0.2, 0.2, 1.0])?;
                }
                if has(IsoFlagType::collideW) {
                    view.render_rect(h, [x, y, 0.2, 1.0], [0.2, 0.2, 0.2, 1.0])?;
                }
            }
        }

        let grid_min_x = h.int("iso.IsoMetaGrid.minX");
        let grid_min_y = h.int("iso.IsoMetaGrid.minY");
        let grid_max_x = h.int("iso.IsoMetaGrid.maxX");
        let grid_max_y = h.int("iso.IsoMetaGrid.maxY");
        let cells_x = h.int("iso.IsoMetaGrid.getWidth");
        let cells_y = h.int("iso.IsoMetaGrid.getHeight");
        let squares = |cells: i32| cells.wrapping_mul(256) as f32;
        let area = [grid_min_x, grid_min_y, cells_x, cells_y].map(squares);
        view.render_rect(h, area, [1.0, 1.0, 1.0, 0.05])?;
        if zoom > 0.1 {
            let faint = [1.0, 1.0, 1.0, 0.15];
            for y in grid_min_y..=grid_max_y {
                let ends = [grid_min_x, y, grid_max_x + 1, y].map(squares);
                view.render_line(h, ends, faint)?;
            }
            for x in grid_min_x..=grid_max_x {
                let ends = [x, grid_min_y, x, grid_max_y + 1].map(squares);
                view.render_line(h, ends, faint)?;
            }
        }

        for cx in 0..cells_x {
            for cy in 0..cells_y {
                if !h.flag(&format!("iso.IsoMetaGrid.hasCell({cx}, {cy})")) {
                    continue;
                }
                let Some(buildings) = h.meta_cell(cx, cy) else {
                    let at = [grid_min_x + cx, grid_min_y + cy]
                        .map(|c| c.wrapping_mul(256).wrapping_add(1) as f32);
                    view.render_rect(h, [at[0], at[1], 254.0, 254.0], [0.2, 0.0, 0.0, 0.3])?;
                    continue;
                };
                for (building, rooms) in &buildings {
                    let colour = if building.alarmed {
                        [0.8, 0.8, 0.5, 0.3]
                    } else {
                        [0.5, 0.5, 0.8, 0.3]
                    };
                    if f64::from(zoom) <= 0.8 || zoom.is_nan() {
                        let rect = [building.x, building.y, building.get_w(), building.get_h()];
                        view.render_rect(h, rect.map(|v| v as f32), colour)?;
                        continue;
                    }
                    for room in rooms.iter().filter(|r| r.level == draw_floor) {
                        for rect in &room.rects {
                            let rect = [rect.x, rect.y, rect.w, rect.h];
                            view.render_rect(h, rect.map(|v| v as f32), colour)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// zombie.gameStates.IngameState.debugFullyStreamedIn: the chunks of the building at the square, green when all are
    /// loaded.
    pub fn debug_fully_streamed_in(
        &self,
        h: &mut impl IngameHost,
        square_x: i32,
        square_y: i32,
    ) -> Result<(), String> {
        let Some(building) = h.building_at(square_x, square_y) else {
            return Ok(());
        };
        let colour = if h.flag("iso.BuildingDef.isFullyStreamedIn") {
            [0.0, 1.0, 0.0, 0.5]
        } else {
            [1.0, 0.0, 0.0, 0.5]
        };
        for &[wx, wy] in building.overlapped_chunks.as_chunks::<2>().0 {
            let (x, y) = (i32::from(wx) * 8, i32::from(wy) * 8);
            let rect = [x as f32, y as f32, 8.0, 8.0];
            self.debug_view.render_rect(h, rect, colour)?;
        }
        Ok(())
    }

    /// zombie.gameStates.IngameState.onDisplayFocusGained
    pub fn on_display_focus_gained(&self, h: &mut impl IngameHost) -> Result<(), String> {
        h.call("debug.DebugType.debugln(Display focus gained.)")
    }

    /// zombie.gameStates.IngameState.onDisplayFocusLost
    pub fn on_display_focus_lost(&self, h: &mut impl IngameHost) -> Result<(), String> {
        h.call("debug.DebugType.debugln(Display focus lost.)")?;
        if !h.flag("core.Core.exiting")
            && !h.flag("network.GameClient.client")
            && !h.flag("network.GameServer.server")
            && h.flag("core.Core.getOptionPauseOnFocusloss")
            && h.flag("GameWindow.isIngameState")
            && h.flag("characters.IsoPlayer.hasInstance")
            && !h.flag("characters.IsoPlayer.allPlayersDead")
            && h.flag("ui.SpeedControls.isReallyVisible")
        {
            h.call("ui.SpeedControls.SetCurrentGameSpeed(0)")?;
        }
        Ok(())
    }

    /// zombie.gameStates.IngameState.yield
    pub fn yield_(&self, h: &mut impl IngameHost) -> Result<(), String> {
        h.call("BaseSoundManager.setMusicState(PauseMenu)")
    }

    /// zombie.gameStates.IngameState.redirectState: the state `update` set, once; otherwise the main menu.
    pub fn redirect_state(&mut self) -> IngameRedirect {
        self.redirect.take().unwrap_or(IngameRedirect::MainScreen)
    }

    /// zombie.gameStates.IngameState.reenter
    pub fn reenter(&self, h: &mut impl IngameHost) -> Result<(), String> {
        h.call("BaseSoundManager.setMusicState(InGame)")
    }
}
