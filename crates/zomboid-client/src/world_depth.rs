//! Shared tile/model depth, using installed original tile depth maps.
//! Original chunk color/depth FBO cache for the admitted static scene;
//! direct diagnostic renderer remains available for comparison.
use crate::{
    gpu_pages::{GpuPages, PageDepthRequest, PageHandle, PageRequest, PageResidencyStats},
    texture_upload::{upload_rects, TextureRect},
    tile_depth::{DepthPreset, DepthRequest, DepthWorker},
    Camera,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};
use zomboid_content::atlas::{Atlas, Sprite};
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::objects::object_render_effects::{
    EffectParent, EffectsEnv, ObjectRenderEffectsStatics, RenderEffectType, WindEffect,
    EFFECT_SLOTS, WIND_SLOTS,
};
use zomboid_scene::scene::{
    FboDepthUsage, FboRenderChunk, FboSpriteIdentity, Instance, Scene, SpriteDepthKind,
    StaticRenderFlags, StaticRenderInfo, StaticRenderInfoCache, StaticRenderLayer, StreamSnapshot,
};
#[path = "world_depth_cache.rs"]
mod world_depth_cache;
use world_depth_cache::{BandCommands, BufferPool, BUNDLE_BUILD_BUDGET};
#[path = "world_cutaway.rs"]
mod world_cutaway;
#[path = "world_fbo.rs"]
mod world_fbo;
#[path = "world_fbo_seams.rs"]
mod world_fbo_seams;
#[path = "world_ground.rs"]
mod world_ground;
#[path = "world_puddles.rs"]
mod world_puddles;
pub use world_fbo::FboCacheStats;
use world_fbo::{CutMask, FboCache, FboInput, ParentDepth, SeamDraw, SourceBindings, TreeRole};
use world_fbo_seams::{seam_quad, SeamAssets, STATIC_LAYERS};
use world_ground::Repaint;
use zomboid_scene::cutaway_view::{CutawayFrame, CutawayView};

/// zombie.iso.IsoDepthHelper.getSquareDepthData and FBORenderLevels.calculateMinLevel.
pub fn square_depth(center: [f32; 2], p: [f32; 3]) -> f32 {
    let cx = (center[0] / 8.0).floor();
    let cy = (center[1] / 8.0).floor();
    let wx = (p[0] / 8.0).floor();
    let wy = (p[1] / 8.0).floor();
    let min_level = (p[2].floor() / 2.0).floor() * 2.0;
    let ix = (cx + 10.0 - wx) * 8.0;
    let iy = (cy + 10.0 - wy) * 8.0;
    let mut start = (ix + iy) / 8.0 / 40.0;
    start *= 0.46187335;
    start -= min_level * 0.0028867084;
    let xm = 8.0 - (p[0] - wx * 8.0);
    let ym = 8.0 - (p[1] - wy * 8.0);
    start + ((xm + ym) / 16.0 * 0.023093667 + (2.0 - (p[2] - min_level)) * 0.0028867084)
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Tile {
    rect: [f32; 4],
    uv: [f32; 4],
    layer: f32,
    square: [f32; 3],
    mode: u32,
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    center: [f32; 2],
    scale: [f32; 2],
    light: [f32; 4],
    origin: [f32; 2],
    pad: [f32; 2],
    /// the centres of the two stencil masks, in world pixels: the player's (xy) and the aiming cursor's (zw)
    stencil: [f32; 4],
}

/// What the fading of the trees over the player reads this frame (`FBORenderCell.isTranslucentTree`, `IsoTree.render`).
#[derive(Clone, Copy, Debug)]
pub struct TreeFade {
    /// the player's square
    pub player: [i32; 2],
    /// `isAnyAimKeyDown() || getVehicle() != null`: also the trees behind the player
    pub everywhere: bool,
    /// the step of `fadeAlpha` and `cutawayAlpha` this frame
    pub step: f32,
    /// what cuts the giant trees (`JUMBOXL`, `JUMBOXXL`)
    pub cut: TreeCut,
    /// centres of the areas of `IsoCell.drawStencilMask`, in world pixels: the player's, and the cursor's while aiming
    pub mask: [f32; 2],
    pub cursor: Option<[f32; 2]>,
}

/// What `IsoTree.render` asks about the player to cut a giant tree down to its trunk.
#[derive(Clone, Copy, Debug, Default)]
pub struct TreeCut {
    /// `IsoCamera.frameState.camCharacterX/Y`
    pub at: [f32; 2],
    /// `isAnyAimKeyDown()`
    pub aiming: bool,
    /// `numNearbyBuildingsRooms != 0 && !isInARoom()`
    pub near_room: bool,
    /// `IsoRoom.getRectsBounds()` of the player's room: x, y, width, height
    pub room: Option<[i32; 4]>,
    /// in a vehicle: the player's forward direction, turned round when the vehicle goes backwards
    pub driving: Option<[f32; 2]>,
}

struct Band {
    buf: wgpu::Buffer,
    data: Vec<u8>,
    capacity: usize,
    count: u32,
    bounds: Bounds,
    runs: Vec<(std::ops::Range<u32>, Bounds)>,
    commands: BandCommands,
}
/// Exact sprite rectangles, including trim offsets and tall overhangs.
/// Invalid/uncertain bounds must not cause a cull.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    min: [f32; 2],
    max: [f32; 2],
}
impl Bounds {
    fn empty() -> Self {
        Self {
            min: [f32::INFINITY; 2],
            max: [f32::NEG_INFINITY; 2],
        }
    }
    fn add(&mut self, r: [f32; 4]) {
        let end = [r[0] + r[2], r[1] + r[3]];
        if r.iter().chain(end.iter()).any(|n| !n.is_finite()) {
            self.min = [f32::NEG_INFINITY; 2];
            self.max = [f32::INFINITY; 2];
            return;
        }
        for i in 0..2 {
            self.min[i] = self.min[i].min(r[i]).min(end[i]);
            self.max[i] = self.max[i].max(r[i]).max(end[i]);
        }
    }
    fn visible(&self, other: Self) -> bool {
        (0..2).all(|i| self.min[i] <= other.max[i] && self.max[i] >= other.min[i])
    }
    fn grown(self, by: f32) -> Self {
        Self {
            min: self.min.map(|v| v - by),
            max: self.max.map(|v| v + by),
        }
    }
    fn viewport(cam: Camera, size: (u32, u32)) -> Self {
        if !cam.zoom.is_finite() || cam.zoom <= 0. || cam.center.iter().any(|v| !v.is_finite()) {
            return Self {
                min: [f32::NEG_INFINITY; 2],
                max: [f32::INFINITY; 2],
            };
        }
        // One extra display pixel plus a conservative float-rounding margin.
        let half = [
            (size.0 as f32 * 0.5 + 1.) / cam.zoom,
            (size.1 as f32 * 0.5 + 1.) / cam.zoom,
        ];
        let pad = |i: usize| cam.center[i].abs() * f32::EPSILON * 4.;
        Self {
            min: [
                cam.center[0] - half[0] - pad(0),
                cam.center[1] - half[1] - pad(1),
            ],
            max: [
                cam.center[0] + half[0] + pad(0),
                cam.center[1] + half[1] + pad(1),
            ],
        }
    }
}
fn bounds_for(tiles: &[Tile]) -> Bounds {
    let mut bounds = Bounds::empty();
    for t in tiles {
        bounds.add(t.rect);
    }
    bounds
}
fn visible_runs(
    runs: &[(std::ops::Range<u32>, Bounds)],
    view: Bounds,
) -> Vec<std::ops::Range<u32>> {
    let mut result: Vec<std::ops::Range<u32>> = Vec::new();
    for (range, bounds) in runs {
        if !bounds.visible(view) {
            continue;
        }
        if let Some(last) = result.last_mut().filter(|last| last.end == range.start) {
            last.end = range.end;
        } else {
            result.push(range.clone());
        }
    }
    result
}
struct Target {
    size: (u32, u32),
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}
pub struct WorldDepth {
    loader: DepthWorker,
    maps: Option<wgpu::Texture>,
    known: HashMap<String, (Sprite, SpriteDepthKind, bool)>,
    bands: BTreeMap<(i32, u8, i32), Band>,
    buffer_pool: BufferPool,
    bundle_cache_enabled: bool,
    fbo_enabled: bool,
    fbo_high_res: bool,
    fbo: Option<FboCache>,
    gpu_pages: Option<GpuPages>,
    page_binds: HashMap<PageHandle, wgpu::BindGroup>,
    /// what lies on the floors; None without source pages
    ground: Option<world_ground::Ground>,
    /// the chunks whose ground waits to be painted again
    ground_dirty: Vec<ChunkKey>,
    parent_maps: wgpu::Texture,
    parent_slots: HashMap<String, (u32, u32)>,
    parent_generation: u32,
    seam_assets: Option<SeamAssets>,
    seams_uploaded: bool,
    /// media/wallcutaways.png and windowframe_cutaways(_2,_3).png, one array layer each (world_cutaway.rs)
    cut_masks: wgpu::Texture,
    cut_enabled: bool,
    cut_refresh: bool,
    /// the next `refresh_cutaway` leaves none of `cut_dirty` for later
    cut_all: bool,
    /// The scene accepted a snapshot these buffers do not show yet (`warm_scene`, then `sync_prepared`)
    scene_pending: bool,
    cut_frame: CutawayFrame,
    cut_dirty: HashSet<ChunkKey>,
    /// chunks of `cut_dirty` that have no geometry yet
    unbuilt: HashSet<ChunkKey>,
    /// what the last frame showed
    last_view: Option<(Camera, (u32, u32))>,
    tree_fade: Option<TreeFade>,
    /// the per-square light of the chunks' sprites (lighting.rs); `None` draws every sprite unlit
    light: Option<std::sync::Arc<zomboid_scene::cutaway_view::LightMap>>,
    /// `RenderSettings.getAmbientForPlayer`: a chunk takes it when it is rebuilt, as the original's chunk textures do
    ambient: f32,
    /// `DesaturationVal` of the screen shader, `Some` when the screen pass of `screen.frag` is applied to the chunk composite
    screen_desaturation: Option<f32>,
    static_flags: StaticRenderFlags,
    render_info_cache: StaticRenderInfoCache,
    chunk_usage: HashMap<(i32, i32), ChunkUsage>,
    depth_usage_index: DepthUsageIndex,
    page_remap: HashMap<Placement, PageSpriteBinding>,
    /// the names of the resident placements, kept between publications: finding one scans the whole atlas
    placement_names: HashMap<Placement, std::sync::Arc<str>>,
    /// the names the staged snapshot draws, which its publication then need not look for
    staged_names: Vec<std::sync::Arc<str>>,
    /// the last `sync_placements` succeeded, so only a change of the scene asks for another
    placements_synced: bool,
    format: wgpu::TextureFormat,
    uniform: wgpu::Buffer,
    /// ObjectRenderEffects' statics, and `wind_table` on the GPU: a plant in the wind costs nothing else per frame
    wind: ObjectRenderEffectsStatics,
    wind_table: wgpu::Buffer,
    /// The hit objects whose effect is not over, and the ones asked for since the last frame
    shaken: Vec<ShakenObject>,
    shake_asked: Vec<(ObjectKey, RenderEffectType)>,
    /// The next slot after the wind's: taken in turn, so that a chunk that waits for its rebuild finds its old one at rest
    next_shake: usize,
    sampler: wgpu::Sampler,
    world_sampler: wgpu::Sampler,
    layout: wgpu::BindGroupLayout,
    bind: Option<wgpu::BindGroup>,
    bound_color: Option<wgpu::Texture>,
    pipeline: wgpu::RenderPipeline,
    target: Option<Target>,
}

type Placement = (u32, u32, u32);

/// What `sync_placements` did, for the trace line.
#[derive(Default)]
struct PlacementSync {
    commit_ms: f64,
    parent_ms: f64,
    remap_ms: f64,
    added: usize,
    reused: usize,
}
type ChunkKey = (i32, i32);
/// A square and the index in its object list
type ObjectKey = (i32, i32, i32, usize);

/// An object with IsoObject.objectRenderEffects
struct ShakenObject {
    object: ObjectKey,
    /// ObjectRenderEffectsStatics' handle, and its place in the GPU's table
    handle: u32,
    slot: usize,
}
/// The effect slot after `slot`, around to the first behind the wind's
fn after(slot: usize) -> usize {
    if slot + 1 < EFFECT_SLOTS {
        slot + 1
    } else {
        WIND_SLOTS
    }
}

/// The chunks a frame rebuilds for a changed light or cutaway: the light of a whole window can change at once.
const CUT_PER_FRAME: usize = 32;
/// The same of the chunks out of view, in a frame that has none in view to rebuild.
const CUT_OUT_OF_VIEW: usize = 4;

/// Where the sprites of a chunk can be drawn, with room for the tallest trees; what is out of it is out of view.
fn chunk_reach((wx, wy): ChunkKey, min_level: i32, max_level: i32) -> Bounds {
    let (x, y) = ((wx - wy) as f32 * 512., (wx + wy) as f32 * 256.);
    Bounds {
        min: [x - 768., y - max_level as f32 * 192. - 768.],
        max: [x + 768., y - min_level as f32 * 192. + 768.],
    }
}
/// Whether some of a chunk can be in `view`; one the scene does not have counts as in view.
fn in_view(scene: &Scene, k: ChunkKey, view: Bounds) -> bool {
    let chunk = scene.state.as_ref().and_then(|s| s.chunk_at(k.0, k.1));
    chunk.is_none_or(|c| chunk_reach(k, c.get_min_level(), c.get_max_level()).visible(view))
}
/// How far out of view (world pixels) a snapshot's chunks are built at once; the others follow a few a frame.
const VIEW_AHEAD: f32 = 1536.;
/// How far out of view a changed chunk is built again before it is seen.
const CUT_AHEAD: f32 = 512.;
struct PageSpriteBinding {
    handle: PageHandle,
    uv: [f32; 4],
    has: bool,
    assigned: bool,
    sprite: Sprite,
    own_slot: Option<(u32, u32)>,
    /// the cut trunk and the treetop of a giant tree's sprite (`IsoTreeJumbo.Jumbos`)
    cut_tree: Option<Box<[CutTreeSprite; 2]>>,
    name: std::sync::Arc<str>,
    kind: SpriteDepthKind,
}
/// One of the two sprites that stand for a giant tree's whole one while it is cut.
struct CutTreeSprite {
    handle: PageHandle,
    uv: [f32; 4],
    sprite: Sprite,
}
/// The names of the trunk and the treetop `IsoTree.render` draws for a giant tree.
fn cut_tree_names(name: &str) -> Option<[&'static str; 2]> {
    let d = zomboid_engine::zombie::iso::iso_tree_jumbo::JUMBOS.get(name)?;
    Some([&d.trunk, &d.treetop])
}
/// Where `part` goes when `rect` is the place of `whole`, a sprite of the same tree: both hang from the tile's centre line
/// and its floor.
fn cut_tree_rect(rect: [f32; 4], whole: &Sprite, part: &Sprite) -> [f32; 4] {
    let x = |s: &Sprite| (s.off_x - s.orig_w / 2) as f32;
    let y = |s: &Sprite| (s.off_y - s.orig_h) as f32;
    [
        rect[0] - x(whole) + x(part),
        rect[1] - y(whole) + y(part),
        part.w as f32,
        part.h as f32,
    ]
}
/// Where the trimmed picture of a sprite lies in its whole one, as parts of it.
fn frame_of(s: &Sprite) -> [f32; 4] {
    let (w, h) = (s.orig_w.max(1) as f32, s.orig_h.max(1) as f32);
    [
        s.off_x as f32 / w,
        s.off_y as f32 / h,
        s.w as f32 / w,
        s.h as f32 / h,
    ]
}
type PainterOrder = (i32, i32, i32, usize);

/// Per-placement first occurrence, independent of chunk traversal order.
/// Every resident chunk contributes one candidate. Removing an earlier
/// chunk reveals the next original fallback without rescanning the world.
#[derive(Default)]
struct DepthUsageIndex(HashMap<Placement, BTreeMap<PainterOrder, SpriteDepthKind>>);
impl DepthUsageIndex {
    fn add(&mut self, usage: &[FboDepthUsage]) {
        for u in usage {
            self.0
                .entry(u.placement)
                .or_default()
                .insert(u.identity.painter_order(), u.kind);
        }
    }
    fn remove(&mut self, usage: &[FboDepthUsage]) {
        for u in usage {
            if let std::collections::hash_map::Entry::Occupied(mut e) = self.0.entry(u.placement) {
                e.get_mut().remove(&u.identity.painter_order());
                if e.get().is_empty() {
                    e.remove();
                }
            }
        }
    }
}

/// Names and dependencies of a chunk, not its complete vertex list. Only
/// changed scene revisions need to regenerate these summaries.
#[derive(Default)]
struct ChunkUsage {
    depth_usage: std::sync::Arc<[FboDepthUsage]>,
    parents: HashSet<(Placement, String, bool)>,
    seams: HashSet<Placement>,
    roofs: HashSet<ChunkKey>,
}
fn shared_names(
    names: Vec<(String, SpriteDepthKind)>,
) -> Vec<(std::sync::Arc<str>, SpriteDepthKind)> {
    names.into_iter().map(|(n, k)| (n.into(), k)).collect()
}
fn owner_chunk(id: FboSpriteIdentity) -> ChunkKey {
    (id.square.0.div_euclid(8), id.square.1.div_euclid(8))
}
impl ChunkUsage {
    fn from_chunk(chunk: &FboRenderChunk, width: u32, height: u32) -> Self {
        let mut out = Self {
            depth_usage: chunk.depth_usage.clone(),
            ..Self::default()
        };
        for s in chunk.sprites.iter() {
            if s.info.parent_depth.is_some() || s.info.seams != 0 {
                let k = instance_key(&s.instance, width, height);
                if let Some(name) = &s.info.parent_depth {
                    out.parents
                        .insert((k, name.clone(), s.info.parent_depth_first));
                }
                if s.info.seams != 0 {
                    out.seams.insert(k);
                }
            }
            out.roofs
                .extend(s.roof_joins.iter().map(|id| owner_chunk(*id)));
        }
        out
    }
}
fn tex_layout(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    }
}
fn parent_texture(device: &wgpu::Device, layers: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("full assigned parent depth tiles"),
        size: wgpu::Extent3d {
            width: 1024,
            height: 1024,
            depth_or_array_layers: layers.max(1),
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}
const PARENT_SLOTS_PER_LAYER: u32 = 32;
const PARENT_SLOT_CAP: u32 = 2048;
fn parent_slot_origin(slot: u32) -> (u32, u32, u32) {
    (
        slot / PARENT_SLOTS_PER_LAYER,
        (slot % 8) * 128,
        ((slot % 32) / 8) * 256,
    )
}
fn parent_uv(s: &Sprite, slot: u32) -> [f32; 4] {
    // TileDepthModifier.accept intersects the untrimmed child coordinates
    // with the full 128x256 parent depth texture; it does not clip the quad.
    let (_, x, y) = parent_slot_origin(slot);
    [
        (x as f32 + (s.off_x as f32).max(0.)) / 1024.,
        (y as f32 + (s.off_y as f32).max(0.)) / 1024.,
        (x as f32 + ((s.off_x + s.w) as f32).min(128.)) / 1024.,
        (y as f32 + ((s.off_y + s.h) as f32).min(256.)) / 1024.,
    ]
}
fn parent_depth(s: &Sprite, slot: u32, generation: u32) -> ParentDepth {
    let (layer, x, y) = parent_slot_origin(slot);
    ParentDepth {
        uv: parent_uv(s, slot),
        layer,
        generation,
        origin: [x, y],
    }
}
fn whole_depth(slot: u32, generation: u32) -> ParentDepth {
    let (layer, x, y) = parent_slot_origin(slot);
    ParentDepth {
        uv: [
            x as f32 / 1024.,
            y as f32 / 1024.,
            (x + 128) as f32 / 1024.,
            (y + 256) as f32 / 1024.,
        ],
        layer,
        generation,
        origin: [x, y],
    }
}

/// `parent_slot_plan`'s result: the slot of each name, then a count and a list of names, as it builds them.
type SlotPlan = (HashMap<String, (u32, u32)>, u32, Vec<String>);

/// Stable slots are retained for active names. Recycled slots carry a new
/// identity so a changed parent cannot accidentally hit an old raster.
fn parent_slot_plan(
    old: &HashMap<String, (u32, u32)>,
    names: &[String],
    generation: u32,
    cap: u32,
) -> Result<SlotPlan, String> {
    let wanted: HashSet<_> = names.iter().map(String::as_str).collect();
    let mut next = old
        .iter()
        .filter(|(name, _)| wanted.contains(name.as_str()))
        .map(|(name, slot)| (name.clone(), *slot))
        .collect::<HashMap<_, _>>();
    let occupied: HashSet<_> = next.values().map(|(slot, _)| *slot).collect();
    let mut free = (STATIC_LAYERS..cap).filter(|s| !occupied.contains(s));
    let mut generation = generation;
    let mut added = Vec::new();
    for name in names {
        if next.contains_key(name) {
            continue;
        }
        let slot = free
            .next()
            .ok_or("packed parent depth atlas exceeds 64 MiB/device budget")?;
        generation = generation
            .checked_add(1)
            .ok_or("parent depth generation overflow")?;
        next.insert(name.clone(), (slot, generation));
        added.push(name.clone());
    }
    Ok((next, generation, added))
}
/// The passes of a cut wall object, when this sprite belongs to one that `DoCutawayShader` draws through a mask
/// (and whether it is the attached/overlay part of the object rather than its main sprite).
fn cut_object<'a>(
    frame: &'a CutawayFrame,
    info: &StaticRenderInfo,
    m: (i32, i32, i32, i32),
) -> Option<(&'a zomboid_scene::cutaway_view::CutObject, bool)> {
    if !matches!(
        info.layer,
        StaticRenderLayer::MinusFloor | StaticRenderLayer::MinusFloorSE
    ) {
        return None;
    }
    frame
        .objects
        .get(&(m.0, m.1, m.2, info.object))
        .map(|c| (c, info.sprite_index > 0))
}
/// The frame leaves this sprite out: its square is hidden, or its object is (`CutawayFrame::hidden`, `hidden_objects`),
/// or something else draws it (a trap shown as its item: opacity 0).
fn hides(frame: &CutawayFrame, info: &StaticRenderInfo, m: (i32, i32, i32, i32)) -> bool {
    info.alpha <= 0.0
        || frame.hidden.contains(&(m.0, m.1, m.2))
        || frame.hidden_objects.contains(&(m.0, m.1, m.2, info.object))
}
/// The object's opacity of this frame (`CutawayFrame::alphas`): a translucent object leaves the chunk's texture for the
/// translucent pass (`FBORenderCell.calculateObjectRenderInfo`). False: it is not drawn at all.
fn fade(frame: &CutawayFrame, info: &mut StaticRenderInfo, m: (i32, i32, i32, i32)) -> bool {
    use StaticRenderLayer::*;
    let layer = match info.layer {
        MinusFloor | Translucent => Translucent,
        MinusFloorSE | TranslucentSE => TranslucentSE,
        _ => return true,
    };
    if let Some(&alpha) = frame.alphas.get(&(m.0, m.1, m.2, info.object)) {
        info.layer = layer;
        info.alpha = alpha;
    }
    info.alpha > 0.0
}
fn array_view(t: &wgpu::Texture) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}
fn sprite_key(s: &Sprite) -> (u32, u32, u32) {
    (s.layer, s.ax, s.ay)
}
fn instance_key(i: &Instance, width: u32, height: u32) -> (u32, u32, u32) {
    (
        i.layer.round() as u32,
        (i.uv[0] * width as f32).round() as u32,
        (i.uv[1] * height as f32).round() as u32,
    )
}

/// Prepare each encountered fallback kind, even when a placement is shared.
/// Publication retains the renderer's existing first-occurrence kind rule.
fn requests_for<'a>(
    instances: impl Iterator<Item = (&'a Instance, SpriteDepthKind)>,
    sprites: impl Iterator<Item = (&'a String, &'a Sprite)>,
    width: u32,
    height: u32,
) -> Vec<DepthRequest> {
    let mut kinds: HashMap<_, u8> = HashMap::new();
    for (i, k) in instances {
        if let Some(p) = preset(k) {
            *kinds.entry(instance_key(i, width, height)).or_default() |= 1u8 << (p as u8);
        }
    }
    let mut requests = Vec::new();
    for (name, sprite) in sprites {
        if let Some(&ps) = kinds.get(&sprite_key(sprite)) {
            for p in DepthPreset::ALL {
                if ps & (1u8 << (p as u8)) != 0 {
                    requests.push(DepthRequest::new(name, *sprite, p));
                }
            }
        }
    }
    requests
}

fn preset(kind: SpriteDepthKind) -> Option<DepthPreset> {
    use SpriteDepthKind::*;
    Some(match kind {
        Floor => DepthPreset::Floor,
        WallN => DepthPreset::NWall,
        WallW => DepthPreset::WWall,
        WallNW => DepthPreset::NWWall,
        WallSE => DepthPreset::SEWall,
        NDoorFrame => DepthPreset::NDoorFrame,
        WDoorFrame => DepthPreset::WDoorFrame,
        Default => DepthPreset::WholeTile,
        Tree | WorldItem => return None,
    })
}
impl WorldDepth {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        root: &Path,
    ) -> Result<Self, String> {
        let loader = DepthWorker::new(root)?;
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shared depth camera"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let wind_table = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wind effects"),
            size: std::mem::size_of::<[[f32; 8]; EFFECT_SLOTS]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut wind = ObjectRenderEffectsStatics::default();
        wind.init();
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nearest tile depth"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let world_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("original source page world filtering"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tile depth bindings"),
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
                tex_layout(1),
                tex_layout(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex_layout(4),
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex_layout(6),
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("world_depth.wgsl"));
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world shared depth"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attrs =
            wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32,3=>Float32x3,4=>Uint32];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("world shared depth"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Tile>() as u64,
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
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self {
            loader,
            maps: None,
            known: HashMap::new(),
            bands: BTreeMap::new(),
            buffer_pool: BufferPool::default(),
            bundle_cache_enabled: false,
            fbo_enabled: false,
            fbo_high_res: false,
            fbo: None,
            gpu_pages: None,
            ground: None,
            ground_dirty: Vec::new(),
            page_binds: HashMap::new(),
            parent_maps: parent_texture(device, 1),
            parent_slots: HashMap::new(),
            parent_generation: 0,
            seam_assets: None,
            seams_uploaded: false,
            cut_masks: device.create_texture(&wgpu::TextureDescriptor {
                label: Some("wall cutaway masks"),
                size: wgpu::Extent3d {
                    width: world_cutaway::MASK_W,
                    height: world_cutaway::MASK_H,
                    depth_or_array_layers: world_cutaway::MASK_LAYERS,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }),
            cut_enabled: false,
            cut_refresh: false,
            cut_all: false,
            scene_pending: false,
            cut_frame: CutawayFrame::default(),
            cut_dirty: HashSet::new(),
            unbuilt: HashSet::new(),
            last_view: None,
            tree_fade: None,
            light: None,
            ambient: 1.0,
            screen_desaturation: None,
            static_flags: StaticRenderFlags::load(root)?,
            render_info_cache: StaticRenderInfoCache::default(),
            chunk_usage: HashMap::new(),
            depth_usage_index: DepthUsageIndex::default(),
            page_remap: HashMap::new(),
            placement_names: HashMap::new(),
            staged_names: Vec::new(),
            placements_synced: false,
            format,
            uniform,
            wind,
            wind_table,
            shaken: Vec::new(),
            shake_asked: Vec::new(),
            next_shake: WIND_SLOTS,
            sampler,
            world_sampler,
            layout,
            bind: None,
            bound_color: None,
            pipeline,
            target: None,
        })
    }

    /// Opt-in command replay, not a pixel/FBO cache. Both paths use the
    /// same shaders, attachments, camera and exact ordered visible ranges.
    pub fn set_render_bundle_cache_enabled(&mut self, enabled: bool) {
        self.bundle_cache_enabled = enabled;
        if !enabled {
            for band in self.bands.values_mut() {
                band.commands.clear();
            }
        }
    }

    /// Set before initial sync, or sync again before drawing.
    pub fn set_fbo_cache_enabled(&mut self, enabled: bool) {
        self.fbo_enabled = enabled;
        if !enabled {
            self.fbo = None;
            self.page_binds.clear();
            self.gpu_pages = None;
            self.render_info_cache.clear();
            self.chunk_usage.clear();
            self.depth_usage_index.0.clear();
            self.page_remap.clear();
            self.placements_synced = false;
        }
    }
    pub fn set_fbo_high_res(&mut self, enabled: bool) {
        self.fbo_high_res = enabled;
        if let Some(fbo) = &mut self.fbo {
            fbo.set_high_res(enabled);
        }
    }
    pub fn cache_stats(&self) -> FboCacheStats {
        self.fbo
            .as_ref()
            .map_or_else(FboCacheStats::default, FboCache::stats)
    }
    pub fn is_cached_square(&self, square: (i32, i32, i32)) -> bool {
        self.fbo
            .as_ref()
            .is_some_and(|fbo| fbo.is_cached_square(square))
    }
    /// Original pack pages are optional for the FBO path. The legacy atlas
    /// remains a diagnostic path, not a second GPU world texture dependency.
    pub fn set_gpu_pages_enabled(
        &mut self,
        root: &Path,
        enabled: bool,
        shared: Option<zomboid_content::atlas::SharedDecodedPages>,
    ) -> Result<(), String> {
        if enabled && !self.fbo_enabled {
            return Err("GPU source pages require chunk FBO mode".into());
        }
        self.page_binds.clear();
        self.parent_slots.clear();
        self.render_info_cache.clear();
        self.chunk_usage.clear();
        self.depth_usage_index.0.clear();
        self.page_remap.clear();
        self.placements_synced = false;
        self.seams_uploaded = false;
        self.seam_assets = if enabled {
            Some(SeamAssets::load(root)?)
        } else {
            None
        };
        self.gpu_pages = if enabled {
            let mib = match std::env::var("DEADOXIDE_GPU_PAGE_MIB") {
                Ok(v) => v
                    .parse::<usize>()
                    .map_err(|_| "DEADOXIDE_GPU_PAGE_MIB must be a positive integer")?,
                Err(std::env::VarError::NotPresent) => {
                    crate::gpu_pages::DEFAULT_GPU_PAGE_BUDGET / (1024 * 1024)
                }
                Err(e) => return Err(format!("DEADOXIDE_GPU_PAGE_MIB: {e}")),
            };
            let budget = mib
                .checked_mul(1024 * 1024)
                .filter(|&n| n > 0)
                .ok_or("DEADOXIDE_GPU_PAGE_MIB is zero or overflows bytes")?;
            Some(GpuPages::new_with_cache(root, budget, shared)?)
        } else {
            None
        };
        self.ground =
            (self.texture_packs()).map(|p| world_ground::Ground::new(p, root.to_path_buf()));
        self.fbo = None;
        Ok(())
    }
    /// The directory of the texture packs, when the pages are drawn from them.
    pub fn texture_packs(&self) -> Option<std::sync::Arc<zomboid_content::atlas::PackPageCatalog>> {
        self.gpu_pages.as_ref().map(|p| p.catalog().clone())
    }
    /// The chunks whose blood changed: `refresh_cutaway` paints them again.
    pub fn blood_changed(&mut self, chunks: HashSet<ChunkKey>) {
        let known = &self.chunk_usage;
        let known = chunks.into_iter().filter(|k| known.contains_key(k));
        self.cut_dirty.extend(known);
    }
    /// The option BloodDecals, the hours of the world and the snow of its climate. What they change is painted a few chunks a frame, where the
    /// original paints every chunk again in one frame.
    pub fn apply_ground(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        decals: i32,
        world_age: f32,
    ) {
        let Some(ground) = self.ground.as_mut() else {
            return;
        };
        let (snow, puddles) =
            (scene.state.as_ref()).map_or(Default::default(), |s| (s.snow, s.puddles));
        match ground.update(device, queue, (decals, world_age, snow, puddles)) {
            Repaint::No => {}
            Repaint::Blood => self.ground_dirty = scene.chunks_with_blood().into_iter().collect(),
            Repaint::All => self.ground_dirty = self.chunk_usage.keys().copied().collect(),
        }
        // a sheet that has just been read is bound by the next `sync_placements`, before a chunk is painted with it
        let unbound = |(h, _): (&PageHandle, _)| !self.page_binds.contains_key(h);
        if ground.texture().is_some_and(unbound) || ground.heights().is_some_and(unbound) {
            self.placements_synced = false;
        }
        for key in self
            .ground_dirty
            .drain(self.ground_dirty.len().saturating_sub(4)..)
        {
            if self.chunk_usage.contains_key(&key) {
                self.cut_dirty.insert(key);
            }
        }
    }
    pub fn uses_gpu_pages(&self) -> bool {
        self.gpu_pages.is_some()
    }
    /// Upload the cutaway mask PNGs of the player's install. Without them (or without the FBO cache) no wall is cut.
    pub fn load_cutaway_masks(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, root: &Path) {
        if !self.fbo_enabled {
            return;
        }
        match world_cutaway::load_masks(root) {
            Ok(layers) => {
                let rects = layers.iter().enumerate().map(|(i, bytes)| TextureRect {
                    layer: i as u32,
                    x: 0,
                    y: 0,
                    width: world_cutaway::MASK_W,
                    height: world_cutaway::MASK_H,
                    bytes,
                });
                match upload_rects(device, queue, &self.cut_masks, 4, rects) {
                    Ok(()) => self.cut_enabled = true,
                    Err(e) => log::warn!("wall cutaway masks not uploaded: {e}"),
                }
            }
            Err(e) => log::warn!("wall cutaway disabled: {e}"),
        }
    }
    /// The chunk FBO path (the only one that takes per-vertex light colours) is on.
    pub fn lighting_supported(&self) -> bool {
        self.fbo_enabled
    }
    /// The trees that hide the player, for the next `draw`; `None` draws every tree whole.
    pub fn set_tree_fade(&mut self, fade: Option<TreeFade>) {
        self.tree_fade = fade.filter(|_| self.cutaway_enabled());
    }
    /// zombie.iso.objects.ObjectRenderEffects.updateStatic of a frame (`env` is None while the game is paused), and
    /// Core.getOptionDoWindSpriteEffects: every chunk is classified again when it changes.
    /// NOT PORTED: the effect of something moving through a plant.
    pub fn update_wind(
        &mut self,
        queue: &wgpu::Queue,
        scene: &Scene,
        env: Option<&EffectsEnv>,
        enabled: bool,
        rand: &mut RandAbstract<zomboid_engine::java::Random>,
    ) {
        if self.static_flags.wind != enabled {
            self.static_flags.wind = enabled;
            self.render_info_cache.clear();
            self.cut_dirty.extend(self.chunk_usage.keys().copied());
            self.cut_all = true;
        }
        let Some(env) = env else { return };
        for (object, kind) in std::mem::take(&mut self.shake_asked) {
            self.start_effect(scene, object, kind, env, rand);
        }
        let ended = self.wind.update_static(env, rand);
        let over: Vec<ShakenObject> = self
            .shaken
            .extract_if(.., |s| ended.contains(&s.handle))
            .collect();
        for s in &over {
            self.static_flags.effects.remove(&s.object);
            self.reclassify(s.object);
        }
        if enabled || !self.shaken.is_empty() || !over.is_empty() {
            let mut table = self.wind.wind_table();
            for (handle, offsets) in self.wind.dynamic() {
                if let Some(s) = self.shaken.iter().find(|s| s.handle == handle) {
                    table[s.slot] = offsets.map(|v| v as f32);
                }
            }
            queue.write_buffer(&self.wind_table, 0, bytemuck::cast_slice(&table));
        }
    }
    /// IsoObject.setRenderEffect(kind, true), at the next frame that is not paused.
    /// shortcut: a double or garage door shakes only in the part that was hit (getRenderEffectMaster); shake them all
    /// when zombies can thump those doors.
    pub fn set_render_effect(&mut self, object: ObjectKey, kind: RenderEffectType) {
        self.shake_asked.push((object, kind));
    }
    fn start_effect(
        &mut self,
        scene: &Scene,
        object: ObjectKey,
        kind: RenderEffectType,
        env: &EffectsEnv,
        rand: &mut RandAbstract<zomboid_engine::java::Random>,
    ) {
        let (x, y, z, index) = object;
        let known = self.shaken.iter().position(|s| s.object == object);
        let taken = |slot: usize| self.shaken.iter().any(|s| s.slot == slot);
        // every slot in use: this object stays still
        let slot = match known {
            Some(i) => self.shaken[i].slot,
            None if self.shaken.len() >= EFFECT_SLOTS - WIND_SLOTS => return,
            None => {
                let mut slot = self.next_shake;
                while taken(slot) {
                    slot = after(slot);
                }
                slot
            }
        };
        self.static_flags.effects.remove(&object);
        let Some(info) = scene.fbo_object_info((x, y, z), index, &self.static_flags) else {
            return;
        };
        let wind = usize::from(info.wind).checked_sub(1);
        let parent = EffectParent {
            wind: wind.map(WindEffect::of_slot),
            // read by the rustle only
            tree_size: None,
            current: known.map(|i| self.shaken[i].handle),
        };
        let started = self.wind.get_new(Some(parent), kind, true, env, rand);
        let Some(handle) = started else {
            if let Some(i) = known {
                self.shaken.remove(i);
                self.reclassify(object);
            }
            return;
        };
        self.static_flags.effects.insert(object, slot as u8 + 1);
        match known {
            Some(i) => self.shaken[i].handle = handle,
            None => {
                self.next_shake = after(slot);
                self.shaken.push(ShakenObject {
                    object,
                    handle,
                    slot,
                });
                self.reclassify(object);
            }
        }
    }
    /// IsoObject.invalidateRenderChunkLevel of an object whose effect began or ended.
    fn reclassify(&mut self, (x, y, _, _): ObjectKey) {
        let chunk = (x.div_euclid(8), y.div_euclid(8));
        self.render_info_cache.forget(chunk);
        self.cut_dirty.insert(chunk);
    }
    pub fn cutaway_enabled(&self) -> bool {
        self.cut_enabled && self.fbo_enabled
    }
    /// The frame's cutaway and the static render flags, for what reads the picture back (the object picker).
    pub fn drawn_view(&self) -> (&StaticRenderFlags, &CutawayFrame) {
        (&self.static_flags, &self.cut_frame)
    }
    /// Take the frame `view` just computed; the chunks in `changed` are rebuilt by `refresh_cutaway`.
    pub fn apply_cutaway(&mut self, view: &CutawayView, changed: &[(i32, i32)]) {
        if changed.is_empty() {
            return;
        }
        self.cut_frame = view.frame().clone();
        self.cut_dirty.extend(changed.iter().copied());
    }
    /// Take the square lights `view` just computed (`CutawayView::light_map`); the chunks in `changed` are rebuilt by
    /// `refresh_cutaway` (the original invalidates the chunk level when a vertex light changes). `screen_desaturation` is the
    /// `DesaturationVal` of the screen shader, `None` for no screen pass; `ambient` is `RenderSettings.getAmbientForPlayer`.
    pub fn apply_lighting(
        &mut self,
        map: Option<std::sync::Arc<zomboid_scene::cutaway_view::LightMap>>,
        changed: &[(i32, i32)],
        screen_desaturation: Option<f32>,
        ambient: f32,
    ) {
        let was_lit = self.light.is_some();
        self.light = map;
        self.ambient = ambient;
        self.screen_desaturation = screen_desaturation;
        if was_lit != self.light.is_some() {
            self.cut_dirty.extend(self.chunk_usage.keys().copied());
            self.cut_all = true;
        }
        self.cut_dirty.extend(changed.iter().copied());
    }
    /// Rebuild the chunk tiles of walls that were cut or restored. Page mode rebuilds only those chunks; the atlas mode
    /// publishes the whole scene again (its FBO cache keeps the rasters of unchanged chunks). Page mode takes the
    /// `CUT_PER_FRAME` chunks in `view` nearest to `player`'s; the others wait for the next frames, as the original keeps
    /// the levels of a chunk dirty until it is on screen.
    pub fn refresh_cutaway(
        &mut self,
        player: ChunkKey,
        view: (Camera, (u32, u32)),
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color: &wgpu::Texture,
        scene: &Scene,
    ) -> Result<(), String> {
        self.last_view = Some(view);
        // while a snapshot is on its way to the buffers the cut chunks wait for it: its pages are not committed
        if self.cut_dirty.is_empty() || self.scene_pending {
            return Ok(());
        }
        let mut later = HashSet::new();
        let all = std::mem::take(&mut self.cut_all);
        let done = if self.uses_gpu_pages() {
            if !all {
                let view = Bounds::viewport(view.0, view.1);
                let (mut near, mut out): (Vec<ChunkKey>, Vec<ChunkKey>) = self
                    .cut_dirty
                    .drain()
                    .partition(|k| in_view(scene, *k, view));
                // (a chunk with nothing to show yet does not wait)
                let unbuilt = |k: &ChunkKey| self.unbuilt.contains(k);
                let mut most = CUT_PER_FRAME.max(near.iter().filter(|k| unbuilt(k)).count());
                let mut new: Vec<ChunkKey>;
                (new, out) = out.into_iter().partition(unbuilt);
                if near.is_empty() && new.is_empty() {
                    most = CUT_OUT_OF_VIEW;
                    // the ones about to come into view; one farther out changes again before it is seen
                    let soon = view.grown(CUT_AHEAD);
                    (near, out) = out.into_iter().partition(|k| in_view(scene, *k, soon));
                    if near.is_empty() {
                        self.cut_dirty = out.into_iter().collect();
                        return Ok(());
                    }
                }
                let far = |k: &ChunkKey| (k.0 - player.0).abs().max((k.1 - player.1).abs());
                near.sort_unstable_by_key(|k| (!unbuilt(k), far(k), *k));
                new.sort_unstable_by_key(|k| (far(k), *k));
                later.extend(near.drain(most.min(near.len())..));
                later.extend(new.drain(CUT_OUT_OF_VIEW.min(new.len())..));
                later.extend(out);
                self.cut_dirty.extend(near.into_iter().chain(new));
            }
            self.cut_refresh = true;
            let r = self.sync_page_scene(device, queue, scene);
            self.cut_refresh = false;
            r
        } else {
            self.sync_prepared(device, queue, color, scene)
        };
        self.cut_dirty = later;
        done
    }
    pub(crate) fn depth_cache_stats(&self) -> [crate::byte_cache::CacheStats; 6] {
        let a = self.loader.cache_stats();
        let b = self
            .gpu_pages
            .as_ref()
            .map_or_else(Default::default, GpuPages::depth_cache_stats);
        [a[0], a[1], a[2], b[0], b[1], b[2]]
    }
    pub(crate) fn depth_ready_bytes(&self) -> usize {
        self.loader.ready_bytes()
    }
    pub(crate) fn assigned_depth_bytes(&self) -> usize {
        self.gpu_pages
            .as_ref()
            .map_or(0, GpuPages::assigned_cpu_bytes)
    }
    pub(crate) fn parent_depth_bytes(&self) -> u64 {
        let s = self.parent_maps.size();
        u64::from(s.width) * u64::from(s.height) * u64::from(s.depth_or_array_layers)
    }
    pub fn page_stats(&self) -> PageResidencyStats {
        self.gpu_pages
            .as_ref()
            .map_or_else(PageResidencyStats::default, GpuPages::stats)
    }
    fn scene_sprite_depths(scene: &Scene) -> Result<Vec<(String, SpriteDepthKind)>, String> {
        if scene.instances.len() != scene.depth_kind.len() {
            return Err("misaligned page depth metadata".into());
        }
        let atlas = &scene.atlas;
        let names: HashMap<_, _> = atlas
            .sprites
            .iter()
            .map(|(name, s)| (sprite_key(s), name))
            .collect();
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        for (i, &k) in scene.instances.iter().zip(&scene.depth_kind) {
            let key = instance_key(i, atlas.width, atlas.height);
            if seen.insert(key) {
                result.push((
                    (*names.get(&key).ok_or("unknown resident sprite placement")?).clone(),
                    k,
                ));
            }
        }
        Ok(result)
    }
    /// The scene took a snapshot whose pages are prepared: `warm_scene` and `sync_prepared` bring it to the buffers.
    pub fn scene_accepted(&mut self) {
        self.scene_pending = true;
    }
    pub fn has_stage(&self) -> bool {
        self.gpu_pages.as_ref().is_some_and(GpuPages::has_stage)
    }
    pub fn scene_pending(&self) -> bool {
        self.scene_pending
    }
    /// Classifies stale chunks for the next `sync_prepared` until `budget_ms` passes; true when none is left.
    pub fn warm_scene(&mut self, scene: &Scene, budget_ms: f64) -> Result<bool, String> {
        if !self.uses_gpu_pages() {
            return Ok(true);
        }
        let started = std::time::Instant::now();
        while scene.warm_fbo_chunk(&self.static_flags, &mut self.render_info_cache)? {
            if started.elapsed().as_secs_f64() * 1000. >= budget_ms {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn page_requests(
        pages: &GpuPages,
        names: &[(std::sync::Arc<str>, SpriteDepthKind)],
    ) -> Result<Vec<PageRequest>, String> {
        let mut requests: BTreeMap<_, Vec<PageDepthRequest>> = BTreeMap::new();
        for (name, kind) in names {
            let sprite = pages
                .sprite(name)
                .ok_or_else(|| format!("missing original source page for {name}"))?;
            // shortcut: every giant tree on the map keeps its cut sprites on the video card, as the original does with whole
            // packs; ask for them at a tree's first cut if a weak card runs out
            if *kind == SpriteDepthKind::Tree {
                for cut in cut_tree_names(name).into_iter().flatten() {
                    if let Some(s) = pages.sprite(cut) {
                        requests.entry(s.page.clone()).or_default();
                    }
                }
            }
            let depth = requests.entry(sprite.page.clone()).or_default();
            if let Some(preset) = preset(*kind) {
                depth.push(PageDepthRequest {
                    name: name.clone(),
                    preset,
                });
            }
        }
        Ok(requests
            .into_iter()
            .map(|(page, mut depth)| {
                depth.sort_by(|a, b| a.name.cmp(&b.name));
                PageRequest { page, depth }
            })
            .collect())
    }
    pub fn prepare_gpu_snapshot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        snapshot: &StreamSnapshot,
        scene: &Scene,
    ) -> Result<bool, String> {
        let Some(pages) = self.gpu_pages.as_mut() else {
            return Ok(true);
        };
        let names = shared_names(scene.prospective_sprite_depths(snapshot)?);
        let requests = Self::page_requests(pages, &names)?;
        self.staged_names = names.into_iter().map(|(name, _)| name).collect();
        pages.prepare(device, queue, &requests)
    }
    /// Continue the exact request staged by the FIFO head without scanning
    /// all unchanged chunk presentations again on each render frame.
    pub fn prepare_gpu_pending(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<bool, String> {
        self.gpu_pages
            .as_mut()
            .map_or(Ok(true), |pages| pages.prepare_pending(device, queue))
    }

    /// The page, parent map and UV binding of every sprite placement the scene draws; adds to `dirty` the chunks that draw
    /// one that changed.
    fn sync_placements(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        chunks: &[std::sync::Arc<FboRenderChunk>],
        dirty: &mut HashSet<ChunkKey>,
    ) -> Result<PlacementSync, String> {
        let atlas = &scene.atlas;
        let part = zomboid_engine::perf::span("map to GPU: names");
        let timing = std::time::Instant::now();
        // The index only changes for updated/removed chunks, while its
        // first entry retains the same global painter fallback precedence.
        let first = &self.depth_usage_index.0;
        self.placement_names.retain(|key, name| {
            first.contains_key(key) && atlas.sprites.get(&**name).map(sprite_key) == Some(*key)
        });
        for name in self.staged_names.drain(..) {
            if let Some(key) = atlas.sprites.get(&*name).map(sprite_key) {
                if first.contains_key(&key) {
                    self.placement_names.entry(key).or_insert(name);
                }
            }
        }
        if self.placement_names.len() < first.len() {
            for (name, s) in &atlas.sprites {
                let key = sprite_key(s);
                if first.contains_key(&key) && !self.placement_names.contains_key(&key) {
                    self.placement_names.insert(key, name.as_str().into());
                }
            }
        }
        let names_by_key = &self.placement_names;
        let names = first
            .iter()
            .map(|(key, uses)| {
                let kind = *uses.first_key_value().ok_or("empty depth usage entry")?.1;
                Ok((
                    names_by_key
                        .get(key)
                        .ok_or("unknown resident sprite placement")?
                        .clone(),
                    kind,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        drop(part);
        let part = zomboid_engine::perf::span("map to GPU: commit pages");
        let pages = self.gpu_pages.as_mut().ok_or("GPU pages disabled")?;
        // a cutaway refresh republishes the same resident pages (nothing staged): only the cut chunks' tiles are rebuilt
        if !self.cut_refresh {
            pages.commit_stage()?;
        }
        let commit_ms = timing.elapsed().as_secs_f64() * 1000.;
        drop(part);
        let part = zomboid_engine::perf::span("map to GPU: parent maps");
        let timing = std::time::Instant::now();
        self.page_binds.retain(|handle, _| pages.is_pinned(handle));
        let assigned = |name: &str| {
            let sprite = pages.sprite(name)?;
            let handle = pages.handle(&sprite.page)?;
            pages.views(&handle)?.assigned_depth(name)
        };
        // Resolve only distinct child/parent and seam requests; full maps
        // stay resident for exactly the currently demanded names.
        let mut parent_requests = HashSet::new();
        let mut seam_requests = HashSet::new();
        for usage in self.chunk_usage.values() {
            parent_requests.extend(usage.parents.iter());
            seam_requests.extend(usage.seams.iter().copied());
        }
        let mut parent_names = HashSet::<String>::new();
        for (child, parent, parent_first) in parent_requests {
            if (*parent_first
                || names_by_key
                    .get(child)
                    .is_none_or(|name| assigned(name).is_none()))
                && assigned(parent).is_some()
            {
                parent_names.insert(parent.clone());
            }
        }
        for child in seam_requests {
            if let Some(name) = names_by_key
                .get(&child)
                .filter(|name| assigned(name).is_some())
            {
                parent_names.insert(name.to_string());
            }
        }
        let mut parent_names: Vec<_> = parent_names.into_iter().collect();
        parent_names.sort_unstable();
        let cap = PARENT_SLOT_CAP.min(
            device
                .limits()
                .max_texture_array_layers
                .saturating_mul(PARENT_SLOTS_PER_LAYER),
        );
        let (next, generation, added) = parent_slot_plan(
            &self.parent_slots,
            &parent_names,
            self.parent_generation,
            cap,
        )?;
        let layers = next
            .values()
            .map(|(slot, _)| slot / PARENT_SLOTS_PER_LAYER + 1)
            .max()
            .unwrap_or(1);
        let old_extent = self.parent_maps.size();
        if layers > old_extent.depth_or_array_layers {
            let texture = parent_texture(
                device,
                layers
                    .next_power_of_two()
                    .min(device.limits().max_texture_array_layers),
            );
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_texture(
                self.parent_maps.as_image_copy(),
                texture.as_image_copy(),
                old_extent,
            );
            queue.submit([encoder.finish()]);
            self.parent_maps = texture;
            self.page_binds.clear();
        }
        let mut rects = Vec::with_capacity(added.len() + STATIC_LAYERS as usize);
        if !self.seams_uploaded {
            let seams = self
                .seam_assets
                .as_ref()
                .ok_or("missing original seam assets")?;
            for (slot, bytes) in seams.tiles.iter().enumerate() {
                let (layer, x, y) = parent_slot_origin(slot as u32);
                rects.push(TextureRect {
                    layer,
                    x,
                    y,
                    width: 128,
                    height: 256,
                    bytes,
                });
            }
        }
        for name in &added {
            let bytes = assigned(name).ok_or("parent depth map disappeared")?;
            if bytes.len() != 128 * 256 {
                return Err("invalid full parent depth map size".into());
            }
            let (layer, x, y) = parent_slot_origin(next[name].0);
            rects.push(TextureRect {
                layer,
                x,
                y,
                width: 128,
                height: 256,
                bytes,
            });
        }
        upload_rects(device, queue, &self.parent_maps, 1, rects)?;
        self.seams_uploaded = true;
        // A page generation or parent slot may change although the native
        // scene revision did not. Invalidate every referencing chunk, plus
        // the explicit roof anchors below, before old binds can be evicted.
        let changed_parents: HashSet<_> = self
            .parent_slots
            .keys()
            .chain(next.keys())
            .filter(|name| self.parent_slots.get(*name) != next.get(*name))
            .cloned()
            .collect();
        self.parent_slots = next;
        self.parent_generation = generation;
        let parent_ms = timing.elapsed().as_secs_f64() * 1000.;
        drop(part);
        let _part = zomboid_engine::perf::span("map to GPU: placements");
        let timing = std::time::Instant::now();
        // Source page generations are immutable for already prepared
        // regions. Build bindings once per active page and retain sprite UVs
        // and depth metadata whenever the exact same generation and kind
        // still apply. Parent texture growth recreates bindings, not geometry.
        let mut active_generations = HashSet::new();
        let parent_view = array_view(&self.parent_maps);
        let cut_view = array_view(&self.cut_masks);
        let page_bind = |color: wgpu::TextureView, depth: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("resident source page color/depth"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&parent_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::Sampler(&self.world_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(&cut_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: self.wind_table.as_entire_binding(),
                    },
                ],
            })
        };
        for handle in pages.active_handles() {
            active_generations.insert(handle.generation);
            let views = pages.views(handle).ok_or("missing active source page")?;
            if !self.page_binds.contains_key(handle) {
                let bind = page_bind(views.color.clone(), &views.depth);
                self.page_binds.insert(handle.clone(), bind);
            }
        }
        let ground = self.ground.as_ref();
        let ground = [
            ground.and_then(|g| g.texture()),
            ground.and_then(|g| g.heights()),
        ];
        for (handle, texture) in ground.into_iter().flatten() {
            if !self.page_binds.contains_key(handle) {
                // never read: its tiles have no depth map
                let bind = page_bind(array_view(texture), &parent_view);
                self.page_binds.insert(handle.clone(), bind);
            }
        }
        let mut changed_placements = HashSet::new();
        let mut reused = 0usize;
        // Keep the map allocation and unchanged entries across publications.
        // The usage index contains exactly the live placements, including
        // aliases resolved by the same atlas lookup above.
        self.page_remap.retain(|key, _| {
            let keep = first.contains_key(key);
            if !keep {
                changed_placements.insert(*key);
            }
            keep
        });
        for (name, kind) in names {
            let sprite = *atlas.sprites.get(&*name).ok_or("missing scene sprite")?;
            let key = sprite_key(&sprite);
            let own_slot = self.parent_slots.get(&*name).copied();
            if let Some(old) = self.page_remap.get_mut(&key).filter(|old| {
                old.name == name
                    && old.kind == kind
                    && old.sprite == sprite
                    && active_generations.contains(&old.handle.generation)
                    && old.cut_tree.as_ref().is_none_or(|cut| {
                        cut.iter()
                            .all(|c| active_generations.contains(&c.handle.generation))
                    })
            }) {
                if old.own_slot != own_slot {
                    changed_placements.insert(key);
                    old.own_slot = own_slot;
                }
                reused += 1;
                continue;
            }
            let s = pages.sprite(&name).ok_or("missing source sprite")?;
            let handle = pages.handle(&s.page).ok_or("missing active page handle")?;
            let views = pages.views(&handle).ok_or("missing active source page")?;
            let has = if let Some(p) = preset(kind) {
                if !views.depth_prepared(&name, p) {
                    return Err("unprepared resident depth region".into());
                }
                views.has_depth(&name, p)
            } else {
                false
            };
            let uv = s.uv(views.width, views.height)?;
            let assigned = views.has_assigned_depth(&name);
            let cut_tree = if kind == SpriteDepthKind::Tree {
                let part = |name: &str| -> Option<CutTreeSprite> {
                    let s = pages.sprite(name)?;
                    let handle = pages.handle(&s.page)?;
                    let views = pages.views(&handle)?;
                    Some(CutTreeSprite {
                        uv: s.uv(views.width, views.height).ok()?,
                        sprite: s.sprite(),
                        handle,
                    })
                };
                cut_tree_names(&name)
                    .and_then(|[trunk, top]| Some(Box::new([part(trunk)?, part(top)?])))
            } else {
                None
            };
            self.page_remap.insert(
                key,
                PageSpriteBinding {
                    handle,
                    uv,
                    has,
                    assigned,
                    sprite,
                    own_slot,
                    cut_tree,
                    name,
                    kind,
                },
            );
            changed_placements.insert(key);
        }
        if !changed_placements.is_empty() || !changed_parents.is_empty() {
            for chunk in chunks {
                if dirty.contains(&chunk.key) {
                    continue;
                }
                let usage = &self.chunk_usage[&chunk.key];
                if (!changed_placements.is_empty()
                    && chunk
                        .depth_usage
                        .iter()
                        .any(|u| changed_placements.contains(&u.placement)))
                    || (!changed_parents.is_empty()
                        && usage
                            .parents
                            .iter()
                            .any(|(_, name, _)| changed_parents.contains(name)))
                {
                    dirty.insert(chunk.key);
                }
            }
        }
        Ok(PlacementSync {
            commit_ms,
            parent_ms,
            remap_ms: timing.elapsed().as_secs_f64() * 1000.,
            added: added.len(),
            reused,
        })
    }

    fn sync_page_scene(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
    ) -> Result<(), String> {
        let timing = std::time::Instant::now();
        self.scene_pending = false;
        let part = zomboid_engine::perf::span("map to GPU: sort sprites");
        let chunks = scene.fbo_chunks_cached(&self.static_flags, &mut self.render_info_cache)?;
        let (hits, misses) = self.render_info_cache.last_counts();
        let (updated, removed) = self.render_info_cache.last_changed_chunks();
        let mut dirty: HashSet<ChunkKey> = updated.iter().chain(removed).copied().collect();
        let mut scene_changed = !dirty.is_empty();
        let mut fresh = Vec::new();
        let atlas = &scene.atlas;
        for key in removed {
            if let Some(usage) = self.chunk_usage.remove(key) {
                self.depth_usage_index.remove(&usage.depth_usage);
            }
        }
        for chunk in &chunks {
            if dirty.contains(&chunk.key) || !self.chunk_usage.contains_key(&chunk.key) {
                let usage = ChunkUsage::from_chunk(chunk, atlas.width, atlas.height);
                if let Some(old) = self.chunk_usage.insert(chunk.key, usage) {
                    self.depth_usage_index.remove(&old.depth_usage);
                } else {
                    fresh.push(chunk.key);
                }
                self.depth_usage_index.add(&chunk.depth_usage);
                dirty.insert(chunk.key);
                scene_changed = true;
            }
        }
        // the blood of a chunk that came in reaches over the edge of those already painted
        let known = |k: &ChunkKey| self.chunk_usage.contains_key(k);
        dirty.extend(scene.blood_reaches(&fresh).into_iter().filter(known));
        log::trace!("FBO classification squares: {hits} cached, {misses} classified");
        // chunks whose cut walls changed since their tiles were built (cutaway_view.rs): the same sprites
        if self.cut_refresh {
            dirty.extend(self.cut_dirty.iter().copied());
        }
        let classify_ms = timing.elapsed().as_secs_f64() * 1000.;
        drop(part);
        // a cutaway or light refresh of an unchanged scene keeps every placement
        let sync = if self.cut_refresh && !scene_changed && self.placements_synced {
            PlacementSync::default()
        } else {
            self.placements_synced = false;
            let sync = self.sync_placements(device, queue, scene, &chunks, &mut dirty)?;
            self.placements_synced = true;
            sync
        };
        let part = zomboid_engine::perf::span("map to GPU: make tiles");
        let timing = std::time::Instant::now();
        // Only joined roof sprites are duplicated across chunk boundaries.
        // Invalidation is one hop: duplicates contain base sprite data,
        // never another anchor's recursively expanded geometry.
        let roof_dirty: Vec<_> = self
            .chunk_usage
            .iter()
            .filter_map(|(&key, usage)| {
                usage.roofs.iter().any(|k| dirty.contains(k)).then_some(key)
            })
            .collect();
        dirty.extend(roof_dirty);
        // a snapshot's chunks out of view are built by the next frames (`refresh_cutaway`)
        if let Some((cam, size)) = self.last_view.filter(|_| !self.cut_refresh) {
            let view = Bounds::viewport(cam, size).grown(VIEW_AHEAD);
            dirty.retain(|k| {
                let now = in_view(scene, *k, view);
                if !now {
                    self.cut_dirty.insert(*k);
                }
                now
            });
            let later = fresh.into_iter().filter(|k| !dirty.contains(k));
            self.unbuilt.extend(later);
        }
        self.unbuilt
            .retain(|k| !dirty.contains(k) && self.chunk_usage.contains_key(k));
        let remap = &self.page_remap;
        let light = self.light.clone();
        let ambient = self.ambient;
        let mut dependencies = HashSet::new();
        for chunk in &chunks {
            if dirty.contains(&chunk.key) {
                for s in chunk.sprites.iter() {
                    dependencies.extend(s.roof_joins.iter().copied());
                }
            }
        }
        let dependency_chunks: HashSet<_> =
            dependencies.iter().map(|id| owner_chunk(*id)).collect();
        let mut tiles = Vec::new();
        let mut indices = HashMap::new();
        let mut links = Vec::new();
        let mut rebuilt = 0;
        for chunk in &chunks {
            let rebuild = dirty.contains(&chunk.key);
            if !rebuild && !dependency_chunks.contains(&chunk.key) {
                continue;
            }
            // the giant tree whose sprites are being placed: its square, object and role, and its cut treetops, which come after
            // both trunks
            let mut giant: Option<((i32, i32, i32), u32, TreeRole)> = None;
            let mut treetops: Vec<FboInput> = Vec::new();
            for source in chunk.sprites.iter() {
                if !rebuild && !dependencies.contains(&source.identity) {
                    continue;
                }
                if rebuild {
                    rebuilt += 1;
                }
                let v = &source.instance;
                let m = source.square;
                if giant.is_some_and(|(square, object, _)| {
                    (square, object) != ((m.0, m.1, m.2), source.info.object)
                }) {
                    giant = None;
                    tiles.append(&mut treetops);
                }
                // a sprite the cutaway hides or cuts away whole makes no tile, so it is indexed where its tile is pushed
                let index = tiles.len();
                if hides(&self.cut_frame, &source.info, m) {
                    continue;
                }
                let kind = &source.depth_kind;
                let mut info = source.info.clone();
                if !fade(&self.cut_frame, &mut info, m) {
                    continue;
                }
                let PageSpriteBinding {
                    handle,
                    uv,
                    has,
                    assigned: own_assigned,
                    sprite,
                    own_slot,
                    cut_tree,
                    name,
                    ..
                } = remap
                    .get(&instance_key(v, atlas.width, atlas.height))
                    .ok_or("missing page UV remap")?;
                let mode = match kind {
                    SpriteDepthKind::Tree => 2,
                    SpriteDepthKind::WorldItem => 3,
                    _ if *has => 0,
                    _ => 1,
                };
                let parent = if !own_assigned || info.parent_depth_first {
                    info.parent_depth
                        .as_ref()
                        .and_then(|name| self.parent_slots.get(name))
                        .map(|&(slot, generation)| parent_depth(sprite, slot, generation))
                } else {
                    None
                };
                let mut seams = Vec::new();
                for index in 0..8u8 {
                    if info.seams & (1 << index) == 0 {
                        continue;
                    }
                    let Some(quad) = seam_quad(index, sprite) else {
                        continue;
                    };
                    // SeamFix2 uses the actual sprite map or the directional
                    // preset, NOT the parent override or opaque pixel shader.
                    let depth = if let Some((slot, generation)) = own_slot {
                        whole_depth(*slot, *generation)
                    } else {
                        let p = if index == 2 {
                            if *kind == SpriteDepthKind::WDoorFrame {
                                DepthPreset::WDoorFrame
                            } else {
                                DepthPreset::WWall
                            }
                        } else if index == 3 {
                            if *kind == SpriteDepthKind::NDoorFrame {
                                DepthPreset::NDoorFrame
                            } else {
                                DepthPreset::NWall
                            }
                        } else {
                            DepthPreset::Floor
                        };
                        whole_depth(SeamAssets::preset_layer(p), 0)
                    };
                    seams.push(SeamDraw { quad, depth });
                }
                let tile = Tile {
                    rect: v.rect,
                    uv: *uv,
                    layer: 0.,
                    square: [m.0 as f32, m.1 as f32, m.2 as f32],
                    mode,
                };
                let col = crate::lighting::tile_colours(
                    light.as_deref(),
                    (m.0, m.1, m.2),
                    *kind,
                    &info,
                    ambient,
                );
                let halves =
                    crate::lighting::nw_halves(light.as_deref(), (m.0, m.1, m.2), *kind, &info);
                if let Some((cut, attached)) = cut_object(&self.cut_frame, &info, m) {
                    // DoCutawayShader draws this wall through the mask instead of the whole sprite (no seam fix)
                    for pass in &cut.passes {
                        let Some(c) = world_cutaway::clip(
                            sprite,
                            tile.rect,
                            tile.uv,
                            parent.map(|p| p.uv),
                            pass,
                            attached,
                        ) else {
                            continue;
                        };
                        let mut info = info.clone();
                        info.roof_joins.clear();
                        info.seams = 0;
                        let mut parent = parent;
                        if let (Some(p), Some(uv)) = (parent.as_mut(), c.parent_uv) {
                            p.uv = uv;
                        }
                        tiles.push(FboInput {
                            tile: Tile {
                                rect: c.rect,
                                uv: c.uv,
                                ..tile
                            },
                            info,
                            page: Some(handle.clone()),
                            parent,
                            seams: Vec::new(),
                            cut: Some(c.mask),
                            col,
                            halves: None,
                            tree: TreeRole::Plain,
                            frame: [0., 0., 1., 1.],
                        });
                    }
                    if tiles.len() > index && dependencies.contains(&source.identity) {
                        indices.insert(source.identity, index);
                    }
                    continue;
                }
                if dependencies.contains(&source.identity) {
                    indices.insert(source.identity, index);
                }
                if rebuild && !source.roof_joins.is_empty() {
                    links.push((index, &source.roof_joins));
                }
                if *kind == SpriteDepthKind::Tree && info.sprite_index == 0 && name.contains("XL") {
                    let role = if cut_tree.is_some() {
                        TreeRole::Whole
                    } else {
                        TreeRole::Giant
                    };
                    giant = Some(((m.0, m.1, m.2), info.object, role));
                }
                let role = giant.map_or(TreeRole::Plain, |(_, _, role)| role);
                let mut parts = Vec::new();
                if let (TreeRole::Whole, Some(cut)) = (role, cut_tree) {
                    for (part, role) in cut.iter().zip([TreeRole::Trunk, TreeRole::Treetop]) {
                        parts.push(FboInput {
                            tile: Tile {
                                rect: cut_tree_rect(tile.rect, sprite, &part.sprite),
                                uv: part.uv,
                                ..tile
                            },
                            info: info.clone(),
                            page: Some(part.handle.clone()),
                            parent: None,
                            seams: Vec::new(),
                            cut: None,
                            col,
                            halves: None,
                            tree: role,
                            frame: frame_of(&part.sprite),
                        });
                    }
                }
                tiles.push(FboInput {
                    tile,
                    info,
                    page: Some(handle.clone()),
                    parent,
                    seams,
                    cut: None,
                    col,
                    halves,
                    tree: role,
                    frame: frame_of(sprite),
                });
                treetops.extend(parts.pop());
                tiles.extend(parts);
            }
            tiles.append(&mut treetops);
        }
        for (index, refs) in links {
            tiles[index]
                .info
                .roof_joins
                .extend(refs.iter().filter_map(|id| indices.get(id).copied()));
        }
        drop(part);
        let _part = zomboid_engine::perf::span("map to GPU: chunk buffers");
        let remap_ms = sync.remap_ms + timing.elapsed().as_secs_f64() * 1000.;
        let timing = std::time::Instant::now();
        let fbo = self
            .fbo
            .get_or_insert_with(|| FboCache::new(device, self.format, &self.layout));
        fbo.set_high_res(self.fbo_high_res);
        let count = tiles.len();
        let ground = self.ground.as_ref();
        let quads = ground.map_or_else(Vec::new, |g| {
            g.quads(scene, &dirty, &self.cut_frame, self.light.as_deref())
        });
        let pages = [
            ground.and_then(|g| g.texture()),
            ground.and_then(|g| g.heights()),
        ];
        let pages = pages.map(|p| p.map(|(h, _)| h));
        fbo.sync_chunks(device, queue, tiles, (&quads, pages), &dirty);
        log::trace!("FBO sync classification={classify_ms:.2}ms commit={:.2}ms parent={:.2}ms remap={remap_ms:.2}ms geometry={:.2}ms parent_slots={} parent_uploaded={} dirty_chunks={} rebuilt_sprites={} source_sprites={} total_sprites={} remap_reused={}",sync.commit_ms,sync.parent_ms,timing.elapsed().as_secs_f64()*1000.,self.parent_slots.len(),sync.added,dirty.len(),rebuilt,count,scene.instances.len(),sync.reused);
        self.bind = None;
        self.bound_color = None;
        self.maps = None;
        self.known.clear();
        for (_, mut band) in std::mem::take(&mut self.bands) {
            band.commands.clear();
            self.buffer_pool.release(band.buf, band.capacity);
        }
        Ok(())
    }

    /// Nonblocking preparation of the changed chunk presentations. Gate FIFO
    /// acceptance before modifying the scene or color atlas. Existing resident
    /// sprites have already been prepared by startup/previous publication.
    pub fn prepare_snapshot(
        &mut self,
        snapshot: &StreamSnapshot,
        atlas: &Atlas,
    ) -> Result<bool, String> {
        if self.uses_gpu_pages() {
            return Ok(true);
        }
        let instances = snapshot
            .presentations
            .iter()
            .flat_map(|(_, part)| part.depth_instances());
        let requests = if let Some(full) = snapshot.atlas.as_ref() {
            requests_for(instances, full.sprites.iter(), full.width, full.height)
        } else {
            let delta = snapshot
                .atlas_delta
                .iter()
                .flat_map(|d| d.sprites.iter().map(|(n, s)| (n, s)));
            requests_for(
                instances,
                atlas.sprites.iter().chain(delta),
                atlas.width,
                atlas.height,
            )
        };
        self.loader.prepare(&requests)
    }

    fn scene_requests(scene: &Scene) -> Result<Vec<DepthRequest>, String> {
        if scene.depth_kind.len() != scene.instances.len()
            || scene.meta.len() != scene.instances.len()
            || scene.floor_pass.len() != scene.instances.len()
        {
            return Err("misaligned sprite depth metadata".into());
        }
        Ok(requests_for(
            scene.instances.iter().zip(scene.depth_kind.iter().copied()),
            scene.atlas.sprites.iter(),
            scene.atlas.width,
            scene.atlas.height,
        ))
    }
    /// Align depth texels with the color atlas. Reuse existing rectangles and
    /// GPU bands across streaming changes; repacks re-upload relocated sprites.
    /// The source-page requests `sync` waits for on this scene (None: the world is not drawn from pack pages).
    pub fn scene_page_requests(&self, scene: &Scene) -> Result<Option<Vec<PageRequest>>, String> {
        match self.gpu_pages.as_ref() {
            Some(pages) => Ok(Some(Self::page_requests(
                pages,
                &shared_names(Self::scene_sprite_depths(scene)?),
            )?)),
            None => Ok(None),
        }
    }

    /// One step of `sync`'s wait for `requests` (`scene_page_requests`): true once `sync` will not wait for them. For
    /// a caller that keeps its window drawing while the pages decode (the menu's loading screen).
    pub fn poll_page_requests(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        requests: &[PageRequest],
    ) -> Result<bool, String> {
        match self.gpu_pages.as_mut() {
            Some(pages) => {
                // the pages that are ready, as many as half a loading-screen frame takes
                let start = std::time::Instant::now();
                loop {
                    let before = pages.remaining();
                    if pages.prepare(device, queue, requests)? {
                        return Ok(true);
                    }
                    if pages.remaining() == before || start.elapsed().as_millis() >= 8 {
                        return Ok(false);
                    }
                }
            }
            None => Ok(true),
        }
    }

    pub fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color: &wgpu::Texture,
        scene: &Scene,
    ) -> Result<(), String> {
        if let Some(pages) = self.gpu_pages.as_mut() {
            let names = shared_names(Self::scene_sprite_depths(scene)?);
            let requests = Self::page_requests(pages, &names)?;
            pages.wait(device, queue, &requests)?;
        } else {
            self.loader.wait(&Self::scene_requests(scene)?)?;
        }
        self.sync_prepared(device, queue, color, scene)
    }

    /// Publish only fully prepared scene/color data. This path performs no
    /// disk reads, decoding or blocking on the CPU worker.
    pub fn sync_prepared(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color: &wgpu::Texture,
        scene: &Scene,
    ) -> Result<(), String> {
        if scene.depth_kind.len() != scene.instances.len()
            || scene.meta.len() != scene.instances.len()
            || scene.floor_pass.len() != scene.instances.len()
        {
            return Err("misaligned sprite depth metadata".into());
        }
        if self.uses_gpu_pages() {
            return self.sync_page_scene(device, queue, scene);
        }
        self.loader.poll()?;
        let atlas = &scene.atlas;
        let fbo_info = if self.fbo_enabled {
            Some(scene.fbo_render_info_cached(&self.static_flags, &mut self.render_info_cache)?)
        } else {
            None
        };
        let extent = color.size();
        if extent.width != atlas.width
            || extent.height != atlas.height
            || extent.depth_or_array_layers != atlas.layers
        {
            return Err("color atlas not staged to scene extent".into());
        }
        let recreate_maps = self.maps.as_ref().is_none_or(|t| t.size() != extent);
        let preserve_maps = self.maps.as_ref().is_some_and(|t| {
            let s = t.size();
            s.width <= extent.width
                && s.height <= extent.height
                && s.depth_or_array_layers <= extent.depth_or_array_layers
        });
        let key = |i: &zomboid_scene::scene::Instance| {
            (
                i.layer.round() as u32,
                (i.uv[0] * atlas.width as f32).round() as u32,
                (i.uv[1] * atlas.height as f32).round() as u32,
            )
        };
        let mut kinds = HashMap::new();
        for (i, k) in scene.instances.iter().zip(&scene.depth_kind) {
            kinds.entry(key(i)).or_insert(*k);
        }
        let mut names: Vec<_> = atlas
            .sprites
            .iter()
            .filter(|(_, s)| kinds.contains_key(&sprite_key(s)))
            .collect();
        names.sort_by_key(|(name, _)| name.as_str());
        let mut map_available = HashMap::new();
        let mut uploads = Vec::new();
        let mut known_next = Vec::new();
        let mut missing = 0usize;
        let mut resident_requests = Vec::new();
        for (name, sprite) in names {
            let k = sprite_key(sprite);
            let kind = kinds[&k];
            if let Some(p) = preset(kind) {
                resident_requests.push(DepthRequest::new(name, *sprite, p));
            }
            let has = if let Some((old, old_kind, has)) = self
                .known
                .get(name)
                .filter(|(old, old_kind, _)| preserve_maps && old == sprite && *old_kind == kind)
            {
                let _ = (old, old_kind);
                *has
            } else {
                let data = if let Some(p) = preset(kind) {
                    self.loader.get(&DepthRequest::new(name, *sprite, p))?
                } else {
                    None
                };
                let has = data.is_some();
                if let Some(bytes) = data {
                    let width = sprite.w as u32;
                    let height = sprite.h as u32;
                    if bytes.len() != width as usize * height as usize {
                        return Err(format!("invalid depth map size {name}"));
                    }
                    uploads.push((*sprite, bytes));
                }
                known_next.push((name.clone(), (*sprite, kind, has)));
                has
            };
            if !has {
                missing += 1;
            }
            map_available.insert(k, has);
        }
        // Every map lookup above succeeded before touching the previous
        // published texture/bands. A worker delay cannot publish partial data.
        if recreate_maps {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("aligned R8 tile depth maps"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            if preserve_maps {
                if let Some(old) = self.maps.as_ref() {
                    let mut enc = device.create_command_encoder(&Default::default());
                    enc.copy_texture_to_texture(
                        old.as_image_copy(),
                        tex.as_image_copy(),
                        old.size(),
                    );
                    queue.submit([enc.finish()]);
                }
            }
            self.maps = Some(tex);
        }
        let maps = self.maps.as_ref().ok_or("missing depth atlas")?;
        upload_rects(
            device,
            queue,
            maps,
            1,
            uploads.iter().map(|(s, bytes)| TextureRect {
                layer: s.layer,
                x: s.ax,
                y: s.ay,
                width: s.w as u32,
                height: s.h as u32,
                bytes: bytes.as_ref(),
            }),
        )?;
        self.known.retain(|name, (sprite, _, _)| {
            preserve_maps && atlas.sprites.get(name) == Some(sprite)
        });
        self.known.extend(known_next);
        self.loader.retain_resident(&resident_requests);
        if recreate_maps || self.bound_color.as_ref() != Some(color) || self.bind.is_none() {
            // Render bundles retain the exact old atlas bind group. Never replay
            // it after growth/repack replaced either texture.
            for band in self.bands.values_mut() {
                band.commands.clear();
            }
            self.bind = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("world depth atlas"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&array_view(color)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&array_view(maps)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&array_view(
                            &self.parent_maps,
                        )),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(&array_view(&self.cut_masks)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: self.wind_table.as_entire_binding(),
                    },
                ],
            }));
            self.bound_color = Some(color.clone());
        }
        if let Some(info) = fbo_info {
            let changed = uploads.iter().map(|(s, _)| sprite_key(s)).collect();
            let fbo = self
                .fbo
                .get_or_insert_with(|| FboCache::new(device, self.format, &self.layout));
            fbo.set_high_res(self.fbo_high_res);
            // sprite rectangles of the cut walls only, found by atlas position
            let cut_frame = &self.cut_frame;
            let light = self.light.clone();
            let ambient = self.ambient;
            let cut_sprites: HashMap<(u32, u32, u32), Sprite> = if cut_frame.objects.is_empty() {
                HashMap::new()
            } else {
                atlas
                    .sprites
                    .values()
                    .map(|s| (sprite_key(s), *s))
                    .collect()
            };
            let tiles = scene
                .instances
                .iter()
                .zip(&scene.meta)
                .zip(&scene.depth_kind)
                .zip(info)
                .flat_map(|(((v, m), kind), info)| {
                    if hides(cut_frame, &info, *m) {
                        return Vec::new();
                    }
                    let mode = match kind {
                        SpriteDepthKind::Tree => 2,
                        SpriteDepthKind::WorldItem => 3,
                        _ if map_available.get(&key(v)).copied().unwrap_or(false) => 0,
                        _ => 1,
                    };
                    let tile = Tile {
                        rect: v.rect,
                        uv: v.uv,
                        layer: v.layer,
                        square: [m.0 as f32, m.1 as f32, m.2 as f32],
                        mode,
                    };
                    let col = crate::lighting::tile_colours(
                        light.as_deref(),
                        (m.0, m.1, m.2),
                        *kind,
                        &info,
                        ambient,
                    );
                    let halves =
                        crate::lighting::nw_halves(light.as_deref(), (m.0, m.1, m.2), *kind, &info);
                    if let Some((cut, attached)) = cut_object(cut_frame, &info, *m) {
                        let Some(sprite) = cut_sprites.get(&key(v)) else {
                            return Vec::new();
                        };
                        return cut
                            .passes
                            .iter()
                            .filter_map(|pass| {
                                let c = world_cutaway::clip(
                                    sprite, tile.rect, tile.uv, None, pass, attached,
                                )?;
                                let mut info = info.clone();
                                info.roof_joins.clear();
                                info.seams = 0;
                                Some(FboInput {
                                    tile: Tile {
                                        rect: c.rect,
                                        uv: c.uv,
                                        ..tile
                                    },
                                    info,
                                    page: None,
                                    parent: None,
                                    seams: Vec::new(),
                                    cut: Some(c.mask),
                                    col,
                                    halves: None,
                                    tree: TreeRole::Plain,
                                    frame: [0., 0., 1., 1.],
                                })
                            })
                            .collect();
                    }
                    vec![FboInput {
                        tile,
                        info,
                        page: None,
                        parent: None,
                        seams: Vec::new(),
                        cut: None,
                        col,
                        halves,
                        tree: TreeRole::Plain,
                        frame: [0., 0., 1., 1.],
                    }]
                });
            fbo.sync(
                device,
                queue,
                tiles,
                &changed,
                (atlas.width, atlas.height),
                !preserve_maps,
            );
            // FBO path owns its source buffers. Direct diagnostic path is
            // rebuilt only when explicitly selected and synchronized again.
            for (_, mut band) in std::mem::take(&mut self.bands) {
                band.commands.clear();
                self.buffer_pool.release(band.buf, band.capacity);
            }
            return Ok(());
        }
        let mut next = BTreeMap::new();
        let mut scratch = Vec::new();
        // Scene is already in (z,y,x) order. Within each z, loop floor phase
        // first, then its y bands exactly as painter_order + partition_bands,
        // without allocating the two full ordered-index arrays.
        let mut start = 0;
        while start < scene.meta.len() {
            let z = scene.meta[start].2;
            let end = start + scene.meta[start..].partition_point(|m| m.2 == z);
            for phase in 0..=1u8 {
                let mut band_start = start;
                while band_start < end {
                    let y_band = scene.meta[band_start].1.div_euclid(8);
                    let band_end = band_start
                        + scene.meta[band_start..end]
                            .partition_point(|m| m.1.div_euclid(8) == y_band);
                    scratch.clear();
                    for i in band_start..band_end {
                        if u8::from(!scene.floor_pass[i]) != phase {
                            continue;
                        }
                        let v = scene.instances[i];
                        let (x, y, z, _) = scene.meta[i];
                        let mode = match scene.depth_kind[i] {
                            SpriteDepthKind::Tree => 2,
                            SpriteDepthKind::WorldItem => 3,
                            _ if map_available.get(&key(&v)).copied().unwrap_or(false) => 0,
                            _ => 1,
                        };
                        scratch.push(Tile {
                            rect: v.rect,
                            uv: v.uv,
                            layer: v.layer,
                            square: [x as f32, y as f32, z as f32],
                            mode,
                        });
                    }
                    band_start = band_end;
                    if scratch.is_empty() {
                        continue;
                    }
                    let bytes = bytemuck::cast_slice(&scratch);
                    let k = (z, phase, y_band);
                    let mut band = self.bands.remove(&k).unwrap_or_else(|| {
                        let (buf, capacity) = self.buffer_pool.acquire(device, bytes.len());
                        Band {
                            buf,
                            data: Vec::new(),
                            capacity,
                            count: 0,
                            bounds: Bounds::empty(),
                            runs: Vec::new(),
                            commands: BandCommands::default(),
                        }
                    });
                    if bytes.len() > band.capacity {
                        band.commands.clear();
                        let (buf, capacity) = self.buffer_pool.acquire(device, bytes.len());
                        let old = std::mem::replace(&mut band.buf, buf);
                        self.buffer_pool.release(old, band.capacity);
                        band.capacity = capacity;
                        band.data.clear();
                    }
                    if band.data != bytes {
                        queue.write_buffer(&band.buf, 0, bytes);
                        band.data.clear();
                        band.data.extend_from_slice(bytes);
                        if band.count != scratch.len() as u32 {
                            band.commands.clear();
                        }
                        band.count = scratch.len() as u32;
                        band.bounds = bounds_for(&scratch);
                        band.runs.clear();
                        for (i, tiles) in scratch.chunks(128).enumerate() {
                            let start = (i * 128) as u32;
                            band.runs
                                .push((start..start + tiles.len() as u32, bounds_for(tiles)));
                        }
                    }
                    next.insert(k, band);
                }
            }
            start = end;
        }
        // As in the original FBO size store, retire resources instead of
        // allocating new ones every time the residency window changes.
        for (_, mut band) in std::mem::take(&mut self.bands) {
            band.commands.clear();
            self.buffer_pool.release(band.buf, band.capacity);
        }
        self.bands = next;
        log::debug!(
            "shared tile depth: {} new map rectangles, {} constant-depth sprites",
            uploads.len(),
            missing
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        size: (u32, u32),
        cam: Camera,
        center: [f32; 2],
        max_z: i32,
        clear: [f64; 3],
    ) -> Result<&wgpu::TextureView, String> {
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("shared world/model depth"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            self.target = Some(Target {
                size,
                view: tex.create_view(&Default::default()),
                _texture: tex,
            });
        }
        let target = &self
            .target
            .as_ref()
            .ok_or("missing world depth target")?
            .view;
        let u = Uniform {
            center: cam.center,
            scale: [
                2.0 * cam.zoom / size.0 as f32,
                2.0 * cam.zoom / size.1 as f32,
            ],
            light: cam.light_vec4(),
            origin: [(center[0] / 8.).floor(), (center[1] / 8.).floor()],
            // pad.y: 0 = no screen pass, 1 + DesaturationVal = the screen pass of screen.frag in the chunk composite
            pad: [
                if cam.zoom >= 4.0 { 1.0 } else { 0.0 },
                self.screen_desaturation.map_or(0.0, |d| 1.0 + d),
            ],
            stencil: {
                // no mask: a centre far from every pixel
                let [x, y] = self.tree_fade.map_or([1e9; 2], |t| t.mask);
                let [cx, cy] = self.tree_fade.and_then(|t| t.cursor).unwrap_or([1e9; 2]);
                [x, y, cx, cy]
            },
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        let viewport = Bounds::viewport(cam, size);
        if self.fbo_enabled {
            let fbo = self.fbo.as_mut().ok_or("chunk FBO not synchronized")?;
            let light = self.light.as_deref();
            // JNILighting.bCanSee
            let can_see =
                |x, y, z| light.is_some_and(|l| l.get(&(x, y, z)).is_some_and(|l| l.vis & 2 != 0));
            fbo.fade_trees(queue, self.tree_fade.as_ref(), &can_see, viewport, max_z);
            let bindings = SourceBindings {
                atlas: self.bind.as_ref(),
                pages: &self.page_binds,
            };
            fbo.draw(
                device, enc, &bindings, color, target, viewport, cam.zoom, max_z, clear,
            )?;
            return Ok(target);
        }
        let bind = self.bind.as_ref().ok_or("missing world depth bindings")?;
        // Cache only the exact visible contiguous instance ranges. Invisible
        // bands are never replayed. Record at most a few bundles per frame.
        let mut cached_plan = Vec::new();
        if self.bundle_cache_enabled {
            let mut budget = BUNDLE_BUILD_BUDGET;
            for (&key, band) in &mut self.bands {
                if key.0 > max_z {
                    break;
                }
                if !band.bounds.visible(viewport) {
                    continue;
                }
                let runs = visible_runs(&band.runs, viewport);
                if runs.is_empty() {
                    continue;
                }
                band.commands.prepare(
                    device,
                    self.format,
                    &self.pipeline,
                    bind,
                    &band.buf,
                    &runs,
                    &mut budget,
                );
                cached_plan.push((key, runs));
            }
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("world depth tiles"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear[0],
                            g: clear[1],
                            b: clear[2],
                            a: 1.,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: target,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if self.bundle_cache_enabled {
                // Consecutive bundles can be executed together; direct
                // fallback spans remain in their original painter positions.
                // execute_bundles resets render state, so restore pipeline
                // and binding before each following direct span.
                let mut i = 0;
                let mut cached = 0;
                let mut direct = 0;
                let bundle_at = |index: usize| {
                    let (key, ranges) = &cached_plan[index];
                    self.bands[key].commands.get(ranges)
                };
                while i < cached_plan.len() {
                    if bundle_at(i).is_some() {
                        let start = i;
                        while i < cached_plan.len() && bundle_at(i).is_some() {
                            i += 1;
                        }
                        pass.execute_bundles((start..i).filter_map(bundle_at));
                        cached += i - start;
                    } else {
                        pass.set_pipeline(&self.pipeline);
                        pass.set_bind_group(0, bind, &[]);
                        while i < cached_plan.len() && bundle_at(i).is_none() {
                            let (key, ranges) = &cached_plan[i];
                            pass.set_vertex_buffer(0, self.bands[key].buf.slice(..));
                            for range in ranges {
                                pass.draw(0..4, range.clone());
                            }
                            i += 1;
                            direct += 1;
                        }
                    }
                }
                log::trace!("world depth bundles: {cached} cached bands, {direct} direct");
            } else {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, bind, &[]);
                for (&(z, _, _), b) in &self.bands {
                    if z > max_z {
                        break;
                    }
                    if !b.bounds.visible(viewport) {
                        continue;
                    }
                    let runs = visible_runs(&b.runs, viewport);
                    if runs.is_empty() {
                        continue;
                    }
                    pass.set_vertex_buffer(0, b.buf.slice(..));
                    for range in runs {
                        pass.draw(0..4, range);
                    }
                }
            }
        }
        Ok(target)
    }

    /// Original separate world item / translucent floor and non-floor pass
    /// after the model renderer. The character pass must STORE shared depth.
    /// The shared world/model depth buffer of the last `draw`.
    pub fn depth_view(&self) -> Option<&wgpu::TextureView> {
        self.target.as_ref().map(|t| &t.view)
    }

    pub fn draw_translucent(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
    ) -> Result<(), String> {
        if !self.fbo_enabled {
            return Ok(());
        }
        let fbo = self.fbo.as_ref().ok_or("chunk FBO not synchronized")?;
        let depth = &self
            .target
            .as_ref()
            .ok_or("missing world depth target")?
            .view;
        let bindings = SourceBindings {
            atlas: self.bind.as_ref(),
            pages: &self.page_binds,
        };
        fbo.draw_translucent(enc, &bindings, color, depth)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_chunk_under_the_camera_is_in_view_and_a_far_one_is_not() {
        // the middle of the ground of chunk (3, 1), at twice the size
        let cam = Camera {
            center: [2. * 512., 4. * 256. + 256.],
            zoom: 2.,
            max_level: 0,
            ambient: 1.,
            light_rgb: [1.; 3],
            fog: 0.,
        };
        let view = Bounds::viewport(cam, (1920, 1080));
        let seen = |key, max_level| chunk_reach(key, 0, max_level).visible(view);
        assert!(seen((3, 1), 0));
        assert!(!seen((9, 1), 0));
        // too far south for its ground, but not for its tenth floor
        assert!(!seen((7, 5), 0));
        assert!(seen((7, 5), 10));
    }
    #[test]
    fn depth_usage_index_tracks_exact_earliest_painter_order_and_removal() {
        let use_at = |x, y, z, ordinal, kind| FboDepthUsage {
            placement: (0, 10, 20),
            identity: FboSpriteIdentity {
                square: (x, y, z),
                ordinal,
            },
            kind,
        };
        let a = use_at(-20, 8, 0, 0, SpriteDepthKind::Floor);
        let b = use_at(8, 0, 0, 2, SpriteDepthKind::WallW);
        let c = use_at(0, 0, 1, 0, SpriteDepthKind::Default);
        let mut index = DepthUsageIndex::default();
        index.add(&[a, c, b]);
        assert_eq!(
            *index.0[&a.placement].first_key_value().unwrap().1,
            SpriteDepthKind::WallW
        );
        index.remove(&[b]);
        assert_eq!(
            *index.0[&a.placement].first_key_value().unwrap().1,
            SpriteDepthKind::Floor
        );
        index.remove(&[a]);
        assert_eq!(
            *index.0[&a.placement].first_key_value().unwrap().1,
            SpriteDepthKind::Default
        );
        index.remove(&[c]);
        assert!(index.0.is_empty());
    }
    #[test]
    fn packed_parent_slots_retain_identity_and_recycle_generations() {
        let names = vec!["a".to_owned(), "b".to_owned()];
        let (first, generation, added) = parent_slot_plan(&HashMap::new(), &names, 0, 64).unwrap();
        assert_eq!(added, names);
        let (second, generation2, added) =
            parent_slot_plan(&first, &["b".into(), "c".into()], generation, 64).unwrap();
        assert_eq!(second["b"], first["b"]);
        assert_eq!(second["c"].0, first["a"].0);
        assert!(second["c"].1 > first["a"].1);
        assert!(generation2 > generation);
        assert_eq!(added, vec!["c".to_owned()]);
        assert_eq!(parent_slot_origin(31), (0, 896, 768));
        assert_eq!(parent_slot_origin(32), (1, 0, 0));
        let s = Sprite {
            layer: 0,
            ax: 0,
            ay: 0,
            w: 10,
            h: 20,
            off_x: 5,
            off_y: 10,
            orig_w: 128,
            orig_h: 256,
        };
        assert_eq!(
            parent_uv(&s, 33),
            [133. / 1024., 10. / 1024., 143. / 1024., 30. / 1024.]
        );
    }
    #[test]
    fn depth_is_continuous_across_chunks_and_levels() {
        let c = [8303.5, 11689.5];
        let a = square_depth(c, [8303.875, 11689.5, 0.]);
        let b = square_depth(c, [8304.125, 11689.5, 0.]);
        assert!(a > b && (a - b - 0.25 * 0.023093667 / 16.).abs() < 1e-6);
        let p = [8303., 11689., 1.];
        let far = square_depth(c, p);
        let front = square_depth(c, [p[0] + 1., p[1] + 1., p[2] + 1.]);
        assert!((far - front - 0.0057734168).abs() < 1e-6);
        assert!((0.0..1.0).contains(&far));
    }

    #[test]
    fn culling_respects_sprite_overhang_and_keeps_ordered_runs() {
        let view = Bounds::viewport(
            Camera {
                center: [100., 200.],
                zoom: 2.,
                max_level: 0,
                ambient: 1.,
                light_rgb: [1., 1., 1.],
                fog: 0.,
            },
            (100, 100),
        );
        let mut tall = Bounds::empty();
        // A tall sprite anchored below the viewport still extends into it.
        tall.add([96., 180., 12., 200.]);
        assert!(tall.visible(view));
        let mut outside = Bounds::empty();
        outside.add([150., 200., 10., 10.]);
        assert!(!outside.visible(view));
        let mut flipped = Bounds::empty();
        flipped.add([150., 200., -60., 10.]);
        assert!(flipped.visible(view));
        let mut uncertain = Bounds::empty();
        uncertain.add([f32::NAN, 0., 1., 1.]);
        assert!(uncertain.visible(view));
        let ranges = visible_runs(
            &[
                (0..128, tall),
                (128..256, flipped),
                (256..384, outside),
                (384..400, tall),
            ],
            view,
        );
        assert_eq!(ranges, vec![0..256, 384..400]);
    }

    #[test]
    fn depth_requests_cover_each_kind_without_duplicating_placement() {
        let s = Sprite {
            layer: 0,
            ax: 8,
            ay: 16,
            w: 2,
            h: 2,
            off_x: 0,
            off_y: 0,
            orig_w: 128,
            orig_h: 256,
        };
        let i = Instance {
            rect: [0., 0., 2., 2.],
            uv: [0.125, 0.25, 0.15625, 0.28125],
            layer: 0.,
        };
        let name = "fixture_0".to_owned();
        let requests = requests_for(
            [
                (&i, SpriteDepthKind::Floor),
                (&i, SpriteDepthKind::Floor),
                (&i, SpriteDepthKind::WallW),
                (&i, SpriteDepthKind::Tree),
            ]
            .into_iter(),
            std::iter::once((&name, &s)),
            64,
            64,
        );
        assert_eq!(requests.len(), 2);
    }
}
