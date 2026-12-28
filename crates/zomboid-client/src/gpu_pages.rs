//! Original shared texture-pack page residency, with matching R8 regions.
//! Individual one-layer D2Array views support arbitrary source dimensions
//! without requiring bindless GPU features.
use crate::{
    texture_upload::{upload_rects, TextureRect},
    tile_depth::{DepthAtlas, DepthPreset, SharedDepthAtlas},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
        Arc,
    },
};
use zomboid_content::atlas::{PackPageCatalog, PackSprite, PageId, SourcePage};

pub const DEFAULT_GPU_PAGE_BUDGET: usize = 1536 * 1024 * 1024;
/// Pages decoded ahead of their upload, about 21 MB each with their mipmaps; one is uploaded per frame.
const IN_FLIGHT: usize = 4;
/// The same while the first scene loads: nothing is drawn with these pages yet, and every core may decode.
const IN_FLIGHT_LOADING: usize = 12;
/// Threads that decode source pages (`IN_FLIGHT` of them at work in play); the depth maps they share are behind one lock.
const DECODERS: usize = 8;
const UPLOADS_PER_POLL: usize = 1;
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PageHandle {
    pub id: PageId,
    pub generation: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageDepthRequest {
    pub name: Arc<str>,
    pub preset: DepthPreset,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRequest {
    pub page: PageId,
    pub depth: Vec<PageDepthRequest>,
}

/// Views belong to a single residency generation. Renderer must release
/// cached binds to unpinned pages to permit actual GPU reclamation.
pub struct PageViews {
    pub color: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
    _color_texture: wgpu::Texture,
    depth_texture: wgpu::Texture,
    known: HashMap<Arc<str>, KnownDepth>,
    assigned: HashMap<Arc<str>, Arc<[u8]>>,
}
#[derive(Clone, Copy)]
struct KnownDepth {
    preset: DepthPreset,
    has: bool,
    named: bool,
}
impl KnownDepth {
    fn matches(self, preset: DepthPreset) -> bool {
        self.named || self.preset == preset
    }
}
impl PageViews {
    pub fn assigned_depth(&self, name: &str) -> Option<&[u8]> {
        self.assigned.get(name).map(|p| p.as_ref())
    }
    pub fn has_assigned_depth(&self, name: &str) -> bool {
        self.assigned.contains_key(name)
    }
    pub fn has_depth(&self, name: &str, preset: DepthPreset) -> bool {
        self.known
            .get(name)
            .is_some_and(|d| d.matches(preset) && d.has)
    }
    pub fn depth_prepared(&self, name: &str, preset: DepthPreset) -> bool {
        self.known.get(name).is_some_and(|d| d.matches(preset))
    }
    fn compatible(&self, r: &PageRequest) -> bool {
        r.depth.iter().all(|d| {
            self.known
                .get(&d.name)
                .is_none_or(|old| old.matches(d.preset))
        })
    }
}
struct Resident {
    views: PageViews,
    bytes: usize,
    touched: u64,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct PageResidencyStats {
    pub budget_bytes: usize,
    pub resident_bytes: usize,
    pub resident_pages: usize,
    pub pinned_pages: usize,
    pub evictions: u64,
    pub color_uploads: u64,
    pub depth_uploads: u64,
    pub uploaded_bytes: u64,
}
struct Job {
    epoch: u64,
    page: PageId,
    existing: Option<PageHandle>,
    color_source: Option<PageHandle>,
    depth: Vec<PageDepthRequest>,
}
struct DepthRect {
    request: PageDepthRequest,
    rect: [u32; 4],
    pixels: Option<Vec<u8>>,
    named: bool,
    assigned: Option<Arc<[u8]>>,
}
struct Prepared {
    color: Option<Vec<SourcePage>>,
    depth: Vec<DepthRect>,
}
struct Done {
    epoch: u64,
    page: PageId,
    existing: Option<PageHandle>,
    color_source: Option<PageHandle>,
    result: Result<Prepared, String>,
}

fn decode_job(
    catalog: &PackPageCatalog,
    depth: &SharedDepthAtlas,
    job: &Job,
) -> Result<Prepared, String> {
    let _t = zomboid_engine::perf::span("texture page decode");
    let info = catalog.page(&job.page).ok_or("unknown source page")?;
    let color = if job.existing.is_none() && job.color_source.is_none() {
        Some(original_color_mips(pad_source(catalog.decode(&job.page)?)?))
    } else {
        None
    };
    for r in &job.depth {
        depth.read_ahead(&r.name, r.preset)?;
    }
    let mut depth = depth.lock()?;
    let mut rectangles = Vec::with_capacity(job.depth.len());
    for r in &job.depth {
        let s = catalog
            .resolve(&r.name)
            .ok_or_else(|| format!("unknown depth sprite {}", r.name))?;
        if s.page != job.page {
            return Err("depth request on wrong source page".into());
        }
        s.uv(info.width, info.height)?;
        let sprite = s.sprite();
        let (pixels, named) = match depth.pixels(&r.name, &sprite)? {
            Some(p) => (Some(p), true),
            None => (depth.preset_pixels(&sprite, r.preset)?, false),
        };
        let rect = [sprite.ax, sprite.ay, sprite.w as u32, sprite.h as u32];
        if pixels
            .as_ref()
            .is_some_and(|p| p.len() != rect[2] as usize * rect[3] as usize)
        {
            return Err(format!("bad depth crop {}", r.name));
        }
        let assigned = if named {
            depth.assigned_tile(&r.name)?
        } else {
            None
        };
        rectangles.push(DepthRect {
            request: r.clone(),
            rect,
            pixels,
            named,
            assigned,
        });
    }
    Ok(Prepared {
        color,
        depth: rectangles,
    })
}

/// A source rectangle admits one R8 map. Caller selects the same
/// first-occurrence fallback rule used by the direct renderer.
fn normalize(
    catalog: &PackPageCatalog,
    requests: &[PageRequest],
) -> Result<Vec<PageRequest>, String> {
    let mut map: BTreeMap<PageId, BTreeMap<Arc<str>, DepthPreset>> = BTreeMap::new();
    for request in requests {
        let info = catalog
            .page(&request.page)
            .ok_or("unknown source page request")?;
        let depths = map.entry(request.page.clone()).or_default();
        for d in &request.depth {
            let s = catalog
                .resolve(&d.name)
                .ok_or_else(|| format!("unknown source sprite {}", d.name))?;
            if s.page != request.page {
                return Err(format!("sprite {} requested on wrong page", d.name));
            }
            s.uv(info.width, info.height)?;
            if let Some(old) = depths.insert(d.name.clone(), d.preset) {
                if old != d.preset {
                    return Err(format!("conflicting depth presets for {}", d.name));
                }
            }
        }
    }
    Ok(map
        .into_iter()
        .map(|(page, depth)| PageRequest {
            page,
            depth: depth
                .into_iter()
                .map(|(name, preset)| PageDepthRequest { name, preset })
                .collect(),
        })
        .collect())
}
fn mip_count(width: u32, height: u32) -> u32 {
    u32::BITS - width.max(height).leading_zeros()
}

fn hardware_extent(width: u32, height: u32) -> Result<(u32, u32), String> {
    // ImageData(InputStream): smallestEncompassingPowerOfTwo for each axis.
    Ok((
        width
            .checked_next_power_of_two()
            .ok_or("source page width overflow")?,
        height
            .checked_next_power_of_two()
            .ok_or("source page height overflow")?,
    ))
}

fn pad_source(mut source: SourcePage) -> Result<SourcePage, String> {
    let (width, height) = hardware_extent(source.width, source.height)?;
    if (width, height) == (source.width, source.height) {
        return Ok(source);
    }
    let bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or("source page padding overflow")?;
    let old_stride = source.width as usize * 4;
    let new_stride = width as usize * 4;
    // Expand in place, moving rows backwards so unread source rows cannot
    // be overwritten. Avoid a second full-size padded page allocation.
    source.rgba.resize(bytes, 0);
    for y in (0..source.height as usize).rev() {
        source
            .rgba
            .copy_within(y * old_stride..(y + 1) * old_stride, y * new_stride);
        source.rgba[y * new_stride + old_stride..(y + 1) * new_stride].fill(0);
    }
    source.width = width;
    source.height = height;
    Ok(source)
}

// ImageData.generateMipMaps: first two sublevels discard transparent
// samples, later levels average every in-bounds sample. All levels are
// generated from straight bytes before the per-level alpha conversion.
fn original_color_mips(base: SourcePage) -> Vec<SourcePage> {
    let mut levels = vec![base];
    while levels.last().is_some_and(|p| p.width > 1 || p.height > 1) {
        let p = levels.last().unwrap();
        let (width, height) = ((p.width / 2).max(1), (p.height / 2).max(1));
        let discard = levels.len() <= 2;
        let mut rgba = vec![0; width as usize * height as usize * 4];
        if p.width >= 2 && p.height >= 2 {
            let stride = p.width as usize * 4;
            for (rows, dst) in p
                .rgba
                .chunks_exact(stride * 2)
                .zip(rgba.chunks_exact_mut(width as usize * 4))
            {
                let (top, bottom) = rows.split_at(stride);
                for ((a, b), out) in top
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .zip(bottom.as_chunks::<8>().0.iter())
                    .zip(dst.as_chunks_mut::<4>().0.iter_mut())
                {
                    let samples = [&a[..4], &a[4..], &b[..4], &b[4..]];
                    if discard {
                        let mut count = 0u32;
                        let mut sum = [0u32; 4];
                        for s in samples {
                            if s[3] == 0 {
                                continue;
                            }
                            count += 1;
                            for c in 0..4 {
                                sum[c] += u32::from(s[c]);
                            }
                        }
                        #[allow(clippy::manual_checked_ops)]
                        // count is checked once for all four channels
                        if count > 0 {
                            for c in 0..4 {
                                out[c] = (sum[c] / count) as u8;
                            }
                        }
                    } else {
                        for c in 0..4 {
                            out[c] = ((u32::from(a[c])
                                + u32::from(a[c + 4])
                                + u32::from(b[c])
                                + u32::from(b[c + 4]))
                                / 4) as u8;
                        }
                    }
                }
            }
        } else {
            for y in 0..height {
                for x in 0..width {
                    let mut sum = [0u32; 4];
                    let mut count = 0;
                    for sy in 2 * y..(2 * y + 2).min(p.height) {
                        for sx in 2 * x..(2 * x + 2).min(p.width) {
                            let at = (sy as usize * p.width as usize + sx as usize) * 4;
                            let sample = &p.rgba[at..at + 4];
                            if discard && sample[3] == 0 {
                                continue;
                            }
                            count += 1;
                            for c in 0..4 {
                                sum[c] += u32::from(sample[c]);
                            }
                        }
                    }
                    #[allow(clippy::manual_checked_ops)]
                    // count is checked once for all four channels
                    if count > 0 {
                        let at = (y as usize * width as usize + x as usize) * 4;
                        for c in 0..4 {
                            rgba[at + c] = (sum[c] / count) as u8;
                        }
                    }
                }
            }
        }
        levels.push(SourcePage {
            width,
            height,
            rgba,
        });
    }
    for p in &mut levels {
        for px in p.rgba.as_chunks_mut::<4>().0.iter_mut() {
            let a = u16::from(px[3]);
            if a == 255 {
                continue;
            }
            if a == 0 {
                px[..3].fill(0);
                continue;
            }
            for c in &mut px[..3] {
                *c = (u16::from(*c) * a / 255) as u8;
            }
        }
    }
    levels
}

fn page_bytes(width: u32, height: u32) -> Result<usize, String> {
    let (width, height) = hardware_extent(width, height)?;
    let size = |w: u32, h: u32| {
        (w as usize)
            .checked_mul(h as usize)
            .ok_or("GPU page byte size overflow")
    };
    let mut bytes = size(width, height)?; // aligned R8 base level
    for level in 0..mip_count(width, height) {
        let color = size((width >> level).max(1), (height >> level).max(1))?
            .checked_mul(4)
            .ok_or("GPU page byte size overflow")?;
        bytes = bytes
            .checked_add(color)
            .ok_or("GPU page byte size overflow")?;
    }
    Ok(bytes)
}

/// Pure LRU eviction planner. Only inactive generations can be removed. The budget is what the unused pages may fill: the
/// scene's own pages are drawn whatever their size (Rosewood's centre with 19x19 chunks has 1.8 GB), as the original loads
/// every page it draws.
/// shortcut: a card without room for the scene's own pages fails in wgpu; draw a smaller map there when one is seen.
fn eviction_plan<K: Clone + Eq + std::hash::Hash>(
    records: impl IntoIterator<Item = (K, usize, u64)>,
    pinned: &HashSet<K>,
    resident: usize,
    incoming: usize,
    budget: usize,
) -> Result<Vec<K>, String> {
    let target = budget.saturating_sub(incoming);
    let mut total = resident;
    let mut candidates = records
        .into_iter()
        .filter(|(k, _, _)| !pinned.contains(k))
        .collect::<Vec<_>>();
    candidates.sort_unstable_by_key(|(_, _, age)| *age);
    let mut out = Vec::new();
    for (key, bytes, _) in candidates {
        if total <= target {
            break;
        }
        total = total
            .checked_sub(bytes)
            .ok_or("invalid GPU residency byte accounting")?;
        out.push(key);
    }
    Ok(out)
}
struct Stage {
    epoch: u64,
    input: Vec<PageRequest>,
    requests: Vec<PageRequest>,
    handles: HashMap<PageId, PageHandle>,
    jobs: VecDeque<Job>,
    remaining: usize,
}

/// One decode worker, bounded job/result queues and transactional
/// publication. Old active pages remain pinned until commit; an R8
/// addition never moves existing source UVs.
pub struct GpuPages {
    catalog: Arc<PackPageCatalog>,
    send: SyncSender<Job>,
    receive: Receiver<Done>,
    inflight: HashSet<(u64, PageId)>,
    residents: HashMap<PageHandle, Resident>,
    active: HashMap<PageId, PageHandle>,
    stage: Option<Stage>,
    epoch: u64,
    clock: u64,
    stats: PageResidencyStats,
    depth_cache: Arc<std::sync::Mutex<[crate::byte_cache::CacheStats; 3]>>,
}
impl GpuPages {
    #[cfg(test)]
    pub fn new(root: &Path, budget: usize) -> Result<Self, String> {
        Self::new_with_cache(root, budget, None)
    }
    pub fn new_with_cache(
        root: &Path,
        budget: usize,
        shared: Option<zomboid_content::atlas::SharedDecodedPages>,
    ) -> Result<Self, String> {
        let of_mods = zomboid_engine::zombie::modding::loaded_mods::of(root).pack_files();
        let catalog = Arc::new(PackPageCatalog::open_with_cache(root, &of_mods, shared)?);
        let depth = DepthAtlas::new(root)?;
        let depth_cache = Arc::new(std::sync::Mutex::new(depth.cache_stats()));
        let depth = Arc::new(SharedDepthAtlas::new(depth));
        let (send, jobs) = mpsc::sync_channel::<Job>(IN_FLIGHT_LOADING);
        let (results, receive) = mpsc::sync_channel::<Done>(IN_FLIGHT_LOADING);
        let jobs = Arc::new(std::sync::Mutex::new(jobs));
        for _ in 0..DECODERS {
            let (catalog, depth, jobs) = (catalog.clone(), depth.clone(), jobs.clone());
            let (worker_stats, results) = (depth_cache.clone(), results.clone());
            std::thread::Builder::new()
                .name("source-page-decode".into())
                .spawn(move || loop {
                    let job = match jobs.lock() {
                        Ok(jobs) => jobs.recv(),
                        Err(_) => return,
                    };
                    let Ok(job) = job else { return };
                    let result = decode_job(&catalog, &depth, &job);
                    if let (Ok(mut stats), Ok(depth)) = (worker_stats.lock(), depth.lock()) {
                        *stats = depth.cache_stats();
                    }
                    if results
                        .send(Done {
                            epoch: job.epoch,
                            page: job.page,
                            existing: job.existing,
                            color_source: job.color_source,
                            result,
                        })
                        .is_err()
                    {
                        return;
                    }
                })
                .map_err(|e| format!("source page worker: {e}"))?;
        }
        Ok(Self {
            catalog,
            send,
            receive,
            inflight: HashSet::new(),
            residents: HashMap::new(),
            active: HashMap::new(),
            stage: None,
            epoch: 0,
            clock: 0,
            depth_cache,
            stats: PageResidencyStats {
                budget_bytes: budget,
                ..Default::default()
            },
        })
    }
    pub fn catalog(&self) -> &Arc<PackPageCatalog> {
        &self.catalog
    }
    pub fn sprite(&self, name: &str) -> Option<&PackSprite> {
        self.catalog.resolve(name)
    }
    pub fn handle(&self, id: &PageId) -> Option<PageHandle> {
        self.active.get(id).cloned()
    }
    /// A page request is staged and not committed.
    pub fn has_stage(&self) -> bool {
        self.stage.is_some()
    }
    pub fn active_handles(&self) -> impl Iterator<Item = &PageHandle> {
        self.active.values()
    }
    #[cfg(test)]
    fn staged_handle(&self, id: &PageId) -> Option<PageHandle> {
        self.stage.as_ref()?.handles.get(id).cloned()
    }
    pub fn views(&self, handle: &PageHandle) -> Option<&PageViews> {
        self.residents.get(handle).map(|r| &r.views)
    }
    pub fn is_pinned(&self, handle: &PageHandle) -> bool {
        self.active.get(&handle.id) == Some(handle)
            || self
                .stage
                .as_ref()
                .is_some_and(|s| s.handles.get(&handle.id) == Some(handle))
    }
    pub(crate) fn depth_cache_stats(&self) -> [crate::byte_cache::CacheStats; 3] {
        self.depth_cache.lock().map(|s| *s).unwrap_or_default()
    }
    pub(crate) fn assigned_cpu_bytes(&self) -> usize {
        // Multiple resident pages may refer to the same immutable R8 Arc.
        let mut seen = HashSet::new();
        self.residents
            .values()
            .flat_map(|r| r.views.assigned.values())
            .filter(|p| seen.insert(p.as_ptr()))
            .map(|p| p.len())
            .sum()
    }
    pub fn stats(&self) -> PageResidencyStats {
        let mut out = self.stats;
        out.resident_pages = self.residents.len();
        out.pinned_pages = self.pinned().len();
        out
    }
    fn pinned(&self) -> HashSet<PageHandle> {
        self.active
            .values()
            .chain(self.stage.iter().flat_map(|s| s.handles.values()))
            .cloned()
            .collect()
    }
    /// Stale decoder results are drained and discarded, never published.
    pub fn cancel_stage(&mut self) {
        self.stage = None;
    }

    fn begin(&mut self, input: &[PageRequest], device: &wgpu::Device) -> Result<(), String> {
        let requests = normalize(&self.catalog, input)?;
        let epoch = self
            .epoch
            .checked_add(1)
            .ok_or("GPU stage generation exhausted")?;
        let mut handles = HashMap::new();
        let mut jobs = VecDeque::new();
        let mut pinned = self.active.values().cloned().collect::<HashSet<_>>();
        let mut extra = 0usize;
        for r in &requests {
            let info = self.catalog.page(&r.page).ok_or("unknown page")?;
            let (width, height) = hardware_extent(info.width, info.height)?;
            if width > device.limits().max_texture_dimension_2d
                || height > device.limits().max_texture_dimension_2d
            {
                return Err("source texture page exceeds GPU dimension limit".into());
            }
            let compatible =
                |h: &PageHandle| self.residents.get(h).is_some_and(|p| p.views.compatible(r));
            let best = self
                .active
                .get(&r.page)
                .filter(|h| compatible(h))
                .cloned()
                .or_else(|| {
                    self.residents
                        .iter()
                        .filter(|(h, p)| h.id == r.page && p.views.compatible(r))
                        .max_by_key(|(_, p)| p.touched)
                        .map(|(h, _)| h.clone())
                });
            let known = best.as_ref().and_then(|h| self.views(h));
            let depth = r
                .depth
                .iter()
                .filter(|d| known.is_none_or(|v| !v.depth_prepared(&d.name, d.preset)))
                .cloned()
                .collect::<Vec<_>>();
            if best.is_none() || !depth.is_empty() {
                // A conflicting fallback can need a new R8 generation, but
                // never a second color allocation while the page is active.
                let color_source = if best.is_none() {
                    self.active.get(&r.page).cloned()
                } else {
                    None
                };
                jobs.push_back(Job {
                    epoch,
                    page: r.page.clone(),
                    existing: best.clone(),
                    color_source,
                    depth,
                });
            }
            if let Some(h) = best {
                pinned.insert(h.clone());
                handles.insert(r.page.clone(), h);
            } else {
                extra = extra
                    .checked_add(page_bytes(info.width, info.height)?)
                    .ok_or("GPU page budget overflow")?;
            }
        }
        let pinned_bytes = pinned.iter().try_fold(0usize, |sum, h| {
            sum.checked_add(self.residents.get(h).ok_or("stale pinned page")?.bytes)
                .ok_or("GPU page budget overflow")
        })?;
        if pinned_bytes
            .checked_add(extra)
            .is_none_or(|n| n > self.stats.budget_bytes)
        {
            log::info!(
                "the scene's source pages ({} + {} bytes) pass the {} MiB kept for them",
                pinned_bytes,
                extra,
                self.stats.budget_bytes / (1024 * 1024)
            );
        }
        self.epoch = epoch;
        self.stage = Some(Stage {
            epoch,
            input: input.to_vec(),
            requests,
            handles,
            remaining: jobs.len(),
            jobs,
        });
        Ok(())
    }
    fn make_room(&mut self, incoming: usize) -> Result<(), String> {
        let pinned = self.pinned();
        let evict = eviction_plan(
            self.residents
                .iter()
                .map(|(h, r)| (h.clone(), r.bytes, r.touched)),
            &pinned,
            self.stats.resident_bytes,
            incoming,
            self.stats.budget_bytes,
        )?;
        for h in evict {
            let r = self.residents.remove(&h).expect("eviction candidate");
            // In-flight submitted work retains its storage until complete.
            // Explicit destruction prevents an accidentally retained stale
            // bind from extending residency indefinitely.
            if !self
                .residents
                .values()
                .any(|other| other.views._color_texture == r.views._color_texture)
            {
                r.views._color_texture.destroy();
            }
            r.views.depth_texture.destroy();
            self.stats.resident_bytes -= r.bytes;
            self.stats.evictions += 1;
        }
        Ok(())
    }
    /// Nonblocking gate, at most one page or depth patch batch per call.
    /// The complete prospective request set must be supplied.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        requests: &[PageRequest],
    ) -> Result<bool, String> {
        if self
            .stage
            .as_ref()
            .is_none_or(|s| s.input.as_slice() != requests)
        {
            self.begin(requests, device)?;
        }
        self.prepare_pending(device, queue)
    }

    /// The pages of the staged request not on the GPU yet.
    pub fn remaining(&self) -> usize {
        self.stage.as_ref().map_or(0, |s| s.remaining)
    }

    /// Continue an already staged request without re-normalizing names.
    pub fn prepare_pending(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<bool, String> {
        if self.stage.is_none() {
            return Err("no staged GPU page request".into());
        }
        for _ in 0..UPLOADS_PER_POLL {
            match self.receive.try_recv() {
                Ok(done) => {
                    self.inflight.remove(&(done.epoch, done.page.clone()));
                    if self.stage.as_ref().is_some_and(|s| s.epoch == done.epoch) {
                        if let Err(e) = self.upload(device, queue, done) {
                            self.cancel_stage();
                            return Err(e);
                        }
                        self.stage.as_mut().expect("stage").remaining -= 1;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Err("source page worker stopped".into()),
            }
        }
        let stage = self.stage.as_mut().expect("stage");
        let limit = if self.active.is_empty() {
            IN_FLIGHT_LOADING
        } else {
            IN_FLIGHT
        };
        while self.inflight.len() < limit {
            let Some(job) = stage.jobs.pop_front() else {
                break;
            };
            let key = (job.epoch, job.page.clone());
            match self.send.try_send(job) {
                Ok(()) => {
                    self.inflight.insert(key);
                }
                Err(TrySendError::Full(job)) => {
                    stage.jobs.push_front(job);
                    break;
                }
                Err(TrySendError::Disconnected(_)) => {
                    return Err("source page worker stopped".into())
                }
            }
        }
        Ok(stage.remaining == 0)
    }
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        done: Done,
    ) -> Result<(), String> {
        let prepared = done.result?;
        let handle = if let Some(h) = done.existing {
            if prepared.color.is_some() {
                return Err("unexpected color replacement".into());
            }
            if self.stage.as_ref().and_then(|s| s.handles.get(&done.page)) != Some(&h) {
                return Err("stale staged page generation".into());
            }
            h
        } else {
            let info = self
                .catalog
                .page(&done.page)
                .ok_or("unknown prepared source page")?;
            let (width, height) = hardware_extent(info.width, info.height)?;
            let bytes = page_bytes(width, height)?;
            self.make_room(bytes)?;
            let generation = NEXT_GENERATION
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .map_err(|_| "GPU page generation exhausted")?;
            let handle = PageHandle {
                id: done.page.clone(),
                generation,
            };
            let extent = wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let create = |label, format, mip_level_count| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: extent,
                    mip_level_count,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                })
            };
            let color = if let Some(source) = done.color_source {
                if source.id != done.page || prepared.color.is_some() {
                    return Err("invalid shared source color".into());
                }
                self.residents
                    .get(&source)
                    .ok_or("stale shared source color")?
                    .views
                    ._color_texture
                    .clone()
            } else {
                let source = prepared.color.ok_or("missing decoded source page")?;
                if source
                    .first()
                    .is_none_or(|p| (p.width, p.height) != (width, height))
                    || source.len() != mip_count(width, height) as usize
                {
                    return Err("source page dimensions changed".into());
                }
                let color = create(
                    "original pack color page",
                    wgpu::TextureFormat::Rgba8Unorm,
                    source.len() as u32,
                );
                for (level, p) in source.iter().enumerate() {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &color,
                            mip_level: level as u32,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &p.rgba,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(p.width * 4),
                            rows_per_image: Some(p.height),
                        },
                        wgpu::Extent3d {
                            width: p.width,
                            height: p.height,
                            depth_or_array_layers: 1,
                        },
                    );
                    self.stats.uploaded_bytes += p.rgba.len() as u64;
                }
                self.stats.color_uploads += 1;
                color
            };
            let depth = create(
                "source-aligned R8 depth page",
                wgpu::TextureFormat::R8Unorm,
                1,
            );
            let view = |t: &wgpu::Texture| {
                t.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2Array),
                    ..Default::default()
                })
            };
            let views = PageViews {
                color: view(&color),
                depth: view(&depth),
                width,
                height,
                _color_texture: color,
                depth_texture: depth,
                known: HashMap::new(),
                assigned: HashMap::new(),
            };
            // Conservatively charge the full RGBA+R8 footprint per
            // generation, even when two generations share the color.
            self.stats.resident_bytes += bytes;
            self.residents.insert(
                handle.clone(),
                Resident {
                    views,
                    bytes,
                    touched: self.clock,
                },
            );
            self.stage
                .as_mut()
                .expect("stage")
                .handles
                .insert(done.page, handle.clone());
            handle
        };
        let resident = self
            .residents
            .get_mut(&handle)
            .ok_or("stale prepared page generation")?;
        // Existing regions are immutable. A changed fallback kind needs a
        // different generation, which leaves active bindings untouched.
        upload_rects(
            device,
            queue,
            &resident.views.depth_texture,
            1,
            prepared.depth.iter().filter_map(|d| {
                d.pixels.as_ref().map(|p| TextureRect {
                    layer: 0,
                    x: d.rect[0],
                    y: d.rect[1],
                    width: d.rect[2],
                    height: d.rect[3],
                    bytes: p,
                })
            }),
        )?;
        for d in prepared.depth {
            if let Some(p) = &d.pixels {
                self.stats.depth_uploads += 1;
                self.stats.uploaded_bytes += p.len() as u64;
            }
            if let Some(p) = d.assigned {
                resident.views.assigned.insert(d.request.name.clone(), p);
            }
            resident.views.known.insert(
                d.request.name,
                KnownDepth {
                    preset: d.request.preset,
                    has: d.pixels.is_some(),
                    named: d.named,
                },
            );
        }
        self.clock += 1;
        resident.touched = self.clock;
        Ok(())
    }
    /// Publish only the exact fully prepared request set. Superseded
    /// handles become eviction candidates, never change identity.
    #[cfg(test)]
    fn commit(&mut self, requests: &[PageRequest]) -> Result<(), String> {
        let stage = self.stage.as_ref().ok_or("no staged GPU pages")?;
        if stage.input.as_slice() != requests
            && stage.requests != normalize(&self.catalog, requests)?
        {
            return Err("GPU page commit does not match prepared request".into());
        }
        self.commit_stage()
    }
    /// The staged pages become the active ones.
    pub fn commit_stage(&mut self) -> Result<(), String> {
        let stage = self.stage.as_ref().ok_or("no staged GPU pages")?;
        if stage.remaining != 0 {
            return Err("unprepared GPU pages".into());
        }
        for r in &stage.requests {
            let h = stage.handles.get(&r.page).ok_or("unprepared GPU page")?;
            let v = self.views(h).ok_or("stale staged GPU page")?;
            if r.depth.iter().any(|d| !v.depth_prepared(&d.name, d.preset)) {
                return Err("unprepared GPU page depth".into());
            }
        }
        self.active = self.stage.take().expect("stage").handles;
        for h in self.active.values() {
            self.clock += 1;
            self.residents.get_mut(h).expect("active page").touched = self.clock;
        }
        Ok(())
    }
    /// Initial/offline path only; PNG work runs on worker.
    pub fn wait(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        requests: &[PageRequest],
    ) -> Result<(), String> {
        while !self.prepare(device, queue, requests)? {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optimized_mipmaps_match_scalar_reference() {
        for (width, height) in [(1, 1), (1, 9), (9, 1), (3, 5), (8, 4), (32, 16), (17, 21)] {
            let rgba = (0..width * height * 4)
                .map(|i| if i % 7 == 0 { 0 } else { (i * 73 % 256) as u8 })
                .collect::<Vec<_>>();
            let actual = original_color_mips(SourcePage {
                width,
                height,
                rgba: rgba.clone(),
            });
            let mut expected = vec![SourcePage {
                width,
                height,
                rgba,
            }];
            while expected.last().is_some_and(|p| p.width > 1 || p.height > 1) {
                let p = expected.last().unwrap();
                let (w, h) = ((p.width / 2).max(1), (p.height / 2).max(1));
                let mut rgba = vec![0; (w * h * 4) as usize];
                for y in 0..h {
                    for x in 0..w {
                        let mut sum = [0u32; 4];
                        let mut count = 0;
                        for sy in 2 * y..(2 * y + 2).min(p.height) {
                            for sx in 2 * x..(2 * x + 2).min(p.width) {
                                let i = ((sy * p.width + sx) * 4) as usize;
                                if expected.len() <= 2 && p.rgba[i + 3] == 0 {
                                    continue;
                                }
                                count += 1;
                                for c in 0..4 {
                                    sum[c] += u32::from(p.rgba[i + c]);
                                }
                            }
                        }
                        #[allow(clippy::manual_checked_ops)]
                        // count is checked once for all four channels
                        if count > 0 {
                            for c in 0..4 {
                                rgba[((y * w + x) * 4) as usize + c] = (sum[c] / count) as u8;
                            }
                        }
                    }
                }
                expected.push(SourcePage {
                    width: w,
                    height: h,
                    rgba,
                });
            }
            for p in &mut expected {
                for px in p.rgba.as_chunks_mut::<4>().0.iter_mut() {
                    let alpha = u16::from(px[3]);
                    for c in &mut px[..3] {
                        *c = (u16::from(*c) * alpha / 255) as u8;
                    }
                }
            }
            assert_eq!(actual.len(), expected.len());
            for (a, b) in actual.iter().zip(expected) {
                assert_eq!((a.width, a.height), (b.width, b.height));
                assert_eq!(a.rgba, b.rgba);
            }
        }
    }

    #[test]
    fn eviction_preserves_pinned_generations_and_byte_budget() {
        let pinned = HashSet::from([2]);
        let records = [(1, 20, 1), (2, 40, 0), (3, 30, 2)];
        assert_eq!(
            eviction_plan(records, &pinned, 90, 40, 100).unwrap(),
            vec![1, 3]
        );
        // a scene larger than the budget: every unused page goes, the pinned one stays
        for incoming in [70, 140] {
            assert_eq!(
                eviction_plan(records, &pinned, 90, incoming, 100).unwrap(),
                vec![1, 3]
            );
        }
        assert_eq!(
            eviction_plan(records, &pinned, 90, 10, 100).unwrap(),
            Vec::<i32>::new()
        );
        assert_eq!(page_bytes(8, 4).unwrap(), 32 + 4 * (32 + 8 + 2 + 1));
    }

    #[test]
    fn original_color_mips_discard_alpha_then_average_before_premultiplication() {
        let mut rgba = vec![0; 8 * 4 * 4];
        rgba[0..4].copy_from_slice(&[101, 51, 255, 129]);
        rgba[4..8].copy_from_slice(&[200, 100, 0, 255]);
        rgba[8..12].copy_from_slice(&[255, 255, 255, 0]);
        let levels = original_color_mips(SourcePage {
            width: 8,
            height: 4,
            rgba,
        });
        assert_eq!(
            levels
                .iter()
                .map(|p| (p.width, p.height))
                .collect::<Vec<_>>(),
            [(8, 4), (4, 2), (2, 1), (1, 1)]
        );
        assert_eq!(&levels[0].rgba[..4], &[51, 25, 129, 129]);
        // (101+200)/2=150, alpha=(129+255)/2=192. Truncate both stages.
        assert_eq!(&levels[1].rgba[..4], &[112, 56, 95, 192]);
        assert_eq!(&levels[2].rgba[..4], &[112, 56, 95, 192]);
        // The third level includes the empty sibling, unlike the first two.
        assert_eq!(&levels[3].rgba[..4], &[28, 13, 23, 96]);
    }

    #[test]
    fn original_hardware_page_padding_preserves_source_coordinates() {
        let source = pad_source(SourcePage {
            width: 3,
            height: 2,
            rgba: vec![7; 3 * 2 * 4],
        })
        .unwrap();
        assert_eq!((source.width, source.height), (4, 2));
        assert_eq!(
            &source.rgba[..16],
            &[7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 0, 0, 0, 0]
        );
        assert_eq!(&source.rgba[16..32], &source.rgba[..16]);
        assert_eq!(page_bytes(3, 2).unwrap(), page_bytes(4, 2).unwrap());
    }

    fn png_bytes(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(rgba)
                .unwrap();
        }
        out
    }

    fn fixture() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let media = root.path().join("media");
        std::fs::create_dir_all(media.join("texturepacks")).unwrap();
        std::fs::create_dir_all(media.join("depthmaps")).unwrap();
        let mut pack = b"PZPK".to_vec();
        fn int(b: &mut Vec<u8>, n: u32) {
            b.extend_from_slice(&n.to_le_bytes());
        }
        fn string(b: &mut Vec<u8>, s: &str) {
            int(b, s.len() as u32);
            b.extend_from_slice(s.as_bytes());
        }
        int(&mut pack, 1);
        int(&mut pack, 3);
        for (page, names) in [
            ("a", vec!["test_0", "test_1"]),
            ("b", vec!["second"]),
            ("c", vec!["third"]),
        ] {
            string(&mut pack, page);
            int(&mut pack, names.len() as u32);
            int(&mut pack, 1);
            for (index, name) in names.iter().enumerate() {
                string(&mut pack, name);
                // Original trimmed source region is nonzero; offset 64
                // keeps depth test below the horizontal-plane clamp.
                for v in [1 + 4 * index as u32, 1, 2, 2, 0, 64, 128, 256] {
                    int(&mut pack, v);
                }
            }
            let mut rgba = vec![0; 8 * 4 * 4];
            for y in 1..3 {
                for x in 1..3 {
                    rgba[(y * 8 + x) * 4..(y * 8 + x) * 4 + 4].copy_from_slice(&[19, 31, 73, 129]);
                }
                for x in 5..7 {
                    rgba[(y * 8 + x) * 4..(y * 8 + x) * 4 + 4].copy_from_slice(&[99, 8, 20, 255]);
                }
            }
            let png = png_bytes(8, 4, &rgba);
            int(&mut pack, png.len() as u32);
            pack.extend_from_slice(&png);
        }
        std::fs::write(media.join("texturepacks/Fixture2x.pack"), pack).unwrap();
        // Both named maps share the sheet, but retain independent depth
        // values. A zero-alpha texel is invalid rather than depth zero.
        let mut depth = [0, 0, 200, 255].repeat(256 * 256);
        for y in 0..256 {
            for x in 128..256 {
                depth[(y * 256 + x) * 4 + 2] = 220;
            }
        }
        depth[(64 * 256) * 4 + 3] = 0;
        std::fs::write(
            media.join("depthmaps/DEPTH_test.png"),
            png_bytes(256, 256, &depth),
        )
        .unwrap();
        std::fs::write(
            media.join("depthmaps/DEPTH_whole_tile.png"),
            png_bytes(128, 256, &[0, 0, 170, 255].repeat(128 * 256)),
        )
        .unwrap();
        std::fs::write(
            media.join("depthmaps/DEPTH_preset_depthmaps_01.png"),
            png_bytes(128, 256, &[0, 0, 230, 255].repeat(128 * 256)),
        )
        .unwrap();
        root
    }

    fn request(catalog: &PackPageCatalog, name: &str, depth: Vec<PageDepthRequest>) -> PageRequest {
        PageRequest {
            page: catalog.resolve(name).unwrap().page.clone(),
            depth,
        }
    }

    #[test]
    fn original_page_identity_uv_and_depth_alignment() {
        let root = fixture();
        let catalog = PackPageCatalog::open(root.path()).unwrap();
        let a = catalog.resolve("test_0").unwrap();
        let b = catalog.resolve("test_1").unwrap();
        assert_eq!(a.page, b.page);
        assert_ne!(a.page, catalog.resolve("second").unwrap().page);
        assert_eq!(a.uv(8, 4).unwrap(), [0.125, 0.25, 0.375, 0.75]);
        assert_eq!(b.uv(8, 4).unwrap(), [0.625, 0.25, 0.875, 0.75]);
        assert_eq!(a.sprite().off_y, 64);
        let source = catalog.decode(&a.page).unwrap();
        assert_eq!((source.width, source.height), (8, 4));
        assert_eq!(&source.rgba[36..40], &[19, 31, 73, 129]);
        assert!(catalog.resolve("absent").is_none());
        let depths = vec![
            PageDepthRequest {
                name: "test_0".into(),
                preset: DepthPreset::WholeTile,
            },
            PageDepthRequest {
                name: "test_1".into(),
                preset: DepthPreset::WholeTile,
            },
        ];
        let r = request(&catalog, "test_0", depths.clone());
        let loader = SharedDepthAtlas::new(DepthAtlas::new(root.path()).unwrap());
        let result = decode_job(
            &catalog,
            &loader,
            &Job {
                epoch: 1,
                page: r.page.clone(),
                existing: None,
                color_source: None,
                depth: depths,
            },
        )
        .unwrap();
        assert_eq!(result.depth[0].rect, [1, 1, 2, 2]);
        assert_eq!(result.depth[1].rect, [5, 1, 2, 2]);
        assert_eq!(
            result.depth[0].pixels.as_deref(),
            Some(&[0, 200, 200, 200][..])
        );
        assert_eq!(result.depth[1].pixels.as_deref(), Some(&[220; 4][..]));
        let mut conflict = r.clone();
        conflict.depth[0].preset = DepthPreset::Floor;
        assert!(normalize(&catalog, &[r, conflict]).is_err());
    }

    fn read_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        t: &wgpu::Texture,
        bpp: u32,
    ) -> Vec<u8> {
        read_texture_mip(device, queue, t, bpp, 0)
    }
    fn read_texture_mip(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        t: &wgpu::Texture,
        bpp: u32,
        mip: u32,
    ) -> Vec<u8> {
        let mut extent = t.size();
        extent.width = (extent.width >> mip).max(1);
        extent.height = (extent.height >> mip).max(1);
        let row = extent.width * bpp;
        let stride = row.div_ceil(256) * 256;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("page test readback"),
            size: u64::from(stride) * u64::from(extent.height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: t,
                mip_level: mip,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(extent.height),
                },
            },
            extent,
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let mapped = slice.get_mapped_range().unwrap();
        let mut out = Vec::new();
        for y in 0..extent.height as usize {
            out.extend_from_slice(&mapped[y * stride as usize..y * stride as usize + row as usize]);
        }
        out
    }

    #[test]
    #[ignore = "requires a working headless wgpu adapter"]
    fn gpu_original_page_upload_and_generation_safe_eviction() {
        let root = fixture();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let mut pages = GpuPages::new(root.path(), 2 * page_bytes(8, 4).unwrap()).unwrap();
        let a = request(
            pages.catalog(),
            "test_0",
            vec![PageDepthRequest {
                name: "test_0".into(),
                preset: DepthPreset::WholeTile,
            }],
        );
        let b = request(pages.catalog(), "second", Vec::new());
        let c = request(pages.catalog(), "third", Vec::new());
        pages
            .wait(&device, &queue, std::slice::from_ref(&a))
            .unwrap();
        assert!(pages.handle(&a.page).is_none());
        let first = pages.staged_handle(&a.page).unwrap();
        assert!(pages.is_pinned(&first));
        pages.commit(std::slice::from_ref(&a)).unwrap();
        let v = pages.views(&first).unwrap();
        let pixels = read_texture(&device, &queue, &v._color_texture, 4);
        assert_eq!(
            pixels,
            original_color_mips(pages.catalog().decode(&a.page).unwrap())[0].rgba
        );
        assert_eq!(v._color_texture.mip_level_count(), 4);
        let expected = original_color_mips(pages.catalog().decode(&a.page).unwrap());
        for (level, p) in expected.iter().enumerate() {
            assert_eq!(
                read_texture_mip(&device, &queue, &v._color_texture, 4, level as u32),
                p.rgba
            );
        }
        assert_eq!(v.assigned_depth("test_0").unwrap().len(), 128 * 256);
        let depth = read_texture(&device, &queue, &v.depth_texture, 1);
        assert_eq!(
            (depth[9], depth[10], depth[17], depth[18]),
            (0, 200, 200, 200)
        );
        assert_eq!(depth[13], 0); // second region not yet prepared
        let mut extended = a.clone();
        extended.depth.push(PageDepthRequest {
            name: "test_1".into(),
            preset: DepthPreset::WholeTile,
        });
        pages.wait(&device, &queue, &[extended.clone()]).unwrap();
        assert_eq!(pages.staged_handle(&a.page), Some(first.clone()));
        pages.commit(&[extended]).unwrap();
        assert_eq!(pages.stats().color_uploads, 1);
        let depth = read_texture(
            &device,
            &queue,
            &pages.views(&first).unwrap().depth_texture,
            1,
        );
        assert_eq!(depth[13], 220);
        // Named original maps win over fallback presets and require no
        // new depth allocation when the fallback classification changes.
        let mut named_variant = a.clone();
        named_variant.depth[0].preset = DepthPreset::Floor;
        pages
            .wait(&device, &queue, &[named_variant.clone()])
            .unwrap();
        assert_eq!(pages.staged_handle(&a.page), Some(first.clone()));
        pages.commit(&[named_variant]).unwrap();
        assert_eq!(pages.stats().color_uploads, 1);
        pages
            .wait(&device, &queue, std::slice::from_ref(&b))
            .unwrap();
        assert!(pages.is_pinned(&first));
        pages.commit(std::slice::from_ref(&b)).unwrap();
        assert!(!pages.is_pinned(&first));
        pages
            .wait(&device, &queue, std::slice::from_ref(&c))
            .unwrap();
        assert!(pages.views(&first).is_none());
        assert!(pages.handle(&b.page).is_some());
        pages.commit(&[c]).unwrap();
        pages
            .wait(&device, &queue, std::slice::from_ref(&a))
            .unwrap();
        let reloaded = pages.staged_handle(&a.page).unwrap();
        assert_ne!(reloaded, first);
        assert_eq!(reloaded.id, first.id);
        assert!(pages.views(&first).is_none());
        pages.commit(&[a]).unwrap();
        assert_eq!(pages.stats().evictions, 2);
        assert_eq!(pages.stats().color_uploads, 4);
        assert!(pages.stats().resident_bytes <= pages.stats().budget_bytes);
    }

    #[test]
    #[ignore = "requires a working headless wgpu adapter"]
    fn gpu_fallback_generation_keeps_shared_original_color() {
        let root = fixture();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let mut pages = GpuPages::new(root.path(), 2 * page_bytes(8, 4).unwrap()).unwrap();
        let mut r = request(
            pages.catalog(),
            "second",
            vec![PageDepthRequest {
                name: "second".into(),
                preset: DepthPreset::WholeTile,
            }],
        );
        pages.wait(&device, &queue, &[r.clone()]).unwrap();
        pages.commit(&[r.clone()]).unwrap();
        let old = pages.handle(&r.page).unwrap();
        let before = read_texture(
            &device,
            &queue,
            &pages.views(&old).unwrap().depth_texture,
            1,
        );
        assert_eq!(before[9], 170);
        r.depth[0].preset = DepthPreset::Floor;
        pages.wait(&device, &queue, &[r.clone()]).unwrap();
        let new = pages.staged_handle(&r.page).unwrap();
        assert_ne!(old, new);
        assert_eq!(pages.handle(&r.page), Some(old.clone()));
        assert!(
            pages.views(&old).unwrap()._color_texture == pages.views(&new).unwrap()._color_texture
        );
        let old_depth = read_texture(
            &device,
            &queue,
            &pages.views(&old).unwrap().depth_texture,
            1,
        );
        let new_depth = read_texture(
            &device,
            &queue,
            &pages.views(&new).unwrap().depth_texture,
            1,
        );
        assert_eq!(old_depth[9], 170);
        assert_eq!(new_depth[9], 230);
        pages.commit(&[r.clone()]).unwrap();
        assert_eq!(pages.stats().color_uploads, 1);
        let third = request(pages.catalog(), "third", Vec::new());
        pages
            .wait(&device, &queue, std::slice::from_ref(&third))
            .unwrap();
        assert!(pages.views(&old).is_none());
        // Evicting a superseded depth generation must not destroy the
        // color texture still referenced by the active generation.
        assert_eq!(
            read_texture(
                &device,
                &queue,
                &pages.views(&new).unwrap()._color_texture,
                4
            ),
            original_color_mips(pages.catalog().decode(&r.page).unwrap())[0].rgba
        );
        pages.commit(&[third]).unwrap();
    }

    #[test]
    #[ignore = "requires installed map and texture packs"]
    fn installed_scene_source_page_budget() {
        let root = std::path::PathBuf::from(
            std::env::var("DEADOXIDE_GAME_ROOT").expect("DEADOXIDE_GAME_ROOT"),
        );
        let scene =
            zomboid_scene::scene::load_streaming(&root, None, 8284.5, 11658.5, 6, false).unwrap();
        let catalog = PackPageCatalog::open(&root).unwrap();
        let used = scene
            .instances
            .iter()
            .map(|i| {
                (
                    i.layer.round() as u32,
                    (i.uv[0] * scene.atlas.width as f32).round() as u32,
                    (i.uv[1] * scene.atlas.height as f32).round() as u32,
                )
            })
            .collect::<HashSet<_>>();
        let mut pages = HashSet::new();
        let mut missing = Vec::new();
        for (name, s) in &scene.atlas.sprites {
            if !used.contains(&(s.layer, s.ax, s.ay)) {
                continue;
            }
            if let Some(original) = catalog.resolve(name) {
                pages.insert(original.page.clone());
            } else {
                missing.push(name.clone());
            }
        }
        let bytes = pages
            .iter()
            .map(|p| {
                let info = catalog.page(p).unwrap();
                page_bytes(info.width, info.height).unwrap()
            })
            .sum::<usize>();
        println!(
            "actual scene source page count {}, mipmapped RGBA8+R8 {:.2} MiB, missing names {:?}",
            pages.len(),
            bytes as f64 / 1048576.0,
            missing
        );
        assert!(!pages.is_empty());
        assert!(
            missing.is_empty(),
            "source catalog missing rendered sprites"
        );
    }
}
