//! zombie.gameStates.GameLoadingState: the world load between the menu (or the login queue) and the IngameState.
//! `enter` prepares the save and starts the loading thread, `update` releases the thread's two asset waits and answers
//! Continue once it is done and the player clicks, `exit` fades out and sets up the player's UI. Everything outside the
//! state's own fields is the host's `GameLoadingHost`. Java's statics (the state's and ScreenFader's) are fields here.
//! `render` draws the intro (a new game) or the walking figure and the quick tips (a saved one) through the same host.
//!
//! `run_loader` is the loading thread's `run` (`GameLoadingState$1`): its two asset waits are the host's
//! `wait_asset_lock`, which must let `update` run, on another thread or by calling it.
//!
//! Not ported: what the thread calls (the host's), making the IngameState (`redirect_state` answers which state to make; its port is `ingame_state`), the two
//! asset locks' monitors and InterruptedException, and the Lua thread's `debugOwnerThread` writes (the port has no
//! debug owner).
use std::path::{Path, PathBuf};

use crate::zombie::game_states::game_state_machine::StateAction;
use crate::zombie::game_states::terms_of_service_state::Frame;
use crate::zombie::ui::screen_fader::ScreenFader;

/// What GameLoadingState reads and calls outside its own fields. Each method is the Java member it names.
pub trait GameLoadingHost: Frame {
    // GameClient, ServerOptions
    /// GameClient.client
    fn client(&self) -> bool;
    /// GameClient.instance.connected
    fn connected(&self) -> bool;
    /// GameClient.instance.init()
    fn client_init(&mut self);
    /// GameClient.instance.id
    fn client_id(&self) -> i32;
    /// GameClient.instance.update()
    fn client_update(&mut self);
    /// GameClient.instance.sendLoginQueueDone
    fn send_login_queue_done(&mut self, millis: i64);
    /// GameClient.instance.Shutdown()
    fn client_shutdown(&mut self);
    /// GameClient.username
    fn username(&self) -> String;
    /// NetworkAIParams.Init()
    fn network_ai_params_init(&mut self);
    /// ServerOptions.getInstance().udpPort.getValue()
    fn udp_port(&self) -> i32;
    /// ServerOptions.instance.safehouseAllowTrepass.getValue()
    fn safehouse_allow_trepass(&self) -> bool;
    /// ServerBrowser.setSuppressLuaCallbacks
    fn set_suppress_lua_callbacks(&mut self, suppress: bool);
    /// SteamUtils.shutdown()
    fn steam_shutdown(&mut self);

    // GameWindow
    /// GameWindow.loadedAsClient =
    fn set_loaded_as_client(&mut self, loaded: bool);
    /// GameWindow.okToSaveOnExit =
    fn set_ok_to_save_on_exit(&mut self, ok: bool);
    /// GameWindow.serverDisconnected
    fn server_disconnected(&self) -> bool;
    fn set_server_disconnected(&mut self, disconnected: bool);
    /// GameWindow.DoLoadingText
    fn do_loading_text(&mut self, text: &str);
    /// GameWindow.fileSystem.hasWork()
    fn file_system_has_work(&self) -> bool;
    /// GameWindow.activatedJoyPad != null && it isAPressed()
    fn joypad_a_pressed(&self) -> bool;

    // Core
    /// Core.gameSaveWorld
    fn game_save_world(&self) -> String;
    fn set_game_save_world(&mut self, name: &str);
    /// Core.gameMode / Core.getInstance().getGameMode()
    fn game_mode(&self) -> String;
    /// Core.getInstance().setGameMode
    fn set_game_mode(&mut self, mode: &str);
    /// Core.tutorial
    fn tutorial(&self) -> bool;
    /// Core.debug
    fn debug(&self) -> bool;
    /// Core.getInstance().isNoSave()
    fn no_save(&self) -> bool;
    /// Core.getInstance().initFBOs()
    fn init_fbos(&mut self);
    /// Core.getInstance().initShaders()
    fn init_shaders(&mut self);
    /// Core.setInitialSize()
    fn set_initial_size(&mut self);
    /// GameServer.server
    fn server(&self) -> bool;

    // files
    /// ZomboidFileSystem.getCurrentSaveDir()
    fn current_save_dir(&self) -> String;
    /// ZomboidFileSystem.getFileInCurrentSave
    fn file_in_current_save(&self, name: &str) -> PathBuf;
    /// ZomboidFileSystem.getFileNameInCurrentSave
    fn file_name_in_current_save(&self, name: &str) -> String;
    /// ZomboidFileSystem.getCacheDir()
    fn cache_dir(&self) -> String;
    /// SavefileNaming.ensureSubdirectoriesExist
    fn ensure_subdirectories_exist(&mut self, dir: &str);
    /// IsoWorld.instance.getWorld()
    fn world(&self) -> String;
    /// LuaManager.GlobalObject.deleteSave
    fn delete_save(&mut self, name: &str);
    /// LuaManager.GlobalObject.createWorld
    fn create_world(&mut self, name: &str);

    // text
    /// Translator.getText
    fn get_text(&self, key: &str, args: &[i32]) -> String;
    /// `Translator.getUI().keySet()` in the Java map's iteration order
    fn ui_keys(&self) -> Vec<String>;
    /// TextManager.instance.MeasureStringX(UIFont.<font>, text)
    fn measure_string_x(&self, font: &str, text: &str) -> i32;

    // log
    /// DebugLog.log
    fn log(&mut self, message: &str);
    /// DebugType.DetailedInfo.println
    fn detailed_info(&mut self, message: &str);
    /// ExceptionLogger.logException
    fn log_exception(&mut self, error: &str);

    // world and assets
    /// WorldMapImages.Reset()
    fn world_map_images_reset(&mut self) -> Result<(), String>;
    /// WorldMapVisited.Reset()
    fn world_map_visited_reset(&mut self) -> Result<(), String>;
    /// LuaManager.releaseAllVideoTextures()
    fn release_all_video_textures(&mut self) -> Result<(), String>;
    /// ChunkMapFilenames.instance.clear()
    fn chunk_map_filenames_clear(&mut self);
    /// LuaManager.LoadDirBase
    fn load_dir_base(&mut self, dir: &str) -> Result<(), String>;
    /// LuaManager.finishChecksum()
    fn finish_checksum(&mut self) -> Result<(), String>;
    /// ScriptManager.instance.LoadedAfterLua()
    fn scripts_loaded_after_lua(&mut self);
    /// SkyBox.getInstance()
    fn sky_box_instance(&mut self);
    /// IsoPuddles.getInstance()
    fn iso_puddles_instance(&mut self);
    /// IsoWater.getInstance()
    fn iso_water_instance(&mut self);
    /// IsoChunkMap.CalcChunkWidth()
    fn calc_chunk_width(&mut self);
    /// IsoChunkMap.chunkGridWidth
    fn chunk_grid_width(&self) -> i32;
    /// LosUtil.init
    fn los_util_init(&mut self, width: i32, height: i32);
    /// WorldDictionary.setIsNewGame
    fn world_dictionary_set_is_new_game(&mut self, new_game: bool);
    /// OutfitManager.instance.isLoadingClothingItems()
    fn is_loading_clothing_items(&self) -> bool;
    /// OutfitManager.instance.debugOutfits()
    fn debug_outfits(&mut self);
    /// ModelManager.instance.isLoadingAnimations()
    fn is_loading_animations(&self) -> bool;
    /// exec() of every ScriptManager.instance.getAllRuntimeAnimationScripts()
    fn exec_runtime_animation_scripts(&mut self);
    /// WorldStreamer.instance.isBusy()
    fn world_streamer_busy(&self) -> bool;

    // input, sound, time, process
    /// Mouse.isButtonDown
    fn mouse_button_down(&self, button: i32) -> bool;
    /// GameKeyboard.isKeyDownRaw
    fn key_down_raw(&self, key: i32) -> bool;
    /// GameKeyboard.noEventsWhileLoading =
    fn set_no_events_while_loading(&mut self, no_events: bool);
    /// SoundManager.instance.Purge()
    fn sound_purge(&mut self);
    /// SoundManager.instance.setMusicState
    fn set_music_state(&mut self, state: &str);
    /// SoundManager.instance.stopMusic
    fn stop_music(&mut self, name: &str);
    /// SoundManager.instance.playUISound
    fn play_ui_sound(&mut self, name: &str);
    /// AmbientStreamManager.instance.init()
    fn ambient_stream_init(&mut self);
    /// System.currentTimeMillis()
    fn current_time_millis(&self) -> i64;
    /// Thread.sleep
    fn sleep(&mut self, millis: i64);
    /// System.exit (the real one does not return)
    fn system_exit(&mut self, code: i32);
    /// Starts the GameLoadingThread (`loader = new Thread(..); loader.start()`), which runs `run_loader`
    fn start_loader(&mut self);
    /// `loader = null`
    fn clear_loader(&mut self);

    // Lua and UI
    /// LuaEventManager.RunQueuedEvents()
    fn run_queued_events(&mut self);
    /// LuaEventManager.triggerEvent(name)
    fn trigger_event(&mut self, name: &str);
    /// `LuaEventManager.triggerEvent("OnCreatePlayer", 0, IsoPlayer.players[0])`
    fn trigger_on_create_player(&mut self);
    /// LuaEventManager.Reset()
    fn lua_event_reset(&mut self);
    /// LuaManager.call(function, "")
    fn lua_call(&mut self, function: &str);
    /// UIManager.suspend =
    fn set_ui_suspend(&mut self, suspend: bool);
    /// UIManager.useUiFbo
    fn use_ui_fbo(&self) -> bool;
    fn set_use_ui_fbo(&mut self, use_ui_fbo: bool);
    /// UIManager.UI.clear()
    fn ui_clear(&mut self);
    /// UIManager.init()
    fn ui_init(&mut self);
    /// UIManager.setFadeBeforeUI
    fn set_fade_before_ui(&mut self, player: i32, fade: bool);
    /// UIManager.FadeOut
    fn fade_out(&mut self, player: i32, seconds: f64);
    /// UIManager.setFadeTime
    fn set_fade_time(&mut self, player: i32, time: f64);
    /// UIManager.getSpeedControls().SetCurrentGameSpeed
    fn set_current_game_speed(&mut self, speed: i32);
    /// ScreenFader.render: the host draws `fader.render(spriteRenderer, screenW, screenH)`
    fn render_fader(&mut self, fader: &ScreenFader);

    // player
    /// `IsoPlayer.setInstance(null); IsoPlayer.players[0] = null`
    fn clear_player(&mut self);
    /// IsoCamera.SetCharacterToFollow(IsoPlayer.getInstance())
    fn camera_follow_player(&mut self);
    /// The square of the safehouse the player's current square is in, `(getX, getY)` of
    /// `SafeHouse.isSafeHouse(square, username, true)`
    fn safehouse_of_player(&self, username: &str) -> Option<(i32, i32)>;
    /// IsoPlayer.getInstance().setX
    fn set_player_x(&mut self, x: f32);
    /// IsoPlayer.getInstance().setY
    fn set_player_y(&mut self, y: f32);
    /// `getIndex()` of IsoPlayer.getInstance() when it is not null and isAsleep()
    fn asleep_player_index(&self) -> Option<i32>;

    // render
    /// Core.getInstance().getScreenWidth()
    fn screen_width(&self) -> i32;
    /// Core.getInstance().getScreenHeight()
    fn screen_height(&self) -> i32;
    /// GameTime.getMultiplierInMenu()
    fn multiplier_in_menu(&self) -> f32;
    /// GameTime.getTimeDeltaInMenu()
    fn time_delta_in_menu(&self) -> f32;
    /// GameTime.getThirtyFPSMultiplierInMenu()
    fn thirty_fps_multiplier_in_menu(&self) -> f32;
    /// TextManager.instance.getFontHeight(UIFont.<font>)
    fn font_height(&self, font: &str) -> i32;
    /// TextManager.instance.getFontFromEnum(UIFont.<font>).getLineHeight()
    fn line_height(&self, font: &str) -> i32;
    /// TextManager.instance.DrawString
    fn draw_string(&mut self, font: &str, x: f64, y: f64, text: &str, rgba: [f64; 4]);
    /// TextManager.instance.DrawStringCentre
    fn draw_string_centre(&mut self, font: &str, x: f64, y: f64, text: &str, rgba: [f64; 4]);
    /// `SpriteRenderer.instance.renderi(null, 0, 0, screenW, screenH, 0, 0, 0, 1, null)`
    fn render_black_screen(&mut self);
    /// SpriteRenderer.instance.render(null, x, y, w, h, r, g, b, a, null)
    fn render_rect(&mut self, rect: [f32; 4], rgba: [f32; 4]);
    /// `(getWidth(), getHeight())` of Texture.getSharedTexture(path), None when it is null
    fn shared_texture(&mut self, path: &str) -> Option<(i32, i32)>;
    /// SpriteRenderer.instance.renderi of that texture, white with this alpha
    fn render_texture(&mut self, path: &str, rect: [i32; 4], alpha: f32);
    /// `(getWidth(), getHeight())` of AnimatedTextures.getTexture(path), None while it is not isReady()
    fn animated_texture(&mut self, path: &str) -> Option<(i32, i32)>;
    /// That AnimatedTexture's render, white with this alpha
    fn render_animated_texture(&mut self, path: &str, rect: [i32; 4], alpha: f32);
    /// SandboxOptions.instance.lore.speed.getValue()
    fn zombie_speed(&self) -> i32;
    /// Rand.Next(n)
    fn rand_next(&mut self, n: i32) -> i32;
    /// Rand.NextBool(n)
    fn rand_next_bool(&mut self, n: i32) -> bool;
    /// GameWindow.kickReason
    fn kick_reason(&self) -> Option<String>;
    /// WorldConverter.convertingVersion
    fn converting_version(&self) -> i32;
    /// `GameClient.connection.getConnectionType() == UdpConnection.ConnectionType.Steam`
    fn steam_connection(&self) -> bool;
    /// `GameWindow.activatedJoyPad != null && !JoypadManager.instance.joypadList.isEmpty()`
    fn joypad_in_use(&self) -> bool;
    /// Core.getInstance().getOptionControllerButtonStyle()
    fn controller_button_style(&self) -> i32;
    /// ActiveMods.renderUI()
    fn active_mods_render_ui(&mut self);

    // the loading thread; an Err is what the Java call throws
    /// `assetLock<lock>.wait()`: returns after `update` has had a chance to clear the state's flag
    fn wait_asset_lock(&mut self, state: &mut GameLoadingState, lock: i32);
    /// Whether the GameLoadingThread, run on the caller's thread, gives the frame back at `assetLock2.wait()` instead of
    /// looping on `wait_asset_lock` (the window client: its asset loading, `file_system_has_work`, goes on between
    /// loading-screen frames while the thread waits, and `resume_loader` continues it once `update` cleared the flag).
    /// Scheduling only: the thread's steps and their order are the same.
    fn loader_parks_at_asset_lock2(&self) -> bool {
        false
    }
    /// ZomboidFileSystem.getGameModeCacheDir()
    fn game_mode_cache_dir(&self) -> String;
    /// BaseVehicle.LoadAllVehicleTextures()
    fn load_all_vehicle_textures(&mut self) -> Result<(), String>;
    /// GameClient.instance.GameLoadingRequestData()
    fn game_loading_request_data(&mut self) -> Result<(), String>;
    /// `TutorialManager.instance = new TutorialManager()`
    fn new_tutorial_manager(&mut self) -> Result<(), String>;
    /// GameTime.setInstance(new GameTime())
    fn new_game_time(&mut self) -> Result<(), String>;
    /// ClimateManager.setInstance(new ClimateManager())
    fn new_climate_manager(&mut self) -> Result<(), String>;
    /// IsoWorld.instance.getSpawnRegion()
    fn spawn_region(&mut self) -> String;
    /// `IsoWorld.instance = new IsoWorld(); IsoWorld.instance.setSpawnRegion(region)`
    fn new_iso_world(&mut self, spawn_region: &str) -> Result<(), String>;
    /// DebugOptions.testThreadCrash(0)
    fn test_thread_crash(&mut self) -> Result<(), String>;
    /// IsoWorld.instance.init()
    fn iso_world_init(&mut self) -> Result<(), String>;
    /// The next part of it, true once it returned: a host may give the frame back between two (`loader_in_world_init`),
    /// under the same terms as `loader_parks_at_asset_lock2`.
    fn iso_world_init_step(&mut self) -> Result<bool, String> {
        self.iso_world_init().map(|()| true)
    }
    /// GameLoadingState.gameLoadingString as `IsoWorld.init` left it, for a host that keeps it (None: unchanged)
    fn take_game_loading_string(&mut self) -> Option<String> {
        None
    }
    /// DebugType.General.println
    fn debug_general(&mut self, message: &str);
    /// SGlobalObjects.initSystems()
    fn server_global_objects_init(&mut self) -> Result<(), String>;
    /// CGlobalObjects.initSystems()
    fn client_global_objects_init(&mut self) -> Result<(), String>;
    /// IsoObjectPicker.Instance.Init()
    fn object_picker_init(&mut self) -> Result<(), String>;
    /// `TutorialManager.instance.init(); TutorialManager.instance.CreateQuests()`
    fn tutorial_init(&mut self) -> Result<(), String>;
    /// IsoWorld.savedWorldVersion
    fn saved_world_version(&self) -> i32;
    /// GameWindow.save(true)
    fn save_game(&mut self) -> Result<(), String>;
    /// ChatUtility.InitAllowedChatIcons()
    fn init_allowed_chat_icons(&mut self) -> Result<(), String>;
    /// ChatManager.getInstance().init(true, IsoPlayer.getInstance())
    fn chat_manager_init(&mut self) -> Result<(), String>;
    /// Bullet.startLoadingPhysicsMeshes()
    fn start_loading_physics_meshes(&mut self) -> Result<(), String>;
    /// Texture.getSharedTexture(path) or (path, flags)
    fn load_texture(&mut self, path: &str, flags: Option<i32>) -> Result<(), String>;
    /// FBORenderChunkManager.instance.gameLoaded()
    fn fbo_game_loaded(&mut self) -> Result<(), String>;
    /// Bullet.initPhysicsMeshes()
    fn init_physics_meshes(&mut self) -> Result<(), String>;
    /// RBTableStoryBase.initStories()
    fn init_table_stories(&mut self) -> Result<(), String>;
    /// IsoPlayer.visitAllPlayers(ECSEntity::onGameLoadingStateEnter)
    fn visit_players_on_game_loading(&mut self) -> Result<(), String>;

    // mods and sandbox
    /// ActiveMods.getById("currentGame").checkMissingMods()
    fn check_missing_mods(&mut self);
    /// ActiveMods.getById("currentGame").checkMissingMaps()
    fn check_missing_maps(&mut self);
    /// ActiveMods.setLoadedMods(ActiveMods.getById("currentGame"))
    fn set_loaded_mods(&mut self);
    /// `new ActiveModsFile().write(path, ActiveMods.getById("currentGame"))`
    fn write_mods_file(&mut self, path: &str);
    /// `(getShortName(), asConfigOption().getValueAsString())` of every SandboxOptions option, by index
    fn sandbox_options(&self) -> Vec<(String, String)>;
}

/// The state redirectState makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameLoadingRedirect {
    /// `new IngameState()`
    Ingame,
}

/// zombie.gameStates.GameLoadingState's fields, statics included.
#[derive(Clone, Debug)]
pub struct GameLoadingState {
    pub new_game: bool,
    pub start_time: i64,
    pub world_version_error: bool,
    pub unexpected_error: bool,
    pub game_loading_string: String,
    pub player_wrong_ip: bool,
    pub showed_ui: bool,
    pub showed_click_to_skip: bool,
    pub player_created: bool,
    pub done: bool,
    pub converting_world: bool,
    pub converting_file_count: i32,
    pub converting_file_max: i32,
    pub wait_for_asset_loading_to_finish1: bool,
    pub wait_for_asset_loading_to_finish2: bool,
    /// The GameLoadingThread is waiting at `assetLock2` with the frame given back (`loader_parks_at_asset_lock2`)
    pub loader_parked: bool,
    /// The GameLoadingThread is inside IsoWorld.init with the frame given back (`iso_world_init_step`)
    pub loader_in_world_init: bool,
    pub time: f32,
    pub force_done: bool,
    /// the multiplayer port warning
    pub text: Option<String>,
    pub width: f32,
    pub screen_fader: ScreenFader,
    pub progress_fade_start_ms: i64,
    pub stage: i32,
    pub click_to_skip_alpha: f32,
    pub click_to_skip_fade_in: bool,
    pub quick_tips_list: Vec<String>,
    pub quick_tips_list_joke: Vec<String>,
    pub quick_tips_timer: f32,
    pub quick_tips_text: Option<String>,
    pub loading_dot_tick: f32,
    pub loading_dot: &'static str,
}

/// The intro text's alpha between `start` and `end`: one second up from `start`, full until `full_end`, two seconds
/// down.
fn intro_alpha(pos: f32, start: f32, full_end: f32, end: f32) -> f32 {
    let mut del = 0.0;
    if pos > start && pos < start + 1.0 {
        del = (pos - start) / 1.0;
    }
    if pos >= start + 1.0 && pos <= full_end {
        del = 1.0;
    }
    if pos > full_end && pos < end {
        del = 1.0 - (pos - full_end) / 2.0;
    }
    del
}

impl Default for GameLoadingState {
    fn default() -> Self {
        GameLoadingState {
            new_game: true,
            start_time: 0,
            world_version_error: false,
            unexpected_error: false,
            game_loading_string: String::new(),
            player_wrong_ip: false,
            showed_ui: false,
            showed_click_to_skip: false,
            player_created: false,
            done: false,
            converting_world: false,
            converting_file_count: -1,
            converting_file_max: -1,
            wait_for_asset_loading_to_finish1: false,
            wait_for_asset_loading_to_finish2: false,
            loader_parked: false,
            loader_in_world_init: false,
            time: 0.0,
            force_done: false,
            text: None,
            width: 0.0,
            screen_fader: ScreenFader::default(),
            progress_fade_start_ms: 0,
            stage: 0,
            click_to_skip_alpha: 1.0,
            click_to_skip_fade_in: false,
            quick_tips_list: Vec::new(),
            quick_tips_list_joke: Vec::new(),
            quick_tips_timer: 720.0,
            quick_tips_text: None,
            loading_dot_tick: 0.0,
            loading_dot: "",
        }
    }
}

impl GameLoadingState {
    /// zombie.gameStates.GameLoadingState.enter
    pub fn enter(&mut self, h: &mut impl GameLoadingHost) {
        self.load_quick_tip_list(h);
        if let Err(e) = h
            .world_map_images_reset()
            .and_then(|()| h.world_map_visited_reset())
            .and_then(|()| h.release_all_video_textures())
        {
            h.log_exception(&e);
        }
        if h.client() {
            let text = h.get_text("UI_DirectConnectionPortWarning", &[h.udp_port()]);
            self.width = (h.measure_string_x("NewMedium", &text) + 8) as f32;
            self.text = Some(text);
        }
        h.set_loaded_as_client(h.client());
        h.set_ok_to_save_on_exit(false);
        self.showed_ui = false;
        h.chunk_map_filenames_clear();
        h.detailed_info(&format!("Savefile name is \"{}\"", h.game_save_world()));
        self.game_loading_string.clear();
        if let Err(e) = h.load_dir_base("server").and_then(|()| h.finish_checksum()) {
            h.log_exception(&e);
        }
        h.scripts_loaded_after_lua();
        h.init_fbos();
        h.init_shaders();
        h.sky_box_instance();
        h.iso_puddles_instance();
        h.iso_water_instance();
        h.set_server_disconnected(false);
        if h.client() && !h.connected() {
            h.client_init();
            h.set_game_mode("Multiplayer");
            while h.client_id() == -1 {
                h.run_queued_events();
                h.sleep(10);
                h.client_update();
            }
            let name = format!("clienttest{}", h.client_id() & 255);
            h.set_game_save_world(&name);
            h.delete_save(&name);
            h.create_world(&name);
        }
        if h.game_save_world().is_empty() {
            h.log("No savefile directory was specified.  It's a bug.");
            h.do_loading_text(
                "No savefile directory was specified.  The game will now close.  Sorry!",
            );
            h.sleep(4000);
            h.system_exit(-1);
        }
        let dir = h.current_save_dir();
        if !Path::new(&dir).exists() && !h.no_save() {
            h.log("The savefile directory doesn't exist.  It's a bug.");
            h.do_loading_text(
                "The savefile directory doesn't exist.  The game will now close.  Sorry!",
            );
            h.sleep(4000);
            h.system_exit(-1);
        }
        if !h.no_save() {
            let dir = h.current_save_dir();
            h.ensure_subdirectories_exist(&dir);
        }
        if !h.client() && !h.server() && !h.tutorial() && h.game_mode() != "Multiplayer" {
            let path = format!(
                "{}{}latestSave.ini",
                h.cache_dir(),
                std::path::MAIN_SEPARATOR
            );
            let text = format!("{}\r\n{}\r\n", h.world(), h.game_mode());
            if let Err(e) = std::fs::write(&path, text) {
                h.log_exception(&e.to_string());
            }
        }
        self.done = false;
        self.force_done = false;
        h.calc_chunk_width();
        h.set_initial_size();
        let width = h.chunk_grid_width() * 8;
        h.los_util_init(width, width);
        self.time = 0.0;
        self.stage = 0;
        self.click_to_skip_alpha = 1.0;
        self.click_to_skip_fade_in = false;
        self.start_time = h.current_time_millis();
        h.sound_purge();
        h.set_music_state("Loading");
        h.trigger_event("OnPreMapLoad");
        self.new_game = true;
        self.world_version_error = false;
        self.unexpected_error = false;
        self.player_created = false;
        self.converting_world = false;
        self.converting_file_count = 0;
        self.converting_file_max = -1;
        if h.file_in_current_save("map_ver.bin").exists() {
            self.new_game = false;
        }
        if h.client() {
            self.new_game = false;
        }
        if !self.new_game {
            self.stage = -1;
            self.screen_fader.start_fade_from_black();
            self.progress_fade_start_ms = 0;
        }
        h.world_dictionary_set_is_new_game(self.new_game);
        h.set_no_events_while_loading(true);
        h.set_suppress_lua_callbacks(true);
        h.set_ui_suspend(true);
        h.start_loader();
    }

    /// zombie.gameStates.GameLoadingState.loadQuickTipList
    fn load_quick_tip_list(&mut self, h: &impl GameLoadingHost) {
        self.quick_tips_list.clear();
        self.quick_tips_list_joke.clear();
        for key in h.ui_keys() {
            if key.starts_with("UI_quick_tip_joke") {
                self.quick_tips_list_joke.push(key);
            } else if key.starts_with("UI_quick_tip") {
                self.quick_tips_list.push(key);
            }
        }
    }

    /// zombie.gameStates.GameLoadingState.SendDone
    pub fn send_done(&mut self, h: &mut impl GameLoadingHost) {
        let seconds = (h.current_time_millis() - self.start_time + 999) / 1000;
        h.log(&format!("game loading took {seconds} seconds"));
        if !h.client() {
            self.done(h);
        } else {
            let millis = h.current_time_millis() - self.start_time;
            h.send_login_queue_done(millis);
        }
    }

    /// zombie.gameStates.GameLoadingState.Done
    pub fn done(&mut self, h: &mut impl GameLoadingHost) {
        self.done = true;
        h.set_no_events_while_loading(false);
    }

    /// zombie.gameStates.GameLoadingState.redirectState
    pub fn redirect_state(&self) -> GameLoadingRedirect {
        GameLoadingRedirect::Ingame
    }

    /// zombie.gameStates.GameLoadingState.exit
    pub fn exit(&mut self, h: &mut impl GameLoadingHost) {
        let use_ui_fbo = h.use_ui_fbo();
        h.set_use_ui_fbo(false);
        self.screen_fader.start_fade_to_black();
        while self.screen_fader.is_fading() {
            // zombie.ui.ScreenFader.preRender and postRender
            h.start_frame();
            h.end_frame();
            h.start_frame_ui();
            self.screen_fader.update(h.current_time_millis());
            h.render_fader(&self.screen_fader);
            h.end_frame_ui();
            if self.screen_fader.is_fading() {
                h.sleep(33);
            }
        }
        h.set_use_ui_fbo(use_ui_fbo);
        h.set_suppress_lua_callbacks(false);
        if h.client() {
            h.network_ai_params_init();
        }
        h.ui_init();
        h.trigger_on_create_player();
        h.clear_loader();
        self.done = false;
        self.stage = 0;
        h.camera_follow_player();
        if h.client() && !h.safehouse_allow_trepass() {
            let username = h.username();
            if let Some((x, y)) = h.safehouse_of_player(&username) {
                h.set_player_x(x as f32 - 1.0);
                h.set_player_y(y as f32 - 1.0);
            }
        }
        h.stop_music("");
        h.ambient_stream_init();
        if let Some(player) = h.asleep_player_index() {
            h.set_fade_before_ui(player, true);
            h.fade_out(player, 2.0);
            h.set_fade_time(player, 0.0);
            h.set_current_game_speed(3);
        }
        if !h.client() {
            h.check_missing_mods();
            h.check_missing_maps();
            h.set_loaded_mods();
            let path = h.file_name_in_current_save("mods.txt");
            h.write_mods_file(&path);
        }
        h.log(&format!("Game Mode: {}", h.game_mode()));
        h.log("Sandbox Options:");
        for (name, value) in h.sandbox_options() {
            h.log(&format!("{name} {value}"));
        }
        h.set_ok_to_save_on_exit(true);
    }

    /// zombie.gameStates.GameLoadingState.update
    pub fn update(&mut self, h: &mut impl GameLoadingHost) -> StateAction {
        if self.wait_for_asset_loading_to_finish1 && !h.is_loading_clothing_items() {
            if h.debug() {
                h.debug_outfits();
            }
            self.wait_for_asset_loading_to_finish1 = false;
        }
        if self.wait_for_asset_loading_to_finish2
            && !h.is_loading_animations()
            && !h.file_system_has_work()
        {
            self.wait_for_asset_loading_to_finish2 = false;
            h.exec_runtime_animation_scripts();
        }
        if !self.unexpected_error && !h.server_disconnected() && !self.player_wrong_ip {
            if !self.done
                || h.world_streamer_busy()
                || h.is_loading_animations()
                || !self.showed_click_to_skip
            {
                return StateAction::Remain;
            }
            if h.mouse_button_down(0) {
                self.force_done = true;
            }
            if h.joypad_a_pressed() {
                self.force_done = true;
            }
            if self.force_done {
                h.play_ui_sound("UIClickToStart");
                self.force_done = false;
                return StateAction::Continue;
            }
            return StateAction::Remain;
        }
        if !self.showed_ui {
            self.showed_ui = true;
            h.clear_player();
            h.ui_clear();
            h.lua_event_reset();
            h.lua_call("ISGameLoadingUI_OnGameLoadingUI");
            h.set_ui_suspend(false);
        }
        if h.key_down_raw(1) {
            h.client_shutdown();
            h.steam_shutdown();
            h.system_exit(1);
        }
        StateAction::Remain
    }

    /// zombie.gameStates.GameLoadingState.render
    pub fn render(&mut self, h: &mut impl GameLoadingHost) -> Result<(), String> {
        let font_height_small = h.font_height("NewSmall") as f32;
        h.font_height("NewMedium"); // read and unused in the original too
        self.loading_dot_tick += h.multiplier_in_menu();
        if self.loading_dot_tick > 20.0 {
            self.loading_dot = ".";
        }
        if self.loading_dot_tick > 40.0 {
            self.loading_dot = "..";
        }
        if self.loading_dot_tick > 60.0 {
            self.loading_dot = "...";
        }
        if self.loading_dot_tick > 80.0 {
            self.loading_dot = "";
            self.loading_dot_tick = 0.0;
        }
        self.time += h.time_delta_in_menu();
        // the three intro texts: (start, end of full, end)
        let mut alphas = [0.0f32; 3];
        for (i, (start, full_end, end)) in [(0.0, 5.0, 7.0), (7.0, 13.0, 15.0), (15.0, 31.0, 33.0)]
            .into_iter()
            .enumerate()
        {
            if self.stage == i as i32 {
                alphas[i] = intro_alpha(self.time, start, full_end, end);
                if self.time >= end {
                    self.stage += 1;
                }
            }
        }
        h.start_frame();
        h.end_frame();
        let use_ui_fbo = h.use_ui_fbo();
        h.set_use_ui_fbo(false);
        h.start_frame_ui();
        h.render_black_screen();
        if self.stage == -1 {
            self.render_progress_indicator(h);
            self.screen_fader.update(h.current_time_millis());
            h.render_fader(&self.screen_fader);
        }
        if self.unexpected_error {
            let medium = h.line_height("Medium");
            let small = h.line_height("Small");
            let dy = medium + 8 + small + 2 + small;
            let cx = f64::from(h.screen_width() / 2);
            let top = h.screen_height() / 2 - dy / 2;
            let text = h.get_text("UI_GameLoad_UnexpectedError1", &[]);
            h.draw_string_centre("Medium", cx, f64::from(top), &text, [0.8, 0.1, 0.1, 1.0]);
            let text = h.get_text("UI_GameLoad_UnexpectedError2", &[]);
            h.draw_string_centre("Small", cx, f64::from(top + medium + 8), &text, [1.0; 4]);
            let console = format!("{}{}console.txt", h.cache_dir(), std::path::MAIN_SEPARATOR);
            h.draw_string_centre(
                "Small",
                cx,
                f64::from(top + medium + 8 + small + 2),
                &console,
                [1.0; 4],
            );
            h.ui_render()?;
            h.end_frame_ui();
            return Ok(());
        }
        if h.server_disconnected() {
            let cx = f64::from(h.screen_width() / 2);
            let cy = h.screen_height() / 2;
            let medium = h.line_height("Medium");
            let top = cy - (medium + 2 + medium) / 2;
            let reason = match h.kick_reason() {
                Some(reason) => reason,
                None => h.get_text("UI_OnConnectFailed_ConnectionLost", &[]),
            };
            h.draw_string_centre("Medium", cx, f64::from(top), &reason, [0.8, 0.1, 0.1, 1.0]);
            h.ui_render()?;
            h.end_frame_ui();
            return Ok(());
        }
        const RED: [f64; 4] = [0.8, 0.1, 0.1, 1.0];
        const GREY: [f64; 4] = [0.5, 0.5, 0.5, 1.0];
        if self.world_version_error {
            let key = match h.converting_version() {
                0 => Some("UI_CorruptedWorldVersion"),
                v if v < 1 => Some("UI_ConvertWorldFailure"),
                _ => None,
            };
            if let Some(key) = key {
                let (x, y) = (h.screen_width() / 2, h.screen_height() - 100);
                let text = h.get_text(key, &[]);
                h.draw_string_centre("Small", f64::from(x), f64::from(y), &text, RED);
            }
        } else if self.converting_world {
            let (x, y) = (h.screen_width() / 2, h.screen_height() - 100);
            let text = h.get_text("UI_ConvertWorld", &[]);
            h.draw_string_centre("Small", f64::from(x), f64::from(y), &text, GREY);
            if self.converting_file_max != -1 {
                let y = h.screen_height() - 100 + h.line_height("Small") + 8;
                let text = format!(
                    "{} / {}",
                    self.converting_file_count, self.converting_file_max
                );
                h.draw_string_centre("Small", f64::from(x), f64::from(y), &text, GREY);
            }
        }
        if self.player_wrong_ip {
            let cx = f64::from(h.screen_width() / 2);
            let cy = h.screen_height() / 2;
            let medium = h.line_height("Medium");
            let top = cy - (medium + 2 + medium) / 2;
            h.draw_string_centre("Medium", cx, f64::from(top), &self.game_loading_string, RED);
            h.ui_render()?;
            h.end_frame_ui();
            return Ok(());
        }
        if h.client() {
            let x = f64::from(h.screen_width() / 2);
            let y = (h.screen_height() - 40) as f32 - font_height_small - 5.0;
            h.draw_string_centre("Small", x, f64::from(y), &self.game_loading_string, GREY);
            if h.steam_connection() {
                let y = (h.screen_height() - 40) as f32 - font_height_small * 2.0 - 5.0;
                let bar = [
                    (h.screen_width() as f32 - self.width) / 2.0,
                    y,
                    self.width,
                    18.0,
                ];
                h.render_rect(bar, [1.0, 0.4, 0.35, 0.8]);
                // enter made the text: a state that renders as a client has it
                let text = self.text.clone().unwrap_or_default();
                h.draw_string_centre("Medium", x, f64::from(y), &text, [0.1, 0.1, 0.1, 1.0]);
            }
        } else if !self.player_created && self.new_game {
            let x = h.screen_width() / 2;
            let y = (h.screen_height() - 40) as f32 - font_height_small - 5.0;
            let loading = h.get_text("UI_Loading", &[]).replace('.', "");
            h.draw_string_centre("NewSmall", f64::from(x), f64::from(y), &loading, GREY);
            let x = x + h.measure_string_x("Small", &loading) / 2 + 1;
            h.draw_string(
                "NewSmall",
                f64::from(x),
                f64::from(y),
                self.loading_dot,
                GREY,
            );
        }
        self.do_quick_tips(h);
        for (i, key) in ["UI_Intro1", "UI_Intro2", "UI_Intro3"]
            .into_iter()
            .enumerate()
        {
            if self.stage == i as i32 {
                let x = h.screen_width() / 2;
                let y = h.screen_height() / 2 - h.line_height("Intro") / 2;
                let text = h.get_text(key, &[]);
                let rgba = [1.0, 1.0, 1.0, f64::from(alphas[i])];
                h.draw_string_centre("Intro", f64::from(x), f64::from(y), &text, rgba);
            }
        }
        if h.debug() {
            self.showed_click_to_skip = true;
        }
        if self.done
            && self.player_created
            && (!self.new_game || self.time >= 33.0 || h.game_mode() == "Tutorial")
        {
            self.render_click_to_skip(h, font_height_small);
        }
        h.active_mods_render_ui();
        h.end_frame_ui();
        h.set_use_ui_fbo(use_ui_fbo);
        Ok(())
    }

    /// zombie.gameStates.GameLoadingState.render: the blinking "click to skip" (or the pad's A) once the world is in
    fn render_click_to_skip(&mut self, h: &mut impl GameLoadingHost, font_height_small: f32) {
        if self.click_to_skip_fade_in {
            self.click_to_skip_alpha += h.thirty_fps_multiplier_in_menu() / 30.0;
            if self.click_to_skip_alpha > 1.0 {
                self.click_to_skip_alpha = 1.0;
                self.click_to_skip_fade_in = false;
            }
        } else {
            self.showed_click_to_skip = true;
            self.click_to_skip_alpha -= h.thirty_fps_multiplier_in_menu() / 30.0;
            if self.click_to_skip_alpha < 0.25 {
                self.click_to_skip_fade_in = true;
            }
        }
        let baseline = h.screen_height();
        let alpha = self.click_to_skip_alpha;
        let rgba = [1.0, 1.0, 1.0, f64::from(alpha)];
        let y = f64::from((baseline - 40) as f32 - font_height_small - 5.0);
        if h.joypad_in_use() {
            let style = if h.controller_button_style() == 1 {
                "XBOX"
            } else {
                "PS4"
            };
            let path = format!("media/ui/controller/{style}_A.png");
            if let Some((w, height)) = h.shared_texture(&path) {
                let font = h.line_height("Small");
                let text = h.get_text("UI_PressAToStart", &[]);
                let x = h.screen_width() / 2 - h.measure_string_x("Small", &text) / 2 - 8 - w;
                let top = baseline - 60 + font / 2 - height / 2;
                h.render_texture(&path, [x, top, w, height], alpha);
            }
            let x = f64::from(h.screen_width() / 2);
            let text = h.get_text("UI_PressAToStart", &[]);
            h.draw_string_centre("Small", x, y, &text, rgba);
        } else {
            let x = f64::from(h.screen_width() / 2);
            let text = h.get_text("UI_ClickToSkip", &[]);
            h.draw_string_centre("NewLarge", x, y, &text, rgba);
        }
    }

    /// zombie.gameStates.GameLoadingState.doQuickTips
    fn do_quick_tips(&mut self, h: &mut impl GameLoadingHost) {
        if self.new_game {
            return;
        }
        if self.quick_tips_timer > 720.0 {
            self.quick_tips_text = self.get_new_quick_tip(h);
            self.quick_tips_timer = 0.0;
        }
        self.quick_tips_timer += h.multiplier_in_menu();
        if let Some(text) = self.quick_tips_text.as_deref().filter(|t| !t.is_empty()) {
            let x = f64::from(h.screen_width()) / 2.0;
            let y = f64::from(h.screen_height() - 40);
            h.draw_string_centre("NewMedium", x, y, text, [0.5, 0.5, 0.5, 1.0]);
        }
    }

    /// zombie.gameStates.GameLoadingState.getNewQuickTip
    fn get_new_quick_tip(&self, h: &mut impl GameLoadingHost) -> Option<String> {
        if self.quick_tips_list.is_empty() || self.quick_tips_list_joke.is_empty() {
            return None;
        }
        let mut tip =
            &self.quick_tips_list[h.rand_next(self.quick_tips_list.len() as i32) as usize];
        if h.rand_next_bool(13) {
            let n = self.quick_tips_list_joke.len() as i32;
            tip = &self.quick_tips_list_joke[h.rand_next(n) as usize];
        }
        Some(h.get_text(tip, &[]))
    }

    /// zombie.gameStates.GameLoadingState.renderProgressIndicator
    fn render_progress_indicator(&mut self, h: &mut impl GameLoadingHost) {
        if self.unexpected_error {
            return;
        }
        let path = if self.converting_world {
            "media/ui/Progress/MaleDoor.png"
        } else if h.zombie_speed() == 1 {
            "media/ui/Progress/MaleSprint06.png"
        } else {
            "media/ui/Progress/MaleWalk2.png"
        };
        let Some((w, tex_height)) = h.animated_texture(path) else {
            return;
        };
        let height = (tex_height as f32 * (196.0 / w as f32)) as i32;
        let mut alpha = 0.66f32;
        if self.done && self.showed_click_to_skip {
            if self.progress_fade_start_ms == 0 {
                self.progress_fade_start_ms = h.current_time_millis();
            }
            let dt = (h.current_time_millis() - self.progress_fade_start_ms).clamp(0, 200);
            alpha *= 1.0 - dt as f32 / 200.0;
            if alpha == 0.0 {
                return;
            }
        }
        let converting = self.converting_world;
        let text_y = h.screen_height() - if converting { 100 } else { 0 };
        let rect = [
            h.screen_width() / 2 - 98,
            h.screen_height().min(text_y) - height - 30 + if converting { 32 } else { 0 },
            196,
            height,
        ];
        h.render_animated_texture(path, rect, alpha);
    }

    /// zombie.gameStates.GameLoadingState.run: the GameLoadingThread's anonymous Runnable, made in enter (`GameLoadingState$1`)
    pub fn run_loader(&mut self, h: &mut impl GameLoadingHost) {
        let r = self.run_loader_inner(h);
        self.loader_finally(h, r);
    }

    /// zombie.gameStates.GameLoadingState.run: the GameLoadingThread going on after `assetLock2.wait()` returned, when
    /// it was parked there (`loader_parked`) and `update` has cleared the flag; else nothing.
    pub fn resume_loader(&mut self, h: &mut impl GameLoadingHost) {
        if self.loader_in_world_init {
            let was_client = h.client();
            let r = self.run_loader_from_world_init(h, was_client);
            self.loader_finally(h, r);
            return;
        }
        if !self.loader_parked || self.wait_for_asset_loading_to_finish2 {
            return;
        }
        self.loader_parked = false;
        let r = self.run_loader_after_asset_lock2(h);
        self.loader_finally(h, r);
    }

    /// run's catch and finally (unless the thread is only parked at `assetLock2`)
    fn loader_finally(&mut self, h: &mut impl GameLoadingHost, r: Result<(), String>) {
        if let Err(e) = r {
            self.unexpected_error = true;
            h.log_exception(&e);
        }
        if !self.loader_parked && !self.loader_in_world_init {
            h.set_ui_suspend(false);
        }
    }

    /// zombie.gameStates.GameLoadingState.runInner: that Runnable's
    fn run_loader_inner(&mut self, h: &mut impl GameLoadingHost) -> Result<(), String> {
        let was_client = h.client();
        self.wait_for_asset_loading_to_finish1 = true;
        while self.wait_for_asset_loading_to_finish1 {
            h.wait_asset_lock(self, 1);
        }
        // File.mkdir: false when it is there already or cannot be made, and nothing reads it
        let _ = std::fs::create_dir(format!(
            "{}{}",
            h.game_mode_cache_dir(),
            std::path::MAIN_SEPARATOR
        ));
        let t = crate::perf::span("loading: load all vehicle textures");
        h.load_all_vehicle_textures()?;
        drop(t);
        if h.client() {
            h.game_loading_request_data()?;
        }
        let t = crate::perf::span("loading: new tutorial manager");
        h.new_tutorial_manager()?;
        drop(t);
        let t = crate::perf::span("loading: new game time");
        h.new_game_time()?;
        drop(t);
        let t = crate::perf::span("loading: new climate manager");
        h.new_climate_manager()?;
        drop(t);
        let spawn_region = h.spawn_region();
        h.new_iso_world(&spawn_region)?;
        h.test_thread_crash()?;
        self.run_loader_from_world_init(h, was_client)
    }

    /// zombie.gameStates.GameLoadingState.runInner: from `IsoWorld.instance.init()` to `assetLock2.wait()`. (No client
    /// gives the frame back inside IsoWorld.init, so `was_client` is the same after it.)
    fn run_loader_from_world_init(
        &mut self,
        h: &mut impl GameLoadingHost,
        was_client: bool,
    ) -> Result<(), String> {
        let t = crate::perf::span("loading: IsoWorld.init");
        let init = h.iso_world_init_step();
        drop(t);
        if let Some(text) = h.take_game_loading_string() {
            self.game_loading_string = text;
        }
        self.loader_in_world_init = matches!(init, Ok(false));
        if !init? {
            return Ok(());
        }
        if was_client && !h.client() {
            return Ok(());
        }
        if h.server_disconnected() {
            self.done = true;
            return Ok(());
        }
        if self.player_wrong_ip || self.world_version_error {
            return Ok(());
        }
        h.debug_general("triggerEvent OnGameTimeLoaded");
        h.trigger_event("OnGameTimeLoaded");
        h.debug_general("GlobalObjects.initSystems() start");
        let t = crate::perf::span("loading: server global objects init");
        h.server_global_objects_init()?;
        drop(t);
        let t = crate::perf::span("loading: client global objects init");
        h.client_global_objects_init()?;
        drop(t);
        h.debug_general("GlobalObjects.initSystems() end");
        let t = crate::perf::span("loading: object picker init");
        h.object_picker_init()?;
        drop(t);
        let t = crate::perf::span("loading: tutorial init");
        h.tutorial_init()?;
        drop(t);
        // the original also asks whether map_t.bin exists, and does nothing with it
        if !h.server() {
            let new_game = !h.file_in_current_save("map_ver.bin").exists();
            if new_game || h.saved_world_version() != 253 {
                if !new_game {
                    self.game_loading_string = "Saving converted world.".into();
                }
                h.debug_general("GameWindow.save() start");
                match h.save_game() {
                    Ok(()) => h.debug_general("GameWindow.save() end"),
                    Err(e) => h.log_exception(&e),
                }
            }
        }
        let t = crate::perf::span("loading: init allowed chat icons");
        h.init_allowed_chat_icons()?;
        drop(t);
        let t = crate::perf::span("loading: chat manager init");
        h.chat_manager_init()?;
        drop(t);
        let t = crate::perf::span("loading: start loading physics meshes");
        h.start_loading_physics_meshes()?;
        drop(t);
        h.load_texture("media/textures/NewShadow.png", None)?;
        for path in [
            "media/wallcutaways.png",
            "media/windowframe_cutaways.png",
            "media/windowframe_cutaways_2.png",
            "media/windowframe_cutaways_3.png",
        ] {
            h.load_texture(path, Some(3))?;
        }
        h.debug_general("bWaitForAssetLoadingToFinish2 start");
        self.wait_for_asset_loading_to_finish2 = true;
        if h.loader_parks_at_asset_lock2() {
            self.loader_parked = true;
            return Ok(());
        }
        while self.wait_for_asset_loading_to_finish2 {
            h.wait_asset_lock(self, 2);
        }
        self.run_loader_after_asset_lock2(h)
    }

    /// zombie.gameStates.GameLoadingState.runInner: from `assetLock2.wait()` returning to SendDone
    fn run_loader_after_asset_lock2(&mut self, h: &mut impl GameLoadingHost) -> Result<(), String> {
        h.debug_general("bWaitForAssetLoadingToFinish2 end");
        {
            h.debug_general("FBORenderChunkManager.gameLoaded() start");
            h.fbo_game_loaded()?;
            h.debug_general("FBORenderChunkManager.gameLoaded() end");
        }
        h.debug_general("Bullet.initPhysicsMeshes() start");
        h.init_physics_meshes()?;
        h.debug_general("Bullet.initPhysicsMeshes() end");
        h.init_table_stories()?;
        h.visit_players_on_game_loading()?;
        self.player_created = true;
        self.game_loading_string.clear();
        self.send_done(h);
        Ok(())
    }
}
