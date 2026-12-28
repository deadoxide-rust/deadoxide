//! zombie.iso.fboRenderChunk.FBORenderLevels: the part the cutaway code reads and writes: which two-level blocks of a
//! chunk are on screen and which are dirty (and why). Textures (`FBORenderChunk`), cached square lists and the
//! snow/seam bookkeeping are GL and renderer state and are not ported.

/// zombie.iso.fboRenderChunk.FBORenderLevels.calculateMinLevel: the lower level of the two-level block `level` is in.
pub fn calculate_min_level(level: i32) -> i32 {
    let mut min_level = level / 2 * 2;
    if level < 0 {
        min_level = (level + 1).abs() / 2;
        min_level = -(min_level + 1) * 2;
    }
    min_level
}

/// zombie.iso.fboRenderChunk.FBORenderLevels.ZoomInfo (the render chunk texture is not kept)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZoomInfo {
    pub dirty: bool,
    pub dirty_flags: u64,
}

/// zombie.iso.fboRenderChunk.FBORenderLevels.NLevels: one two-level block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NLevels {
    pub min_level: i32,
    pub zoom_info: [ZoomInfo; 2],
    pub on_screen: bool,
}

/// zombie.iso.fboRenderChunk.FBORenderLevels.getTextureScale with `DebugOptions...highResChunkTextures` off (its
/// default): 1, so the zoom slot is 0 at every camera zoom.
fn zoom_slot(_camera_zoom: f32) -> usize {
    0
}

impl NLevels {
    fn new(min_level: i32) -> Self {
        NLevels {
            min_level,
            zoom_info: [ZoomInfo::default(); 2],
            on_screen: false,
        }
    }
    fn set_dirty(&mut self, flags: u64) {
        for z in &mut self.zoom_info {
            z.dirty = true;
            z.dirty_flags |= flags;
        }
    }
}

/// zombie.iso.fboRenderChunk.FBORenderLevels: one chunk's render state for one player, 32 two-level blocks from level
/// -32 up. The level range of the chunk (`chunk.minLevel` / `maxLevel`) is passed where the original reads `chunk`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FboRenderLevels {
    pub fbos: Vec<NLevels>,
}

impl Default for FboRenderLevels {
    /// zombie.iso.fboRenderChunk.FBORenderLevels(int, IsoChunk)
    fn default() -> Self {
        let min_z_rounded_down = calculate_min_level(-32);
        FboRenderLevels {
            fbos: (0..32)
                .map(|i| NLevels::new(calculate_min_level(min_z_rounded_down + i * 2)))
                .collect(),
        }
    }
}

impl FboRenderLevels {
    /// zombie.iso.fboRenderChunk.FBORenderLevels.indexForLevel
    fn index_for_level(level: i32) -> usize {
        let min_z_rounded_down = calculate_min_level(-32);
        ((calculate_min_level(level) - min_z_rounded_down) / 2) as usize
    }

    fn n_levels(&self, level: i32) -> &NLevels {
        &self.fbos[Self::index_for_level(level)]
    }

    fn n_levels_mut(&mut self, level: i32) -> &mut NLevels {
        &mut self.fbos[Self::index_for_level(level)]
    }

    /// zombie.iso.fboRenderChunk.FBORenderLevels.setOnScreen
    pub fn set_on_screen(&mut self, level: i32, on_screen: bool) {
        self.n_levels_mut(level).on_screen = on_screen;
    }

    /// zombie.iso.fboRenderChunk.FBORenderLevels.isOnScreen
    pub fn is_on_screen(&self, level: i32) -> bool {
        self.n_levels(level).on_screen
    }

    /// zombie.iso.fboRenderChunk.FBORenderLevels.getMinLevel
    pub fn get_min_level(&self, level: i32, chunk_min_level: i32) -> i32 {
        self.n_levels(level).min_level.max(chunk_min_level)
    }

    /// zombie.iso.fboRenderChunk.FBORenderLevels.getMaxLevel
    pub fn get_max_level(&self, level: i32, chunk_max_level: i32) -> i32 {
        (self.n_levels(level).min_level + 2 - 1).min(chunk_max_level)
    }

    /// zombie.iso.fboRenderChunk.FBORenderLevels.invalidateLevel (NLevels.invalidate): the cached square lists it also
    /// clears belong to the renderer.
    pub fn invalidate_level(&mut self, level: i32, dirty_flags: u64) {
        self.n_levels_mut(level).set_dirty(dirty_flags);
    }

    /// zombie.iso.fboRenderChunk.FBORenderLevels.invalidateAll
    pub fn invalidate_all(&mut self, dirty_flags: u64) {
        for f in &mut self.fbos {
            f.set_dirty(dirty_flags);
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderLevels.isDirty (int, float)
    pub fn is_dirty(&self, level: i32, camera_zoom: f32) -> bool {
        self.n_levels(level).zoom_info[zoom_slot(camera_zoom)].dirty
    }

    /// zombie.iso.fboRenderChunk.FBORenderLevels.isDirty (int, long, float)
    pub fn is_dirty_flags(&self, level: i32, dirty_flags: u64, camera_zoom: f32) -> bool {
        let z = &self.n_levels(level).zoom_info[zoom_slot(camera_zoom)];
        z.dirty && (z.dirty_flags & dirty_flags) != 0
    }

    /// zombie.iso.fboRenderChunk.FBORenderLevels.clearDirty (int, float)
    pub fn clear_dirty(&mut self, level: i32, camera_zoom: f32) {
        let z = &mut self.n_levels_mut(level).zoom_info[zoom_slot(camera_zoom)];
        z.dirty = false;
        z.dirty_flags = 0;
    }

    /// zombie.iso.fboRenderChunk.FBORenderLevels.extraHeightForJumboTrees (`tile_scale` is `Core.tileScale`)
    pub fn extra_height_for_jumbo_trees(min_level: i32, max_level: i32, tile_scale: i32) -> i32 {
        let floor_height = 32 * tile_scale;
        let pixels_per_level = 96 * tile_scale;
        let jumbo_l_height = floor_height * 8;
        if min_level != 0 || max_level > 1 {
            0
        } else if max_level == 1 {
            jumbo_l_height - pixels_per_level * 2 - floor_height / 2
        } else {
            jumbo_l_height - pixels_per_level - floor_height / 2
        }
    }
}

/// zombie.iso.IsoUtils.XToScreen (`tile_scale` is `Core.tileScale`)
pub fn x_to_screen(object_x: f32, object_y: f32, tile_scale: i32) -> f32 {
    let mut sx = 0.0f32;
    sx += object_x * (32 * tile_scale) as f32;
    sx - object_y * (32 * tile_scale) as f32
}

/// zombie.iso.IsoUtils.YToScreen
pub fn y_to_screen(
    object_x: f32,
    object_y: f32,
    object_z: f32,
    screen_z: i32,
    tile_scale: i32,
) -> f32 {
    let mut sy = 0.0f32;
    sy += object_y * (16 * tile_scale) as f32;
    sy += object_x * (16 * tile_scale) as f32;
    sy + (screen_z as f32 - object_z) * (96 * tile_scale) as f32
}
