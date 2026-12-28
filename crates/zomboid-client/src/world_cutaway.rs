//! The wall cutaway on the GPU side: the cutaway mask textures and the clipping of a cut wall's quad to the mask rectangle,
//! as `GenericSpriteRenderState.render(Texture, x, y, w, h, ...)` does it for `DoCutawayShader` (and
//! `CutawayAttachedModifier.accept` for the attached sprites): the drawn quad is the wall sprite's rectangle intersected with
//! the cutaway rectangle `(x % 128, y % 226, w, h)` and the full 128x256 depth texture, narrowed to `x <= 63` (LeftOnly) or
//! `x >= 63` (RightOnly); the mask is read at `(x - x % 128 + px, y - y % 226 + py)` for the sprite-local pixel `(px, py)`.
//! The shader (`world_fbo.wgsl`, `cut_mask`) then applies CircleStencil.frag / CutawayAttached.frag.
use std::path::Path;

use zomboid_content::atlas::{decode_png, Sprite};
use zomboid_engine::zombie::iso::iso_grid_square_cutaway::{
    CutawayPass, CutawayTexture, WallShaderTexRender,
};

use super::CutMask;

pub(super) const MASK_W: u32 = 1280;
pub(super) const MASK_H: u32 = 2048;
/// The four cutaway textures, then the two stencil masks of `IsoCell.drawStencilMask` (`STENCIL_MASKS`).
pub(super) const MASK_LAYERS: u32 = 5;
/// The stencil masks in the last layer: the file and its top row (`world_fbo.wgsl`, `in_stencil`).
const STENCIL_MASKS: [(&str, u32); 2] = [
    ("media/mask_transparency_player.png", 0),
    ("media/mask_transparency_cursor.png", 1024),
];

/// The array layer of a cutaway texture (the order of `CutawayTexture`).
pub(super) fn mask_layer(t: CutawayTexture) -> u32 {
    match t {
        CutawayTexture::WallCutaways => 0,
        CutawayTexture::WindowFrame1 => 1,
        CutawayTexture::WindowFrame2 => 2,
        CutawayTexture::WindowFrame3 => 3,
    }
}

/// The four cutaway PNGs of the player's install, as RGBA8 in `MASK_W x MASK_H` layers (a narrower PNG is padded with zero).
pub(super) fn load_masks(root: &Path) -> Result<Vec<Vec<u8>>, String> {
    let mut layers = Vec::new();
    for t in [
        CutawayTexture::WallCutaways,
        CutawayTexture::WindowFrame1,
        CutawayTexture::WindowFrame2,
        CutawayTexture::WindowFrame3,
    ] {
        let path = root.join(t.path());
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (rgba, w, h) = decode_png(&bytes)?;
        if w > MASK_W || h > MASK_H {
            return Err(format!("{}: unexpected size {w}x{h}", path.display()));
        }
        let mut layer = vec![0u8; (MASK_W * MASK_H * 4) as usize];
        for y in 0..h as usize {
            let src = &rgba[y * w as usize * 4..(y + 1) * w as usize * 4];
            let dst = y * MASK_W as usize * 4;
            layer[dst..dst + src.len()].copy_from_slice(src);
        }
        layers.push(layer);
    }
    let mut layer = vec![0u8; (MASK_W * MASK_H * 4) as usize];
    for (file, top) in STENCIL_MASKS {
        let path = root.join(file);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (rgba, w, h) = decode_png(&bytes)?;
        if w > MASK_W || top + h > MASK_H {
            return Err(format!("{}: unexpected size {w}x{h}", path.display()));
        }
        for (y, row) in rgba.chunks_exact(w as usize * 4).enumerate() {
            let dst = (top as usize + y) * MASK_W as usize * 4;
            layer[dst..dst + row.len()].copy_from_slice(row);
        }
    }
    layers.push(layer);
    Ok(layers)
}

/// A cut wall quad after clipping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Clipped {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    /// the parent depth uv clipped the same way
    pub parent_uv: Option<[f32; 4]>,
    pub mask: CutMask,
}

/// One pass of the cutaway over a sprite drawn at `rect` (the trimmed sprite, `uv` its colour texels).
pub(super) fn clip(
    sprite: &Sprite,
    rect: [f32; 4],
    uv: [f32; 4],
    parent_uv: Option<[f32; 4]>,
    pass: &CutawayPass,
    attached: bool,
) -> Option<Clipped> {
    let (lx0, ly0) = (sprite.off_x as f32, sprite.off_y as f32);
    let (lw, lh) = (sprite.w as f32, sprite.h as f32);
    if lw <= 0.0 || lh <= 0.0 {
        return None;
    }
    let (cx0, cy0) = ((pass.x % 128) as f32, (pass.y % 226) as f32);
    let (cx1, cy1) = (cx0 + pass.w as f32, cy0 + pass.h as f32);
    let mut x0 = lx0.max(cx0).max(0.0);
    let mut x1 = (lx0 + lw).min(cx1).min(128.0);
    let y0 = ly0.max(cy0).max(0.0);
    let y1 = (ly0 + lh).min(cy1).min(256.0);
    if pass.tex_render == WallShaderTexRender::LeftOnly {
        x1 = x1.min(63.0);
    }
    if pass.tex_render == WallShaderTexRender::RightOnly {
        x0 = x0.max(63.0);
    }
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (fx0, fx1) = ((x0 - lx0) / lw, (x1 - lx0) / lw);
    let (fy0, fy1) = ((y0 - ly0) / lh, (y1 - ly0) / lh);
    let lerp = |a: f32, b: f32, f: f32| a + (b - a) * f;
    let sub = |r: [f32; 4]| {
        [
            lerp(r[0], r[2], fx0),
            lerp(r[1], r[3], fy0),
            lerp(r[0], r[2], fx1),
            lerp(r[1], r[3], fy1),
        ]
    };
    Some(Clipped {
        rect: [
            rect[0] + fx0 * rect[2],
            rect[1] + fy0 * rect[3],
            (fx1 - fx0) * rect[2],
            (fy1 - fy0) * rect[3],
        ],
        uv: sub(uv),
        parent_uv: parent_uv.map(sub),
        mask: CutMask {
            layer: mask_layer(pass.texture),
            origin: [(pass.x as f32 - cx0) + x0, (pass.y as f32 - cy0) + y0],
            attached,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zomboid_engine::zombie::iso::iso_grid_square_cutaway::{CutawayEdge, TileDepthPreset};

    fn pass(x: i32, y: i32, w: i32, h: i32, tex_render: WallShaderTexRender) -> CutawayPass {
        CutawayPass {
            edge: CutawayEdge::N,
            texture: CutawayTexture::WallCutaways,
            x,
            y,
            w,
            h,
            depth_preset: TileDepthPreset::NWall,
            tex_render,
            outline: false,
            outline_alpha_north_south: None,
            attached: None,
        }
    }

    // A sprite trimmed to x 30..110, y 100..230 of the 128x256 frame, drawn at world (1000, 2000) 80x130, atlas uv 0..1.
    // North pass at mask (700, 0), 66x226: cutaway offset 700 % 128 = 60, so the quad is x 60..110 (mask x 700..750),
    // y 100..226 (mask y 100..226).
    #[test]
    fn north_pass_clips_to_the_cutaway_rectangle() {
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
        let c = clip(
            &s,
            [1000.0, 2000.0, 80.0, 130.0],
            [0.0, 0.0, 1.0, 1.0],
            None,
            &pass(700, 0, 66, 226, WallShaderTexRender::All),
            false,
        )
        .unwrap();
        assert_eq!(c.rect, [1030.0, 2000.0, 50.0, 126.0]);
        assert_eq!(c.mask.origin, [700.0, 100.0]);
        assert!(
            (c.uv[0] - 30.0 / 80.0).abs() < 1e-6
                && (c.uv[2] - 1.0).abs() < 1e-6
                && (c.uv[3] - 126.0 / 130.0).abs() < 1e-6
        );
    }

    // The N pass of a corner wall draws the right half (x >= 63), the W pass the left half.
    #[test]
    fn corner_passes_split_at_63() {
        let s = Sprite {
            layer: 0,
            ax: 0,
            ay: 0,
            w: 128,
            h: 226,
            off_x: 0,
            off_y: 0,
            orig_w: 128,
            orig_h: 256,
        };
        let r = clip(
            &s,
            [0.0, 0.0, 128.0, 226.0],
            [0.0, 0.0, 1.0, 1.0],
            None,
            &pass(0, 0, 128, 226, WallShaderTexRender::RightOnly),
            true,
        )
        .unwrap();
        assert_eq!((r.rect[0], r.rect[2], r.mask.origin[0]), (63.0, 65.0, 63.0));
        let l = clip(
            &s,
            [0.0, 0.0, 128.0, 226.0],
            [0.0, 0.0, 1.0, 1.0],
            None,
            &pass(0, 0, 128, 226, WallShaderTexRender::LeftOnly),
            true,
        )
        .unwrap();
        assert_eq!((l.rect[0], l.rect[2]), (0.0, 63.0));
        assert!(r.mask.attached);
    }

    // A sprite entirely outside the cutaway rectangle draws nothing.
    #[test]
    fn disjoint_sprite_draws_nothing() {
        let s = Sprite {
            layer: 0,
            ax: 0,
            ay: 0,
            w: 20,
            h: 40,
            off_x: 0,
            off_y: 0,
            orig_w: 128,
            orig_h: 256,
        };
        assert!(clip(
            &s,
            [0.0, 0.0, 20.0, 40.0],
            [0.0; 4],
            None,
            &pass(700, 0, 66, 226, WallShaderTexRender::All),
            false
        )
        .is_none());
    }
}
