//! Real GPU chunk color/depth raster cache, for the currently ported static
//! object presentation. Original FBORenderChunk/Levels/Cell ordering and
//! local depth composition. Not the unported dynamic cutaway/water renderer.
use super::{world_fbo_seams::SeamQuad, world_ground::GroundQuad, Bounds, Tile, TreeFade};
use crate::gpu_pages::PageHandle;
use std::collections::{BTreeMap, HashMap, HashSet};
use wgpu::util::DeviceExt;
use zomboid_scene::scene::{SpriteLight, StaticRenderInfo, StaticRenderLayer};

/// The rasters kept beyond the ones on the screen.
const CACHE_BYTES: u64 = 256 * 1024 * 1024;
/// The rasters on the screen. The original has one for every chunk in view, without a limit; a raster past this one is drawn
/// again each frame.
const VISIBLE_BYTES: u64 = 1536 * 1024 * 1024;
const SCRATCH_BYTES: u64 = 32 * 1024 * 1024;
/// `StaticRenderInfo.wind` in the bits of the mode from here on (world_fbo.wgsl `wind_offset`)
const WIND_SHIFT: u32 = 16;
type GroupKey = (i32, i32, i32); // wx,wy,even level
                                 // Items: (0,wx,wy,z,0); translucent: (1,z,phase,wx,wy).
type DynamicKey = (u8, i32, i32, i32, i32);
type RasterKey = (GroupKey, i32, i32, u32);
/// One entry of the raster plan, as the scratch check reads it.
type PlanEntry = (GroupKey, u32, Option<RasterKey>, [f32; 4], (u32, u32), bool);

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FboTile {
    tile: Tile,
    alpha: f32,
    parent_uv: [f32; 4],
    parent_layer: u32,
    parent_origin: [u32; 2],
    seam_x: [f32; 4],
    seam_y: [f32; 4],
    seam_trim: [f32; 2],
    mask_slot: u32,
    depth_delta: f32,
    /// the four quad colours (ABGR, top-left, top-right, bottom-right, bottom-left): the light of the square (lighting.rs)
    col: [u32; 4],
    parent_generation: u32,
    draw_square: [i32; 3],
}
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ParentDepth {
    pub uv: [f32; 4],
    pub layer: u32,
    pub generation: u32,
    pub origin: [u32; 2],
}
pub(super) struct SeamDraw {
    pub quad: SeamQuad,
    pub depth: ParentDepth,
}
/// A wall pass of the cutaway: which cutaway texture layer masks it and where the quad's top-left corner is in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CutMask {
    pub layer: u32,
    pub origin: [f32; 2],
    pub attached: bool,
}
pub(super) struct FboInput {
    pub tile: Tile,
    pub info: StaticRenderInfo,
    pub page: Option<PageHandle>,
    pub parent: Option<ParentDepth>,
    pub seams: Vec<SeamDraw>,
    pub cut: Option<CutMask>,
    pub col: [u32; 4],
    /// a corner wall is drawn as its north and its west half, with these colours instead of `col`
    pub halves: Option<([u32; 4], [u32; 4])>,
    pub tree: TreeRole,
    /// where the trimmed picture lies in its whole one (x, y, width, height, as parts of it): a tree in the wind
    pub frame: [f32; 4],
}
impl FboTile {
    fn new(tile: Tile, alpha: f32, parent: ParentDepth, depth_delta: f32) -> Self {
        Self {
            tile,
            alpha,
            parent_uv: parent.uv,
            parent_layer: parent.layer,
            parent_origin: parent.origin,
            seam_x: [0.; 4],
            seam_y: [0.; 4],
            seam_trim: [0.; 2],
            mask_slot: 0,
            depth_delta,
            col: [0xFFFF_FFFF; 4],
            parent_generation: parent.generation,
            draw_square: tile.square.map(|v| v as i32),
        }
    }
    fn seam(&self, seam: &SeamDraw) -> Self {
        let mut t = *self;
        t.tile.mode = (t.tile.mode & !7) | 16 | 32;
        t.tile.rect[0] += seam.quad.shift[0];
        t.tile.rect[1] += seam.quad.shift[1];
        t.parent_uv = seam.depth.uv;
        t.parent_layer = seam.depth.layer;
        t.parent_origin = seam.depth.origin;
        t.parent_generation = seam.depth.generation;
        t.seam_x = seam.quad.x;
        t.seam_y = seam.quad.y;
        t.seam_trim = seam.quad.trim;
        t.mask_slot = seam.quad.mask_layer;
        t
    }
    /// The anchor mode of `SpriteDepthKind::Tree`.
    fn is_tree(&self) -> bool {
        self.tile.mode & 3 == 2
    }
    fn tree_role(&self) -> f32 {
        self.seam_x[3]
    }
    fn is_extra(&self) -> bool {
        self.tile.mode & 96 != 0
    }
    fn add_bounds(&self, bounds: &mut Bounds) {
        if self.tile.mode >> WIND_SHIFT != 0 {
            // ObjectRenderEffects moves a corner by less than one tile's picture
            let [x, y, w, h] = self.tile.rect;
            bounds.add([x - 128., y - 32., w + 256., h + 64.]);
            return;
        }
        if self.tile.mode & 32 == 0 {
            bounds.add(self.tile.rect);
            return;
        }
        for i in 0..4 {
            bounds.add([
                self.tile.rect[0] + self.seam_x[i] - self.seam_trim[0],
                self.tile.rect[1] + self.seam_y[i] - self.seam_trim[1],
                0.,
                0.,
            ]);
        }
    }
}
#[derive(Clone)]
struct SourceTile {
    tile: FboTile,
    page: Option<PageHandle>,
}
type PageRun = (std::ops::Range<u32>, Option<PageHandle>);
/// Mode bit of what lies on the floor (`world_ground`): no depth test, nothing written to the depth
const GROUND: u32 = 16384;
/// Mode bit of a puddle (`world_puddles`): its quad and its colour are the shader's own
const PUDDLE: u32 = 32768;
pub(super) struct SourceBindings<'a> {
    pub atlas: Option<&'a wgpu::BindGroup>,
    pub pages: &'a HashMap<PageHandle, wgpu::BindGroup>,
}
impl<'a> SourceBindings<'a> {
    fn get(&self, page: &Option<PageHandle>) -> Option<&'a wgpu::BindGroup> {
        match page {
            Some(page) => self.pages.get(page),
            None => self.atlas,
        }
    }
    fn any(&self) -> Option<&'a wgpu::BindGroup> {
        self.atlas.or_else(|| self.pages.values().next())
    }
}
type SourceBatch<K> = BTreeMap<K, Vec<SourceTile>>;
fn selected_chunk(dirty: Option<&HashSet<(i32, i32)>>, chunk: (i32, i32)) -> bool {
    dirty.is_none_or(|set| set.contains(&chunk))
}
fn dynamic_chunk((phase, a, b, c, d): DynamicKey) -> (i32, i32) {
    if phase == 0 {
        (a, b)
    } else {
        (c, d)
    }
}
fn remove_stale<K: Ord + Copy, V, W>(
    current: &mut BTreeMap<K, V>,
    incoming: &BTreeMap<K, W>,
    dirty: Option<&HashSet<(i32, i32)>>,
    chunk: impl Fn(K) -> (i32, i32),
) {
    current.retain(|key, _| !selected_chunk(dirty, chunk(*key)) || incoming.contains_key(key));
}
/// What lies on the floor of the chunks that are made again, the page it is on and the page of the puddles' heights
pub(super) type GroundSource<'a> = (&'a [GroundQuad], [Option<&'a PageHandle>; 2]);
fn source_batches(
    tiles: impl Iterator<Item = FboInput>,
    ground: GroundSource<'_>,
    dirty: Option<&HashSet<(i32, i32)>>,
) -> (SourceBatch<GroupKey>, SourceBatch<DynamicKey>) {
    let mut groups: BTreeMap<GroupKey, Vec<(u8, SourceTile)>> = BTreeMap::new();
    let mut dynamic: BTreeMap<DynamicKey, Vec<(u8, SourceTile)>> = BTreeMap::new();
    use StaticRenderLayer::*;
    let source = tiles
        .map(
            |FboInput {
                 mut tile,
                 info,
                 page,
                 parent,
                 seams,
                 cut,
                 col,
                 halves,
                 tree,
                 frame,
             }| {
                if info.depth_flags & 4 != 0 {
                    tile.mode |= 4;
                }
                if page.is_some() {
                    tile.mode |= 8;
                }
                if info.light == SpriteLight::Diamond && info.layer == Floor {
                    tile.mode |= 512;
                }
                if parent.is_some() {
                    tile.mode = (tile.mode & !3) | 16;
                }
                let parent = parent.unwrap_or_default();
                let mut item = SourceTile {
                    tile: FboTile::new(
                        tile,
                        info.alpha,
                        parent,
                        -info.depth_z_offset * 0.0028867084,
                    ),
                    page,
                };
                item.tile.col = col;
                if item.tile.is_tree() {
                    let [a, b, c] = TreeDraw::default().instance(tree);
                    item.tile.seam_x = [a, b, c, f32::from(tree as u8)];
                }
                if info.wind != 0 {
                    item.tile.tile.mode |= u32::from(info.wind) << WIND_SHIFT;
                    item.tile.seam_y = frame;
                }
                if let Some(c) = cut {
                    item.tile.tile.mode |= if c.attached { 128 | 256 } else { 128 };
                    item.tile.seam_trim = c.origin;
                    item.tile.mask_slot = c.layer;
                }
                let west = halves.map(|(north, west)| {
                    let mut half = item.clone();
                    half.tile.tile.mode |= 2048;
                    half.tile.col = west;
                    item.tile.tile.mode |= 1024;
                    item.tile.col = north;
                    half
                });
                (item, west, info.layer, seams, info.roof_joins)
            },
        )
        .collect::<Vec<_>>();
    for (item, west, layer, seams, joins) in &source {
        let both = |phase| {
            [Some(item), west.as_ref()]
                .into_iter()
                .flatten()
                .map(move |t| (phase, t.clone()))
        };
        let [x, y, z] = item.tile.draw_square;
        let key = group_key(x, y, z);
        if !selected_chunk(dirty, (key.0, key.1)) {
            continue;
        }
        match layer {
            Floor | MinusFloor | MinusFloorSE => {
                let phase = match layer {
                    Floor => 0,
                    MinusFloor => 1,
                    _ => 2,
                };
                let group = groups.entry(key).or_default();
                // renderJoinedRoofTile: draw the actual neighbor into
                // this chunk before the anchor; preserve the source
                // square for global/local depth interpolation.
                for &other in joins {
                    if let Some((joined, _, _, _, _)) = source.get(other) {
                        let mut duplicate = joined.clone();
                        duplicate.tile.draw_square = item.tile.draw_square;
                        duplicate.tile.tile.mode |= 64;
                        duplicate.tile.depth_delta += 0.00001;
                        group.push((phase, duplicate));
                    }
                }
                for seam in seams {
                    group.push((
                        phase,
                        SourceTile {
                            tile: item.tile.seam(seam),
                            page: item.page.clone(),
                        },
                    ));
                }
                group.extend(both(phase));
            }
            WorldItem => dynamic
                .entry((0, key.0, key.1, z, 0))
                .or_default()
                .extend(both(0)),
            TranslucentFloor => dynamic
                .entry((1, z, 0, key.0, key.1))
                .or_default()
                .extend(both(0)),
            Translucent => dynamic
                .entry((1, z, 1, key.0, key.1))
                .or_default()
                .extend(both(1)),
            TranslucentSE => dynamic
                .entry((1, z, 1, key.0, key.1))
                .or_default()
                .extend(both(2)),
        }
    }
    let order = |phase: u8, t: &SourceTile| {
        let [x, y, z] = t.tile.draw_square;
        // the floor, what lies on it in its own order, then the rest
        let rank = match phase {
            0 => 0,
            3 => 1,
            _ => 2,
        };
        (z, rank, y, x, phase)
    };
    for quad in ground.0 {
        let Some(page) = ground.1[usize::from(quad.puddle.is_some())] else {
            continue;
        };
        let [x, y, z] = quad.square;
        // the ground of a chunk without a floor has nothing to lie on
        let Some(group) = groups.get_mut(&group_key(x, y, z)) else {
            continue;
        };
        // 1: no depth map, 8: a premultiplied page, 64: an extra of the picture, which only the picture shows
        let tile = Tile {
            rect: quad.rect,
            uv: quad.uv,
            layer: 0.,
            square: [x as f32, y as f32, z as f32],
            mode: 1 | 8 | 64 | GROUND | if quad.diamond { 512 } else { 0 },
        };
        let mut tile = FboTile::new(tile, quad.alpha, ParentDepth::default(), 0.);
        tile.col = quad.col;
        if let Some(p) = &quad.puddle {
            tile.tile.mode |= PUDDLE;
            (tile.seam_x, tile.seam_y) = (p.x, p.y);
            tile.mask_slot = p.dirs;
            tile.parent_origin = [p.size, p.wet];
            tile.parent_layer = p.mud;
        }
        let page = Some(page.clone());
        group.push((3, SourceTile { tile, page }));
    }
    let ordered = |mut items: Vec<(u8, SourceTile)>| {
        items.sort_by_key(|(phase, t)| order(*phase, t));
        items.into_iter().map(|(_, t)| t).collect::<Vec<_>>()
    };
    (
        groups
            .into_iter()
            .map(|(key, items)| (key, ordered(items)))
            .collect(),
        dynamic
            .into_iter()
            .map(|(key, items)| (key, ordered(items)))
            .collect(),
    )
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ChunkUniform {
    rect: [f32; 4],
    origin: [f32; 4],
}

fn group_key(x: i32, y: i32, z: i32) -> GroupKey {
    (x.div_euclid(8), y.div_euclid(8), z.div_euclid(2) * 2)
}
fn texture_scale(zoom: f32, high_res: bool) -> u32 {
    if high_res && zoom > 1.0 / 0.75 {
        2
    } else {
        1
    }
}
/// FBORenderLevels.calculateTextureWidth/HeightForLevels and
/// FBORenderChunk.renderInWorldMainThread. World coordinates are 2x pixels.
fn chunk_rect(key: GroupKey, min: i32, max: i32, scale: u32) -> ([f32; 4], (u32, u32)) {
    let n = (max - min + 1).clamp(1, 2);
    let extra = if min == 0 && max <= 1 {
        512 - 192 * n - 32
    } else {
        0
    };
    let width = (1024 * scale).next_power_of_two();
    let height = ((512 + 192 * n + extra) as u32 * scale).next_power_of_two();
    let w = width as f32 / scale as f32;
    let h = height as f32 / scale as f32;
    let x = (key.0 - key.1) as f32 * 512.;
    let y = (key.0 + key.1) as f32 * 256. - min as f32 * 192.;
    (
        [x - w * 0.5, y - (192 * n + extra) as f32, w, h],
        (width, height),
    )
}
fn local_bounds_fit(bounds: Bounds, rect: [f32; 4]) -> bool {
    bounds.min[0] >= rect[0]
        && bounds.min[1] >= rect[1]
        && bounds.max[0] <= rect[0] + rect[2]
        && bounds.max[1] <= rect[1] + rect[3]
}
#[cfg(test)]
fn rect_bounds(rect: [f32; 4]) -> Bounds {
    let mut b = Bounds::empty();
    b.add(rect);
    b
}
fn mip_count(size: (u32, u32)) -> u32 {
    // Original DebugOptions: mipMaps=true, but highRes never generates mips.
    if size.0 <= 1024 {
        size.0.max(size.1).ilog2() + 1
    } else {
        1
    }
}
fn bytes_for(size: (u32, u32)) -> u64 {
    let mut total = u64::from(size.0) * u64::from(size.1) * 2; // original GL_DEPTH_COMPONENT16
    for level in 0..mip_count(size) {
        total += u64::from((size.0 >> level).max(1)) * u64::from((size.1 >> level).max(1)) * 4;
    }
    total
}

struct Geometry {
    buf: wgpu::Buffer,
    tiles: Vec<FboTile>,
    count: u32,
    bounds: Bounds,
    fit_bounds: Bounds,
    first_fit_bounds: Bounds,
    runs: Vec<PageRun>,
}
fn page_runs(tiles: &[SourceTile]) -> Vec<PageRun> {
    let mut runs: Vec<PageRun> = Vec::new();
    for (i, t) in tiles.iter().enumerate() {
        if let Some((r, _)) = runs.last_mut().filter(|(_, p)| *p == t.page) {
            r.end = i as u32 + 1;
        } else {
            runs.push((i as u32..i as u32 + 1, t.page.clone()));
        }
    }
    runs
}
fn geometry_changed(
    old: &[FboTile],
    new: &[FboTile],
    old_runs: &[PageRun],
    new_runs: &[PageRun],
) -> bool {
    bytemuck::cast_slice::<FboTile, u8>(old) != bytemuck::cast_slice::<FboTile, u8>(new)
        || old_runs != new_runs
}
/// Find the smallest contiguous write preserving unchanged prefix/suffix.
/// A changed instance count may move the suffix to a different GPU offset.
fn changed_tile_range(old: &[FboTile], new: &[FboTile]) -> std::ops::Range<usize> {
    let same = |a: &FboTile, b: &FboTile| bytemuck::bytes_of(a) == bytemuck::bytes_of(b);
    let start = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let end = if old.len() == new.len() {
        new.len()
            - old[start..]
                .iter()
                .rev()
                .zip(new[start..].iter().rev())
                .take_while(|(a, b)| same(a, b))
                .count()
    } else {
        new.len()
    };
    start..end
}
impl Geometry {
    fn new(device: &wgpu::Device, source: Vec<SourceTile>) -> Self {
        let runs = page_runs(&source);
        let tiles = source.into_iter().map(|s| s.tile).collect::<Vec<_>>();
        let bytes = bytemuck::cast_slice(&tiles);
        let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("FBO chunk source instances"),
            contents: bytes,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let (bounds, fit_bounds, first_fit_bounds) = Self::all_bounds(&tiles);
        Self {
            buf,
            count: tiles.len() as u32,
            tiles,
            bounds,
            fit_bounds,
            first_fit_bounds,
            runs,
        }
    }
    // Seam/roof duplicate overhang is INTENTIONALLY clipped by the
    // original chunk FBO. Only an unsupported base sprite overhang
    // triggers the conservative direct fallback.
    fn all_bounds(tiles: &[FboTile]) -> (Bounds, Bounds, Bounds) {
        let (mut all, mut fit, mut first) = (Bounds::empty(), Bounds::empty(), Bounds::empty());
        let first_z = tiles.first().map(|t| t.draw_square[2]);
        for t in tiles {
            t.add_bounds(&mut all);
            if !t.is_extra() {
                t.add_bounds(&mut fit);
                if Some(t.draw_square[2]) == first_z {
                    t.add_bounds(&mut first);
                }
            }
        }
        (all, fit, first)
    }
    fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        source: Vec<SourceTile>,
    ) -> bool {
        let runs = page_runs(&source);
        let tiles = source.iter().map(|s| s.tile).collect::<Vec<_>>();
        let bytes: &[u8] = bytemuck::cast_slice(&tiles);
        if !geometry_changed(&self.tiles, &tiles, &self.runs, &runs) {
            return false;
        }
        if bytes.len() as u64 > self.buf.size() {
            *self = Self::new(device, source);
        } else {
            let range = changed_tile_range(&self.tiles, &tiles);
            if !range.is_empty() {
                queue.write_buffer(
                    &self.buf,
                    (range.start * std::mem::size_of::<FboTile>()) as u64,
                    bytemuck::cast_slice(&tiles[range]),
                );
            }
            self.count = tiles.len() as u32;
            (self.bounds, self.fit_bounds, self.first_fit_bounds) = Self::all_bounds(&tiles);
            self.tiles = tiles;
            self.runs = runs;
        }
        true
    }
    fn visible_count(&self, max_z: i32) -> u32 {
        self.tiles.partition_point(|t| t.draw_square[2] <= max_z) as u32
    }
    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        bindings: &SourceBindings<'_>,
        count: u32,
        // the pipelines of a chunk's picture; None: drawn straight to the screen, without the extras
        picture: Option<(&wgpu::RenderPipeline, &wgpu::RenderPipeline)>,
    ) -> Result<(), String> {
        pass.set_vertex_buffer(0, self.buf.slice(..));
        for (range, page) in &self.runs {
            if range.start >= count {
                break;
            }
            let ground = self.tiles[range.start as usize].tile.mode & GROUND != 0;
            if ground && picture.is_none() {
                continue;
            }
            let bind = (bindings.get(page))
                .ok_or_else(|| format!("FBO source page not bound: {page:?}"))?;
            pass.set_bind_group(0, bind, &[]);
            let end = range.end.min(count);
            if let Some((local, on_floor)) = picture {
                if ground {
                    pass.set_pipeline(on_floor);
                }
                pass.draw(0..4, range.start..end);
                if ground {
                    pass.set_pipeline(local);
                }
            } else {
                // Direct fallback has no chunk boundary to repair. Never
                // draw the seam or neighbouring roof a second time.
                let mut i = range.start;
                while i < end {
                    if self.tiles[i as usize].is_extra() {
                        i += 1;
                        continue;
                    }
                    let start = i;
                    while i < end && !self.tiles[i as usize].is_extra() {
                        i += 1;
                    }
                    pass.draw(0..4, start..i);
                }
            }
        }
        Ok(())
    }
}

struct Raster {
    size: (u32, u32),
    _color: wgpu::Texture,
    color: wgpu::TextureView,
    _depth: wgpu::Texture,
    depth: wgpu::TextureView,
    sample: wgpu::BindGroup,
    sample_linear: wgpu::BindGroup,
    mips: Vec<(wgpu::BindGroup, wgpu::TextureView)>,
}
impl Raster {
    fn sample(&self, linear: bool) -> &wgpu::BindGroup {
        if linear {
            &self.sample_linear
        } else {
            &self.sample
        }
    }
    fn generate_mips(&self, enc: &mut wgpu::CommandEncoder, pipeline: &wgpu::RenderPipeline) {
        for (source, target) in &self.mips {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("generate chunk color mip"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, source, &[]);
            pass.draw(0..4, 0..1);
        }
    }
}
struct CachedRaster {
    raster: Raster,
    // Uniform is unique per raster, never rewritten between passes.
    _uniform: wgpu::Buffer,
    chunk: wgpu::BindGroup,
    dirty: bool,
    last_used: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FboCacheStats {
    pub hits: u64,
    pub builds: u64,
    pub evictions: u64,
    pub direct_fallback_groups: u64,
    pub transient_rasters: u64,
    pub resident_bytes: u64,
    pub resident_pages: usize,
    pub pooled_pages: usize,
}

pub(super) struct FboCache {
    local: wgpu::RenderPipeline,
    ground: wgpu::RenderPipeline,
    opaque_world: wgpu::RenderPipeline,
    translucent: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    chunk_layout: wgpu::BindGroupLayout,
    sample_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    sampler_linear: wgpu::Sampler,
    sampler_mip: wgpu::Sampler,
    sampler_mip_linear: wgpu::Sampler,
    mip_layout: wgpu::BindGroupLayout,
    mip_pipeline: wgpu::RenderPipeline,
    groups: BTreeMap<GroupKey, Geometry>,
    // z-order, floor pass before minus-floor, x/y chunk order.
    dynamic: BTreeMap<DynamicKey, Geometry>,
    /// the trees that were on the screen, by square
    tree_alpha: HashMap<[i32; 3], TreeAlpha>,
    /// `CellLoader.isoTreeCache.size()`, as far as the trees above went into it
    tree_pool: usize,
    pages: HashMap<RasterKey, CachedRaster>,
    pool: Vec<Raster>,
    scratch: Option<Raster>,
    bytes: u64,
    tick: u64,
    high_res: bool,
    last_frame: Option<(Bounds, i32)>,
    stats: FboCacheStats,
}

fn vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 15] = wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32,3=>Float32x3,4=>Uint32,5=>Float32,6=>Float32x4,7=>Uint32,8=>Uint32x2,9=>Float32x4,10=>Float32x4,11=>Float32x2,12=>Uint32,13=>Float32,14=>Uint32x4];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<FboTile>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &ATTRS,
    }
}
#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    vertex: &str,
    fragment: &str,
    format: wgpu::TextureFormat,
    blend: wgpu::BlendState,
    write_depth: bool,
    geometry: bool,
) -> wgpu::RenderPipeline {
    let buffers = [Some(vertex_layout())];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(vertex),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex),
            compilation_options: Default::default(),
            buffers: if geometry { &buffers } else { &[] },
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: if vertex == "vs_local" {
                wgpu::TextureFormat::Depth16Unorm
            } else {
                wgpu::TextureFormat::Depth32Float
            },
            depth_write_enabled: Some(write_depth),
            // only the ground's local pass writes no depth, and it is not tested either (IndieGL.disableDepthTest)
            depth_compare: Some(if vertex == "vs_local" && !write_depth {
                wgpu::CompareFunction::Always
            } else {
                wgpu::CompareFunction::LessEqual
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
fn texture_layout(binding: u32, depth: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: if depth {
                wgpu::TextureSampleType::Depth
            } else {
                wgpu::TextureSampleType::Float { filterable: true }
            },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

impl FboCache {
    pub(super) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        atlas_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let chunk_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("FBO chunk origin"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let sample_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("FBO raster textures"),
            entries: &[
                texture_layout(0, false),
                texture_layout(1, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("chunk nearest composite"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let sampler_linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("chunk linear magnification"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let sampler_mip = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("chunk mipmapped composite"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let sampler_mip_linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("chunk mipmapped linear magnification"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let mip_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("chunk color mip source"),
            entries: &[texture_layout(0, false)],
        });
        let mip_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("chunk color mip generation"),
            bind_group_layouts: &[Some(&mip_layout)],
            immediate_size: 0,
        });
        let mip_shader = device.create_shader_module(wgpu::include_wgsl!("world_fbo_mip.wgsl"));
        let mip_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("chunk color mip generation"),
            layout: Some(&mip_pl),
            vertex: wgpu::VertexState {
                module: &mip_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &mip_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let raster_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("local chunk raster"),
            bind_group_layouts: &[Some(atlas_layout), Some(&chunk_layout)],
            immediate_size: 0,
        });
        let world_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world object passes"),
            bind_group_layouts: &[Some(atlas_layout)],
            immediate_size: 0,
        });
        let composite_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("chunk composite"),
            bind_group_layouts: &[
                Some(atlas_layout),
                Some(&chunk_layout),
                Some(&sample_layout),
            ],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("world_fbo.wgsl"));
        let composite_shader =
            device.create_shader_module(wgpu::include_wgsl!("world_fbo_composite.wgsl"));
        // Straight source colors rasterized into premultiplied color; chunk
        // composition uses original glBlendFuncSeparate(1,771,773,1).
        let composite_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        Self {
            local: pipeline(
                device,
                &raster_layout,
                &shader,
                "vs_local",
                "fs_local",
                wgpu::TextureFormat::Rgba8Unorm,
                composite_blend,
                true,
                true,
            ),
            ground: pipeline(
                device,
                &raster_layout,
                &shader,
                "vs_local",
                "fs_local",
                wgpu::TextureFormat::Rgba8Unorm,
                composite_blend,
                false,
                true,
            ),
            opaque_world: pipeline(
                device,
                &world_layout,
                &shader,
                "vs_world",
                "fs_world",
                format,
                composite_blend,
                true,
                true,
            ),
            translucent: pipeline(
                device,
                &world_layout,
                &shader,
                "vs_world",
                "fs_world",
                format,
                wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
                false,
                true,
            ),
            composite: pipeline(
                device,
                &composite_layout,
                &composite_shader,
                "vs_main",
                "fs_main",
                format,
                composite_blend,
                true,
                false,
            ),
            chunk_layout,
            sample_layout,
            sampler,
            sampler_linear,
            sampler_mip,
            sampler_mip_linear,
            mip_layout,
            mip_pipeline,
            groups: BTreeMap::new(),
            dynamic: BTreeMap::new(),
            tree_alpha: HashMap::new(),
            tree_pool: 0,
            pages: HashMap::new(),
            pool: Vec::new(),
            scratch: None,
            bytes: 0,
            tick: 0,
            high_res: false,
            last_frame: None,
            stats: FboCacheStats::default(),
        }
    }
    pub(super) fn set_high_res(&mut self, value: bool) {
        self.high_res = value;
    }
    pub(super) fn stats(&self) -> FboCacheStats {
        FboCacheStats {
            resident_bytes: self.bytes + self.scratch.as_ref().map_or(0, |r| bytes_for(r.size)),
            resident_pages: self.pages.len(),
            pooled_pages: self.pool.len(),
            ..self.stats
        }
    }
    pub(super) fn is_cached_square(&self, (x, y, z): (i32, i32, i32)) -> bool {
        let group = group_key(x, y, z);
        self.pages
            .iter()
            .any(|(key, page)| key.0 == group && z >= key.1 && z <= key.2 && !page.dirty)
    }

    /// Static owner classification comes from the original tile definitions,
    /// not alpha heuristics. Geometry equality is exact, not a hash guess.
    pub(super) fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tiles: impl Iterator<Item = FboInput>,
        changed_depth: &std::collections::HashSet<(u32, u32, u32)>,
        atlas_size: (u32, u32),
        invalidate_all: bool,
    ) {
        self.sync_selected(
            device,
            queue,
            tiles,
            (&[], [None; 2]),
            None,
            changed_depth,
            atlas_size,
            invalidate_all,
        );
    }
    /// Replace all geometry of the specified chunks, including absent groups.
    /// Source may include clean neighbour inputs solely for roof join references;
    /// roof indices must refer to this compact source list. Callers must include
    /// dependent anchor chunks when a joined sprite or source generation changes.
    pub(super) fn sync_chunks(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tiles: Vec<FboInput>,
        ground: GroundSource<'_>,
        dirty: &HashSet<(i32, i32)>,
    ) {
        if dirty.is_empty() {
            return;
        }
        self.sync_selected(
            device,
            queue,
            tiles.into_iter(),
            ground,
            Some(dirty),
            &HashSet::new(),
            (0, 0),
            false,
        );
    }
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    fn sync_selected(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tiles: impl Iterator<Item = FboInput>,
        ground: GroundSource<'_>,
        dirty: Option<&HashSet<(i32, i32)>>,
        changed_depth: &HashSet<(u32, u32, u32)>,
        atlas_size: (u32, u32),
        invalidate_all: bool,
    ) {
        let (groups, dynamic) = source_batches(tiles, ground, dirty);
        remove_stale(&mut self.groups, &groups, dirty, |(x, y, _)| (x, y));
        remove_stale(&mut self.dynamic, &dynamic, dirty, dynamic_chunk);
        let mut changed_groups = HashSet::new();
        for (key, tiles) in groups {
            let changed_map = tiles.iter().any(|t| {
                t.page.is_none()
                    && changed_depth.contains(&(
                        t.tile.tile.layer.round() as u32,
                        (t.tile.tile.uv[0] * atlas_size.0 as f32).round() as u32,
                        (t.tile.tile.uv[1] * atlas_size.1 as f32).round() as u32,
                    ))
            });
            let changed = if let Some(g) = self.groups.get_mut(&key) {
                g.update(device, queue, tiles)
            } else {
                self.groups.insert(key, Geometry::new(device, tiles));
                true
            };
            if changed || changed_map || invalidate_all {
                changed_groups.insert(key);
            }
        }
        // Visit cached rasters once, rather than once for every changed group.
        for (rk, page) in &mut self.pages {
            if changed_groups.contains(&rk.0) {
                page.dirty = true;
            }
        }
        let dead = self
            .pages
            .keys()
            .filter(|k| !self.groups.contains_key(&k.0))
            .copied()
            .collect::<Vec<_>>();
        for key in dead {
            self.retire(key);
        }
        for (key, tiles) in dynamic {
            if let Some(g) = self.dynamic.get_mut(&key) {
                g.update(device, queue, tiles);
            } else {
                self.dynamic.insert(key, Geometry::new(device, tiles));
            }
        }
        self.forget_trees(dirty);
    }
    fn retire(&mut self, key: RasterKey) {
        if let Some(page) = self.pages.remove(&key) {
            self.stats.evictions += 1;
            self.pool.push(page.raster);
        }
    }
    fn allocate(&mut self, device: &wgpu::Device, size: (u32, u32)) -> Option<Raster> {
        if let Some(i) = self.pool.iter().position(|p| p.size == size) {
            return Some(self.pool.swap_remove(i));
        }
        let needed = bytes_for(size);
        if size.0 > device.limits().max_texture_dimension_2d
            || size.1 > device.limits().max_texture_dimension_2d
            || needed > CACHE_BYTES - SCRATCH_BYTES
        {
            return None;
        }
        while self.bytes + needed > CACHE_BYTES - SCRATCH_BYTES && self.let_one_go() {
            if let Some(i) = self.pool.iter().position(|p| p.size == size) {
                return Some(self.pool.swap_remove(i));
            }
        }
        if self.bytes + needed > VISIBLE_BYTES {
            return None;
        }
        let raster = self.create_raster(device, size);
        self.bytes += needed;
        Some(raster)
    }
    /// Drop a pooled raster, else pool the page longest out of view; false when every raster is in this frame's composition.
    fn let_one_go(&mut self) -> bool {
        if let Some(r) = self.pool.pop() {
            self.bytes -= bytes_for(r.size);
            return true;
        }
        let key = self
            .pages
            .iter()
            .filter(|(_, p)| p.last_used != self.tick)
            .min_by_key(|(_, p)| p.last_used)
            .map(|(k, _)| *k);
        key.map(|k| self.retire(k)).is_some()
    }
    fn create_raster(&self, device: &wgpu::Device, size: (u32, u32)) -> Raster {
        let levels = mip_count(size);
        let make = |format, mip_level_count| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("resident chunk FBO"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let c = make(wgpu::TextureFormat::Rgba8Unorm, levels);
        let d = make(wgpu::TextureFormat::Depth16Unorm, 1);
        let mip_view = |level| {
            c.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let color = mip_view(0);
        let depth = d.create_view(&Default::default());
        let all_color = c.create_view(&Default::default());
        let sample = |sampler: &wgpu::Sampler| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("chunk FBO color and depth"),
                layout: &self.sample_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&all_color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        };
        let sample_linear = sample(if levels > 1 {
            &self.sampler_mip_linear
        } else {
            &self.sampler_linear
        });
        let sample = sample(if levels > 1 {
            &self.sampler_mip
        } else {
            &self.sampler
        });
        let mut mips = Vec::new();
        for level in 1..levels {
            let source = mip_view(level - 1);
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("chunk color mip source"),
                layout: &self.mip_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&source),
                }],
            });
            mips.push((bind, mip_view(level)));
        }
        Raster {
            size,
            _color: c,
            color,
            _depth: d,
            depth,
            sample,
            sample_linear,
            mips,
        }
    }
    fn make_page(
        &mut self,
        device: &wgpu::Device,
        key: RasterKey,
        rect: [f32; 4],
        size: (u32, u32),
    ) -> Option<CachedRaster> {
        let raster = self.allocate(device, size)?;
        let (uniform, chunk) = self.make_projection(device, key.0, rect);
        Some(CachedRaster {
            raster,
            _uniform: uniform,
            chunk,
            dirty: true,
            last_used: self.tick,
        })
    }
    fn make_projection(
        &self,
        device: &wgpu::Device,
        key: GroupKey,
        rect: [f32; 4],
    ) -> (wgpu::Buffer, wgpu::BindGroup) {
        let origin = [key.0 as f32, key.1 as f32, key.2 as f32, 0.];
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("local chunk raster projection"),
            contents: bytemuck::bytes_of(&ChunkUniform { rect, origin }),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let chunk = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("local chunk raster projection"),
            layout: &self.chunk_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        (uniform, chunk)
    }
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub(super) fn draw(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        bindings: &SourceBindings<'_>,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        viewport: Bounds,
        zoom: f32,
        max_z: i32,
        clear: [f64; 3],
    ) -> Result<(), String> {
        self.tick = self.tick.wrapping_add(1);
        self.last_frame = Some((viewport, max_z));
        let scale = texture_scale(zoom, self.high_res);
        let linear = 1.0 / zoom == 0.75;
        // Plan in original x/y/level order; no draw is skipped for budget.
        let visible = self
            .groups
            .iter()
            .filter_map(|(&key, g)| {
                if !g.bounds.visible(viewport) {
                    return None;
                }
                let count = g.visible_count(max_z);
                if count == 0 {
                    return None;
                }
                let min = g.tiles[0].draw_square[2];
                let max = g.tiles[count as usize - 1].draw_square[2];
                let (rect, size) = chunk_rect(key, min, max, scale);
                let fits = local_bounds_fit(
                    if count == g.count {
                        g.fit_bounds
                    } else {
                        g.first_fit_bounds
                    },
                    rect,
                );
                Some((key, (key, min, max, scale), count, rect, size, fits))
            })
            .collect::<Vec<_>>();
        // Protect visible existing pages before any allocation/eviction.
        for &(_, key, _, _, _, fits) in &visible {
            if fits {
                if let Some(p) = self.pages.get_mut(&key) {
                    p.last_used = self.tick;
                }
            }
        }
        // FBORenderCell.renderOneLevel: every dirty chunk on the screen is painted into its picture in this frame
        let mut plan = Vec::with_capacity(visible.len());
        let mut built = 0;
        for (group, key, count, rect, size, fits) in visible {
            if !fits {
                plan.push((group, count, None, rect, size, fits));
                continue;
            }
            if !self.pages.contains_key(&key) {
                if let Some(page) = self.make_page(device, key, rect, size) {
                    self.pages.insert(key, page);
                } else {
                    plan.push((group, count, None, rect, size, fits));
                    continue;
                }
            }
            let Some(page) = self.pages.get_mut(&key) else {
                plan.push((group, count, None, rect, size, fits));
                continue;
            };
            if page.dirty {
                let g = &self.groups[&group];
                let mut pass = begin_pass(
                    enc,
                    &page.raster.color,
                    &page.raster.depth,
                    Some(wgpu::Color::TRANSPARENT),
                    "rasterize dirty original chunk",
                );
                pass.set_pipeline(&self.local);
                pass.set_bind_group(1, &page.chunk, &[]);
                g.draw(
                    &mut pass,
                    bindings,
                    count,
                    Some((&self.local, &self.ground)),
                )?;
                drop(pass);
                page.raster.generate_mips(enc, &self.mip_pipeline);
                page.dirty = false;
                built += 1;
            } else {
                self.stats.hits += 1;
            }
            page.last_used = self.tick;
            plan.push((group, count, Some(key), rect, size, fits));
        }
        // (after zooming in, the rasters of the wider view go)
        while self.bytes > CACHE_BYTES - SCRATCH_BYTES && self.let_one_go() {}
        let mut clear = Some(wgpu::Color {
            r: clear[0],
            g: clear[1],
            b: clear[2],
            a: 1.,
        });
        let scratch_ok = |size: (u32, u32)| {
            bytes_for(size) <= SCRATCH_BYTES
                && size.0 <= device.limits().max_texture_dimension_2d
                && size.1 <= device.limits().max_texture_dimension_2d
        };
        let needs_scratch = |p: &PlanEntry| p.2.is_none() && p.5 && scratch_ok(p.4);
        let mut i = 0;
        while i < plan.len() {
            if needs_scratch(&plan[i]) {
                let (group, count, _, rect, size, _) = plan[i];
                // Same raster/composite even on a cold miss. One transient
                // texture is reused in encoder order; distinct projection
                // uniforms are never overwritten before submission.
                if self.scratch.as_ref().is_none_or(|r| r.size != size) {
                    self.scratch = None;
                    self.scratch = Some(self.create_raster(device, size));
                }
                let raster = self.scratch.as_ref().ok_or("missing scratch FBO")?;
                let (_uniform, chunk) = self.make_projection(device, group, rect);
                {
                    let mut pass = begin_pass(
                        enc,
                        &raster.color,
                        &raster.depth,
                        Some(wgpu::Color::TRANSPARENT),
                        "rasterize transient chunk",
                    );
                    pass.set_pipeline(&self.local);
                    pass.set_bind_group(1, &chunk, &[]);
                    self.groups[&group].draw(
                        &mut pass,
                        bindings,
                        count,
                        Some((&self.local, &self.ground)),
                    )?;
                }
                raster.generate_mips(enc, &self.mip_pipeline);
                {
                    let mut pass =
                        begin_pass(enc, color, depth, clear.take(), "compose transient chunk");
                    pass.set_pipeline(&self.composite);
                    pass.set_bind_group(0, bindings.any().ok_or("missing FBO camera bind")?, &[]);
                    pass.set_bind_group(1, &chunk, &[]);
                    pass.set_bind_group(2, raster.sample(linear), &[]);
                    pass.draw(0..4, 0..1);
                }
                self.stats.transient_rasters += 1;
                i += 1;
            } else {
                let mut pass = begin_pass(
                    enc,
                    color,
                    depth,
                    clear.take(),
                    "compose resident chunk FBOs",
                );
                while i < plan.len() && !needs_scratch(&plan[i]) {
                    let (group, count, key, _, _, _) = plan[i];
                    if let Some(key) = key {
                        let page = &self.pages[&key];
                        pass.set_pipeline(&self.composite);
                        pass.set_bind_group(
                            0,
                            bindings.any().ok_or("missing FBO camera bind")?,
                            &[],
                        );
                        pass.set_bind_group(1, &page.chunk, &[]);
                        pass.set_bind_group(2, page.raster.sample(linear), &[]);
                        pass.draw(0..4, 0..1);
                    } else {
                        // Oversized overhang or unsupported device extent:
                        // retain real geometry instead of silently clipping.
                        pass.set_pipeline(&self.opaque_world);
                        self.groups[&group].draw(&mut pass, bindings, count, None)?;
                        self.stats.direct_fallback_groups += 1;
                    }
                    i += 1;
                }
            }
        }
        if let Some(clear) = clear {
            drop(begin_pass(
                enc,
                color,
                depth,
                Some(clear),
                "empty chunk scene",
            ));
        }
        self.stats.builds += built;
        log::trace!(
            "chunk FBO: {built} rasterized, {} pages, {} MiB",
            self.pages.len(),
            self.bytes / (1024 * 1024)
        );
        Ok(())
    }
    /// The `fadeAlpha` and `cutawayAlpha` steps of zombie.iso.objects.IsoTree.render, once per frame before `draw`, for the
    /// trees in view: the others keep theirs, as the original renders only what is on the screen. The instances carry what
    /// `faded_tree` and the vertex shader read in `seam_x`, which only seams use otherwise: the alpha inside the stencil mask
    /// (0: no mask), the alpha of a `transparent` tree (0: not transparent), and 1 for a sprite that is not drawn.
    pub(super) fn fade_trees(
        &mut self,
        queue: &wgpu::Queue,
        fade: Option<&TreeFade>,
        can_see: &dyn Fn(i32, i32, i32) -> bool,
        view: Bounds,
        max_z: i32,
    ) {
        if fade.is_none() && self.tree_alpha.is_empty() {
            return;
        }
        if fade.is_none() {
            self.tree_alpha.clear();
        }
        for (key, g) in &mut self.dynamic {
            // without a player every tree goes back to whole, in view or not
            if key.0 == 0 || fade.is_some() && (key.1 > max_z || !g.bounds.visible(view)) {
                continue;
            }
            let mut tree: Option<([i32; 3], TreeDraw)> = None;
            let mut changed: Option<(usize, usize)> = None;
            for (i, t) in g.tiles.iter_mut().enumerate() {
                if !t.is_tree() {
                    continue;
                }
                let square = t.draw_square;
                // the sprites of one tree follow each other; the first is the whole tree's, never the trunk or treetop
                let draw = match (tree, fade) {
                    (Some((at, draw)), _) if at == square => draw,
                    (_, None) => TreeDraw::default(),
                    (_, Some(f)) => {
                        let pool = &mut self.tree_pool;
                        let alpha = self.tree_alpha.entry(square).or_insert_with(|| {
                            // IsoTree.getNew: one that was used before has 1 (reset), a new one the 0 of a Java field
                            let reused = *pool > 0;
                            *pool -= usize::from(reused);
                            TreeAlpha {
                                fade: 1.0,
                                cutaway: if reused { 1.0 } else { 0.0 },
                            }
                        });
                        alpha.step(f, square, TreeRole::of(t.tree_role()), can_see)
                    }
                };
                tree = Some((square, draw));
                let shown = draw.instance(TreeRole::of(t.tree_role()));
                if t.seam_x[..3] != shown {
                    t.seam_x[..3].copy_from_slice(&shown);
                    changed = Some((changed.map_or(i, |c| c.0), i + 1));
                }
            }
            if let Some((from, to)) = changed {
                let at = from * std::mem::size_of::<FboTile>();
                queue.write_buffer(&g.buf, at as u64, bytemuck::cast_slice(&g.tiles[from..to]));
            }
        }
    }
    /// Forgets the trees that left the selected chunks. The original resets them into `CellLoader.isoTreeCache`.
    fn forget_trees(&mut self, dirty: Option<&HashSet<(i32, i32)>>) {
        if self.tree_alpha.is_empty() {
            return;
        }
        let trees: HashSet<[i32; 3]> = (self.dynamic.iter())
            .filter(|(key, _)| key.0 != 0 && selected_chunk(dirty, dynamic_chunk(**key)))
            .flat_map(|(_, g)| &g.tiles)
            .filter(|t| t.is_tree())
            .map(|t| t.draw_square)
            .collect();
        let before = self.tree_alpha.len();
        self.tree_alpha.retain(|square, _| {
            let chunk = (square[0].div_euclid(8), square[1].div_euclid(8));
            !selected_chunk(dirty, chunk) || trees.contains(square)
        });
        self.tree_pool += before - self.tree_alpha.len();
    }
    pub(super) fn draw_translucent(
        &self,
        enc: &mut wgpu::CommandEncoder,
        bindings: &SourceBindings<'_>,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) -> Result<(), String> {
        let Some((view, max_z)) = self.last_frame else {
            return Ok(());
        };
        let mut pass = begin_pass(
            enc,
            color,
            depth,
            None,
            "world items and translucent objects",
        );
        // World items precede translucent floor/nonfloor (original default
        // ItemsInChunkTexture=false). Translucent objects never write depth.
        for (&(phase, a, _, c, _), g) in &self.dynamic {
            let z = if phase == 0 { c } else { a };
            if z > max_z || !g.bounds.visible(view) {
                continue;
            }
            pass.set_pipeline(if phase == 0 {
                &self.opaque_world
            } else {
                &self.translucent
            });
            g.draw(&mut pass, bindings, g.count, None)?;
        }
        Ok(())
    }
}

/// zombie.iso.fboRenderChunk.FBORenderCell.isTranslucentTree with zombie.iso.IsoCell.isInStencil: the tree's square is in
/// front of the player (anywhere while aiming or driving) and its sprite can reach a stencil mask.
fn is_translucent_tree(f: &TreeFade, [x, y, z]: [i32; 3]) -> bool {
    if !f.everywhere && (x < f.player[0] || y < f.player[1]) {
        return false;
    }
    let sx = ((x - y) * 64) as f32;
    let sy = ((x + y) * 32 - z * 192) as f32;
    // (centre, half the mask's side on the screen: the textures are 1024 and 512 pixels wide, drawn twice as big)
    [Some((f.mask, 1024.0)), f.cursor.map(|c| (c, 512.0))]
        .into_iter()
        .flatten()
        .any(|([cx, cy], half)| {
            sx + 64.0 > cx - half
                && sx - 64.0 < cx + half
                && sy + 64.0 > cy - half
                && sy - 192.0 < cy + half
        })
}
/// Which sprite of a tree an instance is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TreeRole {
    /// not a tree, or one of the smaller ones, which are never cut
    #[default]
    Plain,
    /// a giant tree without cut sprites: it fades out whole
    Giant,
    /// the whole sprite of a giant tree with cut ones
    Whole,
    Trunk,
    Treetop,
}
impl TreeRole {
    const ALL: [Self; 5] = [
        Self::Plain,
        Self::Giant,
        Self::Whole,
        Self::Trunk,
        Self::Treetop,
    ];
    fn of(number: f32) -> Self {
        Self::ALL[(number as usize).min(4)]
    }
}
/// `IsoTree.fadeAlpha` and `cutawayAlpha`
#[derive(Clone, Copy, Debug, PartialEq)]
struct TreeAlpha {
    fade: f32,
    cutaway: f32,
}
/// How a tree is drawn this frame.
#[derive(Clone, Copy, Debug, Default)]
struct TreeDraw {
    /// `fadeAlpha` when drawn through the stencil mask, else 0
    stencil: f32,
    /// `min(cutawayAlpha, fadeAlpha)` when `cutawayAlpha != 1`
    transparent: Option<f32>,
    /// the trunk and the treetop stand for the whole tree
    cut: bool,
}
impl TreeAlpha {
    /// The alpha steps of zombie.iso.objects.IsoTree.render, and which sprites it adds to FBORenderTrees.
    fn step(
        &mut self,
        f: &TreeFade,
        square: [i32; 3],
        role: TreeRole,
        can_see: &dyn Fn(i32, i32, i32) -> bool,
    ) -> TreeDraw {
        let stencil = tree_fade_alpha(self.fade, is_translucent_tree(f, square), f.step);
        if stencil > 0.0 {
            self.fade = stencil;
        }
        let transparent = role != TreeRole::Plain && is_cut_tree(f, square, can_see);
        self.cutaway = if transparent {
            (self.cutaway - f.step).max(0.0)
        } else {
            (self.cutaway + f.step).min(1.0)
        };
        TreeDraw {
            stencil,
            transparent: (self.cutaway != 1.0).then(|| self.cutaway.min(self.fade)),
            cut: transparent && self.cutaway != 1.0 && role == TreeRole::Whole,
        }
    }
}
impl TreeDraw {
    /// `seam_x` of an instance (`fade_trees`).
    fn instance(&self, role: TreeRole) -> [f32; 3] {
        const HIDDEN: [f32; 3] = [0.0, 0.0, 1.0];
        let whole = !matches!(role, TreeRole::Trunk | TreeRole::Treetop);
        if whole == self.cut {
            return HIDDEN;
        }
        match self.transparent {
            // the trunk is not `transparent`
            Some(_) if role == TreeRole::Trunk => [self.stencil, 0.0, 0.0],
            Some(alpha) if alpha <= 0.0 => HIDDEN,
            Some(alpha) => [self.stencil, alpha, 0.0],
            None => [self.stencil, 0.0, 0.0],
        }
    }
}
/// `transparent` of zombie.iso.objects.IsoTree.render, for a tree whose sprite's name contains "XL".
fn is_cut_tree(f: &TreeFade, [x, y, z]: [i32; 3], can_see: &dyn Fn(i32, i32, i32) -> bool) -> bool {
    let c = &f.cut;
    let (fx, fy) = (x as f32, y as f32);
    let (dx, dy) = (fx - c.at[0], fy - c.at[1]);
    // isWithinDistanceSquared
    let within = |distance: f32| dx * dx + dy * dy <= distance * distance;
    if c.aiming {
        // countObscuredSeenSquaresOriginal: the eight squares around
        let around = || {
            (-1..=1)
                .flat_map(|oy| (-1..=1).map(move |ox| (ox, oy)))
                .filter(|&(ox, oy)| (ox, oy) != (0, 0) && can_see(x + ox, y + oy, z))
                .count()
        };
        if can_see(x, y, z) || around() >= 4 {
            return true;
        }
    }
    // isPlayerInsideARoom
    if let Some([rx, ry, w, h]) = c.room {
        if x >= rx && y >= ry && (x <= rx + w + 8 && y <= ry + h + 8 || within(24.0)) {
            return true;
        }
    }
    // isPlayerCloseToARoom
    if c.near_room && within(9.0) {
        return true;
    }
    c.driving.is_some_and(|[lx, ly]| {
        let distance = dx * dx + dy * dy;
        // Vector2.angleBetween; a NaN (the tree's corner is where the player is) fails both comparisons
        let length = |x: f32, y: f32| (x * x + y * y).sqrt();
        let dot = (lx * dx + ly * dy) / (length(lx, ly) * length(dx, dy));
        let angle = f64::from(dot.clamp(-1.0, 1.0)).acos() as f32;
        distance < 484.0 && angle <= 100f64.to_radians() as f32
            || distance < 4096.0 && angle <= 30f64.to_radians() as f32
    })
}
/// `IsoTree.fadeAlpha` after a frame (IsoTree.render, the `bUseStencil` branch), or 0 when the tree needs no stencil.
fn tree_fade_alpha(alpha: f32, translucent: bool, step: f32) -> f32 {
    if translucent {
        (alpha - step).max(0.05)
    } else if alpha < 1.0 {
        // the frame that reaches 1 is still drawn through the mask
        (alpha + step).min(1.0)
    } else {
        0.0
    }
}

fn begin_pass<'a>(
    enc: &'a mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    clear: Option<wgpu::Color>,
    label: &str,
) -> wgpu::RenderPass<'a> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: if clear.is_some() {
                    wgpu::LoadOp::Clear(1.)
                } else {
                    wgpu::LoadOp::Load
                },
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grouping_and_zoom() {
        assert_eq!(group_key(-1, -9, -1), (-1, -2, -2));
        assert_eq!(group_key(7, 8, 1), (0, 1, 0));
        assert_eq!(texture_scale(2., false), 1);
        assert_eq!(texture_scale(2., true), 2);
        assert_eq!(texture_scale(1., true), 1);
        let (rect, size) = chunk_rect((0, 0, 0), 0, 1, 1);
        assert_eq!(rect, [-512., -480., 1024., 1024.]);
        assert_eq!(size, (1024, 1024));
        assert_eq!(chunk_rect((0, 0, 0), 0, 1, 2), (rect, (2048, 2048)));
    }
    #[test]
    fn the_world_shader_is_valid() {
        use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};
        let module = wgpu::naga::front::wgsl::parse_str(include_str!("world_fbo.wgsl")).unwrap();
        Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .unwrap();
    }
    #[test]
    fn trees_in_front_of_the_player_fade_and_come_back() {
        let mut f = TreeFade {
            player: [100, 100],
            everywhere: false,
            step: 0.045,
            mask: [0.0, 6400.0],
            cursor: None,
            cut: Default::default(),
        };
        assert!(is_translucent_tree(&f, [100, 101, 0]));
        assert!(!is_translucent_tree(&f, [99, 101, 0]));
        assert!(!is_translucent_tree(&f, [140, 100, 0]));
        f.everywhere = true;
        assert!(is_translucent_tree(&f, [99, 99, 0]));
        // 0.95 / 0.045: 22 frames at 30 a second down to 0.05, as many back, then the tree is whole
        let steps = |mut a: f32, on: bool, end: f32| {
            let mut n = 0;
            while a != end {
                a = tree_fade_alpha(a, on, f.step);
                n += 1;
            }
            n
        };
        assert_eq!(steps(1.0, true, 0.05), 22);
        assert_eq!(steps(0.05, false, 1.0), 22);
        assert_eq!(tree_fade_alpha(1.0, false, f.step), 0.0);
    }
    #[test]
    fn a_giant_tree_near_the_players_room_is_cut_to_its_trunk() {
        let mut f = TreeFade {
            player: [100, 100],
            everywhere: false,
            step: 0.045,
            mask: [1e9; 2],
            cursor: None,
            cut: super::super::TreeCut {
                at: [100.5, 100.5],
                room: Some([98, 98, 5, 5]),
                ..Default::default()
            },
        };
        let blind = |_, _, _| false;
        // eight squares past the room's far side, and not before its near side
        assert!(is_cut_tree(&f, [111, 111, 0], &blind));
        assert!(!is_cut_tree(&f, [97, 100, 0], &blind));
        let mut a = TreeAlpha {
            fade: 1.0,
            cutaway: 1.0,
        };
        let square = [105, 105, 0];
        let d = a.step(&f, square, TreeRole::Whole, &blind);
        assert_eq!(d.instance(TreeRole::Whole), [0.0, 0.0, 1.0]);
        assert_eq!(d.instance(TreeRole::Trunk), [0.0, 0.0, 0.0]);
        assert_eq!(d.instance(TreeRole::Treetop), [0.0, 1.0 - 0.045, 0.0]);
        // out of the room: the whole tree comes back
        f.cut.room = None;
        let d = a.step(&f, square, TreeRole::Whole, &blind);
        assert_eq!(d.instance(TreeRole::Whole), [0.0; 3]);
        assert_eq!(d.instance(TreeRole::Trunk), [0.0, 0.0, 1.0]);
        // driving: far ahead but not far aside
        f.cut.driving = Some([1.0, 0.0]);
        assert!(is_cut_tree(&f, [150, 101, 0], &blind));
        assert!(!is_cut_tree(&f, [101, 150, 0], &blind));
    }
    #[test]
    fn never_admit_clipped_geometry() {
        let rect = [-512., -480., 1024., 1024.];
        assert!(local_bounds_fit(
            rect_bounds([-512., -480., 1024., 1024.]),
            rect
        ));
        assert!(!local_bounds_fit(rect_bounds([-513., 0., 10., 10.]), rect));
    }
    #[test]
    fn geometry_mutation_invalidates_even_with_same_page_binding() {
        let tile = FboTile::new(
            Tile {
                rect: [0., 0., 8., 8.],
                uv: [0., 0., 0.25, 0.25],
                layer: 0.,
                square: [0., 0., 0.],
                mode: 0,
            },
            1.,
            ParentDepth::default(),
            0.,
        );
        let mut opened = tile;
        opened.tile.uv = [0.25, 0., 0.5, 0.25];
        let runs = vec![(0..1, None)];
        assert!(!geometry_changed(&[tile], &[tile], &runs, &runs));
        assert!(geometry_changed(&[tile], &[opened], &runs, &runs));
        let mut faded = tile;
        faded.alpha = 0.6;
        assert!(geometry_changed(&[tile], &[faded], &runs, &runs));
        assert!(geometry_changed(&[tile], &[tile], &runs, &[]));
    }
    fn input(
        x: i32,
        y: i32,
        z: i32,
        layer: StaticRenderLayer,
        marker: f32,
        joins: Vec<usize>,
    ) -> FboInput {
        FboInput {
            tile: Tile {
                rect: [marker, 0., 8., 8.],
                uv: [0., 0., 0.25, 0.25],
                layer: 0.,
                square: [x as f32, y as f32, z as f32],
                mode: 0,
            },
            info: StaticRenderInfo {
                layer,
                alpha: 1.,
                depth_flags: 0,
                parent_depth: None,
                parent_depth_first: false,
                depth_z_offset: 0.,
                seams: 0,
                roof_joins: joins,
                object: 0,
                sprite_index: 0,
                light: Default::default(),
                wind: 0,
            },
            page: None,
            parent: None,
            seams: Vec::new(),
            cut: None,
            col: [0xFFFF_FFFF; 4],
            halves: None,
            tree: TreeRole::Plain,
            frame: [0., 0., 1., 1.],
        }
    }
    #[test]
    fn partial_instance_writes_reconstruct_full_geometry() {
        let make = |x| {
            FboTile::new(
                Tile {
                    rect: [x, 0., 8., 8.],
                    uv: [0., 0., 0.25, 0.25],
                    layer: 0.,
                    square: [0., 0., 0.],
                    mode: 0,
                },
                1.,
                ParentDepth::default(),
                0.,
            )
        };
        let old = [make(0.), make(1.), make(2.), make(3.)];
        for (new, expected) in [
            (vec![old[0], make(9.), old[2], old[3]], 1..2),
            (vec![old[0], old[2], old[3]], 1..3),
            (vec![old[0], old[1]], 2..2),
            (old.to_vec(), 4..4),
            (vec![old[0], old[1], old[2], old[3], make(4.)], 4..5),
        ] {
            let range = changed_tile_range(&old, &new);
            assert_eq!(range, expected);
            let mut gpu = old.to_vec();
            gpu.resize(new.len(), make(-1.));
            gpu[range.clone()].copy_from_slice(&new[range]);
            assert_eq!(
                bytemuck::cast_slice::<_, u8>(&gpu),
                bytemuck::cast_slice::<_, u8>(&new)
            );
        }
    }
    fn same_batch<K: Ord + std::fmt::Debug>(a: &SourceBatch<K>, b: &SourceBatch<K>) {
        assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
        for (key, old) in a {
            let new = &b[key];
            let old_tiles = old.iter().map(|s| s.tile).collect::<Vec<_>>();
            let new_tiles = new.iter().map(|s| s.tile).collect::<Vec<_>>();
            assert!(
                !geometry_changed(&old_tiles, &new_tiles, &page_runs(old), &page_runs(new)),
                "{key:?}"
            );
        }
    }
    #[test]
    fn incremental_geometry_matches_full_with_roof_dependencies_and_removals() {
        use StaticRenderLayer::*;
        let (mut groups, mut dynamic) = source_batches(
            vec![
                input(0, 0, 0, Floor, 1., vec![]),
                input(0, 0, 0, WorldItem, 2., vec![]),
                input(0, 0, 2, MinusFloor, 3., vec![]),
                input(0, 0, 2, Translucent, 4., vec![]),
                input(8, 0, 0, MinusFloor, 5., vec![]),
                input(8, 0, 0, Translucent, 6., vec![]),
                input(16, 0, 0, MinusFloor, 7., vec![]),
                input(16, 0, 0, WorldItem, 8., vec![]),
            ]
            .into_iter(),
            (&[], [None; 2]),
            None,
        );
        let (expected_groups, expected_dynamic) = source_batches(
            vec![
                input(0, 0, 0, MinusFloor, 9., vec![4]),
                input(0, 0, 0, Floor, 10., vec![]),
                input(0, 0, 0, MinusFloor, 11., vec![]),
                input(0, 0, 0, TranslucentSE, 12., vec![]),
                input(8, 0, 0, MinusFloor, 5., vec![]),
                input(8, 0, 0, Translucent, 6., vec![]),
            ]
            .into_iter(),
            (&[], [None; 2]),
            None,
        );
        let dirty = HashSet::from([(0, 0), (2, 0)]);
        // Compact source contains only selected owners and one clean roof dependency.
        let (updates, updates_dynamic) = source_batches(
            vec![
                input(0, 0, 0, MinusFloor, 9., vec![4]),
                input(0, 0, 0, Floor, 10., vec![]),
                input(0, 0, 0, MinusFloor, 11., vec![]),
                input(0, 0, 0, TranslucentSE, 12., vec![]),
                input(8, 0, 0, MinusFloor, 5., vec![]),
            ]
            .into_iter(),
            (&[], [None; 2]),
            Some(&dirty),
        );
        assert_eq!(updates.keys().copied().collect::<Vec<_>>(), vec![(0, 0, 0)]);
        assert_eq!(
            updates[&(0, 0, 0)]
                .iter()
                .map(|s| s.tile.tile.rect[0])
                .collect::<Vec<_>>(),
            vec![10., 5., 9., 11.]
        );
        let joined = updates[&(0, 0, 0)][1].tile;
        assert_eq!(joined.draw_square, [0, 0, 0]);
        assert_eq!(joined.tile.square, [8., 0., 0.]);
        assert!(joined.is_extra());
        remove_stale(&mut groups, &updates, Some(&dirty), |(x, y, _)| (x, y));
        remove_stale(&mut dynamic, &updates_dynamic, Some(&dirty), dynamic_chunk);
        groups.extend(updates);
        dynamic.extend(updates_dynamic);
        same_batch(&groups, &expected_groups);
        same_batch(&dynamic, &expected_dynamic);
    }
    #[test]
    fn roof_dependency_parent_generation_changes_anchor_geometry() {
        use StaticRenderLayer::MinusFloor;
        let dirty = HashSet::from([(0, 0)]);
        let make = |generation| {
            let mut dependency = input(8, 0, 0, MinusFloor, 5., vec![]);
            dependency.parent = Some(ParentDepth {
                generation,
                ..Default::default()
            });
            source_batches(
                vec![input(0, 0, 0, MinusFloor, 9., vec![1]), dependency].into_iter(),
                (&[], [None; 2]),
                Some(&dirty),
            )
            .0
        };
        let old = make(1);
        let new = make(2);
        let a = &old[&(0, 0, 0)];
        let b = &new[&(0, 0, 0)];
        let old_tiles = a.iter().map(|s| s.tile).collect::<Vec<_>>();
        let new_tiles = b.iter().map(|s| s.tile).collect::<Vec<_>>();
        assert!(geometry_changed(
            &old_tiles,
            &new_tiles,
            &page_runs(a),
            &page_runs(b)
        ));
    }
    #[test]
    fn mip_bytes_include_full_color_chain_but_not_depth_mips() {
        assert_eq!(mip_count((1024, 1024)), 11);
        assert_eq!(mip_count((2048, 2048)), 1);
        assert_eq!(bytes_for((2048, 2048)), 24 * 1024 * 1024);
        assert_eq!(bytes_for((1024, 1024)), 7_689_556);
    }
}
