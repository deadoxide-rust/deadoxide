//! zombie.worldMap.UIWorldMap.DrawSymbol, DrawTextSdf and DrawTextSdfRotated: what Lua draws over the map with the SDF
//! shader, as runs already in window pixels (for GenericSpriteRenderState::draw_generic). `abs` is the element's
//! getAbsoluteX/Y.
use std::rc::Rc;

use super::styles::WorldMapStyle;
use super::symbols::symbols_render_data::{get_sdf_threshold, sdf_quad};
use super::symbols::text_layout::{font_height, font_of, TextLayout};
use super::symbols::world_map_base_symbol::get_absolute_position;
use super::ui_world_map::UIWorldMap;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::opengl::vbo_renderer::{Run, RunShader, VBORenderer};
use crate::zombie::core::textures::texture::Texture;
use crate::zombie::ui::text_manager::TextManager;
use crate::zombie::ui::ui_font::UIFont;

fn baked(mut vbor: VBORenderer) -> Rc<Vec<Run>> {
    vbor.bake(|_, p| p)
}

/// SDFShader.updateThreshold, updateShadow(0) and updateOutline
fn sdf(threshold: f32, thick: f32, outline_alpha: f32) -> RunShader {
    RunShader::Sdf {
        threshold,
        shadow: 0.0,
        outline_thick: (1.0 - thick) / 2.0,
        outline_color: [0.0, 0.0, 0.0, outline_alpha],
    }
}

/// zombie.worldMap.UIWorldMap.worldToUI for each corner, then `translate(getAbsoluteX(), getAbsoluteY())`
fn to_window(
    ui: &UIWorldMap,
    points: [[f64; 2]; 4],
    match_perspective: bool,
    abs: [f64; 2],
) -> [[f64; 2]; 4] {
    points.map(|[x, y]| {
        let [x, y] = if match_perspective {
            let (wx, wy) = (x as f32, y as f32);
            [
                f64::from(ui.api_world_to_ui_x(wx, wy)),
                f64::from(ui.api_world_to_ui_y(wx, wy)),
            ]
        } else {
            [x, y]
        };
        [x + abs[0], y + abs[1]]
    })
}

/// A point of the UI as the world point under it, for a symbol drawn in the map's perspective
fn to_world(ui: &UIWorldMap, p: [f64; 2]) -> [f64; 2] {
    let (x, y) = (p[0] as f32, p[1] as f32);
    [
        f64::from(ui.api_ui_to_world_x(x, y)),
        f64::from(ui.api_ui_to_world_y(x, y)),
    ]
}

/// zombie.worldMap.UIWorldMap.DrawSymbol (`bApplyZoom` is not read)
#[allow(clippy::too_many_arguments)]
pub fn draw_symbol(
    ui: &UIWorldMap,
    abs: [f64; 2],
    tex: &Texture,
    point_of_rotation: [f64; 2],
    width: f64,
    height: f64,
    degrees: f64,
    scale: f64,
    match_perspective: bool,
    rgba: [f64; 4],
) -> Rc<Vec<Run>> {
    let mut vbor = VBORenderer::default();
    let mut por = point_of_rotation;
    let mut scale = scale;
    if match_perspective {
        por = to_world(ui, por);
        scale /= f64::from(ui.api_get_world_scale());
    }
    let radians = degrees * f64::from((std::f64::consts::PI / 180.0) as f32);
    let (cos_a, sin_a) = (radians.cos(), radians.sin());
    let x0 = 0.0 - width / 2.0;
    let y0 = 0.0 - height / 2.0;
    let x1 = x0 + width;
    let y1 = y0 + height;
    let points = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
        .map(|p| get_absolute_position(p, por, cos_a, sin_a, scale, scale));
    let rgba = rgba.map(|c| c as f32);
    // SpriteRenderer.render draws nothing with alpha 0
    if rgba[3] != 0.0 {
        sdf_quad(
            &mut vbor,
            tex,
            to_window(ui, points, match_perspective, abs),
            sdf(0.1, 0.0, 0.0),
            rgba,
        );
    }
    baked(vbor)
}

/// zombie.worldMap.UIWorldMap.DrawTextSdf: `UIElement.DrawText(font, text, x, y, scale, ...)` with the SDF shader.
/// `origin` is the element's getAbsoluteX/Y plus its x/y scroll.
pub fn draw_text_sdf(
    tm: &TextManager,
    font: Option<UIFont>,
    text: &[u16],
    origin: [f64; 2],
    [x, y]: [f64; 2],
    scale: f64,
    rgba: [f64; 4],
) -> Rc<Vec<Run>> {
    let mut vbor = VBORenderer::default();
    let shader = sdf(get_sdf_threshold(1.0, 0.0, scale) as f32, 0.0, 0.0);
    let Some(font) = tm.get_font_from_enum(font) else {
        return baked(vbor);
    };
    let font = font.borrow();
    let rgba = rgba.map(|c| c as f32);
    // zombie.core.fonts.AngelCodeFont.drawString(x, y, scale, ...), render and CharDef.draw
    let xoff = ((x + origin[0]) as f32) as i32;
    let yoff = ((y + origin[1]) as f32) as i32;
    let scale = scale as f32;
    let step = |v: f32| if scale > 0.0 { v * scale } else { v };
    let (mut pen_x, mut pen_y) = (0.0f32, 0.0f32);
    let mut last: Option<&crate::zombie::core::fonts::angel_code_font::CharDef> = None;
    for &unit in text {
        let mut id = i32::from(unit);
        if id == 10 {
            pen_x = 0.0;
            pen_y += font.get_line_height() as f32;
            continue;
        }
        if id as usize >= font.chars.len() {
            id = 63;
        }
        let Some(Some(def)) = font.chars.get(id as usize) else {
            continue;
        };
        if let Some(l) = last {
            pen_x += step(l.get_kerning(id) as f32);
        }
        last = Some(def);
        if let Some(tex) = &def.image {
            let (x0, y0, w, h) = if scale > 0.0 {
                (
                    pen_x + f32::from(def.xoffset) * scale + xoff as f32,
                    pen_y + f32::from(def.yoffset) * scale + yoff as f32,
                    f32::from(def.width) * scale,
                    f32::from(def.height) * scale,
                )
            } else {
                (
                    (pen_x + f32::from(def.xoffset) + xoff as f32) as i32 as f32,
                    (pen_y + f32::from(def.yoffset) + yoff as f32) as i32 as f32,
                    f32::from(def.width),
                    f32::from(def.height),
                )
            };
            if rgba[3] != 0.0 {
                let points = [[x0, y0], [x0 + w, y0], [x0 + w, y0 + h], [x0, y0 + h]]
                    .map(|[x, y]| [f64::from(x), f64::from(y)]);
                sdf_quad(&mut vbor, &tex.borrow(), points, shader, rgba);
            }
        }
        pen_x += step(f32::from(def.xadvance));
    }
    baked(vbor)
}

/// zombie.worldMap.UIWorldMap.DrawTextSdfRotated (`bApplyZoom` is not read); `style` is `this.style`
#[allow(clippy::too_many_arguments)]
pub fn draw_text_sdf_rotated(
    ui: &UIWorldMap,
    style: &WorldMapStyle,
    tm: &TextManager,
    abs: [f64; 2],
    layer_id: Option<&str>,
    text: &str,
    point_of_rotation: [f64; 2],
    [anchor_x, anchor_y]: [f64; 2],
    degrees: f64,
    scale: f64,
    match_perspective: bool,
    rgba: [f64; 4],
) -> Rc<Vec<Run>> {
    let mut vbor = VBORenderer::default();
    let layer = style.get_text_style_layer_or_default(layer_id);
    let ui_font = font_of(&layer);
    let radians = degrees * f64::from((std::f64::consts::PI / 180.0) as f32);
    let (cos_a, sin_a) = (radians.cos(), radians.sin());
    let mut text_layout = TextLayout::default();
    text_layout.set(text, &layer, tm);
    let width = f64::from(text_layout.max_line_length);
    let height = f64::from(
        text_layout
            .num_lines()
            .wrapping_mul(font_height(tm, &layer)),
    );
    let Some(font) = tm.get_font_from_enum(ui_font) else {
        return baked(vbor);
    };
    let font = font.borrow();
    let mut por = point_of_rotation;
    if match_perspective {
        por = to_world(ui, por);
    }
    let dx = width * anchor_x;
    let dy = height * anchor_y;
    let [mut r, mut g, mut b, mut alpha] = rgba;
    if alpha == 0.0 {
        let fill = layer.eval_fill(ui.api_get_zoom_f());
        [r, g, b] = [fill[0].into(), fill[1].into(), fill[2].into()];
        alpha = pz_math::max(fill[3], 0.25).into();
    }
    let is_sdf = tm.is_sdf(ui_font).unwrap_or(false);
    let thick = if is_sdf && r == 1.0 && g == 1.0 && b == 1.0 {
        0.1f32
    } else {
        0.0
    };
    let shader = sdf(
        get_sdf_threshold(cos_a, sin_a, scale) as f32,
        thick,
        if thick > 0.0 { alpha as f32 } else { 0.0 },
    );
    let mut scale = scale;
    if match_perspective {
        scale /= f64::from(ui.api_get_world_scale());
    }
    let color = [r as f32, g as f32, b as f32, alpha as f32];
    let mut last: Option<&crate::zombie::core::fonts::angel_code_font::CharDef> = None;
    for i in 0..text_layout.line_start_end.len() {
        let mut tx = f64::from(text_layout.get_line_offset_x(i));
        let ty = f64::from((i as i32).wrapping_mul(font.get_line_height()));
        for &unit in text_layout.line(i) {
            let mut ch = i32::from(unit);
            if ch == 10 {
                continue;
            }
            if ch as usize >= font.chars.len() {
                ch = 63;
            }
            let Some(Some(def)) = font.chars.get(ch as usize) else {
                continue;
            };
            if let Some(l) = last {
                tx += f64::from(l.get_kerning(ch));
            }
            if def.width > 0 && def.height > 0 {
                let x0 = tx + f64::from(def.xoffset) - dx;
                let y0 = ty + f64::from(def.yoffset) - dy;
                let x1 = x0 + f64::from(def.width);
                let y1 = y0 + f64::from(def.height);
                let points = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
                    .map(|p| get_absolute_position(p, por, cos_a, sin_a, scale, scale));
                if let Some(tex) = &def.image {
                    if color[3] != 0.0 {
                        let points = to_window(ui, points, match_perspective, abs);
                        sdf_quad(&mut vbor, &tex.borrow(), points, shader, color);
                    }
                }
            }
            last = Some(def);
            tx += f64::from(def.xadvance);
        }
    }
    baked(vbor)
}
