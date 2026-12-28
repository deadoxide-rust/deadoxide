//! zombie.core.textures.NinePatchTexture: the patch sizes setImageData reads from the image's marker row and column,
//! the size getters, and render/renderPatch. Not ported: getSharedTexture (ZomboidFileSystem lookup and
//! NinePatchTextureAssetManager load; note the original returns null on the call that starts the load, the texture only
//! from the next call) and the pixels of the TextureID/Texture it makes from the inner image (only its size is kept).
use crate::zombie::core::sprite_renderer::SpriteRenderer;
use crate::zombie::core::textures::image_data::ImageData;
use crate::zombie::core::textures::texture::{smallest_encompassing_power_of_two, TextureRef};

/// zombie.core.textures.NinePatchTexture: its asset path, `widths`/`heights` of the nine patches (TOP_LEFT 0 ..
/// BOTTOM_RIGHT 8) and the Asset readiness `isReady` reads (`state == READY || isDefered`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NinePatchTexture {
    pub path: String,
    pub widths: [i32; 9],
    pub heights: [i32; 9],
    pub ready: bool,
    /// `texture.getWidth()/getHeight()`: the image without its 1-pixel marker row and column
    pub texture_width: i32,
    pub texture_height: i32,
}

/// zombie.core.math.PZMath.max(int, int, int): `max(a, max(b, c))`
fn max3(a: i32, b: i32, c: i32) -> i32 {
    let bc = if b > c { b } else { c };
    if a > bc {
        a
    } else {
        bc
    }
}

impl NinePatchTexture {
    /// zombie.core.textures.NinePatchTexture.NinePatchTexture(AssetPath, AssetManager): the path, zero sizes, not ready.
    pub fn new(path: &str) -> NinePatchTexture {
        NinePatchTexture {
            path: path.to_string(),
            ..Default::default()
        }
    }

    /// zombie.core.textures.NinePatchTexture.setImageData, the patch sizes: the first opaque (alpha >= 128) pixel of
    /// row 0 after a run starts the stretch column, the next transparent one ends it (both minus the 1-pixel marker
    /// inset, floored at 0); the same down column 0 (stride `data.width`, the power-of-two width) for the rows. `start
    /// == 0` doubles as "not started", as in the original. The inner image copy and its TextureID are not ported.
    pub fn set_image_data(&mut self, img: &ImageData) {
        self.texture_width = img.width - 1;
        self.texture_height = img.height - 1;
        let bb = &img.data;
        let alpha_at = |i: usize| bb.get(i).copied().unwrap_or(0) as i32;
        let mut start = 0;
        let mut end = img.width;
        for x in 0..img.width {
            let alpha = alpha_at(x as usize * 4 + 3);
            if alpha < 128 {
                if start != 0 {
                    end = x;
                    break;
                }
            } else if start == 0 {
                start = x;
            }
        }
        start = (start - 1).max(0);
        end = (end - 1).max(0);
        for i in [0, 3, 6] {
            self.widths[i] = start;
            self.widths[i + 1] = end - start;
            self.widths[i + 2] = img.width - 1 - end;
        }
        start = 0;
        end = img.height;
        for y in 0..img.height {
            let alpha = alpha_at(3 + y as usize * 4 * img.width_hw as usize);
            if alpha < 128 {
                if start != 0 {
                    end = y;
                    break;
                }
            } else if start == 0 {
                start = y;
            }
        }
        start = (start - 1).max(0);
        end = (end - 1).max(0);
        for i in 0..3 {
            self.heights[i] = start;
            self.heights[i + 3] = end - start;
            self.heights[i + 6] = img.height - 1 - end;
        }
    }

    /// zombie.core.textures.NinePatchTexture.getColumnWidth (None: the IllegalArgumentException of another column)
    pub fn get_column_width(&self, column: i32) -> Option<i32> {
        let w = &self.widths;
        match column {
            0 => Some(max3(w[0], w[3], w[6])),
            1 => Some(max3(w[1], w[4], w[7])),
            2 => Some(max3(w[2], w[5], w[8])),
            _ => None,
        }
    }

    /// zombie.core.textures.NinePatchTexture.getRowHeight (None: the IllegalArgumentException of another row)
    pub fn get_row_height(&self, row: i32) -> Option<i32> {
        let h = &self.heights;
        match row {
            0 => Some(max3(h[0], h[1], h[2])),
            1 => Some(max3(h[3], h[4], h[5])),
            2 => Some(max3(h[6], h[7], h[8])),
            _ => None,
        }
    }

    /// zombie.core.textures.NinePatchTexture.getMinWidth: the three column widths summed
    pub fn get_min_width(&self) -> i32 {
        (0..3).filter_map(|c| self.get_column_width(c)).sum()
    }

    /// zombie.core.textures.NinePatchTexture.getMinHeight: the three row heights summed
    pub fn get_min_height(&self) -> i32 {
        (0..3).filter_map(|r| self.get_row_height(r)).sum()
    }

    /// zombie.core.textures.NinePatchTexture.render(float x, y, width, height, r, g, b, a): the nine patches, row by
    /// row (the four-argument render passes white). `tex` is the inner texture the queued sprites carry; `linear` is
    /// `textureId.getMinFilter() == 9729 || textureId.getMagFilter() == 9729` (false for the game's own flags 3).
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        sr: &mut SpriteRenderer,
        tex: Option<&TextureRef>,
        linear: bool,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        rgba: [f32; 4],
    ) {
        let w = self.widths;
        let h = self.heights;
        let f = |v: i32| v as f32;
        let (tw, th) = (self.texture_width, self.texture_height);
        let mut patch = |src: [i32; 4], dst: [f32; 4], stretch_w: bool, stretch_h: bool| {
            self.render_patch(sr, tex, linear, src, dst, stretch_w, stretch_h, rgba)
        };
        patch([0, 0, w[0], h[0]], [x, y, f(w[0]), f(h[0])], false, false);
        patch(
            [w[0], 0, w[1], h[1]],
            [x + f(w[0]), y, width - f(w[0]) - f(w[2]), f(h[1])],
            true,
            false,
        );
        patch(
            [tw - w[2], 0, w[2], h[2]],
            [x + width - f(w[2]), y, f(w[2]), f(h[2])],
            false,
            false,
        );
        patch(
            [0, h[0], w[3], h[3]],
            [x, y + f(h[0]), f(w[3]), height - f(h[0]) - f(h[6])],
            false,
            true,
        );
        patch(
            [w[3], h[1], w[4], h[4]],
            [
                x + f(w[3]),
                y + f(h[1]),
                width - f(w[3]) - f(w[5]),
                height - f(h[1]) - f(h[7]),
            ],
            true,
            true,
        );
        patch(
            [tw - w[5], h[2], w[5], h[5]],
            [
                x + width - f(w[5]),
                y + f(h[2]),
                f(w[5]),
                height - f(h[2]) - f(h[8]),
            ],
            false,
            true,
        );
        patch(
            [0, th - h[6], w[6], h[6]],
            [x, y + height - f(h[6]), f(w[6]), f(h[6])],
            false,
            false,
        );
        patch(
            [w[6], th - h[6], w[7], h[7]],
            [
                x + f(w[6]),
                y + height - f(h[7]),
                width - f(w[6]) - f(w[8]),
                f(h[7]),
            ],
            true,
            false,
        );
        patch(
            [tw - w[8], th - h[8], w[8], h[8]],
            [x + width - f(w[8]), y + height - f(h[8]), f(w[8]), f(h[8])],
            false,
            false,
        );
    }

    /// zombie.core.textures.NinePatchTexture.renderPatch: nothing for an empty destination; a stretched side's UVs are
    /// moved half a texel inwards under linear filtering (the height one divides by the WIDTH's power of two and moves
    /// v2 down, not up: the original's).
    #[allow(clippy::too_many_arguments)]
    fn render_patch(
        &self,
        sr: &mut SpriteRenderer,
        tex: Option<&TextureRef>,
        linear: bool,
        [x_src, y_src, width_src, height_src]: [i32; 4],
        [x, y, width, height]: [f32; 4],
        stretch_w: bool,
        stretch_h: bool,
        [r, g, b, a]: [f32; 4],
    ) {
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let w_hw = smallest_encompassing_power_of_two(self.texture_width) as f32;
        let h_hw = smallest_encompassing_power_of_two(self.texture_height) as f32;
        let mut u1 = x_src as f32 / w_hw;
        let mut v1 = y_src as f32 / h_hw;
        let mut u2 = (x_src + width_src) as f32 / w_hw;
        let mut v2 = y_src as f32 / h_hw;
        let mut u3 = (x_src + width_src) as f32 / w_hw;
        let mut v3 = (y_src + height_src) as f32 / h_hw;
        let mut u4 = x_src as f32 / w_hw;
        let mut v4 = (y_src + height_src) as f32 / h_hw;
        if linear {
            if stretch_w {
                let half = 0.5 / w_hw;
                u1 += half;
                u2 -= half;
                u3 -= half;
                u4 += half;
            }
            if stretch_h {
                let half = 0.5 / w_hw;
                v1 += half;
                v2 += half;
                v3 -= half;
                v4 -= half;
            }
        }
        sr.populating.get_active_state().render_uv(
            tex,
            x,
            y,
            width,
            height,
            r,
            g,
            b,
            a,
            [u1, v1, u2, v2, u3, v3, u4, v4],
        );
    }

    /// zombie.asset.Asset.isReady
    pub fn is_ready(&self) -> bool {
        self.ready
    }
}
