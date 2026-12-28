//! zombie.worldMap.ImagePyramid: a picture of the map cut into 256-pixel tiles at several scales (`<z>/tile<x>x<y>.png`
//! in a zip, plus `pyramid.txt`), and the cache of the tiles a world map has asked for.
//!
//! The tile textures are named, not loaded here: a ready tile's `texture_path` is `@zip@/<zip>!/<entry>`, which the
//! UI renderer's image cache reads from the zip when it first draws it. Loading keeps the original's queues and
//! states (`getTexture` queues a request; `checkLoadingQueue` turns it into a file task; the file system's async
//! update finishes it into `queueRender`; `checkQueue` makes at most 5 textures ready per frame; `endFrame` cancels
//! loads no longer required). The file task itself (FileTask_LoadImagePyramidTexture, a PNG decode on the file
//! system's thread) is `finish_file_tasks`, which only checks the entry: the decode happens where the pixels are used.
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;

use crate::zombie::core::math::pz_math;

/// ImagePyramid.TILE_SIZE
pub const TILE_SIZE: i32 = 256;
/// GL_CLAMP_TO_EDGE, GL_REPEAT, GL_LINEAR, GL_NEAREST
const GL_CLAMP_TO_EDGE: i32 = 33071;
const GL_REPEAT: i32 = 10497;
const GL_LINEAR: i32 = 9729;
const GL_NEAREST: i32 = 9728;

/// The bytes of a pyramid tile's texture path, `@zip@/<zip>!/<entry>` (what FileTask_LoadImagePyramidTexture reads
/// from the zip); None for another path or a missing entry.
pub fn zip_texture_bytes(path: &str) -> Option<Vec<u8>> {
    let rest = path.strip_prefix("@zip@/")?;
    let (zip_file, entry) = rest.rsplit_once("!/")?;
    let file = std::fs::File::open(zip_file).ok()?;
    let mut z = zip::ZipArchive::new(file).ok()?;
    let mut f = z.by_name(entry).ok()?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// zombie.worldMap.ImagePyramid.TextureState
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureState {
    Init,
    Loading,
    Cancelled,
    Ready,
}

/// zombie.worldMap.ImagePyramid.PyramidTexture
#[derive(Clone, Debug)]
pub struct PyramidTexture {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub key: String,
    request_number: i32,
    required_this_frame: bool,
    pub state: TextureState,
    /// The TextureID: the zip entry's texture path, set when it is first made ready.
    pub texture_path: Option<String>,
}

impl PyramidTexture {
    /// zombie.worldMap.ImagePyramid.PyramidTexture.isReady
    pub fn is_ready(&self) -> bool {
        self.state == TextureState::Ready
    }
}

/// zombie.worldMap.ImagePyramid
#[derive(Debug)]
pub struct ImagePyramid {
    zip_file: Option<String>,
    /// The zip's entry names (FileSystems.newFileSystem over the zip: `Files.exists`); None when it did not open.
    zip_entries: Option<HashSet<String>>,
    textures: HashMap<String, PyramidTexture>,
    missing: HashSet<String>,
    /// fileTasks: key -> zip entry of the load in flight
    file_tasks: HashMap<String, String>,
    request_number: i32,
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
    image_width: i32,
    image_height: i32,
    resolution: f32,
    clamp_s: i32,
    clamp_t: i32,
    min_filter: i32,
    mag_filter: i32,
    min_z: i32,
    max_z: i32,
    max_textures: i32,
    textures_loaded_this_frame: i32,
    queue_loading: VecDeque<(String, String)>,
    queue_render: VecDeque<(String, bool)>,
    queue_cancel: VecDeque<String>,
}

/// ImagePyramid.maxRequestNumber: `Core.debug ? 10000 : Integer.MAX_VALUE` (the `>=` checks are `==` of an int)
const MAX_REQUEST_NUMBER: i32 = i32::MAX;

/// zombie.worldMap.ImagePyramid.getKey: `String.format("%dx%dx%d", x, y, z)`
fn get_key(x: i32, y: i32, z: i32) -> String {
    format!("{x}x{y}x{z}")
}

/// The zip entry of a tile: `zipFs.getPath(String.valueOf(z), "tile%dx%d.png")`.
fn tile_entry(x: i32, y: i32, z: i32) -> String {
    format!("{z}/tile{x}x{y}.png")
}

impl Default for ImagePyramid {
    /// The field initialisers.
    fn default() -> Self {
        ImagePyramid {
            zip_file: None,
            zip_entries: None,
            textures: HashMap::new(),
            missing: HashSet::new(),
            file_tasks: HashMap::new(),
            request_number: 0,
            min_x: 0,
            min_y: 0,
            max_x: 0,
            max_y: 0,
            image_width: -1,
            image_height: -1,
            resolution: 1.0,
            clamp_s: GL_CLAMP_TO_EDGE,
            clamp_t: GL_CLAMP_TO_EDGE,
            min_filter: GL_LINEAR,
            mag_filter: GL_NEAREST,
            min_z: 0,
            max_z: 0,
            max_textures: 100,
            textures_loaded_this_frame: 0,
            queue_loading: VecDeque::new(),
            queue_render: VecDeque::new(),
            queue_cancel: VecDeque::new(),
        }
    }
}

impl ImagePyramid {
    /// zombie.worldMap.ImagePyramid.setZipFile: open the zip, read `pyramid.txt`, derive the image size and
    /// resolution, and the z range from the zip's top-level directories (non-numeric ones count as -1).
    pub fn set_zip_file(&mut self, zip_file: &str) {
        self.zip_file = Some(zip_file.to_owned());
        let opened = std::fs::File::open(zip_file)
            .ok()
            .and_then(|f| zip::ZipArchive::new(f).ok());
        let mut info = None;
        self.zip_entries = opened.map(|mut z| {
            let names: HashSet<String> = z.file_names().map(str::to_owned).collect();
            if let Ok(mut f) = z.by_name("pyramid.txt") {
                let mut s = String::new();
                if f.read_to_string(&mut s).is_ok() {
                    info = Some(s);
                }
            }
            names
        });
        if let Some(text) = info {
            self.read_info_file(&text);
        }
        if self.image_width == -1 {
            self.image_width = self.max_x - self.min_x;
            self.image_height = self.max_y - self.min_y;
        }
        self.resolution = (self.max_x - self.min_x) as f32 / self.image_width as f32;
        self.min_z = i32::MAX;
        self.max_z = i32::MIN;
        if let Some(entries) = &self.zip_entries {
            // Files.newDirectoryStream(zipFs.getPath("/")): the top-level directories
            let mut dirs: Vec<&str> = entries
                .iter()
                .filter_map(|n| n.split_once('/').map(|(d, _)| d))
                .collect();
            dirs.sort_unstable();
            dirs.dedup();
            for d in dirs {
                let z = pz_math::try_parse_int(Some(d), -1);
                self.min_z = self.min_z.min(z);
                self.max_z = self.max_z.max(z);
            }
        }
    }

    /// zombie.worldMap.ImagePyramid.readInfoFile: the `key=value` lines of `pyramid.txt` (BufferedReader.readLine:
    /// `\n`, `\r` or `\r\n` end a line).
    fn read_info_file(&mut self, text: &str) {
        let gl_clamp = |v: &str, old: i32| {
            if v.eq_ignore_ascii_case("clamp_to_edge") {
                GL_CLAMP_TO_EDGE
            } else if v.eq_ignore_ascii_case("repeat") {
                GL_REPEAT
            } else {
                old
            }
        };
        let gl_filter = |v: &str, old: i32| {
            if v.eq_ignore_ascii_case("linear") {
                GL_LINEAR
            } else if v.eq_ignore_ascii_case("nearest") {
                GL_NEAREST
            } else {
                old
            }
        };
        let java_trim = |s: &str| s.trim_matches(|c: char| c <= ' ').to_owned();
        for line in text.split('\n').flat_map(|l| l.split('\r')) {
            if let Some(v) = line.strip_prefix("bounds=") {
                let ss: Vec<&str> = v.split(' ').collect();
                if ss.len() == 4 {
                    self.min_x = pz_math::try_parse_int(Some(ss[0]), -1);
                    self.min_y = pz_math::try_parse_int(Some(ss[1]), -1);
                    self.max_x = pz_math::try_parse_int(Some(ss[2]), -1);
                    self.max_y = pz_math::try_parse_int(Some(ss[3]), -1);
                }
            } else if let Some(v) = line.strip_prefix("clampS=") {
                self.clamp_s = gl_clamp(&java_trim(v), self.clamp_s);
            } else if let Some(v) = line.strip_prefix("clampT=") {
                self.clamp_t = gl_clamp(&java_trim(v), self.clamp_t);
            } else if let Some(v) = line.strip_prefix("minFilter=") {
                self.min_filter = gl_filter(&java_trim(v), self.min_filter);
            } else if let Some(v) = line.strip_prefix("magFilter=") {
                self.mag_filter = gl_filter(&java_trim(v), self.mag_filter);
            } else if let Some(v) = line.strip_prefix("imageSize=") {
                let ss: Vec<&str> = v.split(' ').collect();
                if ss.len() == 2 {
                    self.image_width = pz_math::try_parse_int(Some(ss[0]), -1);
                    self.image_height = pz_math::try_parse_int(Some(ss[1]), -1);
                }
            } else if let Some(v) = line.strip_prefix("resolution=") {
                self.resolution = pz_math::try_parse_float(Some(v), 1.0);
            }
        }
    }

    /// zombie.worldMap.ImagePyramid.isValidTile
    pub fn is_valid_tile(&self, x: i32, y: i32, z: i32) -> bool {
        if z < self.min_z || z > self.max_z {
            false
        } else if x >= 0 && y >= 0 {
            let w = self.image_width / (1i32.wrapping_shl(z as u32));
            let h = self.image_height / (1i32.wrapping_shl(z as u32));
            x <= w / TILE_SIZE && y <= h / TILE_SIZE
        } else {
            false
        }
    }

    fn bump_request(&mut self) -> i32 {
        let n = self.request_number;
        self.request_number = self.request_number.wrapping_add(1);
        n
    }

    /// zombie.worldMap.ImagePyramid.getTexture: the tile's cache entry (asking for its load when not ready), None
    /// for an invalid or missing tile or a full cache.
    pub fn get_texture(&mut self, x: i32, y: i32, z: i32) -> Option<&PyramidTexture> {
        self.check_queue();
        if !self.is_valid_tile(x, y, z) {
            return None;
        }
        let key = get_key(x, y, z);
        if self.textures.contains_key(&key) {
            let n = self.bump_request();
            let start = {
                let t = self.textures.get_mut(&key)?;
                t.request_number = n;
                t.required_this_frame = true;
                !t.is_ready() && matches!(t.state, TextureState::Init | TextureState::Cancelled)
            };
            if self.request_number == MAX_REQUEST_NUMBER {
                self.reset_request_numbers();
            }
            if start {
                self.start_loading_from_zip(&key, tile_entry(x, y, z));
            }
            return self.textures.get(&key);
        }
        if self.missing.contains(&key) {
            return None;
        }
        if self.zip_file.is_some() {
            let entry = tile_entry(x, y, z);
            let exists = self.zip_entries.as_ref()?.contains(&entry);
            if !exists {
                self.missing.insert(key);
                return None;
            }
            let key = self.check_texture_cache(x, y, z, key)?;
            self.start_loading_from_zip(&key, entry);
            return self.textures.get(&key);
        }
        None
    }

    /// zombie.worldMap.ImagePyramid.startLoadingFromZip
    fn start_loading_from_zip(&mut self, key: &str, entry: String) {
        if let Some(t) = self.textures.get_mut(key) {
            if t.state != TextureState::Loading {
                t.state = TextureState::Loading;
                self.queue_loading.push_back((key.to_owned(), entry));
            }
        }
    }

    /// zombie.worldMap.ImagePyramid.checkCancelQueue (cancelFileTask: the task leaves `fileTasks`)
    pub fn check_cancel_queue(&mut self) {
        while let Some(key) = self.queue_cancel.pop_front() {
            self.file_tasks.remove(&key);
        }
    }

    /// zombie.worldMap.ImagePyramid.checkLoadingQueue: each request becomes the key's file task (an older one is
    /// cancelled).
    pub fn check_loading_queue(&mut self) {
        while let Some((key, entry)) = self.queue_loading.pop_front() {
            self.file_tasks.insert(key, entry);
        }
    }

    /// The file system's async update for this pyramid's tasks: FileTask_LoadImagePyramidTexture.call and
    /// onFileTaskFinished (the result goes to `queueRender`; a failed read is a null ImageData).
    pub fn finish_file_tasks(&mut self) {
        let mut done: Vec<(String, String)> = self.file_tasks.drain().collect();
        done.sort();
        for (key, entry) in done {
            let ok = self
                .zip_entries
                .as_ref()
                .is_some_and(|e| e.contains(&entry));
            self.queue_render.push_back((key, ok));
        }
    }

    /// zombie.worldMap.ImagePyramid.getReadyTexture
    fn get_ready_texture(&mut self, x: i32, y: i32, z: i32) -> Option<String> {
        self.check_queue();
        let key = get_key(x, y, z);
        let ready = self.textures.get(&key).map(PyramidTexture::is_ready)?;
        if !ready {
            return None;
        }
        let n = self.bump_request();
        if let Some(t) = self.textures.get_mut(&key) {
            t.request_number = n;
            t.required_this_frame = true;
        }
        if self.request_number == MAX_REQUEST_NUMBER {
            self.reset_request_numbers();
        }
        Some(key)
    }

    /// zombie.worldMap.ImagePyramid.getLowerResTexture: the first ready tile covering (x, y) at a coarser level,
    /// else the coarsest level's tile (asked for), if ready. Returns its key.
    pub fn get_lower_res_texture(&mut self, x: i32, y: i32, z: i32) -> Option<String> {
        let mut div = 2i32;
        let mut z1 = z + 1;
        while z1 <= self.max_z {
            let x1 = pz_math::fastfloor(x as f32 / div as f32);
            let y1 = pz_math::fastfloor(y as f32 / div as f32);
            if let Some(key) = self.get_ready_texture(x1, y1, z1) {
                return Some(key);
            }
            div = div.wrapping_mul(2);
            z1 += 1;
        }
        div /= 2;
        let x1 = pz_math::fastfloor(x as f32 / div as f32);
        let y1 = pz_math::fastfloor(y as f32 / div as f32);
        if self.is_valid_tile(x1, y1, self.max_z) {
            let max_z = self.max_z;
            if let Some(t) = self.get_texture(x1, y1, max_z) {
                if t.is_ready() {
                    return Some(t.key.clone());
                }
            }
        }
        None
    }

    /// A cache entry by key.
    pub fn texture(&self, key: &str) -> Option<&PyramidTexture> {
        self.textures.get(key)
    }

    pub fn get_min_filter(&self) -> i32 {
        self.min_filter
    }
    pub fn get_mag_filter(&self) -> i32 {
        self.mag_filter
    }
    pub fn get_clamp_s(&self) -> i32 {
        self.clamp_s
    }
    pub fn get_clamp_t(&self) -> i32 {
        self.clamp_t
    }
    pub fn get_min_x(&self) -> i32 {
        self.min_x
    }
    pub fn get_max_x(&self) -> i32 {
        self.max_x
    }
    pub fn get_min_y(&self) -> i32 {
        self.min_y
    }
    pub fn get_max_y(&self) -> i32 {
        self.max_y
    }
    pub fn get_min_z(&self) -> i32 {
        self.min_z
    }
    pub fn get_max_z(&self) -> i32 {
        self.max_z
    }
    pub fn get_resolution(&self) -> f32 {
        self.resolution
    }

    /// zombie.worldMap.ImagePyramid.startFrame
    pub fn start_frame(&mut self) {
        self.textures_loaded_this_frame = 0;
        for t in self.textures.values_mut() {
            t.required_this_frame = false;
        }
    }

    /// zombie.worldMap.ImagePyramid.calculateMetersPerTile
    pub fn calculate_meters_per_tile(&self, z: i32) -> f64 {
        let original_full_res_image_width = (f64::from(self.image_width) / 16.0).ceil() * 16.0;
        let fudge = original_full_res_image_width / f64::from(self.image_width);
        let mut scaled_down_image_width =
            original_full_res_image_width / f64::from(1i32.wrapping_shl(z as u32));
        scaled_down_image_width = f64::from(scaled_down_image_width as i32);
        let resolution = fudge * f64::from(self.max_x - self.min_x) / scaled_down_image_width;
        256.0 * resolution
    }

    /// zombie.worldMap.ImagePyramid.calculateTilesCoveringCellF: the first and last tile (x, y) of a map cell, `None`
    /// when the images do not reach it
    fn calculate_tiles_covering_cell_f(
        &self,
        cell_x: i32,
        cell_y: i32,
        meters_per_tile: f32,
    ) -> Option<[i32; 4]> {
        let clip = |v, cell: i32| pz_math::clamp_i32(v, cell * 256, (cell + 1) * 256);
        if clip(self.min_x, cell_x) == clip(self.max_x, cell_x)
            || clip(self.min_y, cell_y) == clip(self.max_y, cell_y)
        {
            return None;
        }
        let tile =
            |cell: i32, min: i32| pz_math::fastfloor((cell * 256 - min) as f32 / meters_per_tile);
        Some([
            tile(cell_x, self.min_x),
            tile(cell_y, self.min_y),
            tile(cell_x + 1, self.min_x),
            tile(cell_y + 1, self.min_y),
        ])
    }

    /// zombie.worldMap.ImagePyramid.calculateTilesCoveringCell
    pub fn calculate_tiles_covering_cell(
        &self,
        cell_x: i32,
        cell_y: i32,
        ptz: i32,
    ) -> Option<[i32; 4]> {
        let meters_per_tile = self.calculate_meters_per_tile(ptz) as f32;
        self.calculate_tiles_covering_cell_f(cell_x, cell_y, meters_per_tile)
    }

    /// zombie.worldMap.ImagePyramid.calculateRequiredTilesForCells: calculateRequiredTiles over the tiles that cover
    /// those map cells
    pub fn calculate_required_tiles_for_cells(&mut self, cells_xy: &[i32], ptz: i32) {
        let mut tiles = Vec::new();
        if ptz < self.max_z {
            for cell in cells_xy.as_chunks::<2>().0 {
                if let Some([x1, y1, x2, y2]) =
                    self.calculate_tiles_covering_cell(cell[0], cell[1], ptz)
                {
                    for pty in y1..=y2 {
                        for ptx in x1..=x2 {
                            tiles.extend([ptx, pty]);
                        }
                    }
                }
            }
        }
        self.calculate_required_tiles(&tiles, ptz);
    }

    /// zombie.worldMap.ImagePyramid.calculateRequiredTiles: marks the cached tiles of `rasterize_xy` at `ptz` as
    /// required and raises maxTextures to hold them and the coarsest level.
    pub fn calculate_required_tiles(&mut self, rasterize_xy: &[i32], ptz: i32) {
        let mut required: HashSet<String> = HashSet::new();
        if ptz < self.max_z {
            let mut i = 0;
            while i + 1 < rasterize_xy.len() {
                let (ptx, pty) = (rasterize_xy[i], rasterize_xy[i + 1]);
                if self.is_valid_tile(ptx, pty, ptz) {
                    let key = get_key(ptx, pty, ptz);
                    if let Some(t) = self.textures.get_mut(&key) {
                        t.required_this_frame = true;
                    }
                    required.insert(key);
                }
                i += 2;
            }
        }
        let mut n = required.len() as i32;
        let w = self.image_width / (1i32.wrapping_shl(self.max_z as u32));
        let h = self.image_height / (1i32.wrapping_shl(self.max_z as u32));
        let span_x = pz_math::ceil(w as f32 / 256.0) as i32;
        let span_y = pz_math::ceil(h as f32 / 256.0) as i32;
        n += span_x * span_y;
        self.max_textures = self.max_textures.max(n);
    }

    /// zombie.worldMap.ImagePyramid.endFrame: a load of a finer level nothing required this frame is cancelled.
    pub fn end_frame(&mut self) {
        let max_z = self.max_z;
        let mut keys: Vec<&String> = self.textures.keys().collect();
        keys.sort();
        let cancel: Vec<String> = keys
            .into_iter()
            .filter(|k| {
                let t = &self.textures[*k];
                t.z != max_z && !t.required_this_frame && t.state == TextureState::Loading
            })
            .cloned()
            .collect();
        for k in cancel {
            if let Some(t) = self.textures.get_mut(&k) {
                t.state = TextureState::Cancelled;
            }
            self.queue_cancel.push_back(k);
        }
    }

    /// zombie.worldMap.ImagePyramid.checkTextureCache: a new entry while there is room, else the oldest entry
    /// nothing required this frame is reused (the coarsest level's entries are never reused), else a coarsest-level
    /// tile still gets a new entry; None when the cache is full.
    fn check_texture_cache(&mut self, x: i32, y: i32, z: i32, key: String) -> Option<String> {
        let fresh = |n: i32| PyramidTexture {
            x,
            y,
            z,
            key: key.clone(),
            request_number: n,
            required_this_frame: true,
            state: TextureState::Init,
            texture_path: None,
        };
        if (self.textures.len() as i32) < self.max_textures {
            let n = self.bump_request();
            self.textures.insert(key.clone(), fresh(n));
            if self.request_number == MAX_REQUEST_NUMBER {
                self.reset_request_numbers();
            }
            return Some(key);
        }
        let max_z = self.max_z;
        let oldest = self
            .textures
            .values()
            .filter(|t| t.z != max_z && !t.required_this_frame)
            .min_by_key(|t| t.request_number)
            .map(|t| t.key.clone());
        if let Some(old) = oldest {
            self.textures.remove(&old);
            let n = self.bump_request();
            self.textures.insert(key.clone(), fresh(n));
            if self.request_number == MAX_REQUEST_NUMBER {
                self.reset_request_numbers();
            }
            Some(key)
        } else if z == max_z {
            self.max_textures += 1;
            let n = self.bump_request();
            self.textures.insert(key.clone(), fresh(n));
            if self.request_number == MAX_REQUEST_NUMBER {
                self.reset_request_numbers();
            }
            Some(key)
        } else {
            None
        }
    }

    /// zombie.worldMap.ImagePyramid.resetRequestNumbers: renumbered from 1 in request order.
    fn reset_request_numbers(&mut self) {
        let mut sorted: Vec<(i32, String)> = self
            .textures
            .values()
            .map(|t| (t.request_number, t.key.clone()))
            .collect();
        sorted.sort();
        self.request_number = 1;
        for (_, k) in sorted {
            let n = self.bump_request();
            if let Some(t) = self.textures.get_mut(&k) {
                t.request_number = n;
            }
        }
    }

    /// zombie.worldMap.ImagePyramid.checkQueue: finished loads become ready (at most 5 a frame); a failed one is
    /// missing from then on; a cancelled or evicted one is dropped.
    fn check_queue(&mut self) {
        while let Some((key, ok)) = self.queue_render.pop_front() {
            let zip = self.zip_file.clone().unwrap_or_default();
            let Some(t) = self.textures.get_mut(&key) else {
                continue;
            };
            if t.state == TextureState::Cancelled {
                continue;
            }
            if !ok {
                t.request_number = 0;
                self.missing.insert(key);
                continue;
            }
            t.texture_path = Some(format!("@zip@/{zip}!/{}", tile_entry(t.x, t.y, t.z)));
            t.state = TextureState::Ready;
            self.textures_loaded_this_frame += 1;
            if self.textures_loaded_this_frame >= 5 {
                break;
            }
        }
    }
}
