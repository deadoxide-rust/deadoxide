//! The client's way to the main menu on the port, for a host with a window: GameWindow.init (the startup, LuaManager
//! init, initShared, LoadDirBase of shared and client), the boot events (ZomboidGlobals.Load, OnLoadSoundBanks,
//! GameWindow.enter, OnGameBoot), then one UI frame per call; the frame runs GameWindow's states.update between
//! UIManager.update and the render over GameWindow.init's state list: the TISLogoState first (the logos, until they end
//! or a click or key skips them), then the TermsOfServiceState (its enter fires OnGameStateEnter) until its Lua says
//! `exit`, then the MainScreenState (OnMainMenuEnter). The steps `pz-dump luagame`/`menudraw` run for the oracles (which fire
//! OnMainMenuEnter right after OnGameStateEnter, as their probes do), without the probes' pinned clock (the
//! `Calendar.getInstance()` the menu reads is the platform's `current_time_millis`); what the port does not have yet
//! fails inside the event's protected call.
//!
//! Not the original's frame loop: GameWindow.frameStep, the wall clock and the render thread are not ported; `frame`
//! is UIManager.update, the two states' update, the render state's prePopulating and UIManager.render.
use std::path::Path;
use std::rc::Rc;

use super::exposed_boot::TermsOfServiceStateObject;
use super::lua_manager::LuaManager;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::core::core_options::{CoreOptions, Opt};
use crate::zombie::core::sprite_renderer::{GenericSpriteRenderState, SpriteRenderer};
use crate::zombie::core::textures::video_texture::VideoTexture;
use crate::zombie::game_states::game_loading_state::GameLoadingState;
use crate::zombie::game_states::game_state_machine::{GameStateMachine, GameStates, StateAction};
use crate::zombie::game_states::loading_queue_state::LoadingQueueRedirect;
use crate::zombie::game_states::terms_of_service_state::{Frame, TermsOfServiceState};
use crate::zombie::game_window::{ClientStartup, StartupMods, StartupOptions};

/// The preview mode's Lua (NOT the original's behaviour, never used by the oracles): every global class table's
/// `create` (but MainScreen's) runs protected, so a sub-screen whose `create` reaches something not ported yet stays
/// half-built and `MainScreen:instantiate` goes on to the main menu; each failure is kept in `PreviewErrors`.
const PREVIEW_SHIM: &str = r#"
PreviewErrors = {}
local wrapped = {}
for k, v in pairs(_G) do
  if type(v) == "table" and k ~= "MainScreen" and type(rawget(v, "create")) == "function" then
    wrapped[k] = v
  end
end
for k, v in pairs(wrapped) do
  local orig = rawget(v, "create")
  rawset(v, "create", function(self, ...)
    local ok, err = pcall(orig, self, ...)
    if not ok then table.insert(PreviewErrors, k .. ":create: " .. tostring(err)) end
  end)
end
"#;

/// GameWindow.init's states, as the GameStateMachine's handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuState {
    TisLogo,
    TermsOfService,
    MainScreen,
    LoadingQueue,
    GameLoading,
    Ingame,
}

/// A booted client Lua state at the main menu.
pub struct MenuSession {
    pub lm: LuaManager,
    /// What GameWindow.InitDisplay's Core.init asks of the display (`boot_with_display`; None without it)
    pub display: Option<DisplayRequest>,
    pub tos: Rc<TermsOfServiceStateObject>,
    /// The protected-call failures of the boot events, `<event>: <message>` (a debugging aid for the host; a frame
    /// that enters the MainScreenState adds OnMainMenuEnter's).
    pub boot_errors: Vec<String>,
    /// The TISLogoState while it is GameStateMachine.current (None once it gave Continue)
    pub tis_logo: Option<crate::zombie::game_states::tis_logo_state::TISLogoState>,
    /// GameWindow.states
    pub states: GameStateMachine<MenuState>,
    preview: bool,
    /// System.currentTimeMillis() at boot; `mouse` moves the clock on by the host's elapsed time.
    clock_ms: i64,
    /// The MainScreenState's render fields (its background and screen fader)
    pub main_screen_state: crate::zombie::game_states::main_screen_state::MainScreenState,
    /// The LoadingQueueState and the GameLoadingState (loading_host)
    pub loading: super::loading_host::Loading,
    /// What IsoWorld.init built (world_init_host)
    pub world_load: super::world_init_host::WorldLoad,
    /// WorldStreamer.instance.isBusy as the client reports it: its World Streamer worker was started when the
    /// loading screen got its player and has not made the world's first snapshot yet. GameLoadingState.update
    /// stays in the loading screen (after the click) while it is set.
    pub world_streamer_busy: bool,
    /// GameWindow.fileSystem.hasWork as the window client reports it: it loads the world scene's assets (scene, player
    /// animations, renderer, Lua UI) between loading-screen frames, as the original's asset threads do while the
    /// GameLoadingThread waits at `assetLock2`. While set, that thread is parked there (GameLoadingState.loader_parked)
    /// and "click to start" does not show. False everywhere else (shots, oracles): the thread runs straight through.
    pub client_assets_loading: bool,
    /// Core.uiRenderAccumulator and Core.uiRenderThisFrame in the game: false when the last frame did not draw the UI
    /// (its sprite list is empty and the picture before it stays)
    pub ui_render_accumulator: f32,
    pub ui_render_this_frame: bool,
    /// The loading screen was clicked through after a load that read a player: where the window client's world scene
    /// starts (the IngameState is made then, see ingame_host)
    pub world_start: Option<super::world_init_host::WorldStart>,
    /// The IngameState while it is current (ingame_host)
    pub ingame: Option<crate::zombie::game_states::ingame_state::IngameState>,
    /// The sounds GameTime.update asked for, for the world scene to make
    pub meta_sounds: Vec<super::ingame_time::MetaSoundRequest>,
    /// What the IngameState's last frame asked the window host to do (ingame_host)
    pub ingame_frame: super::ingame_host::IngameFrame,
    /// The Lua errors and logged exceptions of the IngameState's calls, each once (a per-tick event would repeat them)
    pub ingame_errors: std::collections::BTreeSet<String>,
    /// The milliseconds the port's `Thread.sleep`s moved System.currentTimeMillis() on (added to the host's clock)
    pub(super) slept_ms: i64,
}

impl Drop for MenuSession {
    fn drop(&mut self) {
        self.lm.release();
    }
}

/// GameWindow.InitDisplay's outcome before LuaManager.init: Core's options, PerformanceSettings, what the startup reads
/// of them and what Core.init asks of the display.
struct InitDisplay {
    options: CoreOptions,
    performance: crate::zombie::core::performance_settings::PerformanceSettings,
    startup: crate::zombie::game_window::StartupOptions,
    request: DisplayRequest,
    log: Vec<String>,
}

/// zombie.GameWindow.InitDisplay, as far as the options and Core's screen size go: `Core.loadOptions` over
/// `<cache dir>/options.ini` (the options, `Core.width/height` from its `width` / `height`, saveOptions writing the file
/// back); with no file, `Core.setFullScreen(true)` and `Core.init` at the desktop's display mode (`desktop`), the
/// language option from `user.language` upper-cased, then saveOptions. `initOptionsINI`'s width/height (the widest mode
/// under the primary monitor's work area) never reach the file: Core.init's display size replaces them before
/// saveOptions; its other steps (the My Documents folder, the mods copy, azerty, the zoom levels) are NOT PORTED.
/// `user.language` is the Translator's (PLACEHOLDER "en").
fn init_display(cache: &Path, desktop: (i32, i32)) -> InitDisplay {
    use crate::zombie::core::core_options::{LoadState, SaveContext};
    let user_language = crate::zombie::core::translator::Translator::default_user_language();
    let mut options = CoreOptions::new();
    let mut st = LoadState::new(&user_language);
    let mut log = Vec::new();
    let loaded = options.load_options(&mut st, cache, false, &mut log);
    let (width, height) = if loaded {
        (st.width, st.height)
    } else {
        if let Opt::Bool(b) = options.get_mut("fullScreen") {
            b.value = true;
        }
        options
            .get_mut("optionLanguageName")
            .parse(&crate::java::to_upper_case(&user_language), &mut log);
        let ctx = SaveContext {
            file_version: 8,
            screen_width: desktop.0,
            screen_height: desktop.1,
            performance: &st.performance,
            os_x: false,
            active_controller_guids: &[],
        };
        options.save_options(&ctx, &cache.join("options.ini"), &mut log);
        desktop
    };
    let bool_of = |o: &CoreOptions, f: &str| matches!(o.get(f), Opt::Bool(b) if b.value);
    let startup = crate::zombie::game_window::StartupOptions {
        font_size: options.get("optionFontSize").int_value(),
        screen_height: height,
        dyslexic_font: bool_of(&options, "optionEnableDyslexicFont"),
        language_name: Some(options.get("optionLanguageName").str_value().to_string()),
    };
    let request = DisplayRequest {
        width,
        height,
        fullscreen: bool_of(&options, "fullScreen"),
        borderless: bool_of(&options, "optionBorderlessWindow"),
    };
    InitDisplay {
        options,
        performance: st.performance,
        startup,
        request,
        log: log
            .into_iter()
            .map(|l| format!("options.ini: {l}"))
            .collect(),
    }
}

/// Display.getDesktopDisplayMode and Display.getAvailableDisplayModes (the primary monitor's, from the window client).
#[derive(Clone, Debug)]
pub struct DisplayModes {
    pub desktop: crate::zombie::core::display_mode::DisplayMode,
    pub modes: Vec<crate::zombie::core::display_mode::DisplayMode>,
}

/// What GameWindow.InitDisplay's Core.init asks of the display (Core.setDisplayModeInternal's arguments and the
/// `borderless` option it reads).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayRequest {
    pub width: i32,
    pub height: i32,
    pub fullscreen: bool,
    pub borderless: bool,
}

impl MenuSession {
    /// What the window client's world scene takes over from this load instead of making it again: ScriptManager.instance
    /// and IsoWorld.metaGrid as the load left them (CreateStep1/2 over the session's `Rand`, the save's basements,
    /// `map_meta.bin`, zones, metacells, and the rooms and buildings its World Streamer chunk loads made). The scripts are
    /// the same instance; the grid is a copy: the IngameState under the scene keeps its own. None before GameWindow.initShared or CreateStep1.
    pub fn world_for_scene(
        &self,
    ) -> Option<(
        std::sync::Arc<crate::zombie::scripting::script_manager::ScriptManager>,
        crate::zombie::iso::iso_meta_grid::IsoMetaGrid,
    )> {
        let lent = self.lm.statics.state.map_zones.borrow().grid.clone();
        let grid = lent.or_else(|| self.world_load.meta_grid.clone())?;
        let client = self.lm.statics.state.client.borrow().clone()?;
        let scripts = client.shared.get()?.scripts.clone();
        Some((scripts, grid))
    }

    /// GameWindow.init and the boot events, with `cache_dir` as ZomboidFileSystem's cache dir (`-cachedir`) and
    /// `clock_ms` as what System.currentTimeMillis() reads (the host's wall clock: the menu's `Calendar.getInstance()`
    /// and `os.time`). `preview`: NOT the original, a look at the menu before it is all ported (see PREVIEW_SHIM).
    pub fn boot(
        root: &Path,
        cache_dir: &str,
        clock_ms: i64,
        preview: bool,
    ) -> Result<MenuSession, String> {
        MenuSession::boot_with_display(root, cache_dir, clock_ms, preview, None)
    }

    /// `boot` with GameWindow.InitDisplay first when `display` (Display.getDesktopDisplayMode and
    /// getAvailableDisplayModes of the primary monitor) is given: the options
    /// and Core's screen size (`init_display`) before the startup's fonts and LuaManager.init, as the original's
    /// order has them; `display` then holds what Core.init asks of the window. With None, the startup runs as with
    /// no options.ini at Core's 1280 x 720 and options.ini is neither read nor written (the oracles' sessions).
    pub fn boot_with_display(
        root: &Path,
        cache_dir: &str,
        clock_ms: i64,
        preview: bool,
        display: Option<DisplayModes>,
    ) -> Result<MenuSession, String> {
        let mut boot = MenuBoot::new(root, cache_dir, clock_ms, preview, display);
        loop {
            if let Some(session) = boot.step()? {
                return Ok(session);
            }
        }
    }

    /// The end of `boot_with_display`, once LuaManager.init has loaded the shared and client Lua.
    fn boot_finish(
        lm: LuaManager,
        root: &Path,
        clock_ms: i64,
        preview: bool,
        display_request: Option<DisplayRequest>,
        display_errors: Vec<String>,
    ) -> Result<MenuSession, String> {
        let tos = Rc::new(TermsOfServiceStateObject::default());
        let mut s = MenuSession {
            lm,
            tos,
            boot_errors: Vec::new(),
            tis_logo: None,
            states: Default::default(),
            preview,
            clock_ms,
            main_screen_state: Default::default(),
            loading: Default::default(),
            world_load: Default::default(),
            world_streamer_busy: false,
            client_assets_loading: false,
            ui_render_accumulator: 0.0,
            ui_render_this_frame: true,
            world_start: None,
            ingame: None,
            meta_sounds: Vec::new(),
            ingame_frame: Default::default(),
            ingame_errors: Default::default(),
            slept_ms: 0,
            display: display_request,
        };
        s.boot_errors.extend(display_errors);
        s.lm.statics
            .state
            .zomboid_globals
            .borrow_mut()
            .load(&s.lm.env)
            .map_err(|e| format!("ZomboidGlobals.Load: {e:?}"))?;
        s.fire("OnLoadSoundBanks", &[])?;
        super::exposed_game::enter(&s.lm.statics).map_err(|e| format!("enter: {e}"))?;
        // zombie.network.CoopMaster.register: only the menu folder queries, no server process.
        s.run_lua("CoopServer = CoopServer or {}; function CoopServer:getServerSaveFolder(name) return sanitizeWorldName(name) end; function CoopServer:getPlayerSaveFolder(name) return sanitizeWorldName(name .. '_player') end")?;
        s.fire("OnGameBoot", &[])?;
        // GameWindow.init's `states.add(new TISLogoState())` (Core.debug is off): its LogoElements' getSharedTexture
        let logo = s.lm.statics.state.client.borrow().as_ref().map(|c| {
            let mut textures = c.textures.borrow_mut();
            crate::zombie::game_states::tis_logo_state::TISLogoState::new(
                &mut textures,
                &c.fs,
                root,
            )
        });
        s.tis_logo = logo;
        // GameWindow.init's state list (no client, no logos)
        if s.tis_logo.is_some() {
            s.states.states.push(MenuState::TisLogo);
            s.states.loop_to_state = 1;
        }
        s.states
            .states
            .extend([MenuState::TermsOfService, MenuState::MainScreen]);
        // the render thread's texture loads, done by the time the first frame shows
        if let Some(c) = s.lm.statics.state.client.borrow().as_ref() {
            c.textures.borrow_mut().finish_loading();
        }
        s.load_font_images(root);
        Ok(s)
    }

    /// `Core.width` / `Core.height` (Core.getScreenWidth / getScreenHeight).
    pub fn core_size(&self) -> (i32, i32) {
        super::exposed_methods::core_size(&self.lm.statics)
    }

    /// Core.init's `Core.width = Display.getWidth(); Core.height = Display.getHeight()`: the size the display took.
    pub fn set_initial_screen_size(&self, width: i32, height: i32) {
        let core = super::exposed_methods::core(&self.lm.statics);
        core.width.set(width);
        core.height.set(height);
    }

    /// GameWindow.frameStep's `Core.getInstance().setScreenSize(RenderThread.getDisplayWidth(), getDisplayHeight())`
    /// (each frame, after `logic()`): the window's size as it is now. Returns Core's log lines (the size change, an
    /// OnResolutionChange callback's error).
    pub fn set_screen_size(&mut self, width: i32, height: i32) -> Vec<String> {
        super::exposed_methods::set_screen_size(
            &self.lm.statics,
            &mut self.lm.thread,
            width,
            height,
        )
    }

    /// Core's display log lines since the last call (setDisplayModeInternal, setScreenSize, OnResolutionChange errors).
    pub fn take_display_log(&self) -> Vec<String> {
        std::mem::take(
            &mut *super::exposed_methods::core(&self.lm.statics)
                .display
                .log
                .borrow_mut(),
        )
    }

    /// The Core.setDisplayMode calls the window has yet to carry out, oldest first (see DisplayHost).
    pub fn take_display_requests(&self) -> Vec<DisplayRequest> {
        std::mem::take(
            &mut *super::exposed_methods::core(&self.lm.statics)
                .display
                .pending
                .borrow_mut(),
        )
    }

    /// GameWindow.states.update / .render (the machine is lent out so its states can borrow the session).
    fn with_states(
        &mut self,
        f: impl FnOnce(&mut GameStateMachine<MenuState>, &mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut states = std::mem::take(&mut self.states);
        let r = f(&mut states, self);
        self.states = states;
        r
    }

    /// the render thread's texture loads, done by the time the next frame shows
    pub(super) fn finish_textures(&self) {
        if let Some(c) = self.lm.statics.state.client.borrow().as_ref() {
            c.textures.borrow_mut().finish_loading();
        }
    }

    /// GameTime.getInstance() (a default GameTime when the singleton is not there)
    pub(super) fn game_time(&self) -> crate::zombie::game_time::GameTime {
        match super::exposed_methods::singleton(
            &self.lm.statics,
            super::exposer::class_named("zombie.GameTime"),
        ) {
            Object::Userdata(u) => u
                .as_any()
                .downcast_ref::<super::exposed_game_time::GameTimeObject>()
                .map(|g| g.0.borrow().clone())
                .unwrap_or_default(),
            _ => Default::default(),
        }
    }

    /// `forceChangeState(LoadingQueueState.new())`: from the menu's Lua, or forced by the host (`--loading`).
    pub fn start_loading(&mut self) {
        self.states.force_next_state(Some(MenuState::LoadingQueue));
    }

    /// Where the world opens, once the loading screen's IsoWorld.init read the player or placed the new one (the
    /// GameLoadingThread is then at `assetLock2` or done) and before the click that ends it: what `world_start` will
    /// hold, so the client can load the world scene on it while the loading screen is still up. None once the click
    /// made `world_start`.
    pub fn world_prefetch_start(&self) -> Option<super::world_init_host::WorldStart> {
        use super::super::game_states::game_loading_state::GameLoadingHost;
        let game = &self.loading.game;
        if self.world_start.is_some() || !(game.player_created || game.loader_parked) {
            return None;
        }
        let Some(p) = self.world_load.player.as_ref() else {
            return self.new_game_start();
        };
        Some(super::world_init_host::WorldStart {
            save_dir: std::path::PathBuf::from(GameLoadingHost::current_save_dir(self)),
            game_map: self.lm.statics.state.game.borrow().game_map.clone(),
            game_time: self.game_time(),
            x: p.x,
            y: p.y,
            z: p.z,
            character: None,
            sandbox_bin: None,
        })
    }

    /// `WorldStart` of the character the menu made, on the square OnInitWorld chose.
    fn new_game_start(&self) -> Option<super::world_init_host::WorldStart> {
        use super::super::game_states::game_loading_state::GameLoadingHost;
        let state = &self.lm.statics.state;
        let pending = state.character_spawn.borrow();
        let [Some(x), Some(y), Some(z)] = pending.position else {
            return None;
        };
        let character = pending.selected.clone()?;
        Some(super::world_init_host::WorldStart {
            save_dir: std::path::PathBuf::from(GameLoadingHost::current_save_dir(self)),
            game_map: state.game.borrow().game_map.clone(),
            game_time: self.game_time(),
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
            z: z as f32,
            character: Some(character),
            sandbox_bin: (state.sandbox_options.borrow().as_ref()).map(|o| o.0.borrow().save()),
        })
    }

    /// GameStateMachine.current is the LoadingQueueState or the GameLoadingState (the host's frame timing)
    pub fn loading_screen_up(&self) -> bool {
        matches!(
            self.states.current,
            Some(MenuState::LoadingQueue | MenuState::GameLoading)
        )
    }

    /// The logo state ended (GameStateMachine.current is no longer the TISLogoState)
    pub fn in_logo(&self) -> bool {
        self.tis_logo.is_some()
    }

    /// zombie.gameStates.TISLogoState.render (zombie::game_states::tis_logo_state).
    fn tis_logo_render(&mut self) -> Result<(), String> {
        let (core_w, core_h) = super::exposed_methods::core_size(&self.lm.statics);
        use crate::zombie::game_states::tis_logo_state::LogoFrame;
        let s = self.lm.statics.clone();
        let client = s
            .state
            .client
            .borrow()
            .clone()
            .ok_or("TISLogoState.render: no client")?;
        let tm = super::exposed_methods::singleton(
            &s,
            super::exposer::class_named("zombie.ui.TextManager"),
        );
        let Object::Userdata(u) = tm else {
            return Err("TISLogoState.render: no TextManager".into());
        };
        let text = u
            .as_any()
            .downcast_ref::<super::exposed_client::TextManagerObject>()
            .ok_or("TISLogoState.render: no TextManager")?;
        let text = text.0.borrow();
        let mut textures = client.textures.borrow_mut();
        let root = textures.root().to_path_buf();
        let mut sr = s.state.sprite_renderer.borrow_mut();
        // TextManager.DrawStringCentre(double x, double y, String, r, g, b, a) on the default font
        let mut centre = |sr: &mut SpriteRenderer, x: f64, y: f64, line: &str, alpha: f32| {
            if let Some(font) = &text.font {
                let line: Vec<u16> = line.encode_utf16().collect();
                let font = font.borrow();
                let x = x - f64::from(font.get_width(&line) / 2);
                font.draw_string(sr, x as f32, y as f32, &line, 1.0, 1.0, 1.0, alpha);
            }
        };
        if let Some(t) = self.tis_logo.as_mut() {
            t.render(&mut LogoFrame {
                sr: &mut sr,
                draw_string_centre: &mut centre,
                screen_w: core_w,
                screen_h: core_h,
                root: &root,
                png: &mut textures.png_size,
            });
        }
        Ok(())
    }

    /// The options of Core.getInstance(), the ones the options screen changes.
    fn core_options<R>(&self, f: impl FnOnce(&mut CoreOptions) -> R) -> R {
        let core = super::exposed_methods::core(&self.lm.statics);
        let mut options = core.options.borrow_mut();
        f(&mut options)
    }

    /// A boolean Core option (`Core.getInstance().getOptionLockCursorToWindow()` and its kind) as it stands now.
    pub fn core_option_bool(&self, field: &str) -> bool {
        self.core_options(|o| matches!(o.get(field), Opt::Bool(x) if x.value))
    }

    /// An integer Core option (`getOptionClockSize`, `getOptionClockFormat`) as it stands now.
    pub fn core_option_int(&self, field: &str) -> i32 {
        self.core_options(|o| match o.get(field) {
            Opt::Int(x) => x.value,
            _ => 0,
        })
    }

    /// A Core option as options.ini has it (`getValueAsString`).
    pub fn core_option_text(&self, field: &str) -> String {
        self.core_options(|o| o.get(field).value_as_string())
    }

    /// Core.keyMaps: the bindings of the options screen.
    pub fn key_maps(&self) -> crate::zombie::core::core::KeyMaps {
        super::exposed_methods::core(&self.lm.statics)
            .key_maps
            .borrow()
            .clone()
    }

    /// The zoom and the camera of the world scene's last frame, for `Core.getZoom` and `screenToIsoX`.
    pub fn follow_view(
        &self,
        zoom: crate::zombie::core::textures::multi_texture_fbo2::MultiTextureFbo2,
        camera: crate::zombie::iso::player_camera::PlayerCamera,
    ) {
        *self.lm.statics.state.offscreen_buffer.borrow_mut() = zoom;
        *self.lm.statics.state.camera.borrow_mut() = Some(camera);
    }

    /// `PerformanceSettings.getLockFPS` and `isFramerateUncapped`.
    pub fn frame_rate(&self) -> (i32, bool) {
        let p = self.lm.statics.state.performance_settings.borrow();
        (p.lock_fps, p.uncapped_fps)
    }

    /// zombie.ui.Clock.render into the frame's sprite list (UIManager.render draws the Clock after the UI elements):
    /// the client's textures and file system are the ones the Lua UI uses.
    pub fn render_clock(
        &mut self,
        clock: &mut crate::zombie::ui::clock::Clock,
        env: &crate::zombie::ui::clock::ClockEnv,
    ) {
        let Some(client) = self.lm.statics.state.client.borrow().clone() else {
            return;
        };
        let mut textures = client.textures.borrow_mut();
        let mut tx = crate::zombie::ui::clock::ClockTextures {
            textures: &mut textures,
            fs: &client.fs,
        };
        clock.render(
            env,
            &mut tx,
            &mut self.lm.statics.state.sprite_renderer.borrow_mut(),
        );
    }

    /// zombie.gameStates.MainScreenState.enter: video effects off under 8 GiB, the fields and the PZ_Logo element
    /// (loaded with TextureID.useFiltering), OnMainMenuEnter, `instance`. Left out: `GameClient.client = false` (the
    /// port has no GameClient) and the music state (SoundManager is the DummySoundManager, which does nothing).
    fn main_screen_enter(&mut self) -> Result<(), String> {
        let (core_w, core_h) = super::exposed_methods::core_size(&self.lm.statics);
        let s = self.lm.statics.clone();
        let (mut logo_w, mut logo_h) = (0, 0);
        s.state.use_texture_filtering.set(true);
        if let Some(c) = s.state.client.borrow().as_ref() {
            let mut textures = c.textures.borrow_mut();
            if let Some(t) = textures.get_shared_texture(&c.fs, Some("media/ui/PZ_Logo.png")) {
                let root = textures.root().to_path_buf();
                let mut t = t.borrow_mut();
                logo_w = t.get_width(&root, &mut textures.png_size);
                logo_h = t.get_height(&root, &mut textures.png_size);
            }
        }
        s.state.use_texture_filtering.set(false);
        self.main_screen_state.enter(core_w, core_h, logo_w, logo_h);
        self.fire("OnMainMenuEnter", &[])?;
        *s.main_screen_state.borrow_mut() =
            Object::Userdata(Rc::new(super::exposed_game_time::MainScreenStateObject));
        Ok(())
    }

    /// zombie.gameStates.MainScreenState.update (zombie::game_states::main_screen_state) with the client's OnFETick.
    /// Left out: DebugFileWatcher.update, ZomboidFileSystem.update and Core.CheckDelayResetLua.
    fn main_screen_update(&mut self) -> Result<StateAction, String> {
        let (core_w, core_h) = super::exposed_methods::core_size(&self.lm.statics);
        let mut state = std::mem::take(&mut self.main_screen_state);
        let mut fired = Ok(());
        let action = state.update(core_w, core_h, || {
            fired = self.fire("OnFETick", &[Object::Number(0.0)]);
        });
        self.main_screen_state = state;
        fired.map(|()| action)
    }

    /// zombie.gameStates.MainScreenState.exit: renders while fadeAlpha runs to 1 over 250 ms, then drops the video.
    /// The passes are 33 ms apart on a counted clock (the original sleeps and reads the wall clock) and the host does
    /// not present them. Left out: the textures log line, ServerBrowser (no Steam) and the music calls (the
    /// DummySoundManager's do nothing).
    fn main_screen_exit(&mut self) -> Result<(), String> {
        let env = self.lm.env.clone();
        let mut elapsed = 0;
        loop {
            let done = self.main_screen_state.exit_fade_step(elapsed);
            self.main_screen_render(&env)?;
            if done {
                self.main_screen_state.video_tex = None;
                return Ok(());
            }
            elapsed += 33;
        }
    }

    /// zombie.gameStates.MainScreenState.render: the background, UIManager.render, the screen fader
    /// (zombie::game_states::main_screen_state).
    fn main_screen_render(
        &mut self,
        env: &crate::se::krka::kahlua::vm::object::TableRef,
    ) -> Result<(), String> {
        let (core_w, core_h) = super::exposed_methods::core_size(&self.lm.statics);
        use crate::zombie::game_states::main_screen_state::{BackgroundFrame, BACKGROUND};
        let s = self.lm.statics.clone();
        let client = s
            .state
            .client
            .borrow()
            .clone()
            .ok_or("MainScreenState.render: no client")?;
        let multiplier = match super::exposed_methods::singleton(
            &s,
            super::exposer::class_named("zombie.GameTime"),
        ) {
            Object::Userdata(u) => u
                .as_any()
                .downcast_ref::<super::exposed_game_time::GameTimeObject>()
                .map_or(1.0, |g| g.0.borrow().get_multiplier()),
            _ => 1.0,
        };
        {
            let mut textures = client.textures.borrow_mut();
            let tex = BACKGROUND.map(|n| textures.get_shared_texture(&client.fs, Some(n)));
            let root = textures.root().to_path_buf();
            let frame = BackgroundFrame {
                screen_w: core_w,
                screen_h: core_h,
                multiplier,
                textures: tex,
                root: &root,
                png: &mut textures.png_size,
                now_ms: s.platform.current_time_millis.get(),
            };
            self.main_screen_state.render_before_ui(
                &mut s.state.sprite_renderer.borrow_mut(),
                &mut client.rand_standard.borrow_mut(),
                frame,
            );
        }
        super::exposed_ui::ui_manager_render(&s, env, &mut self.lm.thread)
            .map_err(|e| format!("UIManager.render: {e:?}"))?;
        let now = s.platform.current_time_millis.get();
        let black = super::exposed_ui::ui_manager(&s).borrow().get_black();
        self.main_screen_state.render_after_ui(
            &mut s.state.sprite_renderer.borrow_mut(),
            black.as_ref(),
            core_w,
            core_h,
            now,
        );
        Ok(())
    }

    /// Runs PREVIEW_SHIM in the client's Lua state.
    fn run_preview_shim(&mut self) -> Result<(), String> {
        let files = self.lm.platform.compile_files.borrow().clone();
        let src: Vec<u16> = PREVIEW_SHIM.encode_utf16().collect();
        let c = crate::se::krka::kahlua::luaj::compiler::lua_compiler::loadstring(
            &src,
            Some("preview"),
            self.lm.env.clone(),
            &files,
        )
        .map_err(|e| format!("preview shim: {e:?}"))?;
        self.lm
            .thread
            .pcall_args(&Object::Closure(c), &[])
            .map_err(|e| format!("preview shim: {e:?}"))?;
        Ok(())
    }

    /// Runs `src` in the client's Lua state (tests: what a button's Lua does); `Err` is the Lua error.
    pub fn run_lua(&mut self, src: &str) -> Result<(), String> {
        let files = self.lm.platform.compile_files.borrow().clone();
        let src: Vec<u16> = src.encode_utf16().collect();
        let c = crate::se::krka::kahlua::luaj::compiler::lua_compiler::loadstring(
            &src,
            Some("run_lua"),
            self.lm.env.clone(),
            &files,
        )
        .map_err(|e| format!("{e:?}"))?;
        let r = self
            .lm
            .thread
            .pcall_args(&Object::Closure(c), &[])
            .map_err(|e| format!("{e:?}"))?;
        match r.first() {
            Some(Object::Boolean(true)) => Ok(()),
            _ => Err(r
                .iter()
                .skip(1)
                .map(Object::java_to_string)
                .collect::<Vec<_>>()
                .join("\n")),
        }
    }

    /// The `create` failures the shim kept (`PreviewErrors`), into `boot_errors`.
    fn collect_preview_errors(&mut self) {
        use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
        let Ok(Object::Table(t)) =
            KahluaTableImpl::rawget(&self.lm.env, &Object::str("PreviewErrors"))
        else {
            return;
        };
        let mut i = 1.0;
        while let Ok(o) = KahluaTableImpl::rawget(&t, &Object::Number(i)) {
            if o.is_nil() {
                break;
            }
            self.boot_errors
                .push(format!("preview: {}", o.java_to_string()));
            i += 1.0;
        }
    }

    /// LuaEventManager.triggerEvent through Event.trigger; a callback's failure is kept in `boot_errors`.
    pub fn fire(&mut self, name: &str, params: &[Object]) -> Result<(), String> {
        let e = self
            .lm
            .events
            .add_event(name, &self.lm.env)
            .map_err(|e| format!("{name}: {e:?}"))?;
        let results = e
            .trigger(&mut self.lm.thread, params)
            .map_err(|e| format!("{name}: {e:?}"))?;
        for (_, r) in results {
            if !matches!(r.first(), Some(Object::Boolean(true))) {
                let msg = r.get(1).map(Object::java_to_string).unwrap_or_default();
                let stack = r.get(2).map(Object::java_to_string).unwrap_or_default();
                self.boot_errors.push(format!("{name}: {msg}\n{stack}"));
            }
        }
        Ok(())
    }

    /// TextManager.instance's fonts with their glyph images (AngelCodeFont.init_char_images).
    fn load_font_images(&self, root: &Path) {
        let tm = super::exposed_methods::singleton(
            &self.lm.statics,
            super::exposer::class_named("zombie.ui.TextManager"),
        );
        if let Object::Userdata(u) = tm {
            if let Some(t) = u
                .as_any()
                .downcast_ref::<super::exposed_client::TextManagerObject>()
            {
                t.0.borrow().init_char_images(root);
            }
        }
    }

    /// Mouse.update with the host's cursor (UI pixels), button states and clock (`now_ms`: milliseconds since boot,
    /// which also move System.currentTimeMillis() on: UIManager.render's interval, the menu's `delay`).
    pub fn mouse(&self, x: i32, y: i32, down: [bool; 8], now_ms: i64) {
        self.lm
            .platform
            .current_time_millis
            .set(self.clock_ms + self.slept_ms + now_ms);
        self.lm
            .statics
            .state
            .mouse
            .borrow_mut()
            .set(x, y, down, now_ms);
    }

    /// The host's wheel, in notches (positive away from the user), for the next `mouse`.
    pub fn mouse_wheel(&self, notches: f64) {
        self.lm.statics.state.mouse.borrow_mut().scroll(notches);
    }

    /// KeyboardState's poll with the host's keys down (LWJGL key codes, org::lwjglx::input::key_codes).
    pub fn keyboard(&self, keys_down: &[usize]) {
        self.lm
            .statics
            .state
            .keyboard
            .borrow_mut()
            .set_state(keys_down);
    }

    /// The key events polled with `keyboard`, in order
    pub fn key_events(&self, events: Vec<crate::zombie::input::game_keyboard::KeyEvent>) {
        self.lm.statics.state.keyboard.borrow_mut().events = events;
    }

    pub fn set_clipboard(&self, host: Box<dyn super::text_entry::ClipboardHost>) {
        self.lm.statics.state.clipboard.borrow_mut().host = Some(host);
    }

    /// A text box has the keyboard
    pub fn is_typing(&self) -> bool {
        super::text_entry::is_typing(&self.lm.statics)
    }

    /// One UI frame: GameKeyboard.update, UIManager.update (the mouse; `do_tick` is the 100 ms UI tick), the states' update
    /// (GameStateMachine.update), SpriteRenderState.prePopulating, UIManager.render; the sprites it queued (the main list: the UI list stays empty in this frame).
    pub fn frame(
        &mut self,
        do_tick: bool,
    ) -> Result<std::cell::Ref<'_, GenericSpriteRenderState>, String> {
        // textures a script asked for since the last frame finish loading too
        if let Some(c) = self.lm.statics.state.client.borrow().as_ref() {
            c.textures.borrow_mut().finish_loading();
        }
        let env = self.lm.env.clone();
        let t = crate::perf::span("UI update");
        super::ui_input::game_keyboard_update(&self.lm.statics, &env, &mut self.lm.thread)
            .map_err(|e| format!("GameKeyboard.update: {e:?}"))?;
        super::ui_input::ui_manager_update(&self.lm.statics, &env, &mut self.lm.thread, do_tick)
            .map_err(|e| format!("UIManager.update: {e:?}"))?;
        drop(t);
        if self.lm.statics.state.forced_loading.take() {
            self.start_loading();
        }
        let t = crate::perf::span("game state update (Lua events)");
        // GameWindow.logic: SinglePlayerServer.update and SinglePlayerClient.update, an exception logged
        let statics = self.lm.statics.clone();
        let r = super::exposed_global_objects::single_player_update(&statics, &mut self.lm.thread);
        self.world_load.logged.extend(r.err());
        self.with_states(|m, s| m.update(s))?;
        drop(t);
        // SpeedControls.SetCurrentGameSpeed's SoundManager.setMusicState
        let music = super::exposed_ui::ui_manager(&self.lm.statics)
            .borrow_mut()
            .speed
            .pending_music_state
            .take();
        if let Some(state) = music {
            self.speed_controls_sound(state);
        }
        self.lm
            .statics
            .state
            .sprite_renderer
            .borrow_mut()
            .pre_populating();
        let t = crate::perf::span("UI render");
        self.with_states(|m, s| m.render(s))?;
        drop(t);
        // Core.DoFrameReady
        super::text_entry::update_keyboard(&self.lm.statics, &env, &mut self.lm.thread)
            .map_err(|e| format!("Core.updateKeyboard: {e:?}"))?;
        Ok(self.sprites())
    }

    /// zombie.ui.UIManager.resize's SpeedControls part, after the host's Clock.resize: see `speed_controls_resize`.
    pub fn resize_speed_controls(&self, clock_visible: bool, clock_y: f64, clock_height: f64) {
        let alive = !self.all_players_dead();
        speed_controls_resize(
            &self.lm.statics,
            clock_visible,
            clock_y,
            clock_height,
            alive,
        );
        // its MoodlesUI part
        let (sw, _) = super::exposed_methods::core_size(&self.lm.statics);
        let ui = super::exposed_ui::ui_manager(&self.lm.statics).borrow();
        if let Some(m) = &ui.moodle_ui {
            let mut e = m.element.0.borrow_mut();
            e.x = f64::from(sw as f32 - (10.0 + e.width));
            e.visible = ui.visible_all_ui;
        }
    }

    /// UIManager.init makes the SpeedControls with the in-game UI: from here setGameSpeed and isGamePaused work.
    pub fn make_speed_controls(&self) {
        super::exposed_ui::ui_manager(&self.lm.statics)
            .borrow_mut()
            .speed
            .exists = true;
    }

    /// `UIManager.visibleAllUi` and GameTime.isGamePaused (what the game's Lua left, for the world scene).
    pub fn ui_flags(&self) -> (bool, bool) {
        let ui = super::exposed_ui::ui_manager(&self.lm.statics).borrow();
        (ui.visible_all_ui, ui.speed.is_game_paused())
    }

    /// The sprites the last frame queued (the main list).
    pub fn sprites(&self) -> std::cell::Ref<'_, GenericSpriteRenderState> {
        std::cell::Ref::map(self.lm.statics.state.sprite_renderer.borrow(), |sr| {
            &sr.populating.main
        })
    }

    /// Enable the desktop's model draw list and the installed game's local preview assets.
    pub fn enable_avatar_previews(&mut self) {
        self.lm
            .statics
            .state
            .sprite_renderer
            .borrow_mut()
            .avatar_previews = true;
    }

    /// Model previews interleaved with the sprites of the last menu frame.
    pub fn menu_avatars(&self) -> Vec<crate::zombie::ui::ui_3d_model::MenuAvatar> {
        self.lm
            .statics
            .state
            .sprite_renderer
            .borrow()
            .menu_avatars
            .clone()
    }

    /// The menu video (MainScreenState's VideoTexture), once renderVideo opened it.
    pub fn video(&self) -> Option<std::cell::Ref<'_, VideoTexture>> {
        self.main_screen_state
            .video_tex
            .as_ref()
            .map(|v| v.borrow())
    }

    /// The videos of the screens (`getVideo`) that `RenderFrame` opened, each with its Lua object to `f`.
    pub fn videos(&self, mut f: impl FnMut(&super::exposed_io::VideoTextureObject, &VideoTexture)) {
        for v in self.lm.statics.state.video_textures.borrow().values() {
            if let super::exposed_io::VideoPlayer::Open(player) = &*v.player.borrow() {
                f(v, player);
            }
        }
    }
}

/// GameWindow.init's three states, and the two a started game goes through.
impl GameStates<MenuState> for MenuSession {
    fn class_name(&self, state: MenuState) -> String {
        let name = match state {
            MenuState::TisLogo => "TISLogoState",
            MenuState::TermsOfService => "TermsOfServiceState",
            MenuState::MainScreen => "MainScreenState",
            MenuState::LoadingQueue => "LoadingQueueState",
            MenuState::GameLoading => "GameLoadingState",
            MenuState::Ingame => "IngameState",
        };
        format!("zombie.gameStates.{name}")
    }

    fn println(&mut self, line: &str) {
        println!("{line}");
    }

    fn enter(
        &mut self,
        _m: &mut GameStateMachine<MenuState>,
        state: MenuState,
    ) -> Result<(), String> {
        match state {
            MenuState::TisLogo => {
                if let Some(t) = self.tis_logo.as_mut() {
                    let ui = super::exposed_ui::ui_manager(&self.lm.statics);
                    t.enter(&mut ui.borrow_mut().suspend);
                }
            }
            MenuState::TermsOfService => {
                let tos = self.tos.clone();
                let this = Object::Userdata(tos.clone());
                TermsOfServiceState::enter(&tos.0, || self.fire("OnGameStateEnter", &[this]))?;
                self.finish_textures();
            }
            MenuState::MainScreen => {
                if self.preview {
                    self.run_preview_shim()?;
                }
                self.main_screen_enter()?;

                if self.preview {
                    self.collect_preview_errors();
                }
                self.finish_textures();
            }
            MenuState::LoadingQueue => {
                let mut queue = std::mem::take(&mut self.loading.queue);
                queue.enter(self);
                self.loading.queue = queue;
            }
            MenuState::GameLoading => {
                // `new GameLoadingState()`
                let mut state = GameLoadingState::default();
                state.enter(self);
                self.loading.game = state;
                super::loading_host::run_loader_if_started(self);
                self.finish_textures();
            }
            MenuState::Ingame => super::ingame_host::enter(self)?,
        }
        Ok(())
    }

    fn redirect_state(
        &mut self,
        _m: &mut GameStateMachine<MenuState>,
        state: MenuState,
    ) -> Result<Option<MenuState>, String> {
        Ok(match state {
            MenuState::LoadingQueue => Some(match self.loading.queue.redirect_state() {
                LoadingQueueRedirect::MainScreen => MenuState::MainScreen,
                LoadingQueueRedirect::GameLoading => MenuState::GameLoading,
            }),
            // GameLoadingState.redirectState: `new IngameState()`
            MenuState::GameLoading => match self.loading.game.redirect_state() {
                crate::zombie::game_states::game_loading_state::GameLoadingRedirect::Ingame => {
                    Some(MenuState::Ingame)
                }
            },
            _ => None,
        })
    }

    fn exit(
        &mut self,
        _m: &mut GameStateMachine<MenuState>,
        state: MenuState,
    ) -> Result<(), String> {
        match state {
            MenuState::TisLogo => {
                if let Some(mut t) = self.tis_logo.take() {
                    t.exit(
                        &mut super::exposed_ui::ui_manager(&self.lm.statics)
                            .borrow_mut()
                            .suspend,
                    );
                }
            }
            MenuState::TermsOfService => TermsOfServiceState::exit(
                &mut super::exposed_ui::ui_manager(&self.lm.statics).borrow_mut(),
            ),
            MenuState::MainScreen => self.main_screen_exit()?,
            // LoadingQueueState has no exit
            MenuState::LoadingQueue => {}
            MenuState::GameLoading => {
                let mut state = std::mem::take(&mut self.loading.game);
                state.exit(self);
                self.loading.game = state;
            }
            MenuState::Ingame => {
                super::ingame_host::exit(self)?;
                self.lm.statics.state.live_animals.clear();
            }
        }
        Ok(())
    }

    fn update(
        &mut self,
        _m: &mut GameStateMachine<MenuState>,
        state: MenuState,
    ) -> Result<StateAction, String> {
        Ok(match state {
            MenuState::TisLogo => {
                let gt = self.game_time();
                let left = self.lm.statics.state.mouse.borrow().is_button_down(0);
                let kb = self.lm.statics.state.keyboard.borrow();
                match self.tis_logo.as_mut() {
                    Some(t) => t.update(&gt, left, |k| kb.is_key_down(k)),
                    None => StateAction::Continue,
                }
            }
            MenuState::TermsOfService => self.tos.0.borrow().update(),
            MenuState::MainScreen => self.main_screen_update()?,
            MenuState::LoadingQueue => {
                let mut queue = std::mem::take(&mut self.loading.queue);
                let action = queue.update(self);
                self.loading.queue = queue;
                action
            }
            MenuState::GameLoading => {
                let mut state = std::mem::take(&mut self.loading.game);
                let action = state.update(self);
                // the GameLoadingThread goes on once update has released assetLock2
                let in_world_init = state.loader_in_world_init;
                state.resume_loader(self);
                if in_world_init && !state.loader_in_world_init {
                    self.lend_meta_grid();
                }
                self.loading.game = state;
                if action == StateAction::Continue {
                    if let Some(p) = &self.world_load.player {
                        let save_dir = std::path::PathBuf::from(
                            super::super::game_states::game_loading_state::GameLoadingHost::current_save_dir(
                                self,
                            ),
                        );
                        self.world_start = Some(super::world_init_host::WorldStart {
                            save_dir,
                            game_map: self.lm.statics.state.game.borrow().game_map.clone(),
                            game_time: self.game_time(),
                            x: p.x,
                            y: p.y,
                            z: p.z,
                            character: None,
                            sandbox_bin: None,
                        });
                    } else {
                        self.world_start = self.new_game_start();
                        let mut pending = self.lm.statics.state.character_spawn.borrow_mut();
                        pending.selected = None;
                        if self.world_start.is_some() {
                            pending.world = None;
                        }
                    }
                }
                action
            }
            MenuState::Ingame => super::ingame_host::update(self)?,
        })
    }

    fn render(
        &mut self,
        _m: &mut GameStateMachine<MenuState>,
        state: MenuState,
    ) -> Result<(), String> {
        match state {
            MenuState::TisLogo => self.tis_logo_render(),
            MenuState::TermsOfService => TermsOfServiceState::render(self),
            MenuState::MainScreen => {
                let env = self.lm.env.clone();
                self.main_screen_render(&env)
            }
            MenuState::LoadingQueue => {
                let queue = self.loading.queue.clone();
                queue.render(self)
            }
            MenuState::GameLoading => {
                let mut state = std::mem::take(&mut self.loading.game);
                let r = state.render(self);
                self.loading.game = state;
                r
            }
            MenuState::Ingame => super::ingame_host::render(self),
        }
    }
}

/// TermsOfServiceState.render's calls. Core's StartFrame, EndFrame, StartFrameUI and EndFrameUI are GL passes and not
/// ported (the host's frame is one pass); StartFrameUI answers true, as with `UIManager.useUiFbo` off.
impl Frame for MenuSession {
    fn start_frame(&mut self) {}
    fn end_frame(&mut self) {}
    fn start_frame_ui(&mut self) -> bool {
        true
    }
    fn ui_render(&mut self) -> Result<(), String> {
        let env = self.lm.env.clone();
        super::exposed_ui::ui_manager_render(&self.lm.statics, &env, &mut self.lm.thread)
            .map_err(|e| format!("UIManager.render: {e:?}"))
    }
    fn end_frame_ui(&mut self) {}
}

/// zombie.ui.UIManager.resize, the SpeedControls part (one player): x = screen width - width - 10; y = the clock's y
/// when the clock is hidden, else below it (y + height + 10); visible = `visibleAllUi && !allPlayersDead`.
pub fn speed_controls_resize(
    s: &Rc<super::exposer::JavaStatics>,
    clock_visible: bool,
    clock_y: f64,
    clock_height: f64,
    player_alive: bool,
) {
    let (sw, _) = super::exposed_methods::core_size(s);
    let (c, visible_all) = {
        let ui = super::exposed_ui::ui_manager(s).borrow();
        (ui.speed_controls.clone(), ui.visible_all_ui)
    };
    let Some(e) = c
        .as_ref()
        .and_then(crate::zombie::ui::ui_element::ui_element)
    else {
        return;
    };
    let mut m = e.0.borrow_mut();
    // `getScreenWidth() - speedControls.width - 10.0F`: int - float - float
    m.x = f64::from(sw as f32 - m.width - 10.0);
    m.y = if clock_visible {
        clock_y + clock_height + 10.0
    } else {
        clock_y
    };
    m.visible = visible_all && player_alive;
}

/// `MenuSession::boot_with_display` cut between its slow calls, so a window can draw and answer the system between
/// them (the return to the main menu after a game); the same calls in the same order.
pub struct MenuBoot {
    root: std::path::PathBuf,
    cache_dir: String,
    clock_ms: i64,
    preview: bool,
    modes: Option<DisplayModes>,
    display: Option<InitDisplay>,
    startup: Option<ClientStartup>,
    lm: Option<LuaManager>,
    display_request: Option<DisplayRequest>,
    display_errors: Vec<String>,
    mods: StartupMods,
    game: Option<super::exposed_savefile::CoreGame>,
    next: u8,
}

impl MenuBoot {
    pub fn new(
        root: &Path,
        cache_dir: &str,
        clock_ms: i64,
        preview: bool,
        display: Option<DisplayModes>,
    ) -> Self {
        MenuBoot {
            root: root.to_path_buf(),
            cache_dir: cache_dir.to_string(),
            clock_ms,
            preview,
            modes: display,
            display: None,
            startup: None,
            lm: None,
            display_request: None,
            display_errors: Vec::new(),
            mods: StartupMods {
                cache_dir: cache_dir.to_string(),
                list: "default".into(),
                active: Default::default(),
                first: true,
            },
            game: None,
            next: 0,
        }
    }

    /// A session that follows `last` in the same process: ActiveMods' statics go on, and with `reset` (Core.ResetLua's
    /// list) that list's mods are loaded and Core's current game (mode, save, map) stays, as the original's statics do.
    /// Without it, IngameState.exit's `loadMods("default")`.
    pub fn after(mut self, last: &MenuSession, reset: Option<&str>) -> Self {
        let s = &last.lm.statics;
        self.mods.active = super::exposed_mods::active_mods(s).clone();
        self.mods.first = false;
        if let Some(list) = reset {
            self.mods.list = list.to_string();
            self.game = Some(s.state.game.borrow().clone());
        }
        self
    }

    /// One part of `boot_with_display`; the session once the last part has run.
    pub fn step(&mut self) -> Result<Option<MenuSession>, String> {
        let root = self.root.as_path();
        let stage = self.next;
        self.next += 1;
        match stage {
            0 => {
                crate::zombie::core::core::publish_integrity_report();
                let cache_dir = self.cache_dir.as_str();
                self.display = self.modes.as_ref().map(|m| {
                    init_display(Path::new(cache_dir), (m.desktop.width, m.desktop.height))
                });
                let options = self
                    .display
                    .as_ref()
                    .map_or_else(StartupOptions::default, |d| d.startup.clone());
                let startup =
                    ClientStartup::init_with_mods(root, &options, Some(self.mods.clone()))
                        .map_err(|e| format!("startup: {e}"))?;
                self.startup = Some(startup);
            }
            1 => {
                let startup = self.startup.take().ok_or("startup: not made")?;
                self.display_errors.extend(startup.mods_log.iter().cloned());
                let lm = LuaManager::init_after(root, Some(Rc::new(startup)))
                    .map_err(|e| format!("init: {e:?}"))?;
                lm.platform.current_time_millis.set(self.clock_ms);
                *lm.statics.cache_dir.borrow_mut() = Some(self.cache_dir.clone());
                if let Some(game) = self.game.take() {
                    *lm.statics.state.game.borrow_mut() = game;
                }
                self.lm = Some(lm);
            }
            2 => {
                let lm = self.lm.as_ref().ok_or("init: not made")?;
                let modes = self.modes.take();
                let display_errors = &mut self.display_errors;
                self.display_request = self.display.take().map(|d| {
                    let core = super::exposed_methods::core(&lm.statics);
                    *core.options.borrow_mut() = d.options;
                    core.width.set(d.request.width);
                    core.height.set(d.request.height);
                    if let Some(m) = modes {
                        core.display.desktop.set(m.desktop);
                        *core.display.modes.borrow_mut() = m.modes;
                    }
                    core.display.current.set(d.request);
                    *lm.statics.state.performance_settings.borrow_mut() = d.performance;
                    display_errors.extend(d.log);
                    d.request
                });
                super::exposed_game::init_shared(&lm.statics)
                    .map_err(|e| format!("initShared: {e}"))?;
            }
            3 | 4 => {
                let lm = self.lm.as_mut().ok_or("init: not made")?;
                let dir = if stage == 3 { "shared" } else { "client" };
                lm.load_dir_base(dir)
                    .map_err(|e| format!("LoadDirBase {dir}: {e:?}"))?;
            }
            _ => {
                let lm = self.lm.take().ok_or("init: not made")?;
                return MenuSession::boot_finish(
                    lm,
                    root,
                    self.clock_ms,
                    self.preview,
                    self.display_request.take(),
                    std::mem::take(&mut self.display_errors),
                )
                .map(Some);
            }
        }
        Ok(None)
    }
}
