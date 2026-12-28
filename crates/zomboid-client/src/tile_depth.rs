//! Original 42.21 tile depth textures. CPU-side R8 rectangles, independent of the
//! GPU atlas packing so append-only uploads and full repacks share the cache.
//! TileDepthTexture.java:137-149,238-288; TilesetDepthTexture.java:82-104,142-155;
//! TileDepthModifier.java:18-42; TileDepthTextureAssignments.java:145-159.
use crate::byte_cache::ByteCache;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex, MutexGuard},
};
use zomboid_content::atlas::{decode_png, Sprite};

const TILE_W: usize = 128;
const TILE_H: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DepthPreset {
    Floor,
    WDoorFrame,
    NDoorFrame,
    WWall,
    NWall,
    NWWall,
    SEWall,
    WholeTile,
}

impl DepthPreset {
    pub const ALL: [Self; 8] = [
        Self::Floor,
        Self::WDoorFrame,
        Self::NDoorFrame,
        Self::WWall,
        Self::NWall,
        Self::NWWall,
        Self::SEWall,
        Self::WholeTile,
    ];
    fn source(self) -> (&'static str, usize) {
        match self {
            Self::Floor => ("preset_depthmaps_01", 0),
            Self::WDoorFrame => ("preset_depthmaps_01", 2),
            Self::NDoorFrame => ("preset_depthmaps_01", 3),
            Self::WWall => ("preset_depthmaps_01", 4),
            Self::NWall => ("preset_depthmaps_01", 5),
            Self::NWWall => ("preset_depthmaps_01", 6),
            Self::SEWall => ("preset_depthmaps_01", 7),
            Self::WholeTile => ("whole_tile", 0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CropKey {
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    ox: i32,
    oy: i32,
    ow: i32,
    oh: i32,
}

impl CropKey {
    fn new(sprite: &Sprite, offset: [i32; 2]) -> Self {
        Self {
            w: sprite.w,
            h: sprite.h,
            x: sprite.off_x,
            y: sprite.off_y,
            ox: offset[0],
            oy: offset[1],
            ow: sprite.orig_w,
            oh: sprite.orig_h,
        }
    }
}

struct Sheet {
    /// Blue (the depth) and alpha of each pixel.
    pixels: Vec<[u8; 2]>,
    width: usize,
    height: usize,
}

/// Decoded sheets that stay for the next page (96 MiB at most): the pages of a tileset come one after another.
const RESIDENT_SHEETS: usize = 8;

fn read_sheet(directories: &[PathBuf], name: &str) -> Result<Option<Sheet>, String> {
    // shortcut: a mod's sheet of a tileset the game also has hides the game's whole one (the original merges
    // them tile by tile); merge when a mod needs it
    let file = format!("DEPTH_{name}.png");
    let mut places = directories.iter().map(|d| d.join(&file));
    let path = places
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(&file));
    match std::fs::read(&path) {
        Ok(bytes) => {
            let (rgba, w, h) =
                decode_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            // Alpha distinguishes missing depth from a valid zero.
            Ok(Some(Sheet {
                pixels: rgba
                    .as_chunks()
                    .0
                    .iter()
                    .map(|[_, _, depth, alpha]| [*depth, *alpha])
                    .collect(),
                width: w as usize,
                height: h as usize,
            }))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// A `DepthAtlas` of several threads: a sheet is decoded outside its lock, once, whoever asks for it.
pub struct SharedDepthAtlas {
    atlas: Mutex<DepthAtlas>,
    reading: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl SharedDepthAtlas {
    pub fn new(atlas: DepthAtlas) -> Self {
        Self {
            atlas: Mutex::new(atlas),
            reading: Mutex::default(),
        }
    }

    pub fn lock(&self) -> Result<MutexGuard<'_, DepthAtlas>, String> {
        let atlas = self.atlas.lock();
        atlas.map_err(|_| "depth atlas lock poisoned".into())
    }

    /// Decodes what `pixels` and `preset_pixels` need of this sprite.
    pub fn read_ahead(&self, name: &str, preset: DepthPreset) -> Result<(), String> {
        loop {
            let Some(sheet) = self.lock()?.unread_sheet(name, preset)? else {
                return Ok(());
            };
            let gate = {
                let reading = self.reading.lock();
                let mut reading = reading.map_err(|_| "depth sheet lock poisoned")?;
                reading.entry(sheet.clone()).or_default().clone()
            };
            let _one = gate.lock().map_err(|_| "depth sheet lock poisoned")?;
            let directories = {
                let atlas = self.lock()?;
                if atlas.sheets.contains_key(&sheet) {
                    continue;
                }
                atlas.directories.clone()
            };
            let made = read_sheet(&directories, &sheet)?;
            let mut atlas = self.lock()?;
            atlas.keep_sheet(&sheet, made);
            // its tile, before another sheet pushes this one out
            atlas.unread_sheet(name, preset)?;
        }
    }
}

/// Lazy per-sheet decoding; cached R8 tiles and trimmed crops, including misses.
/// No game assets are generated or modified. Original map wins over assignment;
/// assignments are a single lookup, not recursively resolved.
pub struct DepthAtlas {
    /// Where the sheets are looked for, in order: the loaded mods' folders, then the game's
    directories: Vec<PathBuf>,
    assignments: HashMap<String, String>,
    sheets: HashMap<String, Option<Sheet>>,
    sheet_order: VecDeque<String>,
    sheet_bytes: usize,
    sheet_evictions: u64,
    tiles: ByteCache<(String, usize), Option<Arc<[u8]>>>,
    crops: ByteCache<(String, CropKey), Option<Arc<[u8]>>>,
}

/// Packing-independent request identity. A repack/growth changes atlas UVs,
/// never the actual trimmed source pixels.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct DepthKey {
    name: String,
    crop: CropKey,
    preset: DepthPreset,
}
#[derive(Clone, Debug)]
pub struct DepthRequest {
    key: DepthKey,
    sprite: Sprite,
}
impl DepthRequest {
    pub fn new(name: &str, sprite: Sprite, preset: DepthPreset) -> Self {
        Self {
            key: DepthKey {
                name: name.to_owned(),
                crop: CropKey::new(&sprite, [0, 0]),
                preset,
            },
            sprite,
        }
    }
}

type DepthPixels = Option<Arc<[u8]>>;
type DepthResult = Result<DepthPixels, String>;

/// One CPU worker owns all PNG decoding and crop caches. The render thread
/// sees only prepared R8 rectangles (including genuine missing-map results).
/// No unprepared texture may be confused with a known missing texture.
pub struct DepthWorker {
    send: mpsc::Sender<Vec<DepthRequest>>,
    receive: mpsc::Receiver<(DepthKey, DepthResult)>,
    pending: HashSet<DepthKey>,
    ready: HashMap<DepthKey, DepthResult>,
    cache_stats: Arc<std::sync::Mutex<[crate::byte_cache::CacheStats; 3]>>,
}
impl DepthWorker {
    pub fn new(root: &Path) -> Result<Self, String> {
        let mut loader = DepthAtlas::new(root)?;
        let (send, jobs) = mpsc::channel::<Vec<DepthRequest>>();
        let (results, receive) = mpsc::channel();
        let cache_stats = Arc::new(std::sync::Mutex::new(loader.cache_stats()));
        let worker_stats = cache_stats.clone();
        std::thread::Builder::new()
            .name("tile-depth-decode".into())
            .spawn(move || {
                while let Ok(mut batch) = jobs.recv() {
                    // Tiles of the same source sheet consecutively, avoiding
                    // eviction/re-decode within the small decoded sheet LRU.
                    let _t = zomboid_engine::perf::span("tile depth decode");
                    batch.sort_by(|a, b| a.key.name.cmp(&b.key.name));
                    for r in batch {
                        let result = loader
                            .pixels_shared(&r.key.name, &r.sprite, [0, 0])
                            .and_then(|p| {
                                if p.is_some() {
                                    Ok(p)
                                } else {
                                    loader.preset_shared(&r.sprite, r.key.preset)
                                }
                            });
                        if results.send((r.key, result)).is_err() {
                            return;
                        }
                    }
                    if let Ok(mut stats) = worker_stats.lock() {
                        *stats = loader.cache_stats();
                    }
                }
            })
            .map_err(|e| format!("depth worker spawn: {e}"))?;
        Ok(Self {
            send,
            receive,
            pending: HashSet::new(),
            ready: HashMap::new(),
            cache_stats,
        })
    }
    fn collect(&mut self, key: DepthKey, result: DepthResult) {
        self.pending.remove(&key);
        self.ready.insert(key, result);
    }
    pub fn poll(&mut self) -> Result<(), String> {
        loop {
            match self.receive.try_recv() {
                Ok((k, v)) => self.collect(k, v),
                Err(mpsc::TryRecvError::Empty) => return Ok(()),
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("depth worker disconnected".into())
                }
            }
        }
    }
    pub fn prepare(&mut self, requests: &[DepthRequest]) -> Result<bool, String> {
        self.poll()?;
        // Do not mark any unsent work pending if a cached decode error exists.
        for r in requests {
            if let Some(Err(e)) = self.ready.get(&r.key) {
                return Err(e.clone());
            }
        }
        let mut batch = Vec::new();
        let mut ready = true;
        for r in requests {
            if !self.ready.contains_key(&r.key) {
                ready = false;
                if self.pending.insert(r.key.clone()) {
                    batch.push(r.clone());
                }
            }
        }
        if !batch.is_empty() {
            self.send
                .send(batch)
                .map_err(|_| "depth worker disconnected")?;
        }
        Ok(ready)
    }
    /// Explicit initial/offline path only; no decode happens in the caller.
    pub fn wait(&mut self, requests: &[DepthRequest]) -> Result<(), String> {
        while !self.prepare(requests)? {
            let (key, result) = self
                .receive
                .recv()
                .map_err(|_| "depth worker disconnected")?;
            self.collect(key, result);
        }
        Ok(())
    }
    pub(crate) fn cache_stats(&self) -> [crate::byte_cache::CacheStats; 3] {
        self.cache_stats.lock().map(|s| *s).unwrap_or_default()
    }
    pub(crate) fn ready_bytes(&self) -> usize {
        self.ready
            .values()
            .filter_map(|r| r.as_ref().ok().and_then(|p| p.as_ref()))
            .map(|p| p.len())
            .sum()
    }
    // Preserve all current-scene rectangles (repack may need them) and
    // outstanding results. Old, unreferenced rectangles are reloadable.
    pub(crate) fn retain_resident(&mut self, requests: &[DepthRequest]) {
        let keys: HashSet<_> = requests.iter().map(|r| &r.key).collect();
        self.ready
            .retain(|k, _| keys.contains(k) || self.pending.contains(k));
    }
    pub fn get(&self, request: &DepthRequest) -> Result<DepthPixels, String> {
        self.ready
            .get(&request.key)
            .ok_or("unprepared depth rectangle")?
            .clone()
    }
}

impl DepthAtlas {
    pub fn new(root: &Path) -> Result<Self, String> {
        let media = root.join("media");
        let path = media.join("tileDepthTextureAssignments.txt");
        let mut assignments = match std::fs::read_to_string(&path) {
            Ok(s) => parse_assignments(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        // TileDepthTextureAssignmentManager.init and TileDepthTextureManager.init: a mod's own come before the game's,
        // the first loaded mod's before the next one's
        let mods = zomboid_engine::zombie::modding::loaded_mods::of(root);
        let mut directories = Vec::new();
        for m in &mods.mods {
            let media = Path::new(&m.common_dir).join("media");
            if media.join("tileGeometry.txt").is_file() {
                directories.push(media.join("depthmaps"));
            }
        }
        directories.push(media.join("depthmaps"));
        for m in mods.mods.iter().rev() {
            let path = Path::new(&m.common_dir).join("media/tileDepthTextureAssignments.txt");
            if let Ok(s) = std::fs::read_to_string(&path) {
                match parse_assignments(&s) {
                    Ok(of_mod) => assignments.extend(of_mod),
                    Err(e) => log::warn!("{}: {e}", path.display()),
                }
            }
        }
        Ok(Self {
            directories,
            assignments,
            sheets: HashMap::new(),
            sheet_order: VecDeque::new(),
            sheet_bytes: 0,
            sheet_evictions: 0,
            tiles: ByteCache::new(64 * 1024 * 1024, 16384),
            // a page on the video card is not cropped again: 145 hits of 5291 in a town
            crops: ByteCache::new(4 * 1024 * 1024, 32768),
        })
    }

    pub(crate) fn cache_stats(&self) -> [crate::byte_cache::CacheStats; 3] {
        [
            crate::byte_cache::CacheStats {
                bytes: self.sheet_bytes,
                budget: 96 * 1024 * 1024,
                entries: self.sheets.len(),
                evictions: self.sheet_evictions,
                ..Default::default()
            },
            self.tiles.stats(),
            self.crops.stats(),
        ]
    }

    /// Original sprite-specific map or assigned map, without a guessed fallback.
    /// Returns tightly packed R8 bytes of exactly sprite.w * sprite.h.
    pub fn pixels(&mut self, name: &str, sprite: &Sprite) -> Result<Option<Vec<u8>>, String> {
        self.pixels_with_offset(name, sprite, [0, 0])
    }

    /// Static tiles normally have soffX/Y=0; explicit offsets are supported for
    /// attached sprites. Unit sprite scale only (ordinary 2x world tiles).
    pub fn pixels_with_offset(
        &mut self,
        name: &str,
        sprite: &Sprite,
        offset: [i32; 2],
    ) -> Result<Option<Vec<u8>>, String> {
        Ok(self
            .pixels_shared(name, sprite, offset)?
            .map(|p| p.to_vec()))
    }

    fn pixels_shared(
        &mut self,
        name: &str,
        sprite: &Sprite,
        offset: [i32; 2],
    ) -> Result<DepthPixels, String> {
        let key = (name.to_owned(), CropKey::new(sprite, offset));
        if let Some(v) = self.crops.get(&key) {
            return Ok(v.clone());
        }
        let tile = self.assigned_tile(name)?;
        let result = tile
            .map(|t| crop(&t, key.1))
            .transpose()?
            .map(Arc::<[u8]>::from);
        let bytes = key.0.capacity() + result.as_ref().map_or(0, |v| v.len());
        self.crops.insert(key, result.clone(), bytes);
        Ok(result)
    }

    /// Full original R8 depth tile, including its untrimmed coordinates.
    /// A parent's assigned map cannot be reconstructed from the crop of
    /// its color sprite: an attachment may extend outside that crop.
    /// No preset fallback here; IsoSprite tests nonempty depthTexture.
    pub fn assigned_tile(&mut self, name: &str) -> Result<Option<Arc<[u8]>>, String> {
        if let Some(tile) = self.named_tile(name)? {
            return Ok(Some(tile));
        }
        if let Some(other) = self.assignments.get(name).cloned() {
            return self.named_tile(&other);
        }
        Ok(None)
    }

    /// Choose fallback based on actual tile flags/render layer in caller.
    pub fn preset_pixels(
        &mut self,
        sprite: &Sprite,
        preset: DepthPreset,
    ) -> Result<Option<Vec<u8>>, String> {
        Ok(self.preset_shared(sprite, preset)?.map(|p| p.to_vec()))
    }

    /// Original whole preset map for TileSeamModifier's independent UVs.
    pub fn preset_tile(&mut self, preset: DepthPreset) -> Result<Option<Arc<[u8]>>, String> {
        let (sheet, index) = preset.source();
        self.tile(sheet, index)
    }

    fn preset_shared(
        &mut self,
        sprite: &Sprite,
        preset: DepthPreset,
    ) -> Result<DepthPixels, String> {
        let (sheet, index) = preset.source();
        let key = (
            format!("__preset_{sheet}_{index}"),
            CropKey::new(sprite, [0, 0]),
        );
        if let Some(v) = self.crops.get(&key) {
            return Ok(v.clone());
        }
        let result = self
            .tile(sheet, index)?
            .map(|t| crop(&t, key.1))
            .transpose()?
            .map(Arc::<[u8]>::from);
        let bytes = key.0.capacity() + result.as_ref().map_or(0, |v| v.len());
        self.crops.insert(key, result.clone(), bytes);
        Ok(result)
    }

    fn named_tile(&mut self, name: &str) -> Result<Option<Arc<[u8]>>, String> {
        let Some((sheet, index)) = name.rsplit_once('_') else {
            return Ok(None);
        };
        let Ok(index) = index.parse::<usize>() else {
            return Ok(None);
        };
        self.tile(sheet, index)
    }

    fn keep_sheet(&mut self, name: &str, sheet: Option<Sheet>) {
        if self.sheets.contains_key(name) {
            return;
        }
        if let Some(s) = sheet.as_ref() {
            self.sheet_bytes += s.pixels.capacity() * 2;
        } else if self.sheets.len() >= 4096 {
            if let Some(key) = self
                .sheets
                .iter()
                .find(|(_, v)| v.is_none())
                .map(|(k, _)| k.clone())
            {
                self.sheets.remove(&key);
            }
        }
        self.sheets.insert(name.to_owned(), sheet);
    }

    /// The sheet `pixels` or, after it, `preset_pixels` would read from disk next for this sprite (None: neither reads).
    fn unread_sheet(&mut self, name: &str, preset: DepthPreset) -> Result<Option<String>, String> {
        let named = |name: &str| {
            let (sheet, index) = name.rsplit_once('_')?;
            Some((sheet.to_owned(), index.parse::<usize>().ok()?))
        };
        let assigned = self.assignments.get(name).and_then(|n| named(n));
        let (sheet, index) = preset.source();
        let places = [named(name), assigned, Some((sheet.to_owned(), index))];
        for (sheet, index) in places.into_iter().flatten() {
            if sheet.is_empty() || sheet.contains('/') || sheet.contains('\\') || index >= 512 {
                continue;
            }
            let key = (sheet, index);
            if self.tiles.get(&key).is_none() && !self.sheets.contains_key(&key.0) {
                return Ok(Some(key.0));
            }
            if self.tile(&key.0, index)?.is_some() {
                break;
            }
        }
        Ok(None)
    }

    fn tile(&mut self, name: &str, index: usize) -> Result<Option<Arc<[u8]>>, String> {
        // Names are tileset identifiers, never arbitrary file paths.
        if name.is_empty() || name.contains('/') || name.contains('\\') || index >= 512 {
            return Ok(None);
        }
        let key = (name.to_owned(), index);
        if let Some(tile) = self.tiles.get(&key) {
            return Ok(tile.clone());
        }
        if !self.sheets.contains_key(name) {
            let sheet = read_sheet(&self.directories, name)?;
            self.keep_sheet(name, sheet);
        }
        // Keep only a few decoded sheets resident. Missing-sheet entries
        // are tiny and retained, and tile/crop bytes remain reusable across repacks.
        if self.sheets.get(name).is_some_and(Option::is_some) {
            self.sheet_order.retain(|s| s != name);
            self.sheet_order.push_back(name.to_owned());
        }
        let result = self
            .sheets
            .get(name)
            .and_then(Option::as_ref)
            .and_then(|s| extract(s, name, index))
            .map(Arc::<[u8]>::from);
        while self.sheet_order.len() > RESIDENT_SHEETS || self.sheet_bytes > 96 * 1024 * 1024 {
            let Some(old) = self.sheet_order.pop_front() else {
                break;
            };
            if let Some(Some(sheet)) = self.sheets.remove(&old) {
                self.sheet_bytes -= sheet.pixels.capacity() * 2;
                self.sheet_evictions += 1;
            }
        }
        let bytes = key.0.capacity() + result.as_ref().map_or(0, |v| v.len());
        self.tiles.insert(key, result.clone(), bytes);
        Ok(result)
    }
}

fn parse_assignments(s: &str) -> Result<HashMap<String, String>, String> {
    // Actual file is one flat ScriptParser block (VERSION=1 plus assignments).
    let root = zomboid_engine::zombie::scripting::script_parser::parse(s);
    let block = root
        .children
        .first()
        .ok_or("tileDepthTextureAssignments: missing block")?;
    let version = block.get_value("VERSION").map(|v| v.get_value().trim());
    if version != Some("1") {
        return Err("tileDepthTextureAssignments: unsupported VERSION".into());
    }
    let mut result = HashMap::new();
    for v in &block.values {
        let a = v.get_key().trim();
        let b = v.get_value().trim();
        if a != "VERSION" && !a.is_empty() && !b.is_empty() && a != b {
            result.insert(a.to_owned(), b.to_owned());
        }
    }
    Ok(result)
}

fn extract(s: &Sheet, name: &str, index: usize) -> Option<Vec<u8>> {
    // TilesetDepthTextures.createTileset uses 8 columns; whole_tile and
    // billboard special cases use one. Original atlas never compacts indices.
    let cols = if name == "whole_tile" || name == "billboard" {
        1
    } else {
        8
    };
    let left = index % cols * TILE_W;
    let top = index / cols * TILE_H;
    if left + TILE_W > s.width || top + TILE_H > s.height {
        return None;
    }
    let mut out = vec![0; TILE_W * TILE_H];
    let mut valid = false;
    for y in 0..TILE_H {
        for x in 0..TILE_W {
            let [depth, alpha] = s.pixels[(top + y) * s.width + left + x];
            if alpha == 0 {
                continue;
            }
            valid = true;
            let mut p = f32::from(depth) / 255.;
            if y < 64 && !name.starts_with("roofs_") {
                // TileGeometryUtils.calcMatricesForSquare/normalizedDepthOnPlane
                // for the horizontal plane Y=2.44949: algebraically independent
                // of X, 0.5-(y+0.5)/128 plus original 3/255 push-down. Analytic
                // evaluation (not JOML ray/unproject); sub-ULP differences possible.
                let clamp = 0.5 - (y as f32 + 0.5) / 128. + 0.011764706;
                p = p.max(clamp);
            }
            out[y * TILE_W + x] = ((p.min(1.) * 255.).floor() as u8).max(1);
        }
    }
    valid.then_some(out)
}

fn crop(tile: &[u8], key: CropKey) -> Result<Vec<u8>, String> {
    if key.w <= 0 || key.h <= 0 {
        return Err("invalid sprite size for depth crop".into());
    }
    let w = key.w as usize;
    let h = key.h as usize;
    // TileDepthModifier clamps the two UV endpoints and interpolates across
    // the existing quad, rather than clipping its geometry. Nearest sampling
    // at destination pixel centers reproduces that mapping for ordinary 2x.
    let x0 = (key.x as f32 + key.ox as f32).max(0.);
    let y0 = (key.y as f32 + key.oy as f32).max(0.);
    let x1 = (key.x as f32 + key.ox as f32 + key.w as f32).min(TILE_W as f32);
    let y1 = (key.y as f32 + key.oy as f32 + key.h as f32).min(TILE_H as f32);
    let mut result = vec![0; w.checked_mul(h).ok_or("depth crop size overflow")?];
    for y in 0..h {
        let sy = (y0 + (y as f32 + 0.5) * (y1 - y0) / h as f32)
            .floor()
            .clamp(0., (TILE_H - 1) as f32) as usize;
        for x in 0..w {
            let sx = (x0 + (x as f32 + 0.5) * (x1 - x0) / w as f32)
                .floor()
                .clamp(0., (TILE_W - 1) as f32) as usize;
            result[y * w + x] = tile[sy * TILE_W + sx];
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valid_zero_is_one_and_empty_is_zero_with_upper_floor_clamp() {
        let mut s = Sheet {
            width: 128,
            height: 256,
            pixels: vec![[0; 2]; 128 * 256],
        };
        s.pixels[0][1] = 255;
        s.pixels[64 * 128][1] = 255;
        let p = extract(&s, "furniture", 0).unwrap();
        assert!(p[0] > 120);
        assert_eq!(p[1], 0);
        assert_eq!(p[64 * 128], 1);
        assert_eq!(extract(&s, "roofs_test", 0).unwrap()[0], 1);
        assert!(extract(&s, "furniture", 1).is_none());
    }
    #[test]
    fn crop_respects_original_trim_offset() {
        let mut tile = vec![0; 128 * 256];
        tile[200 * 128 + 30] = 17;
        tile[200 * 128 + 31] = 19;
        let k = CropKey {
            w: 2,
            h: 1,
            x: 30,
            y: 200,
            ox: 0,
            oy: 0,
            ow: 128,
            oh: 256,
        };
        assert_eq!(crop(&tile, k).unwrap(), vec![17, 19]);
        assert_eq!(crop(&tile, CropKey { ox: 1, ..k }).unwrap(), vec![19, 0]);
    }
    #[test]
    fn assignments_parse_original_flat_format() {
        let a = parse_assignments(
            "tileDepthTextureAssignments { VERSION = 1, foo_1 = bar_2, foo_2 = foo_2, }",
        )
        .unwrap();
        assert_eq!(a.get("foo_1").map(String::as_str), Some("bar_2"));
        assert!(!a.contains_key("foo_2"));
    }
    #[test]
    fn worker_pending_is_not_missing_and_repacking_reuses_result() {
        // Nonexistent directory produces genuine missing original and
        // preset sheets, without generating or touching any game asset.
        let root =
            std::env::temp_dir().join(format!("deadoxide-depth-missing-{}", std::process::id()));
        let mut worker = DepthWorker::new(&root).unwrap();
        let sprite = Sprite {
            layer: 0,
            ax: 1,
            ay: 2,
            w: 2,
            h: 3,
            off_x: 0,
            off_y: 0,
            orig_w: 128,
            orig_h: 256,
        };
        let request = DepthRequest::new("nonexistent_0", sprite, DepthPreset::Floor);
        assert!(worker.get(&request).is_err());
        assert!(!worker.prepare(std::slice::from_ref(&request)).unwrap());
        worker.wait(std::slice::from_ref(&request)).unwrap();
        assert!(worker.get(&request).unwrap().is_none());
        let repack = DepthRequest::new(
            "nonexistent_0",
            Sprite {
                layer: 5,
                ax: 100,
                ay: 90,
                ..sprite
            },
            DepthPreset::Floor,
        );
        assert!(worker.prepare(std::slice::from_ref(&repack)).unwrap());
        assert!(worker.get(&repack).unwrap().is_none());
        let changed = DepthRequest::new("nonexistent_0", sprite, DepthPreset::WWall);
        assert!(worker.get(&changed).is_err());
        assert!(!worker.prepare(std::slice::from_ref(&changed)).unwrap());
        worker.wait(&[changed]).unwrap();
    }
}
