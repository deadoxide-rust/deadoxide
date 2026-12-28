//! Zomboid-rs client. `zomboid-client <root> [cell] [--shot out.png [cx cy zoom w h]]`, or the ported main menu:
//! `zomboid-client <root> --menu [--cachedir <dir>] [--shot out.png] [--preview] [--loading]` (see menu.rs; `--preview` lets
//! the main menu open with the sub-screens not ported yet left empty, not the original's behaviour).
mod character_renderer;
mod clock_overlay;
mod cursor;
mod desktop_animals;
mod desktop_climate;
mod desktop_corpses;
mod desktop_eating;
mod desktop_inventory;
mod desktop_player;
mod desktop_sight;
mod desktop_vehicles;
mod desktop_zombie_paths;
mod desktop_zombies;
mod display;
mod inventory_panel;
mod light;
mod lighting;
mod lua_inventory;
mod lua_ui_renderer;
mod menu;
mod menu_avatar;
mod new_game_save;
mod new_game_trace;
mod player_climb_trace;
mod player_collision_trace;
mod player_door_trace;
mod player_fall_trace;
mod player_melee_trace;
mod player_scene;
mod player_shove_trace;
mod saved_player_keys;
mod session_ui;
mod ui_gpu;
mod vehicle_renderer;
mod zombie_outfit_visual;
use character_renderer::{CharacterRenderer, CharacterView};
use desktop_player::DesktopPlayer;
use zomboid_engine::zombie::characters::player_window::WindowMutation;
use zomboid_engine::zombie::iso::chunk_save_worker;
use zomboid_engine::zombie::iso::lighting_jni::VehicleFacts;
use zomboid_engine::zombie::iso::lighting_lights::{player_torches, MovingLights};
use zomboid_engine::zombie::iso::player_camera::{CameraVehicle, Pan};
use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;
use zomboid_engine::zombie::lua::ui_runtime::MouseEvent as LuaMouseEvent;
use zomboid_engine::zombie::lua::vehicles::draw::VehicleDraw;
mod byte_cache;
mod fbo_trace;
mod flames;
mod frame_profile;
mod gpu_instance;
mod gpu_pages;
mod gpu_profile;
mod ground_items;
mod hitch;
mod hud_bridge;
mod resource_profile;
mod sound;
mod sound_trace;
mod stream_gpu;
mod texture_upload;
mod tile_depth;
mod view_options;
mod vision_shadow;
mod visual_interpolation;
mod weather_renderer;
mod world_depth;
use scene::*;
use sim::{Player, World, TICK_HZ};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use wgpu::util::DeviceExt;
use winit::{
    application::ApplicationHandler,
    event::*,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};
use zomboid_scene::async_stream::{AsyncWorldStreamer, Completion};
use zomboid_scene::{scene, sim};

/// Startup phase timer: the time since the previous phase mark goes to the stutter log (of this thread) and, with
/// `--start-phases`, is printed (of this process).
pub(crate) fn start_phase(label: &str) {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    thread_local! {
        static MARK: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    }
    if let Some(mark) = MARK.replace(Some(std::time::Instant::now())) {
        zomboid_engine::perf::note(format!("to '{label}'"), frame_profile::ms(mark));
    }
    if !std::env::args().any(|a| a == "--start-phases") {
        return;
    }
    let now = std::time::Instant::now();
    if let Ok(mut last) = LAST.lock() {
        let dt = last.map_or(0.0, |t| now.duration_since(t).as_secs_f64() * 1000.0);
        eprintln!(
            "[start-phase] {label}: +{dt:.0} ms ({:?})",
            std::thread::current().id()
        );
        *last = Some(now);
    }
}

/// `IsoChunkMap.chunkGridWidth / 2`: the chunk window's radius around the player, which the loading of a game from the menu
/// sets (`calc_chunk_width`). A run without the menu (captures, traces) has 9x9 chunks unless `--stream-radius` is given.
static CHUNK_MAP_RADIUS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(4);

/// GameLoadingState.enter: `IsoChunkMap.CalcChunkWidth()` for the window's size; a game keeps it when the window is resized.
fn calc_chunk_width(size: (u32, u32)) {
    let radius = desktop_vehicles::chunk_grid_width(size) / 2;
    CHUNK_MAP_RADIUS.store(radius, std::sync::atomic::Ordering::Relaxed);
}

/// The chunk window's radius: `--stream-radius` of `args`, else the chunk map's.
fn stream_radius(args: &[String]) -> anyhow::Result<i32> {
    args.iter()
        .position(|s| s == "--stream-radius")
        .and_then(|i| args.get(i + 1))
        .map_or_else(
            || Ok(CHUNK_MAP_RADIUS.load(std::sync::atomic::Ordering::Relaxed)),
            |s| s.parse(),
        )
        .map_err(|e| anyhow::anyhow!("--stream-radius: {e}"))
}

/// `stream_radius` of the process' own arguments (a value that is no number is reported by the scene itself).
fn process_stream_radius() -> i32 {
    let radius = CHUNK_MAP_RADIUS.load(std::sync::atomic::Ordering::Relaxed);
    stream_radius(&std::env::args().collect::<Vec<_>>()).unwrap_or(radius)
}

/// The World Streamer worker the menu's loading screen started before the click (`prefetch_world`), with what
/// `run_main_with_character` shares with it.
struct PrefetchedStreamer {
    root: std::path::PathBuf,
    save_dir: std::path::PathBuf,
    player: (f32, f32),
    radius: i32,
    streamer: AsyncWorldStreamer,
    decoded_pages: zomboid_content::atlas::SharedDecodedPages,
    world_metadata: zomboid_engine::zombie::iso::iso_world::SharedWorldMetadata,
    /// The worker's first snapshot is ready to be taken
    ready: bool,
}

thread_local! {
    static PREFETCH: std::cell::RefCell<Option<PrefetchedStreamer>> = const { std::cell::RefCell::new(None) };
}

/// The decoded texture pages kept while the world loads (the World Streamer's atlas and the GPU pages read the same
/// ones), and once it is on screen (a chunk's new pages, of 8 to 16 MiB each, are read twice within moments).
const DECODED_PAGES_LOADING: usize = 128 << 20;
const DECODED_PAGES_IN_GAME: usize = 64 << 20;

/// GameLoadingState's world load runs on its own thread in the original, so the world's chunks are being streamed
/// by the time "click to start" shows. Here the menu session's load is on the main thread and the scene is built
/// after the click, so the World Streamer worker (the slow, `Send` part: IsoWorld.init, WorldGen, atlas) is started
/// as soon as the loading screen has the player, on the same arguments `run_main_with_character` gives it after the
/// click (`take_prefetched_streamer` checks them). Nothing else of the scene crosses threads.
fn prefetch_world(
    root: &std::path::Path,
    start: &zomboid_engine::zombie::lua::world_init_host::WorldStart,
    menu_load: &mut zomboid_engine::zombie::lua::world_init_host::WorldLoad,
    loaded: Option<menu::LoadedWorld>,
    cache_dir: &str,
) {
    if std::env::args().any(|a| a == "--no-prefetch") {
        return;
    }
    let player = (start.x, start.y);
    let decoded_pages = zomboid_content::atlas::SharedDecodedPages::new(DECODED_PAGES_LOADING);
    let world_metadata = zomboid_engine::zombie::iso::iso_world::SharedWorldMetadata::default();
    let menu_world = loaded.map(|(scripts, meta_grid)| scene::MenuWorld {
        scripts: Some(scripts),
        meta_grid,
    });
    // GameLoadingState.run: a new game's GameWindow.save comes before "click to start"; the worker reads that save
    if let Some(Err(e)) = menu_world.as_ref().map(|w| write_new_game(start, w)) {
        log::warn!("World Streamer prefetch: {e}");
        return;
    }
    // the menu session keeps its world under the scene's: they share the map headers and the sprites
    world_metadata.offer_menu(menu_load);
    // nothing of the session rolls loot (the World Streamer's tables do): 36 MB
    menu_load.item_picker = Default::default();
    start_phase("prefetch: spawning World Streamer worker");
    let radius = process_stream_radius();
    match spawn_world_streamer(
        root,
        Some(&start.save_dir),
        player,
        radius,
        // `--persist-worldgen`, as the scene has it
        start.character.is_some() || new_game_save::writes_chunks(&start.save_dir),
        Some(cache_dir),
        (Some(decoded_pages.clone()), Some(world_metadata.clone())),
        menu_world,
    ) {
        Ok(streamer) => PREFETCH.with(|p| {
            *p.borrow_mut() = Some(PrefetchedStreamer {
                root: root.to_path_buf(),
                save_dir: start.save_dir.clone(),
                player,
                radius,
                streamer,
                decoded_pages,
                world_metadata,
                ready: false,
            });
        }),
        Err(e) => log::warn!("World Streamer prefetch: {e}"),
    }
}

/// The World Streamer worker of a scene: the one that makes, fills and writes the chunks of a world with
/// `persist_worldgen`, else one that only reads (and fills the corpses of a saved game).
#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
fn spawn_world_streamer(
    root: &std::path::Path,
    save: Option<&std::path::Path>,
    player: (f32, f32),
    radius: i32,
    persist_worldgen: bool,
    cache_dir: Option<&str>,
    (pages, metadata): (
        Option<zomboid_content::atlas::SharedDecodedPages>,
        Option<zomboid_engine::zombie::iso::iso_world::SharedWorldMetadata>,
    ),
    menu: Option<scene::MenuWorld>,
) -> Result<AsyncWorldStreamer, String> {
    let root = root.to_path_buf();
    let Some(save) = save.map(std::path::Path::to_path_buf) else {
        if persist_worldgen {
            return Err("missing --save directory".into());
        }
        return AsyncWorldStreamer::spawn_with_menu(
            root, None, player, radius, false, pages, metadata, menu,
        );
    };
    let mut sandbox = zomboid_engine::zombie::sandbox_options::SandboxOptions::new();
    if let Ok(bytes) = std::fs::read(save.join("map_sand.bin")) {
        sandbox.load(&bytes)?;
    }
    // the clock the scene's world starts with
    let clock = zomboid_content::save::load_game_time(&save.join("map_t.bin"))
        .ok()
        .zip(zomboid_content::sandbox::load_day_length(&save.join("map_sand.bin")).ok())
        .and_then(|(time, day)| sim::GameClock::from_save(&time, &day));
    let new_world = zomboid_scene::async_stream::NewWorld {
        sandbox,
        clock: DesktopPlayer::inventory_clock(clock.as_ref()),
        cache_dir: cache_dir.map_or_else(|| save.to_string_lossy().into_owned(), str::to_owned),
    };
    AsyncWorldStreamer::spawn_new_world(
        root,
        save,
        player,
        radius,
        persist_worldgen,
        pages,
        metadata,
        menu,
        new_world,
    )
}

/// The death screen's new character in players.db.
pub(crate) fn write_respawned_player(
    start: &zomboid_engine::zombie::lua::world_init_host::WorldStart,
) -> Result<(), String> {
    let character = start.character.as_ref().ok_or("no new character")?;
    new_game_save::write_respawned_player(&start.save_dir, character, (start.x, start.y, start.z))
}

/// The first save of a new game (`new_game_save::write_initial`, once); nothing for a loaded one.
fn write_new_game(
    start: &zomboid_engine::zombie::lua::world_init_host::WorldStart,
    world: &scene::MenuWorld,
) -> Result<(), String> {
    let Some(character) = &start.character else {
        return Ok(());
    };
    new_game_save::write_initial(
        &start.save_dir,
        world,
        character,
        (start.x, start.y, start.z),
        &start.game_map,
        &start.game_time,
        start.sandbox_bin.as_deref(),
    )
}

/// Whether `prefetch_world` started a worker whose first snapshot is not ready yet (WorldStreamer.isBusy).
fn prefetch_busy() -> bool {
    PREFETCH.with(|p| match p.borrow_mut().as_mut() {
        Some(f) if !f.ready => {
            f.ready = f.streamer.has_completion();
            if f.ready {
                start_phase("prefetch: first snapshot ready");
            }
            !f.ready
        }
        _ => false,
    })
}

/// The prefetched worker when it was started for exactly this world, else None (a worker for another world stays
/// parked and is dropped with the process).
fn take_prefetched_streamer(
    root: &std::path::Path,
    save_dir: Option<&std::path::Path>,
    player: (f32, f32),
    radius: i32,
) -> Option<PrefetchedStreamer> {
    PREFETCH.with(|p| {
        let mut p = p.borrow_mut();
        let ok = p.as_ref().is_some_and(|f| {
            f.root == root
                && Some(f.save_dir.as_path()) == save_dir
                && f.player == player
                && f.radius == radius
        });
        if ok {
            p.take()
        } else {
            None
        }
    })
}

/// The world scene being made under the menu's loading screen while the GameLoadingThread waits at `assetLock2`
/// (`MenuSession::client_assets_loading`): in the original that thread and the asset threads have loaded the world
/// when "click to start" shows, so the click only changes state. Here the App (`run_main_with_character`) and the
/// GPU parts `resumed` makes (`LiveParts`) are made one stage per loading-screen frame, the world renderer's
/// scene-free part (`Gfx::new_unbound`) on its own thread, on the menu's own device. Scheduling only: the same calls
/// with the same arguments as after the click.
struct PreparingWorld {
    start: (std::path::PathBuf, f32, f32, f32),
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    size: (u32, u32),
    gfx_job: Option<std::thread::JoinHandle<Result<Gfx, String>>>,
    /// the player's `.X` animations parsed ahead (AnimationClips preparse_x_files), and its other files
    x_preparse: Option<
        std::thread::JoinHandle<
            Option<zomboid_engine::zombie::core::skinnedmodel::advancedanimation::animation_set::AnimationSet>,
        >,
    >,
    /// the renderer from `gfx_job`, while the scene's source pages decode (`page_requests`)
    gfx: Option<Gfx>,
    page_requests: Option<Vec<gpu_pages::PageRequest>>,
    app: Option<App>,
    parts: Option<LiveParts>,
    /// made: `take_prepared_world` hands the App over
    ready: bool,
}

thread_local! {
    /// The player of a continued game was not saved: the session's files would be of a later day than the player.
    pub(crate) static PLAYER_NOT_SAVED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The next `exiting` is a save of the game that goes on
    pub(crate) static SAVE_IN_GAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Chunks were hot saved and the player after them: the session's files are due (`MenuSession::hot_save`), with these
    /// rooms and buildings of the scene
    pub(crate) static HOT_SAVED: std::cell::Cell<Option<Vec<u8>>> = const { std::cell::Cell::new(None) };
    /// Set by the menu's flow while it asks the world scene to save and leave for the main menu; the scene clears it
    /// once it has saved.
    pub(crate) static TO_MENU: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PREPARING: std::cell::RefCell<Option<PreparingWorld>> = const { std::cell::RefCell::new(None) };
}

fn start_key(
    start: &zomboid_engine::zombie::lua::world_init_host::WorldStart,
) -> (std::path::PathBuf, f32, f32, f32) {
    (start.save_dir.clone(), start.x, start.y, start.z)
}

/// One stage of the world scene for `start` under the loading screen (PreparingWorld); true once it is made.
/// `make_app` builds the App as the click would (`run_main_with_character`).
fn prepare_world_step(
    root: &std::path::Path,
    start: &zomboid_engine::zombie::lua::world_init_host::WorldStart,
    gpu: &menu::MenuGpu<'_>,
    make_app: impl FnOnce() -> anyhow::Result<App>,
) -> anyhow::Result<bool> {
    let key = start_key(start);
    let fresh = PREPARING.with(|p| p.borrow().as_ref().is_none_or(|w| w.start != key));
    if fresh {
        // the world renderer's scene-free part, on the pages cache the prefetched World Streamer shares with the
        // scene (`Gfx::new` gets it from `scene.shared_decoded_pages()`); without that worker it is made on this
        // thread after the scene, as `resumed` does
        let pages = PREFETCH.with(|p| p.borrow().as_ref().map(|f| f.decoded_pages.clone()));
        let fbo = !std::env::args().any(|s| s == "--direct-depth");
        let gfx_job = match pages {
            Some(pages) if !std::env::args().any(|s| s == "--legacy-player") => {
                let (device, queue, format) = (gpu.device.clone(), gpu.queue.clone(), gpu.format);
                let root = root.to_path_buf();
                start_phase("prepare: world renderer thread spawned");
                Some(
                    std::thread::Builder::new()
                        .name("world-renderer-init".into())
                        .spawn(move || {
                            let gfx = Gfx::new_unbound(
                                device,
                                queue,
                                format,
                                None,
                                true,
                                &root,
                                fbo,
                                Some(pages),
                            );
                            start_phase("prepare: world renderer made (its thread)");
                            gfx
                        })?,
                )
            }
            _ => None,
        };
        let fs_root = root.to_path_buf();
        let x_preparse = std::thread::Builder::new()
            .name("x-preparse-start".into())
            .spawn(move || {
                use zomboid_engine::zombie::core::skinnedmodel::animation::animation_clips;
                // an error comes again, and is reported, where the player is made
                let fs =
                    zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem::init_again(&fs_root)
                        .ok()?;
                let job = animation_clips::preparse_x_files(&fs, "Human");
                let set = zomboid_engine::zombie::characters::player_controller::PlayerLocomotionAssets::load_animation_set(&fs).ok();
                if let Ok(job) = job {
                    let _ = job.join();
                }
                start_phase("prepare: player animations parsed (their thread)");
                set
            })
            .ok();
        PREPARING.with(|p| {
            *p.borrow_mut() = Some(PreparingWorld {
                start: key,
                instance: gpu.instance.clone(),
                adapter: gpu.adapter.clone(),
                device: gpu.device.clone(),
                queue: gpu.queue.clone(),
                format: gpu.format,
                size: gpu.size,
                gfx_job,
                x_preparse,
                gfx: None,
                page_requests: None,
                app: None,
                parts: None,
                ready: false,
            });
        });
        return Ok(false);
    }
    PREPARING.with(|p| -> anyhow::Result<bool> {
        let mut p = p.borrow_mut();
        let Some(w) = p.as_mut() else {
            return Ok(false);
        };
        if w.ready {
            return Ok(true);
        }
        // the scene takes its chunks from the worker's first snapshot (WorldStreamer.isBusy)
        if prefetch_busy() {
            return Ok(false);
        }
        let Some(app) = w.app.as_mut() else {
            let r = make_app();
            match r {
                Ok(app) => w.app = Some(app),
                Err(e) => {
                    *p = None;
                    return Err(e);
                }
            }
            return Ok(false);
        };
        let failed = |p: &mut Option<PreparingWorld>, e: String| {
            *p = None;
            Err(anyhow::anyhow!(e))
        };
        // the renderer's thread, then the scene's source pages decoded on its page workers, polled once a frame (what
        // `bind_scene`'s sync would wait for): beside the stages of the player, which do not need them
        let page_mode = (app.real_player.is_some() || app.pending_player.is_some()) && app.fbo;
        if page_mode && w.gfx_job.as_ref().is_some_and(|j| j.is_finished()) {
            let made = w.gfx_job.take().map_or_else(
                || Err("no world renderer thread".to_string()),
                |job| {
                    job.join()
                        .map_err(|_| "world renderer thread panicked".to_string())?
                },
            );
            match made.and_then(|g| {
                let requests = match &g.world_depth {
                    Some(d) => d.scene_page_requests(&app.scene)?,
                    None => None,
                };
                Ok((g, requests))
            }) {
                Ok((g, requests)) => {
                    w.gfx = Some(g);
                    w.page_requests = requests;
                }
                Err(e) => return failed(&mut p, format!("world renderer initialization: {e}")),
            }
            start_phase("prepare: world renderer taken from its thread");
            return Ok(false);
        }
        if let (Some(g), Some(requests)) = (w.gfx.as_mut(), w.page_requests.as_ref()) {
            let ready = match g.world_depth.as_mut() {
                Some(d) => d.poll_page_requests(&g.device, &g.queue, requests),
                None => Ok(true),
            };
            match ready {
                Ok(true) => {
                    w.page_requests = None;
                    start_phase("prepare: scene source pages decoded");
                }
                Ok(false) => {}
                Err(e) => return failed(&mut p, format!("world renderer pages: {e}")),
            }
        }
        // the native player, a stage per frame, once its animations are parsed
        if let Some(pending) = &mut app.pending_player {
            if w.x_preparse.as_ref().is_some_and(|j| !j.is_finished()) {
                return Ok(false);
            }
            if let Some(animation_set) = w.x_preparse.take().and_then(|j| j.join().ok().flatten()) {
                let fs = zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem::init_again(
                    &pending.root,
                );
                pending.files = fs
                    .ok()
                    .map(|fs| desktop_player::PlayerFiles { fs, animation_set });
                return Ok(false);
            }
            // the population's library starts on its thread
            let starting = pending.player.as_ref();
            if starting.is_some_and(|p| p.population_starting()) {
                return Ok(false);
            }
            if let Err(e) = app.player_step() {
                return failed(&mut p, e.to_string());
            }
            return Ok(false);
        }
        if w.gfx_job.is_some() && page_mode || w.page_requests.is_some() {
            return Ok(false);
        }
        match w.parts.as_mut() {
            None => {
                let gfx = match w.gfx.take() {
                    Some(mut g) => g.bind_scene(&app.scene).map(|()| g),
                    None => Gfx::new(
                        w.device.clone(),
                        w.queue.clone(),
                        w.format,
                        &app.scene,
                        app.real_player.is_some(),
                        &app.root,
                        app.fbo,
                    ),
                };
                start_phase("prepare: world renderer bound to the scene");
                match gfx.and_then(|g| app.live_parts(g, w.format, w.size)) {
                    Ok(parts) => w.parts = Some(parts),
                    Err(e) => return failed(&mut p, format!("world renderer initialization: {e}")),
                }
                Ok(false)
            }
            Some(parts) if !parts.done() => {
                if let Err(e) = app.live_parts_step(parts, true) {
                    return failed(&mut p, e);
                }
                Ok(false)
            }
            Some(_) => {
                let (Some(mut app), Some(parts)) = (w.app.take(), w.parts.take()) else {
                    return Ok(false);
                };
                app.prepared_gpu = Some(PreparedGpu {
                    instance: w.instance.clone(),
                    adapter: w.adapter.clone(),
                    parts,
                });
                w.app = Some(app);
                w.ready = true;
                start_phase("prepare: world scene made before the click");
                Ok(true)
            }
        }
    })
}

/// The world scene `prepare_world_step` made for exactly this start, else None.
fn take_prepared_world(
    start: &zomboid_engine::zombie::lua::world_init_host::WorldStart,
) -> Option<App> {
    PREPARING.with(|p| {
        let mut p = p.borrow_mut();
        let ok = p
            .as_ref()
            .is_some_and(|w| w.ready && w.start == start_key(start));
        if ok {
            p.take().and_then(|w| w.app)
        } else {
            None
        }
    })
}

/// Whether `prepare_world_step` has made the world scene (the click then needs no copy of the menu's world).
pub(crate) fn world_prepared() -> bool {
    PREPARING.with(|p| p.borrow().as_ref().is_some_and(|w| w.ready))
}

/// What `run_main_with_character` makes the native player from: it is made after the App (`App::player_step`, two
/// stages), so that under the menu's loading screen each stage is a frame of its own (`prepare_world_step`).
struct PendingPlayer {
    a: Vec<String>,
    root: std::path::PathBuf,
    saved: Option<zomboid_content::save::SavedPlayer>,
    saved_path: Option<std::path::PathBuf>,
    selected_character: Option<zomboid_engine::zombie::lua::character_spawn::SelectedCharacter>,
    save_dir: Option<std::path::PathBuf>,
    native_export: Option<std::path::PathBuf>,
    inventory_demo: bool,
    water_demo: bool,
    equipment_demo: bool,
    cutting_demo: bool,
    firearm_demo: bool,
    food_demo: bool,
    diagnostic_zombies: bool,
    no_zombies: bool,
    /// a `--save` run (diagnostics), which leaves the save alone
    no_save: bool,
    /// read ahead on another thread, else by the first stage
    files: Option<desktop_player::PlayerFiles>,
    /// made by the first stage
    player: Option<DesktopPlayer>,
    /// the second stage is over: its zombies are left, once their library has started
    combat_made: bool,
}

impl App {
    /// One stage of the native player (`pending_player`): the DesktopPlayer with its inventory, then its combat
    /// world, live zombies and population. Nothing once it is made.
    fn player_step(&mut self) -> anyhow::Result<()> {
        let Some(mut pending) = self.pending_player.take() else {
            return Ok(());
        };
        let scene = &mut self.scene;
        let world = &mut self.world;
        if pending.player.is_none() {
            let files = pending.files.take();
            let PendingPlayer {
                a,
                root,
                saved,
                saved_path,
                selected_character,
                save_dir,
                native_export,
                inventory_demo,
                water_demo,
                equipment_demo,
                cutting_demo,
                firearm_demo,
                ..
            } = &pending;
            let saved_source = saved.as_ref().zip(saved_path.as_deref());
            let save_dir = save_dir.as_deref().map(std::path::Path::to_path_buf);
            let (inventory_demo, water_demo, equipment_demo, cutting_demo, firearm_demo) = (
                *inventory_demo,
                *water_demo,
                *equipment_demo,
                *cutting_demo,
                *firearm_demo,
            );
            if saved.as_ref().is_some_and(|p| p.dead) {
                anyhow::bail!("saved player is dead; full death/restoration is not ported (use --legacy-player to inspect the map)");
            }
            let mut player = DesktopPlayer::from_world(
                root,
                scene,
                world.player,
                world.clock.as_ref(),
                selected_character.as_ref(),
                saved_source,
                files,
            )
            .map_err(anyhow::Error::msg)?;
            if let Some(row) = &saved {
                println!(
                    "player: restored descriptor, human visual and worn outfit for {}",
                    row.name
                );
            } else if selected_character.is_some() {
                println!("player: new-game character descriptor and installed outfit applied; experimental original Human locomotion");
            }
            start_phase("DesktopPlayer::from_world");
            player
                .configure_inventory(save_dir.as_deref(), inventory_demo)
                .map_err(anyhow::Error::msg)?;
            player
                .inventory_ui
                .set_readonly_fallback(native_export.is_none());
            if let (Some(saved), Some(dir)) = (saved.as_ref(), save_dir.as_deref()) {
                let db = a
                    .iter()
                    .position(|s| s == "--save")
                    .map(|j| std::path::PathBuf::from(&a[j + 1]))
                    .filter(|p| p.is_file())
                    .unwrap_or_else(|| dir.join("players.db"));
                let restore_res =
                    i32::try_from(saved.id)
                        .map_err(|e| e.to_string())
                        .and_then(|id| {
                            if native_export.is_some() {
                                player.restore_saved_keys(scene, dir, &db, id, world.clock.as_ref())
                            } else {
                                player.restore_saved_full_inventory_readonly(
                                    scene,
                                    dir,
                                    &db,
                                    id,
                                    world.clock.as_ref(),
                                )
                            }
                        });
                match restore_res {
                    Ok(n) => {
                        println!(
                            "player: restored {n} supported saved inventory items (session only)"
                        )
                    }
                    Err(e) => log::warn!("player saved inventory restoration rejected: {e}"),
                }
            }
            start_phase("configure_inventory + restore saved inventory");
            if water_demo {
                player
                    .seed_water_demo(scene, world.clock.as_ref())
                    .map_err(anyhow::Error::msg)?;
            }
            if a.iter().any(|s| s == "--no-auto-drink") {
                player.set_auto_drink(false);
            }
            if a.iter().any(|s| s == "--window-demo") {
                anyhow::ensure!(save_dir.is_none(), "window demo requires a fresh world");
                player
                    .seed_window_demo(scene, world.clock.as_ref())
                    .map_err(anyhow::Error::msg)?;
            }
            if let Some(name) = player
                .configure_combat_demo(scene, world.clock.as_ref(), equipment_demo, cutting_demo)
                .map_err(anyhow::Error::msg)?
            {
                println!("combat demo: {name} equipped; hold RMB or Ctrl and click LMB. Shift+WASD runs when not aiming.");
            }
            if firearm_demo {
                player
                    .seed_firearm_demo(scene, world.clock.as_ref())
                    .map_err(anyhow::Error::msg)?;
                println!("firearm demo: unloaded original Pistol, magazine and three loose rounds. R reload, X rack, RMB/Ctrl aim + LMB fire. Same-level direct body-collider hits; no full ballistic physics.");
            }
            // Loading the original zombie graph, translations and script facts
            // on the first impact stalls the entire simulation/render thread.
            pending.player = Some(player);
            self.pending_player = Some(pending);
            return Ok(());
        }
        if pending.combat_made {
            let Some(player) = pending.player.take() else {
                return Ok(());
            };
            return self.finish_player(&pending.a, pending.food_demo, player);
        }
        let PendingPlayer {
            save_dir,
            diagnostic_zombies,
            no_zombies,
            no_save,
            player,
            ..
        } = &mut pending;
        let (diagnostic_zombies, no_zombies) = (*diagnostic_zombies, *no_zombies);
        let Some(mut player) = player.take() else {
            return Ok(());
        };
        start_phase("player built, before combat init");
        let started = std::time::Instant::now();
        player
            .init_combat_world(scene)
            .map_err(anyhow::Error::msg)?;
        if save_dir.is_none() && world.clock.is_none() {
            world.clock = Some(player.fresh_world_clock().map_err(anyhow::Error::msg)?);
        }
        player
            .init_live_zombies(
                scene,
                &mut world.zombies,
                world.clock.as_ref(),
                save_dir.as_deref(),
            )
            .map_err(anyhow::Error::msg)?;
        if diagnostic_zombies {
            println!("zombies: {} native actors from SYNTHETIC diagnostic positions; not the original PZ distribution",world.zombies.iter().filter(|z|z.native_owned).count());
        } else if !no_zombies {
            // without its library the world is played without zombies, and its saved ones stay as they are
            if let Err(e) = player.start_population(scene, save_dir.as_deref(), *no_save) {
                log::error!("zombies: the population did not start: {e}");
            }
        }

        start_phase("combat init + live zombies");
        println!(
            "combat: native reaction assets preloaded in {:.2}s",
            started.elapsed().as_secs_f64()
        );
        pending.combat_made = true;
        pending.player = Some(player);
        self.pending_player = Some(pending);
        Ok(())
    }

    /// The last stage of `player_step`: the zombies of the population, whose library started beside it.
    fn finish_player(
        &mut self,
        a: &[String],
        food_demo: bool,
        mut player: DesktopPlayer,
    ) -> anyhow::Result<()> {
        let scene = &mut self.scene;
        let world = &mut self.world;
        let zombies = &mut world.zombies;
        if let Err(e) = player.finish_population(scene, zombies, world.clock.as_ref()) {
            log::error!("zombies: the population did not start: {e}");
        }
        start_phase("zombies of the population");
        if food_demo {
            player
                .seed_food_demo(scene, world.clock.as_ref())
                .map_err(anyhow::Error::msg)?;
        }
        if a.iter().any(|s| s == "--diagnostic-inventory") {
            println!("inventory: I opens diagnostic inventory; arrows select, Tab cycles storage, Enter transfers");
        } else {
            println!("inventory: I opens original Lua inventory (experimental); short right click adjacent door/window opens context menu");
        }
        self.real_player = Some(player);
        // The new game's first save held the player without items; the outfit and starting items exist now.
        if let Err(e) = self.persist_new_game() {
            log::error!("new-game inventory save rejected: {e}");
        }
        Ok(())
    }
}

/// The World Streamer's first response: one full snapshot (every chunk of the window and the whole atlas), made
/// before any movement or mutation was sent to the worker.
fn accept_initial_snapshot(
    worker: &mut AsyncWorldStreamer,
    scene: &mut Scene,
) -> anyhow::Result<()> {
    let started = std::time::Instant::now();
    loop {
        let mut completions = worker.poll();
        if !completions.is_empty() {
            anyhow::ensure!(
                completions.len() == 1,
                "unexpected initial World Streamer responses"
            );
            match completions
                .pop()
                .ok_or_else(|| anyhow::anyhow!("no initial World Streamer response"))?
            {
                Completion::Prepared(snapshot) => {
                    anyhow::ensure!(
                        snapshot.atlas.is_some(),
                        "initial World Streamer snapshot has no full atlas"
                    );
                    scene.accept_stream_snapshot(snapshot)?;
                    scene.gpu_atlas_full = false;
                    scene.gpu_atlas_patches.clear();
                    break;
                }
                Completion::Failed(e) => anyhow::bail!("initial World Streamer: {e}"),
                _ => anyhow::bail!("unexpected initial World Streamer mutation"),
            }
        }
        anyhow::ensure!(
            started.elapsed().as_secs() < 60,
            "initial World Streamer snapshot timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    println!(
        "World Streamer: initial authoritative snapshot accepted in {:.2}s",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// Measured against the real game (tests/golden/spawn_rosewood): camera centre sits 56 px above the player feet at zoom 1. One sample only.
const CAM_OVER_FEET: f32 = 56.0;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CamU {
    center: [f32; 2],
    scale: [f32; 2],
    /// x = ambient multiplier on the world colour (1.0 = unlit), yzw unused
    light: [f32; 4],
}

#[derive(Clone, Copy)]
struct Camera {
    center: [f32; 2],
    zoom: f32,
    max_level: usize,
    ambient: f32,
    light_rgb: [f32; 3],
    fog: f32,
}

impl Camera {
    /// zombie.iso.PlayerCamera.getOffX/getOffY: the world is drawn at the camera's top-left offset truncated to whole
    /// world pixels (`(int)(offX + rightClickX)`, toward zero), so a camera that moves by fractions of a pixel moves
    /// the picture by whole pixels only. `center` is the fractional camera centre; the offscreen buffer is
    /// `size / zoom` world pixels wide (this renderer's `zoom` is display pixels per world pixel). `rightClickX/Y`
    /// (panning) is not ported here: 0.
    fn player_camera(mut self, size: (u32, u32)) -> Camera {
        let half_w = size.0 as f32 * 0.5 / self.zoom;
        let half_h = size.1 as f32 * 0.5 / self.zoom;
        let off_x = (self.center[0] - half_w) as i32 as f32;
        let off_y = (self.center[1] - half_h) as i32 as f32;
        self.center = [off_x + half_w, off_y + half_h];
        self
    }

    fn light_vec4(self) -> [f32; 4] {
        [
            self.light_rgb[0] * self.ambient,
            self.light_rgb[1] * self.ambient,
            self.light_rgb[2] * self.ambient,
            self.fog,
        ]
    }
}

/// Inverse of zombie.core.skinnedmodel.animation.AnimationPlayer.getRenderedAngle (`angle + PI/2`): the raw
/// `AnimationPlayer.getAngle`, which `IsoGameCharacter.getLookAngleRadians` returns (plus twist, none here) and whose
/// `(cos, sin)` is the look vector handed to `LightingJNI.updatePlayer`.
/// What `update_model_lights` hands to the character renderers: `Shader.startCharacter`'s light uniforms of the local
/// player's model and of each drawn zombie (by actor id).
#[derive(Default)]
struct ModelLights {
    player: Option<zomboid_engine::zombie::core::skinnedmodel::shader::shader::ModelLightUniforms>,
    zombies: std::collections::HashMap<
        usize,
        zomboid_engine::zombie::core::skinnedmodel::shader::shader::ModelLightUniforms,
    >,
}

/// The character fields `ModelInstance.PlayerData.updateLights` reads, and the frame's `GameTime.getMultiplier`.
struct ModelLightsInput {
    pos: [f32; 3],
    angle: f32,
    forward: [f32; 2],
    torch_strength: f32,
    player_index: Option<i32>,
    multiplier: f32,
}

/// One model's `ModelInstance.PlayerData.updateLights` from the cutaway's light map (`getCurrentSquare().lighting[0]`,
/// the square above, `isOutside`, `getRoom`), then `Shader.startCharacter`'s lights. `None` while the character's
/// square has no light yet (the model keeps the old camera light).
fn model_light_uniforms(
    map: &zomboid_scene::cutaway_view::LightMap,
    scene: &Scene,
    cutaway: &zomboid_scene::cutaway_view::CutawayView,
    data: &mut zomboid_engine::zombie::core::skinnedmodel::model::model_instance::PlayerData,
    never_done: bool,
    c: ModelLightsInput,
) -> Option<zomboid_engine::zombie::core::skinnedmodel::shader::shader::ModelLightUniforms> {
    use zomboid_engine::zombie::core::skinnedmodel::model::model_instance::{
        LightsCharacter, SquareLights,
    };
    let square = |x: i32, y: i32, z: i32| -> Option<SquareLights> {
        let l = map.get(&(x, y, z))?;
        let (outside, room) = scene.square_outside_room(x, y, z)?;
        Some(SquareLights {
            verts: [l.verts[0], l.verts[1], l.verts[2], l.verts[3]].map(|v| v as i32),
            lights: l.lights.to_vec(),
            outside,
            room: room.map(|r| cutaway.room_light_ids(r)),
        })
    };
    let [x, y, z] = c.pos;
    let (sx, sy, sz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
    let here = square(sx, sy, sz)?;
    let above = square(sx, sy, sz + 1);
    let character = LightsCharacter {
        x,
        y,
        z,
        forward_x: c.forward[0],
        forward_y: c.forward[1],
        torch_strength: c.torch_strength,
        player_index: c.player_index,
        square: Some(&here),
        above: above.as_ref(),
    };
    data.update_lights(&character, never_done, c.multiplier);
    Some(
        zomboid_engine::zombie::core::skinnedmodel::shader::shader::character_lights(
            &data.effect_lights_main,
            data.current_ambient,
            c.angle,
            c.pos,
            false,
        ),
    )
}

/// The zombies the client draws: not pending virtualization, on a resident square up to the top level shown, and
/// near the viewport (models outside it are culled before palette/upload work), and not faded out of the player's sight
/// (`Model.DrawChar`: an alpha of 0.01).
fn zombie_drawn(
    id: usize,
    actor: &zomboid_engine::zombie::characters::iso_zombie::IsoZombie,
    scene: &Scene,
    max_z: i32,
    cam: Camera,
    size: (u32, u32),
) -> bool {
    let m = &actor.character.moving;
    !actor.sp.population_virtualization_pending
        && !actor.sp.thrown.hidden
        && desktop_sight::alpha(id) >= 0.01
        && model_in_view([m.x, m.y, m.z], scene, max_z, cam, size)
}

/// AnimationPlayer.getRenderedAngle of a corpse
fn corpse_rendered_angle(c: &desktop_corpses::Corpse) -> f32 {
    c.angle + (std::f64::consts::PI / 2.0) as f32
}

fn model_in_view(
    [x, y, z]: [f32; 3],
    scene: &Scene,
    max_z: i32,
    cam: Camera,
    size: (u32, u32),
) -> bool {
    if z.floor() as i32 > max_z || scene.current_square(x, y, z).is_none() {
        return false;
    }
    let c = iso(x, y, z.floor() as i32);
    (c[0] - cam.center[0]).abs() * cam.zoom <= size.0 as f32 * 0.5 + 128.0
        && (c[1] - cam.center[1]).abs() * cam.zoom <= size.1 as f32 * 0.5 + 256.0
}

/// F8, for hitches.txt: what the player's sight makes of the zombies near and which squares near throw a shadow on it.
fn sight_report(
    scene: &Scene,
    player: &DesktopPlayer,
    map: &zomboid_scene::cutaway_view::LightMap,
) -> String {
    use std::fmt::Write;
    use zomboid_engine::zombie::iso::{
        iso_grid_square::GetSquare, iso_object::ObjectKind,
        sprite_details::iso_flag_type::IsoFlagType as F,
    };
    const NEAR: i32 = 12;
    let p = player.position();
    let (px, py, pz) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    let look = look_angle_from_rendered(player.angle()).to_degrees();
    let mut s = format!(
        "SIGHT at {:.1},{:.1},{:.0}, looks to {look:.0} degrees (0: east, 90: south)",
        p.x, p.y, p.z
    );
    for (id, a) in player.live_zombie_actors() {
        let m = &a.character.moving;
        let dist = (m.x - p.x).hypot(m.y - p.y);
        if dist > NEAR as f32 {
            continue;
        }
        let light = map.get(&(m.x.floor() as i32, m.y.floor() as i32, m.z.floor() as i32));
        let _ = write!(
            s,
            "\n    zombie {id} at {:.1},{:.1} ({dist:.1} tiles, {:.0} degrees): solid {:.2}, sees {:?}, could see {:?}",
            m.x,
            m.y,
            (m.y - p.y).atan2(m.x - p.x).to_degrees(),
            desktop_sight::alpha(id),
            light.map(|l| l.vis & 2 != 0),
            light.map(|l| l.vis & 4 != 0),
        );
    }
    let Some(st) = &scene.state else { return s };
    for y in py - NEAR..=py + NEAR {
        for x in px - NEAR..=px + NEAR {
            let Some(sq) = st.get_grid_square(x, y, pz) else {
                continue;
            };
            let blocks = |r| st.world.sprites.sprite(r).properties.has(F::blocksight);
            let tree = (sq.objects.iter())
                .any(|o| matches!(o.kind, ObjectKind::IsoTree(_)) && o.sprite.is_some_and(blocks));
            if !tree && !sq.has(F::solid) && !sq.has(F::blocksight) {
                continue;
            }
            let _ = write!(
                s,
                "\n    {x},{y} hides what is behind (solid {}, blocksight {}, tree {tree}):",
                sq.has(F::solid),
                sq.has(F::blocksight)
            );
            for r in sq.objects.iter().filter_map(|o| o.sprite) {
                let name = st.world.sprites.sprite(r).name.as_deref();
                let _ = write!(s, " {}", name.unwrap_or("?"));
            }
        }
    }
    s
}

fn look_angle_from_rendered(rendered: f32) -> f32 {
    rendered - (std::f64::consts::PI / 2.0) as f32
}

#[cfg(test)]
mod look_angle_tests {
    use super::look_angle_from_rendered;
    use zomboid_engine::zombie::iso::iso_directions::IsoDirections;

    /// The client hands the cone the look vector of a character whose forward direction is (fx, fy): the rendered
    /// angle is `atan2(fy, fx) + PI/2` (AnimationPlayer.getRenderedAngle). A 90 degree slip would turn N into E.
    #[test]
    fn cone_points_where_the_character_faces() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        // IsoDirections: N = (0,-1), E = (1,0), S = (0,1), W = (-1,0), SE = (1,1) in world tile axes
        let cases = [
            ((0.0, -1.0), IsoDirections::N),
            ((1.0, 0.0), IsoDirections::E),
            ((0.0, 1.0), IsoDirections::S),
            ((-1.0, 0.0), IsoDirections::W),
            ((h, h), IsoDirections::SE),
        ];
        for ((fx, fy), dir) in cases {
            let rendered = f32::atan2(fy, fx) + std::f32::consts::FRAC_PI_2;
            let a = look_angle_from_rendered(rendered);
            let (lx, ly) = (a.cos(), a.sin());
            assert!(
                (lx - fx).abs() < 1e-5 && (ly - fy).abs() < 1e-5,
                "look ({lx},{ly}) != forward ({fx},{fy})"
            );
            assert_eq!(IsoDirections::from_angle_xy(lx, ly), dir);
        }
    }
}

#[cfg(test)]
mod player_camera_tests {
    use super::Camera;

    fn cam(center: [f32; 2], zoom: f32) -> Camera {
        Camera {
            center,
            zoom,
            max_level: 0,
            ambient: 1.0,
            light_rgb: [1.0; 3],
            fog: 0.0,
        }
    }

    #[test]
    fn offset_is_truncated_toward_zero_to_whole_world_pixels() {
        // 1000x600 at zoom 1: off = (1500.75 - 500, 900.25 - 300) = (1000.75, 600.25) -> (1000, 600)
        assert_eq!(
            cam([1500.75, 900.25], 1.0)
                .player_camera((1000, 600))
                .center,
            [1500.0, 900.0]
        );
        // negative offsets truncate toward zero, as Java's (int): -399.3 -> -399
        assert_eq!(
            cam([100.7, 0.0], 1.0).player_camera((1000, 600)).center[0],
            101.0
        );
        // zoom 2 (display px per world px): the buffer is 500 world px wide, off = 1000.75 - 250 -> 750
        assert_eq!(
            cam([1000.75, 0.0], 2.0).player_camera((1000, 600)).center[0],
            1000.0
        );
    }
}

/// AimingReticle.getX/getY and the inverse of the actual desktop tile camera.
/// The original Core zoom is world pixels per display pixel; this renderer
/// uses its reciprocal. Camera panning on aim is not yet implemented.
fn desktop_aim_vector(
    cam: Camera,
    viewport: (u32, u32),
    cursor: [f64; 2],
    p: Mover,
) -> zomboid_engine::zombie::iso::vector2::Vector2 {
    let offscreen_zoom = 1.0 / cam.zoom;
    let reticle = cursor.map(|v| ((v as i32) as f32 * offscreen_zoom) as i32);
    let offset = [
        (cam.center[0] - viewport.0 as f32 * 0.5 * offscreen_zoom) as i32 as f32,
        (cam.center[1] - viewport.1 as f32 * 0.5 * offscreen_zoom) as i32 as f32,
    ];
    zomboid_engine::zombie::characters::player_aim::mouse_aim_vector(
        reticle,
        offset,
        [p.x, p.y, p.z],
    )
}

struct Gfx {
    gpu_profiler: Option<gpu_profile::GpuProfiler>,
    format: wgpu::TextureFormat,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    bind_layout: wgpu::BindGroupLayout,
    atlas_sampler: wgpu::Sampler,
    cam_buf: wgpu::Buffer,
    bands: BTreeMap<(i32, u8, i32), GpuInstanceBand>,
    painter_keys: Vec<stream_gpu::PainterKey>,
    layered: bool,
    world_depth: Option<world_depth::WorldDepth>,
    /// The vehicles of a game started from the menu, as the session left them
    vehicles: Option<(vehicle_renderer::VehicleRenderer, Vec<VehicleDraw>)>,
    /// and the light they throw
    vehicle_lights: MovingLights,
    depth_error: Option<String>,
    min_level: i32,
    atlas_tex: wgpu::Texture,
    player_buf: wgpu::Buffer,
    clear: [f64; 3],
    /// the wall cutaway of player 0 (zomboid-scene cutaway_view.rs) and the client's frame clock for it
    cutaway: zomboid_scene::cutaway_view::CutawayView,
    /// the view-cone shadow of VisibilityPolygon2 (created at the first lit frame)
    vision_shadow: Option<vision_shadow::VisionShadowRenderer>,
    ground_items: Option<ground_items::GroundItems>,
    ground_items_failed: bool,
    /// the player died and lies as a corpse: the living model is not drawn
    player_is_corpse: bool,
    /// the rain, snow, clouds and fog (made with the live climate)
    weather: Option<weather_renderer::Weather>,
    /// `PerformanceSettings.viewConeOpacity` (0..5, the options screen's slider)
    view_cone_opacity: i32,
    cutaway_clock: std::time::Instant,
    /// `ClimateManager.getDayLightStrength()` of the live climate; the player inputs of the visibility pass of the lighting
    /// library (`LightingJNI.updatePlayer`) are fed from the character only once it is known
    day_light_strength: Option<f32>,
    /// the ported light (lighting.rs): `--no-light` leaves `lit` false and every sprite unlit
    lit: bool,
    light: Option<lighting::ClimateLight>,
    /// `ModelInstance.playerData[0]` of the local player's model (`updateLights` once per drawn frame) and the time of
    /// the last update (`FPSTracking.frameStep`'s frame delta for `GameTime.fpsMultiplier`)
    model_lights:
        Option<zomboid_engine::zombie::core::skinnedmodel::model::model_instance::PlayerData>,
    model_lights_at: Option<std::time::Instant>,
    /// `IsoCamera.getRightClickOffX/Y`, and the mouse in display pixels (`AimingReticle`): the stencil masks' places
    right_click: [f32; 2],
    mouse: [f32; 2],
    tree_fade_at: Option<std::time::Instant>,
    /// `IsoPlayer.checkNearbyRooms` and `numNearbyBuildingsRooms != 0`
    nearby_rooms: (f32, bool),
    /// `ModelInstance.playerData[0]` of each drawn zombie's model, by actor id
    zombie_model_lights: std::collections::HashMap<
        usize,
        zomboid_engine::zombie::core::skinnedmodel::model::model_instance::PlayerData,
    >,
}

struct GpuInstanceBand {
    buffer: wgpu::Buffer,
    capacity: usize,
    count: u32,
    start: usize,
    /// CPU shadow: do not upload untouched bands after a new chunk is integrated.
    bytes: Vec<u8>,
}

/// What `IsoTree.render` asks about the player at `at` to cut the giant trees. `nearby` is `IsoPlayer.updateSoundListener`'s
/// count of the rooms around, taken again every 30 steps of 1/30 s. NOT PORTED: a room the player built counts as a room in
/// `IsoGridSquare.isInARoom`.
fn tree_cut(
    scene: &Scene,
    player: &DesktopPlayer,
    at: [f32; 3],
    thirty: f32,
    nearby: &mut (f32, bool),
) -> world_depth::TreeCut {
    use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
    let [x, y, z] = at.map(|v| v.floor() as i32);
    let state = scene.state.as_ref();
    nearby.0 -= thirty;
    if nearby.0 <= 0.0 {
        *nearby = (
            30.0,
            // IsoMetaGrid.countNearbyBuildingsRooms: only "none or some" is asked, and a building is in the list for a room
            state.is_some_and(|s| {
                let grid = &s.world.meta_grid;
                !(grid.get_buildings_intersecting(x - 20, y - 20, 40, 40)).is_empty()
            }),
        );
    }
    // IsoRoom.getRectsBounds
    let room = state.and_then(|s| {
        let grid = &s.world.meta_grid;
        let room = s.get_grid_square(x, y, z)?.room?;
        let rects = &grid.room(grid.iso_rooms.get(room)?.def).rects;
        let x1 = rects.iter().map(|r| r.x).min()?;
        let y1 = rects.iter().map(|r| r.y).min()?;
        let x2 = rects.iter().map(|r| r.get_x2()).max()?;
        let y2 = rects.iter().map(|r| r.get_y2()).max()?;
        Some([x1, y1, x2 - x1, y2 - y1])
    });
    let c = &player.controller.player;
    world_depth::TreeCut {
        at: [at[0], at[1]],
        aiming: c.aiming,
        near_room: nearby.1 && room.is_none(),
        room,
        driving: player.vehicle.map(|v| {
            let f = c.base.forward_direction;
            let [sx, sy] = v.velocity;
            let back =
                (sx * sx + sy * sy).sqrt() > 1.0 && v.forward.x * sx + v.forward.z * sy < 0.0;
            if back {
                [-f.x, -f.y]
            } else {
                [f.x, f.y]
            }
        }),
    }
}

impl Gfx {
    /// Replace the atlas for an initial snapshot or a non-append-only change.
    fn set_atlas(&mut self, scene: &Scene) {
        // The original-page renderer owns source textures independently;
        // the only texture in this legacy pipeline is the marker swatch.
        if self
            .world_depth
            .as_ref()
            .is_some_and(world_depth::WorldDepth::uses_gpu_pages)
        {
            return;
        }
        let a = &scene.atlas;
        // Reuse the allocated texture and bind group if a repack retains its extent.
        // This avoids an extra GPU allocation and pipeline rebind on such updates.
        let extent = self.atlas_tex.size();
        if extent.width == a.width
            && extent.height == a.height
            && extent.depth_or_array_layers == a.layers
        {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.atlas_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &a.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(a.width * 4),
                    rows_per_image: Some(a.height),
                },
                extent,
            );
            return;
        }
        let tex = self.device.create_texture_with_data(
            &self.queue,
            &wgpu::TextureDescriptor {
                label: Some("stream atlas"),
                size: wgpu::Extent3d {
                    width: a.width,
                    height: a.height,
                    depth_or_array_layers: a.layers,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &a.rgba,
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        self.bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stream atlas bind"),
            layout: &self.bind_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.cam_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                },
            ],
        });
        self.atlas_tex = tex;
    }
    /// Growing an append-only atlas must not re-upload its previously known
    /// pixels from the CPU. Copy them on the GPU and upload only new rectangles.
    /// Existing sprite placements remain stable in the streaming atlas.
    fn grow_stream_atlas(&mut self, layers: u32) -> Result<(), String> {
        let old = self.atlas_tex.size();
        if old.depth_or_array_layers == layers {
            return Ok(());
        }
        if layers < old.depth_or_array_layers
            || layers > self.device.limits().max_texture_array_layers
        {
            return Err("invalid streamed atlas growth".into());
        }
        let grown = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("grown stream atlas"),
            size: wgpu::Extent3d {
                width: old.width,
                height: old.height,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("grow stream atlas copy"),
            });
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.atlas_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &grown,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            old,
        );
        self.queue.submit([encoder.finish()]);
        let view = grown.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        self.bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("grown stream atlas bind"),
            layout: &self.bind_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.cam_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                },
            ],
        });
        self.atlas_tex = grown;
        Ok(())
    }

    /// One staging buffer and submission for a group of append-only rectangles.
    fn patch_atlas(&self, patches: &[zomboid_content::atlas::AtlasPatch]) -> Result<(), String> {
        texture_upload::upload_rects(
            &self.device,
            &self.queue,
            &self.atlas_tex,
            4,
            patches.iter().map(|p| texture_upload::TextureRect {
                layer: p.layer,
                x: p.x,
                y: p.y,
                width: p.width,
                height: p.height,
                bytes: &p.rgba,
            }),
        )
    }

    /// Keep the exact (z, y, x) painter order with separate GPU buffers for
    /// eight-row bands. IsoChunkMap.doLoadGridsquare only changes local squares;
    /// wgpu likewise need not receive the entire window for every chunk.
    fn set_instances(&mut self, scene: &Scene) {
        if let Some(depth) = &mut self.world_depth {
            self.depth_error = depth
                .sync(&self.device, &self.queue, &self.atlas_tex, scene)
                .err();
            if let Some(e) = &self.depth_error {
                log::error!("shared depth update: {e}");
            }
            self.min_level = scene.min_level;
            return;
        }
        let mut next = BTreeMap::new();
        let mut uploaded = 0usize;
        let mut unchanged = 0usize;
        let item_size = std::mem::size_of::<Instance>();
        let order = stream_gpu::painter_order(&scene.meta, &scene.floor_pass, self.layered);
        self.painter_keys = order.iter().map(|(_, key)| *key).collect();
        let mut scratch = Vec::new();
        for slice in stream_gpu::partition_bands(&self.painter_keys) {
            let key = (slice.z, slice.phase, slice.y_band);
            let (start, end) = (slice.start, slice.end);
            scratch.clear();
            scratch.extend(order[start..end].iter().map(|(i, _)| scene.instances[*i]));
            let bytes: &[u8] = bytemuck::cast_slice(&scratch);
            let count = (end - start) as u32;
            let mut band = if let Some(band) = self.bands.remove(&key) {
                band
            } else {
                let capacity = bytes.len().next_power_of_two().max(item_size);
                GpuInstanceBand {
                    buffer: self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("stream instance band"),
                        size: capacity as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                    capacity,
                    count: 0,
                    start,
                    bytes: Vec::new(),
                }
            };
            if bytes.len() > band.capacity {
                band.capacity = bytes.len().next_power_of_two();
                band.buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("stream instance band grow"),
                    size: band.capacity as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                band.bytes.clear();
            }
            if band.bytes.as_slice() != bytes {
                // The insertion/removal of squares can shift following sprites
                // within this band. Upload its new contiguous image, not all bands.
                if !bytes.is_empty() {
                    self.queue.write_buffer(&band.buffer, 0, bytes);
                    uploaded += bytes.len();
                }
                band.bytes.clear();
                band.bytes.extend_from_slice(bytes);
            } else {
                unchanged += 1;
            }
            band.count = count;
            band.start = start;
            next.insert(key, band);
        }
        self.bands = next; // outgoing bands are freed with their buffers
        self.min_level = scene.min_level;
        log::trace!(
            "World Streamer GPU instances: {} bands, {} unchanged, {} bytes uploaded",
            self.bands.len(),
            unchanged,
            uploaded
        );
    }

    /// The scene accepted a snapshot: the next frames' `advance` brings it to the GPU, a part per frame. False: the
    /// renderer takes it at once.
    fn defer_instances(&mut self) -> bool {
        match &mut self.world_depth {
            Some(depth) if depth.uses_gpu_pages() => {
                depth.scene_accepted();
                true
            }
            _ => false,
        }
    }
    fn set_prepared_instances(&mut self, scene: &Scene) -> Result<(), String> {
        if let Some(depth) = &mut self.world_depth {
            depth.sync_prepared(&self.device, &self.queue, &self.atlas_tex, scene)?;
            self.depth_error = None;
            self.min_level = scene.min_level;
        } else {
            self.set_instances(scene);
        }
        Ok(())
    }
    fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        scene: &Scene,
        layered: bool,
        root: &std::path::Path,
        fbo: bool,
    ) -> Result<Self, String> {
        let a = &scene.atlas;
        let atlas = (!(layered && fbo)).then_some((a.width, a.height, a.layers, a.rgba.as_slice()));
        let mut gfx = Self::new_unbound(
            device,
            queue,
            format,
            atlas,
            layered,
            root,
            fbo,
            scene.shared_decoded_pages(),
        )?;
        gfx.bind_scene(scene)?;
        Ok(gfx)
    }

    /// What `new` makes before it reads the scene: everything when the world is drawn from the original pack pages
    /// (`atlas` None: `layered && fbo`), which needs no scene, so it can be made on another thread while the
    /// loading screen is up (`prepare_world_step`). `bind_scene` then gives it the scene.
    #[allow(clippy::too_many_arguments)]
    fn new_unbound(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        atlas: Option<(u32, u32, u32, &[u8])>,
        layered: bool,
        root: &std::path::Path,
        fbo: bool,
        shared_pages: Option<zomboid_content::atlas::SharedDecodedPages>,
    ) -> Result<Self, String> {
        let page_mode = layered && fbo;
        let marker_rgba = [255u8, 40, 40, 255, 40, 200, 60, 255];
        let (width, height, layers, rgba) = match atlas {
            Some(a) if !page_mode => a,
            _ => (2, 1, 1, marker_rgba.as_slice()),
        };
        let tex = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("atlas"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: layers,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            rgba,
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let samp = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let cam_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cam"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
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
                    resource: cam_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&samp),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sprites"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 36,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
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
        let player_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("player"),
            size: (std::mem::size_of::<Instance>() * 2048) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let world_depth = if layered {
            let mut depth = world_depth::WorldDepth::new(&device, format, root)?;
            depth.set_fbo_cache_enabled(fbo);
            depth.set_gpu_pages_enabled(root, page_mode, shared_pages)?;
            // ZOMBOID_NO_CUTAWAY=1 keeps the walls whole (the before-shot of the wall cutaway)
            if std::env::var_os("ZOMBOID_NO_CUTAWAY").is_none() {
                depth.load_cutaway_masks(&device, &queue, root);
            }
            Some(depth)
        } else {
            None
        };
        Ok(Self {
            gpu_profiler: None,
            format,
            device,
            queue,
            pipeline,
            bind,
            bind_layout: bgl,
            atlas_sampler: samp,
            cam_buf,
            bands: BTreeMap::new(),
            painter_keys: Vec::new(),
            layered,
            world_depth,
            vehicles: None,
            vehicle_lights: MovingLights::default(),
            depth_error: None,
            min_level: 0,
            atlas_tex: tex,
            player_buf,
            clear: [0.0; 3],
            cutaway: zomboid_scene::cutaway_view::CutawayView::with_radius(process_stream_radius()),
            vision_shadow: None,
            ground_items: None,
            ground_items_failed: false,
            player_is_corpse: false,
            weather: None,
            view_cone_opacity: vision_shadow::DEFAULT_VIEW_CONE_OPACITY,
            cutaway_clock: std::time::Instant::now(),
            day_light_strength: None,
            lit: !std::env::args().any(|a| a == "--no-light"),
            light: None,
            model_lights: None,
            model_lights_at: None,
            right_click: [0.0; 2],
            mouse: [0.0; 2],
            tree_fade_at: None,
            nearby_rooms: (0.0, false),
            zombie_model_lights: Default::default(),
        })
    }

    /// The scene part of `new`: its levels, clear colour and instances.
    fn bind_scene(&mut self, scene: &Scene) -> Result<(), String> {
        self.min_level = scene.min_level;
        self.clear = scene.clear.map(|c| c as f64);
        self.set_instances(scene);
        match self.depth_error.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn draw(&self, view: &wgpu::TextureView, size: (u32, u32), cam: Camera, markers: &[Instance]) {
        let cam = cam.player_camera(size);
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.draw_tiles(&mut enc, view, size, cam, markers, 0..usize::MAX, true);
        self.queue.submit([enc.finish()]);
    }

    /// Preserve the existing tile painter order around a character render pass.
    /// This is a presentation approximation, not the original shared IsoDepthHelper depth buffer.
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    fn draw_tiles(
        &self,
        enc: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size: (u32, u32),
        cam: Camera,
        markers: &[Instance],
        range: std::ops::Range<usize>,
        clear: bool,
    ) {
        let markers = &markers[..markers.len().min(2048)];
        if !markers.is_empty() {
            self.queue
                .write_buffer(&self.player_buf, 0, bytemuck::cast_slice(markers));
        }
        let u = CamU {
            center: cam.center,
            scale: [
                2.0 * cam.zoom / size.0 as f32,
                2.0 * cam.zoom / size.1 as f32,
            ],
            light: cam.light_vec4(),
        };
        self.queue
            .write_buffer(&self.cam_buf, 0, bytemuck::bytes_of(&u));
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if clear {
                            wgpu::LoadOp::Clear(wgpu::Color {
                                r: self.clear[0],
                                g: self.clear[1],
                                b: self.clear[2],
                                a: 1.0,
                            })
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            let max_z = self.min_level.saturating_add(cam.max_level as i32);
            // BTreeMap iterates in (z, 8-row band) order, exactly preserving
            // the original flat (z, y, x) painter order and alpha blending.
            for (&(z, _, _), band) in &self.bands {
                if z > max_z {
                    break;
                }
                let lo = range.start.max(band.start);
                let hi = range.end.min(band.start + band.count as usize);
                if lo < hi {
                    pass.set_vertex_buffer(0, band.buffer.slice(..));
                    pass.draw(0..4, (lo - band.start) as u32..(hi - band.start) as u32);
                }
            }
            if !markers.is_empty() {
                pass.set_vertex_buffer(0, self.player_buf.slice(..));
                pass.draw(0..4, 0..markers.len() as u32);
            }
        }
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    fn draw_player(
        &mut self,
        target: &wgpu::TextureView,
        size: (u32, u32),
        cam: Camera,
        _scene: &Scene,
        markers: &[Instance],
        player: &DesktopPlayer,
        renderer: &mut CharacterRenderer,
    ) -> Result<(), String> {
        self.draw_player_sample(
            target, size, cam, _scene, markers, player, renderer, None, None, None,
        )
    }

    /// `FPSTracking.frameStep`: `GameTime.fpsMultiplier = 60 / (1 / frame seconds)`, at most 5, then
    /// `GameTime.getMultiplier` (multiplier, bias and perObject 1). Once per drawn frame.
    fn frame_multiplier(last: &mut Option<std::time::Instant>) -> f32 {
        let now = std::time::Instant::now();
        let seconds = last.map_or(1.0 / 60.0, |t| now.duration_since(t).as_secs_f64());
        *last = Some(now);
        zomboid_engine::zombie::game_time::GameTime {
            fps_multiplier: ((60.0 * seconds) as f32).min(5.0),
            ..Default::default()
        }
        .get_multiplier()
    }

    /// `ModelInstance.updateLights` (as player 0's view, `IsoCamera.frameState.playerIndex`) for the local player and the
    /// zombies drawn this frame, then `Shader.startCharacter`'s light uniforms (`setLights` over `effectLightsMain`,
    /// `setAmbient(currentAmbient * 0.45)`). The zombie map holds only the zombies `drawn` names (`ModelInstance` data
    /// of a model that leaves the view is reused by the next one in the original: `PlayerData.pool`); a model starts
    /// again from `bNeverDone`. Empty when the ported light is off.
    fn update_model_lights(
        &mut self,
        scene: &Scene,
        player: &DesktopPlayer,
        player_pos: [f32; 3],
        player_angle: f32,
        drawn: &[(usize, ModelLightsInput)],
    ) -> ModelLights {
        use zomboid_engine::zombie::core::skinnedmodel::model::model_instance::PlayerData;
        let mut out = ModelLights::default();
        if !(self.lit && self.light.is_some()) {
            self.model_lights = None;
            self.zombie_model_lights.clear();
            return out;
        }
        let multiplier = Self::frame_multiplier(&mut self.model_lights_at);
        let Some(map) = self.cutaway.light_map() else {
            return out;
        };
        let pc = &self.controller_forward(player);
        let never_done = self.model_lights.is_none();
        let data = self.model_lights.get_or_insert_with(PlayerData::default);
        out.player = model_light_uniforms(
            &map,
            scene,
            &self.cutaway,
            data,
            never_done,
            ModelLightsInput {
                pos: player_pos,
                angle: player_angle,
                forward: *pc,
                // getActiveLightItem is the first of getActiveLightItems
                torch_strength: player.light_items().first().map_or(0.0, |l| l.strength),
                player_index: Some(0),
                multiplier,
            },
        );
        self.zombie_model_lights
            .retain(|id, _| drawn.iter().any(|(d, _)| d == id));
        for (id, input) in drawn {
            let never_done = !self.zombie_model_lights.contains_key(id);
            let data = self.zombie_model_lights.entry(*id).or_default();
            if let Some(u) = model_light_uniforms(
                &map,
                scene,
                &self.cutaway,
                data,
                never_done,
                ModelLightsInput {
                    multiplier,
                    ..*input
                },
            ) {
                out.zombies.insert(*id, u);
            }
        }
        out
    }

    /// The zombies and animals the player sees this frame, over the light map just drawn; all of them while there is none.
    fn update_sight(
        &self,
        scene: &Scene,
        player: &DesktopPlayer,
        animals: Option<&desktop_animals::AnimalRenderers>,
        sample: Option<&visual_interpolation::VisualSample>,
        cam: Camera,
        size: (u32, u32),
    ) {
        let map = self.cutaway.light_map();
        let Some(map) = map.filter(|_| self.lit && self.light.is_some()) else {
            desktop_sight::forget();
            return;
        };
        let p = sample.map_or_else(|| player.position(), |s| s.position);
        let rendered = sample.map_or_else(|| player.angle(), |s| s.angle);
        let look = look_angle_from_rendered(rendered);
        let c = &player.controller.player;
        let mut fade_rate = if c.has_trait("ShortSighted") {
            0.5
        } else {
            1.0
        };
        fade_rate *= if c.has_trait("EagleEyed") { 1.5 } else { 1.0 };
        let eyes = desktop_sight::Eyes {
            at: [p.x, p.y, p.z],
            look: [look.cos(), look.sin()],
            detection_range: desktop_sight::detection_range(c),
            asleep: c.asleep,
            view_dist: desktop_sight::view_dist(),
            fade_rate,
            lights: &map,
        };
        let body = |id, at: [f32; 3], fake_dead| {
            let [x, y, z] = at.map(|v| v.floor() as i32);
            let square = scene.square_outside_room(x, y, z);
            desktop_sight::Body {
                id,
                at,
                in_room: square.is_some_and(|(_, room)| room.is_some()),
                fake_dead,
                on_screen: model_in_view(at, scene, i32::MAX, cam, size),
            }
        };
        let zombies = player.live_zombie_actors().map(|(id, a)| {
            let m = &a.character.moving;
            body(id, [m.x, m.y, m.z], a.sp.landing.fake_dead)
        });
        // a corpse does not fade
        let animals = (animals.iter().flat_map(|a| &a.draws))
            .filter(|(_, d)| d.key.is_some())
            .map(|(id, d)| body(*id, d.at, false));
        desktop_sight::update(&eyes, zombies.chain(animals), session_ui::input().paused);
    }

    /// IsoGameCharacter.getForwardDirection of the local player.
    fn controller_forward(&self, player: &DesktopPlayer) -> [f32; 2] {
        let f = player.controller.player.base.forward_direction;
        [f.x, f.y]
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    fn draw_player_sample(
        &mut self,
        target: &wgpu::TextureView,
        size: (u32, u32),
        cam: Camera,
        scene: &Scene,
        markers: &[Instance],
        player: &DesktopPlayer,
        renderer: &mut CharacterRenderer,
        sample: Option<&visual_interpolation::VisualSample>,
        mut zombie_renderers: Option<&mut desktop_zombies::ZombieRenderers>,
        animals: Option<&mut desktop_animals::AnimalRenderers>,
    ) -> Result<(), String> {
        if let Some(e) = &self.depth_error {
            return Err(e.clone());
        }
        let cam = cam.player_camera(size);
        let p = sample.map_or_else(|| player.position(), |s| s.position);
        let z = p.z.floor() as i32;
        // FBORenderCell.renderInternal: every level up to the map's highest, and the player's alone below ground; what
        // hides the player is left out square by square (`CutawayFrame::hidden`)
        let max_z = if z >= 0
            && self
                .world_depth
                .as_ref()
                .is_some_and(|d| d.cutaway_enabled())
        {
            i32::MAX
        } else {
            self.min_level.saturating_add(cam.max_level as i32)
        };
        let center = [p.x, p.y];
        if let Some(d) = self.world_depth.as_mut() {
            // IsoTree.render: 0.045 a thirtieth of a second (GameTime.getThirtyFPSMultiplier), twice that in a vehicle
            // (the first frame draws the trees as they end up: `--shot` has no other)
            let first = self.tree_fade_at.is_none();
            let thirty = Self::frame_multiplier(&mut self.tree_fade_at) / 1.6;
            let aiming = player.controller.player.aiming;
            let driving = player.vehicle.is_some();
            d.set_tree_fade(Some(world_depth::TreeFade {
                player: [p.x.floor() as i32, p.y.floor() as i32],
                everywhere: aiming || driving,
                step: match (first, driving) {
                    (true, _) => 1.0,
                    (_, true) => 0.09 * thirty,
                    _ => 0.045 * thirty,
                },
                cut: tree_cut(
                    scene,
                    player,
                    [p.x, p.y, p.z],
                    thirty,
                    &mut self.nearby_rooms,
                ),
                mask: std::array::from_fn(|i| cam.center[i] - self.right_click[i].floor()),
                cursor: aiming.then(|| {
                    let half = [size.0 as f32 * 0.5, size.1 as f32 * 0.5];
                    std::array::from_fn(|i| cam.center[i] + (self.mouse[i] - half[i]) / cam.zoom)
                }),
            }));
        }
        let t = zomboid_engine::perf::span("draw: cutaway and light");
        // The wall cutaway of FBORenderCell.renderTilesInternal for player 0, before the chunks are drawn. The frame clock is
        // the client's own (System.currentTimeMillis of the original); the forward vector is the model's heading.
        let lit = self.lit && self.light.is_some();
        if self
            .world_depth
            .as_ref()
            .is_some_and(|d| d.cutaway_enabled() || (lit && d.lighting_supported()))
        {
            // GameTime.getSkyLightLevel for the colour half of the lighting library; none turns it off
            self.cutaway
                .set_sky_light(self.light.filter(|_| self.lit).map(|l| l.sky));
            // the power inputs of LightingJNI.checkLights: room lights and lamps reach the colour half
            self.cutaway
                .set_light_power(self.light.filter(|_| self.lit).map(|l| l.power));
            // player.angle() / the sample hold AnimationPlayer.getRenderedAngle (angle + PI/2); the look angle of
            // IsoGameCharacter.getLookAngleRadians is the raw AnimationPlayer.getAngle (world axes, atan2(y, x))
            let a = look_angle_from_rendered(sample.map_or_else(|| player.angle(), |s| s.angle));
            let time_ms = 1_000_000 + self.cutaway_clock.elapsed().as_millis() as i64;
            // LightingJNI.updatePlayer reads the live character: stats, moodles, traits, the climate's day light, the look
            // angle (the model's heading stands in for getLookAngleRadians: PLACEHOLDER, no twist or head look)
            let c = &player.controller.player;
            self.cutaway
                .set_vision(self.day_light_strength.map(|day_light_strength| {
                    zomboid_scene::cutaway_view::CutawayVision {
                        stats: c.stats.clone(),
                        moodles: c.moodles.clone(),
                        traits: c.traits.clone(),
                        day_light_strength,
                        look_angle: a,
                        vehicle: player.vehicle.map(|v| VehicleFacts {
                            aiming_or_looking: c.aiming,
                            ..v.sight
                        }),
                    }
                }));
            // the torches of LightingJNI.checkLights: the player's, then the vehicles'
            let mut torches = Vec::new();
            if !c.is_dead() && (player.vehicle.is_none() || c.aiming) {
                let look = [a.cos(), a.sin()];
                torches.extend(player_torches(
                    &player.light_items(),
                    0,
                    [p.x, p.y, p.z],
                    look,
                ));
            }
            torches.extend(&self.vehicle_lights.torches);
            self.cutaway
                .set_moving_lights(self.vehicle_lights.lamps.clone(), &torches);
            let changed = self.cutaway.update(
                scene,
                zomboid_scene::cutaway_view::CutawayPlayer {
                    x: p.x,
                    y: p.y,
                    z: p.z,
                    forward: (a.cos(), a.sin()),
                },
                time_ms,
            );
            session_ui::set_square_vis(self.cutaway.light_map());
            if let Some(d) = self.world_depth.as_mut() {
                d.apply_cutaway(&self.cutaway, &changed);
                d.apply_lighting(
                    self.cutaway.light_map(),
                    &self.cutaway.take_light_changed(),
                    self.light.filter(|_| lit).map(|l| l.desaturation),
                    self.light.map_or(1.0, |l| l.ambient),
                );
                let decals = view_options::get().map_or(10, |o| o.blood_decals);
                let hours = scene.blood_age().unwrap_or(0.0);
                let ground = zomboid_engine::perf::span("draw: blood and puddles");
                d.apply_ground(&self.device, &self.queue, scene, decals, hours);
                drop(ground);
                let _paint = zomboid_engine::perf::span("draw: paint chunk pictures");
                let chunk = ((p.x / 8.0).floor() as i32, (p.y / 8.0).floor() as i32);
                d.refresh_cutaway(
                    chunk,
                    (cam, size),
                    &self.device,
                    &self.queue,
                    &self.atlas_tex,
                    scene,
                )?;
            }
        }
        drop(t);
        let t = zomboid_engine::perf::span("draw: sight and model lights");
        self.update_sight(scene, player, animals.as_deref(), sample, cam, size);
        // ModelInstance.updateLights of the player's model, once per drawn frame (after the light map of this frame)
        let rendered_angle = sample.map_or_else(|| player.angle(), |s| s.angle);
        let drawn: Vec<_> = if zombie_renderers.is_some() {
            player
                .live_zombie_actors()
                .filter(|(id, actor)| zombie_drawn(*id, actor, scene, max_z, cam, size))
                .collect()
        } else {
            Vec::new()
        };
        let corpses: Vec<_> = if let Some(renderers) = &mut zombie_renderers {
            renderers.refresh_corpses(scene);
            (renderers.corpses.iter())
                .filter(|c| model_in_view(c.position, scene, max_z, cam, size))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let input = |pos, angle, forward| ModelLightsInput {
            pos,
            angle,
            forward,
            torch_strength: 0.0,
            player_index: None,
            multiplier: 0.0,
        };
        let lit_models: Vec<_> = drawn
            .iter()
            .filter_map(|(id, actor)| {
                let m = &actor.character.moving;
                let f = actor.character.forward_direction;
                let angle = actor.live_visual_angle()?;
                Some((*id, input([m.x, m.y, m.z], angle, [f.x, f.y])))
            })
            .chain(corpses.iter().map(|c| {
                let forward = [c.angle.cos(), c.angle.sin()];
                (c.id, input(c.position, corpse_rendered_angle(c), forward))
            }))
            .chain(animals.iter().flat_map(|a| &a.draws).filter_map(|(id, d)| {
                let seen = desktop_sight::alpha(*id) >= 0.01
                    && model_in_view(d.at, scene, max_z, cam, size);
                seen.then(|| (*id, input(d.at, d.angle, d.forward)))
            }))
            .collect();
        let mut model_lights =
            self.update_model_lights(scene, player, [p.x, p.y, p.z], rendered_angle, &lit_models);
        let lights = model_lights.player.take();
        drop(t);
        let t = zomboid_engine::perf::span("draw: map");
        let mut enc = self.device.create_command_encoder(&Default::default());
        if let Some(gpu) = &self.gpu_profiler {
            gpu.mark(&mut enc, 0);
        }
        if self.ground_items.is_none() && !self.ground_items_failed {
            let packs = self.world_depth.as_ref().and_then(|d| d.texture_packs());
            let root = player.equipment_root();
            match ground_items::GroundItems::new(&self.device, self.format, root, packs) {
                Ok(items) => self.ground_items = Some(items),
                Err(e) => {
                    log::warn!("items on the ground are not drawn: {e}");
                    self.ground_items_failed = true;
                }
            }
        }
        let depth = self
            .world_depth
            .as_mut()
            .ok_or("missing world depth renderer")?
            .draw(
                &self.device,
                &self.queue,
                &mut enc,
                target,
                size,
                cam,
                center,
                max_z,
                self.clear,
            )?;
        if let Some(gpu) = &self.gpu_profiler {
            gpu.mark(&mut enc, 1);
        }
        drop(t);
        let t = zomboid_engine::perf::span("draw: items on the ground");
        // FBORenderCell.renderItemsInWorld, and the items of the chunk textures
        if let Some(items) = &mut self.ground_items {
            items.draw(
                &self.device,
                &self.queue,
                &mut enc,
                target,
                depth,
                &ground_items::GroundView {
                    cursor_items: session_ui::cursor_items(),
                    size,
                    camera: cam.center,
                    zoom: cam.zoom,
                    ambient: cam.ambient,
                    center,
                    scene,
                    cutaway: &self.cutaway,
                },
                |at| model_in_view(at, scene, max_z, cam, size),
            )?;
        }
        drop(t);
        let t = zomboid_engine::perf::span("draw: vehicles");
        if let Some((renderer, vehicles)) = &mut self.vehicles {
            let map = self.cutaway.light_map();
            let in_room = |x, y, z| {
                let at = scene.square_outside_room(x, y, z);
                at.is_some_and(|(_, room)| room.is_some())
            };
            renderer.render(
                &self.device,
                &self.queue,
                &mut enc,
                target,
                depth,
                vehicles,
                vehicle_renderer::VehicleView {
                    camera_center: cam.center,
                    zoom: cam.zoom,
                    viewport: size,
                    player: center,
                    lights: map.as_deref().filter(|_| lit),
                    flat: cam.ambient,
                    in_room: &in_room,
                },
            );
        }
        drop(t);
        let t = zomboid_engine::perf::span("draw: player");
        // no vehicle of the game has a passenger that is shown (`showPassenger`)
        if z <= max_z && player.vehicle.is_none() && !self.player_is_corpse {
            player.sync_equipment_visuals(
                scene,
                renderer,
                &self.device,
                &self.queue,
                self.format,
            )?;
            let skin = player.skinning();
            let render_skin = player.render_skinning();
            let pose = sample
                .map(|s| &s.pose)
                .or_else(|| player.controller.pose())
                .ok_or("missing animated pose")?;
            let height = match player.controller.is_sitting_on_furniture() {
                true => player.controller.drawn_height(),
                false => p.z,
            };
            let palette = if sample.is_some() {
                pose.skin_transforms(skin, render_skin)?
            } else {
                player.palette()?
            };

            renderer.render_equipped(
                &self.device,
                &self.queue,
                &mut enc,
                target,
                &palette,
                CharacterView {
                    position: [p.x, p.y, height],
                    alpha: 1.0,
                    rendered_angle,
                    camera_center: cam.center,
                    zoom: cam.zoom,
                    viewport: size,
                    ambient: cam.ambient,
                    lights,
                    square_depth: Some(world_depth::square_depth(center, [p.x, p.y, height])),
                    ui_camera: None,
                },
                Some(depth),
                pose,
                skin,
            )?;
        }
        drop(t);
        let t = zomboid_engine::perf::span("draw: animals");
        if let Some(animals) = animals {
            let seen = |at| model_in_view(at, scene, max_z, cam, size);
            animals.prepare(&self.device, &self.queue, renderer, seen)?;
            for i in 0..animals.draws.len() {
                let (id, d) = &animals.draws[i];
                let alpha = desktop_sight::alpha(*id);
                if alpha < 0.01 || !seen(d.at) {
                    continue;
                }
                let view = CharacterView {
                    position: d.at,
                    alpha,
                    rendered_angle: d.angle,
                    camera_center: cam.center,
                    zoom: cam.zoom,
                    viewport: size,
                    ambient: cam.ambient,
                    lights: model_lights.zombies.remove(id),
                    square_depth: Some(world_depth::square_depth(center, d.at)),
                    ui_camera: None,
                };
                let (device, queue) = (&self.device, &self.queue);
                animals.draw(device, queue, &mut enc, target, depth, i, view)?;
            }
        }
        drop(t);
        let t = zomboid_engine::perf::span("draw: zombies and corpses");
        if let Some(renderers) = zombie_renderers {
            renderers.prepare(
                &self.device,
                &self.queue,
                self.format,
                player,
                renderer,
                &corpses,
                |at| model_in_view(at, scene, max_z, cam, size),
                false,
            )?;
            zomboid_engine::perf::waiting(
                "zombies in sight without clothes",
                (drawn.iter().filter(|(id, _)| !renderers.has_visual(*id))).count(),
            );
            zomboid_engine::perf::waiting(
                "corpses in view without clothes",
                (corpses.iter().filter(|c| !renderers.has_visual(c.id))).count(),
            );
            for corpse in &corpses {
                renderers.draw_corpse(
                    &self.device,
                    &self.queue,
                    &mut enc,
                    target,
                    depth,
                    corpse,
                    CharacterView {
                        position: corpse.position,
                        alpha: 1.0,
                        rendered_angle: corpse_rendered_angle(corpse),
                        camera_center: cam.center,
                        zoom: cam.zoom,
                        viewport: size,
                        ambient: cam.ambient,
                        lights: model_lights.zombies.remove(&corpse.id),
                        square_depth: Some(world_depth::square_depth(center, corpse.position)),
                        ui_camera: None,
                    },
                )?;
            }
            for (id, actor) in drawn {
                let m = &actor.character.moving;
                renderers.draw(
                    &self.device,
                    &self.queue,
                    &mut enc,
                    target,
                    self.format,
                    depth,
                    actor,
                    id,
                    CharacterView {
                        position: [m.x, m.y, m.z],
                        alpha: desktop_sight::alpha(id),
                        rendered_angle: 0.0,
                        camera_center: cam.center,
                        zoom: cam.zoom,
                        viewport: size,
                        ambient: cam.ambient,
                        lights: model_lights.zombies.remove(&id),
                        square_depth: None,
                        ui_camera: None,
                    },
                    center,
                )?;
            }
        }
        if let Some(gpu) = &self.gpu_profiler {
            gpu.mark(&mut enc, 2);
        }
        drop(t);
        let t = zomboid_engine::perf::span("draw: glass, fog and weather");
        // FBORenderCell.performRenderTiles: translucent floors/objects
        // follow the player and other opaque moving models.
        self.world_depth
            .as_mut()
            .ok_or("missing world depth renderer")?
            .draw_translucent(&mut enc, target)?;
        // FBORenderCell: VisibilityPolygon2.renderMain right after the translucent floors of the player's level
        if let (true, Some(world_depth)) = (
            self.lit && self.light.is_some(),
            self.world_depth
                .as_ref()
                .and_then(world_depth::WorldDepth::depth_view),
        ) {
            let format = self.format;
            let renderer = self.vision_shadow.get_or_insert_with(|| {
                vision_shadow::VisionShadowRenderer::new(&self.device, format)
            });
            renderer.draw(
                &self.device,
                &self.queue,
                &mut enc,
                target,
                world_depth,
                size,
                cam.center,
                cam.zoom,
                center,
                self.cutaway.vision_shadow(),
                self.view_cone_opacity,
            );
        }
        // FBORenderCell.renderFog, then IsoWorld.renderWeatherFX
        if let (Some(weather), Some(world_depth)) = (
            self.weather.as_mut(),
            self.world_depth
                .as_ref()
                .and_then(world_depth::WorldDepth::depth_view),
        ) {
            let lights = self.cutaway.light_map();
            weather.draw(
                &self.device,
                &self.queue,
                &mut enc,
                target,
                world_depth,
                &weather_renderer::WeatherView {
                    size,
                    center: cam.center,
                    zoom: cam.zoom,
                    player: [p.x, p.y, p.z],
                    scene,
                    lights: lights.as_deref(),
                    desaturation: self.light.filter(|_| lit).map(|l| l.desaturation),
                },
            );
        }
        // Debug/placeholder markers are UI-like overlays, not physical character models.
        if !markers.is_empty() {
            if self
                .world_depth
                .as_ref()
                .is_some_and(world_depth::WorldDepth::uses_gpu_pages)
            {
                let a = &scene.atlas;
                let mapped: Vec<_> = markers
                    .iter()
                    .map(|i| {
                        let mut v = *i;
                        let zombie = a.sprites.get("__zombie").is_some_and(|s| {
                            i.layer == s.layer as f32
                                && (i.uv[0] * a.width as f32 - s.ax as f32 - 1.).abs() < 0.25
                                && (i.uv[1] * a.height as f32 - s.ay as f32 - 1.).abs() < 0.25
                        });
                        let u = if zombie { 0.75 } else { 0.25 };
                        v.uv = [u, 0.5, u, 0.5];
                        v.layer = 0.;
                        v
                    })
                    .collect();
                self.draw_tiles(&mut enc, target, size, cam, &mapped, 0..0, false);
            } else {
                self.draw_tiles(&mut enc, target, size, cam, markers, 0..0, false);
            }
        }
        if let Some(gpu) = &self.gpu_profiler {
            gpu.mark(&mut enc, 3);
            gpu.resolve(&mut enc);
        }
        drop(t);
        let _t = zomboid_engine::perf::span("draw: submit to the card");
        self.queue.submit([enc.finish()]);
        if let Some(gpu) = &mut self.gpu_profiler {
            gpu.submitted();
        }
        Ok(())
    }
}

fn init_device(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'static>>,
) -> anyhow::Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: surface,
        ..Default::default()
    }))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: gpu_profile::features(&adapter),
        // the GPU's own limits (as the original's GL context): UI power-of-two textures pass 8192
        required_limits: adapter.limits(),
        // wgpu's default reserves 128-256 MiB blocks per device, mostly empty here
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..Default::default()
    }))?;
    Ok((adapter, device, queue))
}

/// Offscreen render + readback to PNG (same draw path as the window).
#[allow(clippy::too_many_arguments)]
fn screenshot(
    root: &std::path::Path,
    save_dir: Option<&std::path::Path>,
    scene: &Scene,
    cam: Camera,
    size: (u32, u32),
    player: Option<(f32, f32, i32)>,
    real_player: Option<&mut DesktopPlayer>,
    diagnostic_inventory: bool,
    hud: hud_bridge::HudOptions,
    clock: Option<&zomboid_scene::sim::GameClock>,
    climate: Option<&zomboid_engine::zombie::iso::weather::climate_live::LiveClimate>,
    extra: Vec<Instance>,
    out: &str,
    fbo: bool,
) -> anyhow::Result<()> {
    let instance = gpu_instance::new(None);
    let (_a, device, queue) = init_device(&instance, None)?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut gfx = Gfx::new(
        device,
        queue,
        format,
        scene,
        real_player.is_some(),
        root,
        fbo,
    )
    .map_err(anyhow::Error::msg)?;
    if let Some(c) = climate {
        // the save's sandbox: NightDarkness (default 3), TimeSinceApo and ElecShutModifier for the power grid
        let mut sb = zomboid_engine::zombie::sandbox_options::SandboxOptions::new();
        if let Some(bytes) = save_dir.and_then(|d| std::fs::read(d.join("map_sand.bin")).ok()) {
            let _ = sb.load(&bytes);
        }
        let night_darkness = sb.get_int("NightDarkness").unwrap_or(3);
        let grid = clock.is_none_or(|c| lighting::power_grid_exists(c, &sb));
        gfx.light = Some(lighting::climate_light(c, night_darkness, grid, None));
    }
    let extent = wgpu::Extent3d {
        width: size.0,
        height: size.1,
        depth_or_array_layers: 1,
    };
    let tex = gfx.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let mut mk: Vec<Instance> = extra;
    if let Some(p) = real_player {
        let mut renderer = p
            .renderer(&gfx.device, &gfx.queue, format)
            .map_err(anyhow::Error::msg)?;
        let corpses = (scene.state.iter().flat_map(|st| &st.chunks))
            .any(|c| scene.corpses((c.wx, c.wy)).next().is_some());
        let mut zombie_renderers = if corpses || p.live_zombie_actors().next().is_some() {
            Some(p.zombie_renderers(root).map_err(anyhow::Error::msg)?)
        } else {
            None
        };
        if let Some(z) = zombie_renderers.as_mut() {
            z.refresh_corpses(scene);
            let seen: Vec<_> = z.corpses.iter().cloned().collect();
            z.prepare(
                &gfx.device,
                &gfx.queue,
                format,
                p,
                &renderer,
                &seen,
                |_| true,
                true,
            )
            .map_err(anyhow::Error::msg)?;
        }
        gfx.draw_player_sample(
            &view,
            size,
            cam,
            scene,
            &mk,
            p,
            &mut renderer,
            None,
            zombie_renderers.as_mut(),
            None,
        )
        .map_err(anyhow::Error::msg)?;
        if hud.enabled {
            hud_bridge::draw_hud_overlay(
                &gfx.device,
                &gfx.queue,
                &view,
                format,
                size,
                root,
                save_dir,
                hud,
                scene,
                Some(p),
                clock,
                climate,
            )?;
        }
        if p.inventory_ui.open {
            if diagnostic_inventory {
                let panel =
                    inventory_panel::InventoryPanel::new(&gfx.device, &gfx.queue, format, root)
                        .map_err(anyhow::Error::msg)?;
                panel.draw(
                    &gfx.device,
                    &gfx.queue,
                    &view,
                    size.0,
                    size.1,
                    &p.inventory_ui.lines(&p.controller.player),
                );
            } else {
                let snapshot = p
                    .inventory_snapshot(scene, clock)
                    .map_err(anyhow::Error::msg)?;
                let floor_tab = snapshot.floor.filter(|&fh| {
                    snapshot
                        .containers
                        .iter()
                        .any(|c| c.handle == fh && !c.items.is_empty())
                });
                let mut ui = lua_inventory::LuaInventory::new(root, size, snapshot)
                    .map_err(anyhow::Error::msg)?;
                if let Some(fh) = floor_tab {
                    let _ = ui.select_container(fh);
                }
                let mut renderer =
                    lua_ui_renderer::LuaUiRenderer::new(&gfx.device, &gfx.queue, format, root)
                        .map_err(anyhow::Error::msg)?;
                let commands = ui.draw_commands(size).map_err(anyhow::Error::msg)?;
                renderer
                    .draw(&gfx.device, &gfx.queue, &view, size.0, size.1, &commands)
                    .map_err(anyhow::Error::msg)?;
            }
        }
    } else {
        mk.extend(player.map(|(x, y, z)| scene.marker("__player", x, y, z)));
        gfx.draw(&view, size, cam, &mk);
        if hud.enabled {
            hud_bridge::draw_hud_overlay(
                &gfx.device,
                &gfx.queue,
                &view,
                format,
                size,
                root,
                save_dir,
                hud,
                scene,
                None,
                clock,
                climate,
            )?;
        }
    }
    let bpr = (size.0 * 4).div_ceil(256) * 256;
    let buf = gfx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (bpr * size.1) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gfx.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bpr),
                rows_per_image: Some(size.1),
            },
        },
        extent,
    );
    gfx.queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    gfx.device.poll(wgpu::PollType::wait_indefinitely())?;
    let data = slice.get_mapped_range()?;
    let mut rgba = Vec::with_capacity((size.0 * size.1 * 4) as usize);
    for row in 0..size.1 {
        rgba.extend_from_slice(&data[(row * bpr) as usize..(row * bpr + size.0 * 4) as usize]);
    }
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(out)?),
        size.0,
        size.1,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&rgba)?;
    println!("screenshot -> {out}");
    Ok(())
}

// Host feedback until original door audio, render effects and halo notes are
// connected. The same message is used for synchronous and worker outcomes.
fn door_feedback(window: &Window, target: DoorTarget, result: Result<bool, String>) {
    let message = match result {
        Err(e) => format!("Door interaction cancelled: {e}"),
        Ok(_) => match target.outcome {
            DoorOutcome::Toggle => if target.open {
                "Door closed"
            } else {
                "Door opened"
            }
            .to_owned(),
            DoorOutcome::Locked => "Door locked".to_owned(),
            DoorOutcome::Barricaded => "Door barricaded".to_owned(),
            DoorOutcome::Obstructed => "Door blocked".to_owned(),
            DoorOutcome::UnknownObstruction => {
                "Door obstruction unknown (unsupported saved vehicle)".to_owned()
            }
            DoorOutcome::IncompleteGroup => {
                "Door group incomplete or not fully resident".to_owned()
            }
        },
    };
    log::info!(
        "{message} at {:?} object {}",
        target.square,
        target.object_index
    );
    window.set_title(&format!("zomboid-rs | {message}"));
}

fn window_feedback(window: &Window, mutation: WindowMutation, result: Result<(), String>) {
    let message = match result {
        Err(e) => format!("Window interaction cancelled: {e}"),
        Ok(()) => match mutation {
            WindowMutation::Toggle { open: true } => "Window opened".to_owned(),
            WindowMutation::Toggle { open: false } => "Window closed".to_owned(),
            WindowMutation::BreakLock => "Window lock jammed".to_owned(),
            _ => format!("Window action completed: {mutation:?}"),
        },
    };
    log::info!("{message}");
    window.set_title(&format!("zomboid-rs | {message}"));
}

/// A click is an input edge as well as a held button. A short press can
/// occur entirely between two 30 Hz ticks, or before Aim has entered.
#[derive(Default)]
struct WorldAttackInput {
    held: bool,
    pending_ticks: u8,
}

impl WorldAttackInput {
    fn press(&mut self, aimed: bool) {
        self.held = aimed;
        self.pending_ticks = if aimed { 6 } else { 0 };
    }

    fn release(&mut self) {
        self.held = false;
    }

    fn clear(&mut self) {
        *self = Self::default();
    }

    fn sample(&mut self, allowed: bool) -> bool {
        if !allowed {
            self.clear();
            return false;
        }
        let requested = self.held || self.pending_ticks > 0;
        self.pending_ticks = self.pending_ticks.saturating_sub(1);
        requested
    }

    fn accepted(&mut self) {
        self.pending_ticks = 0;
    }
}

/// `--hold-keys`, a diagnostic of the moving scene as `--capture-frames`: `WD` holds those keys all the time (R: Shift),
/// `D:20,S:9.5` each step's keys for its seconds, then again from the first.
fn walk_script(script: &str) -> Vec<(std::collections::HashSet<KeyCode>, f32)> {
    script
        .split(',')
        .map(|step| {
            let (keys, seconds) = step.split_once(':').unwrap_or((step, "1"));
            let keys = keys
                .chars()
                .filter_map(|c| match c.to_ascii_uppercase() {
                    'W' => Some(KeyCode::KeyW),
                    'A' => Some(KeyCode::KeyA),
                    'S' => Some(KeyCode::KeyS),
                    'D' => Some(KeyCode::KeyD),
                    'E' => Some(KeyCode::KeyE),
                    'R' => Some(KeyCode::ShiftLeft),
                    _ => None,
                })
                .collect();
            (keys, seconds.parse().unwrap_or(1.0_f32).max(0.01))
        })
        .collect()
}

/// The key codes held (GameKeyboard's), a modifier also when only the window's modifier state tells of it.
fn held_codes(
    keys: &std::collections::HashSet<KeyCode>,
    modifiers: winit::keyboard::ModifiersState,
) -> std::collections::HashSet<i32> {
    let mut codes: std::collections::HashSet<i32> = keys
        .iter()
        .map(|k| zomboid_engine::org::lwjglx::input::key_codes::to_lwjgl_key(menu::glfw_key(*k)))
        .filter(|k| *k > 0)
        .collect();
    for (held, left, right) in [
        (modifiers.shift_key(), 42, 54),
        (modifiers.control_key(), 29, 157),
        (modifiers.alt_key(), 56, 184),
    ] {
        if held && !codes.contains(&right) {
            codes.insert(left);
        }
    }
    codes
}

struct Live {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gfx: Gfx,
    character_renderer: Option<CharacterRenderer>,
    zombie_renderers: Option<desktop_zombies::ZombieRenderers>,
    /// The animals of a game started from the menu
    animals: Option<desktop_animals::AnimalRenderers>,
    inventory_panel: Option<inventory_panel::InventoryPanel>,
    lua_inventory: Option<lua_inventory::LuaInventory>,
    lua_ui_renderer: Option<lua_ui_renderer::LuaUiRenderer>,
    /// The menu session's UI over the scene (`--menu`)
    session_ui_layer: Option<session_ui::SessionUiLayer>,
    /// Mouse.renderCursorTexture (with the option lockCursorToWindow)
    soft_cursor: Option<cursor::SoftCursor>,
    live_hud: Option<hud_bridge::LiveHud>,
    sky: LiveSky,
    session_paused: bool,
    cursor: [f64; 2],
    /// Right-button press that was not consumed by an original UI widget.
    world_aim_button: bool,
    world_attack: WorldAttackInput,
    world_right_down: Option<(std::time::Instant, [f64; 2])>,
    modifiers: winit::keyboard::ModifiersState,
}

/// Pending FIFO publications retain their staged color cursor across redraws.
/// The same scheduler is used by the desktop and the offscreen benchmark.
struct StreamPublication {
    pending: VecDeque<Completion>,
    hot_saved: bool,
    door_results: Vec<(scene::DoorTarget, Result<bool, String>)>,
    door_metal_results: Vec<
        scene::metal_barricade::MetalBarricadeMutation<scene::metal_barricade::DoorMetalTarget>,
    >,
    thump_results: Vec<Result<(), String>>,
    window_results: Vec<(scene::WindowTarget, WindowMutation, Result<(), String>)>,
    color_cursor: usize,
    page_stage_started: bool,
    budget_ms: f64,
}
impl StreamPublication {
    fn new(budget_ms: f64) -> Self {
        Self {
            pending: VecDeque::new(),
            hot_saved: false,
            door_results: Vec::new(),
            door_metal_results: Vec::new(),
            thump_results: Vec::new(),
            window_results: Vec::new(),
            color_cursor: 0,
            page_stage_started: false,
            budget_ms,
        }
    }
    fn advance(
        &mut self,
        worker: &mut AsyncWorldStreamer,
        scene: &mut Scene,
        gfx: &mut Gfx,
        profile: &mut frame_profile::Frame,
    ) -> Result<(bool, bool), String> {
        let started = std::time::Instant::now();
        if self.pending.is_empty() {
            self.pending.extend(worker.poll());
        }
        // The snapshot accepted last goes to the GPU before anything else of the queue: first its chunks' sprites, for
        // as many frames as they take, then the pages and the geometry in a frame of their own. The buffers show the
        // scene before it until then.
        if let Some(depth) = gfx.world_depth.as_mut().filter(|d| d.scene_pending()) {
            let t = std::time::Instant::now();
            let ready = depth.warm_scene(scene, self.budget_ms / 2.0)?;
            if ready && frame_profile::ms(started) < self.budget_ms / 4.0 {
                gfx.set_prepared_instances(scene)?;
                profile.depth += frame_profile::ms(t);
                return Ok((false, true));
            }
            profile.depth += frame_profile::ms(t);
            return Ok((false, false));
        }
        let (mut atlas_dirty, mut instances_dirty) = (false, false);
        while let Some(front) = self.pending.front() {
            let snapshot = match front {
                Completion::Prepared(s) => s,
                Completion::DoorResult { .. } => {
                    if let Some(Completion::DoorResult { target, result }) =
                        self.pending.pop_front()
                    {
                        self.door_results.push((target, result));
                    }
                    break;
                }
                Completion::WindowResult { .. } => {
                    if let Some(Completion::WindowResult {
                        target,
                        mutation,
                        result,
                    }) = self.pending.pop_front()
                    {
                        self.window_results.push((target, mutation, result));
                    }
                    // Acknowledge this exact publication before accepting any
                    // later snapshot that could remove the target's chunk.
                    break;
                }
                Completion::DoorMetalResult { .. } => {
                    if let Some(Completion::DoorMetalResult { mutation }) = self.pending.pop_front()
                    {
                        self.door_metal_results.push(mutation);
                    }
                    break;
                }
                Completion::ThumpResult { .. } => {
                    // The worker sends this only after its matching Prepared.
                    // Our FIFO publication loop must accept that snapshot,
                    // including collision and depth, before releasing AI.
                    if let Some(Completion::ThumpResult { result }) = self.pending.pop_front() {
                        self.thump_results.push(result);
                    }
                    break;
                }
                Completion::HotSaved => {
                    self.pending.pop_front();
                    self.hot_saved = true;
                    continue;
                }
                Completion::Failed(e) => return Err(e.clone()),
            };
            let mut staged_now = false;
            let depth_ready = match gfx.world_depth.as_mut() {
                Some(depth) => {
                    let t = std::time::Instant::now();
                    let ready = if depth.uses_gpu_pages() {
                        // (a door's `set_instances` in between took the stage: it is staged again)
                        if self.page_stage_started && depth.has_stage() {
                            depth.prepare_gpu_pending(&gfx.device, &gfx.queue)?
                        } else {
                            let ready = depth.prepare_gpu_snapshot(
                                &gfx.device,
                                &gfx.queue,
                                snapshot,
                                scene,
                            )?;
                            self.page_stage_started = true;
                            staged_now = true;
                            ready
                        }
                    } else {
                        depth.prepare_snapshot(snapshot, &scene.atlas)?
                    };
                    profile.color += frame_profile::ms(t);
                    ready
                }
                None => true,
            };
            let pages = gfx
                .world_depth
                .as_ref()
                .is_some_and(world_depth::WorldDepth::uses_gpu_pages);
            let mut color_ready = true;
            if let Some(delta) = snapshot.atlas_delta.as_ref().filter(|_| !pages) {
                let t = std::time::Instant::now();
                if self.color_cursor == 0 {
                    gfx.grow_stream_atlas(delta.layers)?;
                }
                let end = texture_upload::batch_end(
                    &delta.patches,
                    self.color_cursor,
                    2 * 1024 * 1024,
                    128,
                );
                if end > self.color_cursor {
                    let batch = &delta.patches[self.color_cursor..end];
                    gfx.patch_atlas(batch)?;
                    profile.color_patches += batch.len();
                    profile.color_bytes += batch.iter().map(|p| p.rgba.len()).sum::<usize>();
                    self.color_cursor = end;
                }
                color_ready = end == delta.patches.len();
                profile.color += frame_profile::ms(t);
            }
            // The old scene and its graphics remain coherent until the
            // actual color and depth data for this snapshot are available.
            if !depth_ready || !color_ready {
                break;
            }
            // staging took this frame's budget: publish on the next one
            if staged_now && frame_profile::ms(started) >= self.budget_ms {
                break;
            }
            if let Some(Completion::Prepared(snapshot)) = self.pending.pop_front() {
                let full = snapshot.atlas.is_some();
                let t = std::time::Instant::now();
                let report = scene
                    .accept_stream_snapshot(snapshot)
                    .map_err(|e| e.to_string())?;
                self.color_cursor = 0;
                self.page_stage_started = false;
                profile.commits += 1;
                instances_dirty = true;
                atlas_dirty |= report.atlas_changed;
                log::debug!(
                    "World Streamer: +{} -{} disk {} teleport {} atlas {} commit {:.1}ms",
                    report.loaded,
                    report.unloaded,
                    report.restored_from_disk,
                    report.teleported,
                    report.atlas_changed,
                    frame_profile::ms(t)
                );
                // Only a full replacement uploads the full color atlas;
                // append-only deltas were transferred before publication.
                if full && report.atlas_changed && !pages {
                    let t = std::time::Instant::now();
                    gfx.set_atlas(scene);
                    profile.color_bytes += scene.atlas.rgba.len();
                    profile.color += frame_profile::ms(t);
                }
                if full {
                    scene.enable_gpu_atlas_deltas();
                }
                scene.gpu_atlas_full = false;
                let patches = std::mem::take(&mut scene.gpu_atlas_patches);
                if !patches.is_empty() {
                    // megabytes of pixels: freeing them takes milliseconds
                    let _ = std::thread::Builder::new().spawn(move || drop(patches));
                }
                if gfx.defer_instances() {
                    break;
                }
                let t = std::time::Instant::now();
                gfx.set_prepared_instances(scene)?;
                profile.depth += frame_profile::ms(t);
            }
            if frame_profile::ms(started) >= self.budget_ms {
                break;
            }
        }
        profile.pending = self.pending.len();
        Ok((atlas_dirty, instances_dirty))
    }
}

/// Real map, same GPU world renderer and same async publication scheduler as
/// the desktop. A fixed camera route isolates streaming from player input,
/// collision, animation and UI; no save or world mutation is performed.
#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
fn stream_benchmark(
    root: &std::path::Path,
    scene: &mut Scene,
    worker: &mut AsyncWorldStreamer,
    spawn: Player,
    mut cam: Camera,
    frames: u32,
    budget: f64,
    path: &std::path::Path,
    bundles: bool,
    fbo: bool,
    initial_accepted: bool,
) -> anyhow::Result<()> {
    anyhow::ensure!(frames >= 60, "stream benchmark requires at least 60 frames");
    let instance = gpu_instance::new(None);
    let (adapter, device, queue) = init_device(&instance, None)?;
    println!("STREAM BENCHMARK GPU {}", adapter.get_info().name);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut gfx =
        Gfx::new(device, queue, format, scene, true, root, fbo).map_err(anyhow::Error::msg)?;
    if let Some(depth) = &mut gfx.world_depth {
        depth.set_render_bundle_cache_enabled(bundles);
    }
    // as the window does once the atlas is on the GPU
    if initial_accepted {
        scene.enable_gpu_atlas_deltas();
    }
    let size = (1280, 720);
    let tex = gfx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("stream benchmark target"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let mut publication = StreamPublication::new(budget);
    let started = std::time::Instant::now();
    if !initial_accepted {
        loop {
            let mut profile = frame_profile::Frame::default();
            publication
                .advance(worker, scene, &mut gfx, &mut profile)
                .map_err(anyhow::Error::msg)?;
            if profile.commits > 0 {
                break;
            }
            anyhow::ensure!(
                started.elapsed().as_secs() < 60,
                "initial stream snapshot timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    gfx.device.poll(wgpu::PollType::wait_indefinitely())?;
    let mut profiler = frame_profile::Profiler::new(path)?;
    let mut last = std::time::Instant::now();
    let period = std::time::Duration::from_secs_f64(1. / 60.);
    let mut total_commits = 0u64;
    // Follow the same area as the reported hitch (west then north from the
    // supplied spawn). Finish with one stationary second for queued chunks.
    for i in 0..frames + 60 {
        let now = std::time::Instant::now();
        let progress = (i as f32 / (frames - 1) as f32).min(1.0);
        let x = spawn.x - 21.0 * (progress / 0.37).min(1.0);
        let y = spawn.y - 36.0 * ((progress - 0.37) / 0.63).clamp(0.0, 1.0);
        let mut p = frame_profile::Frame {
            interval: (now - last).as_secs_f64() * 1000.,
            x,
            y,
            ..Default::default()
        };
        last = now;
        worker.request(x, y).map_err(anyhow::Error::msg)?;
        publication
            .advance(worker, scene, &mut gfx, &mut p)
            .map_err(anyhow::Error::msg)?;
        total_commits += u64::from(p.commits);
        p.stream = (frame_profile::ms(now) - p.color - p.depth).max(0.0);
        let c = iso(x, y, spawn.z);
        cam.center = [c[0], c[1] - CAM_OVER_FEET];
        let draw = std::time::Instant::now();
        let mut encoder = gfx.device.create_command_encoder(&Default::default());
        gfx.world_depth
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("missing benchmark renderer"))?
            .draw(
                &gfx.device,
                &gfx.queue,
                &mut encoder,
                &view,
                size,
                cam,
                [x, y],
                spawn.z,
                gfx.clear,
            )
            .map_err(anyhow::Error::msg)?;
        gfx.world_depth
            .as_mut()
            .unwrap()
            .draw_translucent(&mut encoder, &view)
            .map_err(anyhow::Error::msg)?;
        gfx.queue.submit([encoder.finish()]);
        p.draw = frame_profile::ms(draw);
        let wait = std::time::Instant::now();
        // Explicit GPU completion avoids benchmarking a growing submit queue.
        gfx.device.poll(wgpu::PollType::wait_indefinitely())?;
        p.gpu_wait = frame_profile::ms(wait);
        p.submitted = true;
        p.cpu = frame_profile::ms(now);
        profiler.record(p)?;
        if let Some(remaining) = period.checked_sub(now.elapsed()) {
            std::thread::sleep(remaining);
        }
    }
    anyhow::ensure!(
        total_commits > 0,
        "benchmark did not consume any streaming snapshots"
    );
    if fbo {
        let depth = gfx
            .world_depth
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("missing benchmark FBO renderer"))?;
        let cache = depth.cache_stats();
        let pages = depth.page_stats();
        anyhow::ensure!(
            cache.hits > 0 && cache.builds > 0,
            "benchmark did not reuse FBO rasters"
        );
        anyhow::ensure!(
            pages.pinned_pages > 0 && pages.resident_bytes <= pages.budget_bytes,
            "invalid benchmark source-page residency"
        );
        println!("STREAM FBO {cache:?}");
        println!(
            "STREAM FBO RESIDENCY bytes={} resident_pages={} pooled_pages={}",
            cache.resident_bytes, cache.resident_pages, cache.pooled_pages
        );
        println!("STREAM GPU PAGES {pages:?}");
    }
    println!(
        "STREAM BENCHMARK OK {total_commits} commits, {} frames -> {}",
        frames + 60,
        path.display()
    );
    Ok(())
}

struct App {
    root: std::path::PathBuf,
    save_dir: Option<std::path::PathBuf>,
    new_game_save: bool,
    hot_save_at: std::time::Instant,
    /// `--persist-worldgen`
    writes_chunks: bool,
    hud_opts: hud_bridge::HudOptions,
    scene: Scene,
    async_stream: Option<AsyncWorldStreamer>,
    native_export: Option<std::path::PathBuf>,
    native_export_full: bool,
    live: Option<Live>,
    cam: Camera,
    zoom: zomboid_engine::zombie::core::textures::multi_texture_fbo2::MultiTextureFbo2,
    /// the keys held, by the name of their binding, and what they make the player do
    held: std::collections::HashMap<&'static str, i32>,
    input: zomboid_engine::zombie::characters::character_input::CharacterInput,
    zoom_keys: [zomboid_engine::zombie::characters::character_input::TimedInputHandler; 2],
    player_camera: zomboid_engine::zombie::iso::player_camera::PlayerCamera,
    /// the option `zoom` has its levels from
    zoom_levels: Option<String>,
    /// what the surface can do, and whether it was last set not to wait for the display
    present_modes: Vec<wgpu::PresentMode>,
    unsynchronized: bool,
    pacer: view_options::Pacer,
    world: World,
    real_player: Option<DesktopPlayer>,
    player_failed: bool,
    diagnostic_inventory: bool,
    /// The last failure of the context key's target, so that it is logged once
    context_error: Option<String>,
    acc: f32,
    keys: std::collections::HashSet<KeyCode>,
    /// `--hold-keys` (`walk_script`) and when its first frame was
    walk: Vec<(std::collections::HashSet<KeyCode>, f32)>,
    walk_start: Option<std::time::Instant>,
    drag: Option<(f64, f64)>,
    last: std::time::Instant,
    /// Continuous height of the player (fractional on stairs); `None` until the first move.
    height: Option<f32>,
    stream_publication: StreamPublication,
    profiler: Option<frame_profile::Profiler>,
    hitches: hitch::Hitches,
    gpu_profile_path: Option<std::path::PathBuf>,
    resource_profiler: Option<resource_profile::ResourceProfiler>,
    world_metadata: Option<zomboid_engine::zombie::iso::iso_world::SharedWorldMetadata>,
    profile_frame_id: u64,
    interpolate_visuals: bool,
    previous_visual: Option<visual_interpolation::VisualSample>,
    depth_bundles: bool,
    fbo: bool,
    no_vsync: bool,
    profile_frames: Option<u64>,
    submitted_frames: u64,
    /// The window to draw in instead of making one (the menu's, after its loading screen: menu::run)
    adopt_window: Option<Arc<Window>>,
    /// The menu session's UI frames (`--menu`: IngameState's UIManager.render over the world)
    session_ui: Option<session_ui::SessionUiSlot>,
    told_corpses: session_ui::ToldCorpses,
    /// `--capture-frames <dir> <first> <count>`: presented frames `first..first+count` written as PNGs (a diagnostic)
    capture: Option<(std::path::PathBuf, u64, u64)>,
    /// Frames presented so far
    presented: u64,
    /// The GPU parts made before the click under the menu's loading screen (`prepare_world_step`)
    prepared_gpu: Option<PreparedGpu>,
    /// The native player still to make (`player_step`), before `real_player` is read
    pending_player: Option<PendingPlayer>,
}

/// One presented surface texture into `out` as RGBA8 PNG (`bgra`: the surface's channel order). A diagnostic of
/// `--capture-frames`; the surface must have been configured with COPY_SRC.
fn capture_surface(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tex: &wgpu::Texture,
    size: (u32, u32),
    bgra: bool,
    out: &std::path::Path,
) -> anyhow::Result<()> {
    let bpr = (size.0 * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(bpr * size.1),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bpr),
                rows_per_image: Some(size.1),
            },
        },
        wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely())?;
    let data = slice.get_mapped_range()?;
    let mut rgba = Vec::with_capacity((size.0 * size.1 * 4) as usize);
    for row in 0..size.1 {
        let line = &data[(row * bpr) as usize..(row * bpr + size.0 * 4) as usize];
        if bgra {
            for px in line.as_chunks::<4>().0.iter() {
                rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
        } else {
            rgba.extend_from_slice(line);
        }
    }
    let mut png = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(out)?),
        size.0,
        size.1,
    );
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(&rgba)?;
    Ok(())
}

/// Prefer truly unsynchronized presentation; never silently fall back to FIFO.
fn select_present_mode(
    modes: &[wgpu::PresentMode],
    no_vsync: bool,
) -> Result<wgpu::PresentMode, String> {
    use wgpu::PresentMode::*;
    if !no_vsync {
        return Ok(Fifo);
    }
    [Immediate, Mailbox]
        .into_iter()
        .find(|m| modes.contains(m))
        .ok_or_else(|| format!("--no-vsync unsupported by surface: {modes:?}"))
}

/// Vulkan Mailbox can hold a front buffer while the next image is acquired.
/// A higher latency budget is a diagnostic option, not a proven fix for
/// compositor/driver stalls. Keep the known-good default without the flag.
fn desired_surface_latency(mode: wgpu::PresentMode, mailbox_extra_image: bool) -> u32 {
    if mailbox_extra_image && mode == wgpu::PresentMode::Mailbox {
        3
    } else {
        2
    }
}

#[cfg(test)]
mod presentation_tests {
    use super::{desired_surface_latency, select_present_mode};
    use wgpu::PresentMode::*;

    #[test]
    fn explicit_uncapped_mode_never_silently_uses_fifo() {
        assert_eq!(
            select_present_mode(&[Fifo, Mailbox, Immediate], false).unwrap(),
            Fifo
        );
        assert_eq!(
            select_present_mode(&[Fifo, Mailbox, Immediate], true).unwrap(),
            Immediate
        );
        assert_eq!(
            select_present_mode(&[Fifo, Mailbox], true).unwrap(),
            Mailbox
        );
        assert!(select_present_mode(&[Fifo], true).is_err());
    }

    #[test]
    fn mailbox_latency_extra_image_is_opt_in() {
        assert_eq!(desired_surface_latency(Mailbox, false), 2);
        assert_eq!(desired_surface_latency(Mailbox, true), 3);
        assert_eq!(desired_surface_latency(Fifo, true), 2);
        assert_eq!(desired_surface_latency(Immediate, true), 2);
    }
}

/// The surface format `resumed` picks: non-sRGB, so atlas bytes pass through unchanged (matches the CPU reference).
fn surface_format(caps: &wgpu::SurfaceCapabilities) -> wgpu::TextureFormat {
    caps.formats
        .iter()
        .copied()
        .find(|f| !f.is_srgb())
        .unwrap_or(caps.formats[0])
}

/// What `resumed` makes on the device before it needs the window's surface: the world renderer and the character,
/// Lua UI and zombie renderers, the Lua inventory preloaded and the first frame's pipelines warmed. `resumed` makes it
/// all at once; under the menu's loading screen `prepare_world_step` makes it one stage per frame, before the click.
struct LiveParts {
    /// made with the first warmup frame
    sky: Option<LiveSky>,
    /// warmup frames drawn
    warmed: u32,
    format: wgpu::TextureFormat,
    /// the window's size in pixels (the Lua UI's screen and the warmup target)
    size: (u32, u32),
    gfx: Gfx,
    character_renderer: Option<CharacterRenderer>,
    zombie_renderers: Option<desktop_zombies::ZombieRenderers>,
    inventory_panel: Option<inventory_panel::InventoryPanel>,
    lua_start: Option<lua_inventory::LuaInventoryStart>,
    lua_inventory: Option<lua_inventory::LuaInventory>,
    lua_ui_renderer: Option<lua_ui_renderer::LuaUiRenderer>,
    live_hud: Option<hud_bridge::LiveHud>,
    /// the next `live_parts_step` stage
    next: u8,
}

impl LiveParts {
    fn done(&self) -> bool {
        self.next >= 5
    }
}

/// The climate and what a frame's light comes from.
struct LiveSky {
    climate: Option<zomboid_engine::zombie::iso::weather::climate_live::LiveClimate>,
    /// `IsoWorld.isHydroPowerOn()` of the loaded world
    power_grid: bool,
    /// the flash of the last strike (`ThunderStorm.lightningInfos[0]`) and the session's frame it is up to
    lightning: zomboid_engine::zombie::iso::weather::thunder_storm::PlayerLightning,
    lightning_serial: u64,
    /// `SandboxOptions.maxFogIntensity`, `maxRainFxIntensity`
    weather_limits: (i32, i32),
    /// `SandboxOptions.enableSnowOnGround`
    snow_on_ground: bool,
    /// `SandboxOptions.generatorTileRange` and `generatorVerticalPowerRange`, `allowExteriorGenerator`
    generators: (zomboid_engine::zombie::iso::iso_chunk::GeneratorRange, bool),
    /// the textures could not be read: said once
    weather_failed: bool,
    root: std::path::PathBuf,
    rng: zomboid_engine::zombie::core::random::rand_abstract::RandAbstract<
        zomboid_engine::java::Random,
    >,
}

impl LiveSky {
    /// The light of the next frame drawn.
    fn light(
        &mut self,
        gfx: &mut Gfx,
        cam: &mut Camera,
        clock: Option<&zomboid_scene::sim::GameClock>,
        scene: &Scene,
    ) {
        if let (Some(cl), Some(clk)) = (self.climate.as_mut(), clock) {
            let _ = desktop_climate::tick_desktop_climate(cl, clk, &mut self.rng);
            gfx.day_light_strength = Some(cl.sight().daylight);
            // NightDarkness 3 is the sandbox default (PLACEHOLDER: the save's sandbox is not read here)
            // ClimateManager.update: what the frames of the session did to the flash, and how fast its clock runs
            let session = session_ui::world_time();
            let multiplier = match &session {
                Some((_, t)) if t.game_speed == 0 => None,
                Some((_, t)) => Some(t.game_time.get_multiplier()),
                None => Some(clk.effective_multiplier),
            };
            if let Some((serial, t)) = &session {
                if self.lightning_serial != *serial && t.game_speed != 0 {
                    self.lightning.update(&t.game_time);
                    let (x, y) = gfx.weather.as_ref().map_or((0, 0), |w| w.player_square());
                    for e in &t.climate.thunder_storm.local_thunder_events {
                        self.lightning.thunder_event(e, (x, y));
                    }
                }
                self.lightning_serial = *serial;
            }
            gfx.light = Some(lighting::climate_light(
                cl,
                3,
                self.power_grid,
                Some(&self.lightning),
            ));
            if let Some(l) = gfx.light.as_mut() {
                (l.power.generators, l.power.exterior_generators) = self.generators;
                if !self.snow_on_ground {
                    l.snow = Default::default();
                }
            }
            // the ported light replaces the global colour proxy below
            if gfx.lit {
                cam.light_rgb = [1.0; 3];
            } else if let Some(rgb) = desktop_climate::exterior_light_proxy(cl, true) {
                cam.light_rgb = [
                    (rgb[0] * 1.9).clamp(0.18, 1.0),
                    (rgb[1] * 1.9).clamp(0.20, 1.0),
                    (rgb[2] * 1.9).clamp(0.26, 1.0),
                ];
            }
            cam.fog = cl
                .manager
                .get_climate_float(
                    zomboid_engine::zombie::iso::weather::climate_manager::FLOAT_FOG_INTENSITY,
                )
                .get_final_value();
            if gfx.weather.is_none() {
                let packs = gfx.world_depth.as_ref().and_then(|d| d.texture_packs());
                if let Some(packs) = packs.filter(|_| !self.weather_failed) {
                    match weather_renderer::Weather::new(
                        &gfx.device,
                        &gfx.queue,
                        gfx.format,
                        &self.root,
                        &packs,
                        self.weather_limits,
                    ) {
                        Ok(w) => gfx.weather = Some(w),
                        Err(e) => {
                            log::error!("weather: {e}");
                            self.weather_failed = true;
                        }
                    }
                }
            }
            if let Some(d) = gfx.world_depth.as_mut() {
                use zomboid_engine::zombie::iso::objects::object_render_effects::EffectsEnv;
                use zomboid_engine::zombie::iso::weather::climate_manager::FLOAT_WIND_ANGLE_INTENSITY;
                let enabled = view_options::get().is_some_and(|o| o.wind_sprites);
                let env = multiplier.map(|multiplier| EffectsEnv {
                    multiplier,
                    wind_tick_final: cl.manager.wind_tick_final,
                    wind_angle_intensity: cl
                        .manager
                        .get_climate_float(FLOAT_WIND_ANGLE_INTENSITY)
                        .get_final_value(),
                    do_wind_sprite_effects: enabled,
                    do_door_sprite_effects: view_options::get().is_none_or(|o| o.door_sprites),
                });
                d.update_wind(&gfx.queue, scene, env.as_ref(), enabled, &mut self.rng);
            }
            if let Some(weather) = gfx.weather.as_mut() {
                // the ported fog replaces the grey over everything
                cam.fog = 0.0;
                if let Some(o) = view_options::get() {
                    weather.options = o.weather;
                }
                weather.update(&cl.manager, multiplier, 1.0 / cam.zoom);
                let packs = gfx.world_depth.as_ref().and_then(|d| d.texture_packs());
                if let Some(packs) = packs {
                    weather.load_flames(&gfx.device, &gfx.queue, &self.root, &packs);
                }
            }
        }
    }
}

/// The menu's GPU (instance, adapter, device) and the LiveParts made on it before the click, for `resumed`.
struct PreparedGpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    parts: LiveParts,
}

/// System.currentTimeMillis
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The display's frames a second; 60 when it does not say.
fn refresh_hz(window: &Window) -> f32 {
    let monitor = window.current_monitor();
    let mhz = monitor.and_then(|m| m.refresh_rate_millihertz());
    mhz.map_or(60.0, |v| v as f32 / 1000.0)
}

impl App {
    /// The held bindings of the options screen (CharacterInputKeyBinding.isKeyDown), then
    /// CharacterInputComponent.updateToggleButtons with IsoPlayer.UpdateInputState, and the zoom keys of
    /// UIManager.update.
    fn update_input(&mut self) {
        use zomboid_engine::zombie::characters::character_input::InputKeys;
        let Some(l) = &self.live else { return };
        if !self.walk.is_empty() {
            let start = *self.walk_start.get_or_insert_with(std::time::Instant::now);
            let round: f32 = self.walk.iter().map(|step| step.1).sum();
            let mut at = start.elapsed().as_secs_f32() % round;
            for (keys, seconds) in &self.walk {
                if at < *seconds {
                    self.keys.clone_from(keys);
                    break;
                }
                at -= seconds;
            }
        }
        let options = view_options::get();
        let session = options.as_ref().filter(|o| o.keys.has_binding("Forward"));
        let default = session.is_none().then(view_options::default_keys);
        let Some(maps) = session.map(|o| &o.keys).or(default.as_ref()) else {
            return;
        };
        let codes = held_codes(&self.keys, l.modifiers);
        let session_input = session_ui::input();
        let down = |k: i32| match k {
            10001 => l.world_aim_button,
            10000.. => {
                !session_input.menu_open
                    && usize::try_from(k - 10000)
                        .is_ok_and(|b| session_input.buttons.get(b) == Some(&true))
            }
            _ => codes.contains(&k),
        };
        self.held = [
            "Forward",
            "Backward",
            "Left",
            "Right",
            "Run",
            "Sprint",
            "Crouch",
            "Melee",
            "Interact",
            "CancelAction",
            "Aim",
            "PanCamera",
            "Zoom in",
            "Zoom out",
        ]
        .into_iter()
        .map(|n| (n, maps.which_key_down(n, down)))
        .filter(|(_, k)| *k != 0)
        .collect();
        let aim = self.held.get("Aim").copied().unwrap_or(0);
        let option = |f: fn(&view_options::ViewOptions) -> bool| options.as_ref().is_some_and(f);
        let now = now_ms();
        self.input.update(
            now,
            &InputKeys {
                aim: aim != 0,
                aim_is_mouse: aim >= 10000,
                run: self.held.contains_key("Run"),
                sprint: self.held.contains_key("Sprint"),
                toggle_to_aim: option(|o| o.toggle_to_aim),
                toggle_to_run: option(|o| o.toggle_to_run),
                toggle_to_sprint: option(|o| o.toggle_to_sprint),
                double_tap_to_sprint: option(|o| o.double_tap_to_sprint),
                climbing: self
                    .real_player
                    .as_ref()
                    .is_some_and(|p| p.controller.climbing_fence_or_window()),
                bump_fall: false,
            },
        );
        if !["Forward", "Backward", "Left", "Right"]
            .iter()
            .any(|n| self.held.contains_key(n))
        {
            self.input.stand_still();
        }
        for (t, (name, del)) in self
            .zoom_keys
            .iter_mut()
            .zip([("Zoom in", -1), ("Zoom out", 1)])
        {
            t.update_state(now, self.held.contains_key(name), false, false);
            if t.is_key_pressed() && !session_input.paused {
                self.zoom.do_zoom_scroll(del);
            }
        }
    }

    /// The zoom options, then zombie.core.textures.MultiTextureFBO2.update. NOT PORTED in the automatic zoom: coming
    /// closer for a zombie that targets the player.
    fn update_zoom(&mut self, seconds: f32) {
        use zomboid_engine::zombie::core::textures::multi_texture_fbo2::AutoZoomInput;
        use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
        use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
        if let Some(v) = view_options::get() {
            if self.zoom_levels.as_ref() != Some(&v.zoom_levels) {
                self.zoom.set_zoom_levels_from_option(&v.zoom_levels);
                self.zoom.recreate();
                self.zoom_levels = Some(v.zoom_levels);
            }
            self.zoom.zoom_enabled = v.zoom;
            self.zoom.auto_zoom = v.auto_zoom;
        }
        let character = self.real_player.as_ref().map(|p| {
            let square = p.controller.player.current_square;
            let square =
                square.and_then(|(x, y, z)| self.scene.state.as_ref()?.get_grid_square(x, y, z));
            AutoZoomInput {
                right_click_off: (
                    self.player_camera.right_click_x,
                    self.player_camera.right_click_y,
                ),
                zoom_in: square.is_some_and(|q| !q.has(IsoFlagType::exterior)),
                in_vehicle: p.vehicle.is_some(),
            }
        });
        // GameTime: fpsMultiplier is 60 over the frame rate, getMultiplier has 0.8 more
        self.zoom.update(character, seconds * 60.0 * 0.8);
        self.cam.zoom = 1.0 / self.zoom.zoom();
        let z = &self.zoom;
        sound::set_camera_zoom(z.zoom(), z.min_zoom(), z.max_zoom());
    }
    fn persist_new_game(&self) -> Result<(), String> {
        if !self.new_game_save {
            return Ok(());
        }
        let (Some(dir), Some(player), Some(state)) = (
            self.save_dir.as_deref(),
            self.real_player.as_ref(),
            self.scene.state.as_ref(),
        ) else {
            return Err("new-game player or save state unavailable".into());
        };
        new_game_save::write_player(
            &self.root,
            dir,
            &state.world.scripts,
            &state.world.meta_grid,
            player,
        )
    }

    /// A game continued from the menu saves its player on exit; `--save` runs (diagnostics) leave the save alone.
    fn persist_continued_game(&self) {
        if self.new_game_save || self.session_ui.is_none() {
            return;
        }
        if let (Some(dir), Some(player), Some(state)) = (
            self.save_dir.as_deref(),
            self.real_player.as_ref(),
            self.scene.state.as_ref(),
        ) {
            match new_game_save::write_continued_player(
                &self.root,
                dir,
                &state.world.scripts,
                player,
            )
            .and_then(|()| new_game_save::save_meta_grid(dir, &state.world.meta_grid))
            {
                Ok(()) => log::info!("saved the player"),
                Err(e) => {
                    log::error!("the player was not saved: {e}");
                    PLAYER_NOT_SAVED.set(true);
                }
            }
        }
    }

    /// `WorldScene::add_player_corpse`: the body on its square, facing as the player did; the player is not drawn.
    fn drop_player_corpse(
        &mut self,
        at: (i32, i32, i32),
        mut body: zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody,
    ) {
        if let Some(p) = &self.real_player {
            let (angle, on_front, by_fall) = p.controller.corpse_pose();
            body.angle = angle;
            body.fall_on_front = on_front;
            body.killed_by_fall = by_fall;
            // the blood and the dirt the simulation put on the body since the session took its look
            let worn = &p.controller.player.base.human_visual;
            let look = &mut body.human_visual;
            for (mine, live) in [
                (&mut look.blood, &worn.blood),
                (&mut look.dirt, &worn.dirt),
                (&mut look.holes, &worn.holes),
            ] {
                for (a, b) in mine.iter_mut().zip(live) {
                    *a = (*a as u8).max(*b as u8) as i8;
                }
            }
        }
        let drop = zomboid_scene::scene::corpses::CorpseDrop {
            deposited: false,
            at,
            body,
            garments: Vec::new(),
            carried: Vec::new(),
            seed: 0,
        };
        let added = match &self.async_stream {
            Some(worker) => worker.add_corpse(drop),
            None => self.scene.add_corpse_unrebuilt(&drop),
        };
        if let Err(e) = added {
            log::error!("the dead player's corpse: {e}");
        }
        if let Some(l) = &mut self.live {
            l.gfx.player_is_corpse = true;
        }
    }

    /// `WorldScene::close_for_respawn`: GameWindow.save's zombies, chunks and meta grid; the dead player's row is
    /// replaced by the host.
    fn leave_dead_player(&mut self) {
        if let Some(Err(e)) = self
            .real_player
            .as_mut()
            .map(DesktopPlayer::save_population)
        {
            log::error!("the zombies were not saved: {e}");
        }
        self.save_chunks();
        if let (Some(dir), Some(state)) = (self.save_dir.as_deref(), self.scene.state.as_ref()) {
            if let Err(e) = new_game_save::save_meta_grid(dir, &state.world.meta_grid) {
                log::error!("map_meta.bin was not saved: {e}");
            }
        }
    }

    /// zombie.GameWindow.save(true) while the game goes on: the player, the zombies and the chunks. The session's files
    /// are its own to write next, unless `PLAYER_NOT_SAVED`.
    fn save_in_game(&mut self) {
        if let Err(e) = self.persist_new_game() {
            log::error!("new-game save rejected: {e}");
            PLAYER_NOT_SAVED.set(true);
            return;
        }
        self.persist_continued_game();
        if let Some(Err(e)) = self
            .real_player
            .as_mut()
            .map(DesktopPlayer::save_population)
        {
            log::error!("the zombies were not saved: {e}");
        }
        self.save_chunks();
    }

    /// zombie.iso.ChunkSaveWorker.HotsaveAncilliarySystems, once the chunks are written: PlayerDB.savePlayers and
    /// `map_meta.bin` here, the rest by the session (`HOT_SAVED`). The files are written by `chunk_save_worker`.
    fn save_after_hot_save(&mut self) {
        if let (Some(_), Some(dir), Some(player), Some(state)) = (
            self.session_ui.as_ref(),
            self.save_dir.as_deref(),
            self.real_player.as_ref(),
            self.scene.state.as_ref(),
        ) {
            let world = &state.world;
            if new_game_save::hot_save_player(
                &self.root,
                dir,
                &world.scripts,
                player,
                self.new_game_save,
            ) {
                HOT_SAVED.set(Some(new_game_save::rooms_and_buildings(&world.meta_grid)));
                return;
            }
        }
        if let Err(e) = self.persist_new_game() {
            log::error!("hot save: the player was not saved: {e}");
            return;
        }
        self.persist_continued_game();
        if PLAYER_NOT_SAVED.take() || self.session_ui.is_none() {
            return;
        }
        if let Some(state) = &self.scene.state {
            let rooms = new_game_save::rooms_and_buildings(&state.world.meta_grid);
            HOT_SAVED.set(Some(rooms));
        }
    }

    fn save_chunks(&mut self) {
        // the worker owns the chunks when there is one
        let saved = match &mut self.async_stream {
            Some(worker) => worker.save_changed_chunks(),
            None => self
                .scene
                .save_changed_chunks(true)
                .map_err(|e| format!("{e:#}")),
        };
        match saved {
            Ok(0) => {}
            Ok(n) => log::info!("saved {n} changed chunks"),
            Err(e) => log::error!("saving the changed chunks: {e}"),
        }
    }

    /// The first part of `resumed` after the world renderer: its scene options and the character and UI renderers.
    fn live_parts(
        &mut self,
        mut gfx: Gfx,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> Result<LiveParts, String> {
        if self.async_stream.is_some() {
            self.scene.enable_gpu_atlas_deltas();
        }
        if let Some(depth) = &mut gfx.world_depth {
            depth.set_render_bundle_cache_enabled(self.depth_bundles);
        }
        let character_renderer = self
            .real_player
            .as_ref()
            .map(|p| p.renderer(&gfx.device, &gfx.queue, format))
            .transpose()
            .map_err(|e| format!("Human renderer initialization: {e}"))?;
        start_phase("resumed: character renderer");
        let inventory_panel = if self.real_player.is_some() && self.diagnostic_inventory {
            match inventory_panel::InventoryPanel::new(&gfx.device, &gfx.queue, format, &self.root)
            {
                Ok(panel) => Some(panel),
                Err(e) => {
                    log::error!("inventory panel: {e}");
                    None
                }
            }
        } else {
            None
        };
        let lua_ui_renderer = if self.real_player.is_some() && !self.diagnostic_inventory {
            match lua_ui_renderer::LuaUiRenderer::new(&gfx.device, &gfx.queue, format, &self.root) {
                Ok(renderer) => Some(renderer),
                Err(e) => {
                    log::error!("original Lua UI renderer: {e}");
                    None
                }
            }
        } else {
            None
        };
        Ok(LiveParts {
            format,
            size,
            gfx,
            character_renderer,
            zombie_renderers: None,
            inventory_panel,
            lua_start: None,
            lua_inventory: None,
            live_hud: None,
            lua_ui_renderer,
            sky: None,
            warmed: 0,
            next: 0,
        })
    }

    fn live_sky(&self) -> LiveSky {
        let mut rng = zomboid_engine::zombie::core::random::rand_abstract::RandAbstract::new(
            zomboid_engine::java::Random::new(
                zomboid_engine::zombie::core::random::pz_seed_generator::seed(12345),
            ),
        );
        // IsoWorld.isHydroPowerOn: decided once, when the world loads
        let weather_limits;
        let generators;
        let snow_on_ground;
        let power_grid = {
            let mut sb = zomboid_engine::zombie::sandbox_options::SandboxOptions::new();
            if let Some(bytes) = self
                .save_dir
                .as_deref()
                .and_then(|d| std::fs::read(d.join("map_sand.bin")).ok())
            {
                let _ = sb.load(&bytes);
            }
            generators = (
                zomboid_engine::zombie::iso::iso_chunk::GeneratorRange {
                    radius: sb.get_int("GeneratorTileRange").unwrap_or(20),
                    vertical: sb.get_int("GeneratorVerticalPowerRange").unwrap_or(3),
                },
                !matches!(
                    sb.get("AllowExteriorGenerator"),
                    Some(zomboid_engine::zombie::sandbox_options::Value::Boolean(
                        false
                    ))
                ),
            );
            snow_on_ground = !matches!(
                sb.get("EnableSnowOnGround"),
                Some(zomboid_engine::zombie::sandbox_options::Value::Boolean(
                    false
                ))
            );
            weather_limits = (
                sb.get_int("MaxFogIntensity").unwrap_or(1),
                sb.get_int("MaxRainFxIntensity").unwrap_or(1),
            );
            self.world
                .clock
                .as_ref()
                .is_none_or(|c| lighting::power_grid_exists(c, &sb))
        };
        let climate =
            if let (Some(st), Some(clk)) = (self.scene.state.as_ref(), self.world.clock.as_ref()) {
                let mut sb = zomboid_engine::zombie::sandbox_options::SandboxOptions::new();
                if let Some(dir) = self.save_dir.as_deref() {
                    if let Ok(bytes) = std::fs::read(dir.join("map_sand.bin")) {
                        let _ = sb.load(&bytes);
                    }
                }
                desktop_climate::init_desktop_climate(
                    &self.root,
                    st,
                    Some(clk),
                    &sb,
                    self.save_dir.as_deref(),
                    "Sandbox",
                    0,
                    true,
                    &mut rng,
                )
                .ok()
            } else {
                None
            };
        LiveSky {
            climate,
            power_grid,
            lightning: Default::default(),
            lightning_serial: 0,
            weather_limits,
            snow_on_ground,
            generators,
            weather_failed: false,
            root: self.root.clone(),
            rng,
        }
    }

    /// One more stage of `parts`: the Lua inventory preload (two), the zombie visuals, the HUD, the render warmup (a frame
    /// per step). The window answers the system only between two: a stage must stay well under the 5 s after which
    /// Windows calls the program not responding, on slower machines too. `in_session`: the menu's session has the UI.
    fn live_parts_step(&mut self, parts: &mut LiveParts, in_session: bool) -> Result<(), String> {
        let stage = parts.next;
        parts.next += 1;
        let (width, height) = parts.size;
        match stage {
            0 => {
                // The original UI VM and its first visible resources are initialized
                // during startup, not in the keyboard callback for opening inventory. The menu's session has the
                // game's own inventory window: no second VM with the same scripts then.
                if !in_session && self.real_player.is_some() && parts.lua_ui_renderer.is_some() {
                    let scripts = self.scene.state.as_ref().map(|s| s.world.scripts.clone());
                    match lua_inventory::LuaInventoryStart::new(&self.root, parts.size, scripts) {
                        Ok(start) => parts.lua_start = Some(start),
                        Err(e) => log::error!("inventory preload: {e}"),
                    }
                }
                start_phase("resumed: lua inventory VM");
            }
            1 => {
                let gfx = &parts.gfx;
                if let (Some(p), true) = (&mut self.real_player, in_session) {
                    if let Err(e) = p.refresh_inventory(&self.scene, self.world.clock.as_ref()) {
                        log::error!("inventory preload: {e}");
                    }
                } else if let (Some(p), Some(renderer), Some(vm)) = (
                    &mut self.real_player,
                    &mut parts.lua_ui_renderer,
                    parts.lua_start.take(),
                ) {
                    let start = std::time::Instant::now();
                    let result = (|| -> Result<lua_inventory::LuaInventory, String> {
                        p.refresh_inventory(&self.scene, self.world.clock.as_ref())?;
                        let snapshot =
                            p.inventory_snapshot(&self.scene, self.world.clock.as_ref())?;
                        let mut ui = vm.finish(snapshot)?;
                        let commands = ui.draw_commands((width, height))?;
                        renderer.prewarm(&gfx.device, &gfx.queue, &commands)?;
                        Ok(ui)
                    })();
                    match result {
                        Ok(ui) => {
                            parts.lua_inventory = Some(ui);
                            println!(
                                "inventory: original Lua UI preloaded in {:.2}s",
                                start.elapsed().as_secs_f64()
                            );
                        }
                        Err(e) => log::error!("inventory preload: {e}"),
                    }
                }
                start_phase("resumed: lua inventory preload");
            }
            2 => {
                let mut zombie_renderers = self
                    .real_player
                    .as_ref()
                    .filter(|p| p.population_enabled() || p.live_zombie_actors().next().is_some())
                    .map(|p| p.zombie_renderers(&self.root))
                    .transpose()
                    .map_err(|e| format!("native zombie renderer: {e}"))?;
                if let (Some(z), Some(p), Some(renderer)) = (
                    &mut zombie_renderers,
                    &self.real_player,
                    &parts.character_renderer,
                ) {
                    let started = std::time::Instant::now();
                    z.refresh_corpses(&self.scene);
                    let corpses: Vec<_> = z.corpses.iter().cloned().collect();
                    z.prepare(
                        &parts.gfx.device,
                        &parts.gfx.queue,
                        parts.format,
                        p,
                        renderer,
                        &corpses,
                        |_| true,
                        true,
                    )
                    .map_err(|e| format!("native zombie visual preload: {e}"))?;
                    println!(
                        "zombie visuals: {} original outfits preloaded in {:.2}s",
                        z.uploaded,
                        started.elapsed().as_secs_f64()
                    );
                }
                parts.zombie_renderers = zombie_renderers;
                start_phase("resumed: zombie visuals preload");
            }
            3 => {
                if self.hud_opts.enabled {
                    parts.live_hud = Some(hud_bridge::LiveHud::new(
                        &parts.gfx.device,
                        &parts.gfx.queue,
                        parts.format,
                        &self.root,
                        self.save_dir.as_deref(),
                        self.hud_opts,
                    ));
                }
                start_phase("resumed: HUD");
            }
            _ => {
                // Execute the real initial world/model render path before starting
                // the simulation clock. Pipeline creation alone does not warm lazy
                // driver compilation, render targets or FBO composition. With the light of the game and as many frames
                // as the chunk textures need, or the first frames in game make them.
                if parts.sky.is_none() {
                    let mut sky = self.live_sky();
                    sky.light(
                        &mut parts.gfx,
                        &mut self.cam,
                        self.world.clock.as_ref(),
                        &self.scene,
                    );
                    parts.sky = Some(sky);
                    // LightingThread (PerformanceSettings.lightingThread, on in the original): the window's lighting passes run on
                    // their own thread at lightingFps; `--no-lighting-thread` keeps them inline (the mode of `--shot`)
                    if !std::env::args().any(|a| a == "--no-lighting-thread") {
                        let fps =
                            zomboid_engine::zombie::core::performance_settings::PerformanceSettings::default()
                                .lighting_fps;
                        if let Err(e) = parts.gfx.cutaway.set_lighting_thread(Some(fps)) {
                            log::warn!("{e}; lighting stays on the render thread");
                        }
                    }
                }
                let gfx = &mut parts.gfx;
                let target = gfx.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("startup render warmup"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: parts.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                let view = target.create_view(&Default::default());
                let mut markers: Vec<_> = self
                    .world
                    .zombies
                    .iter()
                    .filter(|z| !z.combat_dead && !z.native_owned)
                    .map(|z| self.scene.marker("__zombie", z.x, z.y, z.z))
                    .collect();
                if self.real_player.is_none() {
                    markers.push(self.scene.marker(
                        "__player",
                        self.world.player.x,
                        self.world.player.y,
                        self.world.player.z,
                    ));
                }
                let builds = |gfx: &Gfx| (gfx.world_depth.as_ref()).map(|d| d.cache_stats().builds);
                let before = builds(gfx);
                if let (Some(p), Some(renderer)) =
                    (&self.real_player, &mut parts.character_renderer)
                {
                    gfx.draw_player_sample(
                        &view,
                        (width, height),
                        self.cam,
                        &self.scene,
                        &markers,
                        p,
                        renderer,
                        None,
                        parts.zombie_renderers.as_mut(),
                        None,
                    )
                    .map_err(|e| format!("startup render warmup: {e}"))?;
                } else {
                    gfx.draw(&view, (width, height), self.cam, &markers);
                }
                gfx.device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .map_err(|e| format!("startup GPU warmup: {e}"))?;
                parts.warmed += 1;
                let settled = parts.warmed > 1
                    && builds(&parts.gfx) == before
                    && !parts.gfx.cutaway.lighting_busy();
                // the limit: chunks changing under a view larger than the texture cache could keep it busy
                if !settled && parts.warmed < 60 {
                    parts.next = stage;
                    return Ok(());
                }
                println!("graphics: warmed in {} frames", parts.warmed);
                start_phase("resumed: render warmup");
            }
        }
        Ok(())
    }
}

impl ApplicationHandler for App {
    /// IngameState.exit saves the world's chunks: with `--persist-worldgen`, the ones the player changed.
    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if SAVE_IN_GAME.take() {
            self.save_in_game();
        } else {
            self.save_chunks();
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.live.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("zomboid-rs")
            .with_inner_size(winit::dpi::LogicalSize::new(1280, 720));
        let window = match self.adopt_window.take() {
            Some(w) => {
                w.set_title("zomboid-rs");
                w
            }
            None => {
                let w = Arc::new(el.create_window(attrs).unwrap());
                // GameWindow.init: Mouse.initCustomCursor
                cursor::init_custom_cursor(el, &w, &self.root);
                w
            }
        };
        start_phase("App::resumed: entry");
        while self.pending_player.is_some() {
            if let Err(e) = self.player_step() {
                log::error!("native player: {e}");
                el.exit();
                return;
            }
        }
        let prepared = self.prepared_gpu.take();
        let instance = match &prepared {
            Some(p) => p.instance.clone(),
            None => gpu_instance::new(Some(&window)),
        };
        let surface = instance.create_surface(window.clone()).unwrap();
        let (adapter, device, queue) = match &prepared {
            Some(p) => (
                p.adapter.clone(),
                p.parts.gfx.device.clone(),
                p.parts.gfx.queue.clone(),
            ),
            None => init_device(&instance, Some(&surface)).expect("gpu"),
        };
        let caps = surface.get_capabilities(&adapter);
        self.present_modes = caps.present_modes.clone();
        self.unsynchronized = self.no_vsync;
        // non-sRGB so atlas bytes pass through unchanged (matches the CPU reference)
        let format = match &prepared {
            Some(p) => p.parts.format,
            None => surface_format(&caps),
        };
        let sz = window.inner_size();
        let present_mode = match select_present_mode(&caps.present_modes, self.no_vsync) {
            Ok(mode) => mode,
            Err(e) => {
                log::error!("{e}");
                el.exit();
                return;
            }
        };
        println!(
            "presentation: {present_mode:?} (adapter: {})",
            adapter.get_info().name
        );
        let copy_src =
            self.capture.is_some() && caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
        let config = wgpu::SurfaceConfiguration {
            usage: if copy_src {
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC
            } else {
                wgpu::TextureUsages::RENDER_ATTACHMENT
            },
            format,
            width: sz.width.max(1),
            height: sz.height.max(1),
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: desired_surface_latency(
                present_mode,
                std::env::args().any(|arg| arg == "--mailbox-extra-image"),
            ),
            color_space: Default::default(),
        };
        surface.configure(&device, &config);
        start_phase("resumed: gpu device + surface");
        let mut parts = match prepared {
            // made stage by stage under the loading screen (prepare_world_step)
            Some(p) => p.parts,
            None => {
                let gfx = match Gfx::new(
                    device,
                    queue,
                    format,
                    &self.scene,
                    self.real_player.is_some(),
                    &self.root,
                    self.fbo,
                ) {
                    Ok(g) => g,
                    Err(e) => {
                        log::error!("world renderer initialization: {e}");
                        el.exit();
                        return;
                    }
                };
                start_phase("resumed: Gfx::new");
                match self.live_parts(gfx, format, (config.width, config.height)) {
                    Ok(p) => p,
                    Err(e) => {
                        log::error!("{e}");
                        el.exit();
                        return;
                    }
                }
            }
        };
        while !parts.done() {
            if let Err(e) = self.live_parts_step(&mut parts, self.session_ui.is_some()) {
                log::error!("{e}");
                el.exit();
                return;
            }
        }
        let LiveParts {
            gfx,
            character_renderer,
            zombie_renderers,
            inventory_panel,
            lua_inventory,
            lua_ui_renderer,
            live_hud,
            sky,
            ..
        } = parts;
        let Some(sky) = sky else {
            log::error!("world renderer initialization: no climate");
            el.exit();
            return;
        };
        let mut gfx = gfx;
        let path = self.gpu_profile_path.as_deref();
        match gpu_profile::GpuProfiler::new(&gfx.device, &gfx.queue, path) {
            Ok(Some(p)) => {
                gfx.gpu_profiler = Some(p);
                if let Some(path) = path {
                    println!("GPU timestamp profile -> {}", path.display());
                }
            }
            Ok(None) => log::warn!("GPU timestamp queries unsupported by selected adapter"),
            Err(e) => {
                log::error!("GPU profile: {e}");
                el.exit();
                return;
            }
        }
        let session_ui_layer = self
            .session_ui
            .as_ref()
            .map(|_| session_ui::SessionUiLayer::new(&gfx.device, format));
        let soft_cursor = cursor::SoftCursor::new(&gfx.device, &gfx.queue, format, &self.root);
        self.live = Some(Live {
            window,
            surface,
            config,
            gfx,
            character_renderer,
            zombie_renderers,
            animals: None,
            inventory_panel,
            lua_inventory,
            lua_ui_renderer,
            session_ui_layer,
            soft_cursor,
            live_hud,
            sky,
            session_paused: false,
            cursor: [0.0; 2],
            world_aim_button: false,
            world_attack: WorldAttackInput::default(),
            world_right_down: None,
            modifiers: winit::keyboard::ModifiersState::empty(),
        });
        self.last = std::time::Instant::now();
        start_phase("resumed: done (live)");
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        if matches!(ev, WindowEvent::RedrawRequested) && self.live.is_some() {
            self.update_input();
            self.update_zoom(self.last.elapsed().as_secs_f32());
        }
        // one still being written: this one waits, and takes the state of then
        if self.stream_publication.hot_saved && !chunk_save_worker::busy() {
            self.stream_publication.hot_saved = false;
            self.save_after_hot_save();
        }
        let Some(l) = &mut self.live else { return };
        // The window's devices go to the session's Lua UI (Mouse.update, GameKeyboard.update); while its in-game menu
        // (MainScreen, UIManager.visibleAllUi false) is open the game does not see them.
        let window_size = l.window.inner_size();
        let menu_open = session_ui::with_input(|i| {
            i.window = (window_size.width, window_size.height);
            match &ev {
                WindowEvent::CursorMoved { position, .. } => i.cursor_px = (position.x, position.y),
                WindowEvent::MouseInput { button, state, .. } => {
                    let b = match button {
                        MouseButton::Left => 0,
                        MouseButton::Right => 1,
                        MouseButton::Middle => 2,
                        MouseButton::Back => 3,
                        MouseButton::Forward => 4,
                        MouseButton::Other(n) => usize::from(*n).min(7),
                    };
                    i.buttons[b] = state.is_pressed();
                }
                WindowEvent::MouseWheel { delta, .. } => i.wheel += menu::wheel_notches(*delta),
                WindowEvent::KeyboardInput { event, .. } => {
                    i.key_events.extend(menu::key_events(event));
                    if let PhysicalKey::Code(c) = event.physical_key {
                        let k = zomboid_engine::org::lwjglx::input::key_codes::to_lwjgl_key(
                            menu::glfw_key(c),
                        );
                        if k > 0 {
                            if event.state.is_pressed() {
                                i.keys.insert(k as usize);
                            } else {
                                i.keys.remove(&(k as usize));
                            }
                        }
                    }
                }
                WindowEvent::Focused(gained) => {
                    i.focus.push(*gained);
                    if !gained {
                        i.buttons = [false; 8];
                        i.keys.clear();
                    }
                }
                _ => {}
            }
            let key = matches!(ev, WindowEvent::KeyboardInput { .. });
            i.menu_open || i.typing && key
        })
        .unwrap_or(false);
        if menu_open
            && matches!(
                ev,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::CursorMoved { .. }
            )
        {
            // the key and button releases that follow go to the menu: nothing stays held in the world
            self.keys.clear();
            l.world_attack.clear();
            l.world_aim_button = false;
            l.world_right_down = None;
            return;
        }
        match ev {
            WindowEvent::CloseRequested => {
                if self.native_export.is_some()
                    && (l
                        .lua_inventory
                        .as_ref()
                        .is_some_and(|ui| ui.timed_action_active() || ui.code_dialog_open())
                        || self
                            .real_player
                            .as_ref()
                            .is_some_and(|p| p.window_action_busy()))
                {
                    log::warn!("finish pending physical/inventory action before closing with native export");
                    return;
                }
                if let Some(destination) = self.native_export.clone() {
                    let result = self
                        .real_player
                        .as_mut()
                        .ok_or("native export requires controlled player".to_string())
                        .and_then(|p| {
                            p.prepare_native_export(
                                &self.scene,
                                self.world.clock.as_ref(),
                                destination,
                                self.native_export_full,
                            )
                        })
                        .and_then(|request| match &mut self.async_stream {
                            Some(worker) => worker.export_native_interactions(request),
                            None => self.scene.export_native_interactions(request),
                        });
                    match result {
                        Ok(n) => {
                            println!("native interaction export completed: {n} chunks");
                            self.native_export = None;
                        }
                        Err(e) => {
                            log::error!(
                                "native interaction export rejected: {e}; session retained"
                            );
                            l.window
                                .set_title(&format!("Deadoxide: save export rejected: {e}"));
                            return;
                        }
                    }
                }
                if let Err(e) = self.persist_new_game() {
                    log::error!("new-game save rejected: {e}");
                    return;
                }
                self.persist_continued_game();
                if let Some(Err(e)) = self
                    .real_player
                    .as_mut()
                    .map(DesktopPlayer::save_population)
                {
                    log::error!("the zombies were not saved: {e}");
                }
                // Core.quit: the menu's flow takes the window back instead of leaving the loop
                if !TO_MENU.take() {
                    el.exit();
                    return;
                }
                // IngameState.exit's ScreenFader ends on black, which stays while the menu's Lua boots
                let Some(l) = &self.live else { return };
                use wgpu::CurrentSurfaceTexture as T;
                if let T::Success(f) | T::Suboptimal(f) = l.surface.get_current_texture() {
                    let view = f.texture.create_view(&Default::default());
                    let mut enc = l.gfx.device.create_command_encoder(&Default::default());
                    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("to menu: black"),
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
                    l.gfx.queue.submit([enc.finish()]);
                    l.gfx.queue.present(f);
                }
            }
            WindowEvent::Focused(true) => self.hitches.focus(true),
            WindowEvent::Focused(false) => {
                self.hitches.focus(false);
                self.keys.clear();
                self.drag = None;
                if let Some(p) = &mut self.real_player {
                    p.clear_context_key();
                }
                l.world_aim_button = false;
                l.world_attack.clear();
                l.world_right_down = None;
                if let Some(ui) = &mut l.lua_inventory {
                    let _ = ui.close_window_menu();
                }
                l.modifiers = winit::keyboard::ModifiersState::empty();
                if let Some(ui) = &l.lua_inventory {
                    ui.set_modifiers(false, false, false);
                    ui.set_select_all_key(false);
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                l.modifiers = modifiers.state();
                if let Some(ui) = &l.lua_inventory {
                    ui.set_modifiers(
                        l.modifiers.shift_key(),
                        l.modifiers.control_key(),
                        l.modifiers.alt_key(),
                    );
                }
            }
            WindowEvent::Resized(s) if s.width > 0 && s.height > 0 => {
                l.config.width = s.width;
                l.config.height = s.height;
                l.surface.configure(&l.gfx.device, &l.config);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(k) = event.physical_key {
                    // no key binding of the original's
                    if k == KeyCode::F8 && event.state == ElementState::Pressed && !event.repeat {
                        let shown = self.hitches.toggle_panel();
                        let map = l.gfx.cutaway.light_map();
                        if let (true, Some(p), Some(map)) = (shown, &self.real_player, map) {
                            self.hitches.tell(sight_report(&self.scene, p, &map));
                        }
                    }
                    if k == KeyCode::KeyA {
                        if let Some(ui) = &l.lua_inventory {
                            ui.set_select_all_key(event.state == ElementState::Pressed);
                        }
                    }
                    if event.state == ElementState::Pressed {
                        if let Some(ui) = &mut l.lua_inventory {
                            if ui.code_dialog_open() {
                                let digit = match k {
                                    KeyCode::Digit0 | KeyCode::Numpad0 => Some(0),
                                    KeyCode::Digit1 | KeyCode::Numpad1 => Some(1),
                                    KeyCode::Digit2 | KeyCode::Numpad2 => Some(2),
                                    KeyCode::Digit3 | KeyCode::Numpad3 => Some(3),
                                    KeyCode::Digit4 | KeyCode::Numpad4 => Some(4),
                                    KeyCode::Digit5 | KeyCode::Numpad5 => Some(5),
                                    KeyCode::Digit6 | KeyCode::Numpad6 => Some(6),
                                    KeyCode::Digit7 | KeyCode::Numpad7 => Some(7),
                                    KeyCode::Digit8 | KeyCode::Numpad8 => Some(8),
                                    KeyCode::Digit9 | KeyCode::Numpad9 => Some(9),
                                    _ => None,
                                };
                                if let Some(digit) = digit {
                                    if let Err(e) = ui.code_digit(digit) {
                                        log::error!("code entry: {e}");
                                    }
                                    return;
                                }
                            }
                        }
                        if l.lua_inventory
                            .as_ref()
                            .is_some_and(|ui| ui.window_menu_open())
                        {
                            if k == KeyCode::Escape {
                                if let Some(ui) = &mut l.lua_inventory {
                                    let _ = ui.close_window_menu();
                                }
                                return;
                            }
                            // Movement closes a world menu before normal keyboard handling.
                            if let Some(ui) = &mut l.lua_inventory {
                                let _ = ui.close_window_menu();
                            }
                        }
                        // the upstream HUD's own keys, only without the game's real HUD (the menu session's)
                        if !event.repeat && self.session_ui.is_none() {
                            if let Some(hud) = &mut l.live_hud {
                                if k == KeyCode::KeyH {
                                    hud.state.show_health = !hud.state.show_health;
                                    return;
                                }
                                if k == KeyCode::KeyM {
                                    hud.state.show_minimap = !hud.state.show_minimap;
                                    let pos =
                                        self.real_player.as_ref().map_or((0.0, 0.0, 0), |p| {
                                            let m = &p.controller.player.base.moving;
                                            (m.x, m.y, m.z.floor() as i32)
                                        });
                                    hud.on_map_toggle(pos, hud.state.show_minimap);
                                    return;
                                }
                                if k == KeyCode::F5 {
                                    hud.state.toast_message = Some("Game Saved".into());
                                    let pos =
                                        self.real_player.as_ref().map_or((0.0, 0.0, 0), |p| {
                                            let m = &p.controller.player.base.moving;
                                            (m.x, m.y, m.z.floor() as i32)
                                        });
                                    hud.dispatch_sound(pos, "UI/Click", pos, 0.8);
                                    return;
                                }
                            }
                        }
                        if let Some(p) = self.real_player.as_mut() {
                            if k == KeyCode::KeyB && !event.repeat && !p.window_action_busy() {
                                match p.perform_craft_recipe(
                                    &self.scene,
                                    self.world.clock.as_ref(),
                                    None,
                                ) {
                                    Ok(Some((name, consumed, created))) => {
                                        log::info!(
                                            "B42 craft: {name} ({consumed:?} -> {created:?})"
                                        );
                                        if let Some(hud) = &mut l.live_hud {
                                            let bp = &p.controller.player.base.moving;
                                            hud.on_craft_complete((
                                                bp.x,
                                                bp.y,
                                                bp.z.floor() as i32,
                                            ));
                                        }
                                        if let Some(ui) = &mut l.lua_inventory {
                                            if let Ok(snap) = p.inventory_snapshot(
                                                &self.scene,
                                                self.world.clock.as_ref(),
                                            ) {
                                                let _ = ui.refresh(snap);
                                            }
                                        }
                                    }
                                    Ok(None) => log::info!("B42 craft: no recipe available"),
                                    Err(e) => log::warn!("B42 craft: {e}"),
                                }
                                return;
                            }
                            if k == KeyCode::KeyI && !event.repeat && self.session_ui.is_none() {
                                if p.window_action_busy() {
                                    return;
                                }
                                if l.inventory_panel.is_some() || l.lua_ui_renderer.is_some() {
                                    p.inventory_ui.open = !p.inventory_ui.open;
                                    l.world_attack.clear();
                                    l.world_aim_button = false;
                                    l.world_right_down = None;
                                    if let Some(ui) = &mut l.lua_inventory {
                                        if let Err(e) =
                                            ui.set_inventory_visible(p.inventory_ui.open)
                                        {
                                            log::error!("inventory visibility: {e}");
                                        }
                                    }
                                    if self.diagnostic_inventory {
                                        self.keys.clear();
                                    }
                                    self.drag = None;
                                    if p.inventory_ui.open {
                                        let result = (|| -> Result<(), String> {
                                            p.refresh_inventory(
                                                &self.scene,
                                                self.world.clock.as_ref(),
                                            )?;
                                            if !self.diagnostic_inventory {
                                                let snapshot = p.inventory_snapshot(
                                                    &self.scene,
                                                    self.world.clock.as_ref(),
                                                )?;
                                                if let Some(ui) = &mut l.lua_inventory {
                                                    ui.refresh(snapshot)?;
                                                } else {
                                                    l.lua_inventory = Some(
                                                        lua_inventory::LuaInventoryStart::new(
                                                            &self.root,
                                                            (l.config.width, l.config.height),
                                                            self.scene
                                                                .state
                                                                .as_ref()
                                                                .map(|s| s.world.scripts.clone()),
                                                        )
                                                        .and_then(|vm| vm.finish(snapshot))?,
                                                    );
                                                }
                                                if let Some(ui) = &l.lua_inventory {
                                                    ui.set_modifiers(
                                                        l.modifiers.shift_key(),
                                                        l.modifiers.control_key(),
                                                        l.modifiers.alt_key(),
                                                    );
                                                }
                                            }
                                            Ok(())
                                        })();
                                        if let Err(e) = result {
                                            log::error!("inventory initialization: {e}");
                                            p.inventory_ui.status = e.clone();
                                            if !self.diagnostic_inventory {
                                                p.inventory_ui.open = false;
                                                l.window.set_title(&format!(
                                                    "zomboid-rs | Lua inventory error: {e}"
                                                ));
                                            }
                                        }
                                    }
                                }
                                return;
                            }
                            if p.inventory_ui.open {
                                if !self.diagnostic_inventory {
                                    let navigation = match k {
                                        KeyCode::ArrowUp => Some((None, -1)),
                                        KeyCode::ArrowDown => Some((None, 1)),
                                        KeyCode::ArrowLeft => Some((Some(false), 0)),
                                        KeyCode::ArrowRight => Some((Some(true), 0)),
                                        _ => None,
                                    };
                                    if let (Some((side, delta)), Some(ui)) =
                                        (navigation, &mut l.lua_inventory)
                                    {
                                        if let Err(error) = ui.navigate(side, delta) {
                                            log::error!("inventory navigation: {error}");
                                        }
                                        return;
                                    }
                                    if k == KeyCode::Escape {
                                        p.inventory_ui.open = false;
                                        if let Some(ui) = &mut l.lua_inventory {
                                            let _ = ui.set_inventory_visible(false);
                                        }
                                        return;
                                    }
                                    if !event.repeat && matches!(k, KeyCode::Enter | KeyCode::KeyT)
                                    {
                                        if let Some(ui) = &mut l.lua_inventory {
                                            if let Err(e) = ui.transfer_selected(
                                                k == KeyCode::KeyT,
                                                p,
                                                &self.scene,
                                                self.world.clock.as_ref(),
                                            ) {
                                                log::error!("Lua selected transfer: {e}");
                                            }
                                        }
                                        return;
                                    }
                                    // Ctrl+A belongs to inventory selection, not movement.
                                    if k == KeyCode::KeyA && l.modifiers.control_key() {
                                        return;
                                    }
                                } else {
                                    match k {
                                        KeyCode::Escape => p.inventory_ui.open = false,
                                        KeyCode::ArrowLeft => p.select_inventory_column(false),
                                        KeyCode::ArrowRight => p.select_inventory_column(true),
                                        KeyCode::ArrowUp => {
                                            p.inventory_ui.move_selection(-1, &p.controller.player)
                                        }
                                        KeyCode::ArrowDown => {
                                            p.inventory_ui.move_selection(1, &p.controller.player)
                                        }
                                        KeyCode::Tab if !event.repeat => {
                                            p.inventory_ui.cycle_container(1);
                                        }
                                        KeyCode::Enter if !event.repeat => {
                                            match p.transfer_inventory(&self.scene, self.world.clock.as_ref()) {
                                                Ok(zomboid_engine::zombie::characters::player_inventory::TransferOutcome::Moved) => {
                                                    if let Some(hud) = l.live_hud.as_mut() {
                                                        let pos = p.position();
                                                        hud.on_item_transfer((pos.x, pos.y, pos.z.floor() as i32));
                                                    }
                                                }
                                                Ok(_) => {}
                                                Err(e) => {
                                                    p.inventory_ui.status = e;
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                    return;
                                }
                            }
                        }
                        if k == KeyCode::Escape {
                            if let Some(p) = self.real_player.as_mut() {
                                if p.controller.window_action_pending_or_active() {
                                    p.controller.cancel_window_action();
                                    return;
                                }
                            }
                        }
                        if !event.repeat && matches!(k, KeyCode::KeyR | KeyCode::KeyX) {
                            if let Some(p) = self.real_player.as_mut() {
                                if p.firearm_key(k == KeyCode::KeyX) {
                                    return;
                                }
                            }
                        }
                        self.keys.insert(k);
                        let top = self.scene.level_ranges.len() - 2;
                        match k {
                            // a game started from the menu: ESC is the session's (MainScreen's ToggleEscapeMenu)
                            KeyCode::Escape if self.session_ui.is_some() => {}
                            KeyCode::Escape => {
                                if let Err(e) = self.persist_new_game() {
                                    log::error!("new-game save rejected: {e}");
                                    return;
                                }
                                el.exit();
                            }
                            KeyCode::PageUp => {
                                self.cam.max_level = (self.cam.max_level + 1).min(top)
                            }
                            KeyCode::KeyE if !event.repeat && self.real_player.is_none() => {
                                let p = self.world.player;
                                if let Some(worker) = &self.async_stream {
                                    if let Err(e) = worker.toggle_door(p.x, p.y, p.z) {
                                        log::error!("async door request: {e}");
                                    }
                                } else if self.scene.toggle_door_near(p.x, p.y, p.z) {
                                    if let Some(g) = self.live.as_mut().map(|l| &mut l.gfx) {
                                        g.set_instances(&self.scene);
                                    }
                                }
                            }
                            KeyCode::PageDown => {
                                self.cam.max_level = self.cam.max_level.saturating_sub(1)
                            }
                            _ => {}
                        }
                    } else {
                        self.keys.remove(&k);
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if l.lua_inventory
                    .as_ref()
                    .is_some_and(|ui| ui.code_dialog_open())
                {
                    return;
                }
                let y = menu::wheel_notches(delta);
                if let (Some(p), Some(ui)) = (&mut self.real_player, &mut l.lua_inventory) {
                    if p.inventory_ui.open && !self.diagnostic_inventory {
                        if let Err(e) = ui.mouse(
                            LuaMouseEvent::Wheel {
                                x: l.cursor[0],
                                y: l.cursor[1],
                                delta: y,
                            },
                            p,
                            &self.scene,
                            self.world.clock.as_ref(),
                        ) {
                            log::error!("Lua UI wheel: {e}");
                        }
                        return;
                    }
                }
                // UIManager.update: a notch down is the next farther level (the session's UI asks for it itself, when
                // no element takes the wheel)
                if y != 0.0 && self.session_ui.is_none() {
                    self.zoom.do_zoom_scroll(if y < 0.0 { 1 } else { -1 });
                }
            }
            WindowEvent::MouseInput { button, state, .. } => {
                if button == MouseButton::Left && state == ElementState::Released {
                    l.world_attack.release();
                }
                if button == MouseButton::Right {
                    l.world_aim_button = false;
                }
                if state == ElementState::Pressed
                    && matches!(button, MouseButton::Left | MouseButton::Right)
                {
                    if let Some(hud) = l.live_hud.as_mut().filter(|_| self.session_ui.is_none()) {
                        let size = (l.config.width, l.config.height);
                        let snap = hud.snapshot_from_desktop(
                            self.real_player.as_ref(),
                            self.world.clock.as_ref(),
                            l.sky.climate.as_ref(),
                        );
                        let delegate_lua = self.real_player.is_some() && !self.diagnostic_inventory;
                        let action = hud.handle_click(
                            size,
                            &snap,
                            l.cursor[0] as f32,
                            l.cursor[1] as f32,
                            button == MouseButton::Right,
                            delegate_lua,
                        );
                        if action == zomboid_ui::input::UiHitAction::ToggleMap {
                            let pos = self.real_player.as_ref().map_or((0.0, 0.0, 0), |p| {
                                let m = &p.controller.player.base.moving;
                                (m.x, m.y, m.z.floor() as i32)
                            });
                            hud.on_map_toggle(pos, hud.state.show_minimap);
                            return;
                        }
                        if action == zomboid_ui::input::UiHitAction::CraftSelected {
                            if let Some(p) = self.real_player.as_mut() {
                                if let Ok(Some((name, consumed, created))) = p.perform_craft_recipe(
                                    &self.scene,
                                    self.world.clock.as_ref(),
                                    None,
                                ) {
                                    log::info!(
                                        "B42 craft (UI): {name} ({consumed:?} -> {created:?})"
                                    );
                                    let bp = &p.controller.player.base.moving;
                                    hud.on_craft_complete((bp.x, bp.y, bp.z.floor() as i32));
                                    hud.populate_crafting(&self.scene, Some(p));
                                    if let Some(ui) = &mut l.lua_inventory {
                                        if let Ok(inv_snap) = p.inventory_snapshot(
                                            &self.scene,
                                            self.world.clock.as_ref(),
                                        ) {
                                            let _ = ui.refresh(inv_snap);
                                        }
                                    }
                                }
                            }
                            return;
                        }
                        if delegate_lua && action == zomboid_ui::input::UiHitAction::ToggleInventory
                        {
                            if let Some(p) = self.real_player.as_mut() {
                                p.inventory_ui.open = !p.inventory_ui.open;
                                if let Some(ui) = &mut l.lua_inventory {
                                    let _ = ui.set_inventory_visible(p.inventory_ui.open);
                                }
                                if p.inventory_ui.open {
                                    let _ =
                                        p.refresh_inventory(&self.scene, self.world.clock.as_ref());
                                    if let Ok(snapshot) =
                                        p.inventory_snapshot(&self.scene, self.world.clock.as_ref())
                                    {
                                        if let Some(ui) = &mut l.lua_inventory {
                                            let _ = ui.refresh(snapshot);
                                        } else if let Ok(ui) =
                                            lua_inventory::LuaInventoryStart::new(
                                                &self.root,
                                                size,
                                                self.scene
                                                    .state
                                                    .as_ref()
                                                    .map(|s| s.world.scripts.clone()),
                                            )
                                            .and_then(|vm| vm.finish(snapshot))
                                        {
                                            l.lua_inventory = Some(ui);
                                        }
                                    }
                                }
                            }
                            return;
                        }
                        if action != zomboid_ui::input::UiHitAction::None {
                            return;
                        }
                    }
                }
                if let (Some(p), Some(ui)) = (&mut self.real_player, &mut l.lua_inventory) {
                    if ui.window_menu_open() {
                        let pos = p.position();
                        if let Err(e) = ui.update_code_position([pos.x, pos.y, pos.z]) {
                            log::error!("code dialog position: {e}");
                            return;
                        }
                        if !ui.window_menu_open() {
                            return;
                        }
                        let b = match button {
                            MouseButton::Left => 0,
                            MouseButton::Right => 1,
                            _ => return,
                        };
                        let [x, y] = l.cursor;
                        let event = if state == ElementState::Pressed {
                            LuaMouseEvent::Down { x, y, button: b }
                        } else {
                            LuaMouseEvent::Up { x, y, button: b }
                        };
                        match ui.window_menu_mouse(event) {
                            Ok(Some(lua_inventory::WorldMenuSelection::Window(target, action))) => {
                                match p.request_window_menu_action(&self.scene, target, action) {
                                    Ok(Some(mutation)) => {
                                        let result = if let Some(worker) = &self.async_stream {
                                            worker
                                                .mutate_window(target, mutation)
                                                .map(|()| p.await_window_mutation(target, mutation))
                                        } else {
                                            self.scene
                                                .mutate_window(target, mutation)
                                                .map(|()| l.gfx.set_instances(&self.scene))
                                        };
                                        if let Err(e) = result {
                                            log::error!("window context mutation: {e}");
                                        }
                                    }
                                    Ok(None) => {}
                                    Err(e) => {
                                        log::error!("window context request: {e}");
                                    }
                                }
                            }
                            Ok(Some(lua_inventory::WorldMenuSelection::Door(target))) => {
                                if let Some(hud) = &mut l.live_hud {
                                    let pos = p.position();
                                    hud.on_door_toggle((pos.x, pos.y, pos.z.floor() as i32));
                                }
                                if let Err(e) = p.request_context_door(&self.scene, target) {
                                    door_feedback(&l.window, target, Err(e));
                                }
                            }
                            Ok(Some(lua_inventory::WorldMenuSelection::DoorMetal(
                                target,
                                action,
                            ))) => {
                                if let Err(e) = p.request_door_metal(&self.scene, target, action) {
                                    log::error!("door metal request: {e}");
                                }
                            }
                            Ok(Some(lua_inventory::WorldMenuSelection::Lock(target, action))) => {
                                if let Err(e) = p.request_context_lock(&self.scene, target, action)
                                {
                                    log::error!("padlock action: {e}");
                                }
                            }
                            Ok(Some(lua_inventory::WorldMenuSelection::Code(target, item))) => {
                                if let Err(e) = p.request_context_code(&self.scene, target, item) {
                                    log::error!("code approach: {e}");
                                }
                            }
                            Ok(Some(lua_inventory::WorldMenuSelection::FloorGlass(target))) => {
                                if let Err(e) = p.request_floor_glass_pickup(&self.scene, target) {
                                    log::error!("floor glass pickup: {e}");
                                }
                            }
                            Ok(None) => {}
                            Err(e) => {
                                log::error!("window menu: {e}");
                                let _ = ui.close_window_menu();
                            }
                        }
                        return;
                    }
                }
                if let (Some(p), Some(ui)) = (&mut self.real_player, &mut l.lua_inventory) {
                    if p.inventory_ui.open && !self.diagnostic_inventory {
                        let button = match button {
                            MouseButton::Left => 0,
                            MouseButton::Right => 1,
                            _ => return,
                        };
                        let [x, y] = l.cursor;
                        let event = if state == ElementState::Pressed {
                            LuaMouseEvent::Down { x, y, button }
                        } else {
                            LuaMouseEvent::Up { x, y, button }
                        };
                        match ui.mouse(event, p, &self.scene, self.world.clock.as_ref()) {
                            Ok(consumed) => {
                                if button == 1 && state == ElementState::Pressed {
                                    l.world_aim_button =
                                        !consumed && !ui.mouse_over_inventory(l.cursor);
                                }
                            }
                            Err(e) => log::error!("Lua UI button: {e}"),
                        }
                        return;
                    }
                }
                if button == MouseButton::Right {
                    l.world_aim_button = state == ElementState::Pressed;
                    if state == ElementState::Pressed {
                        l.world_right_down = Some((std::time::Instant::now(), l.cursor));
                    } else if let Some((pressed, origin)) = l.world_right_down.take() {
                        // Distinguish a short world context click from held RMB aim.
                        let moved = (l.cursor[0] - origin[0]).hypot(l.cursor[1] - origin[1]);
                        // the session's own scripts answer the click (ISObjectClickHandler)
                        if self.session_ui.is_none()
                            && pressed.elapsed().as_secs_f32() < 0.25
                            && moved <= 6.0
                        {
                            if let (Some(p), Some(ui)) = (&self.real_player, &mut l.lua_inventory) {
                                // PlayerCamera.XToIso adds the truncated getOffX/getOffY: the picture as drawn
                                let drawn =
                                    self.cam.player_camera((l.config.width, l.config.height));
                                let world_pixel = [
                                    drawn.center[0]
                                        + (l.cursor[0] as f32 - l.config.width as f32 * 0.5)
                                            / drawn.zoom,
                                    drawn.center[1]
                                        + (l.cursor[1] as f32 - l.config.height as f32 * 0.5)
                                            / drawn.zoom,
                                ];
                                match (
                                    p.pick_adjacent_window(&self.scene, world_pixel),
                                    p.pick_adjacent_floor_glass(&self.scene, world_pixel),
                                    p.pick_adjacent_door(&self.scene, world_pixel),
                                    p.pick_lock_target(&self.scene, world_pixel),
                                ) {
                                    (Some(target), None, None, None) => {
                                        if let Err(e) = ui.open_window_menu(
                                            p,
                                            &self.scene,
                                            target,
                                            l.cursor[0],
                                            l.cursor[1],
                                        ) {
                                            log::error!("window menu: {e}");
                                        }
                                    }
                                    (None, Some(target), None, None) => {
                                        if let Err(e) = ui.open_floor_glass_menu(
                                            p,
                                            &self.scene,
                                            target,
                                            l.cursor[0],
                                            l.cursor[1],
                                        ) {
                                            log::error!("floor glass menu: {e}");
                                        }
                                    }
                                    (None, None, Some(target), None) => {
                                        if let Err(e) = ui.open_door_menu(
                                            p,
                                            &self.scene,
                                            target,
                                            l.cursor[0],
                                            l.cursor[1],
                                        ) {
                                            log::error!("door menu: {e}");
                                        }
                                    }
                                    (None, None, None, Some(target)) => {
                                        if let Err(e) =
                                            ui.open_lock_menu(p, target, l.cursor[0], l.cursor[1])
                                        {
                                            log::error!("lock menu: {e}");
                                        }
                                    }
                                    (None, None, None, None) => {
                                        match (
                                            p.pick_context_door(&self.scene, world_pixel),
                                            p.pick_context_lock(&self.scene, world_pixel),
                                        ) {
                                            (Some(t), None) => {
                                                if let Err(e) = ui.open_door_menu(
                                                    p,
                                                    &self.scene,
                                                    t,
                                                    l.cursor[0],
                                                    l.cursor[1],
                                                ) {
                                                    log::error!("context door menu: {e}");
                                                }
                                            }
                                            (None, Some(t)) => {
                                                if let Err(e) = ui.open_lock_menu(
                                                    p,
                                                    t,
                                                    l.cursor[0],
                                                    l.cursor[1],
                                                ) {
                                                    log::error!("context lock menu: {e}");
                                                }
                                            }
                                            (None, None) => {
                                                if let Some(t) = p.pick_context_metal_door(
                                                    &self.scene,
                                                    world_pixel,
                                                ) {
                                                    if let Err(e) = ui.open_context_metal_door_menu(
                                                        p,
                                                        &self.scene,
                                                        t,
                                                        l.cursor[0],
                                                        l.cursor[1],
                                                    ) {
                                                        log::error!("context metal menu: {e}");
                                                    }
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    return;
                }
                if button != MouseButton::Left {
                    return;
                }
                if state == ElementState::Pressed {
                    let aimed = self.input.aiming;
                    l.world_attack.press(aimed);
                    if aimed {
                        self.drag = None;
                        l.world_right_down = None;
                        return;
                    }
                }
                self.drag = if state == ElementState::Pressed {
                    Some((f64::NAN, 0.0))
                } else {
                    None
                };
            }
            WindowEvent::CursorMoved { position, .. } => {
                l.cursor = [position.x, position.y];
                if let Some(ui) = &mut l.lua_inventory {
                    if ui.window_menu_open() {
                        if let Err(e) = ui.window_menu_mouse(LuaMouseEvent::Move {
                            x: position.x,
                            y: position.y,
                        }) {
                            log::error!("window menu mouse: {e}");
                        }
                        return;
                    }
                }
                if let (Some(p), Some(ui)) = (&mut self.real_player, &mut l.lua_inventory) {
                    if p.inventory_ui.open && !self.diagnostic_inventory {
                        if let Err(e) = ui.mouse(
                            LuaMouseEvent::Move {
                                x: position.x,
                                y: position.y,
                            },
                            p,
                            &self.scene,
                            self.world.clock.as_ref(),
                        ) {
                            log::error!("Lua UI move: {e}");
                        }
                        return;
                    }
                }
                if let Some(d) = &mut self.drag {
                    if !d.0.is_nan() {
                        self.cam.center[0] -= (position.x - d.0) as f32 / self.cam.zoom;
                        self.cam.center[1] -= (position.y - d.1) as f32 / self.cam.zoom;
                    }
                    *d = (position.x, position.y);
                }
            }
            WindowEvent::RedrawRequested => {
                let now = std::time::Instant::now();
                let time_scale = session_ui::time_scale()
                    .unwrap_or_else(|| l.live_hud.as_ref().map_or(1.0, |h| h.sim_time_scale()));
                // GameTime.update ran in the session's frame
                if let Some((_, t)) = session_ui::world_time() {
                    if let Some(clock) = &mut self.world.clock {
                        clock.follow(&t.game_time);
                        self.world.clock_followed = true;
                    }
                }
                let dt = (now - self.last).as_secs_f32() * time_scale;
                self.last = now;
                self.profile_frame_id += 1;
                let mut profile = frame_profile::Frame {
                    interval: f64::from(dt) * 1000.0,
                    session: frame_profile::SESSION_MS.take(),
                    ..Default::default()
                };
                // WASD = screen directions; world axes are rotated 45 degrees in the isometric view
                let (mut sx, mut sy) = (0.0f32, 0.0f32);
                for k in &self.keys {
                    match k {
                        KeyCode::KeyW | KeyCode::ArrowUp => {
                            sx -= 1.0;
                            sy -= 1.0;
                        }
                        KeyCode::KeyS | KeyCode::ArrowDown => {
                            sx += 1.0;
                            sy += 1.0;
                        }
                        KeyCode::KeyA | KeyCode::ArrowLeft => {
                            sx -= 1.0;
                            sy += 1.0;
                        }
                        KeyCode::KeyD | KeyCode::ArrowRight => {
                            sx += 1.0;
                            sy -= 1.0;
                        }
                        _ => {}
                    }
                }
                // Fixed-step simulation (30 Hz); the renderer samples the
                // completed poses independently without feeding them back.
                self.acc += dt.min(0.25);
                while self.acc >= 1.0 / TICK_HZ {
                    profile.ticks += 1;
                    // The local player owns animation root motion and the persistent collision state.
                    // Only explicit legacy mode retains the fixed-speed marker; World::step receives no player input.
                    let len = (sx * sx + sy * sy).sqrt();
                    if let Some(player) = self.real_player.as_mut() {
                        if !self.player_failed {
                            let population_start = std::time::Instant::now();
                            if let Err(e) = player.update_population(
                                &mut self.scene,
                                &mut self.world.zombies,
                                self.world.clock.as_ref(),
                            ) {
                                log::error!(
                                    "native zombie population failed, no more zombies come: {e}"
                                );
                            }
                            profile.population += frame_profile::ms(population_start);
                            let (ipc, requests) = player.take_population_ipc_timing();
                            profile.population_ipc += ipc;
                            profile.population_requests += requests;
                            if self.interpolate_visuals {
                                self.previous_visual =
                                    visual_interpolation::VisualSample::capture(player);
                            }
                            let down = |name| self.held.contains_key(name);
                            let keys = [
                                down("Forward"),
                                down("Backward"),
                                down("Left"),
                                down("Right"),
                            ];
                            let (run, sprint) = (self.input.running, self.input.sprinting);
                            let crouch = down("Crouch");
                            if down("CancelAction") {
                                player.controller.cancel_emote();
                            }
                            // CharacterInputKeyBinding.Aim.isKeyDownInWorld.
                            // Keep the original inventory hit test authoritative.
                            let aim_blocked = l
                                .lua_inventory
                                .as_ref()
                                .is_some_and(|ui| ui.window_menu_open())
                                || (player.inventory_ui.open
                                    && (self.diagnostic_inventory
                                        || l.lua_inventory
                                            .as_ref()
                                            .is_some_and(|ui| ui.mouse_over_inventory(l.cursor))));
                            let aim = (!aim_blocked && self.input.aiming).then(|| {
                                desktop_aim_vector(
                                    self.cam,
                                    (l.config.width, l.config.height),
                                    l.cursor,
                                    player.position(),
                                )
                            });
                            // BallisticsController.update uses the reticle's
                            // ground-plane coordinates, independently of the
                            // existing chest-height normalized movement aim.
                            player.set_firearm_reticle(aim.map(|_| {
                                let zoom = 1.0 / self.cam.zoom;
                                let px = ((l.cursor[0] as i32) as f32 * zoom) as i32 as f32
                                    + (self.cam.center[0] - l.config.width as f32 * 0.5 * zoom)
                                        as i32 as f32;
                                let py = ((l.cursor[1] as i32) as f32 * zoom) as i32 as f32
                                    + (self.cam.center[1] - l.config.height as f32 * 0.5 * zoom)
                                        as i32 as f32;
                                [(px + 2.0 * py) / 128.0, (px - 2.0 * py) / -128.0, 0.0]
                            }));
                            let melee = !aim_blocked
                                && !player.inventory_ui.open
                                && !l
                                    .lua_inventory
                                    .as_ref()
                                    .is_some_and(|ui| ui.timed_action_active())
                                && self.held.contains_key("Melee");
                            if let Some((target, action)) = player.tick_lock_action(
                                self.world.clock.as_ref(),
                                keys.iter().any(|v| *v) || run || sprint || aim.is_some() || melee,
                            ) {
                                let sync = self.async_stream.is_none();
                                match player.complete_lock_action(
                                    &mut self.scene,
                                    self.world.clock.as_ref(),
                                    self.async_stream.as_mut(),
                                    target,
                                    action,
                                ) {
                                    Ok(()) => {
                                        if sync {
                                            l.gfx.set_instances(&self.scene);
                                        }
                                        if let Some(ui) = &mut l.lua_inventory {
                                            let _ = ui.sync_world(
                                                player,
                                                &self.scene,
                                                self.world.clock.as_ref(),
                                                true,
                                            );
                                        }
                                        l.window.set_title("Deadoxide | Padlock action completed");
                                    }
                                    Err(e) => log::error!("padlock action rejected: {e}"),
                                }
                            }
                            let context_allowed = !player.inventory_ui.open
                                && player.vehicle.is_none()
                                && !l
                                    .lua_inventory
                                    .as_ref()
                                    .is_some_and(|ui| ui.window_menu_open())
                                && aim.is_none()
                                && !melee
                                && !l
                                    .lua_inventory
                                    .as_ref()
                                    .is_some_and(|ui| ui.timed_action_active());
                            let context_allowed = !player
                                .corpse_key(&self.scene, self.held.contains_key("Interact"))
                                && context_allowed;
                            if run && !keys.iter().any(|v| *v) {
                                match player.update_curtain_context_key(
                                    &self.scene,
                                    self.held.contains_key("Interact"),
                                    context_allowed,
                                ) {
                                    Ok(Some(t)) => {
                                        let mutation = WindowMutation::ToggleCurtain;
                                        let result = if let Some(worker) = &self.async_stream {
                                            worker
                                                .mutate_window(t, mutation)
                                                .map(|()| player.await_window_mutation(t, mutation))
                                        } else {
                                            self.scene
                                                .mutate_window(t, mutation)
                                                .map(|()| l.gfx.set_instances(&self.scene))
                                        };
                                        if let Err(e) = result {
                                            log::error!("curtain context: {e}");
                                        }
                                    }
                                    Ok(None) => {}
                                    Err(e) => log::error!("curtain context: {e}"),
                                }
                            } else {
                                match player.update_context_key_target(
                                    &self.scene,
                                    self.held.contains_key("Interact"),
                                    context_allowed,
                                ) {
                                    Ok(Some(target)) => {
                                        if let Some(worker) = &self.async_stream {
                                            match worker.toggle_door_target(target) {
                                                Ok(()) => player.await_door_mutation(target),
                                                Err(e) => door_feedback(&l.window, target, Err(e)),
                                            }
                                        } else {
                                            let result = self.scene.toggle_door(target);
                                            if matches!(result, Ok(true)) {
                                                l.gfx.set_instances(&self.scene);
                                                session_ui::push_door(&self.scene, target);
                                            }
                                            desktop_player::player_sound::door(
                                                &self.scene,
                                                target,
                                                &result,
                                            );
                                            door_feedback(&l.window, target, result);
                                        }
                                    }
                                    Ok(None) => {}
                                    Err(e) => {
                                        // the same one each frame while the player stands there
                                        if self.context_error.as_ref() != Some(&e) {
                                            log::error!("player context: {e}");
                                            self.context_error = Some(e);
                                        }
                                    }
                                }
                            }
                            if let Some(message) = player.take_context_feedback() {
                                log::info!("{message}");
                                l.window.set_title(&format!("zomboid-rs | {message}"));
                            }
                            {
                                let cancel = keys.iter().any(|v| *v)
                                    || run
                                    || sprint
                                    || crouch
                                    || aim.is_some()
                                    || melee;
                                match player.advance_context_door(
                                    &mut self.scene,
                                    self.world.clock.as_ref(),
                                    self.async_stream.as_mut(),
                                    l.lua_inventory.as_mut(),
                                    cancel,
                                ) {
                                    Ok(true) => l.gfx.set_instances(&self.scene),
                                    Ok(false) => {}
                                    Err(e) => log::info!("context door/lock stopped: {e}"),
                                }
                                if let Some(ui) = &mut l.lua_inventory {
                                    match player.advance_door_metal(
                                        &mut self.scene,
                                        self.world.clock.as_ref(),
                                        self.async_stream.as_mut(),
                                        ui,
                                        cancel,
                                    ) {
                                        Ok(true) => l.gfx.set_instances(&self.scene),
                                        Ok(false) => {}
                                        Err(e) => log::info!("context welding stopped: {e}"),
                                    }
                                }
                            }
                            self.world.prepare_zombie_steps();
                            let worker = &mut self.async_stream;
                            player.controller.set_inventory_action(
                                l.lua_inventory
                                    .as_ref()
                                    .and_then(|ui| ui.equipment_animation()),
                            );
                            let was_attacking = player.controller.melee_active()
                                || player.controller.shove_active()
                                || player.controller.stomp_active();
                            let attack = l.world_attack.sample(
                                aim.is_some()
                                    && !player.inventory_ui.open
                                    && !l
                                        .lua_inventory
                                        .as_ref()
                                        .is_some_and(|ui| ui.timed_action_active()),
                            );
                            player.set_sim_profiling(true);
                            let player_tick_start = std::time::Instant::now();
                            if let Err(e) = player.tick_with_combat(
                                &self.scene,
                                keys,
                                run,
                                sprint,
                                crouch,
                                aim,
                                melee,
                                attack,
                                self.world.clock.as_ref(),
                                &mut self.world.zombies,
                                |(wx, wy), pos| {
                                    if let Some(w) = worker {
                                        if let Err(e) = w.prioritize_chunk(wx, wy, pos) {
                                            log::error!("stream movement priority: {e}");
                                        }
                                    }
                                },
                            ) {
                                // Do not silently resume fixed-speed movement on an unsupported branch.
                                eprintln!("local player paused: {e}");
                                l.window
                                    .set_title(&format!("Deadoxide | player paused: {e}"));
                                self.player_failed = true;
                            }
                            profile.player_combat_ms += frame_profile::ms(player_tick_start);
                            let sim = player.sim_profile();
                            for (name, ms) in [
                                ("zombies: paths", sim.path_service_ms),
                                ("zombies: sight of the player", sim.perception_ms),
                                ("zombies: minds and animations", sim.zombie_update_ms),
                                ("zombies: contacts", sim.contacts_ms),
                                ("zombies: setup and groups", sim.combat_setup_ms),
                                ("zombies: new ones made", sim.combat_actor_admission_ms),
                                ("zombies: corpses, blood, doors", sim.combat_thump_ms),
                                ("player: preparation", sim.player_preparation_ms),
                                ("player: controller", sim.player_controller_ms),
                                ("player: collision", sim.player_collision_ms),
                                ("player: attacks", sim.player_attacks_ms),
                            ] {
                                zomboid_engine::perf::note(name, ms);
                            }
                            profile.simulation.accumulate(sim);
                            profile.path = player.path_profile();
                            if !was_attacking
                                && (player.controller.melee_active()
                                    || player.controller.shove_active()
                                    || player.controller.stomp_active())
                            {
                                l.world_attack.accepted();
                                if let Some(hud) = &mut l.live_hud {
                                    let pos = player.position();
                                    hud.on_melee_swing((pos.x, pos.y, pos.z.floor() as i32));
                                }
                            }
                            player.disarm_buildings(&mut self.scene);
                            for corpse in player.take_corpses() {
                                // the one in a container is an item as soon as the session has it
                                if corpse.deposited {
                                    session_ui::push_deposit(corpse.body.place());
                                }
                                if let Some(z) = &mut l.zombie_renderers {
                                    if corpse.deposited {
                                        z.corpses.hide(corpse.body.place());
                                    }
                                    z.launch_corpse(&corpse);
                                }
                                let result = match self.async_stream.as_ref() {
                                    Some(worker) => worker.add_corpse(corpse),
                                    None => self.scene.add_corpse_unrebuilt(&corpse),
                                };
                                if let Err(e) = result {
                                    log::error!("a zombie's corpse: {e}");
                                }
                            }
                            if !self.player_failed {
                                if let Some(batch) = player.take_zombie_thump_batch() {
                                    let result = if let Some(worker) = self.async_stream.as_mut() {
                                        worker.queue_zombie_thump_batch(batch)
                                    } else {
                                        self.scene
                                            .apply_zombie_thump_batch(&batch)
                                            .and_then(|()| player.acknowledge_zombie_thump())
                                            .map(|()| l.gfx.set_instances(&self.scene))
                                    };
                                    if let Err(e) = result {
                                        log::error!(
                                            "native zombie thump publication rejected: {e}"
                                        );
                                        l.window.set_title(&format!(
                                            "Deadoxide | zombie world paused: {e}"
                                        ));
                                        self.player_failed = true;
                                    }
                                }
                            }
                            if !self.player_failed {
                                match player.complete_door_metal_event(
                                    &mut self.scene,
                                    self.world.clock.as_ref(),
                                    self.async_stream.as_mut(),
                                ) {
                                    Ok(true) => {
                                        if self.async_stream.is_none() {
                                            l.gfx.set_instances(&self.scene);
                                        }
                                        if let Some(ui) = &mut l.lua_inventory {
                                            let _ = ui.sync_world(
                                                player,
                                                &self.scene,
                                                self.world.clock.as_ref(),
                                                true,
                                            );
                                        }
                                    }
                                    Ok(false) => {}
                                    Err(e) => {
                                        player.cancel_rejected_window_mutation();
                                        log::error!("door metal action rejected: {e}");
                                    }
                                }
                                let mutation = player.take_window_mutation().and_then(|target| {
                                    if let Some((target, mutation)) = target {
                                        if mutation == WindowMutation::MetalWorkReady {
                                            match player.complete_metal_work(
                                                &mut self.scene,
                                                self.world.clock.as_ref(),
                                                self.async_stream.as_mut(),
                                                target,
                                            ) {
                                                Ok(()) => {
                                                    if self.async_stream.is_none() {
                                                        l.gfx.set_instances(&self.scene);
                                                        window_feedback(
                                                            &l.window,
                                                            mutation,
                                                            Ok(()),
                                                        );
                                                    }
                                                    if let Some(ui) = &mut l.lua_inventory {
                                                        let _ = ui.sync_world(
                                                            player,
                                                            &self.scene,
                                                            self.world.clock.as_ref(),
                                                            true,
                                                        );
                                                    }
                                                }
                                                Err(e) => {
                                                    player.cancel_rejected_window_mutation();
                                                    log::error!(
                                                        "metal barricade action rejected: {e}"
                                                    );
                                                }
                                            }
                                        } else if let Some(worker) = &self.async_stream {
                                            match worker.mutate_window(target, mutation) {
                                                Ok(()) => {
                                                    player.await_window_mutation(target, mutation)
                                                }
                                                Err(e) => {
                                                    player.cancel_rejected_window_mutation();
                                                    window_feedback(&l.window, mutation, Err(e));
                                                }
                                            }
                                        } else {
                                            match self.scene.mutate_window(target, mutation) {
                                                Ok(()) => {
                                                    player.complete_window_materials(
                                                        &self.scene,
                                                        self.world.clock.as_ref(),
                                                    )?;
                                                    l.gfx.set_instances(&self.scene);
                                                    session_ui::push_object(
                                                        &self.scene,
                                                        target.square,
                                                        target.object_index,
                                                    );
                                                    window_feedback(&l.window, mutation, Ok(()));
                                                }
                                                Err(e) => {
                                                    player.cancel_rejected_window_mutation();
                                                    window_feedback(&l.window, mutation, Err(e));
                                                }
                                            }
                                        }
                                    }
                                    if let Some((target, item)) = player.take_floor_glass_pickup(
                                        &self.scene,
                                        self.world.clock.as_ref(),
                                    )? {
                                        if let Some(worker) = &self.async_stream {
                                            worker.pickup_floor_glass(target)?;
                                            player.await_floor_glass_pickup(target, item);
                                        } else {
                                            self.scene.pickup_floor_glass(target)?;
                                            player.complete_floor_glass_pickup(
                                                &self.scene,
                                                self.world.clock.as_ref(),
                                                item,
                                            )?;
                                            l.gfx.set_instances(&self.scene);
                                        }
                                    }
                                    Ok(())
                                });
                                if let Err(e) = mutation {
                                    log::error!("window mutation failed: {e}");
                                    self.player_failed = true;
                                }
                            }
                            let mirror = player.mirror();
                            if mirror.z != self.world.player.z {
                                let top = self.scene.level_ranges.len().saturating_sub(2);
                                self.cam.max_level =
                                    ((mirror.z - self.scene.min_level).max(0) as usize).min(top);
                            }
                            self.world.player = mirror;
                            self.height = Some(player.position().z);
                            if let Some(ui) = &mut l.lua_inventory {
                                let pos = player.position();
                                if let Err(e) = ui.update_code_position([pos.x, pos.y, pos.z]) {
                                    log::error!("code dialog position: {e}");
                                }
                                if player.inventory_ui.open || ui.timed_action_active() {
                                    let moving = keys.iter().any(|pressed| *pressed);
                                    if let Err(e) = ui.tick(
                                        player,
                                        &self.scene,
                                        self.world.clock.as_ref(),
                                        moving,
                                    ) {
                                        log::error!("Lua inventory tick: {e}");
                                    }
                                }
                            }
                        }
                    } else if len > 0.0 {
                        // Explicit legacy mode only.
                        let p = self.world.player;
                        let mut m = Mover {
                            x: p.x,
                            y: p.y,
                            z: self.height.unwrap_or(p.z as f32),
                        };
                        let d = 4.0 / TICK_HZ;
                        let (dx, dy) = (sx / len * d, sy / len * d);
                        // The original IsoMovingObject.DoCollide cannot walk into
                        // a null grid square. Keep that safety rule, but queue the
                        // absent chunk ahead of an imminent movement/collision.
                        if let Some((wx, wy)) = self.scene.stream_pending_move_chunk(&m, dx, dy) {
                            if let Some(worker) = &mut self.async_stream {
                                match worker.prioritize_chunk(wx, wy, (m.x, m.y)) {
                                    Ok(true) => log::debug!(
                                        "World Streamer collision waiting for chunk {wx},{wy} near {:.2},{:.2}",
                                        m.x, m.y),
                                    Ok(false) => {},
                                    Err(e) => log::error!("stream movement priority: {e}"),
                                }
                            }
                        }
                        self.scene.move_character(&mut m, dx, dy);
                        self.height = Some(m.z);
                        let floor = m.z.floor() as i32;
                        if floor != p.z {
                            // show the floor the player is on (level index = z - min_level)
                            let top = self.scene.level_ranges.len() - 2;
                            self.cam.max_level =
                                ((floor - self.scene.min_level).max(0) as usize).min(top);
                        }
                        self.world.player = Player {
                            x: m.x,
                            y: m.y,
                            z: floor,
                        };
                    }
                    let world_lua_start = std::time::Instant::now();
                    self.world.step(&self.scene.collision, (0.0, 0.0));
                    profile.world_lua_ms += frame_profile::ms(world_lua_start);
                    self.acc -= 1.0 / TICK_HZ;
                }
                profile.sim = frame_profile::ms(now);
                let stream_start = std::time::Instant::now();
                // IsoChunkMap.update: move the residency window when the player
                // changes chunk. The window itself already includes surrounding
                // chunks, so an extra hard-coded eight-tile lookahead is not Java's
                // pedestrian loading policy.
                if let Some(worker) = &mut self.async_stream {
                    if let Err(e) = worker.request(self.world.player.x, self.world.player.y) {
                        log::error!("stream request: {e}");
                    }
                    if self.world.clock.is_some() {
                        let clock = DesktopPlayer::inventory_clock(self.world.clock.as_ref());
                        self.scene.set_world_age(clock.get_world_age_hours() as f32);
                        if let Err(e) = worker.set_clock(&clock) {
                            log::error!("stream clock: {e}");
                        }
                    }
                    // IsoChunkMap.hotSaveFrequency: UpdateLimit(1000); a paused game does not update its chunks
                    if self.save_dir.is_some()
                        && !session_ui::input().paused
                        && self.hot_save_at.elapsed().as_millis() > 1000
                    {
                        self.hot_save_at = std::time::Instant::now();
                        if let Err(e) = worker.hot_save() {
                            log::error!("hot save: {e}");
                        }
                    }
                }
                // Java's render-context queue has a soft time budget. Keep
                // the FIFO snapshot unpublished until its CPU depth data and
                // append-only color transfers are ready. Existing geometry
                // never samples a newly staged rectangle before publication.
                let (atlas_dirty, mut instances_dirty) =
                    if let Some(worker) = &mut self.async_stream {
                        match self.stream_publication.advance(
                            worker,
                            &mut self.scene,
                            &mut l.gfx,
                            &mut profile,
                        ) {
                            Ok(dirty) => dirty,
                            Err(e) => {
                                // Never draw a partially published atlas or fall
                                // back to unbounded blocking streaming on error.
                                log::error!("stream publication failed: {e}");
                                el.exit();
                                return;
                            }
                        }
                    } else {
                        (false, false)
                    };
                for (target, result) in self.stream_publication.door_results.drain(..) {
                    if let Some(player) = self.real_player.as_mut() {
                        player.complete_door_mutation(target);
                        if let Err(e) = player.acknowledge_metal_close(&self.scene, target, &result)
                        {
                            log::error!("metal door close acknowledgement: {e}");
                            self.player_failed = true;
                        }
                    }
                    if matches!(result, Ok(true)) {
                        session_ui::push_door(&self.scene, target);
                    }
                    desktop_player::player_sound::door(&self.scene, target, &result);
                    door_feedback(&l.window, target, result);
                }
                for mutation in self.stream_publication.door_metal_results.drain(..) {
                    if let Some(player) = self.real_player.as_mut() {
                        if let Err(e) = player.acknowledge_door_metal(&self.scene, mutation) {
                            log::error!("door metal publication: {e}");
                            self.player_failed = true;
                        } else {
                            l.window
                                .set_title("Deadoxide | Metal barricade action completed");
                        }
                    }
                }
                for result in self.stream_publication.thump_results.drain(..) {
                    let result = result.and_then(|()| {
                        self.real_player
                            .as_mut()
                            .ok_or(
                                "missing native player during zombie world publication".to_owned(),
                            )?
                            .acknowledge_zombie_thump()
                    });
                    if let Err(e) = result {
                        log::error!("native zombie world publication failed: {e}");
                        l.window
                            .set_title(&format!("Deadoxide | zombie world paused: {e}"));
                        self.player_failed = true;
                    }
                }
                for (target, mutation, result) in self.stream_publication.window_results.drain(..) {
                    if let Some(player) = self.real_player.as_mut() {
                        let accepted = result.is_ok();
                        if accepted {
                            desktop_player::player_sound::window(&self.scene, target, mutation);
                            session_ui::push_object(
                                &self.scene,
                                target.square,
                                target.object_index,
                            );
                        }
                        let result = player.complete_window_mutation(
                            &self.scene,
                            self.world.clock.as_ref(),
                            target,
                            mutation,
                            result,
                        );
                        // Failure after a committed mutation indicates an
                        // invariant/material error, not a normal denial.
                        if accepted && result.is_err() {
                            self.player_failed = true;
                        }
                        window_feedback(&l.window, mutation, result);
                    }
                }
                if instances_dirty {
                    let top = self.scene.level_ranges.len().saturating_sub(2);
                    self.cam.max_level =
                        ((self.world.player.z - self.scene.min_level).max(0) as usize).min(top);
                }
                let gpu_update_ms = profile.color + profile.depth;
                if gpu_update_ms > 16.0 {
                    log::warn!("World Streamer render upload {:.1}ms (atlas_changed={}, instances_changed={})",
                        gpu_update_ms, atlas_dirty, instances_dirty);
                }
                if self.async_stream.is_none() {
                    // Explicit synchronous diagnostic mode only.
                    match self
                        .scene
                        .stream_around(self.world.player.x, self.world.player.y)
                    {
                        Ok(Some(report)) => {
                            if report.atlas_changed {
                                let t = std::time::Instant::now();
                                l.gfx.set_atlas(&self.scene);
                                profile.color += frame_profile::ms(t);
                            }
                            let t = std::time::Instant::now();
                            l.gfx.set_instances(&self.scene);
                            profile.depth += frame_profile::ms(t);
                            profile.commits += 1;
                            instances_dirty = true;
                            if report.unloaded > 0 {
                                if let Err(e) = self.scene.save_changed_chunks(false) {
                                    log::error!("{e:#}");
                                }
                            }
                        }
                        Ok(None) => {}
                        Err(e) => log::error!("synchronous stream fallback: {e}"),
                    }
                }
                profile.stream =
                    (frame_profile::ms(stream_start) - profile.color - profile.depth).max(0.0);
                // a vehicle moves its player every frame, not every tick: between two ticks the camera would fall behind it
                let driven = (self.real_player.as_ref())
                    .filter(|p| p.vehicle.is_some())
                    .map(|p| p.position());
                let smooth = self.interpolate_visuals && driven.is_none();
                let visual_sample = if smooth && !self.player_failed {
                    match (&self.previous_visual, &self.real_player) {
                        (Some(previous), Some(player)) => {
                            match previous.interpolate(player, self.acc * TICK_HZ) {
                                Ok(sample) => sample,
                                Err(e) => {
                                    log::error!("visual interpolation: {e}");
                                    None
                                }
                            }
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                {
                    let (x, y, z) = visual_sample
                        .as_ref()
                        .map(|s| s.position)
                        .or(driven)
                        .map_or(
                            (
                                self.world.player.x,
                                self.world.player.y,
                                self.height.unwrap_or(self.world.player.z as f32),
                            ),
                            |p| (p.x, p.y, p.z),
                        );
                    let seat = self.real_player.as_ref().and_then(|p| p.vehicle);
                    let character_z = z;
                    let z = seat.map_or(z, |s| s.camera_z);
                    let floor = z.floor() as i32;
                    let c = iso(x, y, floor);
                    let elevation = z - floor as f32;
                    let screen = (l.config.width as i32, l.config.height as i32);
                    let options = view_options::get();
                    let pan = if self.held.contains_key("PanCamera") {
                        Pan::Key
                    } else if options.as_ref().is_none_or(|o| o.pan_while_aiming)
                        && time_scale > 0.0
                        && self
                            .real_player
                            .as_ref()
                            .is_some_and(|p| p.controller.player.aiming)
                        && !l
                            .lua_inventory
                            .as_ref()
                            .is_some_and(|ui| ui.mouse_over_inventory(l.cursor))
                    {
                        Pan::Aim
                    } else {
                        Pan::None
                    };
                    let camera = &mut self.player_camera;
                    let zoom = self.zoom.zoom();
                    let moved = seat.is_some_and(|s| {
                        let vehicle = CameraVehicle {
                            forward: s.forward,
                            speed_km_hour: s.speed_km_hour,
                            pan_while_driving: options
                                .as_ref()
                                .is_some_and(|o| o.pan_while_driving),
                            lock_fps: options.as_ref().map_or(60, |o| o.lock_fps),
                        };
                        camera.update_in_vehicle(
                            (x, y, z),
                            character_z,
                            &vehicle,
                            screen,
                            zoom,
                            now_ms(),
                        )
                    });
                    if !moved {
                        camera.update(
                            (x, y, z),
                            screen,
                            zoom,
                            (l.cursor[0] as i32, l.cursor[1] as i32),
                            pan,
                            now_ms(),
                        );
                    }
                    self.cam.center = [
                        c[0] + camera.right_click_x,
                        c[1] - elevation * LEVEL_PX as f32 - CAM_OVER_FEET + camera.right_click_y,
                    ];
                    l.gfx.right_click = [camera.right_click_x, camera.right_click_y];
                    l.gfx.mouse = l.cursor.map(|v| v as f32);
                    if let Some(w) = l.gfx.weather.as_mut() {
                        w.right_click = [camera.right_click_x, camera.right_click_y];
                    }
                    view_options::set_view(self.zoom.clone(), camera.clone());
                }
                let mut markers: Vec<Instance> = self
                    .world
                    .zombies
                    .iter()
                    .filter(|z| !z.combat_dead && !z.native_owned)
                    .map(|z| self.scene.marker("__zombie", z.x, z.y, z.z))
                    .collect();
                if self.real_player.is_none() {
                    markers.push(self.scene.marker(
                        "__player",
                        self.world.player.x,
                        self.world.player.y,
                        self.world.player.z,
                    ));
                }
                use wgpu::CurrentSurfaceTexture as T;
                let acquire_start = std::time::Instant::now();
                let acquired = l.surface.get_current_texture();
                profile.acquire = frame_profile::ms(acquire_start);
                match acquired {
                    T::Success(f) | T::Suboptimal(f) => {
                        let draw_start = std::time::Instant::now();
                        let view = f.texture.create_view(&Default::default());
                        let size = (l.config.width, l.config.height);
                        if let (Some(p), Some(renderer)) =
                            (&self.real_player, &mut l.character_renderer)
                        {
                            if let Some(gpu) = &mut l.gfx.gpu_profiler {
                                gpu.begin(&l.gfx.device, self.profile_frame_id);
                            }
                            if let Err(e) = l.gfx.draw_player_sample(
                                &view,
                                size,
                                self.cam,
                                &self.scene,
                                &markers,
                                p,
                                renderer,
                                visual_sample.as_ref(),
                                l.zombie_renderers.as_mut(),
                                l.animals.as_mut(),
                            ) {
                                log::error!("Human render: {e}");
                                el.exit();
                                return;
                            }
                        } else {
                            l.gfx.draw(&view, size, self.cam, &markers);
                        }
                        profile.draw = frame_profile::ms(draw_start);
                        // the squares the library marked seen this frame go to the chunks' `vis` byte (what IsoGridSquare.save
                        // writes), so they stay seen when their chunk is streamed out and back
                        let newly_seen = l.gfx.cutaway.take_new_seen();
                        if !newly_seen.is_empty() {
                            self.scene.remember_seen(&newly_seen);
                        }
                        // FBORenderObjectPicker over the frame just drawn, for the session's next UIManager.update
                        if let (Some(_), Some(p), Some(depth)) =
                            (&self.session_ui, &self.real_player, &l.gfx.world_depth)
                        {
                            let drawn = self.cam.player_camera(size);
                            let at = |c: f64, half: u32, center: f32| {
                                center + (c as f32 - half as f32 * 0.5) / drawn.zoom
                            };
                            let cursor = [
                                at(l.cursor[0], size.0, drawn.center[0]),
                                at(l.cursor[1], size.1, drawn.center[1]),
                            ];
                            let (flags, frame) = depth.drawn_view();
                            let z = p.position().z.floor() as i32;
                            let (under, mut seen) =
                                self.scene.objects_under_cursor(flags, frame, cursor, z);
                            seen.extend(newly_seen);
                            session_ui::set_pick((under, seen));
                        }
                        if let Some(z) = &l.zombie_renderers {
                            profile.zombie_prepare = z.prepare_ms;
                            profile.zombie_uploads = z.uploaded;
                            profile.zombie_rendered = z.rendered;
                            profile.zombie_pending = z.pending_visuals();
                        }
                        let ui_start = std::time::Instant::now();
                        // IsoWorld.setHydroPowerOn: the grid goes off while the game runs
                        if let Some(on) = self.real_player.as_ref().and_then(|p| p.power_grid()) {
                            l.sky.power_grid = on;
                        }
                        if let Some(d) = l.gfx.world_depth.as_mut() {
                            d.blood_changed(self.scene.take_changed_blood());
                        }
                        if let Some(d) = l.gfx.world_depth.as_mut() {
                            use zomboid_engine::zombie::iso::objects::object_render_effects::RenderEffectType;
                            for t in self.real_player.iter_mut().flat_map(|p| p.take_shaken()) {
                                let hit = (t.x, t.y, t.z, t.index);
                                d.set_render_effect(hit, RenderEffectType::HitDoor);
                            }
                        }
                        l.sky.light(
                            &mut l.gfx,
                            &mut self.cam,
                            self.world.clock.as_ref(),
                            &self.scene,
                        );
                        if let (Some(st), Some(light)) = (&mut self.scene.state, l.gfx.light) {
                            st.snow = light.snow;
                            st.puddles = session_ui::puddles();
                        }
                        if let Some(hud) = &mut l.live_hud {
                            if let Some(p) = self.real_player.as_ref() {
                                hud.poll_player_audio(p);
                            }
                        }
                        // the upstream HUD is drawn only without the game's real HUD (the menu session's layer)
                        if let Some(hud) = l.live_hud.as_mut().filter(|_| self.session_ui.is_none())
                        {
                            let snap = hud.snapshot_from_desktop(
                                self.real_player.as_ref(),
                                self.world.clock.as_ref(),
                                l.sky.climate.as_ref(),
                            );
                            if hud.state.show_minimap || hud.state.show_worldmap {
                                hud.populate_minimap(
                                    &self.scene,
                                    self.real_player.as_ref(),
                                    snap.player.x,
                                    snap.player.y,
                                );
                            }
                            if hud.state.show_crafting {
                                hud.populate_crafting(&self.scene, self.real_player.as_ref());
                            }
                            hud.draw(&l.gfx.device, &l.gfx.queue, &view, size, &snap);
                        }
                        if let (Some(p), Some(panel)) = (&self.real_player, &l.inventory_panel) {
                            if p.inventory_ui.open {
                                let lines = p.inventory_ui.lines(&p.controller.player);
                                panel.draw(
                                    &l.gfx.device,
                                    &l.gfx.queue,
                                    &view,
                                    size.0,
                                    size.1,
                                    &lines,
                                );
                            }
                        }
                        if let (Some(p), Some(ui), Some(renderer)) = (
                            &mut self.real_player,
                            &mut l.lua_inventory,
                            &mut l.lua_ui_renderer,
                        ) {
                            if p.inventory_ui.open || ui.window_menu_open() {
                                let result = ui
                                    .sync_world(
                                        p,
                                        &self.scene,
                                        self.world.clock.as_ref(),
                                        instances_dirty,
                                    )
                                    .and_then(|()| ui.draw_commands(size))
                                    .and_then(|commands| {
                                        renderer.draw(
                                            &l.gfx.device,
                                            &l.gfx.queue,
                                            &view,
                                            size.0,
                                            size.1,
                                            &commands,
                                        )
                                    });
                                ui.apply_aim_request(p);
                                if let Err(e) = result {
                                    log::error!("original inventory UI render: {e}");
                                    p.inventory_ui.open = false;
                                    l.window.set_title(&format!(
                                        "zomboid-rs | Lua inventory error: {e}"
                                    ));
                                }
                            }
                        }
                        // Display.updateMouseCursor: Mouse.isCursorVisible (Core.displayCursor, GameWindow.logic)
                        let cursor_visible = l
                            .lua_inventory
                            .as_ref()
                            .is_none_or(|ui| ui.display_cursor());
                        let soft_cursor_on = cursor::update_mouse_cursor(&l.window, cursor_visible);
                        // UIManager.render's Clock reads the game time, the climate and the worn watch
                        // GameTime.isGamePaused as the session's Lua left it (MainScreen's setGameSpeed(0))
                        if let Some(hud) = &mut l.live_hud {
                            let paused = session_ui::input().paused;
                            if paused != l.session_paused {
                                hud.paused = paused;
                                l.session_paused = paused;
                            }
                        }
                        // what the session's last frames changed in the player (a meal), then:
                        for changes in session_ui::take_changes() {
                            if let Some(p) = &mut self.real_player {
                                changes.apply(&mut p.controller.player);
                            }
                        }
                        if let Some(p) = &mut self.real_player {
                            p.controller
                                .request_exercise(session_ui::take_asked_exercise());
                            session_ui::tell_exercise(p.session_news());
                        }
                        // and what they changed in the world
                        for r in session_ui::take_world_requests() {
                            if let WorldRequest::Zoom(del) = r {
                                self.zoom.do_zoom_scroll(del);
                                continue;
                            }
                            if let WorldRequest::RenderEffect { at, index, kind } = r {
                                if let Some(d) = l.gfx.world_depth.as_mut() {
                                    d.set_render_effect((at.0, at.1, at.2, index), kind);
                                }
                                continue;
                            }
                            if matches!(
                                r,
                                WorldRequest::Light { .. }
                                    | WorldRequest::GeneratorPower { .. }
                                    // a placed or taken lamp gives or stops giving its light at once
                                    | WorldRequest::AddObject { .. }
                                    | WorldRequest::SetObject { .. }
                                    | WorldRequest::RemoveObject { .. }
                            ) {
                                l.gfx.cutaway.lights_changed();
                            }
                            let result = match &mut self.real_player {
                                Some(p) => {
                                    p.world_request(&mut self.scene, self.async_stream.as_ref(), &r)
                                }
                                None => Err("no player".into()),
                            };
                            match result {
                                Ok(true) => l.gfx.set_instances(&self.scene),
                                Ok(false) => {}
                                Err(e) => log::error!("a script's change of the world, {r:?}: {e}"),
                            }
                        }
                        // the game's one IsoPlayer: the session's Lua UI reads this player's state next frame
                        let pressed_movement = ["Forward", "Backward", "Left", "Right"]
                            .iter()
                            .any(|n| self.held.contains_key(n));
                        if let Some(p) = &self.real_player {
                            let at = p.position();
                            session_ui::push_corpses(
                                &self.scene,
                                (at.x, at.y),
                                &mut self.told_corpses,
                            );
                        }
                        session_ui::set_player(self.real_player.as_ref().map(|p| {
                            zomboid_engine::zombie::lua::session_player::SimulatedPlayerState {
                                pressed_movement,
                                walk: p.lua_walk,
                                // a player who cannot fall (in a vehicle, or the simulation stopped) is a corpse at once
                                fallen: p.controller.dead_on_ground()
                                    || p.vehicle.is_some()
                                    || self.player_failed,
                                car_blows: p.controller.car_blows(),
                                silent_death: p.controller.silent_death(),
                                aiming_delay: p.aiming_delay(),
                                attack: p.attack_started(),
                                aim_key: self
                                    .input
                                    .is_any_aim_key_down(self.held.contains_key("Aim")),
                                ..zomboid_engine::zombie::lua::session_player::SimulatedPlayerState::of(
                                    &p.controller.player,
                                )
                            }
                        }));
                        session_ui::set_status(hud_bridge::ingame_status(
                            self.real_player.as_ref(),
                            self.world.clock.as_ref(),
                            l.sky.climate.as_ref(),
                        ));
                        // IngameState.render: UIManager.render after IsoWorld.render
                        if let (Some(layer), Some(slot)) =
                            (&mut l.session_ui_layer, &self.session_ui)
                        {
                            layer.draw(&l.gfx.device, &l.gfx.queue, &view, slot);
                        }
                        self.hitches.draw(
                            &l.gfx.device,
                            &l.gfx.queue,
                            &view,
                            l.config.format,
                            size,
                        );
                        // Core.EndFrameUI: Mouse.renderCursorTexture
                        if soft_cursor_on {
                            if let Some(c) = &l.soft_cursor {
                                c.draw(
                                    &l.gfx.device,
                                    &l.gfx.queue,
                                    &view,
                                    size,
                                    (l.cursor[0] as i32, l.cursor[1] as i32),
                                );
                            }
                        }
                        profile.ui = frame_profile::ms(ui_start);
                        if let Some((dir, first, count)) = &self.capture {
                            let n = self.presented;
                            if n >= *first
                                && n < first + count
                                && l.config.usage.contains(wgpu::TextureUsages::COPY_SRC)
                            {
                                let bgra = matches!(
                                    l.config.format,
                                    wgpu::TextureFormat::Bgra8Unorm
                                        | wgpu::TextureFormat::Bgra8UnormSrgb
                                );
                                let out = dir.join(format!("frame_{n:05}.png"));
                                if let Err(e) = capture_surface(
                                    &l.gfx.device,
                                    &l.gfx.queue,
                                    &f.texture,
                                    size,
                                    bgra,
                                    &out,
                                ) {
                                    log::error!("capture {}: {e}", out.display());
                                }
                                if n + 1 == first + count {
                                    println!(
                                        "captured frames {first}..{} into {}",
                                        first + count,
                                        dir.display()
                                    );
                                }
                            }
                        }
                        self.presented += 1;
                        if self.presented == 1 {
                            start_phase("first world frame presented");
                            menu::report_click_to_first_frame();
                            // the load is over: its pages are on the GPU, only what walking adds is decoded now
                            if let Some(pages) = self.scene.shared_decoded_pages() {
                                pages.set_budget(DECODED_PAGES_IN_GAME);
                            }
                        }
                        let present_start = std::time::Instant::now();
                        l.gfx.queue.present(f);
                        profile.present = frame_profile::ms(present_start);
                        profile.submitted = true;
                    }
                    T::Outdated | T::Lost => l.surface.configure(&l.gfx.device, &l.config),
                    _ => {}
                }
                if let Some(r) = &mut self.resource_profiler {
                    if r.due() {
                        if let Err(e) = r.record(
                            self.profile_frame_id,
                            &self.scene,
                            l,
                            self.real_player.as_ref(),
                            self.world.zombies.len(),
                            self.stream_publication.pending.len(),
                            self.world_metadata.as_ref(),
                        ) {
                            log::error!("resource profiler: {e}");
                            self.resource_profiler = None;
                        }
                    }
                }
                let frame_ms = now.elapsed().as_secs_f64() * 1000.0;
                profile.cpu = frame_ms;
                profile.x = self.world.player.x;
                profile.y = self.world.player.y;
                self.hitches.frame(
                    &profile,
                    hitch::Scene {
                        zombies: self.world.zombies.len(),
                        km_hour: self
                            .real_player
                            .as_ref()
                            .and_then(|p| p.vehicle.as_ref())
                            .map(|v| v.speed_km_hour),
                        chunk_paints: l
                            .gfx
                            .world_depth
                            .as_ref()
                            .map_or(0, |d| d.cache_stats().builds),
                    },
                );
                if let Some(profiler) = &mut self.profiler {
                    if profile.submitted {
                        self.submitted_frames += 1;
                    }
                    if let Err(e) = profiler.record(profile) {
                        log::error!("frame profiler: {e}");
                        self.profiler = None;
                        if self.profile_frames.is_some() {
                            el.exit();
                            return;
                        }
                    }
                }
                if self
                    .profile_frames
                    .is_some_and(|limit| self.submitted_frames >= limit)
                {
                    el.exit();
                    return;
                }
                if frame_ms > 33.0 {
                    log::warn!(
                        "World Streamer frame {:.1}ms (render upload {:.1}ms, player {:.2},{:.2})",
                        frame_ms,
                        gpu_update_ms,
                        self.world.player.x,
                        self.world.player.y
                    );
                }
                if let Some(view) = view_options::get().filter(|_| !self.no_vsync) {
                    let hz = refresh_hz(&l.window);
                    let unsynchronized = view.unsynchronized(hz);
                    if unsynchronized != self.unsynchronized {
                        self.unsynchronized = unsynchronized;
                        match select_present_mode(&self.present_modes, unsynchronized) {
                            Ok(mode) => {
                                println!("presentation: {mode:?}");
                                l.config.present_mode = mode;
                                l.surface.configure(&l.gfx.device, &l.config);
                            }
                            Err(e) => log::warn!("{e}"),
                        }
                    }
                    let wait = self.pacer.wait(view.period(hz), std::time::Instant::now());
                    let sleep_start = std::time::Instant::now();
                    std::thread::sleep(wait);
                    self.hitches.waited(frame_profile::ms(sleep_start));
                }
                l.window.request_redraw();
            }
            _ => {}
        }
    }
}

fn main() -> anyhow::Result<()> {
    env_logger::init();
    let args: Vec<String> = std::env::args().collect();
    // A run that plays is a new world every time; a shot, a trace or a capture repeats, to be compared (`--random-seed`: it does not)
    let repeats = |s: &String| {
        s == "--shot"
            || s.starts_with("--")
                && ["trace", "capture", "profile", "soak"]
                    .iter()
                    .any(|k| s.contains(k))
    };
    if !args.iter().any(repeats) || args.iter().any(|s| s == "--random-seed") {
        use std::hash::{BuildHasher, Hasher};
        zomboid_engine::zombie::core::random::pz_seed_generator::set_entropy(
            // std keys the hasher from the system's random source
            std::hash::RandomState::new().build_hasher().finish(),
        );
    }
    let r = run_main(args, None, None);
    // FMOD Studio is released here, not by the thread-local's destructor: that one runs inside ExitProcess under
    // the loader lock, where Studio::release waits for FMOD's own threads and the process hangs (measured).
    sound::shutdown();
    r
}

/// The client's command line `a`. With `sink`, the world scene's handler is put there instead of run in an event loop
/// of its own (the menu's window takes it over, see menu::run).
/// `menu_world`: what the menu session's load made of the world (`--menu`), which the scene and the World Streamer
/// take instead of making it again.
fn run_main(
    a: Vec<String>,
    sink: Option<&mut Option<App>>,
    menu_world: Option<scene::MenuWorld>,
) -> anyhow::Result<()> {
    run_main_with_character(a, sink, menu_world, None)
}

fn run_main_with_character(
    a: Vec<String>,
    sink: Option<&mut Option<App>>,
    menu_world: Option<scene::MenuWorld>,
    selected_character: Option<zomboid_engine::zombie::lua::character_spawn::SelectedCharacter>,
) -> anyhow::Result<()> {
    let root = std::path::PathBuf::from(a.get(1).map(String::as_str).unwrap_or(".."));
    // FMODManager.init (GameWindow.init): the sound system, with the profile's options.ini volumes
    {
        let cache = a
            .iter()
            .position(|s| s == "--cachedir" || s == "-cachedir")
            .and_then(|i| a.get(i + 1))
            .map(std::path::PathBuf::from)
            // the repository's isolated profile (its options.ini) when no cache dir is given
            .unwrap_or_else(|| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profile")
            });
        sound::init(&root, &cache, &a);
    }
    start_phase("run_main_with_character: entry");
    if a.iter().any(|s| s == "--new-game-trace") && selected_character.is_none() {
        let cache = a
            .iter()
            .position(|s| s == "--cachedir")
            .and_then(|i| a.get(i + 1))
            .cloned()
            .unwrap_or_else(|| {
                std::env::temp_dir()
                    .join("zomboid-rs-new-game-trace")
                    .to_string_lossy()
                    .into_owned()
            });
        let (start, loaded) = new_game_trace::run_menu(&root, &cache)?;
        let menu_world = loaded.map(|(scripts, meta_grid)| scene::MenuWorld {
            scripts: Some(scripts),
            meta_grid,
        });
        if let Some(world) = &menu_world {
            write_new_game(&start, world).map_err(anyhow::Error::msg)?;
        }
        let args = vec![
            a.first().cloned().unwrap_or_default(),
            root.to_string_lossy().into_owned(),
            "--save".into(),
            start.save_dir.to_string_lossy().into_owned(),
            "--player".into(),
            start.x.to_string(),
            start.y.to_string(),
            "--player-z".into(),
            start.z.to_string(),
            "--player-trace".into(),
            "--persist-worldgen".into(),
            "--cachedir".into(),
            cache.clone(),
        ];
        run_main_with_character(args, None, menu_world, start.character.clone())?;
        let continued = vec![
            a.first().cloned().unwrap_or_default(),
            root.to_string_lossy().into_owned(),
            "--save".into(),
            start.save_dir.to_string_lossy().into_owned(),
            "--continue-trace".into(),
            "--cachedir".into(),
            cache,
        ];
        return run_main_with_character(continued, None, None, None);
    }
    if a.iter().any(|s| s == "--menu") {
        let arg = |k: &str| {
            a.iter()
                .position(|s| s == k)
                .and_then(|i| a.get(i + 1))
                .cloned()
        };
        // the repository's isolated profile (its options.ini and Saves/), as the sound init above and
        // CLAUDE.md's `-cachedir=<repo>/profile`, when no cache dir is given
        let cache = arg("--cachedir").unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../profile")
                .to_string_lossy()
                .into_owned()
        });
        let point = |k: &str| {
            let i = a.iter().position(|s| s == k)?;
            Some((a.get(i + 1)?.parse().ok()?, a.get(i + 2)?.parse().ok()?))
        };
        // the loading screen clicked through: the world scene on the save the port loaded, at the player's position it
        // read, in the menu's window
        let exe = a.first().cloned().unwrap_or_default();
        let world_root = root.clone();
        let root_for_prepare = root.clone();
        let cache_for_world = cache.clone();
        // the scene's diagnostics given to `--menu` go on to the world scene
        let mut forward = Vec::new();
        for (flag, n) in [
            ("--capture-frames", 3),
            ("--diagnostic-zombies", 0),
            ("--hold-keys", 1),
            ("--profile", 0),
            ("--profile-output", 1),
            ("--memory-profile-output", 1),
            ("--stream-radius", 1),
        ] {
            if let Some(i) = a.iter().position(|s| s == flag) {
                forward.extend(a.iter().skip(i).take(n + 1).cloned());
            }
        }
        let world_app = move |start: &zomboid_engine::zombie::lua::world_init_host::WorldStart,
                              loaded: Option<menu::LoadedWorld>|
              -> anyhow::Result<App> {
            let menu_world = loaded.map(|(scripts, meta_grid)| scene::MenuWorld {
                scripts: Some(scripts),
                meta_grid,
            });
            if let Some(world) = &menu_world {
                write_new_game(start, world).map_err(anyhow::Error::msg)?;
            }
            let mut args = vec![
                exe.clone(),
                world_root.to_string_lossy().into_owned(),
                "--save".into(),
                start.save_dir.to_string_lossy().into_owned(),
                "--player".into(),
                start.x.to_string(),
                start.y.to_string(),
                "--player-z".into(),
                start.z.to_string(),
                "--cachedir".into(),
                cache_for_world.clone(),
            ];
            if start.character.is_some() || new_game_save::writes_chunks(&start.save_dir) {
                args.push("--persist-worldgen".into());
            }
            args.extend(forward.iter().cloned());
            let mut slot = None;
            run_main_with_character(args, Some(&mut slot), menu_world, start.character.clone())?;
            slot.ok_or_else(|| anyhow::anyhow!("the world scene was not made"))
        };
        let world_app = std::rc::Rc::new(world_app);
        let prepare_app = world_app.clone();
        let mut prepare =
            move |start: &zomboid_engine::zombie::lua::world_init_host::WorldStart,
                  session: &zomboid_engine::zombie::lua::client_boot::MenuSession,
                  gpu: &menu::MenuGpu<'_>|
                  -> anyhow::Result<bool> {
                prepare_world_step(&root_for_prepare, start, gpu, || {
                    prepare_app(start, session.world_for_scene())
                })
            };
        let mut build = move |start: &zomboid_engine::zombie::lua::world_init_host::WorldStart,
                              window: std::sync::Arc<Window>,
                              loaded: Option<menu::LoadedWorld>,
                              ui: session_ui::SessionUiSlot|
              -> anyhow::Result<Box<dyn desktop_vehicles::WorldScene>> {
            let mut app = match take_prepared_world(start) {
                Some(app) => {
                    start_phase("world scene made before the click taken over");
                    app
                }
                None => world_app(start, loaded)?,
            };
            app.adopt_window = Some(window);
            app.session_ui = Some(ui);
            Ok(Box::new(app))
        };
        menu::run(
            &root,
            &cache,
            arg("--shot").as_deref(),
            point("--hover"),
            point("--click"),
            arg("--frames").and_then(|n| n.parse().ok()).unwrap_or(0),
            a.iter().any(|s| s == "--preview"),
            arg("--video-frame").and_then(|n| n.parse().ok()),
            a.iter().any(|s| s == "--logo"),
            a.iter().any(|s| s == "--loading"),
            &mut prepare,
            &mut build,
        )?;
        return Ok(());
    }
    if let Some(i) = a.iter().position(|s| s == "--door-metal-trace") {
        let fixture = std::path::Path::new(
            a.get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("missing original door metal fixture"))?,
        );
        let output = std::path::Path::new(
            a.get(i + 2)
                .ok_or_else(|| anyhow::anyhow!("missing new diagnostic directory"))?,
        );
        return player_door_trace::run_door_metal(&root, fixture, output);
    }
    if let Some(i) = a
        .iter()
        .position(|s| s == "--welding-trace" || s == "--bars-trace")
    {
        let fixture = std::path::Path::new(
            a.get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("missing original welding fixture directory"))?,
        );
        let output = std::path::Path::new(
            a.get(i + 2)
                .ok_or_else(|| anyhow::anyhow!("missing new diagnostic directory"))?,
        );
        return if a[i] == "--bars-trace" {
            player_door_trace::run_bars(&root, fixture, output)
        } else {
            player_door_trace::run_welding(&root, fixture, output)
        };
    }
    if let Some(i) = a.iter().position(|s| s == "--code-lock-trace") {
        let fixture = std::path::Path::new(
            a.get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("missing original lock fixture directory"))?,
        );
        let output = std::path::Path::new(
            a.get(i + 2)
                .ok_or_else(|| anyhow::anyhow!("missing new diagnostic directory"))?,
        );
        return player_door_trace::run_code_lock(&root, fixture, output);
    }
    if let Some(i) = a.iter().position(|s| s == "--native-save-trace") {
        let fixture = std::path::Path::new(
            a.get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("missing original fixture directory"))?,
        );
        let output = std::path::Path::new(
            a.get(i + 2)
                .ok_or_else(|| anyhow::anyhow!("missing new diagnostic directory"))?,
        );
        return player_door_trace::run_native_save(&root, fixture, output);
    }
    if a.iter().any(|s| s == "--door-trace") {
        return player_door_trace::run(&root);
    }
    if a.iter().any(|s| s == "--reported-window-trace") {
        return player_door_trace::run_windows(&root);
    }
    // --save <save folder or players.db>: read a consistent committed player row, including WAL.
    // New-game menu handoff has a save directory for map writes, but its local
    // player is the live descriptor selected in Lua, not a `players.db` row.
    let saved = if selected_character.is_some() {
        None
    } else {
        a.iter()
            .position(|s| s == "--save")
            .map(|j| load_saved_player(&a[j + 1]))
            .transpose()?
    };
    let saved_source = saved.as_ref().zip(
        a.iter()
            .position(|arg| arg == "--save")
            .map(|j| std::path::Path::new(&a[j + 1])),
    );
    let mut saved_time = None;
    let mut saved_day = None;
    if let Some(j) = a.iter().position(|s| s == "--save") {
        let save_path = std::path::Path::new(&a[j + 1]);
        let folder = if save_path.is_dir() {
            Some(save_path)
        } else {
            save_path.parent()
        };
        if let Some(path) = folder
            .map(|p| p.join("map_sand.bin"))
            .filter(|p| p.is_file())
        {
            match zomboid_content::sandbox::load_day_length(&path) {
                Ok(day) => {
                    println!(
                        "save day length: {} minutes (option {})",
                        day.minutes, day.option
                    );
                    saved_day = Some(day);
                }
                Err(e) => eprintln!("save day length unavailable: {e}"),
            }
        }
        if let Some(path) = folder.map(|p| p.join("map_t.bin")).filter(|p| p.is_file()) {
            match zomboid_content::save::load_game_time(&path) {
                Ok(t) => {
                    println!(
                        "save time: {:02}:{:02}, year {}, month index {}, day index {}",
                        t.hour(),
                        t.minutes(),
                        t.year,
                        t.month_index,
                        t.day_index
                    );
                    saved_time = Some(t);
                }
                Err(e) => eprintln!("save time unavailable: {e}"),
            }
        }
    }
    let explicit_player = a
        .iter()
        .position(|s| s == "--player")
        .and_then(|j| a.get(j + 1).zip(a.get(j + 2)))
        .and_then(|(x, y)| Some((x.parse::<f64>().ok()?, y.parse::<f64>().ok()?)));
    let cell_position = if selected_character.is_some() {
        explicit_player
    } else {
        saved.as_ref().map(|p| (p.x, p.y))
    };
    let cell = a
        .get(2)
        .filter(|s| !s.starts_with("--"))
        .cloned()
        .unwrap_or_else(|| match cell_position {
            Some(p) => {
                let (cx, cy) = zomboid_content::save::cell_of(p.0, p.1);
                format!("{cx}_{cy}")
            }
            None => "41_39".into(),
        });
    let (r0, r1) = cell
        .split_once(':')
        .unwrap_or((cell.as_str(), cell.as_str()));
    let pc = |s: &str| {
        let (x, y) = s.split_once('_').expect("cell like 41_39");
        (x.parse::<i32>().unwrap(), y.parse::<i32>().unwrap())
    };
    let ((x0, y0), (x1, y1)) = (pc(r0), pc(r1));
    let t0 = std::time::Instant::now();
    // --save: chunks the save holds come from its map/*.bin (IsoChunk.LoadOrCreate), the rest from the map.
    let save_dir = a.iter().position(|s| s == "--save").map(|j| {
        let p = std::path::Path::new(&a[j + 1]);
        if p.is_dir() {
            p.to_path_buf()
        } else {
            p.parent().unwrap_or(p).to_path_buf()
        }
    });
    let persist_worldgen = a.iter().any(|s| s == "--persist-worldgen");
    if persist_worldgen && save_dir.is_none() {
        return Err(anyhow::anyhow!(
            "--persist-worldgen requires --save <existing save folder>"
        ));
    }
    let native_export_full = a.iter().any(|s| s == "--export-native-save");
    anyhow::ensure!(
        !(native_export_full && a.iter().any(|s| s == "--export-native-interactions")),
        "choose one export mode"
    );
    let native_export = a
        .iter()
        .position(|s| s == "--export-native-interactions" || s == "--export-native-save")
        .map(|i| {
            let dest = std::path::PathBuf::from(
                a.get(i + 1)
                    .ok_or_else(|| anyhow::anyhow!("native export requires a new directory"))?,
            );
            let source = save_dir
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("native export requires --save"))?;
            anyhow::ensure!(
                !persist_worldgen && !dest.exists(),
                "native export must be isolated and cannot use --persist-worldgen"
            );
            let parent = dest
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(std::path::Path::new("."))
                .canonicalize()?;
            anyhow::ensure!(
                !parent.starts_with(source.canonicalize()?),
                "native export cannot be inside the original save"
            );
            Ok::<_, anyhow::Error>(dest)
        })
        .transpose()?;
    // Stream by default in the interactive client. --shot keeps the old deterministic
    // full-cell scene for screenshot oracles; --no-stream opts out for debugging.
    let streaming = !a.iter().any(|s| s == "--no-stream")
        && (!a.iter().any(|s| s == "--shot") || a.iter().any(|s| s == "--stream-shot"));
    let stream_radius = stream_radius(&a)?;
    let stream_player = a
        .iter()
        .position(|s| s == "--player")
        .and_then(|i| a.get(i + 1).zip(a.get(i + 2)))
        .map(|(x, y)| Ok::<_, anyhow::Error>((x.parse::<f32>()?, y.parse::<f32>()?)))
        .transpose()?
        .or_else(|| saved.as_ref().map(|p| (p.x as f32, p.y as f32)))
        .unwrap_or(((x0 * 256 + 116) as f32, (y0 * 256 + 116) as f32));
    // Java creates its World Streamer before the player begins moving. Start
    // the isolated Rust loading context while the foreground's initial region
    // is being prepared, instead of making the first walk wait for another
    // entire synchronous world initialization after the window appears.
    // Share a bounded raw-PNG page cache between initial scene, streamer and
    // GPU page decoder. The cache belongs only to this immutable asset session.
    let mut prefetched = streaming
        .then(|| take_prefetched_streamer(&root, save_dir.as_deref(), stream_player, stream_radius))
        .flatten();
    let (decoded_pages, world_metadata) = match &prefetched {
        Some(f) => (
            Some(f.decoded_pages.clone()),
            Some(f.world_metadata.clone()),
        ),
        None => (
            streaming
                .then(|| zomboid_content::atlas::SharedDecodedPages::new(DECODED_PAGES_LOADING)),
            streaming.then(zomboid_engine::zombie::iso::iso_world::SharedWorldMetadata::default),
        ),
    };
    let mut async_stream = if streaming
        && !a.iter().any(|s| s == "--fbo-trace")
        && !a.iter().any(|s| {
            s == "--no-async-stream"
                || s == "--headless-ticks"
                || s == "--player-trace"
                || s == "--sound-trace"
                || s == "--controls-trace"
                || s == "--collision-trace"
                || s == "--shove-trace"
                || s == "--melee-trace"
                || s == "--fall-trace"
                || s == "--climb-trace"
                || s == "--sneak-trace"
                || s == "--aim-trace"
                || s == "--fence-trace"
                || s == "--window-trace"
                || s == "--window-lock-trace"
                || s == "--window-work-trace"
                || s == "--inventory-trace"
                || s == "--lua-inventory-trace"
                || s == "--equipment-trace"
                || s == "--food-trace"
                || s == "--drink-trace"
                || s == "--shot"
        }) {
        Some(match prefetched.take() {
            Some(f) => {
                start_phase("using the World Streamer worker started in the loading screen");
                f.streamer
            }
            None => {
                let cache_dir = a.iter().position(|s| s == "--cachedir");
                let cache_dir = cache_dir.and_then(|i| a.get(i + 1)).map(String::as_str);
                spawn_world_streamer(
                    &root,
                    save_dir.as_deref(),
                    stream_player,
                    stream_radius,
                    persist_worldgen,
                    cache_dir,
                    (decoded_pages.clone(), world_metadata.clone()),
                    menu_world.clone(),
                )
                .map_err(anyhow::Error::msg)?
            }
        })
    } else {
        None
    };
    // the worker owns the world: this copy starts without chunks and takes them, with the atlas, from the worker's
    // first snapshot before anything reads it
    start_phase("async streamer spawned");
    let initial_snapshot_accepted = streaming && async_stream.is_some();
    let mut scene = if let (true, Some(worker)) = (initial_snapshot_accepted, async_stream.as_mut())
    {
        let mut mirror = scene::load_streaming_mirror(
            &root,
            save_dir.as_deref(),
            stream_player.0,
            stream_player.1,
            stream_radius,
            persist_worldgen,
            decoded_pages.clone(),
            world_metadata.clone(),
            menu_world,
        )?;
        start_phase("mirror scene loaded (main thread), waiting for worker snapshot");
        accept_initial_snapshot(worker, &mut mirror)?;
        mirror
    } else if streaming {
        scene::load_streaming_with_metadata(
            &root,
            save_dir.as_deref(),
            stream_player.0,
            stream_player.1,
            stream_radius,
            persist_worldgen,
            decoded_pages.clone(),
            world_metadata.clone(),
        )?
    } else if persist_worldgen {
        scene::load_region_from_save_persist(
            &root,
            save_dir
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("missing --save directory"))?,
            x0,
            y0,
            x1,
            y1,
        )?
    } else {
        scene::load_region_from_save(&root, save_dir.as_deref(), x0, y0, x1, y1)?
    };
    if let Some(st) = &scene.state {
        if save_dir.is_some() {
            println!(
                "save map: {} chunks loaded from the save",
                st.loaded_from_save
            );
        }
    }
    start_phase("scene loaded (initial snapshot)");
    println!(
        "cell {cell}: {} sprites, atlas {}x{}, unresolved {}, levels {}, loaded in {:.2}s",
        scene.instances.len(),
        scene.atlas.width,
        scene.atlas.height,
        scene.unresolved,
        scene.level_ranges.len() - 1,
        t0.elapsed().as_secs_f32()
    );
    let top = scene.level_ranges.len() - 2;
    let (gx, gy) = if streaming {
        stream_player
    } else {
        ((x0 * 256 + 116) as f32, (y0 * 256 + 116) as f32)
    };
    // zombie.core.textures.MultiTextureFBO2.<init>: zoom = targetZoom = 1.0F (100%), and getDisplayZoom keeps it while
    // Core.width is not above Core.initialWidth (GameLoadingState.enter sets them equal). This camera uses the
    // reciprocal, so 1.0 here as well; at 100% a camera step of one world pixel is one display pixel (measured in the
    // game on 2026-12-09: it opened the save at 100%).
    let mut cam = Camera {
        center: [(gx - gy) * 64.0, (gx + gy) * 32.0],
        zoom: 1.0,
        max_level: top,
        ambient: 1.0,
        light_rgb: [1.0, 1.0, 1.0],
        fog: 0.0,
    };
    if let Some(p) = &saved {
        let position = iso(p.x as f32, p.y as f32, p.z);
        cam.center = [position[0], position[1] - CAM_OVER_FEET];
        cam.max_level = (p.z - scene.min_level).clamp(0, top as i32) as usize;
    }
    if let Some(i) = a.iter().position(|s| s == "--shot") {
        let f = |n: usize, d: f32| a.get(i + n).and_then(|s| s.parse().ok()).unwrap_or(d);
        cam.center = [f(2, cam.center[0]), f(3, cam.center[1])];
        cam.zoom = f(4, 0.5);
        if let Some(j) = a.iter().position(|s| s == "--level") {
            cam.max_level = a[j + 1].parse().unwrap();
        }
        let mut pl: Option<(f32, f32, i32)> = a
            .iter()
            .position(|s| s == "--player")
            .map(|j| {
                let z = a
                    .iter()
                    .position(|s| s == "--player-z")
                    .and_then(|k| a.get(k + 1))
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                (a[j + 1].parse().unwrap(), a[j + 2].parse().unwrap(), z)
            })
            .or_else(|| saved.as_ref().map(|p| (p.x as f32, p.y as f32, p.z)));
        // Night ambient on lit squares: game/port luma ratio is ~0.8 in the room interior on two real frames (docs/COMPATIBILITY.md, tools/ratio_map.mjs).
        if a.iter().any(|s| s == "--lit-room") {
            cam.ambient = 0.8;
        }
        if let Some(j) = a.iter().position(|s| s == "--ambient") {
            cam.ambient = a[j + 1].parse().unwrap_or(1.0);
        }
        if a.iter().any(|s| s == "--lit-room") {
            if let Some((px, py, pz)) = pl {
                println!(
                    "lit-room: {:?}, instances now {}",
                    scene.retain_rooms(
                        px,
                        py,
                        pz,
                        a.iter().any(|s| s == "--probe-rooms"),
                        a.iter()
                            .position(|s| s == "--los")
                            .and_then(|j| a[j + 1].parse().ok())
                    ),
                    scene.instances.len()
                );
            }
        }
        // --zones <Type>: outline that zone type from the map's objects.lua (debug overlay, tile box = 60x60 around the player/camera)
        let mut extra = vec![];
        if let Some(j) = a.iter().position(|s| s == "--zones") {
            let zs = zomboid_content::zones::parse_objects(&std::fs::read(
                root.join("media/maps/Muldraugh, KY/objects.lua"),
            )?)
            .map_err(|e| anyhow::anyhow!(e))?;
            let (px, py, pz) = pl.unwrap_or((gx, gy, 0));
            extra = scene.zone_dots(
                "__player",
                &zs,
                &a[j + 1],
                (
                    (px - 60.0) as i32,
                    (py - 60.0) as i32,
                    (px + 60.0) as i32,
                    (py + 60.0) as i32,
                ),
                pz,
                1.0,
            );
            println!("zone overlay '{}': {} dots", a[j + 1], extra.len());
        }
        let mut shot_clock = saved_time
            .as_ref()
            .zip(saved_day.as_ref())
            .and_then(|(t, d)| zomboid_scene::sim::GameClock::from_save(t, d));
        let explicit_tod = a.iter().position(|s| s == "--time-of-day").and_then(|j| {
            let s = a.get(j + 1)?;
            if let Some((hh, mm)) = s.split_once(':') {
                let h: f32 = hh.parse().ok()?;
                let m: f32 = mm.parse().ok()?;
                Some((h + m / 60.0).rem_euclid(24.0))
            } else {
                s.parse::<f32>().ok().map(|v| v.rem_euclid(24.0))
            }
        });
        if let (Some(c), Some(tod)) = (shot_clock.as_mut(), explicit_tod) {
            c.time = tod;
        }
        if let Some(st) = scene.state.as_ref() {
            if !st.vehicles.is_empty() {
                println!(
                    "save vehicles: {} loaded from vehicles.db",
                    st.vehicles.len()
                );
            }
            if let Some(j) = a.iter().position(|s| s == "--at-vehicle") {
                let idx: usize = a.get(j + 1).and_then(|s| s.parse().ok()).unwrap_or(0);
                if let Some((vid, veh)) = st.vehicles.get(idx) {
                    let vx = veh.moving.x;
                    let vy = veh.moving.y;
                    let vz = veh.moving.z.floor() as i32;
                    pl = Some((vx - 1.0, vy, vz));
                    let c = iso(vx - 1.0, vy, vz);
                    cam.center = [c[0], c[1] - CAM_OVER_FEET];
                    println!(
                        "vehicle: #{vid} {} at ({vx:.1},{vy:.1},{vz}) parts={}",
                        veh.script_name,
                        veh.parts.parts.len()
                    );
                }
            }
        }
        let mut real_player = if a.iter().any(|s| s == "--real-player") {
            let (x, y, z) = pl
                .ok_or_else(|| anyhow::anyhow!("--real-player shot requires --player or --save"))?;
            let mut player = DesktopPlayer::from_world(
                &root,
                &scene,
                Player { x, y, z },
                shot_clock.as_ref(),
                selected_character.as_ref(),
                saved_source,
                None,
            )
            .map_err(anyhow::Error::msg)?;
            let inv_demo = a.iter().any(|s| s == "--inventory-demo");
            let lua_inv = a.iter().any(|s| s == "--lua-inv");
            if inv_demo || lua_inv {
                if inv_demo {
                    anyhow::ensure!(save_dir.is_none(), "inventory demo requires a fresh world");
                }
                player
                    .configure_inventory(save_dir.as_deref(), inv_demo)
                    .map_err(anyhow::Error::msg)?;
                player.inventory_ui.set_readonly_fallback(true);
                if let (Some(saved), Some(dir)) = (saved.as_ref(), save_dir.as_deref()) {
                    let db = a
                        .iter()
                        .position(|s| s == "--save")
                        .map(|j| std::path::PathBuf::from(&a[j + 1]))
                        .filter(|p| p.is_file())
                        .unwrap_or_else(|| dir.join("players.db"));
                    match i32::try_from(saved.id)
                        .map_err(|e| e.to_string())
                        .and_then(|id| {
                            player.restore_saved_full_inventory_readonly(
                                &scene,
                                dir,
                                &db,
                                id,
                                shot_clock.as_ref(),
                            )
                        }) {
                        Ok(n) => {
                            println!("save: restored {n} item(s) into original Lua ISInventoryPage")
                        }
                        Err(e) => log::warn!("saved player inventory restore: {e}"),
                    }
                }
                player
                    .refresh_inventory(&scene, shot_clock.as_ref())
                    .map_err(anyhow::Error::msg)?;
                player.select_inventory_column(true);
                if let Some(j) = a.iter().position(|s| s == "--lua-loot-take") {
                    let take_n: usize = a.get(j + 1).and_then(|s| s.parse().ok()).unwrap_or(0);
                    let mut moved = 0usize;
                    for _ in 0..take_n {
                        match player.transfer_inventory(&scene, shot_clock.as_ref()) {
                            Ok(zomboid_engine::zombie::characters::player_inventory::TransferOutcome::Moved) => moved += 1,
                            _ => break,
                        }
                    }
                    println!("save: looted {moved} item(s) from world container into Inventory");
                }
                if let Some(j) = a.iter().position(|s| s == "--lua-drop-to-floor") {
                    let drop_n: usize = a.get(j + 1).and_then(|s| s.parse().ok()).unwrap_or(0);
                    let mut dropped = 0usize;
                    for _ in 0..drop_n {
                        match player.drop_inventory_to_floor(&scene, shot_clock.as_ref()) {
                            Ok(zomboid_engine::zombie::characters::player_inventory::TransferOutcome::Moved) => dropped += 1,
                            _ => break,
                        }
                    }
                    println!("save: dropped {dropped} item(s) onto Ground (floor)");
                }
                if let Some(j) = a.iter().position(|s| s == "--lua-craft") {
                    let query = a.get(j + 1).map(String::as_str);
                    let avail = player.available_craft_recipes(&scene);
                    println!(
                        "craft: {} available B42 recipe(s) from {} loaded CraftRecipes (sample: {:?})",
                        avail.len(),
                        scene.state.as_ref().map_or(0, |s| s.world.scripts.craft_recipes.len()),
                        avail.iter().take(8).collect::<Vec<_>>()
                    );
                    match player.perform_craft_recipe(&scene, shot_clock.as_ref(), query) {
                        Ok(Some((name, consumed, created))) => {
                            println!("craft: performed {name} ({consumed:?} -> {created:?})");
                        }
                        Ok(None) => println!("craft: no matching recipe available"),
                        Err(e) => log::warn!("craft error: {e}"),
                    }
                }
                player.inventory_ui.open = true;
            }
            if a.iter().any(|s| s == "--live-zombies") {
                player
                    .init_combat_world(&scene)
                    .map_err(anyhow::Error::msg)?;
                let mut shot_zombies =
                    sim::World::new(1, Player { x, y, z }, &scene.collision, 8, 12).zombies;
                player
                    .init_live_zombies(
                        &scene,
                        &mut shot_zombies,
                        shot_clock.as_ref(),
                        save_dir.as_deref(),
                    )
                    .map_err(anyhow::Error::msg)?;
                println!(
                    "zombies: {} live dressed 3D IsoZombie actors ready in shot",
                    player.live_zombie_actors().count()
                );
            }
            Some(player)
        } else {
            None
        };
        let hud = hud_bridge::HudOptions {
            enabled: a.iter().any(|s| s == "--hud")
                || (selected_character.is_some() && !a.iter().any(|s| s == "--no-hud")),
            show_inventory: a.iter().any(|s| s == "--ui-inv"),
            show_health: a.iter().any(|s| s == "--ui-health"),
            show_main_menu: a.iter().any(|s| s == "--ui-menu"),
            show_options: a.iter().any(|s| s == "--ui-options"),
            show_title_screen: a.iter().any(|s| s == "--ui-title"),
            show_load_screen: a.iter().any(|s| s == "--ui-load"),
            show_newgame_screen: a.iter().any(|s| s == "--ui-newgame"),
            show_sandbox_screen: a.iter().any(|s| s == "--ui-sandbox"),
            show_char_creation: a.iter().any(|s| s == "--ui-charcreate"),
            show_worldmap: a.iter().any(|s| s == "--ui-worldmap"),
            show_crafting: a.iter().any(|s| s == "--ui-craft"),
            show_minimap: a.iter().any(|s| s == "--ui-map"),
            char_tab: a
                .iter()
                .position(|s| s == "--ui-char-tab")
                .and_then(|i| a.get(i + 1))
                .map_or(1, |t| match t.to_ascii_lowercase().as_str() {
                    "info" => 0,
                    "health" => 1,
                    "skills" => 2,
                    "protection" => 3,
                    _ => 1,
                }),
            audio_trace: a.iter().any(|s| s == "--hud-audio-trace"),
        };
        // `--face <fx> <fy> [ticks]`: turn the real player toward that world-axis direction and idle (N = 0 -1, E = 1 0)
        // so the view cone can be checked per facing; the default is 40 idle ticks for the turn to finish
        if let Some(j) = a.iter().position(|s| s == "--face") {
            let num = |k: usize| a.get(j + k).and_then(|s| s.parse::<f32>().ok());
            if let (Some(fx), Some(fy), Some(p)) = (num(1), num(2), real_player.as_mut()) {
                let ticks = num(3).map_or(40, |t| t as u32);
                p.controller
                    .player
                    .base
                    .set_forward_direction(fx, fy)
                    .map_err(anyhow::Error::msg)?;
                for _ in 0..ticks {
                    if let Some(c) = &mut shot_clock {
                        c.advance(false);
                    }
                    let _ = p.tick(
                        &scene,
                        [false; 4],
                        false,
                        false,
                        shot_clock.as_ref(),
                        |_, _| {},
                    );
                }
            }
        }
        if let Some(j) = a.iter().position(|s| s == "--hud-sprint-ticks") {
            let ticks: u32 = a.get(j + 1).and_then(|s| s.parse().ok()).unwrap_or(0);
            if let Some(p) = real_player.as_mut() {
                for _ in 0..ticks {
                    if let Some(c) = &mut shot_clock {
                        c.advance(false);
                    }
                    let _ = p.tick(
                        &scene,
                        [false, true, false, true],
                        true,
                        true,
                        shot_clock.as_ref(),
                        |_, _| {},
                    );
                }
                let pos = p.position();
                let floor = pos.z.floor() as i32;
                let c = iso(pos.x, pos.y, floor);
                let elevation = pos.z - floor as f32;
                cam.center = [c[0], c[1] - elevation * LEVEL_PX as f32 - CAM_OVER_FEET];
                if p.inventory_ui.open {
                    let _ = p.refresh_inventory(&scene, shot_clock.as_ref());
                }
            }
        }
        let shot_climate = if let (Some(st), Some(clk)) =
            (scene.state.as_ref(), shot_clock.as_ref())
        {
            use zomboid_engine::zombie::{
                core::random::rand_abstract::RandAbstract,
                iso::weather::climate_manager::FLOAT_FOG_INTENSITY,
                sandbox_options::SandboxOptions,
            };
            let mut sb = SandboxOptions::new();
            if let Some(dir) = save_dir.as_deref() {
                if let Ok(bytes) = std::fs::read(dir.join("map_sand.bin")) {
                    let _ = sb.load(&bytes);
                }
            }
            let mut rng = RandAbstract::new(zomboid_engine::java::Random::new(12345));
            match desktop_climate::init_desktop_climate(
                &root,
                st,
                Some(clk),
                &sb,
                save_dir.as_deref(),
                "Sandbox",
                0,
                true,
                &mut rng,
            ) {
                Ok(mut cl) => {
                    let _ = desktop_climate::tick_desktop_climate(&mut cl, clk, &mut rng);
                    if explicit_tod.is_some() || a.iter().any(|s| s == "--climate-light") {
                        // the ported light (lighting.rs) replaces this global colour proxy unless `--no-light`
                        if !a.iter().any(|s| s == "--no-light") {
                            cam.light_rgb = [1.0; 3];
                        } else if let Some(rgb) = desktop_climate::exterior_light_proxy(&cl, true) {
                            // `exterior_light_proxy` multiplies `exterior * global_light_intensity` (~0.52 at noon);
                            // scale to match the original PZ screen shader's ~1.0 midday exposure while keeping
                            // authentic dawn/dusk tints and deep-blue night visibility.
                            cam.light_rgb = [
                                (rgb[0] * 1.9).clamp(0.18, 1.0),
                                (rgb[1] * 1.9).clamp(0.20, 1.0),
                                (rgb[2] * 1.9).clamp(0.26, 1.0),
                            ];
                        }
                        cam.fog = cl
                            .manager
                            .get_climate_float(FLOAT_FOG_INTENSITY)
                            .get_final_value();
                        println!(
                            "climate: time={:.2} temp={:.1}C rgb=({:.2},{:.2},{:.2}) fog={:.2}",
                            clk.time,
                            cl.manager.get_temperature(),
                            cam.light_rgb[0],
                            cam.light_rgb[1],
                            cam.light_rgb[2],
                            cam.fog
                        );
                    }
                    Some(cl)
                }
                Err(e) => {
                    log::warn!("climate init skipped: {e}");
                    None
                }
            }
        } else {
            None
        };
        return screenshot(
            &root,
            save_dir.as_deref(),
            &scene,
            cam,
            (f(5, 1280.0) as u32, f(6, 720.0) as u32),
            pl,
            real_player.as_mut(),
            a.iter().any(|s| s == "--diagnostic-inventory"),
            hud,
            shot_clock.as_ref(),
            shot_climate.as_ref(),
            extra,
            a.get(i + 1).map(String::as_str).unwrap_or("shot.png"),
            !a.iter().any(|s| s == "--direct-depth"),
        );
    }
    let player = if a.iter().any(|v| v == "--player") {
        let z = a
            .iter()
            .position(|v| v == "--player-z")
            .and_then(|i| a.get(i + 1))
            .map(|s| s.parse())
            .transpose()?
            .unwrap_or_else(|| saved.as_ref().map_or(0, |p| p.z));
        Player {
            x: stream_player.0,
            y: stream_player.1,
            z,
        }
    } else {
        match &saved {
            Some(p) => {
                println!(
                    "save: {} at ({:.1}, {:.1}) z{}{}",
                    p.name,
                    p.x,
                    p.y,
                    p.z,
                    if p.dead { " (dead)" } else { "" }
                );
                Player {
                    x: p.x as f32,
                    y: p.y as f32,
                    z: p.z,
                }
            }
            None => spawn(&scene, gx, gy),
        }
    };
    if streaming {
        let position = iso(player.x, player.y, player.z);
        cam.center = [position[0], position[1] - CAM_OVER_FEET];
        cam.max_level = (player.z - scene.min_level).clamp(0, top as i32) as usize;
    }
    if a.iter().any(|s| s == "--fbo-trace") {
        anyhow::ensure!(
            save_dir.is_none() && !persist_worldgen,
            "FBO trace needs a fresh nonpersistent world"
        );
        return fbo_trace::run(&root, &mut scene, player, cam);
    }
    // Ordinary PZ population comes from native PZPopMan's streamed outdoor
    // population (plus the Java VirtualZombieManager indoor admission). The
    // scene simulator's fixed 40-in-radius-20 spawn is an invented test harness,
    // not an approximation of PZPopMan. Never silently enable it in gameplay.
    // Explicit opt-in keeps the existing melee/zombie debugging scenario usable.
    // Normal outdoor population is initialized through PZPopMan below.
    let no_zombies = a.iter().any(|s| s == "--no-zombies");
    let diagnostic_zombies = a.iter().any(|s| s == "--diagnostic-zombies");
    anyhow::ensure!(
        !(no_zombies && diagnostic_zombies),
        "--no-zombies cannot be combined with --diagnostic-zombies"
    );
    let mut world = World::new(
        1,
        player,
        &scene.collision,
        if diagnostic_zombies { 40 } else { 0 },
        20,
    );
    if let (Some(time), Some(day)) = (&saved_time, &saved_day) {
        world.clock = sim::GameClock::from_save(time, day);
        if world.clock.is_some() {
            println!("clock: starts at the save's time");
        } else {
            eprintln!("save clock unavailable: unsupported date");
        }
    }
    if a.iter().any(|s| s == "--window-work-trace") {
        use desktop_player::WindowMenuAction as A;
        use zomboid_engine::zombie::lua::ui_runtime::DrawCommand;
        let clock = world.clock.as_ref();
        let (_, dir, target) = scene
            .find_window_aux_fixture()
            .ok_or_else(|| anyhow::anyhow!("no window work fixture"))?;
        let (start, end) = target.span;
        let mut p = DesktopPlayer::new(
            &root,
            &scene,
            Player {
                x: start.0 as f32 + 0.5,
                y: start.1 as f32 + 0.5,
                z: start.2,
            },
            clock,
        )
        .map_err(anyhow::Error::msg)?;
        p.controller
            .player
            .base
            .set_forward_iso_direction(dir)
            .map_err(anyhow::Error::msg)?;
        p.seed_window_demo(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        for _ in 0..90 {
            p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                .map_err(anyhow::Error::msg)?;
        }
        let count = |p: &DesktopPlayer, name: &str| {
            let inv = &p.controller.player.inventory;
            inv.containers()[inv.root]
                .items
                .iter()
                .filter(|&&id| inv.items()[id].full_type == name)
                .count()
        };
        // Exercise the actual original ISContextMenu and callback before the sequence.
        let snapshot = p
            .inventory_snapshot(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        let mut ui = lua_inventory::LuaInventory::new(&root, (1280, 720), snapshot)
            .map_err(anyhow::Error::msg)?;
        ui.open_window_menu(&p, &scene, target, 100.0, 100.0)
            .map_err(anyhow::Error::msg)?;
        let mut label = None;
        for _ in 0..30 {
            let commands = ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?;
            label = commands.iter().find_map(|cmd| match cmd {
                DrawCommand::Text { text, position, .. }
                    if String::from_utf16_lossy(text) == "Add sheet" =>
                {
                    Some(*position)
                }
                _ => None,
            });
            if label.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        let pos =
            label.ok_or_else(|| anyhow::anyhow!("original window menu missing Add sheet label"))?;
        let (x, y) = (f64::from(pos[0]) + 3.0, f64::from(pos[1]) + 6.0);
        let mut selected = None;
        for event in [
            LuaMouseEvent::Move { x, y },
            LuaMouseEvent::Down { x, y, button: 0 },
            LuaMouseEvent::Up { x, y, button: 0 },
        ] {
            if let Some(action) = ui.window_menu_mouse(event).map_err(anyhow::Error::msg)? {
                selected = Some(action);
            }
        }
        anyhow::ensure!(
            selected
                == Some(lua_inventory::WorldMenuSelection::Window(
                    target,
                    A::AddSheet
                )),
            "original window menu selection mismatch {selected:?}"
        );
        println!("WINDOW WORK MENU OK");
        let mut current = target;
        for action in [
            A::AddSheet,
            A::ToggleCurtain,
            A::ToggleCurtain,
            A::RemoveSheet,
            A::Barricade,
            A::Barricade,
            A::Unbarricade,
            A::Unbarricade,
            A::Smash,
            A::RemoveGlass,
        ] {
            let before = current;
            let immediate = p
                .request_window_menu_action(&scene, before, action)
                .map_err(|e| anyhow::anyhow!("{action:?}: {e}"))?;
            let mut seen = 0;
            let mut clips = std::collections::BTreeSet::new();
            for tick in 0..600 {
                p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                    .map_err(|e| anyhow::anyhow!("{action:?} tick {tick}: {e}"))?;
                clips.extend(p.controller.active_window_aux_animations());
                clips.extend(p.controller.active_root_animations());
                let event = if tick == 0 && immediate.is_some() {
                    immediate.map(|m| (before, m))
                } else {
                    p.take_window_mutation().map_err(anyhow::Error::msg)?
                };
                if let Some((t, m)) = event {
                    anyhow::ensure!(t == before && seen == 0, "duplicate or incorrect event");
                    scene.mutate_window(t, m).map_err(anyhow::Error::msg)?;
                    p.complete_window_materials(&scene, clock)
                        .map_err(anyhow::Error::msg)?;
                    current = scene.observe_window(t).map_err(anyhow::Error::msg)?;
                    anyhow::ensure!(
                        t.mutation_observed(m, current),
                        "mutation acknowledgement mismatch {m:?}"
                    );
                    seen += 1;
                }
                if !p.window_action_busy() {
                    break;
                }
            }
            anyhow::ensure!(
                seen == 1 && !p.window_action_busy(),
                "{action:?} incomplete"
            );
            if current.barricade.is_some() {
                anyhow::ensure!(
                    scene.window_climb_span(current).is_err(),
                    "barricade did not block traversal"
                );
            }
            println!("WINDOW WORK {action:?} clips={clips:?} sheets={} planks={} nails={} target={current:?}",count(&p,"Base.Sheet"),count(&p,"Base.Plank"),count(&p,"Base.Nails"));
        }
        anyhow::ensure!(
            count(&p, "Base.Sheet") == 1
                && count(&p, "Base.Plank") == 2
                && count(&p, "Base.Nails") == 0,
            "materials mismatch"
        );
        anyhow::ensure!(
            current.smashed
                && current.glass_removed
                && current.health == 0
                && current.barricade.is_none()
                && current.curtain.is_none(),
            "final object state mismatch"
        );
        let injuries = p.controller.player.body_damage.body_parts[..4]
            .iter()
            .filter(|part| part.health < 100.0)
            .count();
        anyhow::ensure!(
            injuries == 1,
            "expected one initial glass injury, got {injuries}"
        );
        p.request_window_menu_action(&scene, current, A::Climb)
            .map_err(anyhow::Error::msg)?;
        for _ in 0..300 {
            p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                .map_err(anyhow::Error::msg)?;
            if !p.window_action_busy() {
                break;
            }
        }
        anyhow::ensure!(
            !p.window_action_busy() && p.collision.square() == Some(end),
            "cleared window traversal incomplete"
        );
        anyhow::ensure!(
            p.controller.player.body_damage.body_parts[..4]
                .iter()
                .filter(|part| part.health < 100.0)
                .count()
                == injuries,
            "clean traversal caused new arm injury"
        );
        if scene.has_floor_glass(end) {
            for _ in 0..30 {
                p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                    .map_err(anyhow::Error::msg)?;
            }
            anyhow::ensure!(
                p.controller.player.body_damage.body_parts[15..17]
                    .iter()
                    .all(|part| part.deep_wounded && part.have_glass),
                "barefoot floor glass wounds missing"
            );
            println!("WINDOW WORK FLOOR GLASS INJURY OK");
            let debris = scene
                .floor_glass_target(end)
                .map_err(anyhow::Error::msg)?
                .ok_or_else(|| anyhow::anyhow!("missing debris target"))?;
            // The original walkAdj admits the player's current square.
            ui.refresh(
                p.inventory_snapshot(&scene, clock)
                    .map_err(anyhow::Error::msg)?,
            )
            .map_err(anyhow::Error::msg)?;
            ui.open_floor_glass_menu(&p, &scene, debris, 100.0, 100.0)
                .map_err(anyhow::Error::msg)?;
            let mut label = None;
            for _ in 0..30 {
                let commands = ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?;
                label = commands.iter().find_map(|cmd| match cmd {
                    DrawCommand::Text { text, position, .. }
                        if String::from_utf16_lossy(text) == "Pick up broken glass" =>
                    {
                        Some(*position)
                    }
                    _ => None,
                });
                if label.is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            let pos =
                label.ok_or_else(|| anyhow::anyhow!("original floor glass menu missing label"))?;
            let (x, y) = (f64::from(pos[0]) + 3.0, f64::from(pos[1]) + 6.0);
            let mut selected = None;
            for event in [
                LuaMouseEvent::Move { x, y },
                LuaMouseEvent::Down { x, y, button: 0 },
                LuaMouseEvent::Up { x, y, button: 0 },
            ] {
                if let Some(action) = ui.window_menu_mouse(event).map_err(anyhow::Error::msg)? {
                    selected = Some(action);
                }
            }
            anyhow::ensure!(
                selected == Some(lua_inventory::WorldMenuSelection::FloorGlass(debris)),
                "floor glass menu selection mismatch {selected:?}"
            );
            p.request_floor_glass_pickup(&scene, debris)
                .map_err(anyhow::Error::msg)?;
            let mut seen = 0;
            let mut clips = std::collections::BTreeSet::new();
            for _ in 0..600 {
                p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                    .map_err(anyhow::Error::msg)?;
                clips.extend(p.controller.active_window_aux_animations());
                if let Some((t, item)) = p
                    .take_floor_glass_pickup(&scene, clock)
                    .map_err(anyhow::Error::msg)?
                {
                    anyhow::ensure!(t == debris && seen == 0, "incorrect pickup event");
                    scene.pickup_floor_glass(t).map_err(anyhow::Error::msg)?;
                    p.complete_floor_glass_pickup(&scene, clock, item)
                        .map_err(anyhow::Error::msg)?;
                    seen += 1;
                }
                if !p.window_action_busy() {
                    break;
                }
            }
            anyhow::ensure!(
                seen == 1 && count(&p, "Base.BrokenGlass") == 1 && !scene.has_floor_glass(end),
                "floor glass pickup incomplete"
            );
            anyhow::ensure!(
                clips.iter().any(|c| c.contains("Looting_Low")),
                "missing original low loot animation: {clips:?}"
            );
            println!("WINDOW WORK FLOOR GLASS PICKUP OK clips={clips:?}");
        }
        println!("WINDOW WORK TRACE OK");
        return Ok(());
    }
    if a.iter().any(|s| s == "--window-lock-trace") {
        use zomboid_engine::zombie::characters::stats::CharacterStat;
        let clock = world.clock.as_ref();
        // Exterior lock attempts must either succeed or jam the original lock.
        // Interior attempts on another locked window go straight to success.
        for exterior in [true, false] {
            let (_, dir, target) = scene
                .find_locked_window_fixture(false, exterior)
                .ok_or_else(|| anyhow::anyhow!("no locked window fixture exterior={exterior}"))?;
            let (start, _) = target.span;
            let spawn = Player {
                x: start.0 as f32 + 0.5,
                y: start.1 as f32 + 0.5,
                z: start.2,
            };
            let mut p =
                DesktopPlayer::new(&root, &scene, spawn, clock).map_err(anyhow::Error::msg)?;
            p.controller
                .player
                .base
                .set_forward_iso_direction(dir)
                .map_err(anyhow::Error::msg)?;
            for _ in 0..90 {
                p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                    .map_err(anyhow::Error::msg)?;
            }
            let before = p.controller.player.stats.get(CharacterStat::Endurance);
            p.update_context_key(&scene, true, true)
                .map_err(anyhow::Error::msg)?;
            p.update_context_key(&scene, false, true)
                .map_err(anyhow::Error::msg)?;
            anyhow::ensure!(
                p.controller.window_action_pending_or_active(),
                "locked window context not admitted"
            );
            let mut struggled = false;
            let mut event = None;
            for tick in 0..3000 {
                p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                    .map_err(|e| {
                        anyhow::anyhow!("locked window exterior={exterior} tick {tick}: {e}")
                    })?;
                struggled |= p
                    .controller
                    .active_root_animations()
                    .iter()
                    .any(|n| n == "Bob_WindowStruggleLoop");
                anyhow::ensure!(
                    p.controller.collision_ignore_span().is_none(),
                    "lock action disabled collision"
                );
                if let Some((actual, mutation)) =
                    p.take_window_mutation().map_err(anyhow::Error::msg)?
                {
                    anyhow::ensure!(
                        actual == target && event.is_none(),
                        "incorrect duplicate lock event"
                    );
                    scene
                        .mutate_window(actual, mutation)
                        .map_err(anyhow::Error::msg)?;
                    let expected = DesktopPlayer::expected_window_mutation(actual, mutation);
                    anyhow::ensure!(
                        scene.observe_window(expected).map_err(anyhow::Error::msg)? == expected,
                        "lock mutation not visible"
                    );
                    event = Some(mutation);
                    println!("WINDOW LOCK exterior={exterior} tick={tick} mutation={mutation:?} target={expected:?}");
                }
                if !p.controller.window_action_pending_or_active() {
                    break;
                }
            }
            anyhow::ensure!(
                !p.controller.window_action_pending_or_active() && event.is_some(),
                "lock action incomplete"
            );
            anyhow::ensure!(struggled == exterior, "unexpected lock struggle branch");
            if exterior {
                anyhow::ensure!(
                    p.controller.player.stats.get(CharacterStat::Endurance) < before,
                    "struggle did not exert"
                );
            } else {
                anyhow::ensure!(
                    event == Some(WindowMutation::Toggle { open: true }),
                    "interior lock did not open"
                );
            }
            if event == Some(WindowMutation::BreakLock) {
                // Permanent locks reject a long E, but short E still starts a fail action.
                for _ in 0..17 {
                    p.update_context_key(&scene, true, true)
                        .map_err(anyhow::Error::msg)?;
                    anyhow::ensure!(
                        !p.controller.window_action_pending_or_active(),
                        "held E accepted permanent lock"
                    );
                }
                p.update_context_key(&scene, false, true)
                    .map_err(anyhow::Error::msg)?;
                p.update_context_key(&scene, true, true)
                    .map_err(anyhow::Error::msg)?;
                p.update_context_key(&scene, false, true)
                    .map_err(anyhow::Error::msg)?;
                anyhow::ensure!(
                    p.controller.window_action_pending_or_active(),
                    "short E did not attempt permanent lock"
                );
                let mut failed = false;
                for tick in 0..300 {
                    p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                        .map_err(|e| anyhow::anyhow!("permanent lock tick {tick}: {e}"))?;
                    failed |= p
                        .controller
                        .active_root_animations()
                        .iter()
                        .any(|n| n == "Bob_WindowStruggle_Fail");
                    anyhow::ensure!(
                        p.take_window_mutation()
                            .map_err(anyhow::Error::msg)?
                            .is_none(),
                        "permanent lock mutated"
                    );
                    if !p.controller.window_action_pending_or_active() {
                        break;
                    }
                }
                anyhow::ensure!(
                    failed && !p.controller.window_action_pending_or_active(),
                    "permanent lock fail sequence incomplete"
                );
            }
        }
        println!("WINDOW LOCK TRACE OK");
        return Ok(());
    }
    if a.iter().any(|s| s == "--window-trace") {
        let clock = world.clock.as_ref();
        let (_, dir, target) = scene
            .find_window_fixture()
            .ok_or_else(|| anyhow::anyhow!("no supported ordinary window in resident map"))?;
        let (start, end) = target.span;
        let spawn = Player {
            x: start.0 as f32 + 0.5,
            y: start.1 as f32 + 0.5,
            z: start.2,
        };
        let mut p = DesktopPlayer::new(&root, &scene, spawn, clock).map_err(anyhow::Error::msg)?;
        p.controller
            .player
            .base
            .set_forward_iso_direction(dir)
            .map_err(anyhow::Error::msg)?;
        for _ in 0..90 {
            p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                .map_err(anyhow::Error::msg)?;
        }
        // Three short presses ensure both toggle directions and leave it open for climbing.
        let phases = if target.open {
            vec![false, true]
        } else {
            vec![true, false, true]
        };
        let ordinary_blocked = |scene: &Scene| {
            let mut m = Mover {
                x: start.0 as f32 + 0.5,
                y: start.1 as f32 + 0.5,
                z: start.2 as f32,
            };
            for _ in 0..12 {
                scene.move_character(
                    &mut m,
                    (end.0 - start.0) as f32 * 0.1,
                    (end.1 - start.1) as f32 * 0.1,
                );
            }
            scene.current_square(m.x, m.y, m.z) == Some(start)
        };
        anyhow::ensure!(
            ordinary_blocked(&scene),
            "window did not block ordinary movement"
        );
        let mut expected = target;
        for open in phases {
            anyhow::ensure!(
                scene.observe_window(expected).map_err(anyhow::Error::msg)? == expected,
                "fixture identity/state changed"
            );
            p.update_context_key(&scene, true, true)
                .map_err(anyhow::Error::msg)?;
            anyhow::ensure!(
                !p.update_context_key(&scene, false, true)
                    .map_err(anyhow::Error::msg)?,
                "unexpected door"
            );
            anyhow::ensure!(
                p.controller.window_action_pending_or_active(),
                "short press did not request toggle"
            );
            let mut mutations = 0;
            let mut saw_success = false;
            for tick in 0..300 {
                p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                    .map_err(|e| anyhow::anyhow!("window toggle {open} tick {tick}: {e}"))?;
                let clips = p.controller.active_root_animations();
                saw_success |= clips.iter().any(|n| {
                    n == if open {
                        "Bob_WindowStruggleSuccess"
                    } else {
                        "Bob_WindowCloseSuccess"
                    }
                });
                anyhow::ensure!(
                    p.controller.collision_ignore_span().is_none(),
                    "toggle disabled collision"
                );
                if let Some((event, mutation)) =
                    p.take_window_mutation().map_err(anyhow::Error::msg)?
                {
                    anyhow::ensure!(
                        event == expected
                            && mutation == (WindowMutation::Toggle { open })
                            && saw_success,
                        "incorrect mutation event"
                    );
                    scene
                        .mutate_window(event, mutation)
                        .map_err(anyhow::Error::msg)?;
                    expected = DesktopPlayer::expected_window_mutation(expected, mutation);
                    anyhow::ensure!(
                        scene.observe_window(expected).map_err(anyhow::Error::msg)? == expected,
                        "toggle not visible"
                    );
                    anyhow::ensure!(
                        ordinary_blocked(&scene),
                        "window toggle removed ordinary collision"
                    );
                    mutations += 1;
                    println!("WINDOW toggle open={open} tick={tick} target={expected:?}");
                }
                if !p.controller.window_action_pending_or_active() {
                    break;
                }
            }
            anyhow::ensure!(
                mutations == 1 && saw_success && !p.controller.window_action_pending_or_active(),
                "toggle incomplete"
            );
        }
        // Hold the actual context key to enter the climb path.
        for _ in 0..17 {
            anyhow::ensure!(
                !p.update_context_key(&scene, true, true)
                    .map_err(anyhow::Error::msg)?,
                "unexpected door during hold"
            );
            if p.controller.window_action_pending_or_active() {
                break;
            }
        }
        anyhow::ensure!(
            p.controller.window_action_pending_or_active(),
            "long press did not request climb"
        );
        p.update_context_key(&scene, false, true)
            .map_err(anyhow::Error::msg)?;
        let (mut saw_start, mut saw_end, mut crossed) = (false, false, false);
        for tick in 0..300 {
            p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                .map_err(|e| anyhow::anyhow!("window climb tick {tick}: {e}"))?;
            let clips = p.controller.active_root_animations();
            saw_start |= clips.iter().any(|n| n == "Bob_ClimbWindowStart");
            saw_end |= clips.iter().any(|n| n == "Bob_ClimbWindowEnd");
            crossed |= p.collision.square() == Some(end);
            anyhow::ensure!(
                matches!(p.collision.square(),Some(s) if s==start || s==end),
                "left window traversal span"
            );
            anyhow::ensure!(
                p.take_window_mutation()
                    .map_err(anyhow::Error::msg)?
                    .is_none(),
                "climb toggled window"
            );
            if !p.controller.window_action_pending_or_active() {
                break;
            }
        }
        anyhow::ensure!(
            saw_start
                && saw_end
                && crossed
                && p.collision.square() == Some(end)
                && !p.controller.window_action_pending_or_active()
                && p.controller.collision_ignore_span().is_none(),
            "window climb incomplete at {:?}",
            p.position()
        );
        println!("WINDOW TRACE OK {start:?} -> {end:?} at {:?}", p.position());
        return Ok(());
    }
    if a.iter().any(|s| s == "--fence-trace") {
        use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
        let clock = world.clock.as_ref();
        let (_, _, (start, end)) = scene
            .find_low_fence_fixture()
            .ok_or_else(|| anyhow::anyhow!("no supported low fence in resident map"))?;
        let spawn = Player {
            x: start.0 as f32 + 0.5,
            y: start.1 as f32 + 0.5,
            z: start.2,
        };
        let mut p = DesktopPlayer::new(&root, &scene, spawn, clock).map_err(anyhow::Error::msg)?;
        let dir = IsoDirections::from_angle_xy((end.0 - start.0) as f32, (end.1 - start.1) as f32);
        p.controller
            .player
            .base
            .set_forward_iso_direction(dir)
            .map_err(anyhow::Error::msg)?;
        for _ in 0..90 {
            p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                .map_err(anyhow::Error::msg)?;
        }
        anyhow::ensure!(
            scene
                .player_low_fence_context(p.position(), dir)
                .map_err(anyhow::Error::msg)?
                == Some((start, end)),
            "fixture context mismatch"
        );
        anyhow::ensure!(
            !p.update_context_key(&scene, true, true)
                .map_err(anyhow::Error::msg)?,
            "unexpected door fallback"
        );
        anyhow::ensure!(
            !p.update_context_key(&scene, false, true)
                .map_err(anyhow::Error::msg)?,
            "unexpected door fallback"
        );
        anyhow::ensure!(
            p.controller.fence_climb_pending_or_active(),
            "context did not initiate climb"
        );
        let mut saw_start = false;
        let mut saw_end = false;
        let mut reached = false;
        for tick in 0..300 {
            p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                .map_err(|e| anyhow::anyhow!("fence tick {tick}: {e}"))?;
            let clips = p.controller.active_root_animations();
            if !saw_start && clips.iter().any(|n| n == "Bob_VaultOver_Start") {
                println!("FENCE start tick={tick} at {:?}", p.position());
                saw_start = true;
            }
            if !saw_end && clips.iter().any(|n| n == "Bob_VaultOver_End") {
                println!("FENCE end tick={tick} at {:?}", p.position());
                saw_end = true;
            }
            reached |= p.collision.square() == Some(end);
            anyhow::ensure!(
                matches!(p.collision.square(),Some(s) if s==start || s==end),
                "left fence span: {:?}",
                p.position()
            );
            if !p.controller.fence_climb_pending_or_active() {
                break;
            }
        }
        anyhow::ensure!(
            saw_start
                && saw_end
                && reached
                && !p.controller.fence_climb_pending_or_active()
                && p.collision.square() == Some(end)
                && p.controller.collision_ignore_span().is_none(),
            "fence traversal incomplete at {:?}",
            p.position()
        );
        println!("FENCE TRACE OK {start:?} -> {end:?} at {:?}", p.position());
        return Ok(());
    }
    if a.iter().any(|s| s == "--aim-trace") {
        let clock = world.clock.as_ref();
        let mut p =
            DesktopPlayer::new(&root, &scene, world.player, clock).map_err(anyhow::Error::msg)?;
        let viewport = (1280, 720);
        for (label, keys, direction, crouch, sneaking, expected) in [
            ("north", [false; 4], Some((0.0, -4.0)), false, false, "aim"),
            (
                "west-strafe",
                [true, false, true, false],
                Some((0.0, -4.0)),
                false,
                false,
                "strafe",
            ),
            (
                "turn-east",
                [false; 4],
                Some((4.0, 0.0)),
                false,
                false,
                "aim",
            ),
            ("sneak-aim", [false; 4], Some((4.0, 0.0)), true, true, "aim"),
            (
                "sneak-strafe",
                [false, true, false, true],
                Some((4.0, 0.0)),
                false,
                true,
                "strafe",
            ),
            ("release", [false; 4], None, false, true, "idle"),
            ("stand", [false; 4], None, true, false, "idle"),
        ] {
            let before = p.position();
            for tick in 0..90 {
                let pos = p.position();
                let feet = iso(pos.x, pos.y, 0);
                let mut frame_cam = cam;
                frame_cam.center = [feet[0], feet[1] - pos.z * LEVEL_PX as f32 - CAM_OVER_FEET];
                let aim = direction.map(|(dx, dy)| {
                    let target = iso(pos.x + dx, pos.y + dy, 0);
                    let world = [target[0], target[1] - (pos.z + 0.495) * LEVEL_PX as f32];
                    let cursor = [
                        (viewport.0 as f32 * 0.5
                            + (world[0] - frame_cam.center[0]) * frame_cam.zoom)
                            as f64,
                        (viewport.1 as f32 * 0.5
                            + (world[1] - frame_cam.center[1]) * frame_cam.zoom)
                            as f64,
                    ];
                    desktop_aim_vector(frame_cam, viewport, cursor, pos)
                });
                p.tick_with_controls(&scene, keys, false, false, crouch, aim, clock, |_, _| {})
                    .map_err(|e| anyhow::anyhow!("{label} tick {tick}: {e}"))?;
                anyhow::ensure!(
                    p.controller.player.sneaking == sneaking,
                    "{label}: sneak toggle"
                );
                if tick >= 60 {
                    anyhow::ensure!(
                        p.controller.player.aiming == aim.is_some(),
                        "{label}: aim state"
                    );
                    if let Some(v) = aim {
                        let f = p.controller.player.base.forward_direction;
                        anyhow::ensure!(
                            f.x * v.x + f.y * v.y > 0.999,
                            "{label}: aim direction {f:?} != {v:?}"
                        );
                    }
                }
            }
            anyhow::ensure!(
                p.controller.action_state() == expected,
                "{label}: state {}",
                p.controller.action_state()
            );
            if expected == "strafe" {
                anyhow::ensure!(
                    p.controller
                        .player
                        .action_context
                        .get_child_state_names()
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case("aim-strafe")),
                    "{label}: missing aim-strafe layer"
                );
            }
            let pos = p.position();
            let facing = p.controller.player.base.forward_direction;
            println!("AIM {label}: root={expected} sneak={sneaking} facing=({:.6},{:.6}) delta=({:.6},{:.6}) clips={:?}", facing.x,facing.y,pos.x-before.x,pos.y-before.y,p.controller.active_root_animations());
            anyhow::ensure!(
                p.palette().map_err(anyhow::Error::msg)?.len() == 35,
                "{label}: missing skin palette"
            );
        }
        println!("AIM TRACE OK");
        return Ok(());
    }
    if a.iter().any(|s| s == "--sneak-trace") {
        let clock = world.clock.as_ref();
        let mut p =
            DesktopPlayer::new(&root, &scene, world.player, clock).map_err(anyhow::Error::msg)?;
        // Exercise the same raw keyboard sampler as the interactive window.
        // Held C must not retrigger the toggle on each fixed step.
        for (label, keys, run, crouch, expected_sneak, expected_state, clip) in [
            ("press", [false; 4], false, true, true, "idle", "idle"),
            (
                "hold",
                [true, false, true, false],
                false,
                true,
                true,
                "movement",
                "walk",
            ),
            (
                "release",
                [true, false, true, false],
                true,
                false,
                true,
                "run",
                "run",
            ),
            ("stop", [false; 4], false, false, true, "idle", "idle"),
            ("toggle-off", [false; 4], false, true, false, "idle", "idle"),
            (
                "standing-walk",
                [true, false, true, false],
                false,
                false,
                false,
                "movement",
                "walk",
            ),
        ] {
            let mut clips = std::collections::BTreeSet::new();
            let before = p.position();
            for _ in 0..90 {
                p.tick_with_crouch(&scene, keys, run, false, crouch, clock, |_, _| {})
                    .map_err(anyhow::Error::msg)?;
                anyhow::ensure!(
                    p.controller.player.sneaking == expected_sneak,
                    "{label}: incorrect crouch toggle"
                );
                clips.extend(p.controller.active_root_animations());
            }
            let actual = p.controller.active_root_animations();
            anyhow::ensure!(
                p.controller.action_state() == expected_state,
                "{label}: state {}",
                p.controller.action_state()
            );
            anyhow::ensure!(
                actual.iter().any(|name| {
                    let name = name.to_ascii_lowercase();
                    name.contains(clip) && name.contains("sneak") == expected_sneak
                }),
                "{label}: wrong active clips {actual:?}; seen {clips:?}"
            );
            let pos = p.position();
            let covered = scene
                .player_near_wall_sneak_bonus(
                    p.collision
                        .square()
                        .ok_or_else(|| anyhow::anyhow!("missing square"))?,
                )
                .map_err(anyhow::Error::msg)?
                > 1.0;
            // The controller samples cover before resolving deferred movement;
            // stationary phases must agree with the exact current square.
            if keys == [false; 4] {
                anyhow::ensure!(
                    p.controller.player.near_wall_crouching == (expected_sneak && covered),
                    "{label}: cover state mismatch"
                );
            }
            anyhow::ensure!(
                p.palette().map_err(anyhow::Error::msg)?.len() == 35,
                "{label}: missing Human skin palette"
            );
            println!("SNEAK {label}: state={expected_state} sneaking={expected_sneak} cover={} clips={actual:?} delta=({:.6},{:.6})",
                p.controller.player.near_wall_crouching, pos.x-before.x, pos.y-before.y);
        }
        println!("SNEAK TRACE OK");
        return Ok(());
    }
    if a.iter().any(|s| s == "--climb-trace") {
        return player_climb_trace::run(&root, &scene, world.clock.as_ref());
    }
    if a.iter().any(|s| s == "--fall-trace") {
        return player_fall_trace::run(&root, &scene, world.clock.as_ref());
    }
    if a.iter().any(|s| s == "--melee-trace") {
        return player_melee_trace::run(&root, &scene, world.clock.as_ref());
    }
    if a.iter().any(|s| s == "--shove-trace") {
        return player_shove_trace::run(&root, &scene, world.clock.as_ref());
    }
    if a.iter().any(|s| s == "--collision-trace") {
        return player_collision_trace::run(&root, &scene, world.clock.as_ref());
    }
    if a.iter().any(|s| s == "--controls-trace") {
        return desktop_controls_trace(&root, &scene, world.player, world.clock.as_ref());
    }
    if a.iter().any(|s| s == "--continue-trace") {
        let dir = save_dir
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("Continue has no save"))?;
        let state = scene
            .state
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Continue has no engine world"))?;
        let player = zomboid_engine::zombie::characters::iso_player::player_db::load_saved_player(
            &root,
            &dir.join("players.db"),
            1,
            &state.world.scripts,
        )
        .map_err(anyhow::Error::msg)?;
        let desc = player
            .character
            .descriptor
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Continue has no character descriptor"))?;
        let (appearance, worn) =
            zomboid_engine::zombie::lua::character_spawn::SelectedCharacter::from_saved_player(
                &root,
                &player,
                &state.world.scripts,
            )
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            (world.player.x - player.character.moving.x).abs() < 0.001
                && (world.player.y - player.character.moving.y).abs() < 0.001
                && (world.player.z as f32 - player.character.moving.z).abs() < 0.001,
            "Continue position differs from IsoPlayer.save"
        );
        // The scene's player itself, as the window makes it: the saved visuals and worn clothes must compose.
        let clothes = DesktopPlayer::from_world(
            &root,
            &scene,
            world.player,
            world.clock.as_ref(),
            None,
            saved.as_ref().zip(Some(dir)),
            None,
        )
        .map_err(anyhow::Error::msg)?
        .outfit_omitted
        .clone();
        anyhow::ensure!(clothes.is_empty(), "Continue leaves out {clothes:?}");
        println!(
            "CONTINUE name={} {} female={} profession={} traits={} skin={} hair={:?} clothing={} worn={} x={:.6} y={:.6} z={:.6}",
            desc.forename,
            desc.surname,
            desc.female,
            desc.profession,
            player.character.traits.known_traits.len(),
            appearance.skin_texture,
            appearance.hair.as_ref().map(|hair| &hair.model),
            appearance.clothing.len(),
            worn.len(),
            world.player.x,
            world.player.y,
            world.player.z
        );
        return Ok(());
    }
    if a.iter().any(|s| s == "--sound-trace") {
        return sound_trace::sound_trace(&root, &mut scene, &mut world, save_dir.as_deref())
            .map_err(anyhow::Error::msg);
    }
    if a.iter().any(|s| s == "--player-trace") {
        let mut p = DesktopPlayer::new_with_character(
            &root,
            &scene,
            world.player,
            world.clock.as_ref(),
            selected_character.as_ref(),
        )
        .map_err(anyhow::Error::msg)?;
        if let Some(c) = &selected_character {
            p.refresh_inventory(&scene, world.clock.as_ref())
                .map_err(anyhow::Error::msg)?;
            let snap = p
                .inventory_snapshot(&scene, world.clock.as_ref())
                .map_err(anyhow::Error::msg)?;
            let mut ui = lua_inventory::LuaInventory::new(&root, (1280, 720), snap)
                .map_err(anyhow::Error::msg)?;
            ui.set_inventory_visible(true).map_err(anyhow::Error::msg)?;
            let draws = ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?;
            anyhow::ensure!(!draws.is_empty(), "empty inventory");
            let first = ui.navigate(Some(false), 1).map_err(anyhow::Error::msg)?;
            let second = ui.navigate(None, 1).map_err(anyhow::Error::msg)?;
            anyhow::ensure!((first, second) == (1, 2), "inventory rows {first} {second}");
            let loot = ui.navigate(Some(true), 0).map_err(anyhow::Error::msg)?;
            anyhow::ensure!(
                ui.navigate(Some(false), 0).map_err(anyhow::Error::msg)? == 2,
                "inventory lost selection"
            );
            println!("PLAYER navigation {first} {second} loot={loot} return=2");
            println!(
                "PLAYER perks={:?} inventory={:?} draws={}",
                p.controller.player.xp.perk_list,
                p.inventory_ui.lines(&p.controller.player),
                draws.len()
            );
            ui.set_inventory_visible(false)
                .map_err(anyhow::Error::msg)?;
            println!(
                "PLAYER character {} {} female={} traits={} square={:.1} {:.1} {}",
                c.descriptor.forename,
                c.descriptor.surname,
                c.descriptor.female,
                c.traits.len(),
                world.player.x,
                world.player.y,
                world.player.z
            );
        }
        for (name, keys, run, sprint) in [
            ("idle", [false; 4], false, false),
            ("walk", [true, false, true, false], false, false),
            ("run", [true, false, true, false], true, false),
            ("sprint", [true, false, true, false], true, true),
            ("turn", [true, false, false, false], false, false),
            ("idle", [false; 4], false, false),
        ] {
            for _ in 0..30 {
                p.tick(&scene, keys, run, sprint, world.clock.as_ref(), |_, _| {})
                    .map_err(anyhow::Error::msg)?;
            }
            let pos = p.position();
            use zomboid_engine::zombie::{
                characters::stats::CharacterStat, scripting::objects::moodle_type::MoodleType,
            };
            println!("PLAYER {name} state={} x={:.6} y={:.6} z={:.6} angle={:.6} bones={} collided={} endurance={:.6} endurance_moodle={} hunger={:.6} thirst={:.6} fatigue={:.6} needs_moodles={}/{}/{}",
                p.controller.action_state(),pos.x,pos.y,pos.z,p.angle(),p.palette().map_err(anyhow::Error::msg)?.len(),p.collision.collided(),
                p.controller.player.stats.get(CharacterStat::Endurance),
                p.controller.player.moodles.get_moodle_level(MoodleType::Endurance),
                p.controller.player.stats.get(CharacterStat::Hunger),
                p.controller.player.stats.get(CharacterStat::Thirst),
                p.controller.player.stats.get(CharacterStat::Fatigue),
                p.controller.player.moodles.get_moodle_level(MoodleType::Hungry),
                p.controller.player.moodles.get_moodle_level(MoodleType::Thirst),
                p.controller.player.moodles.get_moodle_level(MoodleType::Tired));
        }
        use zomboid_engine::zombie::{
            characters::stats::CharacterStat, scripting::objects::moodle_type::MoodleType,
        };
        for (stat, moodle, value) in [
            (CharacterStat::Hunger, MoodleType::Hungry, 0.46),
            (CharacterStat::Thirst, MoodleType::Thirst, 0.71),
            (CharacterStat::Fatigue, MoodleType::Tired, 0.81),
        ] {
            anyhow::ensure!(
                p.controller.player.stats.get(stat) > 0.0,
                "awake needs did not advance: {stat:?}"
            );
            p.controller.player.stats.set(stat, value);
            anyhow::ensure!(
                p.controller.player.moodles.get_moodle_level(moodle) < 3,
                "unexpected initial moodle"
            );
        }
        let capacity = p.controller.player.max_weight;
        p.tick(
            &scene,
            [false; 4],
            false,
            false,
            world.clock.as_ref(),
            |_, _| {},
        )
        .map_err(anyhow::Error::msg)?;
        for moodle in [MoodleType::Hungry, MoodleType::Thirst, MoodleType::Tired] {
            anyhow::ensure!(
                p.controller.player.moodles.get_moodle_level(moodle) == 3,
                "awake needs moodle not updated: {moodle:?}"
            );
        }
        anyhow::ensure!(
            p.controller.player.max_weight == (capacity - 4).max(0),
            "hunger/thirst capacity reduction missing"
        );
        println!("PLAYER needs thresholds and carrying strength OK");
        if selected_character.is_some() {
            let dir = save_dir
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("new-game save missing"))?;
            let state = scene
                .state
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("new-game engine state missing"))?;
            let pos = p.position();
            new_game_save::write_player(
                &root,
                dir,
                &state.world.scripts,
                &state.world.meta_grid,
                &p,
            )
            .map_err(anyhow::Error::msg)?;
            println!(
                "NEW GAME SAVED x={:.6} y={:.6} z={:.6}",
                pos.x, pos.y, pos.z
            );
        }
        return Ok(());
    }
    if a.iter().any(|s| s == "--inventory-trace") {
        anyhow::ensure!(
            save_dir.is_none(),
            "inventory trace uses an explicit fresh-world fixture, not a save"
        );
        let mut p = DesktopPlayer::new(&root, &scene, world.player, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        p.configure_inventory(None, true)
            .map_err(anyhow::Error::msg)?;
        p.refresh_inventory(&scene, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        use zomboid_engine::zombie::{
            characters::player_inventory::TransferOutcome,
            scripting::objects::moodle_type::MoodleType,
        };
        p.select_inventory_column(true);
        for _ in 0..64 {
            let result = p.transfer_inventory(&scene, world.clock.as_ref());
            match result {
                Ok(TransferOutcome::Moved) => {}
                _ => break,
            }
        }
        for _ in 0..30 {
            p.tick(
                &scene,
                [false; 4],
                false,
                false,
                world.clock.as_ref(),
                |_, _| {},
            )
            .map_err(anyhow::Error::msg)?;
        }
        let inventory = &p.controller.player.inventory;
        let carried = inventory
            .current_carry_weight()
            .map_err(anyhow::Error::msg)?;
        let count = inventory.containers()[inventory.root].items.len();
        let level = p
            .controller
            .player
            .moodles
            .get_moodle_level(MoodleType::HeavyLoad);
        println!(
            "INVENTORY take count={count} weight={carried} max={} heavy={level}",
            p.controller.player.max_weight
        );
        anyhow::ensure!(
            count > 0 && level > 0,
            "fixture must exercise overburdened inventory"
        );
        p.select_inventory_column(false);
        for _ in 0..count {
            anyhow::ensure!(
                p.transfer_inventory(&scene, world.clock.as_ref())
                    .map_err(anyhow::Error::msg)?
                    == TransferOutcome::Moved,
                "return transfer did not move item"
            );
        }
        for _ in 0..30 {
            p.tick(
                &scene,
                [false; 4],
                false,
                false,
                world.clock.as_ref(),
                |_, _| {},
            )
            .map_err(anyhow::Error::msg)?;
        }
        let inventory = &p.controller.player.inventory;
        anyhow::ensure!(
            inventory.containers()[inventory.root].items.is_empty()
                && inventory
                    .current_carry_weight()
                    .map_err(anyhow::Error::msg)?
                    == 0.0,
            "returned items still carried"
        );
        anyhow::ensure!(
            p.controller
                .player
                .moodles
                .get_moodle_level(MoodleType::HeavyLoad)
                == 0,
            "heavy load did not clear"
        );
        println!("INVENTORY return count=0 weight=0 heavy=0");
        return Ok(());
    }
    if a.iter().any(|s| s == "--drink-trace") {
        use zomboid_engine::zombie::{
            characters::stats::CharacterStat, lua::ui_runtime::DrawCommand,
        };
        anyhow::ensure!(save_dir.is_none(), "drink trace requires a fresh world");
        let clock = world.clock.as_ref();
        let mut p =
            DesktopPlayer::new(&root, &scene, world.player, clock).map_err(anyhow::Error::msg)?;
        p.set_auto_drink(false);
        p.seed_water_demo(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        p.controller.player.stats.set(CharacterStat::Thirst, 0.8);
        let snapshot = p
            .inventory_snapshot(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        let initial = snapshot
            .items
            .iter()
            .find(|i| i.full_type == "Base.CanteenMilitaryFull")
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing canteen"))?;
        let handle = initial.handle;
        let mut ui = lua_inventory::LuaInventory::new(&root, (1280, 720), snapshot)
            .map_err(anyhow::Error::msg)?;
        let labels = |commands: &[DrawCommand]| -> Vec<(String, [f32; 2])> {
            commands
                .iter()
                .filter_map(|c| match c {
                    DrawCommand::Text { text, position, .. } => {
                        Some((String::from_utf16_lossy(text), *position))
                    }
                    _ => None,
                })
                .collect()
        };
        let select = |ui: &mut lua_inventory::LuaInventory,
                      p: &mut DesktopPlayer,
                      portion: &str|
         -> anyhow::Result<()> {
            let rows = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
            let (_, pos) = rows
                .iter()
                .find(|(label, pos)| pos[0] < 640.0 && label == "Water (Canteen)")
                .ok_or_else(|| anyhow::anyhow!("water row missing: {rows:?}"))?;
            let (x, y) = (f64::from(pos[0]) + 2.0, f64::from(pos[1]) + 2.0);
            for event in [
                LuaMouseEvent::Move { x, y },
                LuaMouseEvent::Down { x, y, button: 1 },
                LuaMouseEvent::Up { x, y, button: 1 },
            ] {
                ui.mouse(event, p, &scene, clock)
                    .map_err(anyhow::Error::msg)?;
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
            let menu = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
            let (_, pos) = menu
                .iter()
                .find(|(label, _)| label == "Drink")
                .ok_or_else(|| anyhow::anyhow!("no Drink option: {menu:?}"))?;
            let (x, y) = (f64::from(pos[0]) + 2.0, f64::from(pos[1]) + 2.0);
            ui.mouse(LuaMouseEvent::Move { x, y }, p, &scene, clock)
                .map_err(anyhow::Error::msg)?;
            std::thread::sleep(std::time::Duration::from_millis(150));
            let menu = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
            let (_, pos) = menu
                .iter()
                .find(|(label, _)| label == portion)
                .ok_or_else(|| anyhow::anyhow!("no {portion} option: {menu:?}"))?;
            let (x, y) = (f64::from(pos[0]) + 2.0, f64::from(pos[1]) + 2.0);
            for event in [
                LuaMouseEvent::Move { x, y },
                LuaMouseEvent::Down { x, y, button: 0 },
                LuaMouseEvent::Up { x, y, button: 0 },
            ] {
                ui.mouse(event, p, &scene, clock)
                    .map_err(anyhow::Error::msg)?;
            }
            anyhow::ensure!(
                ui.timed_action_active(),
                "Drink submenu did not start original action"
            );
            Ok(())
        };
        let amount = |p: &mut DesktopPlayer| -> anyhow::Result<f32> {
            let snap = p
                .inventory_snapshot(&scene, clock)
                .map_err(anyhow::Error::msg)?;
            let it = snap
                .items
                .iter()
                .find(|i| i.handle == handle)
                .ok_or_else(|| anyhow::anyhow!("canteen identity lost"))?;
            Ok(it
                .fluid
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("canteen fluid lost"))?
                .amount)
        };
        let start = amount(&mut p)?;
        select(&mut ui, &mut p, "1/2")?;
        ui.tick(&mut p, &scene, clock, true)
            .map_err(anyhow::Error::msg)?;
        let partial = amount(&mut p)?;
        anyhow::ensure!(
            ui.timed_action_active() && partial < start && partial > start * 0.5,
            "drinking is not gradual or walking cancelled"
        );
        for _ in 0..2000 {
            if !ui.timed_action_active() {
                break;
            }
            ui.tick(&mut p, &scene, clock, false)
                .map_err(anyhow::Error::msg)?;
        }
        let half = amount(&mut p)?;
        anyhow::ensure!(
            !ui.timed_action_active() && (half - start * 0.5).abs() < 0.0001,
            "half amount {half}"
        );
        anyhow::ensure!(
            (p.controller.player.stats.get(CharacterStat::Thirst) - (0.8 - start * 0.25)).abs()
                < 0.0001,
            "half thirst mismatch"
        );
        println!(
            "DRINK original half menu: {start} -> {half}, thirst={}",
            p.controller.player.stats.get(CharacterStat::Thirst)
        );
        select(&mut ui, &mut p, "1/4")?;
        for _ in 0..20 {
            ui.tick(&mut p, &scene, clock, false)
                .map_err(anyhow::Error::msg)?;
        }
        let before_run = amount(&mut p)?;
        p.tick(
            &scene,
            [true, false, false, false],
            true,
            false,
            clock,
            |_, _| {},
        )
        .map_err(anyhow::Error::msg)?;
        ui.tick(&mut p, &scene, clock, true)
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            !ui.timed_action_active() && before_run < half && amount(&mut p)? == before_run,
            "run cancellation mismatch"
        );
        println!("DRINK partial running cancellation OK");
        p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
            .map_err(anyhow::Error::msg)?;
        p.controller.player.stats.set(CharacterStat::Thirst, 0.8);
        ui.refresh(
            p.inventory_snapshot(&scene, clock)
                .map_err(anyhow::Error::msg)?,
        )
        .map_err(anyhow::Error::msg)?;
        select(&mut ui, &mut p, "All")?;
        for _ in 0..2000 {
            if !ui.timed_action_active() {
                break;
            }
            ui.tick(&mut p, &scene, clock, false)
                .map_err(anyhow::Error::msg)?;
        }
        anyhow::ensure!(
            !ui.timed_action_active() && amount(&mut p)? == 0.0,
            "empty canteen not retained"
        );
        let rows = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
        anyhow::ensure!(
            rows.iter().any(|(label, _)| label == "Empty Canteen"),
            "empty name not updated: {rows:?}"
        );
        println!("DRINK empty container identity and UI name OK");
        p.seed_water_demo(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        p.controller.player.stats.set(CharacterStat::Thirst, 0.2);
        p.set_auto_drink(true);
        p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
            .map_err(anyhow::Error::msg)?;
        let snap = p
            .inventory_snapshot(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        let remaining = snap
            .items
            .iter()
            .find(|i| i.handle != handle && i.full_type == "Base.CanteenMilitaryFull")
            .and_then(|i| i.fluid.as_ref())
            .ok_or_else(|| anyhow::anyhow!("auto drink fixture missing"))?
            .amount;
        anyhow::ensure!(
            p.controller.player.stats.get(CharacterStat::Thirst) < 0.0001
                && remaining > 0.49
                && remaining < 0.51,
            "autoDrink failed: {remaining}"
        );
        println!("DRINK original autoDrink after thirst: remaining={remaining}");
        println!("DRINK TRACE OK");
        return Ok(());
    }
    if a.iter().any(|s| s == "--equipment-trace") {
        use zomboid_engine::zombie::lua::ui_runtime::DrawCommand;
        anyhow::ensure!(save_dir.is_none(), "equipment trace requires a fresh world");
        let clock = world.clock.as_ref();
        let mut p =
            DesktopPlayer::new(&root, &scene, world.player, clock).map_err(anyhow::Error::msg)?;
        p.seed_equipment_demo(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        let snapshot = p
            .inventory_snapshot(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        let item = |name: &str| {
            snapshot
                .items
                .iter()
                .find(|i| i.full_type == name)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("missing {name}"))
        };
        let hammer = item("Base.Hammer")?;
        let crowbar = item("Base.Crowbar")?;
        let glasses = item("Base.Glasses_Aviators")?;
        let weight = p
            .controller
            .player
            .inventory
            .current_carry_weight()
            .map_err(anyhow::Error::msg)?;
        let mut ui = lua_inventory::LuaInventory::new(&root, (1280, 720), snapshot)
            .map_err(anyhow::Error::msg)?;
        let labels = |commands: &[DrawCommand]| -> Vec<(String, [f32; 2])> {
            commands
                .iter()
                .filter_map(|cmd| match cmd {
                    DrawCommand::Text { text, position, .. } => {
                        Some((String::from_utf16_lossy(text), *position))
                    }
                    _ => None,
                })
                .collect()
        };
        let select = |ui: &mut lua_inventory::LuaInventory,
                      p: &mut DesktopPlayer,
                      name: &str,
                      option: &str|
         -> anyhow::Result<()> {
            let rows = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
            let (_, pos) = rows
                .iter()
                .find(|(label, pos)| pos[0] < 640.0 && label == name)
                .ok_or_else(|| anyhow::anyhow!("equipment row {name}: {rows:?}"))?;
            let (x, y) = (f64::from(pos[0]) + 2., f64::from(pos[1]) + 2.);
            for event in [
                LuaMouseEvent::Move { x, y },
                LuaMouseEvent::Down { x, y, button: 1 },
                LuaMouseEvent::Up { x, y, button: 1 },
            ] {
                ui.mouse(event, p, &scene, clock)
                    .map_err(anyhow::Error::msg)?;
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
            let menu = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
            let (_, pos) = menu
                .iter()
                .find(|(label, _)| label.eq_ignore_ascii_case(option))
                .ok_or_else(|| anyhow::anyhow!("missing option {option}: {menu:?}"))?;
            let (x, y) = (f64::from(pos[0]) + 2., f64::from(pos[1]) + 2.);
            for event in [
                LuaMouseEvent::Move { x, y },
                LuaMouseEvent::Down { x, y, button: 0 },
                LuaMouseEvent::Up { x, y, button: 0 },
            ] {
                ui.mouse(event, p, &scene, clock)
                    .map_err(anyhow::Error::msg)?;
            }
            anyhow::ensure!(ui.timed_action_active(), "action {option} did not start");
            Ok(())
        };
        let complete =
            |ui: &mut lua_inventory::LuaInventory, p: &mut DesktopPlayer| -> anyhow::Result<()> {
                for _ in 0..500 {
                    if !ui.timed_action_active() {
                        break;
                    }
                    p.controller.set_inventory_action(ui.equipment_animation());
                    p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
                        .map_err(anyhow::Error::msg)?;
                    ui.tick(p, &scene, clock, false)
                        .map_err(anyhow::Error::msg)?;
                }
                p.controller.set_inventory_action(None);
                anyhow::ensure!(!ui.timed_action_active(), "equipment action timed out");
                Ok(())
            };
        // Exercise a held weapon while the glasses remain worn, as in the
        // interactive equipment demo. The optional offscreen check uses the
        // same GPU draw path as the desktop window.
        select(&mut ui, &mut p, &glasses.name, "Wear")?;
        complete(&mut ui, &mut p)?;
        anyhow::ensure!(
            p.controller
                .player
                .inventory
                .equipment()
                .worn()
                .iter()
                .any(|w| w.item == glasses.handle),
            "wear mismatch"
        );
        println!("EQUIPMENT WEAR OK");
        select(&mut ui, &mut p, &hammer.name, "Equip Primary")?;
        anyhow::ensure!(
            p.controller
                .player
                .inventory
                .equipment()
                .primary()
                .is_none(),
            "equip happened before completion"
        );
        complete(&mut ui, &mut p)?;
        anyhow::ensure!(
            p.controller.player.inventory.equipment().primary() == Some(hammer.handle),
            "primary mismatch"
        );
        let after = p
            .controller
            .player
            .inventory
            .current_carry_weight()
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(after < weight, "equipped weight did not decrease");
        println!("EQUIPMENT PRIMARY OK {weight} -> {after}");
        if a.iter().any(|s| s == "--equipment-trace-render") {
            screenshot(
                &root,
                None,
                &scene,
                cam,
                (1280, 720),
                None,
                Some(&mut p),
                false,
                hud_bridge::HudOptions::default(),
                None,
                None,
                Vec::new(),
                "target/equipment-hammer-glasses.png",
                !a.iter().any(|s| s == "--direct-depth"),
            )?;
            println!("EQUIPMENT HAMMER RENDER OK");
        }
        select(&mut ui, &mut p, &crowbar.name, "Equip in Both Hands")?;
        complete(&mut ui, &mut p)?;
        anyhow::ensure!(
            p.controller.player.inventory.equipment().primary() == Some(crowbar.handle)
                && p.controller.player.inventory.equipment().secondary() == Some(crowbar.handle),
            "both hands mismatch"
        );
        println!("EQUIPMENT BOTH HANDS OK");
        if a.iter().any(|s| s == "--equipment-trace-render") {
            screenshot(
                &root,
                None,
                &scene,
                cam,
                (1280, 720),
                None,
                Some(&mut p),
                false,
                hud_bridge::HudOptions::default(),
                None,
                None,
                Vec::new(),
                "target/equipment-crowbar-glasses.png",
                !a.iter().any(|s| s == "--direct-depth"),
            )?;
            println!("EQUIPMENT CROWBAR RENDER OK");
        }
        select(&mut ui, &mut p, &crowbar.name, "Unequip")?;
        complete(&mut ui, &mut p)?;
        anyhow::ensure!(
            p.controller
                .player
                .inventory
                .equipment()
                .primary()
                .is_none()
                && p.controller
                    .player
                    .inventory
                    .equipment()
                    .secondary()
                    .is_none(),
            "unequip mismatch"
        );
        select(&mut ui, &mut p, &glasses.name, "Unequip")?;
        complete(&mut ui, &mut p)?;
        anyhow::ensure!(
            p.controller.player.inventory.equipment().worn().is_empty(),
            "remove mismatch"
        );
        println!("EQUIPMENT TRACE OK");
        return Ok(());
    }
    if a.iter().any(|s| s == "--food-trace") {
        use zomboid_engine::zombie::{
            characters::stats::CharacterStat, lua::ui_runtime::DrawCommand,
            scripting::objects::moodle_type::MoodleType,
        };
        anyhow::ensure!(save_dir.is_none(), "food trace requires a fresh world");
        let clock = world.clock.as_ref();
        let mut p =
            DesktopPlayer::new(&root, &scene, world.player, clock).map_err(anyhow::Error::msg)?;
        p.seed_food_demo(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        p.controller.player.stats.set(CharacterStat::Hunger, 0.8);
        let snapshot = p
            .inventory_snapshot(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        let chocolate = snapshot
            .items
            .iter()
            .find(|i| i.full_type == "Base.Chocolate")
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing chocolate"))?;
        let crisps = snapshot
            .items
            .iter()
            .find(|i| i.full_type == "Base.Crisps")
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing crisps"))?;
        let granola = snapshot
            .items
            .iter()
            .find(|i| i.full_type == "Base.GranolaBar")
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing granola"))?;
        let mut ui = lua_inventory::LuaInventory::new(&root, (1280, 720), snapshot)
            .map_err(anyhow::Error::msg)?;
        let labels = |commands: &[DrawCommand]| -> Vec<(String, [f32; 2])> {
            commands
                .iter()
                .filter_map(|cmd| match cmd {
                    DrawCommand::Text { text, position, .. } => {
                        Some((String::from_utf16_lossy(text), *position))
                    }
                    _ => None,
                })
                .collect()
        };
        let select = |ui: &mut lua_inventory::LuaInventory,
                      p: &mut DesktopPlayer,
                      name: &str,
                      portion: &str|
         -> anyhow::Result<()> {
            let rows = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
            let (_, pos) = rows
                .iter()
                .find(|(label, pos)| pos[0] < 640.0 && label == name)
                .ok_or_else(|| anyhow::anyhow!("food row {name}: {rows:?}"))?;
            let (x, y) = (f64::from(pos[0]) + 2.0, f64::from(pos[1]) + 2.0);
            for event in [
                LuaMouseEvent::Move { x, y },
                LuaMouseEvent::Down { x, y, button: 1 },
                LuaMouseEvent::Up { x, y, button: 1 },
            ] {
                ui.mouse(event, p, &scene, clock)
                    .map_err(anyhow::Error::msg)?;
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
            let menu = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
            let (_, pos) = menu
                .iter()
                .find(|(label, _)| label == "Eat")
                .ok_or_else(|| anyhow::anyhow!("no Eat option: {menu:?}"))?;
            let (x, y) = (f64::from(pos[0]) + 2.0, f64::from(pos[1]) + 2.0);
            ui.mouse(LuaMouseEvent::Move { x, y }, p, &scene, clock)
                .map_err(anyhow::Error::msg)?;
            std::thread::sleep(std::time::Duration::from_millis(150));
            let menu = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
            let (_, pos) = menu
                .iter()
                .find(|(label, _)| label == portion)
                .ok_or_else(|| anyhow::anyhow!("no {portion} option: {menu:?}"))?;
            let (x, y) = (f64::from(pos[0]) + 2.0, f64::from(pos[1]) + 2.0);
            for event in [
                LuaMouseEvent::Move { x, y },
                LuaMouseEvent::Down { x, y, button: 0 },
                LuaMouseEvent::Up { x, y, button: 0 },
            ] {
                ui.mouse(event, p, &scene, clock)
                    .map_err(anyhow::Error::msg)?;
            }
            anyhow::ensure!(
                ui.timed_action_active(),
                "original Eat submenu did not start action"
            );
            Ok(())
        };
        let before = p.controller.player.stats.get(CharacterStat::Hunger);
        select(&mut ui, &mut p, &chocolate.name, "1/2")?;
        anyhow::ensure!(
            p.controller.player.stats.get(CharacterStat::Hunger) == before,
            "consumed before action completed"
        );
        ui.tick(&mut p, &scene, clock, true)
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(ui.timed_action_active(), "walking interrupted eating");
        for _ in 0..2000 {
            if !ui.timed_action_active() {
                break;
            }
            ui.tick(&mut p, &scene, clock, false)
                .map_err(anyhow::Error::msg)?;
        }
        let after = p
            .inventory_snapshot(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        let half = after
            .items
            .iter()
            .find(|i| i.handle == chocolate.handle)
            .ok_or_else(|| anyhow::anyhow!("half removed whole chocolate"))?;
        anyhow::ensure!(
            !ui.timed_action_active()
                && half.food.as_ref().unwrap().hung_change
                    == chocolate.food.as_ref().unwrap().hung_change * 0.5
                && half.weight < chocolate.weight,
            "half portion mismatch"
        );
        anyhow::ensure!(
            p.controller.player.stats.get(CharacterStat::Hunger) < before,
            "half did not reduce hunger"
        );
        println!(
            "FOOD original half menu: hunger={} remaining_weight={}",
            p.controller.player.stats.get(CharacterStat::Hunger),
            half.weight
        );
        select(&mut ui, &mut p, &crisps.name, "1/4")?;
        for _ in 0..2000 {
            if !ui.timed_action_active() {
                break;
            }
            ui.tick(&mut p, &scene, clock, false)
                .map_err(anyhow::Error::msg)?;
        }
        let after = p
            .inventory_snapshot(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        let quarter = after
            .items
            .iter()
            .find(|i| i.handle == crisps.handle)
            .unwrap();
        anyhow::ensure!(
            !ui.timed_action_active()
                && quarter.food.as_ref().unwrap().hung_change
                    == crisps.food.as_ref().unwrap().hung_change * 0.75,
            "quarter portion mismatch"
        );
        println!("FOOD original quarter menu OK");
        select(&mut ui, &mut p, &granola.name, "All")?;
        for _ in 0..20 {
            ui.tick(&mut p, &scene, clock, false)
                .map_err(anyhow::Error::msg)?;
        }
        // Use actual input sampling for a run cancellation.
        p.tick(
            &scene,
            [true, false, false, false],
            true,
            false,
            clock,
            |_, _| {},
        )
        .map_err(anyhow::Error::msg)?;
        ui.tick(&mut p, &scene, clock, true)
            .map_err(anyhow::Error::msg)?;
        let after = p
            .inventory_snapshot(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        let partial = after
            .items
            .iter()
            .find(|i| i.handle == granola.handle)
            .ok_or_else(|| anyhow::anyhow!("cancel removed granola"))?;
        anyhow::ensure!(
            !ui.timed_action_active() && partial.weight < granola.weight && partial.weight > 0.0,
            "run cancellation did not apply partial meal"
        );
        println!(
            "FOOD run cancellation: weight={} -> {}",
            granola.weight, partial.weight
        );
        p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
            .map_err(anyhow::Error::msg)?;
        p.controller.player.stats.set(CharacterStat::Hunger, 0.0);
        select(&mut ui, &mut p, &chocolate.name, "All")?;
        for _ in 0..2000 {
            if !ui.timed_action_active() {
                break;
            }
            ui.tick(&mut p, &scene, clock, false)
                .map_err(anyhow::Error::msg)?;
        }
        let after = p
            .inventory_snapshot(&scene, clock)
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            !ui.timed_action_active() && !after.items.iter().any(|i| i.handle == chocolate.handle),
            "full remaining chocolate not removed"
        );
        let timer = p.controller.player.body_damage.health_from_food_timer;
        anyhow::ensure!(timer > 0.0, "satiated meal did not set food timer");
        p.tick(&scene, [false; 4], false, false, clock, |_, _| {})
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            p.controller
                .player
                .moodles
                .get_moodle_level(MoodleType::FoodEaten)
                > 0
                && p.controller.player.body_damage.health_from_food_timer < timer,
            "food moodle/timer not updated"
        );
        let _ = ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?;
        println!(
            "FOOD original full menu: consumed, food timer={}, moodle={}",
            timer,
            p.controller
                .player
                .moodles
                .get_moodle_level(MoodleType::FoodEaten)
        );
        println!("FOOD TRACE OK");
        return Ok(());
    }
    if a.iter().any(|s| s == "--lua-inventory-trace") {
        anyhow::ensure!(
            save_dir.is_none(),
            "Lua inventory trace uses an explicit fresh-world fixture"
        );
        let mut p = DesktopPlayer::new(&root, &scene, world.player, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        p.configure_inventory(None, true)
            .map_err(anyhow::Error::msg)?;
        p.refresh_inventory(&scene, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        let snapshot = p
            .inventory_snapshot(&scene, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        println!(
            "LUA INVENTORY snapshot containers={} items={}",
            snapshot.containers.len(),
            snapshot.items.len()
        );
        let expected = snapshot.items.clone();
        let mut ui = lua_inventory::LuaInventory::new(&root, (1280, 720), snapshot)
            .map_err(anyhow::Error::msg)?;
        let commands = ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            !commands.is_empty(),
            "original Lua emitted no draw commands"
        );
        println!("LUA INVENTORY commands={}", commands.len());
        use zomboid_engine::zombie::lua::ui_runtime::DrawCommand;
        let labels = |commands: &[DrawCommand]| -> Vec<(String, [f32; 2])> {
            commands
                .iter()
                .filter_map(|cmd| match cmd {
                    DrawCommand::Text { text, position, .. } => {
                        Some((String::from_utf16_lossy(text), *position))
                    }
                    _ => None,
                })
                .collect()
        };
        let rows = labels(&commands);
        println!("LUA INVENTORY labels={rows:?}");
        for item in &expected {
            anyhow::ensure!(
                rows.iter().any(|(label, pos)| pos[0] >= 640.0
                    && (label == &item.name || label.starts_with(&format!("{} (", item.name)))),
                "missing original loot row for {}",
                item.full_type
            );
        }
        let item = expected
            .iter()
            .find(|item| item.full_type == "Base.Bandage")
            .ok_or_else(|| anyhow::anyhow!("missing fixture bandage"))?;
        let (_, pos) = rows
            .iter()
            .find(|(label, pos)| pos[0] >= 640.0 && label == &item.name)
            .ok_or_else(|| anyhow::anyhow!("missing selectable bandage row"))?;
        let (x, y) = (f64::from(pos[0]) + 2.0, f64::from(pos[1]) + 2.0);
        // Java UIElement schedules Lua updates every 100 ms, including
        // ISToolTipInv creation. This is UI wall time, not simulation time.
        ui.mouse(
            LuaMouseEvent::Move { x, y },
            &mut p,
            &scene,
            world.clock.as_ref(),
        )
        .map_err(anyhow::Error::msg)?;
        std::thread::sleep(std::time::Duration::from_millis(110));
        let hover = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
        anyhow::ensure!(
            hover
                .iter()
                .filter(|(label, _)| label == &item.name)
                .count()
                >= 2,
            "original hover tooltip title missing"
        );
        println!("LUA INVENTORY tooltip {}", item.full_type);
        // Exercise every distinct item type in both original panes. No
        // tolerance for missing Java APIs or an empty/failed context menu.
        let check_contexts = |ui: &mut lua_inventory::LuaInventory,
                              p: &mut DesktopPlayer,
                              in_player: bool|
         -> anyhow::Result<()> {
            let mut tested = std::collections::HashSet::new();
            for entry in &expected {
                if !tested.insert(&entry.full_type) {
                    continue;
                }
                let rows = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
                let (_, pos) = rows
                    .iter()
                    .find(|(label, pos)| {
                        (pos[0] < 640.0) == in_player
                            && (label == &entry.name
                                || label.starts_with(&format!("{} (", entry.name)))
                    })
                    .ok_or_else(|| anyhow::anyhow!("missing context row {}", entry.full_type))?;
                let (x, y) = (f64::from(pos[0]) + 2.0, f64::from(pos[1]) + 2.0);
                for event in [
                    LuaMouseEvent::Move { x, y },
                    LuaMouseEvent::Down { x, y, button: 1 },
                    LuaMouseEvent::Up { x, y, button: 1 },
                ] {
                    ui.mouse(event, p, &scene, world.clock.as_ref())
                        .map_err(|e| anyhow::anyhow!("{} context: {e}", entry.full_type))?;
                }
                let menu = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
                anyhow::ensure!(
                    menu.iter().any(|(name, _)| name == "More"),
                    "missing rendered More option for {}: {menu:?}",
                    entry.full_type
                );
                if !in_player {
                    anyhow::ensure!(
                        menu.iter().any(|(name, _)| name.starts_with("Grab")),
                        "missing Grab option for {}",
                        entry.full_type
                    );
                }
                for event in [
                    LuaMouseEvent::Move {
                        x: 1200.0,
                        y: 650.0,
                    },
                    LuaMouseEvent::Down {
                        x: 1200.0,
                        y: 650.0,
                        button: 0,
                    },
                    LuaMouseEvent::Up {
                        x: 1200.0,
                        y: 650.0,
                        button: 0,
                    },
                ] {
                    ui.mouse(event, p, &scene, world.clock.as_ref())
                        .map_err(anyhow::Error::msg)?;
                }
                let closed = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
                anyhow::ensure!(
                    !closed.iter().any(|(name, _)| name == "More") && ui.display_cursor(),
                    "context failed to close"
                );
                println!(
                    "LUA INVENTORY context {} {} OK",
                    if in_player { "player" } else { "loot" },
                    entry.full_type
                );
            }
            Ok(())
        };
        check_contexts(&mut ui, &mut p, false)?;
        for event in [
            LuaMouseEvent::Move { x, y },
            LuaMouseEvent::Down { x, y, button: 1 },
            LuaMouseEvent::Up { x, y, button: 1 },
        ] {
            ui.mouse(event, &mut p, &scene, world.clock.as_ref())
                .map_err(anyhow::Error::msg)?;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
        let menu = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
        let (_, grab) = menu
            .iter()
            .find(|(label, _)| label == "Grab")
            .ok_or_else(|| anyhow::anyhow!("missing enabled Grab: {menu:?}"))?;
        let (gx, gy) = (f64::from(grab[0]) + 2.0, f64::from(grab[1]) + 2.0);
        for event in [
            LuaMouseEvent::Move { x: gx, y: gy },
            LuaMouseEvent::Down {
                x: gx,
                y: gy,
                button: 0,
            },
            LuaMouseEvent::Up {
                x: gx,
                y: gy,
                button: 0,
            },
        ] {
            ui.mouse(event, &mut p, &scene, world.clock.as_ref())
                .map_err(anyhow::Error::msg)?;
        }
        anyhow::ensure!(
            ui.timed_action_active(),
            "original Grab did not start a timed action"
        );
        for _ in 0..3000 {
            if !ui.timed_action_active() {
                break;
            }
            ui.tick(&mut p, &scene, world.clock.as_ref(), false)
                .map_err(anyhow::Error::msg)?;
        }
        anyhow::ensure!(!ui.timed_action_active(), "Grab did not complete");
        ui.mouse(
            LuaMouseEvent::Move {
                x: 1279.0,
                y: 719.0,
            },
            &mut p,
            &scene,
            world.clock.as_ref(),
        )
        .map_err(anyhow::Error::msg)?;
        std::thread::sleep(std::time::Duration::from_millis(110));
        let after = p
            .inventory_snapshot(&scene, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        let carried = after
            .containers
            .iter()
            .find(|c| c.handle == after.player)
            .ok_or_else(|| anyhow::anyhow!("missing player inventory"))?;
        anyhow::ensure!(
            carried.items == [item.handle],
            "original mouse selection did not transfer the exact bandage"
        );
        let rows = labels(&ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?);
        anyhow::ensure!(
            rows.iter()
                .any(|(label, pos)| pos[0] < 640.0 && label == &item.name),
            "transferred item missing from original player pane"
        );
        println!("LUA INVENTORY selected and transferred {}", item.full_type);
        // Reopening after moving away must retain resident item identity,
        // but the original loot window must no longer expose the crate.
        let anchor = p.controller.player.current_square;
        let (sx, sy, sz) = anchor.ok_or_else(|| anyhow::anyhow!("missing demo anchor"))?;
        p.controller.player.current_square = Some((sx + 1, sy, sz));
        p.refresh_inventory(&scene, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        let away = p
            .inventory_snapshot(&scene, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            away.accessible.is_empty() && away.containers.len() == 2 && away.items.len() == 9,
            "resident crate must survive leaving reach"
        );
        ui.refresh(away).map_err(anyhow::Error::msg)?;
        let away_rows = labels(&ui.draw_commands((1920, 1080)).map_err(anyhow::Error::msg)?);
        anyhow::ensure!(
            !away_rows
                .iter()
                .any(|(label, _)| label == "Crate" || label.starts_with("Box of Nails")),
            "unreachable crate still displayed"
        );
        p.controller.player.current_square = anchor;
        p.refresh_inventory(&scene, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        let back = p
            .inventory_snapshot(&scene, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            back.accessible.len() == 1 && back.items.len() == 9,
            "crate identity not restored"
        );
        ui.refresh(back).map_err(anyhow::Error::msg)?;
        let _ = ui.draw_commands((1920, 1080)).map_err(anyhow::Error::msg)?;
        println!("LUA INVENTORY leave/reopen/resize/return OK");
        // Exercise the actual original Take All button, not the host shortcut.
        let commands = ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?;
        let rows = labels(&commands);
        let (_, pos) = rows
            .iter()
            .find(|(label, _)| label == "Take All")
            .ok_or_else(|| anyhow::anyhow!("missing Take All after returning"))?;
        let (x, y) = (f64::from(pos[0]) + 4.0, f64::from(pos[1]) + 4.0);
        for event in [
            LuaMouseEvent::Move { x, y },
            LuaMouseEvent::Down { x, y, button: 0 },
            LuaMouseEvent::Up { x, y, button: 0 },
        ] {
            ui.mouse(event, &mut p, &scene, world.clock.as_ref())
                .map_err(anyhow::Error::msg)?;
        }
        anyhow::ensure!(
            ui.timed_action_active(),
            "Take All did not start timed action"
        );
        let before = p
            .inventory_snapshot(&scene, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            before
                .containers
                .iter()
                .find(|c| c.handle == before.player)
                .unwrap()
                .items
                .len()
                == 1,
            "Take All moved items immediately"
        );
        ui.tick(&mut p, &scene, world.clock.as_ref(), true)
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            !ui.timed_action_active(),
            "movement did not cancel Take All"
        );
        let cancelled = p
            .inventory_snapshot(&scene, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            cancelled.containers == before.containers,
            "cancelled action changed item ownership"
        );
        println!("LUA INVENTORY movement cancellation OK");
        for event in [
            LuaMouseEvent::Move { x, y },
            LuaMouseEvent::Down { x, y, button: 0 },
            LuaMouseEvent::Up { x, y, button: 0 },
        ] {
            ui.mouse(event, &mut p, &scene, world.clock.as_ref())
                .map_err(anyhow::Error::msg)?;
        }
        anyhow::ensure!(
            ui.timed_action_active(),
            "Take All did not restart after movement"
        );
        let mut ticks = 0;
        while ui.timed_action_active() && ticks < 3000 {
            ui.tick(&mut p, &scene, world.clock.as_ref(), false)
                .map_err(anyhow::Error::msg)?;
            let _ = ui.draw_commands((1280, 720)).map_err(anyhow::Error::msg)?;
            ticks += 1;
        }
        let taken = p
            .inventory_snapshot(&scene, world.clock.as_ref())
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            !ui.timed_action_active()
                && taken
                    .containers
                    .iter()
                    .find(|c| c.handle == taken.player)
                    .unwrap()
                    .items
                    .len()
                    == 9,
            "Take All did not finish all nine items"
        );
        println!("LUA INVENTORY Take All finished in {ticks} ticks");
        check_contexts(&mut ui, &mut p, true)?;
        return Ok(());
    }
    if let Some(i) = a.iter().position(|s| s == "--headless-ticks") {
        let ticks: u32 = a
            .get(i + 1)
            .ok_or_else(|| anyhow::anyhow!("--headless-ticks requires a count"))?
            .parse()?;
        let trace_events = a.iter().any(|arg| arg == "--trace-clock-events");
        for _ in 0..ticks {
            world.step(&scene.collision, (0.0, 0.0));
            if trace_events {
                for event in &world.clock_events {
                    println!("clock event tick={} name={}", world.tick, event.name());
                }
            }
        }
        if let Some(clock) = &world.clock {
            println!(
                "clock after {ticks} ticks: bits={:08x} year={} month_index={} day_index={} nights={}",
                clock.time.to_bits(),
                clock.year,
                clock.month,
                clock.day,
                clock.nights_survived
            );
        } else {
            println!("clock after {ticks} ticks: unavailable (save time and sandbox day length required)");
        }
        return Ok(());
    }
    if diagnostic_zombies {
        println!(
            "world: diagnostic seed 1, {} synthetic spawn positions, tick {} Hz",
            world.zombies.len(),
            TICK_HZ
        );
    } else {
        println!("world: tick {} Hz", TICK_HZ);
    }
    let stream_budget_ms = a
        .iter()
        .position(|s| s == "--stream-budget-ms")
        .map(|i| {
            a.get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("--stream-budget-ms requires a value"))?
                .parse::<f64>()
                .map_err(anyhow::Error::from)
        })
        .transpose()?
        .unwrap_or(4.0);
    anyhow::ensure!(
        stream_budget_ms.is_finite() && stream_budget_ms > 0.0,
        "invalid stream budget"
    );
    let depth_bundles = a.iter().any(|s| s == "--depth-bundles");
    let fbo = !a.iter().any(|s| s == "--direct-depth");
    if let Some(i) = a.iter().position(|s| s == "--stream-benchmark") {
        anyhow::ensure!(
            save_dir.is_none() && !persist_worldgen,
            "benchmark requires a fresh non-persistent world"
        );
        let frames = a
            .get(i + 1)
            .ok_or_else(|| anyhow::anyhow!("--stream-benchmark requires frame count"))?
            .parse()?;
        let path = a
            .iter()
            .position(|s| s == "--profile-output")
            .map(|i| {
                a.get(i + 1)
                    .map(String::as_str)
                    .ok_or_else(|| anyhow::anyhow!("--profile-output requires a path"))
            })
            .transpose()?
            .unwrap_or("target/stream-benchmark.csv");
        let worker = async_stream
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("benchmark requires async streaming"))?;
        return stream_benchmark(
            &root,
            &mut scene,
            worker,
            world.player,
            cam,
            frames,
            stream_budget_ms,
            std::path::Path::new(path),
            depth_bundles,
            fbo,
            initial_snapshot_accepted,
        );
    }
    // The worker's first full snapshot owns the authoritative initial atlas
    // placements. Accept it before allocating GPU resources or constructing
    // native actors, rather than uploading the foreground atlas and replacing
    // it again on the first interactive redraw. No movement/mutation has been
    // submitted to the worker yet; the initial response must be exactly one
    // full snapshot. Keep the existing FIFO path for all subsequent updates.
    if let Some(worker) = async_stream.as_mut() {
        if !initial_snapshot_accepted {
            accept_initial_snapshot(worker, &mut scene)?;
        }
        cam.max_level = ((world.player.z - scene.min_level).max(0) as usize)
            .min(scene.level_ranges.len().saturating_sub(2));
    }
    let water_demo = a.iter().any(|s| s == "--water-demo");
    anyhow::ensure!(
        !water_demo || (save_dir.is_none() && !a.iter().any(|s| s == "--legacy-player")),
        "water demo requires a fresh world and real player"
    );
    let equipment_demo = a.iter().any(|s| s == "--equipment-demo");
    let cutting_demo = a.iter().any(|s| s == "--combat-demo");
    let firearm_demo = a.iter().any(|s| s == "--firearm-demo");
    anyhow::ensure!(
        !firearm_demo || (save_dir.is_none() && !a.iter().any(|s| s == "--legacy-player")),
        "firearm demo requires a fresh world and real player"
    );
    anyhow::ensure!(
        !cutting_demo || (save_dir.is_none() && !a.iter().any(|s| s == "--legacy-player")),
        "combat demo requires a fresh world and real player"
    );
    anyhow::ensure!(
        !equipment_demo || (save_dir.is_none() && !a.iter().any(|s| s == "--legacy-player")),
        "equipment demo requires a fresh world and real player"
    );
    let food_demo = a.iter().any(|s| s == "--food-demo");
    anyhow::ensure!(
        !food_demo || (save_dir.is_none() && !a.iter().any(|s| s == "--legacy-player")),
        "food demo requires a fresh world and real player"
    );
    let inventory_demo = a.iter().any(|s| s == "--inventory-demo");
    anyhow::ensure!(
        !inventory_demo || (save_dir.is_none() && !a.iter().any(|s| s == "--legacy-player")),
        "inventory demo requires a fresh world and real player"
    );
    let pending_player = (!a.iter().any(|s| s == "--legacy-player")).then(|| PendingPlayer {
        a: a.clone(),
        root: root.clone(),
        saved: saved.clone(),
        saved_path: a
            .iter()
            .position(|arg| arg == "--save")
            .map(|j| std::path::PathBuf::from(&a[j + 1])),
        selected_character: selected_character.clone(),
        save_dir: save_dir.clone(),
        native_export: native_export.clone(),
        inventory_demo,
        water_demo,
        equipment_demo,
        cutting_demo,
        firearm_demo,
        food_demo,
        diagnostic_zombies,
        no_zombies,
        no_save: sink.is_none() && !persist_worldgen,
        files: None,
        player: None,
        combat_made: false,
    });
    let profile_frames = a
        .iter()
        .position(|s| s == "--profile-frames")
        .map(|i| {
            a.get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("--profile-frames requires a positive count"))?
                .parse::<u64>()
                .map_err(anyhow::Error::from)
        })
        .transpose()?;
    if let Some(n) = profile_frames {
        anyhow::ensure!(n>0&&a.iter().any(|s|s=="--profile")&&native_export.is_none()&&save_dir.is_none()&&!persist_worldgen,
            "--profile-frames requires --profile, a positive count and a fresh non-persistent world without native export");
    }
    // A sidecar must not truncate another profiler's open output.
    let mut profile_outputs = std::collections::HashSet::new();
    for (flag, default) in [
        (
            "--profile-output",
            a.iter()
                .any(|s| s == "--profile")
                .then_some("target/frame-profile.csv"),
        ),
        ("--gpu-profile-output", None),
        ("--memory-profile-output", None),
    ] {
        let value = a
            .iter()
            .position(|s| s == flag)
            .map(|i| {
                a.get(i + 1)
                    .map(String::as_str)
                    .ok_or_else(|| anyhow::anyhow!("{flag} requires a path"))
            })
            .transpose()?
            .or(default);
        if let Some(value) = value {
            let path = std::path::Path::new(value);
            let key = if path.exists() {
                path.canonicalize()?
            } else {
                let parent = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(std::path::Path::new("."));
                parent.canonicalize()?.join(
                    path.file_name()
                        .ok_or_else(|| anyhow::anyhow!("{flag} requires a filename"))?,
                )
            };
            anyhow::ensure!(
                profile_outputs.insert(key),
                "CPU, GPU and memory profile outputs must be distinct"
            );
        }
    }
    let profiler = if a.iter().any(|s| s == "--profile") {
        let path = a
            .iter()
            .position(|s| s == "--profile-output")
            .map(|i| {
                a.get(i + 1)
                    .map(String::as_str)
                    .ok_or_else(|| anyhow::anyhow!("--profile-output requires a path"))
            })
            .transpose()?
            .unwrap_or("target/frame-profile.csv");
        println!("frame profiler -> {path}");
        Some(frame_profile::Profiler::new(std::path::Path::new(path))?)
    } else {
        None
    };
    let gpu_profile_path = a
        .iter()
        .position(|s| s == "--gpu-profile-output")
        .map(|i| {
            a.get(i + 1)
                .map(std::path::PathBuf::from)
                .ok_or_else(|| anyhow::anyhow!("--gpu-profile-output requires a path"))
        })
        .transpose()?;
    anyhow::ensure!(
        gpu_profile_path.is_none() || (profiler.is_some() && pending_player.is_some()),
        "--gpu-profile-output requires --profile and the native player"
    );
    let resource_profiler = a
        .iter()
        .position(|s| s == "--memory-profile-output")
        .map(|i| {
            a.get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("--memory-profile-output requires a path"))
                .and_then(|p| {
                    Ok(resource_profile::ResourceProfiler::new(
                        std::path::Path::new(p),
                    )?)
                })
        })
        .transpose()?;
    let hud_opts = hud_bridge::HudOptions {
        enabled: a.iter().any(|s| s == "--hud")
            || (selected_character.is_some() && !a.iter().any(|s| s == "--no-hud")),
        show_inventory: a.iter().any(|s| s == "--ui-inv"),
        show_health: a.iter().any(|s| s == "--ui-health"),
        show_main_menu: a.iter().any(|s| s == "--ui-menu"),
        show_options: a.iter().any(|s| s == "--ui-options"),
        show_title_screen: a.iter().any(|s| s == "--ui-title"),
        show_load_screen: a.iter().any(|s| s == "--ui-load"),
        show_newgame_screen: a.iter().any(|s| s == "--ui-newgame"),
        show_sandbox_screen: a.iter().any(|s| s == "--ui-sandbox"),
        show_char_creation: a.iter().any(|s| s == "--ui-charcreate"),
        show_worldmap: a.iter().any(|s| s == "--ui-worldmap"),
        show_crafting: a.iter().any(|s| s == "--ui-craft"),
        show_minimap: a.iter().any(|s| s == "--ui-map"),
        char_tab: a
            .iter()
            .position(|s| s == "--ui-char-tab")
            .and_then(|i| a.get(i + 1))
            .map_or(1, |t| match t.to_ascii_lowercase().as_str() {
                "info" => 0,
                "health" => 1,
                "skills" => 2,
                "protection" => 3,
                _ => 1,
            }),
        audio_trace: a.iter().any(|s| s == "--hud-audio-trace"),
    };
    let mut app = App {
        root,
        save_dir,
        new_game_save: selected_character.is_some(),
        hot_save_at: std::time::Instant::now(),
        writes_chunks: persist_worldgen,
        hud_opts,
        scene,
        async_stream,
        native_export,
        native_export_full,
        live: None,
        cam,
        zoom: {
            let mut z = zomboid_engine::zombie::core::textures::multi_texture_fbo2::MultiTextureFbo2::default();
            z.set_zoom_and_target_zoom(1.0 / cam.zoom);
            z
        },
        held: Default::default(),
        input: Default::default(),
        zoom_keys: Default::default(),
        player_camera: Default::default(),
        zoom_levels: None,
        present_modes: Vec::new(),
        unsynchronized: false,
        pacer: Default::default(),
        world,
        real_player: None,
        pending_player,
        player_failed: false,
        diagnostic_inventory: a.iter().any(|s| s == "--diagnostic-inventory"),
        context_error: None,
        acc: 0.0,
        keys: Default::default(),
        walk: a
            .iter()
            .position(|s| s == "--hold-keys")
            .and_then(|i| a.get(i + 1))
            .map(|k| walk_script(k))
            .unwrap_or_default(),
        walk_start: None,
        drag: None,
        last: std::time::Instant::now(),
        height: None,
        stream_publication: StreamPublication::new(stream_budget_ms),
        profiler,
        hitches: hitch::Hitches::new(
            a.iter()
                .position(|s| s == "--cachedir")
                .and_then(|i| a.get(i + 1))
                .map(String::as_str),
            "world",
        ),
        gpu_profile_path,
        resource_profiler,
        world_metadata,
        profile_frame_id: 0,
        interpolate_visuals: !a.iter().any(|s| s == "--no-interpolation"),
        previous_visual: None,
        depth_bundles,
        fbo,
        no_vsync: a.iter().any(|s| s == "--no-vsync"),
        profile_frames,
        submitted_frames: 0,
        adopt_window: None,
        session_ui: None,
        told_corpses: Default::default(),
        capture: a
            .iter()
            .position(|s| s == "--capture-frames")
            .map(|i| {
                let dir =
                    std::path::PathBuf::from(a.get(i + 1).ok_or_else(|| {
                        anyhow::anyhow!("--capture-frames <dir> <first> <count>")
                    })?);
                let n = |k: usize| {
                    a.get(i + k)
                        .and_then(|v| v.parse::<u64>().ok())
                        .ok_or_else(|| anyhow::anyhow!("--capture-frames <dir> <first> <count>"))
                };
                std::fs::create_dir_all(&dir)?;
                Ok::<_, anyhow::Error>((dir, n(2)?, n(3)?))
            })
            .transpose()?,
        presented: 0,
        prepared_gpu: None,
    };
    start_phase("run_main_with_character: App built");
    if let Some(sink) = sink {
        *sink = Some(app);
        return Ok(());
    }
    let el = EventLoop::new()?;
    el.set_control_flow(ControlFlow::Poll);
    el.run_app(&mut app)?;
    if let Some(l) = &mut app.live {
        if let Some(gpu) = &mut l.gfx.gpu_profiler {
            gpu.shutdown(&l.gfx.device);
        }
    }
    Ok(())
}

#[cfg(test)]
mod event_integration_tests {
    use super::*;
    #[test]
    fn world_attack_click_survives_release_and_aim_entry() {
        let mut attack = WorldAttackInput::default();
        attack.press(true);
        attack.release();
        assert!(attack.sample(true)); // first tick enters Aim
        assert!(attack.sample(true)); // second tick can start the swing
        attack.accepted();
        assert!(!attack.sample(true));
        attack.press(true);
        assert!(attack.sample(true));
        attack.accepted();
        assert!(attack.sample(true)); // held attack may repeat
        attack.release();
        assert!(!attack.sample(true));
        attack.press(true);
        attack.release();
        for _ in 0..6 {
            assert!(attack.sample(true));
        }
        assert!(!attack.sample(true));
        attack.press(true);
        assert!(!attack.sample(false)); // UI/focus/aim lost
        assert!(!attack.sample(true));
    }

    #[test]
    fn world_modifiers_accept_native_event_and_physical_keys() {
        use winit::keyboard::ModifiersState as M;
        let maps = view_options::default_keys();
        let held = |keys: &[KeyCode], m, name| {
            let codes = held_codes(&keys.iter().copied().collect(), m);
            maps.which_key_down(name, |k| codes.contains(&k)) != 0
        };
        assert!(held(&[], M::SHIFT, "Run"));
        assert!(!held(&[], M::empty(), "Run"));
        assert!(held(&[KeyCode::ShiftRight], M::empty(), "Run"));
        assert!(held(&[], M::CONTROL, "Aim"));
        assert!(held(&[KeyCode::KeyW], M::SHIFT, "Forward"));
        assert!(held(&[KeyCode::ArrowUp], M::empty(), "Forward"));
    }
}

/// Reproduce a released-before-tick LMB click and native Shift modifier
/// on a collision-resolved clear corridor in the installed map.
fn desktop_controls_trace(
    root: &std::path::Path,
    scene: &Scene,
    near: Player,
    clock: Option<&sim::GameClock>,
) -> anyhow::Result<()> {
    use winit::keyboard::ModifiersState as M;
    use zomboid_engine::zombie::iso::{
        iso_directions::IsoDirections as D, iso_grid_square::GetSquare, vector2::Vector2,
    };
    let st = scene
        .state
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("no native scene"))?;
    let (cx, cy) = (near.x.floor() as i32, near.y.floor() as i32);
    let mut fixture = None;
    'find: for r in 0..25i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs().max(dy.abs()) != r {
                    continue;
                }
                for (dir, keys) in [
                    (D::N, [true, false, false, true]),
                    (D::S, [false, true, true, false]),
                    (D::E, [false, true, false, true]),
                    (D::W, [true, false, true, false]),
                ] {
                    let mut previous = None;
                    let clear = (-1..=12).all(|i| {
                        let (x, y) = (cx + dx + dir.dx() * i, cy + dy + dir.dy() * i);
                        let pos = Mover {
                            x: x as f32 + 0.5,
                            y: y as f32 + 0.5,
                            z: 0.0,
                        };
                        let ok = st.get_grid_square(x, y, 0).is_some_and(|sq| {
                            !sq.has_stairs() && sq.get_floor(&st.world.sprites).is_some()
                        }) && !scene.collision.blocked(x, y, 0)
                            && scene.player_terrain((x, y, 0)).is_some_and(|t| !t.in_trees)
                            && previous.is_none_or(|p| scene.ordinary_shove_path(p, pos));
                        previous = Some(pos);
                        ok
                    });
                    if clear {
                        fixture = Some((
                            Player {
                                x: (cx + dx) as f32 + 0.5,
                                y: (cy + dy) as f32 + 0.5,
                                z: 0,
                            },
                            dir,
                            keys,
                        ));
                        break 'find;
                    }
                }
            }
        }
    }
    let (spawn, dir, keys) =
        fixture.ok_or_else(|| anyhow::anyhow!("no clear corridor for controls trace"))?;
    use zomboid_engine::zombie::scripting::objects::moodle_type::MoodleType;
    for (equipment, combat) in [(false, false), (true, false), (false, true), (true, true)] {
        let label = format!("equipment={equipment} combat={combat}");
        let mut p = DesktopPlayer::new(root, scene, spawn, clock).map_err(anyhow::Error::msg)?;
        p.configure_inventory(None, false)
            .map_err(anyhow::Error::msg)?;
        p.configure_combat_demo(scene, clock, equipment, combat)
            .map_err(anyhow::Error::msg)?;
        let actor = &p.controller.player;
        let carried = actor
            .inventory
            .current_carry_weight()
            .map_err(anyhow::Error::msg)?;
        println!(
            "CONTROLS {label} weight={carried}/{} strength={} fitness={}",
            actor.max_weight,
            actor.perk_level("Strength"),
            actor.perk_level("Fitness")
        );
        anyhow::ensure!(
            actor.perk_level("Strength") == 5
                && actor.perk_level("Fitness") == 5
                && actor.max_weight == 12
                && carried <= 12.0,
            "invalid neutral profile: {label}"
        );
        if !equipment && !combat {
            anyhow::ensure!(
                actor.inventory.containers()[actor.inventory.root]
                    .items
                    .is_empty(),
                "normal session contains demo items"
            );
        }
        p.controller
            .player
            .base
            .set_forward_iso_direction(dir)
            .map_err(anyhow::Error::msg)?;
        let physical = std::collections::HashSet::new();
        let maps = view_options::default_keys();
        let mut distances = [0.0f32; 3];
        for (index, mods) in [M::empty(), M::SHIFT, M::ALT].into_iter().enumerate() {
            let codes = held_codes(&physical, mods);
            let held = |name| maps.which_key_down(name, |k| codes.contains(&k)) != 0;
            let (run, sprint) = (held("Run"), held("Sprint"));
            let expected = if sprint {
                "sprint"
            } else if run {
                "run"
            } else {
                "movement"
            };
            let start = p.position();
            let mut states = std::collections::BTreeMap::new();
            for tick in 0..30 {
                p.tick(scene, keys, run, sprint, clock, |_, _| {})
                    .map_err(anyhow::Error::msg)?;
                let state = p.controller.action_state();
                *states.entry(state.clone()).or_insert(0) += 1;
                if tick >= 12 {
                    anyhow::ensure!(
                        state == expected,
                        "{label} unstable gait: {state}, expected {expected} at tick {tick}"
                    );
                }
            }
            let end = p.position();
            distances[index] = (end.x - start.x).hypot(end.y - start.y);
            println!(
                "CONTROLS {label} {expected} displacement={} states={states:?}",
                distances[index]
            );
            anyhow::ensure!(
                p.controller.player.is_running() == run
                    && p.controller.player.is_sprinting() == sprint,
                "{label} unexpected gait flag"
            );
            anyhow::ensure!(
                p.controller
                    .player
                    .moodles
                    .get_moodle_level(MoodleType::HeavyLoad)
                    == 0,
                "{label} unexpectedly overloaded"
            );
        }
        anyhow::ensure!(
            distances[0] > 0.0 && distances[1] > distances[0] && distances[2] > distances[1],
            "{label} invalid gait distances: {distances:?}"
        );
        for _ in 0..30 {
            p.tick(scene, [false; 4], false, false, clock, |_, _| {})
                .map_err(anyhow::Error::msg)?;
        }
        anyhow::ensure!(
            !p.controller.player.is_running() && !p.controller.player.is_sprinting(),
            "{label} failed to stop running"
        );
        // Independent stationary fixture: the sprint-to-stop root can take
        // the actor beyond the checked corridor. Don't confuse wall/target
        // admission at its end with an input regression.
        let mut p = DesktopPlayer::new(root, scene, spawn, clock).map_err(anyhow::Error::msg)?;
        p.configure_combat_demo(scene, clock, equipment, combat)
            .map_err(anyhow::Error::msg)?;
        p.controller
            .player
            .base
            .set_forward_iso_direction(dir)
            .map_err(anyhow::Error::msg)?;
        let aim = Vector2::new(dir.dx() as f32, dir.dy() as f32);
        for run in [false, true] {
            let pos = p.position();
            let mut zombies = [sim::Zombie::new(
                pos.x + aim.x * 0.85,
                pos.y + aim.y * 0.85,
                0,
                0.0,
            )];
            anyhow::ensure!(
                scene.ordinary_shove_path(
                    pos,
                    Mover {
                        x: zombies[0].x,
                        y: zombies[0].y,
                        z: 0.0
                    }
                ),
                "{label} obstructed combat fixture at ({},{})",
                pos.x,
                pos.y
            );
            let mut attack = WorldAttackInput::default();
            // RMB aim and a complete LMB click arrive before the first tick.
            attack.press(true);
            attack.release();
            let mut clips = std::collections::BTreeSet::new();
            let mut hits = 0;
            for _ in 0..150 {
                zombies[0].pending_move = Some([0.0, 0.0]);
                let before = zombies[0].combat_health;
                let before_shove = zombies[0].last_shove;
                p.tick_with_combat(
                    scene,
                    [false; 4],
                    run,
                    false,
                    false,
                    Some(aim),
                    false,
                    attack.sample(true),
                    clock,
                    &mut zombies,
                    |_, _| {},
                )
                .map_err(anyhow::Error::msg)?;
                if p.controller.melee_active()
                    || p.controller.shove_active()
                    || p.controller.stomp_active()
                {
                    attack.accepted();
                }
                clips.extend(p.controller.active_melee_animations());
                hits += usize::from(if combat {
                    zombies[0].combat_health != before
                } else {
                    zombies[0].last_shove != before_shove
                });
            }
            anyhow::ensure!(
                hits == 1 && !p.controller.melee_active() && !p.controller.shove_active(),
                "{label} short click failed: shift={run}, hits={hits}, clips={clips:?}"
            );
            anyhow::ensure!(
                if combat {
                    !clips.is_empty() && zombies[0].last_shove.is_none()
                } else {
                    zombies[0].last_shove.is_some()
                },
                "{label} wrong attack category"
            );
            println!("CONTROLS OK {label} shift={run} hits={hits} health={:?} shove={:?} clips={clips:?}",zombies[0].combat_health,zombies[0].last_shove);
        }
    }
    Ok(())
}

/// First unblocked square on a spiral around (gx, gy) at level 0.
fn spawn(scene: &Scene, gx: f32, gy: f32) -> Player {
    let (cx, cy) = (gx as i32, gy as i32);
    for r in 0..64i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs().max(dy.abs()) == r && !scene.collision.blocked(cx + dx, cy + dy, 0) {
                    return Player {
                        x: (cx + dx) as f32 + 0.5,
                        y: (cy + dy) as f32 + 0.5,
                        z: 0,
                    };
                }
            }
        }
    }
    Player { x: gx, y: gy, z: 0 }
}

/// Reads one consistent local-player row through SQLite's read-only connection.
fn load_saved_player(path: &str) -> anyhow::Result<zomboid_content::save::SavedPlayer> {
    let p = std::path::Path::new(path);
    let db = if p.is_dir() {
        p.join("players.db")
    } else {
        p.to_path_buf()
    };
    zomboid_content::save::load_player(&db)
        .map_err(anyhow::Error::msg)?
        .ok_or_else(|| anyhow::anyhow!("no local player in {}", db.display()))
}

#[cfg(test)]
mod save_tests {
    use super::load_saved_player;
    use rusqlite::Connection;

    #[test]
    fn saved_player_includes_committed_wal_without_changing_database() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("players.db");
        let writer = Connection::open(&db)?;
        writer.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
            CREATE TABLE localPlayers(id INTEGER, name TEXT, x REAL, y REAL, z REAL, isDead INTEGER);
            INSERT INTO localPlayers VALUES(1, 'Test', 1.0, 2.0, 0.0, 0);
            PRAGMA wal_checkpoint(TRUNCATE);
            UPDATE localPlayers SET x=42.5, y=67.25, z=1.0 WHERE id=1;")?;
        let original_bytes = std::fs::read(&db)?;
        // Copying just the database loses the committed WAL update: demonstrate
        // the exact client regression with the writer still open.
        let stale = dir.path().join("main-only.db");
        std::fs::copy(&db, &stale)?;
        let old = load_saved_player(stale.to_str().ok_or_else(|| anyhow::anyhow!("path"))?)?;
        assert_eq!((old.x, old.y, old.z), (1.0, 2.0, 0));
        let current =
            load_saved_player(dir.path().to_str().ok_or_else(|| anyhow::anyhow!("path"))?)?;
        assert_eq!((current.x, current.y, current.z), (42.5, 67.25, 1));
        assert_eq!(std::fs::read(&db)?, original_bytes);
        let x: f64 = writer.query_row("SELECT x FROM localPlayers WHERE id=1", [], |row| {
            row.get(0)
        })?;
        assert_eq!(x, 42.5);
        Ok(())
    }
}
