//! TileSeamManager.Tiles and TileSeamModifier for the ordinary dry
//! floor/wall seam pass. Original mask pixels, not generated geometry.
use crate::tile_depth::{DepthAtlas, DepthPreset};
use std::path::Path;
use zomboid_content::atlas::{decode_png, Sprite};

pub(super) const STATIC_LAYERS: u32 = 16;
pub(super) struct SeamAssets {
    pub tiles: Vec<Vec<u8>>,
}
impl SeamAssets {
    /// Initial preparation only. The source masks/presets are immutable.
    pub(super) fn load(root: &Path) -> Result<Self, String> {
        let path = root.join("media/depthmaps/SEAMS_01.png");
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (rgba, w, h) = decode_png(&bytes)?;
        if (w, h) != (1024, 256) {
            return Err("unexpected SEAMS_01.png dimensions".into());
        }
        let mut tiles = Vec::with_capacity(STATIC_LAYERS as usize);
        for i in 0..8 {
            let mut alpha = Vec::with_capacity(128 * 256);
            for y in 0..256 {
                for x in 0..128 {
                    alpha.push(rgba[((y * 1024 + i * 128 + x) * 4 + 3) as usize]);
                }
            }
            tiles.push(alpha);
        }
        let mut depth = DepthAtlas::new(root)?;
        for preset in DepthPreset::ALL {
            let pixels = depth
                .preset_tile(preset)?
                .ok_or_else(|| format!("missing original seam depth preset {preset:?}"))?;
            if pixels.len() != 128 * 256 {
                return Err("invalid original seam preset dimensions".into());
            }
            tiles.push(pixels.to_vec());
        }
        Ok(Self { tiles })
    }
    pub(super) fn preset_layer(p: DepthPreset) -> u32 {
        8 + p as u32
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SeamQuad {
    pub x: [f32; 4],
    pub y: [f32; 4],
    pub trim: [f32; 2],
    pub shift: [f32; 2],
    pub mask_layer: u32,
}
/// The actual four vertices in TL, TR, BR, BL order. The original wall
/// seam intersects color trim with both full depth and mask rectangles.
pub(super) fn seam_quad(index: u8, s: &Sprite) -> Option<SeamQuad> {
    let floor = match index {
        0 => Some(([5., 69., 63., -1.], [221., 253., 256., 224.])),
        1 => Some(([57., 121., 127., 63.], [253., 221., 224., 256.])),
        4 => Some(([5., 69., 63., -1.], [157., 189., 192., 160.])),
        5 => Some(([57., 121., 127., 63.], [189., 157., 160., 192.])),
        6 => Some(([5., 69., 63., -1.], [93., 125., 128., 96.])),
        7 => Some(([57., 121., 127., 63.], [125., 93., 96., 128.])),
        2 | 3 => None,
        _ => return None,
    };
    let (x, y) = if let Some(q) = floor {
        q
    } else {
        let x0 = (s.off_x as f32).max(0.);
        let x1 = ((s.off_x + s.w) as f32).min(128.);
        let y0 = (s.off_y as f32).max(0.);
        let y1 = ((s.off_y + s.h) as f32).min(256.);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        ([x0, x1, x1, x0], [y0, y0, y1, y1])
    };
    Some(SeamQuad {
        x,
        y,
        trim: [s.off_x as f32, s.off_y as f32],
        shift: [if index.is_multiple_of(2) { -6. } else { 6. }, 3.],
        mask_layer: index as u32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_floor_and_wall_quads() {
        let s = Sprite {
            layer: 0,
            ax: 0,
            ay: 0,
            w: 80,
            h: 130,
            off_x: 30,
            off_y: 100,
            orig_w: 128,
            orig_h: 256,
        };
        let q = seam_quad(0, &s).unwrap();
        assert_eq!(q.x, [5., 69., 63., -1.]);
        assert_eq!(q.y, [221., 253., 256., 224.]);
        assert_eq!(q.shift, [-6., 3.]);
        let q = seam_quad(3, &s).unwrap();
        assert_eq!(q.x, [30., 110., 110., 30.]);
        assert_eq!(q.y, [100., 100., 230., 230.]);
        assert_eq!(q.shift, [6., 3.]);
        assert_eq!(seam_quad(6, &s).unwrap().y, [93., 125., 128., 96.]);
    }
}
