//! The MenuSession as the host of LoadingQueueState and GameLoadingState (single player), for the window client's
//! `--menu --loading`. Real: text, fonts, textures, the black screen and fader, translations, mouse and keyboard, the
//! clock, the tip draws, the `server` Lua and the events. `IsoWorld.init` runs on `world_init_host` (the save's files
//! and the meta grid are real). The objects the state makes new (GameTime, ClimateManager, IsoWorld, TutorialManager) and
//! the state of the sky box, water, puddles and frame buffers are real, their GL programs are not. Everything else that loads or saves the world, and the sounds, does nothing and is
//! reported once as `not ported: <member>`. The IngameState is not made: the session stays on the
//! loading screen. The loading thread runs on the game's thread, right after `enter`.
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::exposer::JavaStatics;
use crate::zombie::core::frame_buffers::FrameBuffers;
use crate::zombie::core::scene_shader_store::{ShaderClass, WorldShader, SCENE_SHADERS};
use crate::zombie::core::sprite_renderer::SpriteRenderer;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::game_states::game_loading_state::{GameLoadingHost, GameLoadingState};
use crate::zombie::game_states::loading_queue_state::{LoadingQueueHost, LoadingQueueState};
use crate::zombie::iso::iso_puddles::IsoPuddles;
use crate::zombie::iso::iso_water::IsoWater;
use crate::zombie::iso::los_util::LosUtil;
use crate::zombie::iso::sprite::sky_box::SkyBox;
use crate::zombie::ui::screen_fader::ScreenFader;
use crate::zombie::ui::text_manager::TextManager;
use crate::zombie::ui::tutorial_manager::TutorialManager;
use crate::zombie::ui::ui_font::UIFont;
use crate::zombie::vehicles::base_vehicle::{load_vehicle_textures, SkinTextures};

/// The save folder the load names when the menu chose none (the forced `--loading` preview): nothing is read or
/// written there.
const SAVE_WORLD: &str = "loading-preview";

/// The two states and what the host keeps for them.
#[derive(Default)]
pub struct Loading {
    pub queue: LoadingQueueState,
    pub game: GameLoadingState,
    /// GameLoadingState.enter asked for its thread
    pub(super) start_loader: bool,
    /// The members the load reached that the port does not have.
    pub not_ported: BTreeSet<String>,
    /// SoundManager.instance's music state (setMusicState)
    pub sound: crate::zombie::audio::sound_manager::SoundManager,
    /// WorldMapVisited.instance
    /// ChunkMapFilenames.instance
    pub chunk_map_filenames: crate::zombie::chunk_map_filenames::ChunkMapFilenames,
    /// AnimatedTextures.textures: the walking man of `renderProgressIndicator`
    pub animated: crate::zombie::core::textures::animated_texture::AnimatedTextures,
    /// Core.supportsFbo, safeMode and safeModeForced (the client passes no `-safemode`)
    pub frame_buffers: FrameBuffers,
    /// SkyBox.getInstance()'s instance
    pub sky_box: Option<SkyBox>,
    /// SceneShaderStore's shaders and those of the water, the puddles and the sky
    pub world_shaders: Vec<WorldShader>,
    /// LosUtil.sizeX, sizeY, sizeZ
    pub los_util: LosUtil,
    /// WorldDictionary.isNewGame (None: never set, the initialiser's true)
    pub world_dictionary_is_new_game: Option<bool>,
    /// ServerBrowser.suppressLuaCallbacks: read by its Steam callbacks only (NOT PORTED, no Steam)
    pub suppress_lua_callbacks: bool,
    /// The textures `BaseVehicle.LoadAllVehicleTextures` gave each skin, by the script's full name
    pub vehicle_textures: Vec<(String, Vec<SkinTextures<TextureRef>>)>,
    /// TutorialManager.instance (None is null)
    pub tutorial: Option<TutorialManager>,
}

/// Texture.getSharedTexture(name): null without a client's startup.
fn shared_texture(s: &JavaStatics, name: &str) -> Option<TextureRef> {
    let c = s.state.client.borrow().clone()?;
    let texture = c
        .textures
        .borrow_mut()
        .get_shared_texture(&c.fs, Some(name));
    texture
}

/// zombie.iso.IsoWater.getInstance: made by the first call. Its GL program is reported by the caller.
pub(super) fn iso_water(s: &JavaStatics) -> std::cell::RefMut<'_, IsoWater> {
    let quality = s.state.performance_settings.borrow().water_quality;
    std::cell::RefMut::map(s.state.iso_water.borrow_mut(), |w| {
        w.get_or_insert_with(|| IsoWater::new(&mut |name| shared_texture(s, name), quality))
    })
}

/// Core.getPerfPuddles and PerformanceSettings.puddlesQuality.
pub(super) fn puddles_settings(s: &Rc<JavaStatics>) -> (i32, i32) {
    let perf = super::exposed_methods::core(s)
        .options
        .borrow()
        .get("perfPuddlesNew")
        .int_value();
    let quality = s.state.performance_settings.borrow().puddles_quality;
    (perf, quality)
}

/// zombie.iso.IsoPuddles.getInstance: made by the first call. Its GL program is reported by the caller.
pub(super) fn iso_puddles(s: &Rc<JavaStatics>) -> std::cell::RefMut<'_, IsoPuddles> {
    let (perf, quality) = puddles_settings(s);
    std::cell::RefMut::map(s.state.iso_puddles.borrow_mut(), |p| {
        p.get_or_insert_with(|| {
            let text = |key: &str| {
                let client = s.state.client.borrow();
                client
                    .as_ref()
                    .and_then(|c| c.translator.borrow_mut().get_text(key, &[]).ok())
                    .unwrap_or_else(|| key.to_string())
            };
            IsoPuddles::new(&mut |name| shared_texture(s, name), &text, perf, quality)
        })
    })
}

/// AnimatedTextures.getTexture(relativePath) on the session: `ZomboidFileSystem.getString` names the file, which is
/// decoded (ImageData with its APNG frames) the first time it is asked for. None without a client's startup.
fn animated_texture_of<'a>(
    lm: &super::lua_manager::LuaManager,
    loading: &'a mut Loading,
    relative: &str,
) -> Option<&'a mut crate::zombie::core::textures::animated_texture::AnimatedTexture> {
    let c = lm.statics.state.client.borrow().clone()?;
    let path =
        c.fs.get_string(relative)
            .map_or_else(|| relative.to_string(), str::to_string);
    let root = c.textures.borrow().root().to_path_buf();
    Some(loading.animated.get_texture(&path, |p| {
        let bytes = std::fs::read(root.join(p)).ok()?;
        crate::zombie::core::textures::image_data::ImageData::from_png(&bytes).ok()
    }))
}

impl MenuSession {
    pub(super) fn not_ported(&mut self, member: &str) {
        if super::ingame_members::answered(member) {
            return;
        }
        if self.loading.not_ported.insert(member.to_string()) {
            eprintln!("not ported: {member}");
        }
    }

    /// A shader of the world, made once: its sources and texture units. A shader that fails is logged and not kept, as
    /// SceneShaderStore.initShaders leaves null.
    fn world_shader(&mut self, class: ShaderClass, name: &str) {
        let made = |s: &WorldShader| s.class == class && s.program.name == name;
        if self.loading.world_shaders.iter().any(made) {
            return;
        }
        let Some(client) = self.lm.statics.state.client.borrow().clone() else {
            return;
        };
        let files = |file: &str| {
            let path = client.fs.get_string(file).unwrap_or(file);
            crate::vfs::read(std::path::Path::new(path)).map_err(|e| e.to_string())
        };
        match WorldShader::new(class, name, &files, "\n") {
            Ok(shader) => self.loading.world_shaders.push(shader),
            Err(e) => eprintln!("{e}"),
        }
        self.not_ported("core.opengl.ShaderProgram.compile (the driver's glCompileShader: the client has its own WGSL)");
    }

    /// Thread.sleep(millis) on the session: System.currentTimeMillis() moves on by `millis`, and stays ahead of the
    /// host's clock by it.
    pub(super) fn sleep_ms(&mut self, millis: i64) {
        self.slept_ms += millis.max(0);
        let c = &self.lm.platform.current_time_millis;
        c.set(c.get() + millis.max(0));
    }

    fn save_world(&self) -> String {
        let name = self.lm.statics.state.game.borrow().game_save_world.clone();
        if name.is_empty() {
            SAVE_WORLD.into()
        } else {
            name
        }
    }

    /// SoundManager.setMusicState; its `DebugType.General.warn` for an unknown name goes to the log. The FMOD global
    /// parameter that would play the state is a PLACEHOLDER (see audio::sound_manager).
    fn music_state(&mut self, state: &str) {
        if let Some(warning) = self.loading.sound.set_music_state(state) {
            eprintln!("{warning}");
        }
    }

    fn stub(&mut self, member: &str) -> Result<(), String> {
        self.not_ported(member);
        Ok(())
    }

    fn with_sr(&self, f: impl FnOnce(&mut SpriteRenderer)) {
        f(&mut self.lm.statics.state.sprite_renderer.borrow_mut());
    }

    /// TextManager.instance (None without a client's startup)
    fn with_text<R>(&self, f: impl FnOnce(&TextManager) -> R) -> Option<R> {
        let tm = super::exposed_methods::singleton(
            &self.lm.statics,
            super::exposer::class_named("zombie.ui.TextManager"),
        );
        let crate::se::krka::kahlua::vm::object::Object::Userdata(u) = tm else {
            return None;
        };
        let text = u
            .as_any()
            .downcast_ref::<super::exposed_client::TextManagerObject>()?;
        let r = f(&text.0.borrow());
        Some(r)
    }

    fn key_raw(&self, key: i32) -> bool {
        usize::try_from(key).is_ok_and(|k| self.lm.statics.state.keyboard.borrow().is_key_down(k))
    }

    /// The pixels of the animated frames' Textures made since the last call (`data_path`, `widthHw x heightHw` RGBA),
    /// for the window client to hand to its rasterizer: the port's stand-in for the TextureIDs' glTexImage2D.
    pub fn take_animated_uploads(
        &mut self,
    ) -> Vec<crate::zombie::core::textures::animated_texture::FrameUpload> {
        self.loading
            .animated
            .iter_mut()
            .flat_map(|t| t.take_uploads())
            .collect()
    }

    fn black_screen(&self) {
        let (w, h) = super::exposed_methods::core_size(&self.lm.statics);
        self.with_sr(|sr| sr.renderi(None, 0, 0, w, h, 0.0, 0.0, 0.0, 1.0));
    }
}

impl LoadingQueueHost for MenuSession {
    type ServerInformation = ();

    fn client(&self) -> bool {
        false
    }
    fn set_client(&mut self, _client: bool) {}
    fn has_connection(&self) -> bool {
        false
    }
    fn clear_connection(&mut self) {}
    fn connected(&self) -> bool {
        false
    }
    fn set_connected(&mut self, _connected: bool) {}
    fn send_login_queue_request(&mut self) -> Result<(), String> {
        self.stub("network.GameClient.sendLoginQueueRequest")
    }
    fn force_disconnect(&mut self, _reason: &str) {}
    fn process_connections(&mut self) {}
    fn joypad_a_pressed(&self) -> bool {
        false
    }
    fn key_down_raw(&self, key: i32) -> bool {
        self.key_raw(key)
    }
    fn set_music_state(&mut self, state: &str) {
        self.music_state(state);
    }
    fn warn(&mut self, message: &str) {
        eprintln!("{message}");
    }
    fn print_exception(&mut self, error: &str) {
        eprintln!("{error}");
    }
    fn render_black_screen(&mut self) {
        self.black_screen();
    }
    fn render_background(&mut self) {}
    fn active_mods_render_ui(&mut self) {}
    fn queue_ui_render(&mut self) {}
    fn queue_ui_set_place(&mut self, _place: i32) {}
    fn queue_ui_set_server_information(&mut self, _information: ()) {}
}

impl GameLoadingHost for MenuSession {
    // GameClient, ServerOptions: single player
    fn client(&self) -> bool {
        false
    }
    fn connected(&self) -> bool {
        false
    }
    fn client_init(&mut self) {}
    fn client_id(&self) -> i32 {
        -1
    }
    fn client_update(&mut self) {}
    fn send_login_queue_done(&mut self, _millis: i64) {}
    fn client_shutdown(&mut self) {}
    fn username(&self) -> String {
        String::new()
    }
    fn network_ai_params_init(&mut self) {}
    fn udp_port(&self) -> i32 {
        0
    }
    fn safehouse_allow_trepass(&self) -> bool {
        true
    }
    /// zombie.network.ServerBrowser.setSuppressLuaCallbacks
    fn set_suppress_lua_callbacks(&mut self, suppress: bool) {
        self.loading.suppress_lua_callbacks = suppress;
    }
    fn steam_shutdown(&mut self) {}

    // GameWindow
    fn set_loaded_as_client(&mut self, _loaded: bool) {}
    fn set_ok_to_save_on_exit(&mut self, _ok: bool) {}
    fn server_disconnected(&self) -> bool {
        false
    }
    fn set_server_disconnected(&mut self, _disconnected: bool) {}
    fn do_loading_text(&mut self, text: &str) {
        eprintln!("{text}");
    }
    /// GameWindow.fileSystem.hasWork: the window client's world assets still loading (`client_assets_loading`)
    fn file_system_has_work(&self) -> bool {
        self.client_assets_loading
    }
    fn joypad_a_pressed(&self) -> bool {
        false
    }

    // Core
    fn game_save_world(&self) -> String {
        self.save_world()
    }
    fn set_game_save_world(&mut self, name: &str) {
        self.lm.statics.state.game.borrow_mut().game_save_world = name.to_string();
    }
    fn game_mode(&self) -> String {
        self.lm.statics.state.game.borrow().game_mode.clone()
    }
    fn set_game_mode(&mut self, mode: &str) {
        self.lm.statics.state.game.borrow_mut().game_mode = mode.to_string();
    }
    fn tutorial(&self) -> bool {
        false
    }
    fn debug(&self) -> bool {
        false
    }
    fn no_save(&self) -> bool {
        true
    }
    /// zombie.core.Core.initFBOs. The window client always draws to textures it makes itself (wgpu), so
    /// `offscreenBuffer`'s are taken as made; the zoom it sets lasts until the world scene's own (`follow_view`).
    fn init_fbos(&mut self) {
        let zoom = super::exposed_methods::core(&self.lm.statics)
            .options
            .borrow()
            .get("optionZoom")
            .bool_value();
        let line = self.loading.frame_buffers.init_fbos(
            &mut self.lm.statics.state.offscreen_buffer.borrow_mut(),
            zoom,
            true,
        );
        println!("{line}");
    }
    /// zombie.core.Core.initShaders: SceneShaderStore.initShaders, then IsoPuddles.getInstance and
    /// IsoWater.getInstance.
    fn init_shaders(&mut self) {
        for (class, name) in SCENE_SHADERS {
            self.world_shader(class, name);
        }
        self.iso_puddles_instance();
        self.iso_water_instance();
    }
    /// zombie.core.Core.setInitialSize: `initialHeight = height; initialWidth = width` (Core's int screen size, here
    /// the headless 1280x720 the port measures with).
    fn set_initial_size(&mut self) {
        let (w, h) = super::exposed_methods::core_size(&self.lm.statics);
        self.world_load.core_initial_size = (w as f32, h as f32);
    }
    fn server(&self) -> bool {
        false
    }

    // files
    fn current_save_dir(&self) -> String {
        let sep = std::path::MAIN_SEPARATOR;
        format!(
            "{}{sep}Saves{sep}{}{sep}{}",
            GameLoadingHost::cache_dir(self),
            GameLoadingHost::game_mode(self),
            self.save_world()
        )
    }
    fn file_in_current_save(&self, name: &str) -> PathBuf {
        PathBuf::from(self.current_save_dir()).join(name)
    }
    fn file_name_in_current_save(&self, name: &str) -> String {
        self.file_in_current_save(name)
            .to_string_lossy()
            .into_owned()
    }
    fn cache_dir(&self) -> String {
        self.lm
            .statics
            .cache_dir
            .borrow()
            .clone()
            .unwrap_or_default()
    }
    fn ensure_subdirectories_exist(&mut self, _dir: &str) {}
    fn world(&self) -> String {
        self.save_world()
    }
    fn delete_save(&mut self, _name: &str) {
        self.not_ported("Lua.LuaManager.GlobalObject.deleteSave");
    }
    fn create_world(&mut self, _name: &str) {
        self.not_ported("Lua.LuaManager.GlobalObject.createWorld");
    }

    // text
    fn get_text(&self, key: &str, _args: &[i32]) -> String {
        // the only caller with arguments is the multiplayer port warning
        self.lm
            .statics
            .state
            .client
            .borrow()
            .as_ref()
            .and_then(|c| c.translator.borrow_mut().get_text(key, &[]).ok())
            .unwrap_or_else(|| key.to_string())
    }
    fn ui_keys(&self) -> Vec<String> {
        let client = self.lm.statics.state.client.borrow();
        let Some(c) = client.as_ref() else {
            return Vec::new();
        };
        let translator = c.translator.borrow();
        let Some(ui) = translator.map("UI") else {
            return Vec::new();
        };
        let mut keys: Vec<&str> = ui.keys().map(String::as_str).collect();
        // ponytail: Java's HashMap order by bucket; two tips sharing a bucket may swap (the file order is not kept)
        keys.sort_unstable();
        crate::java::hash_map_order(&keys)
            .into_iter()
            .map(|i| keys[i].to_string())
            .collect()
    }
    fn measure_string_x(&self, font: &str, text: &str) -> i32 {
        let text: Vec<u16> = text.encode_utf16().collect();
        self.with_text(|t| {
            t.measure_string_x(UIFont::from_string(font), Some(&text))
                .ok()
        })
        .flatten()
        .unwrap_or(0)
    }

    // log
    fn log(&mut self, message: &str) {
        println!("{message}");
    }
    fn detailed_info(&mut self, message: &str) {
        println!("{message}");
    }
    fn log_exception(&mut self, error: &str) {
        eprintln!("{error}");
    }

    // world and assets
    fn world_map_images_reset(&mut self) -> Result<(), String> {
        self.lm.statics.state.world_map_images.borrow_mut().reset();
        Ok(())
    }
    fn world_map_visited_reset(&mut self) -> Result<(), String> {
        super::exposed_map_visited::reset(&self.lm.statics);
        Ok(())
    }
    fn release_all_video_textures(&mut self) -> Result<(), String> {
        self.main_screen_state.video_tex = None;
        self.lm.statics.state.video_textures.borrow_mut().clear();
        Ok(())
    }
    fn chunk_map_filenames_clear(&mut self) {
        self.loading.chunk_map_filenames.clear();
    }
    fn load_dir_base(&mut self, dir: &str) -> Result<(), String> {
        self.lm
            .load_dir_base(dir)
            .map_err(|e| format!("LoadDirBase {dir}: {e:?}"))
    }
    /// zombie.Lua.LuaManager.finishChecksum: neither a server nor `GameClient.client`, so it returns before
    /// `NetChecksum.comparer.beginCompare()`; the host's two are constantly false.
    fn finish_checksum(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// zombie.scripting.ScriptManager.LoadedAfterLua
    fn scripts_loaded_after_lua(&mut self) {
        let missing = {
            let client = self.lm.statics.state.client.borrow();
            client
                .as_ref()
                .and_then(|c| c.shared.get())
                .map_or_else(Vec::new, |s| s.scripts.loaded_after_lua())
        };
        for member in missing {
            self.not_ported(member);
        }
    }
    /// zombie.iso.sprite.SkyBox.getInstance: made by the first call. Its GL program and drawing are NOT PORTED.
    fn sky_box_instance(&mut self) {
        if self.loading.sky_box.is_none() {
            let s = &self.lm.statics;
            let perf = super::exposed_methods::core(s)
                .options
                .borrow()
                .get("perfSkyboxNew")
                .int_value();
            let sky_box = SkyBox::new(&mut |name| shared_texture(s, name), perf);
            self.world_shader(ShaderClass::SkyBox, sky_box.effect);
            self.loading.sky_box = Some(sky_box);
        }
    }
    /// zombie.iso.IsoPuddles.getInstance (`iso_puddles`)
    fn iso_puddles_instance(&mut self) {
        let effect = iso_puddles(&self.lm.statics).effect;
        if let Some(effect) = effect {
            self.world_shader(ShaderClass::Puddles, effect);
        }
    }
    /// zombie.iso.IsoWater.getInstance (`iso_water`)
    fn iso_water_instance(&mut self) {
        let effect = iso_water(&self.lm.statics).effect;
        if let Some(effect) = effect {
            self.world_shader(ShaderClass::Water, effect);
        }
    }
    /// IsoChunkMap.CalcChunkWidth on the session's screen size. The World.ChunkMap.* sizes are debug-only options,
    /// false outside `-debug`; reading them in a debug session is NOT PORTED (taken as false).
    fn calc_chunk_width(&mut self) {
        let (w, h) = super::exposed_methods::core_size(&self.lm.statics);
        self.world_load
            .grid
            .borrow_mut()
            .chunks
            .calc_chunk_width([false; 5], w, h);
    }
    fn chunk_grid_width(&self) -> i32 {
        self.world_load.grid.borrow().chunks.chunk_grid_width
    }
    /// zombie.iso.LosUtil.init
    fn los_util_init(&mut self, width: i32, height: i32) {
        self.loading.los_util.init(width, height);
    }
    /// zombie.world.WorldDictionary.setIsNewGame
    fn world_dictionary_set_is_new_game(&mut self, new_game: bool) {
        self.loading.world_dictionary_is_new_game = Some(new_game);
    }
    fn is_loading_clothing_items(&self) -> bool {
        false
    }
    fn debug_outfits(&mut self) {}
    fn is_loading_animations(&self) -> bool {
        false
    }
    fn exec_runtime_animation_scripts(&mut self) {
        self.not_ported("core.skinnedmodel.ModelManager.execRuntimeAnimationScripts");
    }
    /// WorldStreamer.instance.isBusy: the client's prefetched World Streamer worker (`world_streamer_busy`) has not
    /// made its first snapshot yet.
    fn world_streamer_busy(&self) -> bool {
        self.world_streamer_busy
    }

    // input, sound, time, process
    fn mouse_button_down(&self, button: i32) -> bool {
        usize::try_from(button)
            .is_ok_and(|b| self.lm.statics.state.mouse.borrow().is_button_down(b))
    }
    fn key_down_raw(&self, key: i32) -> bool {
        self.key_raw(key)
    }
    fn set_no_events_while_loading(&mut self, _no_events: bool) {}
    /// zombie.SoundManager.Purge: the original's body is empty.
    fn sound_purge(&mut self) {}
    fn set_music_state(&mut self, state: &str) {
        self.music_state(state);
    }
    /// SoundManager.stopMusic (nothing without sound: the DummySoundManager)
    fn stop_music(&mut self, name: &str) {
        if let Some(h) = self.audio() {
            h.system.borrow_mut().stop_music_named(Some(name));
        }
    }
    fn play_ui_sound(&mut self, name: &str) {
        super::sound_host::play_ui_sound(&self.lm.statics, name);
    }
    fn ambient_stream_init(&mut self) {
        // it only sets `initialized`: the ambience updates with the first frame of the world scene
    }
    fn current_time_millis(&self) -> i64 {
        self.lm.platform.current_time_millis.get()
    }
    /// Thread.sleep: nothing waits here; System.currentTimeMillis() moves on by `millis` (exit's fade to black reads it).
    fn sleep(&mut self, millis: i64) {
        self.sleep_ms(millis);
    }
    fn system_exit(&mut self, _code: i32) {
        self.not_ported("System.exit");
    }
    fn start_loader(&mut self) {
        self.loading.start_loader = true;
    }
    fn clear_loader(&mut self) {}

    // Lua and UI
    fn run_queued_events(&mut self) {}
    fn trigger_event(&mut self, name: &str) {
        if let Err(e) = self.fire(name, &[]) {
            eprintln!("{e}");
        }
    }
    /// `LuaEventManager.triggerEvent("OnCreatePlayer", 0, IsoPlayer.players[0])`: the player IsoCell.LoadPlayer made
    /// (nil when none), the opaque IsoPlayer object `getSpecificPlayer(0)` and `getPlayer()` also give: its methods are
    /// NOT PORTED (each call is reported).
    fn trigger_on_create_player(&mut self) {
        use crate::se::krka::kahlua::vm::object::Object;
        let player = self.lm.statics.state.iso_players.borrow()[0]
            .clone()
            .unwrap_or(Object::Nil);
        if let Err(e) = self.fire("OnCreatePlayer", &[Object::Number(0.0), player]) {
            eprintln!("{e}");
        }
    }
    fn lua_event_reset(&mut self) {
        self.not_ported("Lua.LuaEventManager.Reset");
    }
    fn lua_call(&mut self, function: &str) {
        self.not_ported(function);
    }
    fn set_ui_suspend(&mut self, suspend: bool) {
        super::exposed_ui::ui_manager(&self.lm.statics)
            .borrow_mut()
            .suspend = suspend;
    }
    fn use_ui_fbo(&self) -> bool {
        false
    }
    fn set_use_ui_fbo(&mut self, _use_ui_fbo: bool) {}
    fn ui_clear(&mut self) {
        self.not_ported("ui.UIManager.clearArrays");
    }
    /// zombie.ui.UIManager.init: `showPausedMessage`, the UI list cleared (the loading screen's elements go), a new
    /// SpeedControls (`SpeedControls.instance`), `visibleAllUi`; with a player the SpeedControls join the UI list and
    /// UIManager.resize places them (`speed_controls_resize`). NOT PORTED: debugUI, the fade infos, the picked objects,
    /// UIDebugConsole (hidden without the debug mode). The Clock is the host's, drawn after the UI
    /// (`MenuSession::render_clock`), as is the ObjectTooltip.
    fn ui_init(&mut self) {
        let s = self.lm.statics.clone();
        {
            let mut ui = super::exposed_ui::ui_manager(&s).borrow_mut();
            ui.show_paused_message = true;
            ui.ui.clear();
            ui.moodle_ui = None;
        }
        let controls = s.state.client.borrow().clone().map(|client| {
            let mut textures = client.textures.borrow_mut();
            let root = textures.root().to_path_buf();
            let mut load = |name: &str| {
                let t = textures.get_shared_texture(&client.fs, Some(name))?;
                let (w, h) = {
                    let mut tb = t.borrow_mut();
                    (
                        tb.get_width(&root, &mut textures.png_size),
                        tb.get_height(&root, &mut textures.png_size),
                    )
                };
                Some((t, w, h))
            };
            crate::zombie::ui::speed_controls::SpeedControlsObject::new(s.debug, &mut load)
        });
        let has_player = self.world_load.player0.is_some();
        {
            let mut ui = super::exposed_ui::ui_manager(&s).borrow_mut();
            ui.speed.exists = controls.is_some();
            ui.speed_controls = controls
                .clone()
                .map(|c| c as std::rc::Rc<dyn crate::se::krka::kahlua::vm::object::Userdata>);
            ui.visible_all_ui = true;
            if has_player {
                if let Some(c) = &ui.speed_controls {
                    let c = c.clone();
                    ui.ui.push(c);
                }
            }
        }
        if has_player {
            let moodles = super::exposed_moodles_ui::make(&s);
            {
                let mut ui = super::exposed_ui::ui_manager(&s).borrow_mut();
                ui.ui.push(moodles.clone());
                ui.moodle_ui = Some(moodles);
            }
            // UIManager.resize before the host's Clock exists: placed as for a hidden clock at y 10
            super::client_boot::speed_controls_resize(&s, false, 10.0, 0.0, true);
            super::exposed_ui::ui_manager(&self.lm.statics)
                .borrow_mut()
                .fades
                .init();
            self.init_progress_bar();
        }
    }
    fn set_fade_before_ui(&mut self, _player: i32, fade: bool) {
        let mut ui = super::exposed_ui::ui_manager(&self.lm.statics).borrow_mut();
        ui.fades.player_fade_info[0].fade_before_ui = fade;
    }
    fn fade_out(&mut self, _player: i32, seconds: f64) {
        let fps = self.frame_rate().0;
        let mut ui = super::exposed_ui::ui_manager(&self.lm.statics).borrow_mut();
        ui.fades.player_fade_info[0].fade(seconds as i32, true, fps);
    }
    fn set_fade_time(&mut self, _player: i32, time: f64) {
        let mut ui = super::exposed_ui::ui_manager(&self.lm.statics).borrow_mut();
        ui.fades.player_fade_info[0].fade_time = time as i32;
    }
    fn set_current_game_speed(&mut self, speed: i32) {
        super::exposed_game_time::set_current_game_speed(&self.lm.statics, speed);
    }
    fn render_fader(&mut self, fader: &ScreenFader) {
        let (w, h) = super::exposed_methods::core_size(&self.lm.statics);
        self.with_sr(|sr| fader.render(sr, w, h));
    }

    // player: exit's, which a session that never leaves the loading screen does not reach
    fn clear_player(&mut self) {
        self.not_ported("characters.IsoPlayer.setInstance(null)");
    }
    fn camera_follow_player(&mut self) {
        self.not_ported("iso.IsoCamera.SetCharacterToFollow");
    }
    fn safehouse_of_player(&self, _username: &str) -> Option<(i32, i32)> {
        None
    }
    fn set_player_x(&mut self, _x: f32) {}
    fn set_player_y(&mut self, _y: f32) {}
    fn asleep_player_index(&self) -> Option<i32> {
        let p = self.world_load.player0.as_ref()?;
        p.player.borrow().character.asleep.then_some(0)
    }

    // render
    fn screen_width(&self) -> i32 {
        super::exposed_methods::core_size(&self.lm.statics).0
    }
    fn screen_height(&self) -> i32 {
        super::exposed_methods::core_size(&self.lm.statics).1
    }
    // GameTime's InMenu getters leave out the game speed, which is 1 here: the plain ones. The window host does not
    // move fpsMultiplier, so these count frames, not time.
    fn multiplier_in_menu(&self) -> f32 {
        self.game_time().get_multiplier()
    }
    fn time_delta_in_menu(&self) -> f32 {
        self.game_time().get_time_delta()
    }
    fn thirty_fps_multiplier_in_menu(&self) -> f32 {
        self.game_time().get_thirty_fps_multiplier()
    }
    fn font_height(&self, font: &str) -> i32 {
        self.with_text(|t| t.get_font_height(UIFont::from_string(font)).ok())
            .flatten()
            .unwrap_or(0)
    }
    fn line_height(&self, font: &str) -> i32 {
        self.font_height(font)
    }
    fn draw_string(&mut self, font: &str, x: f64, y: f64, text: &str, rgba: [f64; 4]) {
        let text: Vec<u16> = text.encode_utf16().collect();
        self.with_text(|t| {
            self.with_sr(|sr| {
                // Err: no font, which the original throws and every client has
                let _ = t.draw_string(sr, UIFont::from_string(font), (x, y), Some(&text), rgba);
            });
        });
    }
    fn draw_string_centre(&mut self, font: &str, x: f64, y: f64, text: &str, rgba: [f64; 4]) {
        let text: Vec<u16> = text.encode_utf16().collect();
        self.with_text(|t| {
            self.with_sr(|sr| {
                let _ =
                    t.draw_string_centre(sr, UIFont::from_string(font), (x, y), Some(&text), rgba);
            });
        });
    }
    fn render_black_screen(&mut self) {
        self.black_screen();
    }
    fn render_rect(&mut self, [x, y, w, h]: [f32; 4], [r, g, b, a]: [f32; 4]) {
        self.with_sr(|sr| sr.renderi(None, x as i32, y as i32, w as i32, h as i32, r, g, b, a));
    }
    fn shared_texture(&mut self, path: &str) -> Option<(i32, i32)> {
        let c = self.lm.statics.state.client.borrow().clone()?;
        let mut textures = c.textures.borrow_mut();
        let t = textures.get_shared_texture(&c.fs, Some(path))?;
        let root = textures.root().to_path_buf();
        let mut t = t.borrow_mut();
        Some((
            t.get_width(&root, &mut textures.png_size),
            t.get_height(&root, &mut textures.png_size),
        ))
    }
    fn render_texture(&mut self, path: &str, [x, y, w, h]: [i32; 4], alpha: f32) {
        let Some(c) = self.lm.statics.state.client.borrow().clone() else {
            return;
        };
        let t = c
            .textures
            .borrow_mut()
            .get_shared_texture(&c.fs, Some(path));
        self.with_sr(|sr| sr.renderi(t.as_ref(), x, y, w, h, 1.0, 1.0, 1.0, alpha));
    }
    /// AnimatedTextures.getTexture(path), then `isReady()` and `(getWidth(), getHeight())`. The original's asset
    /// loads on a file-system thread, so it is not ready for the first frames; here the file is decoded at once
    /// (PLACEHOLDER for those frames).
    fn animated_texture(&mut self, path: &str) -> Option<(i32, i32)> {
        let t = animated_texture_of(&self.lm, &mut self.loading, path)?;
        t.is_ready().then(|| (t.get_width(), t.get_height()))
    }
    /// AnimatedTexture.render(x, y, w, h, 1, 1, 1, alpha) with System.currentTimeMillis() the session's clock; the
    /// draw is SpriteRenderer.renderi of the frame's Texture.
    fn render_animated_texture(&mut self, path: &str, [x, y, w, h]: [i32; 4], alpha: f32) {
        let now = self.lm.platform.current_time_millis.get();
        let mut sr = self.lm.statics.state.sprite_renderer.borrow_mut();
        let Some(texture) = animated_texture_of(&self.lm, &mut self.loading, path) else {
            return;
        };
        texture.render(
            now,
            [x, y, w, h],
            [1.0, 1.0, 1.0, alpha],
            &mut |t, [x, y, w, h], [r, g, b, a]| sr.renderi(Some(t), x, y, w, h, r, g, b, a),
        );
    }
    /// SandboxOptions.instance.lore.speed.getValue(): the session's SandboxOptions (the load fills it from the save);
    /// its default (2, Fast Shamblers) before any Lua or load made the instance.
    fn zombie_speed(&self) -> i32 {
        let sandbox = self.lm.statics.state.sandbox_options.borrow();
        match sandbox.as_ref() {
            Some(o) => o.0.borrow().get_int("ZombieLore.Speed").unwrap_or(2),
            None => crate::zombie::sandbox_options_table::OPTIONS
                .iter()
                .find(|d| d.name == "ZombieLore.Speed")
                .and_then(|d| match d.kind {
                    crate::zombie::sandbox_options::Kind::Enum { default, .. } => Some(default),
                    _ => None,
                })
                .unwrap_or(2),
        }
    }
    fn rand_next(&mut self, n: i32) -> i32 {
        let client = self.lm.statics.state.client.borrow();
        client
            .as_ref()
            .map_or(0, |c| c.rand_standard.borrow_mut().next(n))
    }
    fn rand_next_bool(&mut self, n: i32) -> bool {
        let client = self.lm.statics.state.client.borrow();
        client
            .as_ref()
            .is_some_and(|c| c.rand_standard.borrow_mut().next_bool(n))
    }
    fn kick_reason(&self) -> Option<String> {
        None
    }
    fn converting_version(&self) -> i32 {
        0
    }
    fn steam_connection(&self) -> bool {
        false
    }
    fn joypad_in_use(&self) -> bool {
        false
    }
    fn controller_button_style(&self) -> i32 {
        1
    }
    fn active_mods_render_ui(&mut self) {}

    // the loading thread, on the game's thread: its waits are one `update`
    fn wait_asset_lock(&mut self, state: &mut GameLoadingState, _lock: i32) {
        state.update(self);
    }
    /// The window client loads its assets between frames: the thread gives the frame back at assetLock2
    fn loader_parks_at_asset_lock2(&self) -> bool {
        self.client_assets_loading
    }
    fn game_mode_cache_dir(&self) -> String {
        let sep = std::path::MAIN_SEPARATOR;
        format!(
            "{}{sep}Saves{sep}{}",
            GameLoadingHost::cache_dir(self),
            GameLoadingHost::game_mode(self)
        )
    }
    /// zombie.vehicles.BaseVehicle.LoadAllVehicleTextures: `load_vehicle_textures` of every vehicle script, in the
    /// ScriptManager's order. The texture flags (compression, 256) are the GL upload's: not kept. Its log line is not
    /// printed: DebugType.Vehicle is off unless a debug config turns it on.
    fn load_all_vehicle_textures(&mut self) -> Result<(), String> {
        let s = &self.lm.statics;
        let without = s
            .state
            .system_disabler
            .borrow()
            .do_vehicles_without_textures;
        let client = s.state.client.borrow().clone();
        let Some(shared) = client.as_ref().and_then(|c| c.shared.get()) else {
            return Ok(());
        };
        self.loading.vehicle_textures = shared
            .scripts
            .vehicles
            .iter()
            .map(|script| {
                let mut get = |name: &str, _flags: i32| shared_texture(s, name);
                (
                    script.get_full_name(),
                    load_vehicle_textures(script, without, &mut get),
                )
            })
            .collect();
        Ok(())
    }
    fn game_loading_request_data(&mut self) -> Result<(), String> {
        self.stub("network.GameClient.GameLoadingRequestData")
    }
    /// `TutorialManager.instance = new TutorialManager()`
    fn new_tutorial_manager(&mut self) -> Result<(), String> {
        self.loading.tutorial = Some(TutorialManager::default());
        Ok(())
    }
    /// `GameTime.setInstance(new GameTime())`; the constructor's `serverTimeShift = 0` and `serverTimeShiftIsSet = false`
    /// are the multiplayer clock's (NOT PORTED).
    fn new_game_time(&mut self) -> Result<(), String> {
        super::exposed_game_time::new_game_time(&self.lm.statics);
        Ok(())
    }
    /// `ClimateManager.setInstance(new ClimateManager())`: the constructor draws from the session's `Rand` and fires
    /// `OnClimateManagerInit`.
    fn new_climate_manager(&mut self) -> Result<(), String> {
        super::world_start::new_climate_manager(self);
        Ok(())
    }
    /// IsoWorld.instance.getSpawnRegion()
    fn spawn_region(&mut self) -> String {
        let game = self.lm.statics.state.game.borrow();
        game.spawn_region.clone().unwrap_or_default()
    }
    /// `IsoWorld.instance = new IsoWorld()`, then `setSpawnRegion(spawnRegion)`: what the port keeps of the old
    /// instance goes back to its initialiser (the lists, the hydro power, the cell, the meta grid, the Lua position,
    /// descriptor and traits, which OnInitWorld gives again). IsoWorld's statics stay.
    fn new_iso_world(&mut self, spawn_region: &str) -> Result<(), String> {
        let old = std::mem::take(&mut self.world_load.world);
        self.world_load.world = crate::zombie::iso::world_init::IsoWorldInit {
            saved_world_version: old.saved_world_version,
            world_x: old.world_x,
            world_y: old.world_y,
            players: old.players,
            s_world_x: old.s_world_x,
            s_world_y: old.s_world_y,
            ..Default::default()
        };
        self.drop_meta_grid();
        let state = &self.lm.statics.state;
        state.character_spawn.borrow_mut().new_iso_world();
        state.game.borrow_mut().spawn_region = Some(spawn_region.to_string());
        Ok(())
    }
    fn test_thread_crash(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn iso_world_init(&mut self) -> Result<(), String> {
        super::world_init_host::iso_world_init(self)
    }
    /// The window client draws the loading screen between the parts: in one go they hold the window for seconds, and
    /// Windows calls it "not responding".
    fn iso_world_init_step(&mut self) -> Result<bool, String> {
        if self.client_assets_loading {
            return super::world_init_host::iso_world_init_step(self);
        }
        self.iso_world_init().map(|()| true)
    }
    fn debug_general(&mut self, message: &str) {
        println!("{message}");
    }
    fn server_global_objects_init(&mut self) -> Result<(), String> {
        self.trigger_event("OnSGlobalObjectSystemInit");
        super::world_init_host::server_global_objects_init(self);
        Ok(())
    }
    fn client_global_objects_init(&mut self) -> Result<(), String> {
        self.trigger_event("OnCGlobalObjectSystemInit");
        Ok(())
    }
    fn object_picker_init(&mut self) -> Result<(), String> {
        // it empties the lists of what the last frame drew under the mouse: the session's screen has none
        Ok(())
    }
    /// zombie.ui.TutorialManager.init: the original's body is empty.
    fn tutorial_init(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn saved_world_version(&self) -> i32 {
        253
    }
    fn save_game(&mut self) -> Result<(), String> {
        self.game_window_save()
    }
    fn init_allowed_chat_icons(&mut self) -> Result<(), String> {
        let state = &self.lm.statics.state;
        if let Some(c) = state.client.borrow().as_ref() {
            let icons = c.textures.borrow().collect_all_icons();
            state.chat_icons.borrow_mut().init_allowed_chat_icons(icons);
        }
        Ok(())
    }
    fn chat_manager_init(&mut self) -> Result<(), String> {
        // IsoPlayer.username's first value: IngameState.enter names the player after this
        let mut chat = self.lm.statics.state.chat_manager.borrow_mut();
        chat.init_single_player("Bob");
        Ok(())
    }
    fn start_loading_physics_meshes(&mut self) -> Result<(), String> {
        self.stub("core.physics.Bullet.startLoadingPhysicsMeshes")
    }
    /// Texture.getSharedTexture(path[, flags]): the texture enters the shared table. The flags are TextureID's (how the
    /// image goes to GL), which the port's textures do not carry.
    fn load_texture(&mut self, path: &str, _flags: Option<i32>) -> Result<(), String> {
        let client = self.lm.statics.state.client.borrow().clone();
        if let Some(c) = client {
            c.textures
                .borrow_mut()
                .get_shared_texture(&c.fs, Some(path));
        }
        Ok(())
    }
    fn take_game_loading_string(&mut self) -> Option<String> {
        self.world_load.start.game_loading_string.take()
    }
    fn fbo_game_loaded(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn init_physics_meshes(&mut self) -> Result<(), String> {
        self.stub("core.physics.Bullet.initPhysicsMeshes")
    }
    /// RBTableStoryBase.initStories fills the list of the stories and their weights: a constant here (`table_stories`)
    fn init_table_stories(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn visit_players_on_game_loading(&mut self) -> Result<(), String> {
        self.stub("savefile.PlayerDBHelper.visitPlayers")
    }

    // mods and sandbox: exit's
    /// zombie.modding.ActiveMods.getById("currentGame").checkMissingMods()
    fn check_missing_mods(&mut self) {
        super::exposed_mods::check_current_game(&self.lm.statics, false);
    }
    fn check_missing_maps(&mut self) {
        super::exposed_mods::check_current_game(&self.lm.statics, true);
    }
    /// zombie.modding.ActiveMods.setLoadedMods(ActiveMods.getById("currentGame"))
    fn set_loaded_mods(&mut self) {
        let mut all = super::exposed_mods::active_mods(&self.lm.statics);
        if let Ok(i) = all.get_by_id("currentGame") {
            all.set_loaded_mods(i);
        }
    }
    /// zombie.modding.ActiveModsFile.write(path, ActiveMods.getById("currentGame")): the save's `mods.txt`, which
    /// MainScreen.checkSaveFile reads through getSaveInfo (`saveInfo.activeMods`) when Continue is clicked. Written
    /// although this host's `no_save` is true: that flag stands in for the stubbed save directory set-up, while the
    /// client writes the save itself (`new_game_save.rs`), as the original does with `Core.isNoSave()` false. The save
    /// folder is created first in case the client has not written it yet.
    fn write_mods_file(&mut self, path: &str) {
        let list = {
            let mut all = super::exposed_mods::active_mods(&self.lm.statics);
            match all.get_by_id("currentGame") {
                Ok(i) => all.get(i).clone(),
                Err(_) => return,
            }
        };
        if let Some(dir) = std::path::Path::new(path).parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if !crate::zombie::modding::active_mods_file::write(path, &list) {
            self.not_ported(&format!("modding.ActiveModsFile.write failed: {path}"));
        }
    }
    fn sandbox_options(&self) -> Vec<(String, String)> {
        Vec::new()
    }
}

/// The loading thread's `run`, on the caller's thread (the state is lent out so it can borrow the session).
pub(super) fn run_loader_if_started(s: &mut MenuSession) {
    if std::mem::take(&mut s.loading.start_loader) {
        let mut state = std::mem::take(&mut s.loading.game);
        state.run_loader(s);
        if !state.loader_in_world_init {
            s.lend_meta_grid();
        }
        s.loading.game = state;
    }
}
