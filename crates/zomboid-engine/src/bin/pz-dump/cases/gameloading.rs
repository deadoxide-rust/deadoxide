//! pz-dump gameloading: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;

/// `pz-dump gameloading <game> <cases>`: GameLoadingProbe's commands over
/// zombie::game_states::game_loading_state, its host logging every call.
pub fn gameloading(cases: &Path) -> Result<String, String> {
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::fmt::Write as _;
    use std::path::PathBuf;
    use zomboid_engine::java::{double_to_string as ds, float_to_string as fs};
    use zomboid_engine::zombie::game_states::game_loading_state::{
        GameLoadingHost, GameLoadingRedirect, GameLoadingState,
    };
    use zomboid_engine::zombie::game_states::terms_of_service_state::Frame;
    use zomboid_engine::zombie::ui::screen_fader::ScreenFader;

    #[derive(Default)]
    struct Host {
        out: RefCell<String>,
        dir: PathBuf,
        flags: HashSet<String>,
        clock: i64,
        client: bool,
        connected: bool,
        id: i32,
        updates_to_id: i32,
        new_id: i32,
        server: bool,
        tutorial: bool,
        debug: bool,
        save_name: String,
        game_mode: String,
        world: String,
        fail: String,
        ui_keys: Vec<String>,
        options: usize,
        asleep: i32,
        player: bool,
        loaded_as_client: bool,
        ok_to_save: bool,
        server_disconnected: bool,
        no_events: bool,
        suspend: bool,
        use_ui_fbo: bool,
        loader: bool,
        multiplier: f32,
        time_delta: f32,
        rand: Vec<i32>,
        kick_reason: Option<String>,
        converting_version: i32,
        saved_world_version: i32,
        fbo: bool,
        stall: i32,
    }
    impl Host {
        fn emit(&self, line: &str) {
            let line = line.replace(&*self.dir.to_string_lossy(), "<dir>");
            let mut out = self.out.borrow_mut();
            out.push_str(&line);
            out.push('\n');
        }
        fn is(&self, flag: &str) -> bool {
            self.flags.contains(flag)
        }
        fn call(&self, line: &str, what: &str) -> Result<(), String> {
            self.emit(line);
            self.maybe_fail(what)
        }
        fn maybe_fail(&self, what: &str) -> Result<(), String> {
            if self.fail == what {
                Err(what.into())
            } else {
                Ok(())
            }
        }
        fn path(&self, parts: &[&str]) -> PathBuf {
            let mut p = self.dir.clone();
            p.extend(parts);
            p
        }
    }
    impl Frame for Host {
        fn start_frame(&mut self) {
            self.emit("StartFrame");
        }
        fn end_frame(&mut self) {
            self.emit("EndFrame");
        }
        fn start_frame_ui(&mut self) -> bool {
            self.emit("StartFrameUI");
            true
        }
        fn ui_render(&mut self) -> Result<(), String> {
            self.emit("UIManager.render");
            Ok(())
        }
        fn end_frame_ui(&mut self) {
            self.emit("EndFrameUI");
        }
    }
    impl GameLoadingHost for Host {
        fn client(&self) -> bool {
            self.client
        }
        fn connected(&self) -> bool {
            self.connected
        }
        fn client_init(&mut self) {
            self.emit("client.init");
        }
        fn client_id(&self) -> i32 {
            self.id
        }
        fn client_update(&mut self) {
            self.emit("client.update");
            self.updates_to_id -= 1;
            if self.updates_to_id <= 0 {
                self.id = self.new_id;
            }
        }
        fn send_login_queue_done(&mut self, millis: i64) {
            self.emit(&format!("sendLoginQueueDone {millis}"));
        }
        fn client_shutdown(&mut self) {
            self.emit("client.Shutdown");
        }
        fn username(&self) -> String {
            "user".into()
        }
        fn network_ai_params_init(&mut self) {
            self.emit("NetworkAIParams.Init");
        }
        fn udp_port(&self) -> i32 {
            16261
        }
        fn safehouse_allow_trepass(&self) -> bool {
            self.is("trepass")
        }
        fn set_suppress_lua_callbacks(&mut self, suppress: bool) {
            self.emit(&format!("suppressLuaCallbacks {suppress}"));
        }
        fn steam_shutdown(&mut self) {
            self.emit("steam.shutdown");
        }
        fn set_loaded_as_client(&mut self, loaded: bool) {
            self.loaded_as_client = loaded;
        }
        fn set_ok_to_save_on_exit(&mut self, ok: bool) {
            self.ok_to_save = ok;
        }
        fn server_disconnected(&self) -> bool {
            self.server_disconnected
        }
        fn set_server_disconnected(&mut self, disconnected: bool) {
            self.server_disconnected = disconnected;
        }
        fn do_loading_text(&mut self, text: &str) {
            self.emit(&format!("DoLoadingText {text}"));
        }
        fn file_system_has_work(&self) -> bool {
            self.is("fsWork")
        }
        fn joypad_a_pressed(&self) -> bool {
            self.is("pad")
        }
        fn game_save_world(&self) -> String {
            self.save_name.clone()
        }
        fn set_game_save_world(&mut self, name: &str) {
            self.save_name = name.into();
        }
        fn game_mode(&self) -> String {
            self.game_mode.clone()
        }
        fn set_game_mode(&mut self, mode: &str) {
            self.emit(&format!("setGameMode {mode}"));
            self.game_mode = mode.into();
        }
        fn tutorial(&self) -> bool {
            self.tutorial
        }
        fn debug(&self) -> bool {
            self.debug
        }
        fn no_save(&self) -> bool {
            self.is("noSave")
        }
        fn init_fbos(&mut self) {
            self.emit("initFBOs");
        }
        fn init_shaders(&mut self) {
            self.emit("initShaders");
        }
        fn set_initial_size(&mut self) {
            self.emit("setInitialSize");
        }
        fn server(&self) -> bool {
            self.server
        }
        fn current_save_dir(&self) -> String {
            let name = if self.is("saveMissing") {
                "none"
            } else {
                "save"
            };
            self.path(&[name]).to_string_lossy().into_owned()
        }
        fn file_in_current_save(&self, name: &str) -> PathBuf {
            self.path(&["save", name])
        }
        fn file_name_in_current_save(&self, name: &str) -> String {
            self.path(&["save", name]).to_string_lossy().into_owned()
        }
        fn cache_dir(&self) -> String {
            let name = if self.is("cacheMissing") {
                "none"
            } else {
                "cache"
            };
            self.path(&[name]).to_string_lossy().into_owned()
        }
        fn ensure_subdirectories_exist(&mut self, dir: &str) {
            self.emit(&format!("ensureSubdirectoriesExist {dir}"));
        }
        fn world(&self) -> String {
            self.world.clone()
        }
        fn delete_save(&mut self, name: &str) {
            self.emit(&format!("deleteSave {name}"));
        }
        fn create_world(&mut self, name: &str) {
            self.emit(&format!("createWorld {name}"));
        }
        fn get_text(&self, key: &str, args: &[i32]) -> String {
            if key == "UI_Loading" {
                "T:Loading...".into()
            } else if args.is_empty() {
                format!("T:{key}")
            } else {
                format!("T:{key}{args:?}")
            }
        }
        fn ui_keys(&self) -> Vec<String> {
            self.ui_keys.clone()
        }
        fn measure_string_x(&self, _font: &str, text: &str) -> i32 {
            text.encode_utf16().count() as i32 * 7
        }
        fn log(&mut self, message: &str) {
            Host::emit(self, &format!("log {message}"));
        }
        fn detailed_info(&mut self, message: &str) {
            Host::emit(self, &format!("detailed {message}"));
        }
        fn log_exception(&mut self, error: &str) {
            let error = if error == self.fail { error } else { "io" };
            Host::emit(self, &format!("exception {error}"));
        }
        fn world_map_images_reset(&mut self) -> Result<(), String> {
            Host::emit(self, "WorldMapImages.Reset");
            self.maybe_fail("images")
        }
        fn world_map_visited_reset(&mut self) -> Result<(), String> {
            Host::emit(self, "WorldMapVisited.Reset");
            self.maybe_fail("visited")
        }
        fn release_all_video_textures(&mut self) -> Result<(), String> {
            Host::emit(self, "releaseAllVideoTextures");
            self.maybe_fail("videos")
        }
        fn chunk_map_filenames_clear(&mut self) {
            Host::emit(self, "ChunkMapFilenames.clear");
        }
        fn load_dir_base(&mut self, dir: &str) -> Result<(), String> {
            Host::emit(self, &format!("LoadDirBase {dir}"));
            self.maybe_fail("lua")
        }
        fn finish_checksum(&mut self) -> Result<(), String> {
            Host::emit(self, "finishChecksum");
            self.maybe_fail("checksum")
        }
        fn scripts_loaded_after_lua(&mut self) {
            Host::emit(self, "LoadedAfterLua");
        }
        fn sky_box_instance(&mut self) {
            Host::emit(self, "SkyBox");
        }
        fn iso_puddles_instance(&mut self) {
            Host::emit(self, "IsoPuddles");
        }
        fn iso_water_instance(&mut self) {
            Host::emit(self, "IsoWater");
        }
        fn calc_chunk_width(&mut self) {
            Host::emit(self, "CalcChunkWidth");
        }
        fn chunk_grid_width(&self) -> i32 {
            // IsoChunkMap.chunkGridWidth's initialiser; the probe leaves it
            13
        }
        fn los_util_init(&mut self, width: i32, height: i32) {
            Host::emit(self, &format!("LosUtil.init {width} {height}"));
        }
        fn world_dictionary_set_is_new_game(&mut self, new_game: bool) {
            Host::emit(self, &format!("setIsNewGame {new_game}"));
        }
        fn is_loading_clothing_items(&self) -> bool {
            self.is("clothing")
        }
        fn debug_outfits(&mut self) {
            Host::emit(self, "debugOutfits");
        }
        fn is_loading_animations(&self) -> bool {
            self.is("animations")
        }
        fn exec_runtime_animation_scripts(&mut self) {
            Host::emit(self, "runtimeAnimationScripts.exec");
        }
        fn world_streamer_busy(&self) -> bool {
            self.is("busy")
        }
        fn mouse_button_down(&self, button: i32) -> bool {
            self.is("mouse") && button == 0
        }
        fn key_down_raw(&self, key: i32) -> bool {
            self.is("esc") && key == 1
        }
        fn set_no_events_while_loading(&mut self, no_events: bool) {
            self.no_events = no_events;
        }
        fn sound_purge(&mut self) {
            Host::emit(self, "sound.Purge");
        }
        fn set_music_state(&mut self, state: &str) {
            Host::emit(self, &format!("music {state}"));
        }
        fn stop_music(&mut self, name: &str) {
            Host::emit(self, &format!("stopMusic {name}"));
        }
        fn play_ui_sound(&mut self, name: &str) {
            Host::emit(self, &format!("uiSound {name}"));
        }
        fn ambient_stream_init(&mut self) {
            Host::emit(self, "ambient.init");
        }
        fn current_time_millis(&self) -> i64 {
            self.clock
        }
        fn sleep(&mut self, millis: i64) {
            Host::emit(self, &format!("sleep {millis}"));
            self.clock += millis;
        }
        fn system_exit(&mut self, code: i32) {
            Host::emit(self, &format!("System.exit {code}"));
        }
        fn start_loader(&mut self) {
            Host::emit(self, "start GameLoadingThread");
            self.loader = true;
        }
        fn clear_loader(&mut self) {
            self.loader = false;
        }
        fn run_queued_events(&mut self) {
            Host::emit(self, "RunQueuedEvents");
        }
        fn trigger_event(&mut self, name: &str) {
            Host::emit(self, &format!("event {name}"));
        }
        fn trigger_on_create_player(&mut self) {
            Host::emit(self, "event OnCreatePlayer 0");
        }
        fn lua_event_reset(&mut self) {
            Host::emit(self, "LuaEventManager.Reset");
        }
        fn lua_call(&mut self, function: &str) {
            Host::emit(self, &format!("lua {function}"));
        }
        fn set_ui_suspend(&mut self, suspend: bool) {
            self.suspend = suspend;
        }
        fn use_ui_fbo(&self) -> bool {
            self.use_ui_fbo
        }
        fn set_use_ui_fbo(&mut self, use_ui_fbo: bool) {
            self.use_ui_fbo = use_ui_fbo;
        }
        fn ui_clear(&mut self) {
            Host::emit(self, "UI.clear");
        }
        fn ui_init(&mut self) {
            Host::emit(self, "UIManager.init");
        }
        fn set_fade_before_ui(&mut self, player: i32, fade: bool) {
            Host::emit(self, &format!("setFadeBeforeUI {player} {fade}"));
        }
        fn fade_out(&mut self, player: i32, seconds: f64) {
            Host::emit(
                self,
                &format!("FadeOut {:?} {seconds:?}", f64::from(player)),
            );
        }
        fn set_fade_time(&mut self, player: i32, time: f64) {
            Host::emit(
                self,
                &format!("setFadeTime {:?} {time:?}", f64::from(player)),
            );
        }
        fn set_current_game_speed(&mut self, speed: i32) {
            Host::emit(self, &format!("SetCurrentGameSpeed {speed}"));
        }
        fn render_fader(&mut self, fader: &ScreenFader) {
            let alpha = fs(fader.get_alpha());
            Host::emit(
                self,
                &format!("renderi null 0 0 1280 720 0.0 0.0 0.0 {alpha}"),
            );
        }
        fn clear_player(&mut self) {
            Host::emit(self, "clear player");
            self.player = false;
        }
        fn camera_follow_player(&mut self) {
            Host::emit(self, &format!("camera {}", self.player));
        }
        fn safehouse_of_player(&self, username: &str) -> Option<(i32, i32)> {
            Host::emit(self, &format!("isSafeHouse {username} true"));
            self.is("safehouse").then_some((100, 200))
        }
        fn set_player_x(&mut self, x: f32) {
            Host::emit(self, &format!("setX {}", fs(x)));
        }
        fn set_player_y(&mut self, y: f32) {
            Host::emit(self, &format!("setY {}", fs(y)));
        }
        fn asleep_player_index(&self) -> Option<i32> {
            (self.player && self.asleep >= 0).then_some(self.asleep)
        }
        fn screen_width(&self) -> i32 {
            1280
        }
        fn screen_height(&self) -> i32 {
            720
        }
        fn multiplier_in_menu(&self) -> f32 {
            self.multiplier
        }
        fn time_delta_in_menu(&self) -> f32 {
            self.time_delta
        }
        fn thirty_fps_multiplier_in_menu(&self) -> f32 {
            self.multiplier / 1.6
        }
        fn font_height(&self, font: &str) -> i32 {
            self.line_height(font) + 2
        }
        fn line_height(&self, font: &str) -> i32 {
            match font {
                "NewSmall" => 15,
                "Small" => 13,
                "Medium" => 21,
                "NewMedium" => 23,
                "NewLarge" => 31,
                _ => 91,
            }
        }
        fn draw_string(&mut self, font: &str, x: f64, y: f64, text: &str, c: [f64; 4]) {
            let [r, g, b, a] = c.map(ds);
            let (x, y) = (ds(x), ds(y));
            self.emit(&format!(
                "DrawString {font} {x} {y} [{text}] {r} {g} {b} {a}"
            ));
        }
        fn draw_string_centre(&mut self, font: &str, x: f64, y: f64, text: &str, c: [f64; 4]) {
            let [r, g, b, a] = c.map(ds);
            let (x, y) = (ds(x), ds(y));
            self.emit(&format!(
                "DrawStringCentre {font} {x} {y} [{text}] {r} {g} {b} {a}"
            ));
        }
        fn render_black_screen(&mut self) {
            self.emit("renderi null 0 0 1280 720 0.0 0.0 0.0 1.0");
        }
        fn render_rect(&mut self, rect: [f32; 4], rgba: [f32; 4]) {
            let [x, y, w, h] = rect.map(fs);
            let [r, g, b, a] = rgba.map(fs);
            self.emit(&format!("render null {x} {y} {w} {h} {r} {g} {b} {a}"));
        }
        fn shared_texture(&mut self, path: &str) -> Option<(i32, i32)> {
            self.emit(&format!("getSharedTexture {path}"));
            (!self.is("noTexture")).then_some((43, 45))
        }
        fn render_texture(&mut self, _path: &str, rect: [i32; 4], alpha: f32) {
            let [x, y, w, h] = rect;
            let a = fs(alpha);
            self.emit(&format!("renderi tex {x} {y} {w} {h} 1.0 1.0 1.0 {a}"));
        }
        fn animated_texture(&mut self, path: &str) -> Option<(i32, i32)> {
            self.emit(&format!("animated {path}"));
            (!self.is("notReady")).then_some((120, 217))
        }
        fn render_animated_texture(&mut self, _path: &str, rect: [i32; 4], alpha: f32) {
            let [x, y, w, h] = rect;
            let a = fs(alpha);
            self.emit(&format!("renderAnimated {x} {y} {w} {h} 1.0 1.0 1.0 {a}"));
        }
        fn zombie_speed(&self) -> i32 {
            if self.is("sprinters") {
                1
            } else {
                2
            }
        }
        fn rand_next(&mut self, n: i32) -> i32 {
            self.emit(&format!("Rand.Next {n}"));
            self.rand.remove(0)
        }
        fn rand_next_bool(&mut self, n: i32) -> bool {
            self.emit(&format!("Rand.NextBool {n}"));
            self.rand.remove(0) != 0
        }
        fn kick_reason(&self) -> Option<String> {
            self.kick_reason.clone()
        }
        fn converting_version(&self) -> i32 {
            self.converting_version
        }
        fn steam_connection(&self) -> bool {
            self.is("steam")
        }
        fn joypad_in_use(&self) -> bool {
            self.is("joypadList")
        }
        fn controller_button_style(&self) -> i32 {
            if self.is("ps4") {
                2
            } else {
                1
            }
        }
        fn active_mods_render_ui(&mut self) {
            self.emit("ActiveMods.renderUI");
        }
        fn wait_asset_lock(&mut self, state: &mut GameLoadingState, lock: i32) {
            self.emit(&format!("wait Asset Lock {lock}"));
            let action = state.update(self);
            self.emit(&format!("action {}", action.name()));
            self.stall -= 1;
            if self.stall <= 0 {
                for flag in ["clothing", "animations", "fsWork"] {
                    self.flags.remove(flag);
                }
            }
        }
        fn game_mode_cache_dir(&self) -> String {
            self.path(&["mode"]).to_string_lossy().into_owned()
        }
        fn load_all_vehicle_textures(&mut self) -> Result<(), String> {
            self.call("LoadAllVehicleTextures", "vehicles")
        }
        fn game_loading_request_data(&mut self) -> Result<(), String> {
            self.call("GameLoadingRequestData", "request")
        }
        fn new_tutorial_manager(&mut self) -> Result<(), String> {
            self.call("new TutorialManager", "tutorial")
        }
        fn new_game_time(&mut self) -> Result<(), String> {
            self.call("new GameTime", "gametime")
        }
        fn new_climate_manager(&mut self) -> Result<(), String> {
            self.call("new ClimateManager", "climate")
        }
        fn spawn_region(&mut self) -> String {
            self.emit("getSpawnRegion");
            "region".into()
        }
        fn new_iso_world(&mut self, spawn_region: &str) -> Result<(), String> {
            self.call("new IsoWorld", "newworld")?;
            self.emit(&format!("setSpawnRegion {spawn_region}"));
            Ok(())
        }
        fn test_thread_crash(&mut self) -> Result<(), String> {
            self.call("testThreadCrash 0", "crash")
        }
        fn iso_world_init(&mut self) -> Result<(), String> {
            self.call("IsoWorld.init", "world")
        }
        fn debug_general(&mut self, message: &str) {
            self.emit(&format!("general {message}"));
        }
        fn server_global_objects_init(&mut self) -> Result<(), String> {
            self.call("SGlobalObjects.initSystems", "sobjects")
        }
        fn client_global_objects_init(&mut self) -> Result<(), String> {
            self.call("CGlobalObjects.initSystems", "cobjects")
        }
        fn object_picker_init(&mut self) -> Result<(), String> {
            self.call("IsoObjectPicker.Init", "picker")
        }
        fn tutorial_init(&mut self) -> Result<(), String> {
            self.call("TutorialManager.init", "tutorialinit")?;
            self.emit("CreateQuests");
            Ok(())
        }
        fn saved_world_version(&self) -> i32 {
            self.saved_world_version
        }
        fn save_game(&mut self) -> Result<(), String> {
            self.call("save true", "save")
        }
        fn init_allowed_chat_icons(&mut self) -> Result<(), String> {
            self.call("InitAllowedChatIcons", "icons")
        }
        fn chat_manager_init(&mut self) -> Result<(), String> {
            self.call("chat.init true", "chat")
        }
        fn start_loading_physics_meshes(&mut self) -> Result<(), String> {
            self.call("startLoadingPhysicsMeshes", "meshes")
        }
        fn load_texture(&mut self, path: &str, flags: Option<i32>) -> Result<(), String> {
            let flags = flags.map(|f| format!(" {f}")).unwrap_or_default();
            self.call(&format!("getSharedTexture {path}{flags}"), "texture")
        }
        fn fbo_game_loaded(&mut self) -> Result<(), String> {
            self.call("fbo.gameLoaded", "fbo")
        }
        fn init_physics_meshes(&mut self) -> Result<(), String> {
            self.call("initPhysicsMeshes", "physics")
        }
        fn init_table_stories(&mut self) -> Result<(), String> {
            self.call("initStories", "stories")
        }
        fn visit_players_on_game_loading(&mut self) -> Result<(), String> {
            self.call("visitAllPlayers", "players")
        }
        fn check_missing_mods(&mut self) {
            Host::emit(self, "checkMissingMods");
        }
        fn check_missing_maps(&mut self) {
            Host::emit(self, "checkMissingMaps");
        }
        fn set_loaded_mods(&mut self) {
            Host::emit(self, "setLoadedMods");
        }
        fn write_mods_file(&mut self, path: &str) {
            Host::emit(self, &format!("write {path}"));
        }
        fn sandbox_options(&self) -> Vec<(String, String)> {
            (0..self.options)
                .map(|i| (format!("Opt{i}"), format!("value{i}")))
                .collect()
        }
    }

    let dir = std::env::temp_dir().join(format!("pz-gameloading-rs-{}", std::process::id()));
    let io = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(dir.join("save")).map_err(io)?;
    std::fs::create_dir_all(dir.join("cache")).map_err(io)?;
    let fresh = |out: String| Host {
        out: RefCell::new(out),
        dir: dir.clone(),
        clock: 1000,
        id: -1,
        save_name: "save".into(),
        game_mode: "Apocalypse".into(),
        world: "w".into(),
        asleep: -1,
        multiplier: 1.6,
        time_delta: 0.5,
        saved_world_version: 249,
        ..Default::default()
    };
    let text = std::fs::read_to_string(cases).map_err(|e| format!("{}: {e}", cases.display()))?;
    let mut h = fresh(String::new());
    let mut s = GameLoadingState::default();
    for line in text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let w: Vec<&str> = line.split(' ').collect();
        let _ = writeln!(h.out.borrow_mut(), "> {line}");
        let arg = w.get(1).copied().unwrap_or("");
        let on = arg == "true";
        let num = |i: usize| -> Result<i32, String> {
            w.get(i)
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("bad number: {line}"))
        };
        match w[0] {
            "reset" => {
                s = GameLoadingState::default();
                h = fresh(h.out.take());
                let _ = std::fs::remove_file(dir.join("save").join("map_ver.bin"));
            }
            "flag" => {
                if w.get(2) == Some(&"true") {
                    h.flags.insert(arg.into());
                } else {
                    h.flags.remove(arg);
                }
            }
            "client" => h.client = on,
            "connected" => h.connected = on,
            "id" => {
                h.updates_to_id = num(1)?;
                h.new_id = num(2)?;
            }
            "server" => h.server = on,
            "tutorial" => h.tutorial = on,
            "debug" => h.debug = on,
            "saveName" => h.save_name = arg.into(),
            "gameMode" => h.game_mode = arg.into(),
            "world" => h.world = arg.into(),
            "serverDisconnected" => h.server_disconnected = on,
            "useUiFbo" => h.use_ui_fbo = on,
            "mapver" => std::fs::write(dir.join("save").join("map_ver.bin"), []).map_err(io)?,
            "fail" => h.fail = arg.into(),
            "ui" => h.ui_keys = arg.split(',').map(String::from).collect(),
            "options" => h.options = num(1)? as usize,
            "asleep" => h.asleep = num(1)?,
            "player" => h.player = true,
            "clock" => h.clock += i64::from(num(1)?),
            "kickReason" => h.kick_reason = Some(arg.into()),
            "convertingVersion" => h.converting_version = num(1)?,
            "multiplier" => h.multiplier = arg.parse().map_err(|e| format!("{line}: {e}"))?,
            "timeDelta" => h.time_delta = arg.parse().map_err(|e| format!("{line}: {e}"))?,
            "rand" => {
                for n in arg.split(',') {
                    h.rand.push(n.parse().map_err(|e| format!("{line}: {e}"))?);
                }
            }
            "render" => s.render(&mut h)?,
            "savedWorldVersion" => h.saved_world_version = num(1)?,
            "fbo" => h.fbo = on,
            "stall" => h.stall = num(1)?,
            "run" => {
                s.run_loader(&mut h);
                let mode = dir.join("mode");
                Host::emit(&h, &format!("mode dir {}", mode.is_dir()));
                let _ = std::fs::remove_dir(mode);
            }
            "set" => {
                let text = w.get(2).copied().unwrap_or("");
                let v = text == "true";
                let n = || text.parse::<i32>().map_err(|e| format!("{line}: {e}"));
                match arg {
                    "done" => s.done = v,
                    "playerCreated" => s.player_created = v,
                    "newGame" => s.new_game = v,
                    "worldVersionError" => s.world_version_error = v,
                    "convertingWorld" => s.converting_world = v,
                    "convertingFileCount" => s.converting_file_count = n()?,
                    "convertingFileMax" => s.converting_file_max = n()?,
                    "stage" => s.stage = n()?,
                    "time" => s.time = text.parse().map_err(|e| format!("{line}: {e}"))?,
                    "gameLoadingString" => s.game_loading_string = text.into(),
                    "waitForAssetLoadingToFinish1" => s.wait_for_asset_loading_to_finish1 = v,
                    "waitForAssetLoadingToFinish2" => s.wait_for_asset_loading_to_finish2 = v,
                    "showedClickToSkip" => s.showed_click_to_skip = v,
                    "unexpectedError" => s.unexpected_error = v,
                    "playerWrongIP" => s.player_wrong_ip = v,
                    _ => return Err(format!("unknown field: {line}")),
                }
            }
            "enter" => s.enter(&mut h),
            "update" => {
                let action = s.update(&mut h);
                Host::emit(&h, &format!("action {}", action.name()));
            }
            "exit" => s.exit(&mut h),
            "sendDone" => s.send_done(&mut h),
            "done" => s.done(&mut h),
            "redirect" => match s.redirect_state() {
                GameLoadingRedirect::Ingame => {
                    Host::emit(&h, "redirect zombie.gameStates.IngameState")
                }
            },
            _ => return Err(format!("unknown command: {line}")),
        }
        let list = |v: &[String]| format!("[{}]", v.join(", "));
        let fields = [
            s.new_game.to_string(),
            s.start_time.to_string(),
            s.world_version_error.to_string(),
            s.unexpected_error.to_string(),
            s.game_loading_string.clone(),
            s.player_wrong_ip.to_string(),
            s.showed_ui.to_string(),
            s.showed_click_to_skip.to_string(),
            s.player_created.to_string(),
            s.done.to_string(),
            s.converting_world.to_string(),
            s.converting_file_count.to_string(),
            s.converting_file_max.to_string(),
            s.wait_for_asset_loading_to_finish1.to_string(),
            s.wait_for_asset_loading_to_finish2.to_string(),
            fs(s.time),
            s.force_done.to_string(),
            s.text.clone().unwrap_or_else(|| "null".into()),
            fs(s.width),
            s.stage.to_string(),
            fs(s.click_to_skip_alpha),
            s.click_to_skip_fade_in.to_string(),
            s.progress_fade_start_ms.to_string(),
            list(&s.quick_tips_list),
            list(&s.quick_tips_list_joke),
            fs(s.quick_tips_timer),
            s.quick_tips_text.clone().unwrap_or_else(|| "null".into()),
            fs(s.loading_dot_tick),
            s.loading_dot.to_string(),
        ];
        Host::emit(
            &h,
            &format!(
                "= {} | {} {} | {} {} {} {} {} {} {} {} {}",
                fields.join(" "),
                fs(s.screen_fader.get_alpha()),
                s.screen_fader.is_fading(),
                h.loaded_as_client,
                h.ok_to_save,
                h.server_disconnected,
                h.save_name,
                h.game_mode,
                h.no_events,
                h.suspend,
                h.use_ui_fbo,
                h.loader
            ),
        );
        let ini = dir.join("cache").join("latestSave.ini");
        if let Ok(text) = std::fs::read_to_string(&ini) {
            let text = text.replace('\r', "\\r").replace('\n', "\\n");
            Host::emit(&h, &format!("latestSave.ini {text}"));
            std::fs::remove_file(&ini).map_err(io)?;
        }
    }
    std::fs::remove_dir_all(&dir).map_err(io)?;
    Ok(h.out.into_inner())
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("gameloading") if a.len() == 4 => gameloading(Path::new(&a[3])),
        _ => return None,
    })
}
