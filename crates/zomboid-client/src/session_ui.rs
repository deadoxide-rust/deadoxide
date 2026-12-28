//! The menu session's UI over the world scene (zombie.gameStates.IngameState.render: `IsoWorld.render` first, then
//! `UIManager.render` over it). The session's sprite list of each frame is drawn into a texture (`ui_gpu`, premultiplied,
//! at the core screen size) by the menu's flow and handed here through a `SessionUiSlot`; this layer composites the
//! latest one over the scene's frame, stretched to the window as the menu draws its own frame.
use std::sync::{Arc, Mutex};

use zomboid_engine::zombie::iso::weather::thunder_storm::ThunderEvent;
use zomboid_engine::zombie::lua::ingame_time::{MetaSoundRequest, WorldTime};

/// The latest UI frame of the session: `serial` grows with each new frame.
pub struct SessionUiFrame {
    pub serial: u64,
    /// The device `tex` is on: the world scene samples `tex` itself when it draws on the same one, else a copy.
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// premultiplied RGBA8, alpha = coverage
    pub tex: wgpu::Texture,
}

/// Shared between the menu's flow (writer) and the world scene (reader).
pub type SessionUiSlot = Arc<Mutex<Option<SessionUiFrame>>>;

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

struct Uploaded {
    tex: wgpu::Texture,
    bind: wgpu::BindGroup,
    serial: u64,
}

pub struct SessionUiLayer {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uploaded: Option<Uploaded>,
}

impl SessionUiLayer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> SessionUiLayer {
        // nearest, as the menu's own frame
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("session ui"),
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
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("session ui"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("session ui"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        // premultiplied over the scene: rgb + (1 - a) * scene
        let over = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("session ui"),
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
                    blend: Some(wgpu::BlendState {
                        color: over,
                        alpha: over,
                    }),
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
        SessionUiLayer {
            pipeline,
            bgl,
            sampler,
            uploaded: None,
        }
    }

    /// Takes the slot's frame when it is new, then draws the last one taken over `view`.
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        slot: &SessionUiSlot,
    ) {
        if let Ok(guard) = slot.lock() {
            if let Some(f) = guard.as_ref() {
                let fresh = self.uploaded.as_ref().is_none_or(|u| u.serial != f.serial);
                if fresh {
                    if let Err(e) = self.upload(device, queue, f) {
                        log::error!("session ui: {e}");
                    }
                }
            }
        }
        let Some(u) = &self.uploaded else {
            return;
        };
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("session ui"),
        });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("session ui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &u.bind, &[]);
            pass.draw(0..4, 0..1);
        }
        queue.submit([enc.finish()]);
    }

    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        f: &SessionUiFrame,
    ) -> anyhow::Result<()> {
        let tex = if f.device == *device {
            f.tex.clone()
        } else {
            let size = (f.tex.width(), f.tex.height());
            let rgba = crate::ui_gpu::read_back(&f.device, &f.queue, &f.tex, size)?;
            let tex = match &self.uploaded {
                Some(u) if (u.tex.width(), u.tex.height()) == size => u.tex.clone(),
                _ => crate::ui_gpu::target(device, size),
            };
            queue.write_texture(
                tex.as_image_copy(),
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size.0 * 4),
                    rows_per_image: Some(size.1),
                },
                tex.size(),
            );
            tex
        };
        if let Some(u) = self.uploaded.as_mut().filter(|u| u.tex == tex) {
            u.serial = f.serial;
            return Ok(());
        }
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("session ui"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &tex.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.uploaded = Some(Uploaded {
            tex,
            bind,
            serial: f.serial,
        });
        Ok(())
    }
}

/// What the world scene tells the session's UI each frame: the inputs of zombie.ui.Clock (GameTime, ClimateManager,
/// `UIManager.visibleAllUi` and the player's worn AlarmClock / AlarmClockClothing, what `Clock.resize` looks for).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IngameStatus {
    /// The world scene has a player and sets this
    pub valid: bool,
    pub ui_visible: bool,
    /// GameTime.getTimeOfDay / getDay / getMonth (0-based day and month)
    pub time_of_day: f32,
    pub day: i32,
    pub month: i32,
    /// ClimateManager.getAirTemperatureForCharacter(player, false)
    pub air_temperature: f32,
    pub worn_clock: Option<WornClock>,
    pub climate: zomboid_engine::zombie::lua::exposed_game_time::ClimateReading,
}

/// A worn AlarmClock / AlarmClockClothing
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WornClock {
    /// `item.hasTag(ItemTag.DIGITAL)`
    pub digital: bool,
    pub alarm_set: bool,
    pub ringing: bool,
}

static STATUS: Mutex<IngameStatus> = Mutex::new(IngameStatus {
    valid: false,
    ui_visible: true,
    time_of_day: 0.0,
    day: 0,
    month: 0,
    air_temperature: 0.0,
    worn_clock: None,
    climate: zomboid_engine::zombie::lua::exposed_game_time::ClimateReading::ZERO,
});

pub fn set_status(s: IngameStatus) {
    if let Ok(mut g) = STATUS.lock() {
        *g = s;
    }
}

pub fn status() -> IngameStatus {
    STATUS.lock().map(|g| *g).unwrap_or_default()
}

/// What the world window's input gives the menu session (Mouse.update and GameKeyboard.update read the window's own
/// devices in the original; the world `App` owns the window here), and what the session's Lua left for the world.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionInput {
    /// The cursor in window pixels, and the window's size
    pub cursor_px: (f64, f64),
    pub window: (u32, u32),
    pub buttons: [bool; 8],
    /// Notches scrolled since the UI's last frame
    pub wheel: f64,
    /// LWJGL key codes down
    pub keys: std::collections::BTreeSet<usize>,
    /// The keyboard's events since the UI's last frame
    pub key_events: Vec<zomboid_engine::zombie::input::game_keyboard::KeyEvent>,
    /// The window lost (false) or got (true) the keyboard since the UI's last frame
    pub focus: Vec<bool>,
    /// `UIManager.visibleAllUi` is false: the in-game menu (MainScreen) has the input
    pub menu_open: bool,
    /// A text box has the keyboard
    pub typing: bool,
    /// GameTime.isGamePaused (SpeedControls' current speed is 0)
    pub paused: bool,
}

static INPUT: Mutex<Option<SessionInput>> = Mutex::new(None);

thread_local! {
    /// The session's clock and climate after its last frame, and that frame's number: the world scene follows them.
    static WORLD_TIME: std::cell::RefCell<Option<(u64, WorldTime)>> = const { std::cell::RefCell::new(None) };
    static SQUARE_LIGHTS: std::cell::RefCell<Option<std::sync::Arc<zomboid_scene::cutaway_view::LightMap>>> =
        const { std::cell::RefCell::new(None) };
    /// What the session asked of the scene's AmbientStreamManager: distant sounds, thunder
    static META_SOUNDS: std::cell::RefCell<(Vec<MetaSoundRequest>, Vec<ThunderEvent>)> =
        const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
}

/// The session's frame ended with this clock (None: not in a game).
pub fn set_world_time(time: Option<WorldTime>, sounds: Vec<MetaSoundRequest>) {
    if let Some(t) = &time {
        META_SOUNDS.with_borrow_mut(|m| {
            m.0.extend(sounds);
            m.1.extend(t.climate.thunder_storm.local_thunder_events.iter().cloned());
        });
    }
    WORLD_TIME.with_borrow_mut(|w| {
        let serial = w.as_ref().map_or(0, |w| w.0) + 1;
        *w = time.map(|t| (serial, t));
    });
}

/// The square lights the scene drew last, for `IsoGridSquare.isCanSee` and its kind.
pub fn set_square_vis(map: Option<std::sync::Arc<zomboid_scene::cutaway_view::LightMap>>) {
    SQUARE_LIGHTS.set(map);
}

/// Those lights as the session asks for them; None while there are none
pub fn square_vis() -> Option<zomboid_engine::zombie::lua::exposed_methods::SquareVis> {
    let map = SQUARE_LIGHTS.with_borrow(Clone::clone)?;
    Some(std::rc::Rc::new(move |x, y, z| {
        map.get(&(x, y, z)).map_or(0, |l| l.vis)
    }))
}

/// None without a session in a game: the scene keeps its own clock (`--save` runs, headless traces).
pub fn world_time() -> Option<(u64, WorldTime)> {
    WORLD_TIME.with_borrow(Clone::clone)
}

/// The session's wet ground and puddles (dry without one)
pub fn puddles() -> zomboid_engine::zombie::iso::iso_puddles::PuddlesNow {
    WORLD_TIME.with_borrow(|w| w.as_ref().map_or(Default::default(), |(_, t)| t.puddles))
}

pub fn take_meta_sounds() -> (Vec<MetaSoundRequest>, Vec<ThunderEvent>) {
    META_SOUNDS.take()
}

/// How fast the scene goes: GameTime.getTrueMultiplier, 0 while the game is paused. PLACEHOLDER: the scene makes that
/// many more steps of 1/30 s (at most a quarter of a second's worth a frame), where the original makes one longer step.
/// While the player sleeps the scene goes at its normal pace and only the clock and the body, which follows it, run on:
/// NOT PORTED are the zombies' and the sounds' share of the original's multiplier of 200.
pub fn time_scale() -> Option<f32> {
    let (_, t) = world_time()?;
    Some(if t.game_speed == 0 {
        0.0
    } else if t.asleep {
        1.0
    } else {
        t.game_time.get_true_multiplier()
    })
}

/// The game was left for the main menu: the next one starts with none of its player, input or status.
pub fn reset() {
    crate::flames::reset();
    set_world_time(None, Vec::new());
    take_meta_sounds();
    set_player(None);
    set_inventory(None);
    take_changes();
    if let Ok(mut g) = EXERCISE.lock() {
        *g = None;
    }
    take_pick();
    take_corpses();
    take_blood();
    with_input(|i| *i = SessionInput::default());
    if let Ok(mut status) = STATUS.lock() {
        status.valid = false;
    }
}

/// Edits the shared input state.
pub fn with_input<R>(f: impl FnOnce(&mut SessionInput) -> R) -> Option<R> {
    let mut g = INPUT.lock().ok()?;
    Some(f(g.get_or_insert_with(Default::default)))
}

pub fn input() -> SessionInput {
    with_input(|i| i.clone()).unwrap_or_default()
}

/// The simulated player's state as the world scene left it after its last update (None without a player): the menu
/// session's IsoPlayer takes it over before its next frame (zomboid_engine::zombie::lua::session_player).
static PLAYER: Mutex<Option<zomboid_engine::zombie::lua::session_player::SimulatedPlayerState>> =
    Mutex::new(None);

pub fn set_player(p: Option<zomboid_engine::zombie::lua::session_player::SimulatedPlayerState>) {
    if let Ok(mut g) = PLAYER.lock() {
        *g = p;
    }
}

/// What the session's frames changed in the player (a finished meal), until the world scene gives it to the simulated
/// player.
static CHANGES: Mutex<Vec<zomboid_engine::zombie::lua::session_player::PlayerChanges>> =
    Mutex::new(Vec::new());

pub fn push_changes(c: zomboid_engine::zombie::lua::session_player::PlayerChanges) {
    if let Ok(mut g) = CHANGES.lock() {
        g.push(c);
    }
}

pub fn take_changes() -> Vec<zomboid_engine::zombie::lua::session_player::PlayerChanges> {
    CHANGES
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default()
}

/// The exercise of the fitness window, both ways (`characters::exercise`).
#[derive(Default)]
struct Exercise {
    asked: zomboid_engine::zombie::characters::exercise::ExerciseRequest,
    news: zomboid_engine::zombie::characters::exercise::ExerciseNews,
}

static EXERCISE: Mutex<Option<Exercise>> = Mutex::new(None);

pub fn ask_exercise(r: zomboid_engine::zombie::characters::exercise::ExerciseRequest) {
    if let Ok(mut g) = EXERCISE.lock() {
        let asked = &mut g.get_or_insert_default().asked;
        asked.set.extend(r.set);
        asked.start |= r.start;
        asked.reported.extend(r.reported);
        asked.others.extend(r.others);
        asked.hands = r.hands.or(asked.hands.take());
        asked.attached = r.attached.or(asked.attached.take());
        asked.seat = r.seat.or(asked.seat.take());
    }
}

pub fn take_asked_exercise() -> zomboid_engine::zombie::characters::exercise::ExerciseRequest {
    let mut g = EXERCISE.lock().ok();
    let e = g.as_mut().and_then(|g| g.as_mut());
    e.map(|e| std::mem::take(&mut e.asked)).unwrap_or_default()
}

pub fn tell_exercise(n: zomboid_engine::zombie::characters::exercise::ExerciseNews) {
    if let Ok(mut g) = EXERCISE.lock() {
        let news = &mut g.get_or_insert_default().news;
        news.set.extend(n.set);
        news.events.extend(n.events);
        news.state = n.state;
        news.force_stop |= n.force_stop;
        news.stop_actions |= n.stop_actions;
        news.others.extend(n.others);
        news.emote = n.emote;
        news.seat_steps = n.seat_steps.or(news.seat_steps);
        news.context_key = n.context_key.or(news.context_key);
    }
}

pub fn take_exercise_news() -> zomboid_engine::zombie::characters::exercise::ExerciseNews {
    let mut g = EXERCISE.lock().ok();
    let Some(e) = g.as_mut().and_then(|g| g.as_mut()) else {
        return Default::default();
    };
    let (state, emote) = (e.news.state.clone(), e.news.emote);
    let news = std::mem::take(&mut e.news);
    (e.news.state, e.news.emote) = (state, emote);
    news
}

/// The same of what they changed in the world: a door, the way the player faces, a walk.
static WORLD_REQUESTS: Mutex<Vec<zomboid_engine::zombie::lua::exposed_doors::WorldRequest>> =
    Mutex::new(Vec::new());

type ChangedDoor = (
    (i32, i32, i32),
    usize,
    zomboid_engine::zombie::iso::iso_object::ObjectKind,
);
/// The other way: doors the world scene changed by itself, for the scripts' world.
static DOORS: Mutex<Vec<ChangedDoor>> = Mutex::new(Vec::new());

type ChunkBodies = (
    (i32, i32),
    Vec<zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody>,
);
/// The corpses of the chunks near the player that changed, for the scripts' world.
static CORPSES: Mutex<Vec<ChunkBodies>> = Mutex::new(Vec::new());

/// The revision each chunk was read at, and its corpses then.
pub type ToldCorpses = std::collections::HashMap<(i32, i32), (u64, ChunkBodies)>;

/// Gives the session the corpses of the 3x3 chunks around the player, each chunk when they changed. `told` is what it was
/// given last.
pub fn push_corpses(
    scene: &zomboid_scene::scene::Scene,
    (x, y): (f32, f32),
    told: &mut ToldCorpses,
) {
    let (cx, cy) = ((x / 8.0).floor() as i32, (y / 8.0).floor() as i32);
    told.retain(|(wx, wy), _| (wx - cx).abs() <= 1 && (wy - cy).abs() <= 1);
    for chunk in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (cx + dx, cy + dy))) {
        let revision = scene.fbo_chunk_revision(chunk.0, chunk.1);
        if told.get(&chunk).is_some_and(|(r, _)| *r == revision) {
            continue;
        }
        let bodies: Vec<_> = scene.corpses(chunk).cloned().collect();
        let known = told.get(&chunk).is_some_and(|(_, (_, b))| *b == bodies);
        if !known {
            if let Ok(mut g) = CORPSES.lock() {
                g.push((chunk, bodies.clone()));
            }
        }
        told.insert(chunk, (revision, (chunk, bodies)));
    }
}

/// The `place` of the corpse thrown into a container, until the session put it there.
static DEPOSIT: Mutex<Option<[f32; 4]>> = Mutex::new(None);

pub fn push_deposit(place: [f32; 4]) {
    if let Ok(mut g) = DEPOSIT.lock() {
        *g = Some(place);
    }
}

/// Gives the session the corpse that reached its container, once it knows it.
pub fn deposit(session: &mut zomboid_engine::zombie::lua::client_boot::MenuSession) {
    let Some(place) = DEPOSIT.lock().ok().and_then(|g| *g) else {
        return;
    };
    let done = session.deposit_corpse(place).unwrap_or_else(|e| {
        log::error!("the corpse in its container: {e}");
        true
    });
    if let Some(mut g) = DEPOSIT.lock().ok().filter(|g| done && **g == Some(place)) {
        *g = None;
    }
}

type Spill = zomboid_engine::zombie::iso::floor_blood::Spill;
/// The blood the scene's fights spilled, for the scripts' world.
static BLOOD: Mutex<Vec<Spill>> = Mutex::new(Vec::new());

pub fn push_blood(spills: &[Spill]) {
    if let Ok(mut g) = BLOOD.lock() {
        // without a session nobody takes them
        let room = 1000usize.saturating_sub(g.len());
        g.extend(spills.iter().take(room));
    }
}

pub fn take_blood() -> Vec<Spill> {
    BLOOD
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default()
}

pub fn take_corpses() -> Vec<ChunkBodies> {
    CORPSES
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default()
}

/// What is under the cursor in the frame just drawn, and the squares seen, for the session's IsoObjectPicker.
type Pick = (
    zomboid_engine::zombie::iso::iso_object_picker::ClickObjects,
    Vec<(i32, i32, i32)>,
);
static PICK: Mutex<Option<Pick>> = Mutex::new(None);

/// The squares of an untaken pick stay: each is told once.
pub fn set_pick(under: Pick) {
    if let Ok(mut g) = PICK.lock() {
        let (objects, mut seen) = under;
        seen.extend(g.take().into_iter().flat_map(|p| p.1));
        *g = Some((objects, seen));
    }
}

pub fn take_pick() -> Option<Pick> {
    PICK.lock().ok().and_then(|mut g| g.take())
}

/// The door of `target` as `scene` has it now.
pub fn push_door(scene: &zomboid_scene::scene::Scene, target: zomboid_scene::scene::DoorTarget) {
    push_object(scene, target.square, target.object_index);
}

/// The door or window at `objects[index]` of the square, as `scene` has it now.
pub fn push_object(scene: &zomboid_scene::scene::Scene, at: (i32, i32, i32), index: usize) {
    use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
    let object = scene
        .state
        .as_ref()
        .and_then(|st| st.get_grid_square(at.0, at.1, at.2))
        .and_then(|q| q.objects.get(index));
    if let (Some(o), Ok(mut g)) = (object, DOORS.lock()) {
        g.push((at, index, o.kind.clone()));
    }
}

/// The player's inventory as the session's Lua left it, for the save (None: nothing was read back yet).
static INVENTORY: Mutex<
    Option<zomboid_engine::zombie::inventory::runtime::dress_up::PlayerInventoryBlob>,
> = Mutex::new(None);

pub fn set_inventory(
    b: Option<zomboid_engine::zombie::inventory::runtime::dress_up::PlayerInventoryBlob>,
) {
    if let Ok(mut g) = INVENTORY.lock() {
        *g = b;
    }
}

pub fn inventory(
) -> Option<zomboid_engine::zombie::inventory::runtime::dress_up::PlayerInventoryBlob> {
    INVENTORY.lock().ok().and_then(|g| g.clone())
}

pub fn take_doors() -> Vec<ChangedDoor> {
    DOORS
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default()
}

static CURSOR_ITEMS: Mutex<Vec<zomboid_engine::zombie::lua::placement::CursorItem>> =
    Mutex::new(Vec::new());

pub fn set_cursor_items(items: Vec<zomboid_engine::zombie::lua::placement::CursorItem>) {
    if let Ok(mut g) = CURSOR_ITEMS.lock() {
        *g = items;
    }
}

pub fn cursor_items() -> Vec<zomboid_engine::zombie::lua::placement::CursorItem> {
    CURSOR_ITEMS.lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn push_world_requests(r: Vec<zomboid_engine::zombie::lua::exposed_doors::WorldRequest>) {
    if let Ok(mut g) = WORLD_REQUESTS.lock() {
        g.extend(r);
    }
}

pub fn take_world_requests() -> Vec<zomboid_engine::zombie::lua::exposed_doors::WorldRequest> {
    WORLD_REQUESTS
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default()
}

pub fn player() -> Option<zomboid_engine::zombie::lua::session_player::SimulatedPlayerState> {
    PLAYER.lock().ok().and_then(|g| g.clone())
}
