//! The wall cutaway of the FBO chunk renderer, driven from a `Scene`: which squares next to the player are cut away
//! (`FboRenderCutaways.run_frame`, proven by the `cutaway` oracle case) and, for every wall object of those squares,
//! which part of which cutaway mask draws it (`IsoGridSquare.DoWallLightingNW/N/W` -> `performDrawWallSegmentSingle` ->
//! `DoCutawayShader`, proven by the `cutawaymask` case; the dispatch between them follows
//! `FBORenderCell.renderMinusFloor_DoorOrWall` and is ported from the Java text only).
//!
//! The scene's chunks are copied (`IsoChunk` is `Clone`) into a private `ChunkStatics` window around the player, so the
//! cutaway flags that the engine writes into squares never touch the scene the renderer reads.
//! The square visibility (`isCouldSee`, `isCanSee`) is the visibility half of the native lighting, ported from
//! `Lighting64.dll` (`lighting_native`, proven by the `lightingvis` oracle case). Its player inputs (perception distance,
//! effective fatigue, vision cone, look vector) are `LightingJNI.updatePlayer` over the character state the caller hands in
//! with `CutawayView::set_vision` (proven by the same case); without it the oracle's constants stand in (PLACEHOLDER). The
//! light of the player's square and of the one in front, which the cone reads, is PLACEHOLDER too (the day light) until
//! the per-square colour of the library is ported. The `cutaway` oracle itself keeps `NothingVisible` (the headless
//! server has no lighting).
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use zomboid_engine::zombie::characters::moodles::moodles::Moodles;
use zomboid_engine::zombie::characters::stats::Stats;
use zomboid_engine::zombie::characters::traits::character_traits::CharacterTraits;
use zomboid_engine::zombie::core::math::pz_math::fastfloor;
use zomboid_engine::zombie::core::skinnedmodel::model::model_instance::ResultLight;
use zomboid_engine::zombie::iso::fbo_render_chunk::fbo_render_cutaways::{
    ChunkLevelData as WallLevelData, Env, FboRenderCutaways, FrameState, NothingVisible,
    OrphanStructures, PlayerInRange, PlayerState, Sq, Visibility,
};
use zomboid_engine::zombie::iso::fbo_render_chunk::fbo_render_levels::{x_to_screen, y_to_screen};
use zomboid_engine::zombie::iso::iso_cell::IsoCell;
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_chunk_map::ChunkStatics;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_engine::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use zomboid_engine::zombie::iso::iso_grid_square_cutaway::{
    circle_stencil_corner, circle_stencil_edge, do_cutaway_shader, is_cutaway_n, is_cutaway_nw,
    is_cutaway_w, runs_cutaway_shader, CircleStencilCornerInput, CircleStencilEdgeInput,
    CutawayDoorWindow, CutawayFlags, CutawayGates, CutawayNeighbours, CutawayPass,
    CutawayWallObject,
};
use zomboid_engine::zombie::iso::iso_meta_grid::{BuildingRef, IsoMetaGrid};
use zomboid_engine::zombie::iso::iso_object::{IsoObject, ObjectKind};
use zomboid_engine::zombie::iso::lighting_colour::{colour_pass, Torch};
use zomboid_engine::zombie::iso::lighting_jni::{
    feed_colour_inputs, feed_square, update_player, PlayerSetArgs, PlayerVisionFacts, VehicleFacts,
    VisionLerp,
};
use zomboid_engine::zombie::iso::lighting_lights::{
    check_lights, Lamp, LightFeed, LightPower, MovingLights,
};
use zomboid_engine::zombie::iso::lighting_native::{
    LightingState, LightingVisibility, VisFlags, VisPlayer, VisSnapshot, VisSquare, LEVEL_OFFSET,
};
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use zomboid_engine::zombie::iso::sprite_details::iso_object_type::IsoObjectType;
use zomboid_engine::zombie::iso::vector2::Vector2;
use zomboid_engine::zombie::vispoly::visibility_polygon2::{
    calculate_visibility_polygon_new, ChunkLevelData, MapBounds, ShadowInput, SquareFacts,
};

use crate::object_alpha::{AlphaFrame, ObjectAlphas};
use crate::scene::Scene;

/// Chunks around the player's chunk that `CutawayView::new` copies into the window (the chunks within `ON_SCREEN` of it are
/// "on screen"); the game's window is its chunk map (`CutawayView::with_radius`).
const DEFAULT_WINDOW_RADIUS: i32 = 4;
const ON_SCREEN_RADIUS: i32 = 2;
/// How long a change farther than `DEFAULT_WINDOW_RADIUS` chunks from the player may wait for a new window: a row of chunks
/// is published within it.
const FAR_WAIT_MS: i64 = 250;
/// The chunks a frame of the live game may make the light's input of: a row of new chunks takes a few frames.
const FED_PER_FRAME: usize = 4;
/// How long the light waits for the whole row before it goes on with the chunks that are made: a fast car brings new ones
/// before the last are, and its light stayed where it had been.
const FED_WAIT_MS: i64 = 250;
/// The frame size FrameState wants (only the chunk-dirty test reads it).
const OFFSCREEN: (i32, i32) = (1920, 1080);
pub(crate) const TILE_SCALE: i32 = 2;

/// The player as the cutaway reads it.
#[derive(Clone, Copy, Debug)]
pub struct CutawayPlayer {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub forward: (f32, f32),
}

/// The character state `LightingJNI.updatePlayer` reads (the player's stats, moodles and traits, the climate's day light and
/// the look angle `getLookAngleRadians`), handed in by the caller each frame.
#[derive(Clone, Debug)]
pub struct CutawayVision {
    pub stats: Stats,
    pub moodles: Moodles,
    pub traits: CharacterTraits,
    /// `ClimateManager.getDayLightStrength()`
    pub day_light_strength: f32,
    /// `IsoGameCharacter.getLookAngleRadians()`
    pub look_angle: f32,
    /// the vehicle the player sits in
    pub vehicle: Option<VehicleFacts>,
}

/// The passes of one cut wall object (`DoCutawayShader` called for it).
#[derive(Clone, Debug, PartialEq)]
pub struct CutObject {
    pub dir: IsoDirections,
    pub passes: Vec<CutawayPass>,
}

/// What a frame decided.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CutawayFrame {
    /// squares whose own cutaway flag is not 0 (bit 1 north wall, bit 2 west wall), `getPlayerCutawayFlag(0, ...)`
    pub flagged: BTreeMap<Sq, i32>,
    /// (x, y, z, object index in the square) -> its passes
    pub objects: BTreeMap<(i32, i32, i32, u32), CutObject>,
    /// squares above the player that are not drawn (`FBORenderCell.shouldRenderSquare` is false: the floors over the player
    /// of a building that hides them, the orphan structures over them); every other level is drawn
    pub hidden: Arc<BTreeSet<Sq>>,
    /// objects of drawn squares that are not drawn: the fascias of hidden squares (`shouldHideFascia`) and the raised
    /// floors of the player's level in such a building (`shouldHideElevatedFloor`)
    pub hidden_objects: Arc<BTreeSet<(i32, i32, i32, u32)>>,
    /// the objects drawn translucent (`FBORenderCell.calculateObjectTargetAlpha` below 1; 0 is not drawn)
    pub alphas: ObjectAlphas,
}

impl CutawayFrame {
    /// Chunk keys (wx, wy) of the squares that differ between two frames: the chunks to draw again.
    pub fn changed_chunks(&self, other: &CutawayFrame) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        let chunk = |x: i32, y: i32| (x.div_euclid(8), y.div_euclid(8));
        for (k, v) in &self.objects {
            if other.objects.get(k) != Some(v) {
                out.push(chunk(k.0, k.1));
            }
        }
        for k in other.objects.keys() {
            if !self.objects.contains_key(k) {
                out.push(chunk(k.0, k.1));
            }
        }
        if !Arc::ptr_eq(&self.hidden, &other.hidden) {
            let changed = self.hidden.symmetric_difference(&other.hidden);
            out.extend(changed.map(|k| chunk(k.0, k.1)));
        }
        if !Arc::ptr_eq(&self.hidden_objects, &other.hidden_objects) {
            let changed = self
                .hidden_objects
                .symmetric_difference(&other.hidden_objects);
            out.extend(changed.map(|k| chunk(k.0, k.1)));
        }
        for (a, b) in [(self, other), (other, self)] {
            let changed = a.alphas.iter().filter(|(k, v)| b.alphas.get(k) != Some(v));
            out.extend(changed.map(|(k, _)| chunk(k.0, k.1)));
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// What `LightingJNI.JNILighting.updateFBORenderChunk` caches per square from `getSquareLighting` (the ints of
/// `lighting_colour::assemble`): the seen/canSee/couldSee bits, `lightInfo`, the dark multipliers, the light level and the
/// eight vertex colours (`lightverts`, ABGR ints, alpha 255).
#[derive(Clone, Debug, PartialEq)]
pub struct SquareLight {
    pub vis: u8,
    /// `lightInfo` r, g, b (`byte / 255`)
    pub light_info: [f32; 3],
    pub dark_multi: f32,
    pub target_dark_multi: f32,
    pub light_level: i32,
    /// `cacheVertLight[0..8]`: 0..3 the floor level corners, 4..7 the corners one level up
    pub verts: [u32; 8],
    /// `lightsCount`: the lights that reach the square (at most 5 in the 43 ints)
    pub lights_count: u8,
    /// `lights[0..lightsCount]` (`IsoGridSquare.ResultLight`): the first four of them at most, all `ModelInstance.PlayerData.updateLights`
    /// reads (the fifth light's colour is not in the 43 ints)
    pub lights: Box<[ResultLight]>,
}

/// The square lights of the window by world position (x, y, level); a square the library does not know is absent.
pub type LightMap = HashMap<(i32, i32, i32), SquareLight>;

/// `JNILighting.updateFBORenderChunk`'s reading of the 43 ints (`kk` order: flags, colour, dark, target, level, 8 corners).
fn square_light(o: &[i32; 43]) -> SquareLight {
    let c = o[1];
    SquareLight {
        vis: (o[0] & 7) as u8,
        light_info: [
            (c & 0xFF) as f32 / 255.0,
            (c >> 8 & 0xFF) as f32 / 255.0,
            (c >> 16 & 0xFF) as f32 / 255.0,
        ],
        dark_multi: o[2] as f32 / 100000.0,
        target_dark_multi: o[3] as f32 / 100000.0,
        light_level: o[4],
        verts: std::array::from_fn(|i| o[5 + i] as u32),
        lights_count: o[13].clamp(0, 5) as u8,
        // JNILighting.updateFBORenderChunk: id, x, y, z + 32, radius, rgb | flags << 24
        lights: (0..o[13].clamp(0, 4) as usize)
            .map(|k| {
                let b = 14 + 6 * k;
                let rgb = o[b + 5];
                ResultLight {
                    id: o[b],
                    x: o[b + 1],
                    y: o[b + 2],
                    z: o[b + 3] - LEVEL_OFFSET,
                    radius: o[b + 4],
                    r: (rgb & 0xFF) as f32 / 255.0,
                    g: (rgb >> 8 & 0xFF) as f32 / 255.0,
                    b: (rgb >> 16 & 0xFF) as f32 / 255.0,
                    flags: rgb >> 24 & 0xFF,
                }
            })
            .collect(),
    }
}

/// A square, its fascia objects and, on the player's level, its objects with a raised floor.
type SquareAbove = (Sq, Vec<usize>, Vec<usize>);

/// `SquareAbove` of a chunk, with its revision and the player's level.
type ChunkAbove = (u64, i32, Arc<Vec<SquareAbove>>);

/// What `shouldRenderBuildingSquare`, `shouldHideFascia` and `shouldHideElevatedFloor` hide of a chunk, and what that was
/// worked out from: the chunk, the player's level, the collapsed buildings near it (of those in `near`) and the orphan
/// structures above the player in it and around it.
struct ChunkHiding {
    source: ChunkSource,
    level: i32,
    near: Vec<BuildingRef>,
    collapsed: Vec<BuildingRef>,
    orphans: Vec<OrphanLevel>,
    hidden: Vec<Sq>,
    objects: Vec<(i32, i32, i32, u32)>,
}

/// A level of a chunk with orphan structures: its place, whether the player is in range, and their squares.
type OrphanLevel = ((i32, i32), i32, bool, u64);

/// A chunk of the window and its `SquareAbove`s.
type WindowAbove = ((i32, i32), Arc<Vec<SquareAbove>>);

type HidingState = (i32, Vec<BuildingRef>, Vec<OrphanStructures>);
type HiddenSquares = Arc<BTreeSet<Sq>>;
type HiddenObjects = Arc<BTreeSet<(i32, i32, i32, u32)>>;

struct Prepared {
    /// `checkLights` of these chunks, and the power it was made with (a switch turned changes its chunk's revision)
    feed: Option<(Option<LightPower>, LightFeed)>,
    /// the library's answer for the player's square and look (`VisKey`), made by the first frame that needs it
    lighting: Option<(LightingState, VisKey)>,
    /// the sky colour (`GameTime.getSkyLightLevel`) the colour inputs of `lighting` were fed with
    lighting_sky: Option<i32>,
    /// lighting-thread mode: the sky this window's squares were handed to the thread with (`Some` once handed)
    thread_fed: Option<Option<i32>>,
    /// lighting-thread mode: the vision key of the last pass asked for
    thread_key: Option<VisKey>,
    center: (i32, i32),
    radius: i32,
    stamps: Vec<((i32, i32), u64)>,
    st: ChunkStatics,
    cell: IsoCell,
    cut: FboRenderCutaways,
    handles: HashMap<(i32, i32), usize>,
    /// the squares from the player's level (the first field) up
    above: Option<(i32, Vec<WindowAbove>)>,
    /// what the hidden squares and objects of the last frame were worked out from, and those
    hiding: Option<(HidingState, HiddenSquares, HiddenObjects)>,
    /// `VisibilityPolygon2.ChunkLevelData` of the chunk levels asked so far, by (wx, wy, level)
    vispoly: HashMap<(i32, i32, i32), ChunkLevelData>,
    /// what `shadow` was computed for (`Drawer.isDirty`): position, level, cone and look angle bits
    shadow_key: Option<[u32; 5]>,
    shadow: Arc<Vec<f32>>,
}

/// The shadow `VisibilityPolygon2` lays over the player's level: triangles of (x, y, blur width), three vertices each,
/// x and y in tiles (`Drawer.shadowVerts`).
#[derive(Clone, Debug, Default)]
pub struct VisionShadow {
    pub verts: Arc<Vec<f32>>,
    /// the camera character's level
    pub level: i32,
}

/// Per-player (index 0) cutaway state of a scene.
#[derive(Default)]
pub struct CutawayView {
    /// chunks around the player's chunk in the window
    radius: i32,
    prepared: Option<Prepared>,
    /// the chunks fed to the lighting library, kept while they and their neighbours do not change
    fed: HashMap<(i32, i32), FedChunk>,
    /// the walls of the chunks as `recreateLevel` leaves them, kept as long
    walls: WallCache,
    /// the window is out of date since the last frame, which left it for this one
    above: HashMap<(i32, i32), ChunkAbove>,
    /// what is hidden of the chunks, kept while nothing it depends on changes
    hiding: HashMap<(i32, i32), ChunkHiding>,
    /// when the window first differed from the scene (`FAR_WAIT_MS`)
    stale_since: Option<i64>,
    last: CutawayFrame,
    vision: Option<CutawayVision>,
    /// `LightingJNI.visionConeLerp` / `lumaInvertedLerp`
    lerp: VisionLerp,
    /// Use the `cutaway` oracle's `NothingVisible` instead of the ported visibility (to compare with that oracle).
    nothing_visible: bool,
    /// `GameTime.getSkyLightLevel()`: when set, the colour half of the library runs too (`light_map`)
    sky_light: Option<i32>,
    /// the power inputs of `LightingJNI.checkLights`; `None` feeds no room lights or lamps
    light_power: Option<LightPower>,
    /// the flashlights, the headlights and the lamps of the lightbars
    moving: MovingLights,
    light_map: Option<Arc<LightMap>>,
    /// the previous `light_map`, kept to find the chunks whose lights changed
    light_map_prev: Option<Arc<LightMap>>,
    /// the room lights of the last feed, (`IsoMetaGrid.iso_rooms` index, `IsoRoomLight.id`): `IsoRoom.findRoomLightByID`
    room_lights: Vec<(usize, i32)>,
    /// chunks (wx, wy) whose square lights changed since the last `take_light_changed`
    light_changed: Vec<(i32, i32)>,
    /// every square (x, y, level) of player 0 that the library has marked seen (`IsoGridSquare.isSeen(0)`): the explored
    /// memory. A seen square stays seen for the rest of the session, whatever the player looks at.
    seen: HashSet<(i32, i32, i32)>,
    /// the squares added to `seen` since the last `take_new_seen`
    seen_new: Vec<(i32, i32, i32)>,
    /// the view-cone shadow of the last `update`
    shadow: VisionShadow,
    /// `zombie.iso.LightingThread` (`PerformanceSettings.lightingThread`): the lighting passes run on a thread of their
    /// own and `update` reads the last finished one; `None` runs them inline (the deterministic mode of a single frame).
    lighting_thread: Option<LightingThread>,
    /// lighting-thread mode: the flag bytes of the last finished pass, what the cutaway's visibility reads
    published: Option<Arc<VisSnapshot>>,
    /// lighting-thread mode: the colour half must run again (light power or sky changed) at the next pass
    colour_dirty: bool,
    /// the cached light feed is stale (`lights_changed`)
    relight: bool,
}

/// One pass asked of the lighting thread (`LightingJNI.update` on the main thread hands it the squares and the player).
struct LightJob {
    /// a new window's squares (`updateChunk` of every chunk); `None` keeps the thread's state
    window: Option<FedWindow>,
    /// `updatePlayer`
    player: VisPlayer,
    /// run the vision pass (`false`: only the colour half, for a change of the lights)
    vision: bool,
    /// the sky light and the lights of `checkLights`, for the colour half; `None` while it is off
    colour: Option<(i32, LightFeed)>,
}

/// The square lights of a pass and the chunks (wx, wy) whose lights changed since the previous published map.
type PublishedLights = (Arc<LightMap>, Vec<(i32, i32)>);

/// What a finished pass publishes to the main thread.
struct LightResult {
    snapshot: VisSnapshot,
    /// the squares (x, y, level) that became seen in this pass
    seen_new: Vec<(i32, i32, i32)>,
    /// the square lights and the chunks whose lights changed since the previous published map
    colour: Option<PublishedLights>,
}

/// The thread of `zombie.iso.LightingThread.threadLoop`: one pass per job. At most `lightingFps` passes a second: the
/// caller (`CutawayView::update`) holds the next job back by its frame clock, as `Display.sync(lightingFps)` does.
struct LightingThread {
    jobs: std::sync::mpsc::Sender<LightJob>,
    results: std::sync::mpsc::Receiver<Result<LightResult, String>>,
    in_flight: bool,
    /// the frame clock (ms) when the last pass was asked for
    last_start: Option<i64>,
    /// `PerformanceSettings.lightingFps`
    fps: i32,
}

impl LightingThread {
    /// `seen`: the squares seen so far.
    fn spawn(fps: i32, mut seen: HashSet<(i32, i32, i32)>) -> Result<Self, String> {
        let (jobs, job_rx) = std::sync::mpsc::channel::<LightJob>();
        let (result_tx, results) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("Lighting Thread".into())
            .spawn(move || {
                let mut state: Option<LightingState> = None;
                let mut prev_map: Option<Arc<LightMap>> = None;
                for job in job_rx {
                    let result = run_light_job(job, &mut state, &mut prev_map, &mut seen);
                    if result_tx.send(result).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("lighting thread: {e}"))?;
        Ok(Self {
            jobs,
            results,
            in_flight: false,
            last_start: None,
            fps: fps.max(1),
        })
    }
}

/// One pass of the lighting thread: the vision half on the thread's state (a new window's first pass is
/// `update(true)`), the seen squares, then the colour half when it is on.
fn run_light_job(
    job: LightJob,
    state: &mut Option<LightingState>,
    prev_map: &mut Option<Arc<LightMap>>,
    seen: &mut HashSet<(i32, i32, i32)>,
) -> Result<LightResult, String> {
    let _t = zomboid_engine::perf::span("lighting pass");
    if let Some(window) = job.window {
        let mut fed = window.state(seen);
        fed.player = job.player;
        fed.update(true);
        *state = Some(fed);
    } else if job.vision {
        let st = state
            .as_mut()
            .ok_or("lighting thread: a pass before any window")?;
        st.player = job.player;
        st.update(false);
    }
    let st = state.as_ref().ok_or("lighting thread: no window")?;
    let mut seen_new = Vec::new();
    for (k, sq) in &st.squares {
        if sq.flags & 1 != 0 {
            let key = (k.0, k.1, k.2 - LEVEL_OFFSET);
            if seen.insert(key) {
                seen_new.push(key);
            }
        }
    }
    let colour = job.colour.map(|(sky, feed)| {
        let map: LightMap = colour_pass(st, &feed.lamps, &feed.rooms, &feed.torches, sky)
            .map(|((x, y, z), o)| ((x, y, z - LEVEL_OFFSET), square_light(&o)))
            .collect();
        let changed = light_changed_chunks(prev_map.as_deref(), &map);
        let map = Arc::new(map);
        *prev_map = Some(Arc::clone(&map));
        (map, changed)
    });
    Ok(LightResult {
        snapshot: st.vis_snapshot(),
        seen_new,
        colour,
    })
}

/// (room, id) of each room light of a feed.
fn room_light_ids(feed: &LightFeed) -> Vec<(usize, i32)> {
    feed.room_of
        .iter()
        .zip(&feed.rooms)
        .map(|(r, l)| (*r, l.id))
        .collect()
}

/// The window around a chunk in tiles: xmin, ymin, xmax, ymax
fn window_tiles(center: (i32, i32), radius: i32) -> (i32, i32, i32, i32) {
    let width = 2 * radius + 1;
    let (x0, y0) = ((center.0 - width / 2) * 8, (center.1 - width / 2) * 8);
    (x0, y0, x0 + width * 8, y0 + width * 8)
}

/// The lights `checkLights` hands to the library: the room lights and placed lamps of the window (none without power).
fn light_feed(
    meta: &zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid,
    sm: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
    alias: &zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
    st: &ChunkStatics,
    handles: &HashMap<(i32, i32), usize>,
    (center, radius): ((i32, i32), i32),
    power: Option<LightPower>,
) -> LightFeed {
    let Some(power) = power else {
        return LightFeed::default();
    };
    let chunks: Vec<&_> = st.chunks.iter().collect();
    check_lights(
        meta,
        sm,
        alias,
        &chunks,
        window_tiles(center, radius),
        &StaticsGrid { st, handles },
        power,
    )
}

/// The chunks (wx, wy) of the squares whose light differs between two maps (a square in only one of them counts).
fn light_changed_chunks(old: Option<&LightMap>, map: &LightMap) -> Vec<(i32, i32)> {
    let mut changed: Vec<(i32, i32)> = Vec::new();
    for (k, v) in map {
        if old.is_none_or(|o| o.get(k) != Some(v)) {
            changed.push((k.0.div_euclid(8), k.1.div_euclid(8)));
        }
    }
    if let Some(o) = old {
        for k in o.keys().filter(|k| !map.contains_key(k)) {
            changed.push((k.0.div_euclid(8), k.1.div_euclid(8)));
        }
    }
    changed.sort_unstable();
    changed.dedup();
    changed
}

fn window_stamps(scene: &Scene, center: (i32, i32), radius: i32) -> Vec<((i32, i32), u64)> {
    let mut v = Vec::new();
    for wy in center.1 - radius..=center.1 + radius {
        for wx in center.0 - radius..=center.0 + radius {
            v.push(((wx, wy), scene.fbo_chunk_revision(wx, wy)));
        }
    }
    v
}

/// The revision of a chunk among `window_stamps`; 0 outside the window.
fn revision_of(
    stamps: &[((i32, i32), u64)],
    center: (i32, i32),
    radius: i32,
    (wx, wy): (i32, i32),
) -> u64 {
    let (x, y) = (wx - center.0 + radius, wy - center.1 + radius);
    let width = 2 * radius + 1;
    if x < 0 || y < 0 || x >= width || y >= width {
        return 0;
    }
    stamps.get((y * width + x) as usize).map_or(0, |s| s.1)
}

/// Key of the vision pass: what the library's result depends on besides the chunks (`Prepared` is rebuilt when those change).
type VisKey = (i32, i32, i32, [u32; 6]);

/// The square at a world position among the window's chunks.
fn square_at<'a>(
    st: &'a ChunkStatics,
    handles: &HashMap<(i32, i32), usize>,
    x: i32,
    y: i32,
    z: i32,
) -> Option<&'a IsoGridSquare> {
    let i = *handles.get(&(x.div_euclid(8), y.div_euclid(8)))?;
    let c = &st.chunks[i];
    (-32..=31)
        .contains(&z)
        .then(|| c.get_grid_square(x - c.wx * 8, y - c.wy * 8, z))
        .flatten()
}

/// `LightingJNI.updatePlayer`: the arguments of `playerSet`, from the character state of the caller (`vision`, or the oracle's
/// constants without it: perception distance 3.5, fatigue 0, the 144 degree cone, the normalised forward vector).
/// PLACEHOLDER: `getLightInfo` of the player's square and of the one in front is the day light (the per-square colour of
/// the library is not ported yet); worn items' vision and hearing modifiers are 1 (not modelled); the vehicle branch is
/// not asked; the look angle is the caller's.
fn player_args(
    vision: Option<&CutawayVision>,
    lerp: &mut VisionLerp,
    st: &ChunkStatics,
    handles: &HashMap<(i32, i32), usize>,
    player: &CutawayPlayer,
) -> PlayerSetArgs {
    let Some(v) = vision else {
        let (fx, fy) = player.forward;
        let len = ((fx * fx + fy * fy) as f64).sqrt() as f32;
        let (lx, ly) = if len == 0.0 {
            (0.0, 0.0)
        } else {
            (fx / len, fy / len)
        };
        return PlayerSetArgs {
            player: zomboid_engine::zombie::iso::lighting_native::VisPlayer {
                x: player.x,
                y: player.y,
                z: player.z + LEVEL_OFFSET as f32,
                look_x: lx,
                look_y: ly,
                see_all: false,
                reanimated: false,
                fatigue: 0.0,
                perception_distance: 3.5,
                cone: (144.0f32 - 180.0) / 180.0,
            },
            ghost: false,
            short_sighted: false,
        };
    };
    let (px, py, pz) = (
        fastfloor(player.x),
        fastfloor(player.y),
        fastfloor(player.z),
    );
    let here = square_at(st, handles, px, py, pz);
    let dir = IsoDirections::from_angle_xy(player.forward.0, player.forward.1);
    let ahead = here.and_then(|_| square_at(st, handles, px + dir.dx(), py + dir.dy(), pz));
    let day = [v.day_light_strength; 3];
    let facts = PlayerVisionFacts {
        x: player.x,
        y: player.y,
        z: player.z,
        look_angle: v.look_angle,
        stats: &v.stats,
        moodles: &v.moodles,
        traits: &v.traits,
        day_light_strength: v.day_light_strength,
        worn_vision_multiplier: 1.0,
        worn_hearing_multiplier: 1.0,
        vehicle: v.vehicle,
        in_a_room: here.is_some_and(|s| s.room.is_some()),
        light_here: here.map(|_| day),
        light_ahead: ahead.map(|_| day),
        reanimated: false,
        ghost: false,
    };
    update_player(&facts, lerp)
}

fn vis_key(player: &CutawayPlayer, a: &PlayerSetArgs) -> VisKey {
    let p = &a.player;
    (
        fastfloor(player.x),
        fastfloor(player.y),
        fastfloor(player.z),
        [
            p.look_x.to_bits(),
            p.look_y.to_bits(),
            p.fatigue.to_bits(),
            p.perception_distance.to_bits(),
            p.cone.to_bits(),
            u32::from(a.short_sighted),
        ],
    )
}

/// What the data made from a chunk and the squares next to it depend on: its revision, which a change of a neighbour renews
/// too, and which of its neighbours the window has.
#[derive(Clone, Copy, PartialEq)]
struct ChunkSource {
    revision: u64,
    around: [bool; 9],
}

impl ChunkSource {
    /// `None` while the scene does not know the chunk's revision.
    fn of(p: &Prepared, key: (i32, i32)) -> Option<Self> {
        Self::new(&p.stamps, p.center, p.radius, &p.handles, key)
    }

    fn new(
        stamps: &[((i32, i32), u64)],
        center: (i32, i32),
        radius: i32,
        handles: &HashMap<(i32, i32), usize>,
        (wx, wy): (i32, i32),
    ) -> Option<Self> {
        let revision = revision_of(stamps, center, radius, (wx, wy));
        (revision != 0).then(|| ChunkSource {
            revision,
            around: std::array::from_fn(|i| {
                let i = i as i32;
                handles.contains_key(&(wx + i % 3 - 1, wy + i / 3 - 1))
            }),
        })
    }
}

/// The levels of a chunk (its handle and itself) above `level` with orphan structures; `None` while some are out of date.
fn orphan_levels(
    cut: &FboRenderCutaways,
    (i, chunk): (usize, &IsoChunk),
    level: i32,
) -> Option<Vec<OrphanLevel>> {
    let mut levels = Vec::new();
    for z in chunk.get_min_level().max(level + 1)..=chunk.get_max_level() {
        let o = &cut.level_data(i, z)?.orphan_structures;
        if o.adjacent_chunk_loaded_counter != chunk.adjacent_chunk_loaded_counter {
            return None;
        }
        if o.has_orphan_structures {
            let in_range = o.is_player_in_range(0, PlayerInRange::True);
            levels.push((
                (chunk.wx, chunk.wy),
                z,
                in_range,
                o.is_orphan_structure_square,
            ));
        }
    }
    Some(levels)
}

/// The buildings of the squares of a chunk and of those next to it (`IsoMetaGrid.getAssociatedBuildingAt`).
fn buildings_near(meta: &IsoMetaGrid, (wx, wy): (i32, i32)) -> Vec<BuildingRef> {
    let mut near = Vec::new();
    for y in wy * 8 - 1..=wy * 8 + 8 {
        for x in wx * 8 - 1..=wx * 8 + 8 {
            if let Some(b) = meta.get_associated_building_at(x, y) {
                if !near.contains(&b) {
                    near.push(b);
                }
            }
        }
    }
    near
}

type WallCache = HashMap<(i32, i32), (Option<ChunkSource>, BTreeMap<i32, WallLevelData>)>;

/// `LightingJNI.updateChunk` of one chunk: its squares as the library is fed them, but for the sky light and the squares seen
/// in this session, which `FedWindow::state` adds. `source` and `coloured` are what they were made from.
struct FedChunk {
    source: ChunkSource,
    coloured: bool,
    squares: Arc<Vec<VisSquare>>,
}

/// A window's chunks for a new library state.
struct FedWindow {
    center: (i32, i32),
    radius: i32,
    sky: Option<i32>,
    chunks: Vec<Arc<Vec<VisSquare>>>,
    /// every chunk is here as it is now
    whole: bool,
}

impl FedWindow {
    /// The squares of `p`'s chunks: the ones `fed` still holds, and the changed ones made again, the nearest first. Once
    /// `budget` of them were made the others are as they were, or left out: `fed` keeps the made ones for the next call.
    fn new(
        p: &Prepared,
        fed: &mut HashMap<(i32, i32), FedChunk>,
        sm: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
        alias: &zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
        sky: Option<i32>,
        budget: usize,
    ) -> Self {
        fed.retain(|k, _| p.handles.contains_key(k));
        let (mut made, mut whole) = (0, true);
        let grid = StaticsGrid {
            st: &p.st,
            handles: &p.handles,
        };
        let mut chunks: Vec<&IsoChunk> = p.st.chunks.iter().collect();
        chunks.sort_by_key(|c| (c.wx - p.center.0).abs().max((c.wy - p.center.1).abs()));
        let chunks = chunks
            .into_iter()
            .filter_map(|c| {
                let source = ChunkSource::of(p, (c.wx, c.wy));
                if let Some(f) = fed
                    .get(&(c.wx, c.wy))
                    .filter(|f| Some(f.source) == source && f.coloured == sky.is_some())
                {
                    return Some(Arc::clone(&f.squares));
                }
                if made == budget {
                    whole = false;
                    let old = fed.get(&(c.wx, c.wy));
                    let old = old.filter(|f| f.coloured == sky.is_some());
                    return old.map(|f| Arc::clone(&f.squares));
                }
                made += 1;
                let squares: Vec<_> = (c.get_min_level()..=c.get_max_level())
                    .flat_map(|z| c.get_squares_for_level(z).iter().flatten())
                    .map(|q| {
                        let mut v = feed_square(sm, alias, &grid, q, 0);
                        if let Some(sky) = sky {
                            // updateChunk's colour arguments (squareSet, squareSetLightTransmission)
                            v.colour = feed_colour_inputs(sm, alias, &grid, q, sky);
                        }
                        v
                    })
                    .collect();
                let squares = Arc::new(squares);
                if let Some(source) = source {
                    let fresh = FedChunk {
                        source,
                        coloured: sky.is_some(),
                        squares: Arc::clone(&squares),
                    };
                    fed.insert((c.wx, c.wy), fresh);
                }
                Some(squares)
            })
            .collect();
        FedWindow {
            center: p.center,
            radius: p.radius,
            sky,
            chunks,
            whole,
        }
    }

    /// The squares fed to a new library state, without its first pass. `seen`: the squares the player has seen in this
    /// session, what the original keeps in `JNILighting.vis` bit 0 of a square that stays loaded (a square of a chunk that
    /// was unloaded comes back through its saved `vis` byte, `Scene::remember_seen`).
    fn state(&self, seen: &HashSet<(i32, i32, i32)>) -> LightingState {
        let width = 2 * self.radius + 1;
        let (wx, wy) = (self.center.0 - width / 2, self.center.1 - width / 2);
        let mut ls = LightingState::new(wx, wy, width);
        for v in self.chunks.iter().flat_map(|c| c.iter()) {
            let mut v = v.clone();
            v.seen_fed |= seen.contains(&(v.x, v.y, v.z - LEVEL_OFFSET));
            if let Some(sky) = self.sky.filter(|_| v.colour.open_air) {
                v.colour.light_level = sky;
            }
            ls.set_square(v);
        }
        ls
    }
}

impl CutawayView {
    pub fn new() -> Self {
        Self::with_radius(DEFAULT_WINDOW_RADIUS)
    }

    /// A view over a chunk map of `2 * radius + 1` chunks a side (`IsoChunkMap.chunkGridWidth`).
    pub fn with_radius(radius: i32) -> Self {
        Self {
            radius,
            ..Self::default()
        }
    }

    /// `PerformanceSettings.lightingThread`: `Some(lightingFps)` runs the lighting passes on their own thread, at most
    /// that many a second, as the original's `LightingThread` (a frame shows the last finished pass); `None` (the
    /// default) runs them inline in `update` whenever their inputs change, so a single frame (`--shot`) is complete.
    pub fn set_lighting_thread(&mut self, fps: Option<i32>) -> Result<(), String> {
        self.lighting_thread = fps
            .map(|fps| LightingThread::spawn(fps, self.seen.clone()))
            .transpose()?;
        self.published = None;
        self.prepared = None;
        self.fed.clear();
        self.walls.clear();
        Ok(())
    }

    /// Is a pass still on the lighting thread?
    pub fn lighting_busy(&self) -> bool {
        self.lighting_thread.as_ref().is_some_and(|t| t.in_flight)
    }

    /// The character state `LightingJNI.updatePlayer` reads, for the following frames (`None`: the oracle's constants).
    pub fn set_vision(&mut self, vision: Option<CutawayVision>) {
        self.vision = vision;
    }

    /// Answer every isCouldSee/isCanSee with false, as the headless `cutaway` oracle does (its probe has no lighting
    /// thread), so the view can be compared with that oracle's output.
    pub fn set_nothing_visible(&mut self, on: bool) {
        self.nothing_visible = on;
    }

    /// `GameTime.getSkyLightLevel()` of the climate (`render_settings::sky_light_level`). `Some` turns the colour half of the
    /// lighting on for the following frames; `None` leaves the squares unlit (the old behaviour).
    pub fn set_sky_light(&mut self, sky: Option<i32>) {
        if self.sky_light != sky {
            self.sky_light = sky;
            self.colour_dirty = true;
            if sky.is_none() {
                self.light_map = None;
                self.light_map_prev = None;
            }
        }
    }

    /// A light switch changed: the lights are read again from the loaded rooms and objects.
    pub fn lights_changed(&mut self) {
        self.relight = true;
        self.colour_dirty = true;
        if self.lighting_thread.is_none() {
            self.light_map = None;
        }
    }

    /// The power inputs of `LightingJNI.checkLights` (`IsoWorld.isHydroPowerOn`, `GameTime.getNight`). `Some` feeds the room
    /// lights and placed lamps of the loaded rooms and objects to the colour half; `None` feeds none.
    pub fn set_light_power(&mut self, power: Option<LightPower>) {
        if self.light_power != power {
            self.light_power = power;
            if self.lighting_thread.is_some() {
                // the published map stays on screen until the thread's next pass replaces it
                self.colour_dirty = true;
            } else {
                self.light_map = None;
            }
        }
    }

    /// The lights of `LightingJNI.checkLights` that are not in the squares, for the following frames: the torches that are on
    /// now and the lamps of the vehicles.
    pub fn set_moving_lights(&mut self, lamps: Vec<Lamp>, torches: &[Torch]) {
        let mut next = MovingLights {
            lamps,
            torches: self.moving.torches.clone(),
        };
        next.check_torches(torches);
        if self.moving != next {
            self.moving = next;
            self.colour_dirty = true;
            // the published map of the lighting thread stays on screen until its next pass
            if self.lighting_thread.is_none() {
                self.light_map = None;
            }
        }
    }

    /// `IsoRoom.roomLights` ids of a room (`IsoMetaGrid.iso_rooms` index) in the last light feed: what
    /// `IsoRoom.findRoomLightByID` finds.
    pub fn room_light_ids(&self, room: usize) -> Vec<i32> {
        self.room_lights
            .iter()
            .filter(|(r, _)| *r == room)
            .map(|(_, id)| *id)
            .collect()
    }

    /// The square lights of the last `update`, or `None` while the colour half is off.
    pub fn light_map(&self) -> Option<Arc<LightMap>> {
        self.light_map.clone()
    }

    /// The chunks (wx, wy) whose square lights changed since the last call (the original invalidates the level of the chunk:
    /// `JNILighting.updateFBORenderChunk` -> `FBORenderLevels.invalidateLevel`).
    pub fn take_light_changed(&mut self) -> Vec<(i32, i32)> {
        std::mem::take(&mut self.light_changed)
    }

    /// The squares (x, y, level) that became seen since the last call, for `Scene::remember_seen` (the chunk's `vis` byte).
    pub fn take_new_seen(&mut self) -> Vec<(i32, i32, i32)> {
        std::mem::take(&mut self.seen_new)
    }

    /// `IsoGridSquare.isSeen(0)` of a square (x, y, level) as the view remembers it.
    pub fn is_seen(&self, x: i32, y: i32, z: i32) -> bool {
        self.seen.contains(&(x, y, z))
    }

    /// The view-cone shadow (`VisibilityPolygon2`) of the last `update`.
    pub fn vision_shadow(&self) -> &VisionShadow {
        &self.shadow
    }

    /// The frame computed by the last `update`.
    pub fn frame(&self) -> &CutawayFrame {
        &self.last
    }

    /// One frame for player 0. `time_ms` is the frame clock (`System.currentTimeMillis` of the original, passed in so the
    /// simulation core reads no wall clock). Returns the chunks (wx, wy) whose cut walls changed since the last call.
    pub fn update(
        &mut self,
        scene: &Scene,
        player: CutawayPlayer,
        time_ms: i64,
    ) -> Vec<(i32, i32)> {
        let Some(state) = scene.state.as_ref() else {
            return Vec::new();
        };
        let center = (fastfloor(player.x / 8.0), fastfloor(player.y / 8.0));
        let stamps = window_stamps(scene, center, self.radius);
        let stale = self
            .prepared
            .as_ref()
            .is_none_or(|p| p.center != center || p.stamps != stamps);
        // With the lighting thread (the live game) the frame that publishes a chunk is already the longest: it still draws
        // with the old window, if the player is in it, and the next frame makes the new one. A row of chunks arrives in
        // several publications at the window's edge: while nothing changed near the player they share one new window.
        let first = stale && self.stale_since.is_none();
        let since = *self.stale_since.get_or_insert(time_ms);
        let live = self.published.is_some();
        let old = self.prepared.as_ref().filter(|_| live);
        let far = !first
            && time_ms - since < FAR_WAIT_MS
            && old.is_some_and(|p| p.same_near(center, &stamps));
        let wait = stale && (far || first && old.is_some_and(|p| p.handles.contains_key(&center)));
        if !wait {
            self.stale_since = None;
        }
        if stale && !wait {
            let _t = zomboid_engine::perf::span("cutaway: new window");
            self.prepared = Some(prepare(
                scene,
                center,
                stamps,
                self.prepared.take(),
                &mut self.walls,
                self.radius,
            ));
        }
        let Some(p) = self.prepared.as_mut() else {
            return Vec::new();
        };
        // around the player also while a far change waits for its window
        let near_center = if far { center } else { p.center };
        let center = p.center;
        let meta = &state.world.meta_grid;
        let sm = &state.world.sprites;
        let alias = &state.world.alias;
        let (fx, fy, fz) = (
            fastfloor(player.x),
            fastfloor(player.y),
            fastfloor(player.z),
        );
        // isCouldSee/isCanSee: the visibility half of the native lighting, recomputed when the player's square or look moves
        let args = player_args(
            self.vision.as_ref(),
            &mut self.lerp,
            &p.st,
            &p.handles,
            &player,
        );
        let key = vis_key(&player, &args);
        let mut computed = false;
        let t = zomboid_engine::perf::span("cutaway: light thread fed");
        if let Some(thread) = self.lighting_thread.as_mut() {
            // LightingThread: take the passes that finished, then hand the next one over when its inputs changed and the
            // thread is free, at most `lightingFps` a second (Display.sync)
            let mut finished = Vec::new();
            while let Ok(r) = thread.results.try_recv() {
                thread.in_flight = false;
                finished.push(r);
            }
            let sky = self.sky_light;
            let full = p.thread_fed != Some(sky);
            let vision = full || p.thread_key != Some(key);
            // not on a frame that published a chunk or made the window: the next one hands it over
            let due = thread
                .last_start
                .is_none_or(|t| time_ms - t >= 1000 / i64::from(thread.fps))
                && !(stale && !far && self.published.is_some());
            let ask = !thread.in_flight && (vision || self.colour_dirty) && due;
            let budget = if self.published.is_some() {
                FED_PER_FRAME
            } else {
                usize::MAX
            };
            let window =
                (ask && full).then(|| FedWindow::new(p, &mut self.fed, sm, alias, sky, budget));
            let whole = window.as_ref().is_none_or(|w| w.whole);
            let waited = (thread.last_start).is_some_and(|t| time_ms - t >= FED_WAIT_MS);
            if ask && (whole || waited) {
                let colour = sky.map(|sky| {
                    let power = self.light_power;
                    let relight = std::mem::take(&mut self.relight);
                    let feed = match p.feed.take().filter(|f| f.0 == power && !relight) {
                        Some((_, feed)) => feed,
                        None => {
                            let window = (center, p.radius);
                            light_feed(meta, sm, alias, &p.st, &p.handles, window, power)
                        }
                    };
                    p.feed = Some((power, feed.clone()));
                    self.room_lights = room_light_ids(&feed);
                    (
                        sky,
                        feed.with_moving(&self.moving, window_tiles(center, p.radius)),
                    )
                });
                if thread
                    .jobs
                    .send(LightJob {
                        window,
                        player: args.player,
                        vision,
                        colour,
                    })
                    .is_ok()
                {
                    thread.in_flight = true;
                    thread.last_start = Some(time_ms);
                    p.thread_fed = whole.then_some(sky);
                    p.thread_key = Some(key);
                    self.colour_dirty = false;
                }
            }
            // the view's first pass: wait for it, so no frame is drawn before there is any visibility
            if self.published.is_none() && finished.is_empty() && thread.in_flight {
                if let Ok(r) = thread.results.recv() {
                    thread.in_flight = false;
                    finished.push(r);
                }
            }
            for r in finished {
                match r {
                    Ok(r) => {
                        self.published = Some(Arc::new(r.snapshot));
                        for sq in r.seen_new {
                            if self.seen.insert(sq) {
                                self.seen_new.push(sq);
                            }
                        }
                        if let Some((map, changed)) = r.colour {
                            self.light_changed.extend(changed);
                            self.light_changed.sort_unstable();
                            self.light_changed.dedup();
                            self.light_map_prev = Some(Arc::clone(&map));
                            self.light_map = Some(map);
                        }
                    }
                    Err(e) => eprintln!("{e}"),
                }
            }
        } else if p.lighting.is_none() || p.lighting_sky != self.sky_light {
            // a new window, a changed world or the sky: feed every square to a new library state (`updateChunk`)
            let window = FedWindow::new(p, &mut self.fed, sm, alias, self.sky_light, usize::MAX);
            let mut ls = window.state(&self.seen);
            ls.player = args.player;
            ls.update(true);
            p.lighting = Some((ls, key));
            p.lighting_sky = self.sky_light;
            self.light_map = None;
            computed = true;
        } else if let Some((ls, k)) = p.lighting.as_mut().filter(|l| l.1 != key) {
            // `updatePlayer` and the next pass over the squares the library already holds: the seen flags are the ones of the
            // previous pass, so what was seen stays seen (0x1800041a0 keeps the old bit 0)
            ls.player = args.player;
            ls.update(false);
            *k = key;
            self.light_map = None;
            computed = true;
        }
        if computed {
            if let Some((ls, _)) = p.lighting.as_ref() {
                for (k, s) in &ls.squares {
                    if s.flags & 1 != 0 {
                        let sq = (k.0, k.1, k.2 - LEVEL_OFFSET);
                        if self.seen.insert(sq) {
                            self.seen_new.push(sq);
                        }
                    }
                }
            }
        }
        drop(t);
        let t = zomboid_engine::perf::span("cutaway: shadow of the view");
        // `Drawer.calculateVisibilityPolygonNew`, redone when the position, the look, the cone or the walls changed
        {
            let look_angle = self.vision.as_ref().map_or_else(
                || player.forward.1.atan2(player.forward.0),
                |v| v.look_angle,
            );
            let cone = args.player.cone;
            let skey = [
                player.x.to_bits(),
                player.y.to_bits(),
                fz as u32,
                cone.to_bits(),
                look_angle.to_bits(),
            ];
            if p.shadow_key != Some(skey) {
                p.shadow_key = Some(skey);
                let width = 2 * p.radius + 1;
                let (x_min, y_min) = ((center.0 - width / 2) * 8, (center.1 - width / 2) * 8);
                let mut look = Vector2::default();
                look.set_length_and_direction(look_angle, 1.0);
                let mut near: Vec<(i32, i32)> = p
                    .handles
                    .keys()
                    .copied()
                    .filter(|(wx, wy)| {
                        (wx - near_center.0).abs() <= ON_SCREEN_RADIUS
                            && (wy - near_center.1).abs() <= ON_SCREEN_RADIUS
                    })
                    .collect();
                // `chunkMap.getChunks()` order: rows, then columns
                near.sort_unstable_by_key(|&(wx, wy)| (wy, wx));
                for &(wx, wy) in &near {
                    if !p.vispoly.contains_key(&(wx, wy, fz)) {
                        let d = chunk_level_data(&p.st, &p.handles, sm, alias, wx, wy, fz);
                        p.vispoly.insert((wx, wy, fz), d);
                    }
                }
                let chunks: Vec<&ChunkLevelData> = near
                    .iter()
                    .filter_map(|&(wx, wy)| p.vispoly.get(&(wx, wy, fz)))
                    .collect();
                let inside_tree = square_at(&p.st, &p.handles, fx, fy, fz).is_some_and(|sq| {
                    sq.objects.iter().any(|o| {
                        matches!(o.kind, ObjectKind::IsoTree(_))
                            && o.sprite.is_some_and(|s| {
                                sm.sprite(s).properties.has(IsoFlagType::blocksight)
                            })
                    })
                });
                p.shadow = Arc::new(calculate_visibility_polygon_new(&ShadowInput {
                    px: player.x,
                    py: player.y,
                    vision_cone: cone,
                    look_angle_radians: look_angle,
                    look,
                    bounds: MapBounds {
                        x_min,
                        y_min,
                        x_max: x_min + width * 8,
                        y_max: y_min + width * 8,
                    },
                    inside_tree,
                    chunks: &chunks,
                }));
            }
            self.shadow = VisionShadow {
                verts: Arc::clone(&p.shadow),
                level: fz,
            };
        }
        drop(t);
        let _t = zomboid_engine::perf::span("cutaway: walls and roofs");
        let vis_source: &dyn VisFlags = match (&self.published, p.lighting.as_ref()) {
            (Some(published), _) if self.lighting_thread.is_some() => published.as_ref(),
            (_, Some((lstate, _))) if self.lighting_thread.is_none() => lstate,
            _ => return Vec::new(),
        };
        if let (Some(sky), None, Some((lstate, _))) =
            (self.sky_light, &self.light_map, p.lighting.as_ref())
        {
            let feed = light_feed(
                meta,
                sm,
                alias,
                &p.st,
                &p.handles,
                (center, p.radius),
                self.light_power,
            );
            self.room_lights = room_light_ids(&feed);
            let feed = feed.with_moving(&self.moving, window_tiles(center, p.radius));
            let map: LightMap = colour_pass(lstate, &feed.lamps, &feed.rooms, &feed.torches, sky)
                .map(|((x, y, z), o)| ((x, y, z - LEVEL_OFFSET), square_light(&o)))
                .collect();
            let changed = light_changed_chunks(self.light_map_prev.as_deref(), &map);
            self.light_changed.extend(changed);
            self.light_changed.sort_unstable();
            self.light_changed.dedup();
            let map = Arc::new(map);
            self.light_map_prev = Some(Arc::clone(&map));
            self.light_map = Some(map);
        }
        let lighting_vis = LightingVisibility {
            state: vis_source,
            player_x: fx,
            player_y: fy,
            forward_direction: IsoDirections::from_angle_xy(player.forward.0, player.forward.1)
                .ordinal(),
        };
        let vis: &dyn Visibility = if self.nothing_visible {
            &NothingVisible
        } else {
            &lighting_vis
        };
        let mut on_screen: Vec<usize> = p
            .handles
            .iter()
            .filter(|((wx, wy), _)| {
                (wx - near_center.0).abs() <= ON_SCREEN_RADIUS
                    && (wy - near_center.1).abs() <= ON_SCREEN_RADIUS
            })
            .map(|(_, &i)| i)
            .collect();
        on_screen.sort_by_key(|&i| (p.st.chunks[i].wy, p.st.chunks[i].wx));
        for &i in &p.handles.values().copied().collect::<Vec<_>>() {
            let near = on_screen.contains(&i);
            let (zmin, zmax) = (
                p.st.chunks[i].get_min_level(),
                p.st.chunks[i].get_max_level(),
            );
            for z in zmin..=zmax {
                p.cut.render_levels(i, 0).set_on_screen(z, near);
            }
        }
        macro_rules! env {
            ($frame:expr, $players:expr) => {
                Env {
                    st: &mut p.st,
                    cell: &mut p.cell,
                    meta,
                    sm,
                    alias,
                    frame: $frame,
                    players: $players,
                    vis,
                    current_time_millis: time_ms,
                    fbo_render_chunk: true,
                    tile_scale: TILE_SCALE,
                }
            };
        }
        let sq: Option<Sq> = {
            let e = env!(FrameState::default(), [None; 4]);
            e.sq(fx, fy, fz).map(|s| (s.x, s.y, s.z))
        };
        let frame = FrameState {
            player_index: 0,
            cam_character_x: player.x,
            cam_character_y: player.y,
            cam_character_z: player.z,
            cam_character_square: sq,
            off_x: x_to_screen(player.x, player.y, TILE_SCALE) - OFFSCREEN.0 as f32 / 2.0,
            off_y: y_to_screen(player.x, player.y, player.z, 0, TILE_SCALE)
                - OFFSCREEN.1 as f32 / 2.0,
            offscreen_width: OFFSCREEN.0,
            offscreen_height: OFFSCREEN.1,
            zoom: 1.0,
            ..FrameState::default()
        };
        let pstate = PlayerState {
            x: player.x,
            y: player.y,
            z: player.z,
            forward_x: player.forward.0,
            forward_y: player.forward.1,
            aiming: false,
            joypad_bind: -1,
            current: sq,
            dirty_recalc_grid_stack: false,
        };
        let mut e = env!(frame, [Some(pstate), None, None, None]);
        let part = zomboid_engine::perf::span("cutaway walls: original frame");
        p.cut.run_frame(&mut e, &on_screen);
        drop(part);
        let part = zomboid_engine::perf::span("cutaway walls: what hides");

        let mut next = CutawayFrame::default();
        let mut flagged_squares: Vec<Sq> = Vec::new();
        let mut roofs: Vec<Sq> = Vec::new();
        // what FBORenderCell does not draw of the levels from the player's up (below ground only the player's level and
        // the ones under it are drawn at all)
        if fz >= 0 {
            if p.above.as_ref().is_none_or(|(z, _)| *z != fz) {
                self.above.retain(|k, _| p.handles.contains_key(k));
                self.hiding.retain(|k, _| p.handles.contains_key(k));
                let mut window = Vec::with_capacity(p.handles.len());
                for (&key, &i) in &p.handles {
                    let revision = revision_of(&p.stamps, p.center, p.radius, key);
                    if let Some(a) = (self.above.get(&key))
                        .filter(|a| revision != 0 && (a.0, a.1) == (revision, fz))
                    {
                        window.push((key, Arc::clone(&a.2)));
                        continue;
                    }
                    let mut above: Vec<SquareAbove> = Vec::new();
                    let c = &e.st.chunks[i];
                    for z in fz.max(c.get_min_level())..=c.get_max_level() {
                        for q in c.get_squares_for_level(z).iter().flatten() {
                            let fascias: Vec<usize> = q
                                .objects
                                .iter()
                                .enumerate()
                                .filter(|(_, o)| {
                                    o.sprite.is_some_and(|s| sm.sprite(s).fascia_edge.is_some())
                                })
                                .map(|(k, _)| k)
                                .collect();
                            // shouldHideElevatedFloor: only of an object with one of the two floor heights
                            let elevated = (q.objects.iter().enumerate())
                                .filter(|(_, o)| {
                                    z == fz
                                        && o.sprite.is_some_and(|s| {
                                            let p = &sm.sprite(s).properties;
                                            p.has(IsoFlagType::FloorHeightOneThird)
                                                || p.has(IsoFlagType::FloorHeightTwoThirds)
                                        })
                                })
                                .map(|(k, _)| k)
                                .collect::<Vec<_>>();
                            if z > fz || !fascias.is_empty() || !elevated.is_empty() {
                                above.push(((q.x, q.y, q.z), fascias, elevated));
                            }
                        }
                    }
                    let above = Arc::new(above);
                    self.above.insert(key, (revision, fz, Arc::clone(&above)));
                    window.push((key, above));
                }
                p.above = Some((fz, window));
            }
            let now = p.cut.hiding_state(0, fz);
            let same = p.hiding.as_ref().filter(|h| h.0 == now);
            if let Some((_, squares, objects)) = same {
                next.hidden = Arc::clone(squares);
                next.hidden_objects = Arc::clone(objects);
            } else {
                let (mut hidden, mut hidden_objects) = (BTreeSet::new(), BTreeSet::new());
                let collapsed = p.cut.get_collapsed_buildings(0).to_vec();
                let orphans: HashMap<_, _> = (p.handles.iter())
                    .map(|(&k, &i)| (k, orphan_levels(&p.cut, (i, &e.st.chunks[i]), fz)))
                    .collect();
                for (key, above) in p.above.iter().flat_map(|(_, above)| above) {
                    let source = ChunkSource::new(&p.stamps, p.center, p.radius, &p.handles, *key);
                    // `None`: the orphan structures of a chunk are worked out again on the way
                    let around: Option<Vec<OrphanLevel>> = (0..9)
                        .filter_map(|i| orphans.get(&(key.0 + i % 3 - 1, key.1 + i / 3 - 1)))
                        .try_fold(Vec::new(), |mut all, levels| {
                            all.extend(levels.as_ref()?);
                            Some(all)
                        });
                    let kept = (self.hiding.get(key))
                        .filter(|h| Some(h.source) == source && h.level == fz);
                    let near = kept.map_or_else(|| buildings_near(meta, *key), |h| h.near.clone());
                    let collapsed: Vec<_> =
                        (collapsed.iter().filter(|b| near.contains(b)).copied()).collect();
                    if let Some(h) = kept
                        .filter(|h| h.collapsed == collapsed && Some(&h.orphans) == around.as_ref())
                    {
                        hidden.extend(&h.hidden);
                        hidden_objects.extend(&h.objects);
                        continue;
                    }
                    let (mut squares, mut objects) = (Vec::new(), Vec::new());
                    for (s, fascias, elevated) in above.iter() {
                        let s = *s;
                        if s.2 > fz && !p.cut.should_render_building_square(&e, 0, s) {
                            squares.push(s);
                            continue;
                        }
                        if s.2 == fz {
                            for &k in elevated {
                                if p.cut.should_hide_elevated_floor(&e, 0, s, k) {
                                    objects.push((s.0, s.1, s.2, k as u32));
                                }
                            }
                        }
                        for &k in fascias {
                            if e.is_fascia(s, k) && p.cut.should_hide_fascia(&e, 0, s, k) {
                                objects.push((s.0, s.1, s.2, k as u32));
                            }
                        }
                    }
                    hidden.extend(&squares);
                    hidden_objects.extend(&objects);
                    if let (Some(source), Some(orphans)) = (source, around) {
                        let hiding = ChunkHiding {
                            source,
                            level: fz,
                            near,
                            collapsed,
                            orphans,
                            hidden: squares,
                            objects,
                        };
                        self.hiding.insert(*key, hiding);
                    }
                }
                next.hidden = Arc::new(hidden);
                next.hidden_objects = Arc::new(hidden_objects);
                // (working them out brings stale orphan structures up to date: the state after it)
                p.hiding = Some((
                    p.cut.hiding_state(0, fz),
                    Arc::clone(&next.hidden),
                    Arc::clone(&next.hidden_objects),
                ));
            }
        }
        drop(part);
        let part = zomboid_engine::perf::span("cutaway walls: cut squares");
        for &i in &on_screen {
            let (zmin, zmax) = (
                e.st.chunks[i].get_min_level(),
                e.st.chunks[i].get_max_level(),
            );
            for z in zmin..=zmax {
                for q in e.st.chunks[i].get_squares_for_level(z).iter().flatten() {
                    let roof = |o: &IsoObject| {
                        matches!(
                            tile_type(&e, o),
                            IsoObjectType::WestRoofB
                                | IsoObjectType::WestRoofM
                                | IsoObjectType::WestRoofT
                        )
                    };
                    if z == fz && q.room.is_none() && q.objects.iter().any(roof) {
                        roofs.push((q.x, q.y, q.z));
                    }
                    let f = q.get_player_cutaway_flag(0, time_ms, true);
                    if f != 0 {
                        next.flagged.insert((q.x, q.y, q.z), f);
                        flagged_squares.push((q.x, q.y, q.z));
                    }
                }
            }
        }
        // squares whose wall can be cut: the flagged ones, and for a WallSE corner the square east of a cut north wall and
        // the square south of a cut west wall
        let mut candidates: Vec<Sq> = flagged_squares.clone();
        for (&(x, y, z), &f) in &next.flagged {
            if f & 1 != 0 {
                candidates.push((x + 1, y, z));
            }
            if f & 2 != 0 {
                candidates.push((x, y + 1, z));
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        for (x, y, z) in candidates {
            let Some(square) = e.sq(x, y, z) else {
                continue;
            };
            wall_cutaways(&e, square, fz, vis, &mut next);
        }
        drop(part);
        let _part = zomboid_engine::perf::span("cutaway walls: fades");
        next.alphas = AlphaFrame {
            e: &e,
            cut: &p.cut,
            light: self.light_map.as_deref(),
            atlas: &scene.atlas,
            player: (player.x, player.y, player.z),
        }
        .run(&next.flagged, &roofs);
        let changed = next.changed_chunks(&self.last);
        self.last = next;
        changed
    }
}

impl Prepared {
    /// Whether the chunks within `DEFAULT_WINDOW_RADIUS` of `center` are in this window as they are in `stamps`.
    fn same_near(&self, center: (i32, i32), stamps: &[((i32, i32), u64)]) -> bool {
        (stamps.iter())
            .filter(|((wx, wy), _)| {
                (wx - center.0).abs().max((wy - center.1).abs()) <= DEFAULT_WINDOW_RADIUS
            })
            .all(|s| self.stamps.contains(s))
    }
}

/// The squares of a window for `testVisionAdjacent` (`square_at` over the window's chunks).
struct StaticsGrid<'a> {
    st: &'a ChunkStatics,
    handles: &'a HashMap<(i32, i32), usize>,
}

impl GetSquare for StaticsGrid<'_> {
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        square_at(self.st, self.handles, x, y, z)
    }
}

/// `VisibilityPolygon2.ChunkLevelData.recreate` of one chunk level: what it reads of each square, from the window's chunks.
fn chunk_level_data(
    st: &ChunkStatics,
    handles: &HashMap<(i32, i32), usize>,
    sm: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
    alias: &zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
    wx: i32,
    wy: i32,
    level: i32,
) -> ChunkLevelData {
    use zomboid_engine::zombie::iso::iso_grid_square::TestResults;
    let grid = StaticsGrid { st, handles };
    let mut squares: [Option<SquareFacts>; 64] = std::array::from_fn(|_| None);
    if let Some(&i) = handles.get(&(wx, wy)) {
        let c = &st.chunks[i];
        if level >= c.get_min_level() && level <= c.get_max_level() {
            for (k, slot) in squares.iter_mut().enumerate() {
                let (lx, ly) = ((k % 8) as i32, (k / 8) as i32);
                let Some(sq) = c.get_grid_square(lx, ly, level) else {
                    continue;
                };
                let solid = sq.has(IsoFlagType::solid);
                let has_tree = sq.has_type(IsoObjectType::tree);
                let tree_blocks_sight = sq.objects.iter().any(|o| {
                    matches!(o.kind, ObjectKind::IsoTree(_))
                        && o.sprite
                            .is_some_and(|s| sm.sprite(s).properties.has(IsoFlagType::blocksight))
                });
                let wall = |dx, dy| {
                    !solid
                        && !has_tree
                        && sq.test_vision_adjacent(sm, alias, &grid, dx, dy, 0, false, false, false)
                            == TestResults::Blocked
                };
                *slot = Some(SquareFacts {
                    x: sq.x,
                    y: sq.y,
                    solid,
                    has_tree,
                    tree_blocks_sight,
                    vision_blocked_north: wall(0, -1),
                    vision_blocked_west: wall(-1, 0),
                });
            }
        }
    }
    ChunkLevelData::recreate(wx, wy, &squares)
}

/// Put back what a view changes in its copy of a chunk (the cutaway flags and the load state).
fn restore_chunk(copy: &mut IsoChunk, chunk: &IsoChunk) {
    copy.loaded = chunk.loaded;
    copy.adjacent_chunk_loaded_counter = chunk.adjacent_chunk_loaded_counter;
    for z in chunk.get_min_level()..=chunk.get_max_level() {
        for q in chunk.get_squares_for_level(z).iter().flatten() {
            let (x, y) = (q.x - chunk.wx * 8, q.y - chunk.wy * 8);
            let flags = |s: &IsoGridSquare| {
                (
                    s.player_cutaway_flags,
                    s.player_cutaway_flag_lock_until_times,
                    s.target_player_cutaway_flags,
                )
            };
            if copy.get_grid_square(x, y, z).map(flags) == Some(flags(q)) {
                continue;
            }
            if let Some(to) = copy.get_grid_square_mut(x, y, z) {
                to.player_cutaway_flags = q.player_cutaway_flags;
                to.player_cutaway_flag_lock_until_times = q.player_cutaway_flag_lock_until_times;
                to.target_player_cutaway_flags = q.target_player_cutaway_flags;
            }
        }
    }
}

/// The window around `center`. The chunks of `old` whose revision is the same are taken from it instead of copied again.
fn prepare(
    scene: &Scene,
    center: (i32, i32),
    stamps: Vec<((i32, i32), u64)>,
    old: Option<Prepared>,
    walls: &mut WallCache,
    radius: i32,
) -> Prepared {
    let part = zomboid_engine::perf::span("cutaway window: chunk copies");
    let mut kept: HashMap<(i32, i32), IsoChunk> = HashMap::new();
    if let Some(old) = old {
        let same: HashSet<_> = old.stamps.into_iter().filter(|s| s.1 != 0).collect();
        let same: HashSet<_> = (stamps.iter().filter(|s| same.contains(s)))
            .map(|s| s.0)
            .collect();
        let chunks = old.st.chunks.into_iter().map(|c| ((c.wx, c.wy), c));
        kept.extend(chunks.filter(|(k, _)| same.contains(k)));
    }
    let state = scene.state.as_ref();
    let width = 2 * radius + 1;
    let mut st = ChunkStatics {
        chunk_grid_width: width,
        chunk_width_in_tiles: width * 8,
        world_xa: center.0 * 8,
        world_ya: center.1 * 8,
        ..ChunkStatics::default()
    };
    if let Some(state) = state {
        for &((wx, wy), _) in &stamps {
            if let Some(c) = state.chunk_at(wx, wy) {
                st.chunks.push(match kept.remove(&(wx, wy)) {
                    Some(mut copy) => {
                        restore_chunk(&mut copy, c);
                        copy
                    }
                    None => c.clone(),
                });
            }
        }
    }
    drop(part);
    let _part = zomboid_engine::perf::span("cutaway window: walls of the chunks");
    let mut cell = IsoCell::new(0, 0, &st);
    let mut handles = HashMap::new();
    {
        let cm = &mut cell.chunk_map[0];
        cm.ignore = false;
        cm.set_initial_pos(center.0, center.1);
        let mut swap = vec![None; (width * width) as usize];
        cm.chunks_swap_b = vec![None; (width * width) as usize];
        cm.read_buffer_a = true;
        for (i, c) in st.chunks.iter_mut().enumerate() {
            let x = c.wx - center.0 + width / 2;
            let y = c.wy - center.1 + width / 2;
            handles.insert((c.wx, c.wy), i);
            if x < 0 || y < 0 || x >= width || y >= width {
                continue;
            }
            swap[(width * y + x) as usize] = Some(i);
            c.loaded = true;
        }
        cm.chunks_swap_a = swap;
    }
    for p in cell.player_window_peeking_room_id.iter_mut() {
        *p = -1;
    }
    let mut p = Prepared {
        feed: None,
        lighting: None,
        lighting_sky: None,
        thread_fed: None,
        thread_key: None,
        center,
        radius,
        stamps,
        st,
        cell,
        // (a changed chunk makes a new `Prepared`)
        cut: FboRenderCutaways {
            buildings_in_front: Some(HashMap::new()),
            ..FboRenderCutaways::new()
        },
        handles,
        above: None,
        hiding: None,
        vispoly: HashMap::new(),
        shadow_key: None,
        shadow: Arc::new(Vec::new()),
    };
    let (Some(state), n) = (state, p.st.chunks.len()) else {
        return p;
    };
    let vis = NothingVisible;
    let meta = &state.world.meta_grid;
    let sm = &state.world.sprites;
    let alias = &state.world.alias;
    macro_rules! env {
        () => {
            Env {
                st: &mut p.st,
                cell: &mut p.cell,
                meta,
                sm,
                alias,
                frame: FrameState::default(),
                players: [None; 4],
                vis: &vis,
                current_time_millis: 0,
                fbo_render_chunk: true,
                tile_scale: TILE_SCALE,
            }
        };
    }
    // IsoChunk.checkAdjacentChunks, per chunk in load order, with every chunk already in the map
    for i in 0..n {
        let (wx, wy) = (p.st.chunks[i].wx, p.st.chunks[i].wy);
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx != 0 || dy != 0 {
                    let e = env!();
                    if let Some(a) = e.chunk_at(0, wx + dx, wy + dy) {
                        p.st.chunks[a].adjacent_chunk_loaded_counter += 1;
                    }
                }
            }
        }
    }
    // ChunkLevelsData.recreateLevel of every level
    for i in 0..n {
        let (zmin, zmax) = (
            p.st.chunks[i].get_min_level(),
            p.st.chunks[i].get_max_level(),
        );
        let key = (p.st.chunks[i].wx, p.st.chunks[i].wy);
        let source = ChunkSource::of(&p, key);
        if let Some((_, levels)) = walls.get(&key).filter(|w| w.0.is_some() && w.0 == source) {
            let mut levels = levels.clone();
            for d in levels.values_mut() {
                d.chunk = i;
                d.orphan_structures.chunk = i;
                (d.exterior_walls.iter_mut().chain(&mut d.all_walls)).for_each(|w| w.chunk = i);
                d.sloped_surfaces.iter_mut().for_each(|s| s.chunk = i);
            }
            p.cut.chunk_state(i).level_data = levels;
            continue;
        }
        for z in zmin..=zmax {
            let mut e = env!();
            p.cut.recreate_level(&mut e, i, z);
        }
        walls.insert(key, (source, p.cut.chunk_state(i).level_data.clone()));
    }
    walls.retain(|k, _| p.handles.contains_key(k));
    // the orphan structures were just worked out with every chunk in the map: not again at their first use
    for (i, c) in p.st.chunks.iter().enumerate() {
        for d in p.cut.chunk_state(i).level_data.values_mut() {
            if d.level > 0 {
                d.orphan_structures.adjacent_chunk_loaded_counter = c.adjacent_chunk_loaded_counter;
            }
        }
    }
    p
}

pub(crate) fn has_flag(e: &Env, o: &IsoObject, f: IsoFlagType) -> bool {
    o.sprite.is_some_and(|s| e.sm.sprite(s).properties.has(f))
}

pub(crate) fn tile_type(e: &Env, o: &IsoObject) -> IsoObjectType {
    o.sprite
        .map_or(IsoObjectType::MAX, |s| e.sm.sprite(s).tile_type)
}

/// zombie.iso.IsoGridSquare.isWindowOrWindowFrame. NOT PORTED: an IsoThumpable that is a window (player-built).
pub(crate) fn is_window_or_window_frame(e: &Env, o: &IsoObject, north: bool) -> bool {
    if o.sprite.is_none() {
        return false;
    }
    if north && has_flag(e, o, IsoFlagType::windowN) {
        return true;
    }
    if !north && has_flag(e, o, IsoFlagType::windowW) {
        return true;
    }
    matches!(o.kind, ObjectKind::IsoWindowFrame { north: n } if n == north)
}

/// FBORenderCell.renderMinusFloor_DoorOrWall for every wall or door object of one square.
fn wall_cutaways(
    e: &Env,
    square: &IsoGridSquare,
    camera_floor: i32,
    vis: &dyn Visibility,
    out: &mut CutawayFrame,
) {
    let flag = |s: Option<&IsoGridSquare>| {
        s.map_or(0, |s| {
            s.get_player_cutaway_flag(0, e.current_time_millis, true)
        })
    };
    let (x, y, z) = (square.x, square.y, square.z);
    let sq_n = e.sq(x, y - 1, z);
    let sq_s = e.sq(x, y + 1, z);
    let sq_w = e.sq(x - 1, y, z);
    let sq_e = e.sq(x + 1, y, z);
    let flags = CutawayFlags {
        self_: flag(Some(square)),
        n: flag(sq_n),
        s: flag(sq_s),
        w: flag(sq_w),
        e: flag(sq_e),
    };
    let Ok(nb) = CutawayNeighbours::from_squares(e.sm, e.alias, square, sq_n, sq_s, sq_w, sq_e)
    else {
        return;
    };
    let could_see = vis.is_could_see(0, x, y, z);
    let (mut lowest_n, mut lowest_w) = (None, None);
    let (mut door_n, mut door_w, mut window_n, mut window_w) = (false, false, false, false);
    for (i, o) in square.objects.iter().enumerate() {
        let t2 = tile_type(e, o);
        if lowest_n.is_none() && is_window_or_window_frame(e, o, true) && flags.self_ & 1 != 0 {
            window_n = could_see || sq_n.is_some_and(|s| vis.is_could_see(0, s.x, s.y, s.z));
            lowest_n = Some(i);
        }
        if lowest_w.is_none() && is_window_or_window_frame(e, o, false) && flags.self_ & 2 != 0 {
            window_w = could_see || sq_w.is_some_and(|s| vis.is_could_see(0, s.x, s.y, s.z));
            lowest_w = Some(i);
        }
        if lowest_n.is_none()
            && o.sprite.is_some()
            && (t2 == IsoObjectType::doorFrN
                || t2 == IsoObjectType::doorN
                || has_flag(e, o, IsoFlagType::DoorWallN))
            && flags.self_ & 1 != 0
        {
            door_n = could_see || sq_n.is_some_and(|s| vis.is_could_see(0, s.x, s.y, s.z));
            lowest_n = Some(i);
        }
        if lowest_w.is_none()
            && o.sprite.is_some()
            && (t2 == IsoObjectType::doorFrW
                || t2 == IsoObjectType::doorW
                || has_flag(e, o, IsoFlagType::DoorWallW))
            && flags.self_ & 2 != 0
        {
            door_w = could_see || sq_w.is_some_and(|s| vis.is_could_see(0, s.x, s.y, s.z));
            lowest_w = Some(i);
        }
    }
    for (i, o) in square.objects.iter().enumerate() {
        let Some(spr) = o.sprite else { continue };
        let sprite = e.sm.sprite(spr);
        let t = sprite.tile_type;
        let west = t == IsoObjectType::doorFrW || t == IsoObjectType::doorW || sprite.cut_w;
        let north = t == IsoObjectType::doorFrN || t == IsoObjectType::doorN || sprite.cut_n;
        if !(west || north) {
            continue;
        }
        let p = &sprite.properties;
        // IsoGridSquare.circleStencil: true, false for a NeverCutaway object, and false off the camera character's floor
        let mut circle_stencil = !p.has(IsoFlagType::NeverCutaway);
        circle_stencil = circle_stencil && z == camera_floor;
        let wall = t == IsoObjectType::wall;
        let garage = p.has_str(e.alias, "GarageDoor");
        let exterior = p.has(IsoFlagType::exterior);
        let tileset_burnt = sprite.tileset_name.as_deref() == Some("walls_burnt_01");
        let is_window = matches!(o.kind, ObjectKind::IsoWindow(_));
        let is_wall_se = o.is_wall_se(e.sm);
        let (cut, dir, dw) = if is_wall_se || (!(sprite.cut_w && sprite.cut_n) && west) {
            // DoWallLightingW
            let (is_cut, dir) = is_cutaway_w(is_wall_se, flags.self_, flags.n, flags.w, true);
            let is_door = t == IsoObjectType::doorFrW || t == IsoObjectType::doorW;
            let stencil = circle_stencil_edge(
                circle_stencil,
                CircleStencilEdgeInput {
                    is_door,
                    is_window,
                    garage_door: garage,
                    tile_is_wall: wall,
                    transparent: p.has(IsoFlagType::transparentW),
                    tileset_walls_burnt_01: tileset_burnt,
                    exterior,
                    transparent_window: p.has(IsoFlagType::WindowW),
                },
            );
            (
                runs_cutaway_shader(stencil, is_cut),
                dir,
                CutawayDoorWindow {
                    door_n: false,
                    door_w,
                    window_n: false,
                    window_w,
                },
            )
        } else if sprite.cut_w && sprite.cut_n {
            // DoWallLightingNW
            let is_door_n = t == IsoObjectType::doorFrN || t == IsoObjectType::doorN;
            let stencil = circle_stencil_corner(
                circle_stencil,
                CircleStencilCornerInput {
                    is_door_n,
                    is_window_n: false,
                    tile_is_wall: wall,
                    transparent_n: p.has(IsoFlagType::transparentN),
                    transparent_w: p.has(IsoFlagType::transparentW),
                    exterior,
                    window_n: p.has(IsoFlagType::WindowN),
                    window_w: p.has(IsoFlagType::WindowW),
                },
            );
            (
                runs_cutaway_shader(stencil, is_cutaway_nw(flags.self_, true)),
                IsoDirections::NW,
                CutawayDoorWindow {
                    door_n,
                    door_w,
                    window_n,
                    window_w,
                },
            )
        } else {
            // DoWallLightingN
            let is_door = t == IsoObjectType::doorFrN || t == IsoObjectType::doorN;
            let stencil = circle_stencil_edge(
                circle_stencil,
                CircleStencilEdgeInput {
                    is_door,
                    is_window,
                    garage_door: garage,
                    tile_is_wall: wall,
                    transparent: p.has(IsoFlagType::transparentN),
                    tileset_walls_burnt_01: tileset_burnt,
                    exterior,
                    transparent_window: p.has(IsoFlagType::WindowN),
                },
            );
            (
                runs_cutaway_shader(stencil, is_cutaway_n(flags.self_, true)),
                IsoDirections::N,
                CutawayDoorWindow {
                    door_n,
                    door_w: false,
                    window_n,
                    window_w: false,
                },
            )
        };
        if !cut {
            continue;
        }
        let gates = CutawayGates {
            lowest_cutaway_object_n_is_obj: lowest_n == Some(i),
            lowest_cutaway_object_w_is_obj: lowest_w == Some(i),
            render_window_frame_outline: false,
        };
        let res = do_cutaway_shader(
            CutawayWallObject::from_sprite(e.sm, e.alias, spr),
            dir,
            flags,
            nb,
            dw,
            gates,
            [true; 4],
        );
        if res.cutaway {
            out.objects.insert(
                (x, y, z, i as u32),
                CutObject {
                    dir,
                    passes: res.passes,
                },
            );
        }
    }
}
