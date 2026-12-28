//! `zomboid-client <root> --menu [--cachedir <dir>] [--shot out.png [--logo] [--hover x y] [--click x y] [--frames n]] [--video-frame n] [--loading]`: the ported main
//! menu in a window, after the TISLogoState's logos (a click, Enter, Space or Escape skips them; `--loading` goes straight to the
//! loading screen, see zomboid_engine::zombie::lua::loading_host; a shot skips them with
//! a click unless `--logo` is given, then `--frames n` counts logo frames). Each
//! redraw runs one frame of the port (zomboid_engine::zombie::lua::client_boot::MenuSession: UIManager.render over
//! the game's own Lua UI), rasterizes its sprites (zomboid_scene::ui_raster) at the original's default 1280x720
//! screen and shows the image scaled to the window. `--shot` writes a frame and exits (no window): the first one, or
//! after the cursor moved to `--hover x y` (one frame), or after a left click at `--click x y` (move, press and
//! release frames, then one more), in frame pixels; `--frames n` runs n more frames before writing (the menu's
//! fades run per frame); with both `--click` and `--hover`, the cursor then moves to the hover point for n more frames.
//! When the loading screen is clicked through after a load that read a player (Continue on a save), the session goes on
//! into the IngameState (zomboid_engine::zombie::lua::ingame_host) and the same window, in the same event loop, shows the
//! world scene `run`'s builder makes on that save; each world frame also runs one frame of the session (the
//! IngameState's update and render). The session's UI is not drawn over the world yet.
use std::sync::Arc;

use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};
use zomboid_engine::zombie::core::display_mode::DisplayMode;
use zomboid_engine::zombie::input::game_keyboard::KeyEvent;
use zomboid_engine::zombie::iso::chunk_save_worker;
use zomboid_engine::zombie::lua::client_boot::{
    DisplayModes, DisplayRequest, MenuBoot as MenuBootSteps, MenuSession,
};

use zomboid_engine::zombie::lua::respawn::Respawn;

use crate::ui_gpu::OverlayPixels;
use zomboid_scene::ui_raster::{rasterize_with_overlays, ImageCache, UiRasterOverlay};

use crate::desktop_vehicles::{DesktopVehicles, WorldScene};
use crate::menu_avatar::MenuAvatarSystem;
use crate::session_ui::{SessionUiFrame, SessionUiSlot};

/// The IngameState UI's screen (zomboid_engine::zombie::lua::ingame_host's 1280 x 720, what the oracles ran at); the
/// menu itself renders at Core's screen size (`App::size`, GameWindow.InitDisplay).
const W: u32 = 1280;
const H: u32 = 720;

const SHADER: &str = r"
@group(0) @binding(0) var t: texture_2d<f32>;
@group(0) @binding(1) var s: sampler;
struct V { @builtin(position) p: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    let uv = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    return V(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}
@fragment fn fs(v: V) -> @location(0) vec4<f32> { return textureSample(t, s, v.uv); }
";

struct Live {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    tex: wgpu::Texture,
    bgl: wgpu::BindGroupLayout,
    samp: wgpu::Sampler,
    /// The UI renderer that draws each menu frame into `tex`
    ui: crate::ui_gpu::UiGpu,
    /// Mouse.renderCursorTexture (with the option lockCursorToWindow)
    soft_cursor: Option<crate::cursor::SoftCursor>,
}

/// `--gpu` with `--shot`: the frame drawn by the GPU UI renderer on a device of its own and read back, to compare
/// with the CPU reference (zomboid_scene::ui_raster), which a shot uses otherwise.
struct HeadlessUi {
    device: wgpu::Device,
    queue: wgpu::Queue,
    ui: crate::ui_gpu::UiGpu,
    tex: wgpu::Texture,
    size: (u32, u32),
    _instance: wgpu::Instance,
}

impl HeadlessUi {
    fn new(size: (u32, u32)) -> anyhow::Result<HeadlessUi> {
        let instance = crate::gpu_instance::new(None);
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                // the GPU's own limits (as the original's GL context): UI power-of-two textures pass 8192
                required_limits: adapter.limits(),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            }))?;
        let ui = crate::ui_gpu::UiGpu::new(&device, &queue);
        let tex = crate::ui_gpu::target(&device, size);
        Ok(HeadlessUi {
            device,
            queue,
            ui,
            tex,
            size,
            _instance: instance,
        })
    }
}

impl Live {
    /// The menu frame's texture at a new Core size (after Core.setScreenSize).
    fn resize_frame(&mut self, (w, h): (u32, u32)) {
        self.tex = crate::ui_gpu::target(&self.device, (w, h));
        let view = self.tex.create_view(&Default::default());
        self.bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.samp),
                },
            ],
        });
    }
}

struct App {
    session: MenuSession,
    /// The game folder (media/ui/cursor_white.png)
    root: std::path::PathBuf,
    /// zombie.ui.Clock, UIManager.init's `new Clock(offscreenWidth - 166 or - 91, 10)`, made once the world is up
    ingame_clock: Option<zomboid_engine::zombie::ui::clock::Clock>,
    last_frame: Option<std::time::Instant>,
    /// The menu window's device and UI renderer, kept once the world scene has the window: they draw the world's UI
    /// layer at Core's size
    world_ui: Option<HeadlessUi>,
    /// The cursor in window pixels (the software cursor's place)
    cursor_px: (i32, i32),
    cache: ImageCache,
    live: Option<Live>,
    /// The cursor in frame pixels and the button states (winit's left, right, middle, back, forward)
    cursor: (i32, i32),
    buttons: [bool; 8],
    pending: PointerEdges,
    unfocused: bool,
    /// The keys held, as LWJGL key codes
    keys: std::collections::BTreeSet<usize>,
    /// The keyboard's events since the last frame
    key_events: Vec<KeyEvent>,
    start: std::time::Instant,
    /// `ZRS_FRAME_TIMES=1`: the mean time of the port's frame and of the rasterizing, every 60 frames (stderr)
    frame_times: FrameTimes,
    /// The vehicles of the game under the world scene
    vehicles: DesktopVehicles,
    /// The last menu frame: its size, its draws and its pixels
    last_menu: Option<LastMenuFrame>,
    /// `--gpu` shots: the GPU UI renderer without a window
    gpu_shot: Option<HeadlessUi>,
    /// UIManager.uiUpdateTimeMS: the last 100 ms UI tick
    last_tick_ms: i64,
    last_tick_frame: std::time::Instant,
    /// The menu video frame last copied into the cache
    video_serial: u64,
    /// The same of the screens' videos, by path
    video_serials: std::collections::HashMap<String, u64>,
    /// The session's draw list last rasterized as the world's UI layer
    last_ui: Vec<zomboid_engine::zombie::core::textures::texture_draw::TextureDraw>,
    last_avatars: Vec<zomboid_engine::zombie::ui::ui_3d_model::MenuAvatar>,
    avatar_previews: MenuAvatarSystem,
    avatar_preview_error_reported: bool,
    /// `--auto-click`: press the left button as soon as the loading screen shows "click to start"
    auto_click: bool,
    dev_lua: DevLua,
    /// Core.width / Core.height: the menu frames' size (the display's, after GameWindow.InitDisplay)
    size: (u32, u32),
    /// RenderThread.displayWidth / displayHeight: the window's size as the display last reported it
    display_size: (u32, u32),
    /// The primary monitor and its desktop mode (Display.init)
    monitor: Option<winit::monitor::MonitorHandle>,
    desktop: DisplayMode,
    /// The window to draw in instead of making one (the menu back after a game)
    adopt_window: Option<Arc<Window>>,
}

/// `--menu-lua <file>`, a dev flag for hands-free runs: Lua run on the session after the logos, in parts split by `----`
/// lines. A part's first line may be `WORLD` (hold until the world is drawn), `WAIT <frames>` (before it runs) or `MOUSE <x> <y>` (the cursor in the game, in
/// core pixels). What the parts print with a leading `## ` goes to stderr.
#[derive(Default)]
struct DevLua {
    parts: std::collections::VecDeque<String>,
    wait: u32,
    cursor: Option<(i32, i32)>,
}

impl DevLua {
    fn load(args: &[String], again: bool) -> anyhow::Result<DevLua> {
        let file = args
            .iter()
            .position(|a| a == "--menu-lua")
            .and_then(|i| args.get(i + 1));
        let mut dev = DevLua::default();
        if let Some(file) = file.filter(|_| !again) {
            dev.parts = std::fs::read_to_string(file)?
                .split("----")
                .map(|p| p.trim().to_owned())
                .collect();
        }
        Ok(dev)
    }

    fn step(&mut self, session: &mut MenuSession, in_world: bool) {
        use zomboid_engine::zombie::lua::client_boot::MenuState::{TermsOfService, TisLogo};
        if self.parts.is_empty()
            || matches!(
                session.states.current,
                None | Some(TisLogo | TermsOfService)
            )
        {
            return;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let Some(part) = self.parts.pop_front() else {
            return;
        };
        let (first, rest) = part.split_once('\n').unwrap_or((&part, ""));
        let first = first.trim();
        if first == "WORLD" {
            self.parts
                .push_front(if in_world { rest.to_owned() } else { part });
            return;
        }
        let numbers: Vec<i32> = first
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        if let (true, Some(n)) = (first.starts_with("WAIT "), numbers.first()) {
            self.wait = n.unsigned_abs();
            self.parts.push_front(rest.to_owned());
            return;
        }
        if let (true, [x, y]) = (first.starts_with("MOUSE "), &numbers[..]) {
            self.cursor = Some((*x, *y));
            return;
        }
        let printed = session.lm.thread.out.len();
        if let Err(e) = session.run_lua(&part) {
            eprintln!("--menu-lua: {e}");
        }
        for l in session.lm.thread.out.get(printed..).unwrap_or("").lines() {
            if l.starts_with("## ") {
                eprintln!("{l}");
            }
        }
    }
}

impl App {
    /// The pixels of the animated textures the frame just made (GameLoadingState's walking man: AnimatedTexture's frame
    /// Textures) into the rasterizer's cache, as the TextureIDs' glTexImage2D does.
    fn upload_animated(&mut self) -> bool {
        let mut any = false;
        for u in self.session.take_animated_uploads() {
            self.cache.set_rgba(&u.path, &u.rgba, u.width, u.height);
            any = true;
        }
        // VideoTexture.RenderFrame's glTexImage2D
        let (cache, uploaded) = (&mut self.cache, &mut self.video_serials);
        self.session.videos(|video, v| {
            let path = &video.tex.borrow().data_path;
            // the texture's own size: the rows a frame has under it (1920x658 of 1920x672) are not uploaded
            let (w, h) = (video.width as usize, video.height as usize);
            let fits = w == v.size.0 && h <= v.size.1;
            if fits && v.serial != 0 && uploaded.get(path) != Some(&v.serial) {
                cache.set_rgba(path, &v.rgba, w, h);
                uploaded.insert(path.clone(), v.serial);
                any = true;
            }
        });
        any
    }

    /// One port frame under the world scene: the IngameState's update and render (a UI tick every 100 ms), with no
    /// input (the world window's events go to the scene). Its sprites become the UI layer over the world, drawn
    /// into `world_ui` only when the draw list changed (false: the same as the last one).
    fn tick(&mut self) -> anyhow::Result<bool> {
        let frame = std::time::Instant::now();
        zomboid_engine::zombie::lua::exposed_game_time::frame_step(
            &self.session.lm.statics,
            frame.duration_since(self.last_tick_frame).as_secs_f64(),
        );
        self.last_tick_frame = frame;
        let now = self.start.elapsed().as_millis() as i64;
        let do_tick = now - self.last_tick_ms >= 100;
        if do_tick {
            self.last_tick_ms = now;
        }
        // the world window's devices (session_ui::SessionInput), as Mouse.update / GameKeyboard.update read them
        let inp = crate::session_ui::input();
        crate::session_ui::with_input(|i| {
            i.wheel = 0.0;
            i.focus.clear();
            i.key_events.clear();
        });
        for gained in &inp.focus {
            if let Err(e) = self.session.display_focus(*gained) {
                eprintln!("ingame: the window's focus: {e}");
            }
        }
        self.session.mouse_wheel(inp.wheel);
        if inp.window.0 > 0 && inp.window.1 > 0 {
            self.display_size = inp.window;
        }
        self.dev_lua.step(&mut self.session, true);
        let cursor = self.dev_lua.cursor.unwrap_or((
            (inp.cursor_px.0 * f64::from(self.size.0) / f64::from(inp.window.0.max(1))) as i32,
            (inp.cursor_px.1 * f64::from(self.size.1) / f64::from(inp.window.1.max(1))) as i32,
        ));
        self.session.mouse(cursor.0, cursor.1, inp.buttons, now);
        let mut keys: Vec<usize> = inp.keys.iter().copied().collect();
        // diagnostic for shots without a keyboard: ZOMBOID_ESC_AT_MS=<ms since the start> holds ESC for 300 ms
        if let Some(at) = std::env::var("ZOMBOID_ESC_AT_MS")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
        {
            if now >= at && now < at + 300 {
                keys.push(
                    zomboid_engine::org::lwjglx::input::key_codes::to_lwjgl_key(glfw_key(
                        winit::keyboard::KeyCode::Escape,
                    )) as usize,
                );
            }
        }
        self.session.keyboard(&keys);
        self.session.key_events(inp.key_events.clone());
        // UIManager.init's SpeedControls exist in the game
        self.session.make_speed_controls();
        // IsoPlayer.update ran in the world scene: the session's players[0] takes over its state
        let live = crate::session_ui::player();
        if let Some(live) = &live {
            if let Err(e) = self.session.sync_player(live) {
                eprintln!("ingame: players[0] from the simulated player: {e}");
            }
        }
        if live.is_some() {
            let news = crate::session_ui::take_exercise_news();
            if let Err(e) = self.session.follow_exercise(news) {
                eprintln!("ingame: the exercise: {e}");
            }
        }
        let (lock_fps, uncapped) = self.session.frame_rate();
        crate::view_options::set(crate::view_options::ViewOptions {
            blood_decals: self.session.core_option_int("optionBloodDecals"),
            zoom: self.session.core_option_bool("optionZoom"),
            zoom_levels: self.session.core_option_text("optionZoomLevels2x"),
            auto_zoom: self
                .session
                .core_option_text("autoZoom")
                .starts_with("true"),
            pan_while_aiming: self.session.core_option_bool("optionPanCameraWhileAiming"),
            pan_while_driving: self.session.core_option_bool("optionPanCameraWhileDriving"),
            toggle_to_aim: self.session.core_option_bool("toggleToAim"),
            toggle_to_run: self.session.core_option_bool("toggleToRun"),
            toggle_to_sprint: self.session.core_option_bool("toggleToSprint"),
            double_tap_to_sprint: self.session.core_option_bool("optionDblTapJogToSprint"),
            keys: self.session.key_maps(),
            vsync: self.session.core_option_bool("optionVsync"),
            lock_fps,
            uncapped,
            wind_sprites: self.session.core_option_bool("optionDoWindSpriteEffects"),
            door_sprites: self.session.core_option_bool("optionDoDoorSpriteEffects"),
            weather: crate::weather_renderer::WeatherOptions {
                fog_quality: self.session.core_option_int("optionFogQuality"),
                render_precipitation: self.session.core_option_int("optionRenderPrecipitation"),
                precipitation_speed: self
                    .session
                    .core_option_text("optionPrecipitationSpeedMultiplier")
                    .parse()
                    .unwrap_or(1.0),
                lock_fps,
            },
        });
        if let Some((zoom, camera)) = crate::view_options::take_view() {
            self.session.follow_view(zoom, camera);
        }
        *self.session.lm.statics.state.square_vis.borrow_mut() = crate::session_ui::square_vis();
        self.session.follow_doors(&crate::session_ui::take_doors());
        self.session
            .follow_corpses(crate::session_ui::take_corpses());
        crate::session_ui::deposit(&mut self.session);
        self.session.follow_blood(&crate::session_ui::take_blood());
        if let Some((under, seen)) = crate::session_ui::take_pick() {
            self.session.follow_pick(under, seen);
        }
        let t_world = std::time::Instant::now();
        let t = zomboid_engine::perf::span("session: saved world");
        if let Err(e) = self.session.follow_saved_world() {
            eprintln!("ingame: the saved world for the UI: {e}");
        }
        drop(t);
        let t = zomboid_engine::perf::span("session: vehicles");
        self.vehicles
            .step(&mut self.session, &self.root, &inp, crate::now_ms());
        drop(t);
        let t_ui = std::time::Instant::now();
        drop(
            self.session
                .frame(do_tick)
                .map_err(|e| anyhow::anyhow!(e))?,
        );
        if let Some(changes) = live.and_then(|l| self.session.player_changes(&l)) {
            crate::session_ui::push_changes(changes);
        }
        let sounds = std::mem::take(&mut self.session.meta_sounds);
        crate::session_ui::set_world_time(self.session.world_time(), sounds);
        crate::session_ui::push_world_requests(self.session.take_world_requests());
        crate::session_ui::set_cursor_items(self.session.take_cursor_items());
        crate::flames::set(self.session.flames());
        if let Some(r) = self.session.take_exercise() {
            crate::session_ui::ask_exercise(r);
        }
        if let Some(b) = self.session.changed_inventory() {
            crate::session_ui::set_inventory(Some(b));
        }
        let (before, world, ui) = (t_world - frame, t_ui - t_world, t_ui.elapsed());
        if (before + world + ui).as_millis() >= 6 {
            log::debug!("session frame: input {before:.1?}, saved world {world:.1?}, UI {ui:.1?}");
        }
        self.upload_animated();
        // SoundManager.Update (once per GameWindow frame)
        let t = zomboid_engine::perf::span("session: sound");
        self.session.update_sound();
        drop(t);
        for e in self.session.boot_errors.drain(..) {
            eprintln!("ingame (not ported yet): {e}");
        }
        // GameWindow.frameStep after logic(): Core.setScreenSize at the display's size
        self.display_step();
        // what MainScreen's ToggleEscapeMenu left: UIManager.visibleAllUi and the game speed
        let (visible_all_ui, paused) = self.session.ui_flags();
        let typing = self.session.is_typing();
        crate::session_ui::with_input(|i| {
            i.menu_open = !visible_all_ui;
            i.paused = paused;
            i.typing = typing;
        });
        if !self.session.ui_render_this_frame {
            return Ok(false);
        }
        self.render_ingame_clock();
        let sprites = self.session.sprites();
        let draws = &sprites.sprite[..sprites.num_sprites];
        let avatars = self.session.menu_avatars();
        let ui_fps = self.session.core_option_int("optionUiRenderFps");
        if draws == self.last_ui.as_slice()
            && avatars == self.last_avatars
            && !self.avatar_previews.moves(&avatars, ui_fps)
        {
            return Ok(false);
        }
        self.last_ui = draws.to_vec();
        self.last_avatars = avatars;
        // the GPU UI renderer into a transparent layer (the UI FBO over the world)
        let Some(g) = self.world_ui.as_mut() else {
            return Ok(false);
        };
        if g.size != self.size {
            g.tex = crate::ui_gpu::target(&g.device, self.size);
            g.size = self.size;
        }
        // UI3DModel.render: the figure of the character window's Info tab
        let overlays = self
            .avatar_previews
            .render_with_device(&self.session, &g.device, &g.queue)
            .unwrap_or_else(|error| {
                if !self.avatar_preview_error_reported {
                    eprintln!("ingame avatar: {error}");
                    self.avatar_preview_error_reported = true;
                }
                Vec::new()
            });
        let view = g.tex.create_view(&Default::default());
        g.ui.transparent = true;
        g.ui.render(
            &g.device,
            &g.queue,
            &view,
            self.size,
            &sprites,
            &mut self.cache,
            &overlays,
        );
        Ok(true)
    }

    /// UIManager.render's Clock: `UIManager.init` makes it when the player exists (`new Clock(offscreenWidth - 166, 10)`
    /// for the clock size 2, `- 91` else), `Clock.resize` sets what the worn watch gives (the world scene's status),
    /// then `Clock.render` queues its sprites after the session's own.
    fn render_ingame_clock(&mut self) {
        use zomboid_engine::zombie::ui::clock::{Clock, ClockEnv, ClockState};
        let status = crate::session_ui::status();
        if !status.valid {
            return;
        }
        let size = self.session.core_option_int("optionClockSize");
        let clock = self
            .ingame_clock
            .get_or_insert_with(|| Clock::for_screen(self.size.0 as i32, size));
        // Clock.resize: the worn clock sets visible (UIManager.visibleAllUi), digital, the alarm and clockPlayer
        clock.state = match status.worn_clock {
            Some(w) => ClockState {
                visible: status.ui_visible,
                digital: w.digital,
                is_alarm_set: w.alarm_set,
                is_alarm_ringing: w.ringing,
                has_clock_player: true,
            },
            None => ClockState::default(),
        };
        // FPSTracking.frameStep, for the FPS text
        let now = std::time::Instant::now();
        if let Some(last) = self.last_frame.replace(now) {
            let seconds = now.duration_since(last).as_secs_f64();
            let state = &self.session.lm.statics.state;
            state.frame_rate.borrow_mut().frame_step(seconds);
        }
        // the clock as the Lua sees it (UIManager.getClock)
        {
            let mut lua_clock = self.session.lm.statics.state.clock.borrow_mut();
            let lua_clock = lua_clock.get_or_insert_with(Default::default);
            lua_clock.visible.set(clock.state.visible);
            lua_clock.digital.set(clock.state.digital);
        }
        // UIManager.resize: clock.setX(screenWidth - 166 or - 91), then the SpeedControls below a visible clock
        clock.x = f64::from(self.size.0 as i32 - if size == 2 { 166 } else { 91 });
        self.session
            .resize_speed_controls(clock.state.visible, clock.y, clock.height);
        let env = ClockEnv {
            option_clock_size: size,
            option_clock_24_hour: self.session.core_option_bool("optionClock24Hour"),
            option_clock_format: self.session.core_option_int("optionClockFormat"),
            option_temperature_celsius: self
                .session
                .core_option_bool("optionTemperatureDisplayCelsius"),
            time_of_day: status.time_of_day,
            day: status.day,
            month: status.month,
            air_temperature: status.air_temperature,
        };
        self.session.render_clock(clock, &env);
    }

    /// One port frame as RGBA8: Mouse.update with this window's input, then the frame (a UI tick every 100 ms, as
    /// UIManager.update's doTick).
    fn frame(&mut self) -> anyhow::Result<std::sync::Arc<[u8]>> {
        let t0 = std::time::Instant::now();
        let now = self.start.elapsed().as_millis() as i64;
        let do_tick = now - self.last_tick_ms >= 100;
        if do_tick {
            self.last_tick_ms = now;
        }
        self.dev_lua.step(&mut self.session, false);
        if self.auto_click && self.session.loading.game.showed_click_to_skip {
            if !self.buttons[0] {
                eprintln!("[start-phase] auto-click on \"click to start\" at {now} ms");
            }
            self.buttons[0] = true;
        }
        let (pos, down) = self
            .pending
            .0
            .pop_front()
            .unwrap_or((self.cursor, self.buttons));
        self.session.mouse(pos.0, pos.1, down, now);
        self.session
            .keyboard(&self.keys.iter().copied().collect::<Vec<_>>());
        let events = std::mem::take(&mut self.key_events);
        self.session.key_events(events);
        drop(
            self.session
                .frame(do_tick)
                .map_err(|e| anyhow::anyhow!(e))?,
        );
        // no world scene yet: a zoom asked for here must not wait for it
        self.session.take_world_requests();
        let mut pixels_changed = self.upload_animated();
        // SoundManager.Update (once per GameWindow frame)
        self.session.update_sound();
        // VideoTexture.RenderFrame's glTexImage2D: the menu video's new frame into its TextureID
        if let Some(v) = self.session.video() {
            if v.serial != self.video_serial && !v.rgba.is_empty() {
                let t = v.texture.borrow();
                self.cache
                    .set_rgba(&t.data_path, &v.rgba, t.width as usize, t.height as usize);
                self.video_serial = v.serial;
                pixels_changed = true;
            }
        }
        // GameWindow.frameStep after logic(): Core.setScreenSize at the display's size
        self.display_step();
        let preview_result = match self.live.as_ref() {
            Some(live) => {
                self.avatar_previews
                    .render_with_device(&self.session, &live.device, &live.queue)
            }
            None => self.avatar_previews.render_headless(&self.session),
        };
        let overlays = preview_result.unwrap_or_else(|error| {
            if !self.avatar_preview_error_reported {
                eprintln!("menu avatar: {error}");
                self.avatar_preview_error_reported = true;
            }
            Vec::new()
        });
        let t1 = std::time::Instant::now();
        // the same draws over the same pixels give the same frame: the last one is kept (the menu's still screens,
        // and the window's frames between two video frames)
        let sprites = self.session.sprites();
        let draws = &sprites.sprite[..sprites.num_sprites];
        let same = !pixels_changed
            && overlays.is_empty()
            && self
                .last_menu
                .as_ref()
                .is_some_and(|(size, last, _)| *size == self.size && last.as_slice() == draws);
        let rgba = match (&self.last_menu, same) {
            (Some((_, _, rgba)), true) => rgba.clone(),
            _ => {
                // the window: the GPU draws the frame into its texture (the pixels stay there); a shot: the CPU
                // reference, or the GPU on a device of its own (`--gpu`, read back at the end)
                let rgba: std::sync::Arc<[u8]> = if let Some(l) = self.live.as_mut() {
                    let view = l.tex.create_view(&Default::default());
                    l.ui.render(
                        &l.device,
                        &l.queue,
                        &view,
                        self.size,
                        &sprites,
                        &mut self.cache,
                        &overlays,
                    );
                    std::sync::Arc::from([])
                } else if let Some(g) = self.gpu_shot.as_mut() {
                    if g.size != self.size {
                        g.tex = crate::ui_gpu::target(&g.device, self.size);
                        g.size = self.size;
                    }
                    let view = g.tex.create_view(&Default::default());
                    g.ui.render(
                        &g.device,
                        &g.queue,
                        &view,
                        self.size,
                        &sprites,
                        &mut self.cache,
                        &overlays,
                    );
                    // the frame time counts the GPU's work
                    let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
                    std::sync::Arc::from([])
                } else {
                    let overlays: Vec<_> = overlays
                        .iter()
                        .filter_map(|o| match o.pixels {
                            OverlayPixels::Rgba(rgba) => Some(UiRasterOverlay {
                                draw_index: o.draw_index,
                                rect: o.rect,
                                rgba,
                            }),
                            OverlayPixels::Gpu(_) => None,
                        })
                        .collect();
                    rasterize_with_overlays(
                        &sprites,
                        self.size.0 as usize,
                        self.size.1 as usize,
                        &mut self.cache,
                        &overlays,
                    )
                    .into()
                };
                self.last_menu = Some((self.size, draws.to_vec(), rgba.clone()));
                rgba
            }
        };
        drop(sprites);
        self.frame_times.add(self.size, t1 - t0, t1.elapsed());
        for e in self.session.boot_errors.drain(..) {
            eprintln!("boot (not ported yet): {e}");
        }
        Ok(rgba)
    }
}

impl App {
    /// The Core.setDisplayMode calls the frame's Lua made (MainOptions' APPLY: Core.setResolutionAndFullScreen), on
    /// the window as the render thread's invokeOnRenderContext does, then GameWindow.frameStep's
    /// `Core.setScreenSize(RenderThread.getDisplayWidth(), getDisplayHeight())`; the frame texture follows Core's size.
    fn display_step(&mut self) {
        for line in self.session.take_display_log() {
            eprintln!("core: {line}");
        }
        for req in self.session.take_display_requests() {
            let taken = match &self.live {
                // the size the window took at once; else the mode's (lwjglx's Display reports the mode it set; a
                // Resized event brings the size the system gave)
                Some(l) => Some(
                    crate::display::apply(&l.window, req, self.monitor.as_ref(), self.desktop)
                        .map_or((req.width as u32, req.height as u32), |s| {
                            (s.width, s.height)
                        }),
                ),
                // no window (shots): the display takes the mode at once
                None => Some(if !req.fullscreen && req.borderless {
                    (self.desktop.width as u32, self.desktop.height as u32)
                } else {
                    (req.width as u32, req.height as u32)
                }),
            };
            if let Some((w, h)) = taken {
                self.display_size = (w.max(1), h.max(1));
            }
            eprintln!(
                "display: mode {}x{} fullScreen={} borderless={}; display {}x{}",
                req.width,
                req.height,
                req.fullscreen,
                req.borderless,
                self.display_size.0,
                self.display_size.1
            );
        }
        let (w, h) = self.display_size;
        for line in self.session.set_screen_size(w as i32, h as i32) {
            eprintln!("core: {line}");
        }
        let (cw, ch) = self.session.core_size();
        let size = (cw.max(1) as u32, ch.max(1) as u32);
        if size != self.size {
            self.size = size;
            if let Some(l) = &mut self.live {
                l.resize_frame(size);
            }
        }
    }
}

// winit can deliver a press and release between two UIManager.update calls.
// Replay each edge with its own coordinates, not the cursor at redraw time.
#[derive(Default)]
struct PointerEdges(std::collections::VecDeque<((i32, i32), [bool; 8])>);

impl PointerEdges {
    fn push(&mut self, pos: (i32, i32), buttons: &mut [bool; 8], i: usize, down: bool) {
        if buttons[i] != down {
            buttons[i] = down;
            self.0.push_back((pos, *buttons));
        }
    }
    fn blur(&mut self, buttons: &mut [bool; 8]) {
        self.0.clear();
        buttons.fill(false);
        // A release outside avoids activating the button under the old cursor.
        self.0.push_back(((-1, -1), *buttons));
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.live.is_some() {
            return;
        }
        // GameWindow.InitDisplay: the options (or the first run's fullscreen at the desktop's mode), then Core.init's
        // display on the primary monitor (crate::display)
        let monitor = el
            .primary_monitor()
            .or_else(|| el.available_monitors().next());
        let desktop = crate::display::desktop_mode(monitor.as_ref());
        self.monitor = monitor.clone();
        self.desktop = desktop;
        let req = self.session.display.unwrap_or(DisplayRequest {
            width: W as i32,
            height: H as i32,
            fullscreen: false,
            borderless: false,
        });
        let attrs = crate::display::window_attributes(req, monitor.as_ref(), desktop)
            .with_title("zomboid-rs: main menu (port)");
        let window = self
            .adopt_window
            .take()
            .unwrap_or_else(|| Arc::new(el.create_window(attrs).expect("window")));
        // GameWindow.init: Mouse.initCustomCursor
        crate::cursor::init_custom_cursor(el, &window, &self.root);
        // Core.init: `Core.width = Display.getWidth(); Core.height = Display.getHeight()`
        let taken = window.inner_size();
        let (w, h) = (taken.width.max(1), taken.height.max(1));
        self.session.set_initial_screen_size(w as i32, h as i32);
        self.size = (w, h);
        self.display_size = (w, h);
        eprintln!(
            "display: desktop {}x{} {} Hz; asked {}x{} fullScreen={} borderless={}; window {w}x{h}",
            desktop.width,
            desktop.height,
            desktop.freq,
            req.width,
            req.height,
            req.fullscreen,
            req.borderless
        );
        let (fw, fh) = self.size;
        let instance = crate::gpu_instance::new(Some(&window));
        let surface = instance.create_surface(window.clone()).expect("surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .expect("adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            // the world scene takes over this device, with its stutter detector
            required_features: crate::gpu_profile::features(&adapter),
            // the GPU's own limits (as the original's GL context): UI power-of-two textures pass 8192
            required_limits: adapter.limits(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .expect("device");
        let caps = surface.get_capabilities(&adapter);
        // non-sRGB: the rasterized bytes pass through unchanged
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let sz = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: sz.width.max(1),
            height: sz.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: Default::default(),
        };
        surface.configure(&device, &config);
        let tex = crate::ui_gpu::target(&device, (fw, fh));
        let ui = crate::ui_gpu::UiGpu::new(&device, &queue);
        let view = tex.create_view(&Default::default());
        let samp = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&samp),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("menu"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("menu"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let soft_cursor = crate::cursor::SoftCursor::new(&device, &queue, format, &self.root);
        self.live = Some(Live {
            window,
            surface,
            config,
            instance,
            adapter,
            device,
            queue,
            pipeline,
            bind,
            tex,
            bgl,
            samp,
            ui,
            soft_cursor,
        });
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Focused(focused) => {
                self.unfocused = !focused;
                if !focused {
                    self.keys.clear();
                    self.key_events.clear();
                    self.cursor = (-1, -1);
                    self.pending.blur(&mut self.buttons);
                } else if let Some(l) = &self.live {
                    l.window.request_redraw();
                }
            }
            WindowEvent::CursorLeft { .. } => self.cursor = (-1, -1),
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(l) = &self.live {
                    let sz = l.window.inner_size();
                    self.cursor_px = (position.x as i32, position.y as i32);
                    self.cursor = (
                        (position.x * f64::from(self.size.0) / f64::from(sz.width.max(1))) as i32,
                        (position.y * f64::from(self.size.1) / f64::from(sz.height.max(1))) as i32,
                    );
                }
            }
            WindowEvent::MouseWheel { delta, .. } if !self.unfocused => {
                self.session.mouse_wheel(wheel_notches(delta));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                use winit::event::MouseButton as B;
                let i = match button {
                    B::Left => 0,
                    B::Right => 1,
                    B::Middle => 2,
                    B::Back => 3,
                    B::Forward => 4,
                    B::Other(n) => usize::from(n).min(7),
                };
                if !self.unfocused {
                    self.pending
                        .push(self.cursor, &mut self.buttons, i, state.is_pressed());
                }
            }
            WindowEvent::KeyboardInput { event, .. } if !self.unfocused => {
                self.key_events.extend(key_events(&event));
                if let winit::keyboard::PhysicalKey::Code(c) = event.physical_key {
                    let k =
                        zomboid_engine::org::lwjglx::input::key_codes::to_lwjgl_key(glfw_key(c));
                    if k > 0 {
                        if event.state.is_pressed() {
                            self.keys.insert(k as usize);
                        } else {
                            self.keys.remove(&(k as usize));
                        }
                    }
                }
            }
            WindowEvent::Resized(sz) if sz.width != 0 && sz.height != 0 => {
                // RenderThread's displayWidth / displayHeight (Display.getWidth after the window's resize)
                self.display_size = (sz.width.max(1), sz.height.max(1));
                if let Some(l) = &mut self.live {
                    l.config.width = sz.width.max(1);
                    l.config.height = sz.height.max(1);
                    l.surface.configure(&l.device, &l.config);
                }
            }
            WindowEvent::RedrawRequested => {
                match self.frame() {
                    Ok(_) => {}
                    Err(e) => {
                        eprintln!("frame: {e}");
                        el.exit();
                        return;
                    }
                };
                // Core.quitToDesktop is requested by the Lua confirmation dialog.
                if self.session.lm.statics.state.close_requested.get() {
                    el.exit();
                    return;
                }
                // the loading screen was clicked through: the world scene takes over this window (`Flow`)
                if self.session.world_start.is_some() {
                    return;
                }
                let Some(l) = &mut self.live else { return };
                use wgpu::CurrentSurfaceTexture as T;
                match l.surface.get_current_texture() {
                    T::Success(f) | T::Suboptimal(f) => {
                        let view = f.texture.create_view(&Default::default());
                        let mut enc = l.device.create_command_encoder(&Default::default());
                        {
                            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                                label: None,
                                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                    view: &view,
                                    depth_slice: None,
                                    resolve_target: None,
                                    ops: wgpu::Operations {
                                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                        store: wgpu::StoreOp::Store,
                                    },
                                })],
                                depth_stencil_attachment: None,
                                timestamp_writes: None,
                                occlusion_query_set: None,
                                multiview_mask: None,
                            });
                            pass.set_pipeline(&l.pipeline);
                            pass.set_bind_group(0, &l.bind, &[]);
                            pass.draw(0..4, 0..1);
                        }
                        l.queue.submit([enc.finish()]);
                        // Display.updateMouseCursor, then Core.EndFrameUI: Mouse.renderCursorTexture (lockCursorToWindow)
                        crate::cursor::set_lock_to_window(
                            self.session.core_option_bool("optionLockCursorToWindow"),
                        );
                        if crate::cursor::update_mouse_cursor(&l.window, true) {
                            if let Some(c) = &l.soft_cursor {
                                c.draw(
                                    &l.device,
                                    &l.queue,
                                    &view,
                                    (l.config.width, l.config.height),
                                    self.cursor_px,
                                );
                            }
                        }
                        l.queue.present(f);
                    }
                    T::Outdated | T::Lost => l.surface.configure(&l.device, &l.config),
                    _ => {}
                }
                l.window.request_redraw();
            }
            _ => {}
        }
    }
}

/// The menu window's GPU, which the world scene's renderer is made on before the click (the menu's surface format
/// is the one the scene's surface takes: the same non-sRGB rule on the same adapter and window).
pub struct MenuGpu<'a> {
    pub instance: &'a wgpu::Instance,
    pub adapter: &'a wgpu::Adapter,
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub format: wgpu::TextureFormat,
    /// the window's size in pixels
    pub size: (u32, u32),
}

/// One stage of making the world scene for the start under the loading screen, before "click to start"; true once
/// it is made (main.rs prepare_world_step).
pub type WorldPreparer<'a> = dyn FnMut(
        &zomboid_engine::zombie::lua::world_init_host::WorldStart,
        &MenuSession,
        &MenuGpu<'_>,
    ) -> anyhow::Result<bool>
    + 'a;

/// What the menu session's load made of the world (`MenuSession::world_for_scene`): ScriptManager.instance and
/// IsoWorld.metaGrid.
pub type LoadedWorld = (
    Arc<zomboid_engine::zombie::scripting::script_manager::ScriptManager>,
    zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid,
);

/// Makes the world scene's handler on the save the port loaded, in the menu's window, over what that load made.
pub type WorldBuilder<'a> = dyn FnMut(
        &zomboid_engine::zombie::lua::world_init_host::WorldStart,
        Arc<Window>,
        Option<LoadedWorld>,
        SessionUiSlot,
    ) -> anyhow::Result<Box<dyn WorldScene>>
    + 'a;

thread_local! {
    /// When the loading screen's click made `world_start` (`--start-phases`)
    static CLICK_AT: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// `--start-phases`: the time from the click that ended the loading screen to the world scene's first presented frame.
pub fn report_click_to_first_frame() {
    if let Some(t) = CLICK_AT.with(std::cell::Cell::take) {
        if std::env::args().any(|a| a == "--start-phases") {
            eprintln!(
                "[start-phase] click -> first world frame: {:.0} ms",
                t.elapsed().as_secs_f64() * 1000.0
            );
        }
    }
}

/// The window's two phases in one event loop: the menu until its loading screen is clicked through, then the world
/// scene the builder makes, in the same window, with the menu session ticked under it.
/// Reads the map's small files (4000 cell headers, 32 MB) once while the menu is up, so that they are in the system's file
/// cache when the click on "continue" makes IsoMetaGrid.CreateStep1 read them: on a cold disk that held the window for
/// more than the 5 s after which Windows calls it "not responding". A file that cannot be read is told there.
fn read_map_ahead(root: &std::path::Path) {
    let maps = root.join("media/maps");
    let started = std::thread::Builder::new()
        .name("map headers ahead".into())
        .spawn(move || {
            let _t = zomboid_engine::perf::span("map headers read ahead");
            let maps = std::fs::read_dir(maps).into_iter().flatten().flatten();
            let files = maps.flat_map(|m| std::fs::read_dir(m.path()).into_iter().flatten());
            let paths: Vec<_> = files.flatten().map(|f| f.path()).collect();
            let headers: Vec<_> = paths
                .iter()
                .filter(|p| p.extension().is_some_and(|e| e == "lotheader"))
                .collect();
            std::thread::scope(|s| {
                for part in headers.chunks(headers.len().div_ceil(4).max(1)) {
                    s.spawn(move || {
                        for path in part {
                            drop(std::fs::read(path));
                        }
                    });
                }
            });
        });
    if let Err(e) = started {
        log::warn!("the map's headers are not read ahead: {e}");
    }
}

struct Flow<'a, 'b> {
    /// the menu, once `boot` made it in the first `resumed` (where the primary monitor is known)
    menu: Option<App>,
    boot: Box<MenuBoot<'a>>,
    /// The menu session that comes back after a game, booted one part per event-loop turn (`reboot`)
    rebooting: Option<Reboot>,
    /// The stutter detector while no world is drawn
    hitches: Option<crate::hitch::Hitches>,
    boot_steps: Box<dyn Fn(DisplayModes) -> MenuBootSteps + 'a>,
    /// the window the world scene draws in, for the menu that comes back
    window: Option<Arc<Window>>,
    /// `--no-preload` not given: the world scene loads under the loading screen
    preload: bool,
    world: Option<Box<dyn WorldScene>>,
    prepare: &'a mut WorldPreparer<'b>,
    build: &'a mut WorldBuilder<'b>,
    /// `-cachedir`
    cache_dir: String,
    /// The session's IngameState errors already printed
    printed: usize,
    /// Dev flag `--auto-quit <n>`: the pause menu's QUIT at session frame n of the first game
    auto_quit: Option<u32>,
    /// The session frames under the scene and their time, printed every 300
    ticks: u32,
    tick_time: std::time::Duration,
    /// The session's UI frames for the world scene
    ui: SessionUiSlot,
    /// The game folder, for the World Streamer worker started while the loading screen is up
    root: std::path::PathBuf,
    /// `prefetch_world` ran for this load
    prefetched: bool,
    /// Why the world scene could not be made before the click
    not_made: Option<String>,
    /// `--start-phases`: the start of the last menu redraw and the longest time between two of them since the loading
    /// screen began (what a player sees as a frozen loading screen)
    last_redraw: Option<std::time::Instant>,
    longest_frame: std::time::Duration,
    loading_frames: u32,
}

/// Boots the menu session at the desktop display mode's size (GameWindow.InitDisplay, then the startup and Lua).
/// `again`: not the first start, so straight to the main screen, without the start's dev flags. A session given is
/// one `MenuBootSteps` already booted for those modes.
type MenuBoot<'a> = dyn Fn(DisplayModes, bool, Option<MenuSession>) -> anyhow::Result<App> + 'a;

/// A menu session being booted for the window in use (`Flow::reboot`)
struct Reboot {
    /// the game's world scene and menu session, dropped one per turn before the boot's parts
    old_world: Option<Box<dyn WorldScene>>,
    old_menu: Option<App>,
    steps: MenuBootSteps,
    modes: DisplayModes,
    window: Arc<Window>,
    reason: Option<String>,
}

impl Flow<'_, '_> {
    /// A fresh menu session on the main screen in the window in use: after a game (IngameState.exit, then MainScreenState)
    /// and for `Core.ResetLua(activeMods, reason)`, which loads that list's mods and whose `OnResetLua` gets `reason`.
    fn reboot(&mut self, window: Arc<Window>, reset: Option<(String, String)>) {
        let old_world = self.world.take();
        let old_menu = self.menu.take();
        self.prefetched = false;
        self.printed = 0;
        self.ticks = 0;
        self.tick_time = Default::default();
        self.loading_frames = 0;
        self.longest_frame = Default::default();
        self.last_redraw = None;
        if let Ok(mut slot) = self.ui.lock() {
            *slot = None;
        }
        crate::session_ui::reset();
        let monitor = window.current_monitor();
        let modes = crate::display::display_modes(monitor.as_ref());
        let mut steps = (self.boot_steps)(modes.clone());
        let (list, reason) = reset.unzip();
        if let Some(old) = &old_menu {
            steps = steps.after(&old.session, list.as_deref());
        }
        // the boot's parts run one per event-loop turn (`reboot_step`), so the window keeps answering the system
        self.rebooting = Some(Reboot {
            old_world,
            old_menu,
            steps,
            modes,
            window,
            reason,
        });
    }

    /// The world scene is written without the dead player and made again where the new character starts.
    fn respawn(&mut self, el: &ActiveEventLoop, respawn: Respawn) {
        let Some(menu) = self.menu.as_mut() else {
            return;
        };
        let Some(mut old) = self.world.take() else {
            return;
        };
        let Respawn { start } = respawn;
        old.close_for_respawn();
        let vehicles = menu.vehicles.save(&mut menu.session);
        save_session(&mut menu.session, vehicles);
        drop(old);
        menu.vehicles = DesktopVehicles::default();
        crate::session_ui::reset();
        if let Ok(mut slot) = self.ui.lock() {
            *slot = None;
        }
        // the UI layer is drawn again for the new scene
        menu.last_ui.clear();
        let Some(window) = self.window.clone() else {
            return;
        };
        let built = crate::write_respawned_player(&start)
            .map_err(anyhow::Error::msg)
            .and_then(|()| (self.build)(&start, window.clone(), None, self.ui.clone()));
        match built {
            Ok(mut w) => {
                w.explore_spawn((
                    start.x.floor() as i32,
                    start.y.floor() as i32,
                    start.z as i32,
                ));
                w.resumed(el);
                self.world = Some(w);
                window.request_redraw();
            }
            Err(e) => {
                eprintln!("world scene: {e}");
                el.exit();
            }
        }
    }

    /// One part of the boot `reboot` started; the menu takes the window once it is booted.
    fn reboot_step(&mut self, el: &ActiveEventLoop) {
        let Some(r) = &mut self.rebooting else {
            return;
        };
        if r.old_world.take().is_some() || r.old_menu.take().is_some() {
            return;
        }
        let session = match r.steps.step() {
            Ok(None) => return,
            Ok(Some(session)) => session,
            Err(e) => {
                eprintln!("menu: {e}");
                el.exit();
                return;
            }
        };
        let Some(Reboot {
            modes,
            window,
            reason,
            ..
        }) = self.rebooting.take()
        else {
            return;
        };
        let booted = (self.boot)(modes, true, Some(session)).and_then(|mut app| {
            app.session.client_assets_loading = self.preload;
            let title = match self.not_made.take() {
                Some(e) => format!("zomboid-rs | world not opened: {e}"),
                None => "zomboid-rs: main menu (port)".into(),
            };
            window.set_title(&title);
            app.adopt_window = Some(window.clone());
            app.resumed(el);
            if let Some(reason) = reason {
                // MainScreen is made by the state's first frame
                app.frame()?;
                app.session
                    .run_lua(&format!("triggerEvent('OnResetLua', {reason:?})"))
                    .map_err(|e| anyhow::anyhow!("OnResetLua: {e}"))?;
            }
            Ok(app)
        });
        match booted {
            Ok(app) => {
                self.menu = Some(app);
                window.request_redraw();
            }
            Err(e) => {
                eprintln!("menu: {e}");
                el.exit();
            }
        }
    }
}

/// `vehicles`: what of them was not written
fn save_session(session: &mut MenuSession, vehicles: Vec<String>) {
    chunk_save_worker::finish();
    for e in vehicles {
        eprintln!("ingame: saving the vehicles: {e}");
    }
    if crate::PLAYER_NOT_SAVED.take() {
        eprintln!(
            "ingame: the player was not saved, so the world's clock and state stay as they were"
        );
        return;
    }
    for e in session.save_game() {
        eprintln!("ingame: saving the game: {e}");
    }
}

impl ApplicationHandler for Flow<'_, '_> {
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.reboot_step(el);
    }

    fn exiting(&mut self, el: &ActiveEventLoop) {
        if let Some(w) = &mut self.world {
            w.exiting(el);
        }
        chunk_save_worker::finish();
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.menu.is_none() {
            let hitches = crate::hitch::Hitches::new(Some(&self.cache_dir), "menu");
            self.hitches = Some(hitches.waiting());
            read_map_ahead(&self.root);
            let _t = zomboid_engine::perf::span("menu: boot");
            let monitor = el
                .primary_monitor()
                .or_else(|| el.available_monitors().next());
            match (self.boot)(crate::display::display_modes(monitor.as_ref()), false, None) {
                Ok(mut app) => {
                    app.session.client_assets_loading = self.preload;
                    self.menu = Some(app);
                }
                Err(e) => {
                    eprintln!("menu: {e}");
                    el.exit();
                    return;
                }
            }
        }
        match (&mut self.world, &mut self.menu) {
            (Some(w), _) => w.resumed(el),
            (None, Some(menu)) => menu.resumed(el),
            (None, None) => {}
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
        let Some(menu) = self.menu.as_mut() else {
            return;
        };
        if let Some(w) = &mut self.world {
            if matches!(ev, WindowEvent::RedrawRequested) {
                let t = std::time::Instant::now();
                crate::cursor::set_lock_to_window(
                    menu.session.core_option_bool("optionLockCursorToWindow"),
                );
                menu.vehicles.before(w.as_mut());
                let tick = menu.tick();
                menu.vehicles.after(w.as_mut(), &mut menu.session);
                match tick {
                    Ok(false) => {}
                    Ok(true) => {
                        if let (Some(g), Ok(mut slot)) = (&menu.world_ui, self.ui.lock()) {
                            let serial = slot.as_ref().map_or(0, |f| f.serial + 1);
                            *slot = Some(SessionUiFrame {
                                serial,
                                device: g.device.clone(),
                                queue: g.queue.clone(),
                                tex: g.tex.clone(),
                            });
                        }
                    }
                    Err(e) => eprintln!("ingame: {e}"),
                }
                self.tick_time += t.elapsed();
                crate::frame_profile::SESSION_MS.set(crate::frame_profile::ms(t));
                self.ticks += 1;
                if self.ticks % 300 == 1 {
                    println!(
                        "ingame: {} session frames, {:.2} ms each on average",
                        self.ticks,
                        self.tick_time.as_secs_f64() * 1000.0 / f64::from(self.ticks)
                    );
                }
                let errors = &menu.session.ingame_errors;
                if errors.len() > self.printed {
                    self.printed = errors.len();
                    eprintln!(
                        "ingame: {} distinct Lua errors or exceptions so far: {errors:?}",
                        errors.len()
                    );
                }
            }
            w.window_event(el, id, ev);
            if let Some((at, body)) = menu.session.take_corpse() {
                w.add_player_corpse(at, body);
            }
            // setPlayerMouse after the death screen: the same session, a new world scene at the new character
            match menu.session.take_respawn() {
                Ok(None) => {}
                Ok(Some(respawn)) => {
                    self.respawn(el, respawn);
                    return;
                }
                Err(e) => eprintln!("ingame: the new character: {e}"),
            }
            // GameWindow.save(true) from Lua or the waking up: the scene has taken this frame's changes
            if menu.session.lm.statics.state.save_requested.replace(false) {
                crate::SAVE_IN_GAME.set(true);
                w.exiting(el);
                let vehicles = menu.vehicles.save_in_game(&mut menu.session);
                save_session(&mut menu.session, vehicles);
            }
            if let Some(rooms) = crate::HOT_SAVED.take() {
                for e in menu.session.hot_save(rooms) {
                    eprintln!("ingame: hot save: {e}");
                }
            }
            // GameWindow.closeRequested (the pause menu's quit): the scene saves and leaves the loop as for the window's
            // close button; when it keeps the session (a rejected save) the request is dropped
            if menu.session.lm.statics.state.close_requested.replace(false) {
                w.window_event(el, id, WindowEvent::CloseRequested);
            }
            // GameWindow.save: the files whose state the session keeps, once the scene closed
            if el.exiting() {
                let vehicles = menu.vehicles.save(&mut menu.session);
                save_session(&mut menu.session, vehicles);
            }
            if self.auto_quit == Some(self.ticks) {
                self.auto_quit = None;
                menu.session.lm.statics.state.exiting.set(true);
            }
            // IngameState.updateInternal with Core.exiting: the players and the world are saved, OnPostSave, then the menu
            if menu.session.lm.statics.state.exiting.replace(false) {
                crate::TO_MENU.set(true);
                w.window_event(el, id, WindowEvent::CloseRequested);
                // still set: the scene kept the session (a rejected save)
                if !crate::TO_MENU.replace(false) {
                    w.exiting(el);
                    let vehicles = menu.vehicles.save(&mut menu.session);
                    save_session(&mut menu.session, vehicles);
                    if let Err(e) = menu.session.run_lua("triggerEvent('OnPostSave')") {
                        eprintln!("ingame: OnPostSave: {e}");
                    }
                    if let Some(window) = self.window.take() {
                        self.reboot(window, None);
                    }
                }
            }
            return;
        }
        let redraw = matches!(ev, WindowEvent::RedrawRequested);
        if redraw && menu.session.loading_screen_up() {
            let now = std::time::Instant::now();
            if let Some(last) = self.last_redraw {
                self.longest_frame = self.longest_frame.max(now - last);
            }
            self.last_redraw = Some(now);
            self.loading_frames += 1;
        }
        if let (WindowEvent::Focused(gained), Some(h)) = (&ev, &mut self.hitches) {
            h.focus(*gained);
        }
        let frame = std::time::Instant::now();
        menu.window_event(el, id, ev);
        if redraw {
            let cache_dir = &self.cache_dir;
            let hitches = self
                .hitches
                .get_or_insert_with(|| crate::hitch::Hitches::new(Some(cache_dir), "menu"));
            let profile = crate::frame_profile::Frame {
                cpu: crate::frame_profile::ms(frame),
                ..Default::default()
            };
            hitches.frame(&profile, Default::default());
        }
        // Core.DelayResetLua (the options screen after a language change) and Core.ResetLua (the mod list changed, or a
        // save with other mods is opened): here a fresh session with that list's mods. A loading screen the old script
        // asked for after it goes with the old session
        if redraw {
            let core = menu.session.lm.statics.state.core.borrow().clone();
            let reset = core.and_then(|c| c.delay_reset_lua.take());
            if let (Some((list, reason)), Some(live)) = (reset, &menu.live) {
                let window = live.window.clone();
                let list = list.unwrap_or_else(|| "default".into());
                self.reboot(window, Some((list, reason.unwrap_or_default())));
                return;
            }
        }
        if !self.prefetched {
            if let Some(start) = menu.session.world_prefetch_start() {
                self.prefetched = true;
                let loaded = menu.session.world_for_scene();
                let load = &mut menu.session.world_load;
                if let Some(live) = &menu.live {
                    crate::calc_chunk_width((live.config.width, live.config.height));
                }
                crate::prefetch_world(&self.root, &start, load, loaded, &self.cache_dir);
            }
        }
        if self.prefetched {
            menu.session.world_streamer_busy = crate::prefetch_busy();
        }
        // GameLoadingState's loader thread waits at assetLock2 while the asset loading goes on: here that is the world
        // scene, one stage per loading-screen frame, so "click to start" shows only once it is made
        if redraw && menu.session.client_assets_loading && menu.session.loading.game.loader_parked {
            match (menu.session.world_prefetch_start(), &menu.live) {
                (Some(start), Some(live)) => {
                    let gpu = MenuGpu {
                        instance: &live.instance,
                        adapter: &live.adapter,
                        device: &live.device,
                        queue: &live.queue,
                        format: live.config.format,
                        size: (live.config.width, live.config.height),
                    };
                    let t = std::time::Instant::now();
                    let span = zomboid_engine::perf::span("loading: a stage of the world scene");
                    let step = (self.prepare)(&start, &menu.session, &gpu);
                    drop(span);
                    if std::env::args().any(|a| a == "--start-phases")
                        && t.elapsed().as_millis() > 50
                    {
                        eprintln!(
                            "[start-phase] (a world stage took {:.0} ms of a loading-screen frame)",
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    match step {
                        Ok(true) => menu.session.client_assets_loading = false,
                        Ok(false) => {}
                        Err(e) => {
                            eprintln!("world scene before the click: {e}");
                            self.not_made = Some(e.to_string());
                            menu.session.client_assets_loading = false;
                        }
                    }
                }
                // the load made no player: the click reports it
                _ => menu.session.client_assets_loading = false,
            }
        }
        let Some(start) = menu.session.world_start.clone() else {
            return;
        };
        // making it again here would hold the window for half a minute and fail the same way: back to the menu
        if let (Some(_), Some(live)) = (&self.not_made, &menu.live) {
            let window = live.window.clone();
            self.reboot(window, None);
            return;
        }
        // the menu's surface goes; the window stays for the world scene's own
        let Some(live) = menu.live.take() else {
            el.exit();
            return;
        };
        let window = live.window.clone();
        self.window = Some(window.clone());
        self.hitches = None;
        let Live {
            surface,
            instance,
            device,
            queue,
            ui,
            ..
        } = live;
        drop(surface);
        let tex = crate::ui_gpu::target(&device, menu.size);
        menu.world_ui = Some(HeadlessUi {
            device,
            queue,
            ui,
            tex,
            size: menu.size,
            _instance: instance,
        });
        CLICK_AT.with(|c| c.set(Some(std::time::Instant::now())));
        crate::start_phase("click handled by the menu session (world_start set)");
        if std::env::args().any(|a| a == "--start-phases") {
            eprintln!(
                "[start-phase] loading screen: {} frames, longest {:.0} ms between two",
                self.loading_frames,
                self.longest_frame.as_secs_f64() * 1000.0
            );
        }
        println!(
            "world start: {} at {} {} {}",
            start.save_dir.display(),
            start.x,
            start.y,
            start.z
        );
        let loaded = if crate::world_prepared() {
            None
        } else {
            let loaded = menu.session.world_for_scene();
            crate::start_phase("world_for_scene (clone of the menu's scripts and meta grid)");
            loaded
        };
        match (self.build)(&start, window.clone(), loaded, self.ui.clone()) {
            Ok(mut w) => {
                w.resumed(el);
                self.world = Some(w);
                // the menu's last redraw asked for no next one, and a window already shown gets no first redraw from
                // the system: the scene's frames start here
                window.request_redraw();
            }
            Err(e) => {
                eprintln!("world scene: {e}");
                el.exit();
            }
        }
    }
}

/// Boots the port to the main menu, then opens the window (or writes one frame with `shot`; `logo`: the shot does
/// not skip the logos).
#[allow(clippy::too_many_arguments)]
pub fn run(
    root: &std::path::Path,
    cache_dir: &str,
    shot: Option<&str>,
    hover: Option<(i32, i32)>,
    click: Option<(i32, i32)>,
    frames: u32,
    preview: bool,
    video_frame: Option<usize>,
    logo: bool,
    loading: bool,
    prepare: &mut WorldPreparer<'_>,
    build: &mut WorldBuilder<'_>,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(cache_dir)?;
    // System.currentTimeMillis(): the host's wall clock (the menu's save name date, os.time)
    let clock_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let args: Vec<String> = std::env::args().collect();
    // The session boots with GameWindow.InitDisplay first (`desktop`: the primary monitor's mode, known in the window's
    // `resumed`; a shot takes the headless 1280 x 720)
    let boot_args = args.clone();
    let boot_steps = move |display: DisplayModes| {
        MenuBootSteps::new(root, cache_dir, clock_ms, preview, Some(display))
    };
    let boot = move |display: DisplayModes,
                     again: bool,
                     booted: Option<MenuSession>|
          -> anyhow::Result<App> {
        let args = boot_args.clone();
        let desktop = display.desktop;
        let session = match booted {
            Some(session) => session,
            None => {
                MenuSession::boot_with_display(root, cache_dir, clock_ms, preview, Some(display))
                    .map_err(|e| anyhow::anyhow!(e))?
            }
        };
        for e in &session.boot_errors {
            eprintln!("boot (not ported yet): {e}");
        }
        let mut session = session;
        crate::sound::attach(&mut session);
        session.enable_avatar_previews();
        session.set_clipboard(Box::new(SystemClipboard));
        // Dev flags for a hands-free run of the whole start (`--menu-save <Sandbox save folder name>` goes straight to the
        // loading screen of that save in the cache dir, as Continue does; `--auto-click` clicks "click to start" the
        // frame it shows): the timing of the loading screen, the click and the world scene's first frame.
        let menu_save = args
            .iter()
            .position(|a| a == "--menu-save")
            .and_then(|i| args.get(i + 1))
            .filter(|_| !again)
            .cloned();
        if again {
            session.states.states =
                vec![zomboid_engine::zombie::lua::client_boot::MenuState::MainScreen];
            session.states.loop_to_state = 0;
        }
        if let Some(name) = &menu_save {
            let mut game = session.lm.statics.state.game.borrow_mut();
            game.game_mode = "Sandbox".into();
            game.game_save_world = name.clone();
        }
        if (loading && !again) || menu_save.is_some() {
            session.start_loading();
        }
        session.main_screen_state.video_hold = video_frame;
        let mut app = App {
            session,
            root: root.to_path_buf(),
            ingame_clock: None,
            last_frame: None,
            world_ui: None,
            cursor_px: (0, 0),
            cache: ImageCache::with_root(root),
            live: None,
            cursor: (0, 0),
            buttons: [false; 8],
            pending: PointerEdges::default(),
            unfocused: false,
            keys: Default::default(),
            start: std::time::Instant::now(),
            frame_times: FrameTimes::default(),
            last_menu: None,
            vehicles: DesktopVehicles::default(),
            gpu_shot: None,
            last_tick_ms: -100,
            last_tick_frame: std::time::Instant::now(),
            video_serial: 0,
            video_serials: Default::default(),
            last_ui: Vec::new(),
            key_events: Vec::new(),
            last_avatars: Vec::new(),
            avatar_previews: MenuAvatarSystem::new(root),
            avatar_preview_error_reported: false,
            dev_lua: DevLua::load(&args, again)?,
            auto_click: !again && args.iter().any(|a| a == "--auto-click"),
            size: (W, H),
            display_size: (W, H),
            monitor: None,
            desktop,
            adopt_window: None,
        };
        if let Some(req) = app.session.display {
            app.size = (req.width.max(1) as u32, req.height.max(1) as u32);
            app.display_size = app.size;
        }
        Ok(app)
    };
    if let Some(out) = shot {
        // GameWindow.InitDisplay with no monitor: the headless 1280 x 720 desktop; the frame at Core's size
        let display = DisplayModes {
            desktop: DisplayMode {
                width: W as i32,
                height: H as i32,
                bpp: 32,
                freq: 60,
            },
            modes: Vec::new(),
        };
        let mut app = boot(display, false, None)?;
        if args.iter().any(|a| a == "--gpu") {
            app.gpu_shot = Some(HeadlessUi::new(app.size)?);
        }
        // Without `--logo`, the shot skips the TISLogoState as a player does: the left button held at (0, 0) while
        // the logos show (TISLogoState.update's Mouse.isLeftDown), released in the next state's first frame.
        if !logo {
            app.buttons[0] = true;
            for _ in 0..1000 {
                if !app.session.in_logo() {
                    break;
                }
                app.frame()?;
            }
            anyhow::ensure!(!app.session.in_logo(), "the logo state did not end");
            app.buttons[0] = false;
        }
        let mut rgba = app.frame()?;
        // `--script <file>`: the menuscreens oracle's input script (tests/menuscreens_script.txt format: `x y left key
        // dump` per frame, `#` comments; `dump` is ignored), one frame per line, before the click / hover below
        if let Some(path) = args
            .iter()
            .position(|a| a == "--script")
            .and_then(|i| args.get(i + 1))
        {
            for line in std::fs::read_to_string(path)?.lines() {
                let v: Vec<i32> = line
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .filter_map(|t| t.parse().ok())
                    .collect();
                if v.len() < 4 {
                    continue;
                }
                app.cursor = (v[0], v[1]);
                app.buttons[0] = v[2] != 0;
                app.keys.clear();
                if v[3] > 0 {
                    app.keys.insert(v[3] as usize);
                }
                rgba = app.frame()?;
            }
            app.buttons[0] = false;
            app.keys.clear();
        }
        // the click comes first when both are given; the hover then follows the extra frames
        if let Some(c) = click.or(hover) {
            app.cursor = c;
            rgba = app.frame()?;
        }
        if click.is_some() {
            app.buttons[0] = true;
            app.frame()?;
            app.buttons[0] = false;
            app.frame()?;
            rgba = app.frame()?;
        }
        for _ in 0..frames {
            rgba = app.frame()?;
        }
        if let (Some(_), Some(h)) = (click, hover) {
            app.cursor = h;
            for _ in 0..frames.max(1) {
                rgba = app.frame()?;
            }
        }
        let write_png = |out: &str, rgba: &[u8]| -> anyhow::Result<()> {
            let file = std::io::BufWriter::new(std::fs::File::create(out)?);
            let mut enc = png::Encoder::new(file, app.size.0, app.size.1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header()?.write_image_data(rgba)?;
            Ok(())
        };
        if let Some(g) = &app.gpu_shot {
            rgba = crate::ui_gpu::read_back(&g.device, &g.queue, &g.tex, g.size)?.into();
            // the same frame's draw list through the CPU reference, next to it (`<out>.cpu.png`; the avatar
            // previews are left out of it)
            let cpu = rasterize_with_overlays(
                &app.session.sprites(),
                app.size.0 as usize,
                app.size.1 as usize,
                &mut app.cache,
                &[],
            );
            write_png(&format!("{out}.cpu.png"), &cpu)?;
        }
        write_png(out, &rgba)?;
        return Ok(());
    }
    // the window loads the world scene under the loading screen (`--no-preload`: after the click, as before)
    let preload = !args.iter().any(|a| a == "--no-preload");
    let el = EventLoop::new()?;
    el.set_control_flow(ControlFlow::Poll);
    let mut flow = Flow {
        menu: None,
        boot: Box::new(boot),
        boot_steps: Box::new(boot_steps),
        rebooting: None,
        hitches: None,
        window: None,
        auto_quit: args
            .iter()
            .position(|a| a == "--auto-quit")
            .and_then(|i| args.get(i + 1)?.parse().ok()),
        world: None,
        prepare,
        build,
        printed: 0,
        ticks: 0,
        tick_time: Default::default(),
        ui: Default::default(),
        root: root.to_path_buf(),
        prefetched: false,
        not_made: None,
        cache_dir: cache_dir.to_owned(),
        last_redraw: None,
        longest_frame: Default::default(),
        loading_frames: 0,
        preload,
    };
    el.run_app(&mut flow)?;
    Ok(())
}

/// winit's scroll as GLFW's y offset (one a notch).
pub(crate) fn wheel_notches(delta: winit::event::MouseScrollDelta) -> f64 {
    match delta {
        winit::event::MouseScrollDelta::LineDelta(_, y) => f64::from(y),
        winit::event::MouseScrollDelta::PixelDelta(p) => p.y / 40.0,
    }
}

/// winit's physical key as the GLFW key code a GLFW window reports for it (GLFW_KEY_*, US layout positions; -1:
/// GLFW_KEY_UNKNOWN). The game then maps it with org.lwjglx.input.KeyCodes.toLwjglKey.
pub(crate) fn glfw_key(c: winit::keyboard::KeyCode) -> i32 {
    use winit::keyboard::KeyCode as K;
    let letters = [
        K::KeyA,
        K::KeyB,
        K::KeyC,
        K::KeyD,
        K::KeyE,
        K::KeyF,
        K::KeyG,
        K::KeyH,
        K::KeyI,
        K::KeyJ,
        K::KeyK,
        K::KeyL,
        K::KeyM,
        K::KeyN,
        K::KeyO,
        K::KeyP,
        K::KeyQ,
        K::KeyR,
        K::KeyS,
        K::KeyT,
        K::KeyU,
        K::KeyV,
        K::KeyW,
        K::KeyX,
        K::KeyY,
        K::KeyZ,
    ];
    if let Some(i) = letters.iter().position(|&k| k == c) {
        return 65 + i as i32;
    }
    let digits = [
        K::Digit0,
        K::Digit1,
        K::Digit2,
        K::Digit3,
        K::Digit4,
        K::Digit5,
        K::Digit6,
        K::Digit7,
        K::Digit8,
        K::Digit9,
    ];
    if let Some(i) = digits.iter().position(|&k| k == c) {
        return 48 + i as i32;
    }
    let numpad = [
        K::Numpad0,
        K::Numpad1,
        K::Numpad2,
        K::Numpad3,
        K::Numpad4,
        K::Numpad5,
        K::Numpad6,
        K::Numpad7,
        K::Numpad8,
        K::Numpad9,
    ];
    if let Some(i) = numpad.iter().position(|&k| k == c) {
        return 320 + i as i32;
    }
    let f = [
        K::F1,
        K::F2,
        K::F3,
        K::F4,
        K::F5,
        K::F6,
        K::F7,
        K::F8,
        K::F9,
        K::F10,
        K::F11,
        K::F12,
        K::F13,
        K::F14,
        K::F15,
        K::F16,
        K::F17,
        K::F18,
        K::F19,
        K::F20,
        K::F21,
        K::F22,
        K::F23,
        K::F24,
        K::F25,
    ];
    if let Some(i) = f.iter().position(|&k| k == c) {
        return 290 + i as i32;
    }
    match c {
        K::Space => 32,
        K::Quote => 39,
        K::Comma => 44,
        K::Minus => 45,
        K::Period => 46,
        K::Slash => 47,
        K::Semicolon => 59,
        K::Equal => 61,
        K::BracketLeft => 91,
        K::Backslash => 92,
        K::BracketRight => 93,
        K::Backquote => 96,
        K::IntlBackslash => 162,
        K::Escape => 256,
        K::Enter => 257,
        K::Tab => 258,
        K::Backspace => 259,
        K::Insert => 260,
        K::Delete => 261,
        K::ArrowRight => 262,
        K::ArrowLeft => 263,
        K::ArrowDown => 264,
        K::ArrowUp => 265,
        K::PageUp => 266,
        K::PageDown => 267,
        K::Home => 268,
        K::End => 269,
        K::CapsLock => 280,
        K::ScrollLock => 281,
        K::NumLock => 282,
        K::PrintScreen => 283,
        K::Pause => 284,
        K::NumpadDecimal => 330,
        K::NumpadDivide => 331,
        K::NumpadMultiply => 332,
        K::NumpadSubtract => 333,
        K::NumpadAdd => 334,
        K::NumpadEnter => 335,
        K::NumpadEqual => 336,
        K::ShiftLeft => 340,
        K::ControlLeft => 341,
        K::AltLeft => 342,
        K::SuperLeft => 343,
        K::ShiftRight => 344,
        K::ControlRight => 345,
        K::AltRight => 346,
        K::SuperRight => 347,
        K::ContextMenu => 348,
        _ => -1,
    }
}

/// The events GLFW's key and character callbacks give for one of the window's; it types no control characters.
pub(crate) fn key_events(event: &winit::event::KeyEvent) -> Vec<KeyEvent> {
    use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
    let down = event.state.is_pressed();
    let mut all = Vec::new();
    if let winit::keyboard::PhysicalKey::Code(c) = event.physical_key {
        all.push(KeyEvent {
            key: zomboid_engine::org::lwjglx::input::key_codes::to_lwjgl_key(glfw_key(c)),
            down,
            character: 0,
        });
    }
    if let Some(text) = event.text_with_all_modifiers().filter(|_| down) {
        let typed = text.chars().filter(|c| !c.is_control());
        let units = typed.collect::<String>();
        all.extend(units.encode_utf16().map(|character| KeyEvent {
            key: 0,
            down,
            character,
        }));
    }
    all
}

/// GLFW's clipboard functions; a clipboard that fails reads empty, as Clipboard.getClipboard catches
struct SystemClipboard;

impl zomboid_engine::zombie::lua::text_entry::ClipboardHost for SystemClipboard {
    fn get(&self) -> String {
        let text = arboard::Clipboard::new().and_then(|mut c| c.get_text());
        text.unwrap_or_default()
    }
    fn set(&self, text: &str) {
        if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
            log::warn!("the clipboard: {e}");
        }
    }
}

/// A menu frame kept for the next: its size, its draws and its pixels.
type LastMenuFrame = (
    (u32, u32),
    Vec<zomboid_engine::zombie::core::textures::texture_draw::TextureDraw>,
    std::sync::Arc<[u8]>,
);

/// The menu's frame times (`ZRS_FRAME_TIMES=1`): the session's frame (Lua, UI, video, previews) and the rasterizing.
#[derive(Default)]
struct FrameTimes {
    n: u32,
    logic: std::time::Duration,
    raster: std::time::Duration,
}

impl FrameTimes {
    fn add(&mut self, size: (u32, u32), logic: std::time::Duration, raster: std::time::Duration) {
        if std::env::var_os("ZRS_FRAME_TIMES").is_none() {
            return;
        }
        self.n += 1;
        self.logic += logic;
        self.raster += raster;
        if self.n == 60 {
            eprintln!(
                "frame-times {}x{}: logic {:.2} ms, raster {:.2} ms (mean of 60)",
                size.0,
                size.1,
                self.logic.as_secs_f64() * 1000.0 / 60.0,
                self.raster.as_secs_f64() * 1000.0 / 60.0
            );
            *self = FrameTimes::default();
        }
    }
}

#[cfg(test)]
mod pointer_tests {
    use super::PointerEdges;

    #[test]
    fn quick_click_survives_one_event_batch() {
        let mut pending = PointerEdges::default();
        let mut buttons = [false; 8];
        pending.push((32, 18), &mut buttons, 0, true);
        pending.push((32, 18), &mut buttons, 0, true);
        pending.push((34, 19), &mut buttons, 0, false);
        let (xy, down) = pending.0.pop_front().unwrap();
        assert_eq!(xy, (32, 18));
        assert!(down[0]);
        assert_eq!(pending.0.pop_front(), Some(((34, 19), [false; 8])));
        assert!(pending.0.is_empty());
    }

    #[test]
    fn focus_loss_cancels_pending_clicks() {
        let mut pending = PointerEdges::default();
        let mut buttons = [false; 8];
        pending.push((100, 80), &mut buttons, 0, true);
        pending.push((100, 80), &mut buttons, 1, true);
        pending.blur(&mut buttons);
        assert_eq!(buttons, [false; 8]);
        assert_eq!(pending.0.pop_front(), Some(((-1, -1), [false; 8])));
        assert!(pending.0.is_empty());
    }
}
