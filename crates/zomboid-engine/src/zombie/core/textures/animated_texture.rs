//! zombie.core.textures.AnimatedTexture, AnimatedTextureID, AnimatedTextureIDFrame and AnimatedTextures: an animated
//! PNG as the loading screen draws it. `ImageData` decodes the APNG into full composited frames (`image_data`), the
//! AnimatedTextureID keeps them with their delays, and `AnimatedTexture::render` draws the current frame and picks the
//! next one from the render times. The wall clock is a value the caller passes in (`now_ms`, System.currentTimeMillis()):
//! this is UI rendering, not the simulation. Not ported: the asset loader's thread (the file is decoded when first asked
//! for, so `isReady` is true at once), the GL upload (the `TextureID`s are the frames' RGBA, handed to the window client
//! through `take_uploads`), and the error texture the original draws while the asset is not ready or the frame is
//! missing (nothing is drawn: PLACEHOLDER).
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::image_data::{ApngFrame, ImageData};
use super::texture::{Texture, TextureRef};

/// zombie.core.textures.AnimatedTextureIDFrame: the frame's TextureID (its `widthHw x heightHw` RGBA pixels) and APNGFrame.
#[derive(Clone, Debug)]
pub struct AnimatedTextureIdFrame {
    pub data: Vec<u8>,
    pub width_hw: i32,
    pub height_hw: i32,
    pub apng_frame: ApngFrame,
}

/// zombie.core.textures.AnimatedTextureID: size and frames of the image, `isReady()` once `set_image_data` ran.
#[derive(Clone, Debug, Default)]
pub struct AnimatedTextureId {
    /// getPath().getPath()
    pub path: String,
    width: i32,
    height: i32,
    pub frames: Vec<AnimatedTextureIdFrame>,
    ready: bool,
}

impl AnimatedTextureId {
    /// An asset that is not loaded yet (or failed): `isReady()` false.
    pub fn new(path: &str) -> AnimatedTextureId {
        AnimatedTextureId {
            path: path.to_string(),
            ..AnimatedTextureId::default()
        }
    }

    /// zombie.core.textures.AnimatedTextureID.setImageData (and AnimatedTextureIDAssetManager.onFileTaskFinished: the
    /// asset is READY): every ImageDataFrame's pixels become a frame, `frame.data = null` in the original.
    pub fn set_image_data(&mut self, data: &mut ImageData) {
        self.width = data.width;
        self.height = data.height;
        for frame in data.frames.drain(..) {
            self.frames.push(AnimatedTextureIdFrame {
                data: frame.data,
                width_hw: frame.width_hw,
                height_hw: frame.height_hw,
                apng_frame: frame.apng_frame,
            });
        }
        self.ready = true;
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    pub fn get_width(&self) -> i32 {
        self.width
    }

    pub fn get_height(&self) -> i32 {
        self.height
    }

    pub fn get_frame_count(&self) -> i32 {
        self.frames.len() as i32
    }

    /// zombie.core.textures.AnimatedTextureID.getFrame: null outside 0..frames.size().
    pub fn get_frame(&self, index: i32) -> Option<&AnimatedTextureIdFrame> {
        usize::try_from(index).ok().and_then(|i| self.frames.get(i))
    }
}

/// One frame's pixels for the window client: the `data_path` of its Texture, `width_hw x height_hw` RGBA.
pub struct FrameUpload {
    pub path: String,
    pub rgba: Vec<u8>,
    pub width: usize,
    pub height: usize,
}

/// zombie.core.textures.AnimatedTexture
pub struct AnimatedTexture {
    texture_id: AnimatedTextureId,
    frame_number: i32,
    textures: Vec<TextureRef>,
    render_time_ms: i64,
    last_render_time_ms: i64,
    /// The frames' pixels not handed to the window client yet
    uploads: Vec<FrameUpload>,
}

impl AnimatedTexture {
    pub fn new(texture_id: AnimatedTextureId) -> AnimatedTexture {
        AnimatedTexture {
            texture_id,
            frame_number: 0,
            textures: Vec::new(),
            render_time_ms: 0,
            last_render_time_ms: 0,
            uploads: Vec::new(),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.texture_id.is_ready()
    }

    /// AnimatedTexture.getWidth: -1 while it is not ready.
    pub fn get_width(&self) -> i32 {
        if self.texture_id.is_ready() {
            self.texture_id.get_width()
        } else {
            -1
        }
    }

    /// AnimatedTexture.getHeight: -1 while it is not ready.
    pub fn get_height(&self) -> i32 {
        if self.texture_id.is_ready() {
            self.texture_id.get_height()
        } else {
            -1
        }
    }

    /// The frame the next `render` draws (`frameNumber`).
    pub fn frame_number(&self) -> i32 {
        self.frame_number
    }

    /// The frames' pixels `init_textures` made and the window client has not taken yet.
    pub fn take_uploads(&mut self) -> Vec<FrameUpload> {
        std::mem::take(&mut self.uploads)
    }

    /// zombie.core.textures.AnimatedTexture.initTextures: one Texture per frame, named `<path>#<n>` (n from 1); the
    /// frame's `TextureID` is the texture's `data_path`.
    fn init_textures(&mut self) {
        if !self.textures.is_empty() || !self.texture_id.is_ready() {
            return;
        }
        for (i, frame) in self.texture_id.frames.iter().enumerate() {
            let name = format!("{}#{}", self.texture_id.path, i + 1);
            let (width, height) = (self.texture_id.get_width(), self.texture_id.get_height());
            // Texture(TextureID, String): the size of the image, xEnd/yEnd its part of the power-of-two TextureID
            let texture = Texture {
                name: name.clone(),
                width,
                height,
                split_x: -1,
                split_y: -1,
                split_w: 0,
                split_h: 0,
                offset_x: 0,
                offset_y: 0,
                width_orig: 0,
                height_orig: 0,
                data_path: name.clone(),
                ready: true,
                x_start: 0.0,
                y_start: 0.0,
                x_end: width as f32 / frame.width_hw as f32,
                y_end: height as f32 / frame.height_hw as f32,
                width_hw: frame.width_hw,
                height_hw: frame.height_hw,
            };
            self.textures.push(Rc::new(RefCell::new(texture)));
            self.uploads.push(FrameUpload {
                path: name,
                rgba: frame.data.clone(),
                width: frame.width_hw as usize,
                height: frame.height_hw as usize,
            });
        }
    }

    /// zombie.core.textures.AnimatedTexture.renderToWidth: the height keeps the image's proportions.
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_width(
        &mut self,
        now_ms: i64,
        x: i32,
        y: i32,
        width: i32,
        rgba: [f32; 4],
        draw: &mut impl FnMut(&TextureRef, [i32; 4], [f32; 4]),
    ) {
        if !self.texture_id.is_ready() {
            return;
        }
        self.init_textures();
        if self.texture_id.get_frame(self.frame_number).is_none() {
            return;
        }
        let scale = width as f32 / self.texture_id.get_width() as f32;
        let height = (self.texture_id.get_height() as f32 * scale) as i32;
        self.render(now_ms, [x, y, width, height], rgba, draw);
    }

    /// zombie.core.textures.AnimatedTexture.render(x, y, width, height, r, g, b, a): `draw` gets the current frame's
    /// Texture, `[x, y, width, height]` and `[r, g, b, a]` (Texture.render); then the frame to draw next is picked
    /// from `now_ms`, System.currentTimeMillis(): without a delay (`delayNum == 0`) the next frame on every render, else
    /// `renderTimeMs` advances by the time since the last render modulo the whole animation's duration
    /// (`frames * delayNum * 1000 / delayDen` ms, 100 for a zero denominator) and the frame is that fraction of the
    /// frames, clamped. A `duration` of 0 would loop for ever in the original; here the time is kept as it is.
    pub fn render(
        &mut self,
        now_ms: i64,
        [x, y, width, height]: [i32; 4],
        rgba: [f32; 4],
        draw: &mut impl FnMut(&TextureRef, [i32; 4], [f32; 4]),
    ) {
        if !self.texture_id.is_ready() {
            return;
        }
        self.init_textures();
        let Some(frame) = self.texture_id.get_frame(self.frame_number) else {
            return;
        };
        let apng = frame.apng_frame;
        let Some(texture) = usize::try_from(self.frame_number)
            .ok()
            .and_then(|i| self.textures.get(i))
        else {
            return;
        };
        draw(texture, [x, y, width, height], rgba);
        let dt = if self.last_render_time_ms == 0 {
            0
        } else {
            now_ms.wrapping_sub(self.last_render_time_ms)
        };
        self.last_render_time_ms = now_ms;
        let numerator = i32::from(apng.delay_num);
        let mut denominator = i32::from(apng.delay_den);
        if denominator == 0 {
            denominator = 100;
        }
        let count = self.texture_id.get_frame_count();
        if numerator == 0 {
            self.frame_number = (self.frame_number + 1) % count;
        } else {
            self.render_time_ms = self.render_time_ms.wrapping_add(dt);
            let ms_per_tick = 1000.0f32 / denominator as f32;
            let duration = (count.wrapping_mul(numerator) as f32 * ms_per_tick) as i64;
            if duration > 0 && self.render_time_ms >= duration {
                self.render_time_ms %= duration;
            }
            let percent = self.render_time_ms as f32 / duration as f32;
            self.frame_number = ((percent * count as f32) as i32).clamp(0, count - 1);
        }
    }
}

/// zombie.core.textures.AnimatedTextures: the animated textures by their path.
#[derive(Default)]
pub struct AnimatedTextures {
    textures: HashMap<String, AnimatedTexture>,
}

impl AnimatedTextures {
    /// zombie.core.textures.AnimatedTextures.getTexture(relativePath): the cached one, else `load(path)`'s image (None
    /// for a file that is missing or no PNG: the asset FAILED, never ready) in a new AnimatedTexture. `path` is
    /// ZomboidFileSystem.getString(relativePath).
    pub fn get_texture(
        &mut self,
        path: &str,
        load: impl FnOnce(&str) -> Option<ImageData>,
    ) -> &mut AnimatedTexture {
        self.textures.entry(path.to_string()).or_insert_with(|| {
            let mut id = AnimatedTextureId::new(path);
            if let Some(mut data) = load(path) {
                id.set_image_data(&mut data);
            }
            AnimatedTexture::new(id)
        })
    }

    /// The textures made so far, for the window client's pixel uploads.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut AnimatedTexture> {
        self.textures.values_mut()
    }
}
