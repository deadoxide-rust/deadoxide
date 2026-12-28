//! Builds one RGBA atlas from the sub-textures a scene needs (shelf packing). Prefers 2x packs.
use crate::pack::{PackFile, SubTexture};
use std::collections::BTreeMap;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Decoded RGBA page residency, not compressed file size or atlas storage.
pub const DEFAULT_PAGE_CACHE_BUDGET: usize = 128 * 1024 * 1024;
type PageKey = (Arc<Path>, usize, usize);

struct DecodedPage {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

impl DecodedPage {
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let (rgba, width, height) = decode_png(bytes)?;
        Ok(Self {
            rgba,
            width,
            height,
        })
    }

    fn crop(&self, tile: &SubTexture) -> Result<Vec<u8>, String> {
        if tile.x < 0
            || tile.y < 0
            || tile.w < 0
            || tile.h < 0
            || tile.x as u64 + tile.w as u64 > self.width as u64
            || tile.y as u64 + tile.h as u64 > self.height as u64
        {
            return Err(format!("bad sprite rectangle {}", tile.name));
        }
        let stride = self.width as usize * 4;
        let row_bytes = tile.w as usize * 4;
        let mut pixels = Vec::with_capacity(row_bytes * tile.h as usize);
        for row in tile.y as usize..tile.y as usize + tile.h as usize {
            let start = row * stride + tile.x as usize * 4;
            pixels.extend_from_slice(&self.rgba[start..start + row_bytes]);
        }
        Ok(pixels)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageCacheStats {
    pub hits: u64,
    pub misses: u64,
    /// Successful streaming decodes (initial atlas construction is separate).
    pub decoded_bytes: u64,
    pub evictions: u64,
    pub resident_bytes: usize,
    pub resident_pages: usize,
    pub budget_bytes: usize,
}

struct CachedPage {
    page: Arc<DecodedPage>,
    touched: u64,
}

struct PageCache {
    entries: HashMap<PageKey, CachedPage>,
    stats: PageCacheStats,
    clock: u64,
}

impl PageCache {
    fn new(budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            stats: PageCacheStats {
                budget_bytes: budget,
                ..Default::default()
            },
            clock: 0,
        }
    }

    fn set_budget(&mut self, budget: usize) {
        self.stats.budget_bytes = budget;
        self.evict_until(0);
    }

    fn evict_until(&mut self, incoming: usize) {
        while self.stats.resident_bytes > self.stats.budget_bytes.saturating_sub(incoming) {
            let Some(key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.touched)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            let old = self.entries.remove(&key).expect("LRU entry");
            self.stats.resident_bytes -= old.page.rgba.capacity();
            self.stats.evictions += 1;
        }
        self.stats.resident_pages = self.entries.len();
    }

    fn insert(&mut self, key: PageKey, page: Arc<DecodedPage>) {
        // Oversized pages are usable for this batch, but never retained.
        let bytes = page.rgba.capacity();
        if bytes > self.stats.budget_bytes {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.stats.resident_bytes -= old.page.rgba.capacity();
        }
        self.evict_until(bytes);
        self.clock += 1;
        self.entries.insert(
            key,
            CachedPage {
                page,
                touched: self.clock,
            },
        );
        self.stats.resident_bytes += bytes;
        self.stats.resident_pages = self.entries.len();
    }

    fn get_or_decode(&mut self, key: &PageKey) -> Result<Arc<DecodedPage>, String> {
        self.clock += 1;
        if let Some(entry) = self.entries.get_mut(key) {
            entry.touched = self.clock;
            self.stats.hits += 1;
            return Ok(entry.page.clone());
        }
        self.stats.misses += 1;
        let page = Arc::new(decode_file_page(key)?);
        self.stats.decoded_bytes += page.rgba.len() as u64;
        self.insert(key.clone(), page.clone());
        Ok(page)
    }
}

fn decode_file_page(key: &PageKey) -> Result<DecodedPage, String> {
    let (path, start, end) = key;
    let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    file.seek(SeekFrom::Start(*start as u64))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let len = end.checked_sub(*start).ok_or("invalid PNG page range")?;
    let mut png = vec![0; len];
    file.read_exact(&mut png)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    DecodedPage::decode(&png)
}

/// One explicitly shared cache per live asset session. Only immutable,
/// straight RGBA pixels are shared: GPU mipmaps never mutate this storage.
/// A per-key reservation avoids duplicate concurrent PNG decoding without
/// serializing reads of different pages. No process-global asset cache.
#[derive(Clone)]
pub struct SharedDecodedPages {
    state: Arc<(Mutex<SharedPageState>, Condvar)>,
}
struct SharedPageState {
    cache: PageCache,
    decoding: HashSet<PageKey>,
}
struct DecodeReservation<'a> {
    owner: &'a SharedDecodedPages,
    key: PageKey,
}
impl Drop for DecodeReservation<'_> {
    fn drop(&mut self) {
        let (lock, ready) = &*self.owner.state;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.decoding.remove(&self.key);
        ready.notify_all();
    }
}
impl SharedDecodedPages {
    pub fn new(budget: usize) -> Self {
        Self {
            state: Arc::new((
                Mutex::new(SharedPageState {
                    cache: PageCache::new(budget),
                    decoding: HashSet::new(),
                }),
                Condvar::new(),
            )),
        }
    }
    fn get_or_decode_with(
        &self,
        key: &PageKey,
        decode: impl FnOnce() -> Result<DecodedPage, String>,
    ) -> Result<Arc<DecodedPage>, String> {
        let (lock, ready) = &*self.state;
        let mut state = lock.lock().map_err(|_| "shared page cache poisoned")?;
        loop {
            state.cache.clock += 1;
            let clock = state.cache.clock;
            if let Some(entry) = state.cache.entries.get_mut(key) {
                entry.touched = clock;
                let page = entry.page.clone();
                state.cache.stats.hits += 1;
                return Ok(page);
            }
            if state.decoding.insert(key.clone()) {
                state.cache.stats.misses += 1;
                break;
            }
            state = ready
                .wait(state)
                .map_err(|_| "shared page cache poisoned")?;
        }
        drop(state);
        let _reservation = DecodeReservation {
            owner: self,
            key: key.clone(),
        };
        let page = Arc::new(decode()?);
        {
            let mut state = lock.lock().map_err(|_| "shared page cache poisoned")?;
            state.cache.stats.decoded_bytes += page.rgba.len() as u64;
            state.cache.insert(key.clone(), page.clone());
        }
        Ok(page)
    }
    fn get_or_decode(&self, key: &PageKey) -> Result<Arc<DecodedPage>, String> {
        self.get_or_decode_with(key, || decode_file_page(key))
    }
    pub fn stats(&self) -> PageCacheStats {
        self.state
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cache
            .stats
    }
    /// Changes the resident budget; pages over it are let go at once.
    pub fn set_budget(&self, budget: usize) {
        self.state
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cache
            .set_budget(budget);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sprite {
    pub layer: u32,
    pub ax: u32,
    pub ay: u32,
    pub w: i32,
    pub h: i32,
    pub off_x: i32,
    pub off_y: i32,
    pub orig_w: i32,
    pub orig_h: i32,
}

#[derive(Clone)]
pub struct Atlas {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub sprites: HashMap<String, Sprite>,
    /// Next shelf position; existing sprite UVs are never repacked during streaming.
    pub append_cursor: (u32, u32, u32, u32), // (x, y, row_height, layer)
}

pub fn decode_png(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut rd = dec.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; rd.output_buffer_size()];
    let info = rd.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let b = &buf[..info.buffer_size()];
    let px = match info.color_type {
        png::ColorType::Rgba => {
            buf.truncate(info.buffer_size());
            buf
        }
        png::ColorType::Rgb => b.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => {
            b.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect()
        }
        png::ColorType::Grayscale => b.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        c => return Err(format!("unsupported png color {c:?}")),
    };
    Ok((px, info.width, info.height))
}

pub fn build_atlas(
    root: &Path,
    wanted: &HashSet<String>,
    atlas_width: u32,
    max_height: u32,
) -> Result<Atlas, String> {
    let mut files: Vec<_> = std::fs::read_dir(root.join("media/texturepacks"))
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("pack"))
        .collect();
    files.sort_by_key(|p| pack_order(&p.file_name().unwrap().to_string_lossy()));
    let mut packs = files.into_iter().map(|p| {
        PackFile::open(&p)
            .map(|b| (p.display().to_string(), b))
            .map_err(|e| e.to_string())
    });
    build_atlas_from(&mut packs, wanted, atlas_width, max_height)
}

/// GameWindow loads UI packs and then the 2x world packs. Its reversed
/// setTexturePackLookup putAll makes the first mounted pack win duplicate
/// subtexture names. Keep unmounted packs as a lower-priority compatibility
/// fallback for the existing offline atlas and installed custom assets.
pub fn pack_order(file_name: &str) -> (usize, String) {
    const MOUNTED: &[&str] = &[
        "UI.pack",
        "UI2.pack",
        "IconsMoveables.pack",
        "RadioIcons.pack",
        "ApComUI.pack",
        "Mechanics.pack",
        "WeatherFx.pack",
        "Tiles2x.pack",
        "Overlays2x.pack",
        "JumboTrees2x.pack",
        "JumboTreesBigs2x.pack",
        "Tiles2x.floor.pack",
        "B42ChunkCaching2x.pack",
        "B42ChunkCaching2x.floor.pack",
        "Clock2x.pack",
    ];
    let rank = MOUNTED
        .iter()
        .position(|&name| name == file_name)
        .unwrap_or(MOUNTED.len() + usize::from(!file_name.contains("2x")));
    (rank, file_name.to_string())
}

/// Stable source identity, independent of both atlas placement and GPU
/// residency. The pack offset identifies the original shared TextureID page,
/// even if two page names collide. See TexturePackDevice.Page.pngStart and
/// Texture.java's pack/page asset dependency.
#[derive(Clone, Debug, Eq)]
pub struct PageId {
    pack: Arc<Path>,
    start: usize,
    end: usize,
}

// The ids of one pack share its path: comparing or hashing the path itself, component by component, took milliseconds of a
// frame that publishes a chunk.
impl PartialEq for PageId {
    fn eq(&self, o: &Self) -> bool {
        (self.start, self.end) == (o.start, o.end)
            && (Arc::ptr_eq(&self.pack, &o.pack) || self.pack == o.pack)
    }
}

impl Ord for PageId {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        let pack = if Arc::ptr_eq(&self.pack, &o.pack) {
            std::cmp::Ordering::Equal
        } else {
            self.pack.cmp(&o.pack)
        };
        pack.then_with(|| (self.start, self.end).cmp(&(o.start, o.end)))
    }
}

impl PartialOrd for PageId {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl std::hash::Hash for PageId {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        (self.start, self.end).hash(h);
    }
}

#[derive(Clone, Debug)]
pub struct PackSprite {
    pub page: PageId,
    pub tile: SubTexture,
}

impl PackSprite {
    /// Original Texture.setRegion coordinates on the unmodified PNG page.
    pub fn uv(&self, width: u32, height: u32) -> Result<[f32; 4], String> {
        let t = &self.tile;
        if width == 0
            || height == 0
            || t.x < 0
            || t.y < 0
            || t.w <= 0
            || t.h <= 0
            || t.x as u64 + t.w as u64 > width as u64
            || t.y as u64 + t.h as u64 > height as u64
        {
            return Err(format!("invalid source sprite rectangle {}", t.name));
        }
        Ok([
            t.x as f32 / width as f32,
            t.y as f32 / height as f32,
            (t.x as f32 + t.w as f32) / width as f32,
            (t.y as f32 + t.h as f32) / height as f32,
        ])
    }

    /// Trim/offset metadata for depth map cropping (not a packed atlas UV).
    pub fn sprite(&self) -> Sprite {
        let t = &self.tile;
        Sprite {
            layer: 0,
            ax: t.x as u32,
            ay: t.y as u32,
            w: t.w,
            h: t.h,
            off_x: t.off_x,
            off_y: t.off_y,
            orig_w: t.orig_w,
            orig_h: t.orig_h,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PackPageInfo {
    pub name: String,
    pub width: u32,
    pub height: u32,
}

pub struct SourcePage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Read-only complete directory for original pack page residency. Metadata
/// is shareable with the decode worker; no compressed or decoded page pixels
/// are retained here. Name priority matches the existing atlas.
pub struct PackPageCatalog {
    sprites: HashMap<Arc<str>, PackSprite>,
    pages: HashMap<PageId, PackPageInfo>,
    shared: Option<SharedDecodedPages>,
}

impl PackPageCatalog {
    pub fn open(root: &Path) -> Result<Self, String> {
        Self::open_with_cache(root, &[], None)
    }

    /// `first`: packs whose sprites win over the game folder's (the loaded mods').
    pub fn open_with_cache(
        root: &Path,
        first: &[PathBuf],
        shared: Option<SharedDecodedPages>,
    ) -> Result<Self, String> {
        let dir = root.join("media/texturepacks");
        let mut files = std::fs::read_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("pack"))
            .collect::<Vec<_>>();
        files.sort_by_key(|p| pack_order(&p.file_name().unwrap_or_default().to_string_lossy()));
        let mut out = Self {
            sprites: HashMap::new(),
            pages: HashMap::new(),
            shared,
        };
        for path in first.iter().cloned().chain(files) {
            let mut file = PackFile::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            out.index_pack(&path, &mut file)?;
        }
        Ok(out)
    }

    fn index_pack(&mut self, path: &Path, file: &mut PackFile) -> Result<(), String> {
        let pack: Arc<Path> = path.into();
        let failed = |e| format!("{}: {e:?}", path.display());
        for page in file.pages().map_err(failed)? {
            let id = PageId {
                pack: pack.clone(),
                start: page.png.start,
                end: page.png.end,
            };
            let start = page.png.start;
            let png = file
                .read(start..page.png.end.min(start + 33))
                .map_err(failed)?;
            // PNG IHDR: dimensions are available without decoding any image.
            if png.len() < 33 || &png[12..16] != b"IHDR" {
                return Err(format!("invalid PNG IHDR: {}", page.name));
            }
            let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
            let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
            if width == 0 || height == 0 {
                return Err(format!("empty PNG page {}", page.name));
            }
            self.pages.insert(
                id.clone(),
                PackPageInfo {
                    name: page.name,
                    width,
                    height,
                },
            );
            for tile in page.entries {
                self.sprites
                    .entry(tile.name.clone())
                    .or_insert_with(|| PackSprite {
                        page: id.clone(),
                        tile,
                    });
            }
        }
        Ok(())
    }

    pub fn resolve(&self, name: &str) -> Option<&PackSprite> {
        self.sprites.get(name)
    }
    pub fn page(&self, id: &PageId) -> Option<&PackPageInfo> {
        self.pages.get(id)
    }
    pub fn sprites(&self) -> impl Iterator<Item = (&str, &PackSprite)> {
        self.sprites.iter().map(|(n, s)| (&**n, s))
    }
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Decode the original complete page, with no crop/repack. Metadata
    /// determines file range and verifies the decoded extent.
    pub fn decode(&self, id: &PageId) -> Result<SourcePage, String> {
        let info = self.page(id).ok_or("unknown source texture page")?;
        let key = (id.pack.clone(), id.start, id.end);
        let DecodedPage {
            rgba,
            width,
            height,
        } = if let Some(cache) = &self.shared {
            let page = cache.get_or_decode(&key)?;
            match Arc::try_unwrap(page) {
                Ok(page) => page,
                Err(page) => DecodedPage {
                    rgba: page.rgba.clone(),
                    width: page.width,
                    height: page.height,
                },
            }
        } else {
            decode_file_page(&key)?
        };
        if (width, height) != (info.width, info.height) || rgba.len() != rgba_bytes(width, height)?
        {
            return Err(format!("source page extent changed: {}", info.name));
        }
        Ok(SourcePage {
            width,
            height,
            rgba,
        })
    }
}

/// `build_atlas` over packs supplied by the caller as (name, pack), already in search order.
pub fn build_atlas_from(
    packs: &mut dyn Iterator<Item = Result<(String, PackFile), String>>,
    wanted: &HashSet<String>,
    atlas_width: u32,
    max_height: u32,
) -> Result<Atlas, String> {
    build_atlas_indexed(packs, wanted, atlas_width, max_height, None, None).map(|(atlas, _)| atlas)
}

/// Build the initial atlas and index every available pack in the same pass.
/// Streaming then looks up subtexture PNG offsets without scanning packs again
/// on the first requested chunk.
pub fn build_atlas_and_catalog_from(
    packs: &mut dyn Iterator<Item = Result<(String, PackFile), String>>,
    wanted: &HashSet<String>,
    atlas_width: u32,
    max_height: u32,
    pack_dir: &Path,
) -> Result<(Atlas, TextureCatalog), String> {
    build_atlas_and_catalog_from_shared(packs, wanted, atlas_width, max_height, pack_dir, None)
}

pub fn build_atlas_and_catalog_from_shared(
    packs: &mut dyn Iterator<Item = Result<(String, PackFile), String>>,
    wanted: &HashSet<String>,
    atlas_width: u32,
    max_height: u32,
    pack_dir: &Path,
    shared: Option<SharedDecodedPages>,
) -> Result<(Atlas, TextureCatalog), String> {
    let (atlas, catalog) = build_atlas_indexed(
        packs,
        wanted,
        atlas_width,
        max_height,
        Some(pack_dir),
        shared,
    )?;
    Ok((
        atlas,
        catalog.ok_or_else(|| "streaming texture index unavailable".to_owned())?,
    ))
}

/// Threads that decode the pages the atlas copies from next, and how many pages they go ahead.
const ATLAS_DECODERS: usize = 6;
const PAGES_AHEAD: usize = 8;

fn build_atlas_indexed(
    packs: &mut dyn Iterator<Item = Result<(String, PackFile), String>>,
    wanted: &HashSet<String>,
    atlas_width: u32,
    max_height: u32,
    pack_dir: Option<&Path>,
    shared: Option<SharedDecodedPages>,
) -> Result<(Atlas, Option<TextureCatalog>), String> {
    let mut catalogue = HashMap::new();
    let mut found = HashSet::new();
    let mut cache = PageCache::new(DEFAULT_PAGE_CACHE_BUDGET);
    // the pages with wanted sprites, decoded only once every sprite has its place
    let mut sources: Vec<(usize, std::ops::Range<usize>)> = vec![];
    let mut files: Vec<(String, Option<Arc<Path>>, PackFile)> = vec![];
    let mut sel: Vec<(Option<usize>, SubTexture)> = vec![];
    for pack in packs {
        let (name, mut file) = pack?;
        let before = sources.len();
        let path: Option<Arc<Path>> = pack_dir.map(|dir| dir.join(&name).into());
        for pg in file.pages().map_err(|e| format!("{name}: {e:?}"))? {
            if let Some(path) = &path {
                for entry in &pg.entries {
                    catalogue
                        .entry(entry.name.clone())
                        .or_insert_with(|| CatalogEntry {
                            pack_path: path.clone(),
                            png: pg.png.clone(),
                            tile: entry.clone(),
                        });
                }
            }
            let hits: Vec<_> = pg
                .entries
                .iter()
                .filter(|e| wanted.contains(&*e.name) && found.insert(e.name.clone()))
                .cloned()
                .collect();
            if hits.is_empty() {
                continue;
            }
            sel.extend(hits.into_iter().map(|e| (Some(sources.len()), e)));
            sources.push((files.len(), pg.png));
        }
        if sources.len() > before {
            files.push((name, path, file));
        }
    }
    // reserved solid-colour block used for the player marker (not from the game)
    sel.push((
        None,
        SubTexture {
            name: "__player".into(),
            x: 0,
            y: 0,
            w: 8,
            h: 8,
            off_x: 0,
            off_y: 0,
            orig_w: 8,
            orig_h: 8,
        },
    ));
    sel.push((
        None,
        SubTexture {
            name: "__zombie".into(),
            x: 0,
            y: 0,
            w: 8,
            h: 8,
            off_x: 0,
            off_y: 0,
            orig_w: 8,
            orig_h: 8,
        },
    ));
    // shelf pack, tallest first
    sel.sort_by_key(|s| std::cmp::Reverse(s.1.h));
    let (mut x, mut y, mut row_h, mut layer) = (0u32, 0u32, 0u32, 0u32);
    let mut place = vec![];
    let mut layer_h = 1u32;
    for (_, e) in &sel {
        let (w, h) = (e.w as u32 + 1, e.h as u32 + 1);
        if w > atlas_width || h > max_height {
            return Err(format!("atlas sprite {} too large for page", e.name));
        }
        if x + w > atlas_width {
            x = 0;
            y += row_h;
            row_h = 0;
        }
        if y + h > max_height {
            layer_h = max_height;
            layer += 1;
            x = 0;
            y = 0;
            row_h = 0;
        }
        place.push((layer, x, y));
        x += w;
        row_h = row_h.max(h);
        layer_h = layer_h.max(y + row_h);
    }
    let height = layer_h.max(1);
    let layers = layer + 1;
    let layer_px = rgba_bytes(atlas_width, height)?;
    let mut rgba = vec![
        0u8;
        layer_px
            .checked_mul(layers as usize)
            .ok_or("atlas size overflow")?
    ];
    let mut sprites = HashMap::new();
    let mut by_page: Vec<_> = sel.into_iter().zip(place).collect();
    by_page.sort_by_key(|((source, _), _)| *source);
    // the page the loop below is at, for the threads that decode the next ones into the shared cache
    let reached = AtomicUsize::new(0);
    let next = AtomicUsize::new(0);
    let ahead: Vec<PageKey> = match &shared {
        // (the browser has no threads)
        Some(_) if !cfg!(target_arch = "wasm32") => sources
            .iter()
            .map_while(|(file, png)| Some((files[*file].1.clone()?, png.start, png.end)))
            .collect(),
        _ => Vec::new(),
    };
    let decode_ahead = |cache: &SharedDecodedPages| loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        let Some(key) = ahead.get(i) else { return };
        while i > reached.load(Ordering::Relaxed).saturating_add(PAGES_AHEAD) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // an error comes again, and is reported, where the page is used
        if i > reached.load(Ordering::Relaxed) {
            let _ = cache.get_or_decode(key);
        }
    };
    std::thread::scope(|threads| -> Result<(), String> {
        if let Some(cache) = shared.as_ref().filter(|_| !ahead.is_empty()) {
            for _ in 0..ATLAS_DECODERS {
                threads.spawn(|| decode_ahead(cache));
            }
        }
        let made = (|| {
            let mut current: Option<(usize, Arc<DecodedPage>)> = None;
            for ((source, e), (ly, ax, ay)) in by_page {
                let pixels = match source {
                    Some(i) => {
                        if current.as_ref().is_none_or(|(at, _)| *at != i) {
                            reached.store(i, Ordering::Relaxed);
                            let (file, png) = &sources[i];
                            let (name, path, file) = &mut files[*file];
                            let key = (path.as_ref()).map(|p| (p.clone(), png.start, png.end));
                            let mut decode = || {
                                let bytes = file.read(png.clone());
                                DecodedPage::decode(&bytes.map_err(|e| format!("{name}: {e:?}"))?)
                            };
                            let page = if let (Some(cache), Some(key)) = (&shared, &key) {
                                cache.get_or_decode_with(key, decode)?
                            } else {
                                Arc::new(decode()?)
                            };
                            if let Some(key) = key.filter(|_| shared.is_none()) {
                                cache.insert(key, page.clone());
                            }
                            current = Some((i, page));
                        }
                        let (_, page) = current.as_ref().ok_or("no source page")?;
                        page.crop(&e)?
                    }
                    // solid blocks, not from the game
                    None if &*e.name == "__player" => [255u8, 40, 40, 255].repeat(8 * 8),
                    None => [40u8, 200, 60, 255].repeat(8 * 8),
                };
                for yy in 0..e.h as u32 {
                    let s = yy as usize * e.w as usize * 4;
                    let d = layer_px * ly as usize + (((ay + yy) * atlas_width + ax) * 4) as usize;
                    rgba[d..d + e.w as usize * 4].copy_from_slice(&pixels[s..s + e.w as usize * 4]);
                }
                sprites.insert(
                    e.name.to_string(),
                    Sprite {
                        layer: ly,
                        ax,
                        ay,
                        w: e.w,
                        h: e.h,
                        off_x: e.off_x,
                        off_y: e.off_y,
                        orig_w: e.orig_w,
                        orig_h: e.orig_h,
                    },
                );
            }
            Ok(())
        })();
        // lets the threads that wait run out
        reached.store(usize::MAX, Ordering::Relaxed);
        made
    })?;
    let atlas = Atlas {
        rgba,
        width: atlas_width,
        height,
        layers,
        sprites,
        append_cursor: (x, y, row_h, layer),
    };
    Ok((
        atlas,
        pack_dir.map(|_| TextureCatalog {
            entries: catalogue,
            cache,
            shared,
        }),
    ))
}

/// One new region of a streamed atlas. The Java TexturePack system resolves
/// individual sprites; wgpu uses this append-only atlas instead of repacking all
/// previously loaded subtextures whenever a chunk references a new sprite.
#[derive(Clone, Debug)]
pub struct AtlasPatch {
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct AtlasDelta {
    pub sprites: Vec<(String, Sprite)>,
    pub patches: Vec<AtlasPatch>,
    /// `alpha != 0` of each patch, rows of `width.div_ceil(64)` words: made where the patches are (the streaming
    /// worker), so that the drawing thread only merges words. Empty: `apply_gpu_delta` reads the pixels.
    pub alpha: Vec<Vec<u64>>,
    pub layers: u32,
    pub cursor: (u32, u32, u32, u32),
}

/// `AtlasDelta::alpha` of one patch.
fn patch_alpha(patch: &AtlasPatch) -> Vec<u64> {
    let mut out = Vec::with_capacity(patch.width.div_ceil(64) as usize * patch.height as usize);
    if patch.width == 0 {
        return out;
    }
    for row in patch.rgba.chunks_exact(patch.width as usize * 4) {
        out.extend(row.chunks(64 * 4).map(|word| {
            let alpha = word.iter().skip(3).step_by(4).enumerate();
            alpha.fold(0u64, |bits, (i, &a)| bits | u64::from(a != 0) << i)
        }));
    }
    out
}

/// CPU hit-test data for GPU-owned layers added after the initial upload.
/// The initial RGBA prefix is kept intact; later layers need only one bit
/// per pixel for the exact alpha > 0 object picker predicate.
#[derive(Default)]
pub struct StreamAlpha {
    layers: Vec<Vec<u64>>,
}

impl StreamAlpha {
    /// The alpha of `atlas`, whose pixels are freed: they are on the GPU, or the renderer draws the original pages.
    pub fn take_pixels(atlas: &mut Atlas) -> Self {
        let rgba = std::mem::take(&mut atlas.rgba);
        let pixels = atlas.width as usize * atlas.height as usize;
        let layers = rgba
            .chunks_exact((pixels * 4).max(1))
            .map(|layer| {
                layer
                    .chunks(64 * 4)
                    .map(|word| {
                        let alpha = word.iter().skip(3).step_by(4).enumerate();
                        alpha.fold(0, |bits, (i, &a)| bits | u64::from(a != 0) << i)
                    })
                    .collect()
            })
            .collect();
        Self { layers }
    }
    pub fn allocated_bytes(&self) -> usize {
        self.layers.iter().map(|v| v.capacity() * 8).sum()
    }
    pub fn hit(&self, atlas: &Atlas, layer: u32, x: u32, y: u32) -> bool {
        if layer >= atlas.layers || x >= atlas.width || y >= atlas.height {
            return false;
        }
        let pixels = atlas.width as usize * atlas.height as usize;
        let index = y as usize * atlas.width as usize + x as usize;
        let base_layers = atlas.rgba.len() / (pixels * 4);
        if (layer as usize) < base_layers {
            atlas.rgba[(layer as usize * pixels + index) * 4 + 3] != 0
        } else {
            self.layers
                .get(layer as usize - base_layers)
                .is_some_and(|bits| bits[index / 64] & (1 << (index % 64)) != 0)
        }
    }
}

impl Atlas {
    /// Reserve some space for incoming streamed sprites without moving any
    /// sprite rectangle. Call before generating instances, since normalised UVs
    /// depend on the height. The base atlas remains unchanged for fixed scenes.
    pub fn reserve_height(&mut self, minimum: u32) {
        if self.height >= minimum {
            return;
        }
        let old = self.width as usize * self.height as usize * 4;
        let new = self.width as usize * minimum as usize * 4;
        self.rgba.resize(new * self.layers as usize, 0);
        // Expand in place, back to front so moving later layers cannot
        // overwrite any not-yet-moved earlier layer. Clear old data in gaps.
        for layer in (0..self.layers as usize).rev() {
            self.rgba
                .copy_within(old * layer..old * (layer + 1), new * layer);
            self.rgba[new * layer + old..new * (layer + 1)].fill(0);
        }
        self.height = minimum;
    }

    fn validate_delta(&self, delta: &AtlasDelta) -> Result<(), String> {
        if delta.layers < self.layers {
            return Err("atlas layers regressed".into());
        }
        // Validate the whole transaction before resizing or touching pixels.
        for patch in &delta.patches {
            if patch.layer >= delta.layers
                || patch
                    .x
                    .checked_add(patch.width)
                    .is_none_or(|v| v > self.width)
                || patch
                    .y
                    .checked_add(patch.height)
                    .is_none_or(|v| v > self.height)
                || patch.rgba.len() != rgba_bytes(patch.width, patch.height)?
            {
                return Err("streamed atlas patch outside texture bounds".into());
            }
        }
        for (name, sprite) in &delta.sprites {
            if sprite.layer >= delta.layers
                || sprite.w < 0
                || sprite.h < 0
                || sprite
                    .ax
                    .checked_add(sprite.w as u32)
                    .is_none_or(|v| v > self.width)
                || sprite
                    .ay
                    .checked_add(sprite.h as u32)
                    .is_none_or(|v| v > self.height)
                || self.sprites.get(name).is_some_and(|old| old != sprite)
            {
                return Err(format!("invalid streamed atlas sprite {name}"));
            }
        }
        Ok(())
    }

    /// Apply a worker's appended subtextures to a complete CPU atlas (or to one whose pixels were given away: its
    /// sprites only).
    pub fn apply_delta(&mut self, delta: &AtlasDelta) -> Result<bool, String> {
        self.validate_delta(delta)?;
        let changed_extent = delta.layers != self.layers;
        let layer_bytes = rgba_bytes(self.width, self.height)?;
        let new_bytes = layer_bytes
            .checked_mul(delta.layers as usize)
            .ok_or("atlas size overflow")?;
        let pixels_kept = self.layers == 0 || !self.rgba.is_empty();
        if pixels_kept && new_bytes > self.rgba.len() {
            // Vec retains spare capacity and grows amortized; logical extent
            // remains exactly delta.layers, no empty GPU layers exposed.
            self.rgba
                .try_reserve(new_bytes - self.rgba.len())
                .map_err(|e| e.to_string())?;
            self.rgba.resize(new_bytes, 0);
        }
        self.layers = delta.layers;
        for patch in delta.patches.iter().filter(|_| pixels_kept) {
            for row in 0..patch.height as usize {
                let start = layer_bytes * patch.layer as usize
                    + ((patch.y as usize + row) * self.width as usize + patch.x as usize) * 4;
                let src = row * patch.width as usize * 4;
                self.rgba[start..start + patch.width as usize * 4]
                    .copy_from_slice(&patch.rgba[src..src + patch.width as usize * 4]);
            }
        }
        for (name, sprite) in &delta.sprites {
            self.sprites.insert(name.clone(), *sprite);
        }
        self.append_cursor = delta.cursor;
        Ok(changed_extent)
    }

    /// Append GPU-resident texture metadata without allocating another full
    /// RGBA layer on the foreground. Only call after uploading the patches.
    pub fn apply_gpu_delta(
        &mut self,
        delta: &AtlasDelta,
        alpha: &mut StreamAlpha,
    ) -> Result<bool, String> {
        self.validate_delta(delta)?;
        let layer_bytes = rgba_bytes(self.width, self.height)?;
        if layer_bytes == 0 || !self.rgba.len().is_multiple_of(layer_bytes) {
            return Err("invalid CPU atlas prefix".into());
        }
        let base = self.rgba.len() / layer_bytes;
        if base + alpha.layers.len() != self.layers as usize {
            return Err("GPU atlas alpha layer mismatch".into());
        }
        let pixels = layer_bytes / 4;
        let extra = delta.layers as usize - base;
        alpha
            .layers
            .resize_with(extra, || vec![0; pixels.div_ceil(64)]);
        for (n, patch) in delta.patches.iter().enumerate() {
            let words = patch.width.div_ceil(64) as usize;
            let mut made = Vec::new();
            let packed = match delta.alpha.get(n) {
                Some(p) if p.len() == words * patch.height as usize => p,
                _ => {
                    if patch.layer as usize >= base {
                        made = patch_alpha(patch);
                    }
                    &made
                }
            };
            for row in 0..patch.height as usize {
                let index = (patch.y as usize + row) * self.width as usize + patch.x as usize;
                if (patch.layer as usize) < base {
                    let src = row * patch.width as usize * 4;
                    let bytes = &patch.rgba[src..src + patch.width as usize * 4];
                    let start = patch.layer as usize * layer_bytes + index * 4;
                    self.rgba[start..start + bytes.len()].copy_from_slice(bytes);
                } else {
                    let bits = &mut alpha.layers[patch.layer as usize - base];
                    for (w, &word) in packed[row * words..(row + 1) * words].iter().enumerate() {
                        let count = (patch.width as usize - w * 64).min(64);
                        let mask = u64::MAX >> (64 - count);
                        let p = index + w * 64;
                        let (at, shift) = (p / 64, p % 64);
                        bits[at] = bits[at] & !(mask << shift) | word << shift;
                        if shift + count > 64 {
                            let back = 64 - shift;
                            bits[at + 1] = bits[at + 1] & !(mask >> back) | word >> back;
                        }
                    }
                }
            }
        }
        let changed = self.layers != delta.layers;
        self.layers = delta.layers;
        for (name, sprite) in &delta.sprites {
            self.sprites.insert(name.clone(), *sprite);
        }
        self.append_cursor = delta.cursor;
        Ok(changed)
    }
}

fn rgba_bytes(w: u32, h: u32) -> Result<usize, String> {
    (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "atlas size overflow".into())
}

#[derive(Clone)]
struct CatalogEntry {
    pack_path: Arc<Path>,
    png: Range<usize>,
    tile: SubTexture,
}

/// Parse each texture pack's directory once, then read/decode only PNG pages
/// used by incoming chunks. Does not retain all package bytes in RAM.
pub struct TextureCatalog {
    entries: HashMap<Arc<str>, CatalogEntry>,
    cache: PageCache,
    shared: Option<SharedDecodedPages>,
}

impl TextureCatalog {
    pub fn open(root: &Path) -> Result<Self, String> {
        Self::open_with(root, &[])
    }

    /// `first`: packs whose sprites win over the game folder's (the loaded mods').
    pub fn open_with(root: &Path, first: &[PathBuf]) -> Result<Self, String> {
        let pack_dir = root.join("media/texturepacks");
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&pack_dir)
            .map_err(|e| e.to_string())?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("pack"))
            .collect();
        paths.sort_by_key(|p| pack_order(p.file_name().and_then(|n| n.to_str()).unwrap_or("")));
        let mut entries = HashMap::new();
        for path in first.iter().cloned().chain(paths) {
            let path: Arc<Path> = path.into();
            let pages = PackFile::open(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?
                .pages()
                .map_err(|e| format!("{}: {e:?}", path.display()))?;
            for page in pages {
                for tile in page.entries {
                    entries
                        .entry(tile.name.clone())
                        .or_insert_with(|| CatalogEntry {
                            pack_path: path.clone(),
                            png: page.png.clone(),
                            tile,
                        });
                }
            }
        }
        Ok(Self {
            entries,
            cache: PageCache::new(DEFAULT_PAGE_CACHE_BUDGET),
            shared: None,
        })
    }

    /// Set the resident decoded RGBA budget (zero disables caching).
    /// A single oversized page is decoded transiently and not retained.
    pub fn set_page_cache_budget(&mut self, bytes: usize) {
        if let Some(shared) = &self.shared {
            shared.set_budget(bytes);
        } else {
            self.cache.set_budget(bytes);
        }
    }

    pub fn page_cache_stats(&self) -> PageCacheStats {
        self.shared
            .as_ref()
            .map_or(self.cache.stats, SharedDecodedPages::stats)
    }

    pub fn shared_cache(&self) -> Option<SharedDecodedPages> {
        self.shared.clone()
    }

    /// The directory is complete and immutable: an absent name is already
    /// a cached negative lookup, with no disk access or extra growing set.
    pub fn contains_sprite(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// Extend the atlas only with genuinely new sprite rectangles. Existing
    /// placements and UVs never change. The cursor is retained between calls
    /// so small batches do not waste an entire row per streamed chunk.
    pub fn append_missing(
        &mut self,
        atlas: &mut Atlas,
        names: &HashSet<String>,
    ) -> Result<AtlasDelta, String> {
        let mut missing = Vec::new();
        for name in names {
            if atlas.sprites.contains_key(name) {
                continue;
            }
            if let Some(entry) = self.entries.get(name.as_str()) {
                if entry.tile.w > 0 && entry.tile.h > 0 {
                    missing.push((name.clone(), entry));
                }
            }
        }
        let mut delta = AtlasDelta {
            layers: atlas.layers,
            cursor: atlas.append_cursor,
            ..Default::default()
        };
        if missing.is_empty() {
            return Ok(delta);
        }
        // Pack the whole batch tallest-first, independent of source page.
        // Then copy by source page, so even uncached pages decode once/batch.
        missing.sort_unstable_by(|a, b| b.1.tile.h.cmp(&a.1.tile.h).then_with(|| a.0.cmp(&b.0)));
        let mut pages: BTreeMap<PageKey, Vec<(Sprite, &SubTexture)>> = BTreeMap::new();
        let (mut x, mut y, mut row_h, mut layer) = atlas.append_cursor;
        for (name, entry) in missing {
            let tile = &entry.tile;
            if tile.x < 0 || tile.y < 0 {
                return Err(format!("negative sprite rectangle for {name}"));
            }
            let w = tile.w as u32;
            let h = tile.h as u32;
            if w + 1 > atlas.width || h + 1 > atlas.height {
                return Err(format!(
                    "atlas sprite {name} too large for the streaming page"
                ));
            }
            if x + w + 1 > atlas.width {
                x = 0;
                y += row_h;
                row_h = 0;
            }
            if y + h + 1 > atlas.height {
                layer += 1;
                x = 0;
                y = 0;
                row_h = 0;
            }
            let sprite = Sprite {
                layer,
                ax: x,
                ay: y,
                w: tile.w,
                h: tile.h,
                off_x: tile.off_x,
                off_y: tile.off_y,
                orig_w: tile.orig_w,
                orig_h: tile.orig_h,
            };
            delta.sprites.push((name, sprite));
            pages
                .entry((entry.pack_path.clone(), entry.png.start, entry.png.end))
                .or_default()
                .push((sprite, tile));
            x += w + 1;
            row_h = row_h.max(h + 1);
        }
        for (key, sprites) in pages {
            let page = if let Some(cache) = &self.shared {
                cache.get_or_decode(&key)?
            } else {
                self.cache.get_or_decode(&key)?
            };
            for (sprite, tile) in sprites {
                delta.patches.push(AtlasPatch {
                    layer: sprite.layer,
                    x: sprite.ax,
                    y: sprite.ay,
                    width: sprite.w as u32,
                    height: sprite.h as u32,
                    rgba: page.crop(tile)?,
                });
            }
        }
        // Only coalesce fresh equal-height neighbours within the same shelf.
        // Their 1px gutters have never been allocated to any old sprite.
        coalesce_shelf_patches(&mut delta.patches);
        delta.alpha = delta.patches.iter().map(patch_alpha).collect();
        delta.cursor = (x, y, row_h, layer);
        delta.layers = layer + 1;
        // Commit only after every referenced pack, page and sprite rectangle
        // has been validated. A corrupt texture pack must not leave an atlas
        // partially repacked when the chunk-load transaction rolls back.
        atlas.apply_delta(&delta)?;
        Ok(delta)
    }
}

/// Batch horizontally adjacent new rectangles of identical height. Only
/// the one-pixel empty packing gutter is added; never merge across older
/// sprites or overwrite their pixels. Limit temporary copy/upload size.
fn coalesce_shelf_patches(patches: &mut Vec<AtlasPatch>) {
    const MAX_BATCH_BYTES: usize = 256 * 1024;
    if patches.len() < 2 {
        return;
    }
    patches.sort_unstable_by_key(|p| (p.layer, p.y, p.x));
    let mut input = std::mem::take(patches).into_iter().peekable();
    while let Some(first) = input.next() {
        let mut end = first.x + first.width;
        let mut group = vec![first];
        while let Some(next) = input.peek() {
            let base = &group[0];
            if next.layer != base.layer
                || next.y != base.y
                || next.height != base.height
                || next.x != end + 1
                || rgba_bytes(next.x + next.width - base.x, base.height)
                    .map_or(true, |bytes| bytes > MAX_BATCH_BYTES)
            {
                break;
            }
            end = next.x + next.width;
            group.push(input.next().unwrap());
        }
        if group.len() == 1 {
            patches.push(group.pop().unwrap());
            continue;
        }
        let base = &group[0];
        let width = end - base.x;
        let stride = width as usize * 4;
        let mut rgba = vec![0; stride * base.height as usize];
        for patch in &group {
            let row_bytes = patch.width as usize * 4;
            let offset = (patch.x - base.x) as usize * 4;
            for row in 0..base.height as usize {
                let dst = row * stride + offset;
                let src = row * row_bytes;
                rgba[dst..dst + row_bytes].copy_from_slice(&patch.rgba[src..src + row_bytes]);
            }
        }
        patches.push(AtlasPatch {
            layer: base.layer,
            x: base.x,
            y: base.y,
            width,
            height: base.height,
            rgba,
        });
    }
}

#[cfg(test)]
mod streaming_atlas_tests {
    use super::*;

    #[test]
    fn mounted_pack_precedence_matches_game_window_lookup() {
        let mut packs = [
            "DepthMaps2x.pack",
            "Tiles1x.pack",
            "Overlays2x.pack",
            "Tiles2x.pack",
            "UI2.pack",
            "B42ChunkCaching2x.pack",
            "Tiles2x.floor.pack",
        ];
        packs.sort_by_key(|p| pack_order(p));
        assert_eq!(
            packs,
            [
                "UI2.pack",
                "Tiles2x.pack",
                "Overlays2x.pack",
                "Tiles2x.floor.pack",
                "B42ChunkCaching2x.pack",
                "DepthMaps2x.pack",
                "Tiles1x.pack"
            ]
        );
    }

    fn page(rgba: u8) -> Arc<DecodedPage> {
        Arc::new(DecodedPage {
            rgba: vec![rgba; 4 * 4 * 4],
            width: 4,
            height: 4,
        })
    }

    fn key(name: &str) -> PageKey {
        (Path::new(name).into(), 0, 1)
    }

    #[test]
    fn shared_cache_coalesces_concurrent_decodes_and_releases_failed_keys() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cache = SharedDecodedPages::new(64);
        let count = AtomicUsize::new(0);
        let barrier = std::sync::Barrier::new(2);
        let a = key("a");
        std::thread::scope(|scope| {
            let load = || {
                barrier.wait();
                cache
                    .get_or_decode_with(&a, || {
                        count.fetch_add(1, Ordering::Relaxed);
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        Ok(DecodedPage {
                            rgba: vec![42; 64],
                            width: 4,
                            height: 4,
                        })
                    })
                    .unwrap()
            };
            let first = scope.spawn(load);
            let second = scope.spawn(load);
            assert!(Arc::ptr_eq(&first.join().unwrap(), &second.join().unwrap()));
        });
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert_eq!(cache.stats().hits, 1);
        assert_eq!(cache.stats().misses, 1);
        let b = key("b");
        assert!(cache
            .get_or_decode_with(&b, || Err("bad PNG".into()))
            .is_err());
        let decoded = cache
            .get_or_decode_with(&b, || {
                Ok(DecodedPage {
                    rgba: vec![7; 64],
                    width: 4,
                    height: 4,
                })
            })
            .unwrap();
        assert_eq!(decoded.rgba[0], 7);
        assert_eq!(cache.stats().resident_bytes, 64);
        assert_eq!(cache.stats().evictions, 1);
        cache.set_budget(0);
        assert_eq!(cache.stats().resident_bytes, 0);
    }

    fn tile(name: &str, x: i32, y: i32, w: i32, h: i32) -> SubTexture {
        SubTexture {
            name: name.into(),
            x,
            y,
            w,
            h,
            off_x: 0,
            off_y: 0,
            orig_w: w,
            orig_h: h,
        }
    }

    fn empty_atlas(width: u32, height: u32) -> Atlas {
        Atlas {
            rgba: vec![0; rgba_bytes(width, height).unwrap()],
            width,
            height,
            layers: 1,
            sprites: HashMap::new(),
            append_cursor: (0, 0, 0, 0),
        }
    }

    #[test]
    fn page_cache_evicts_least_recently_used_by_bytes() {
        let a = key("a");
        let b = key("b");
        let c = key("c");
        let mut cache = PageCache::new(128);
        cache.insert(a.clone(), page(10));
        cache.insert(b.clone(), page(20));
        assert_eq!(cache.stats.resident_bytes, 128);
        assert_eq!(cache.get_or_decode(&a).unwrap().rgba[0], 10);
        cache.insert(c.clone(), page(30));
        assert!(cache.entries.contains_key(&a));
        assert!(!cache.entries.contains_key(&b));
        assert!(cache.entries.contains_key(&c));
        assert_eq!(cache.stats.evictions, 1);
        assert_eq!(cache.stats.hits, 1);
        cache.set_budget(63);
        assert_eq!(cache.stats.resident_pages, 0);
        assert_eq!(cache.stats.resident_bytes, 0);
        cache.insert(a, page(40));
        assert!(cache.entries.is_empty());
    }

    #[test]
    fn append_batches_by_global_height_and_reuses_decoded_pages() -> Result<(), String> {
        let mut catalog = TextureCatalog {
            entries: HashMap::new(),
            cache: PageCache::new(128),
            shared: None,
        };
        for (name, path, w, h) in [
            ("short", "a", 2, 1),
            ("tall", "b", 2, 4),
            ("tall2", "a", 2, 4),
            ("later", "b", 1, 2),
        ] {
            catalog.entries.insert(
                name.into(),
                CatalogEntry {
                    pack_path: Path::new(path).into(),
                    png: 0..1,
                    tile: tile(name, 0, 0, w, h),
                },
            );
        }
        catalog.cache.insert(key("a"), page(10));
        catalog.cache.insert(key("b"), page(20));
        let mut atlas = empty_atlas(9, 8);
        let names = ["short", "tall", "tall2", "absent"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let delta = catalog.append_missing(&mut atlas, &names)?;
        assert_eq!(atlas.sprites["tall"].ax, 0);
        assert_eq!(atlas.sprites["tall2"].ax, 3);
        assert_eq!(atlas.sprites["short"].ax, 6);
        assert_eq!(delta.patches.len(), 2); // two tall neighbours share a patch
        assert_eq!(delta.patches[0].width, 5);
        assert_eq!(&atlas.rgba[0..8], &[20; 8]);
        assert_eq!(&atlas.rgba[8..12], &[0; 4]);
        assert_eq!(&atlas.rgba[12..20], &[10; 8]);
        assert_eq!(catalog.page_cache_stats().hits, 2);
        assert_eq!(catalog.page_cache_stats().misses, 0);
        let old = atlas.sprites.clone();
        let later = ["later", "absent"].into_iter().map(str::to_owned).collect();
        let next = catalog.append_missing(&mut atlas, &later)?;
        assert_eq!(next.patches.len(), 1);
        assert_eq!(catalog.page_cache_stats().hits, 3);
        for (name, sprite) in old {
            assert_eq!(atlas.sprites[&name], sprite);
        }
        let no_op = catalog.append_missing(&mut atlas, &names)?;
        assert!(no_op.patches.is_empty());
        assert!(!catalog.contains_sprite("absent"));
        assert_eq!(catalog.page_cache_stats().hits, 3);
        Ok(())
    }

    #[test]
    fn source_rectangles_cannot_wrap_across_rows() {
        let p = page(7);
        assert!(p.crop(&tile("bad", 3, 0, 2, 1)).is_err());
        assert!(p.crop(&tile("bad", 0, 3, 1, 2)).is_err());
        assert_eq!(p.crop(&tile("good", 2, 2, 2, 2)).unwrap(), vec![7; 16]);
    }

    #[test]
    fn initial_catalog_warms_page_for_later_sprite_without_disk_access() -> Result<(), String> {
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, 4, 4);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
            writer
                .write_image_data(&[99; 64])
                .map_err(|e| e.to_string())?;
        }
        let mut pack = b"PZPK".to_vec();
        fn int(buf: &mut Vec<u8>, n: u32) {
            buf.extend_from_slice(&n.to_le_bytes());
        }
        fn string(buf: &mut Vec<u8>, value: &str) {
            int(buf, value.len() as u32);
            buf.extend_from_slice(value.as_bytes());
        }
        int(&mut pack, 1); // version
        int(&mut pack, 1); // page count
        string(&mut pack, "page");
        int(&mut pack, 2); // entries
        int(&mut pack, 1); // alpha
        for name in ["first", "second"] {
            string(&mut pack, name);
            for v in [0, 0, 2, 2, 0, 0, 2, 2] {
                int(&mut pack, v);
            }
        }
        int(&mut pack, png_bytes.len() as u32);
        pack.extend_from_slice(&png_bytes);
        let mut packs = std::iter::once(Ok(("not-on-disk.pack".into(), pack.into())));
        let wanted = HashSet::from(["first".to_owned()]);
        let (mut atlas, mut catalog) = build_atlas_and_catalog_from(
            &mut packs,
            &wanted,
            32,
            32,
            Path::new("nonexistent-cache-test-dir"),
        )?;
        assert_eq!(catalog.page_cache_stats().resident_pages, 1);
        let first = atlas.sprites["first"];
        atlas.reserve_height(32);
        let delta = catalog.append_missing(&mut atlas, &HashSet::from(["second".to_owned()]))?;
        assert_eq!(delta.patches.len(), 1);
        assert_eq!(delta.patches[0].rgba, vec![99; 16]);
        assert_eq!(catalog.page_cache_stats().hits, 1);
        assert_eq!(catalog.page_cache_stats().misses, 0);
        assert_eq!(atlas.sprites["first"], first);
        Ok(())
    }

    #[test]
    fn reserve_multiple_layers_and_reject_delta_atomically() {
        let mut atlas = empty_atlas(4, 4);
        atlas.layers = 2;
        atlas.rgba = [vec![11; 64], vec![22; 64]].concat();
        atlas.reserve_height(8);
        assert_eq!(&atlas.rgba[..64], &[11; 64]);
        assert_eq!(&atlas.rgba[64..128], &[0; 64]);
        assert_eq!(&atlas.rgba[128..192], &[22; 64]);
        assert_eq!(&atlas.rgba[192..], &[0; 64]);
        let original = atlas.rgba.clone();
        let delta = AtlasDelta {
            layers: 3,
            patches: vec![
                AtlasPatch {
                    layer: 0,
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                    rgba: vec![33; 4],
                },
                AtlasPatch {
                    layer: 1,
                    x: 4,
                    y: 0,
                    width: 1,
                    height: 1,
                    rgba: vec![44; 4],
                },
            ],
            ..Default::default()
        };
        assert!(atlas.apply_delta(&delta).is_err());
        assert_eq!(atlas.layers, 2);
        assert_eq!(atlas.rgba, original);
    }

    #[test]
    fn reserve_and_append_preserves_existing_uvs_and_source_pixels() -> Result<(), String> {
        let old = Sprite {
            layer: 0,
            ax: 0,
            ay: 0,
            w: 2,
            h: 2,
            off_x: 0,
            off_y: 0,
            orig_w: 2,
            orig_h: 2,
        };
        let mut atlas = Atlas {
            rgba: vec![0; 8 * 4 * 4],
            width: 8,
            height: 4,
            layers: 1,
            sprites: HashMap::from([("old".to_owned(), old)]),
            append_cursor: (3, 0, 3, 0),
        };
        atlas.rgba[0..8].copy_from_slice(&[11; 8]);
        atlas.reserve_height(8);
        assert_eq!(&atlas.rgba[0..8], &[11; 8]);
        let delta = AtlasDelta {
            sprites: vec![(
                "new".into(),
                Sprite {
                    layer: 0,
                    ax: 3,
                    ay: 0,
                    w: 2,
                    h: 2,
                    ..old
                },
            )],
            patches: vec![AtlasPatch {
                layer: 0,
                x: 3,
                y: 0,
                width: 2,
                height: 2,
                rgba: vec![50; 16],
            }],
            alpha: Vec::new(),
            layers: 1,
            cursor: (6, 0, 3, 0),
        };
        assert!(!atlas.apply_delta(&delta)?);
        assert_eq!(atlas.sprites["old"], old);
        assert_eq!(&atlas.rgba[0..8], &[11; 8]);
        assert_eq!(&atlas.rgba[12..20], &[50; 8]);
        assert_eq!(&atlas.rgba[8 * 4 + 12..8 * 4 + 20], &[50; 8]);
        let grow = AtlasDelta {
            sprites: vec![(
                "layer1".into(),
                Sprite {
                    layer: 1,
                    ax: 0,
                    ay: 0,
                    w: 2,
                    h: 2,
                    ..old
                },
            )],
            patches: vec![AtlasPatch {
                layer: 1,
                x: 0,
                y: 0,
                width: 2,
                height: 2,
                rgba: vec![80; 16],
            }],
            alpha: Vec::new(),
            layers: 2,
            cursor: (3, 0, 3, 1),
        };
        assert!(atlas.apply_delta(&grow)?);
        assert_eq!(atlas.layers, 2);
        assert_eq!(atlas.sprites["old"], old);
        assert_eq!(&atlas.rgba[(8 * 8 * 4)..(8 * 8 * 4 + 8)], &[80; 8]);
        Ok(())
    }

    #[test]
    fn gpu_delta_preserves_alpha_without_growing_rgba() -> Result<(), String> {
        let mut atlas = empty_atlas(70, 2);
        let mut full = atlas.clone();
        let mut alpha = StreamAlpha::default();
        let patch = |layer, x, y, a| AtlasPatch {
            layer,
            x,
            y,
            width: 3,
            height: 1,
            rgba: vec![0, 0, 0, a, 255, 255, 255, 0, 0, 0, 0, 1],
        };
        let delta = AtlasDelta {
            layers: 2,
            patches: vec![patch(0, 63, 0, 255), patch(1, 63, 1, 127)],
            ..Default::default()
        };
        assert!(atlas.apply_gpu_delta(&delta, &mut alpha)?);
        full.apply_delta(&delta)?;
        assert_eq!(atlas.rgba.len(), 70 * 2 * 4);
        assert_eq!(alpha.layers.len(), 1);
        for layer in 0..2 {
            for y in 0..2 {
                for x in 0..70 {
                    let i = ((layer * 2 + y) * 70 + x) as usize * 4 + 3;
                    assert_eq!(alpha.hit(&atlas, layer, x, y), full.rgba[i] != 0);
                }
            }
        }
        let delta = AtlasDelta {
            layers: 2,
            patches: vec![patch(1, 63, 1, 0)],
            ..Default::default()
        };
        assert!(!atlas.apply_gpu_delta(&delta, &mut alpha)?);
        assert!(!alpha.hit(&atlas, 1, 63, 1));
        assert!(alpha.hit(&atlas, 1, 65, 1));
        assert!(!alpha.hit(&atlas, 2, 0, 0));

        // the same answers once only the alpha is kept, also for the patches that follow
        let mut alpha = StreamAlpha::take_pixels(&mut full);
        assert!(full.rgba.is_empty());
        let delta = AtlasDelta {
            layers: 3,
            patches: vec![patch(0, 0, 0, 9), patch(2, 5, 1, 9)],
            ..Default::default()
        };
        assert!(full.apply_gpu_delta(&delta, &mut alpha)?);
        for (layer, x, y, hit) in [
            (0, 63, 0, true),
            (0, 64, 0, false),
            (0, 65, 0, true),
            (0, 0, 0, true),
            (1, 63, 1, true),
            (1, 62, 1, false),
            (2, 5, 1, true),
            (2, 6, 1, false),
        ] {
            assert_eq!(alpha.hit(&full, layer, x, y), hit, "{layer} {x} {y}");
        }
        Ok(())
    }

    #[test]
    fn packed_patch_alpha_lands_on_the_same_pixels() {
        // widths and columns on both sides of the 64-pixel words, over pixels already set
        for (x, width) in [
            (0, 64),
            (3, 61),
            (3, 62),
            (60, 130),
            (63, 1),
            (64, 200),
            (1, 255),
        ] {
            let mut atlas = empty_atlas(512, 4);
            let mut alpha = StreamAlpha::default();
            let patch = |x: u32, y, width: u32, height: u32, on: &dyn Fn(u32) -> bool| AtlasPatch {
                layer: 0,
                x,
                y,
                width,
                height,
                rgba: (0..width * height)
                    .flat_map(|i| [9, 9, 9, if on(i) { 7 } else { 0 }])
                    .collect(),
            };
            let on = |i: u32| i % 3 != 1;
            for (p, packed) in [
                (patch(0, 0, 512, 4, &|_| true), false),
                (patch(x, 1, width, 2, &on), true),
            ] {
                let mut delta = AtlasDelta {
                    layers: 1,
                    ..Default::default()
                };
                if packed {
                    delta.alpha.push(patch_alpha(&p));
                }
                delta.patches.push(p);
                atlas.apply_gpu_delta(&delta, &mut alpha).unwrap();
            }
            for py in 0..4 {
                for px in 0..512 {
                    let inside = (1..3).contains(&py) && (x..x + width).contains(&px);
                    let expected = !inside || on((py.max(1) - 1) * width + px.max(x) - x);
                    assert_eq!(
                        alpha.hit(&atlas, 0, px, py),
                        expected,
                        "{x}+{width}: {px},{py}"
                    );
                }
            }
        }
    }
}
