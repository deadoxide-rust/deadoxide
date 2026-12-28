//! zombie.worldMap.symbols.SymbolsRenderData and the `render` of WorldMapTextSymbol and WorldMapTextureSymbol: the
//! copies of the symbols on screen that a frame draws, as VBORenderer runs in the map's UI pixels.
//! NOT PORTED: the red cross over a hidden author's shared symbol (no symbol is shared).
use super::symbol_layout::SymbolLayout;
use super::symbols_layout_data::SymbolsLayoutData;
use super::text_layout::font_of;
use super::world_map_base_symbol::{
    display_scale, get_absolute_position, world_origin, ScaleArgs, SymbolContext,
};
use super::world_map_symbols::{WorldMapSymbol, WorldMapSymbols};
use crate::org::joml::matrix4f::Matrix4f;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::opengl::vbo_renderer::{Mode, RunShader, RunTexture, VBORenderer};
use crate::zombie::core::textures::texture::Texture;
use crate::zombie::world_map::ui_world_map::UIWorldMap;
use crate::zombie::world_map::world_map_renderer::Drawer;

/// zombie.worldMap.symbols.WorldMapTextSymbol.getSdfThreshold(cosA, sinA, scale)
pub fn get_sdf_threshold(cos_a: f64, sin_a: f64, scale: f64) -> f64 {
    let lt = get_absolute_position([-5.0, 0.0], [0.0, 0.0], cos_a, sin_a, scale, scale);
    let rt = get_absolute_position([5.0, 0.0], [0.0, 0.0], cos_a, sin_a, scale, scale);
    let distance = (lt[0] - rt[0]).hypot(lt[1] - rt[1]);
    f64::from((0.125 / (distance / 10.0)) as f32)
}

/// A textured quad of the SDF shader (left top, right top, right bottom, left bottom)
pub fn sdf_quad(
    vbor: &mut VBORenderer,
    tex: &Texture,
    points: [[f64; 2]; 4],
    shader: RunShader,
    rgba: [f32; 4],
) {
    vbor.start_run();
    vbor.set_mode(Mode::Quads);
    vbor.set_texture_id(RunTexture::Path(tex.data_path.clone()));
    vbor.set_shader(shader);
    vbor.add_quad(
        points.map(|[x, y]| [x as f32, y as f32]),
        [
            [tex.x_start, tex.y_start],
            [tex.x_end, tex.y_start],
            [tex.x_end, tex.y_end],
            [tex.x_start, tex.y_end],
        ],
        rgba,
    );
    vbor.end_run();
}

/// zombie.worldMap.symbols.SymbolsRenderData, with the Drawer's own `symbolsLayoutData`
#[derive(Debug, Default)]
pub struct SymbolsRenderData {
    symbols: Vec<(WorldMapSymbol, SymbolLayout)>,
    pub mini_map_symbols: bool,
    pub map_editor: bool,
    pub user_editing: bool,
}

impl SymbolsRenderData {
    /// zombie.worldMap.symbols.SymbolsRenderData.renderMain (`symbols` is `ui.symbols`, `layout_data` the view's)
    pub fn render_main(
        &mut self,
        ui: &UIWorldMap,
        symbols: Option<&mut WorldMapSymbols>,
        layout_data: &mut SymbolsLayoutData,
        cx: &SymbolContext,
    ) {
        self.symbols.clear();
        self.mini_map_symbols = layout_data.mini_map_symbols;
        self.map_editor = ui.map_editor;
        self.user_editing = symbols.as_ref().is_some_and(|s| s.user_editing);
        let Some(symbols) = symbols else {
            return;
        };
        layout_data.check_layout(ui, symbols, cx);
        let origin = world_origin(ui);
        let (width, height) = (
            ui.renderer.view.width as f32,
            ui.renderer.view.height as f32,
        );
        for symbol in &mut symbols.symbols {
            if !layout_data.is_symbol_visible(ui, symbol, cx) {
                continue;
            }
            // WorldMapBaseSymbol.isOnScreen
            let layout = layout_data.get_layout(symbol.id()).clone();
            let ui_x = origin[0] + layout.x;
            let ui_y = origin[1] + layout.y;
            let [w, h] = layout_data.size_scaled(symbol, cx);
            if ui_x + w <= 0.0 || ui_x >= width || ui_y + h <= 0.0 || ui_y >= height {
                continue;
            }
            let layout = layout_data.get_layout(symbol.id()).clone();
            self.symbols.push((symbol.create_copy(), layout));
        }
    }

    /// The number of symbols this frame draws
    pub fn len(&self) -> usize {
        self.symbols.len()
    }

    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty()
    }

    /// zombie.worldMap.symbols.SymbolsRenderData.render: the user's symbols, or the others
    pub fn render(
        &self,
        ui: &UIWorldMap,
        drawer: &Drawer,
        cx: &SymbolContext,
        vbor: &mut VBORenderer,
        user_defined: bool,
    ) {
        vbor.end_run();
        let mut proj = Matrix4f::default();
        proj.set_ortho(
            0.0,
            drawer.width as f32,
            drawer.height as f32,
            0.0,
            -1.0,
            1.0,
        );
        vbor.set_matrix(Some(proj));
        for (symbol, layout) in &self.symbols {
            if symbol.base().user_defined == user_defined && !layout.collided {
                match symbol {
                    WorldMapSymbol::Text { .. } => {
                        self.render_text(ui, drawer, cx, vbor, symbol, layout)
                    }
                    WorldMapSymbol::Texture { .. } => {
                        self.render_texture(ui, drawer, cx, vbor, symbol)
                    }
                }
            }
        }
        vbor.end_run();
        vbor.set_matrix(None);
    }

    /// Drawer.worldToUIX and worldToUIY
    fn world_to_ui(ui: &UIWorldMap, drawer: &Drawer, x: f32, y: f32) -> [f32; 2] {
        let r = &ui.renderer;
        let (z, cx, cy) = (drawer.zoom_f, drawer.center_world_x, drawer.center_world_y);
        let mvp = &drawer.model_view_projection;
        [
            r.world_to_ui_x(x, y, z, cx, cy, mvp),
            r.world_to_ui_y(x, y, z, cx, cy, mvp),
        ]
    }

    fn scale_args(&self, drawer: &Drawer) -> ScaleArgs {
        ScaleArgs {
            world_scale: drawer.world_scale,
            mini_map_symbols: self.mini_map_symbols,
        }
    }

    /// zombie.worldMap.symbols.WorldMapBaseSymbol.getColor
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    fn color(&self, ui: &UIWorldMap, drawer: &Drawer, symbol: &WorldMapSymbol) -> [f32; 4] {
        let base = symbol.base();
        if base.user_defined && ui.renderer.get_boolean("DimUnsharedSymbols") {
            [0.25, 0.25, 0.25, 0.5]
        } else if !(base.min_zoom() > drawer.zoom_f) && !(base.max_zoom() < drawer.zoom_f) {
            [base.r, base.g, base.b, base.a]
        } else {
            let alpha = if self.map_editor || (self.user_editing && base.user_defined) {
                0.25
            } else {
                let mut frac = 0.0f32;
                if base.min_zoom() > drawer.zoom_f {
                    frac = pz_math::min(base.min_zoom() - drawer.zoom_f, 0.5) / 0.5;
                }
                if base.max_zoom() < drawer.zoom_f {
                    frac = pz_math::min(drawer.zoom_f - base.max_zoom(), 0.5) / 0.5;
                }
                pz_math::lerp(1.0, 0.0, frac)
            };
            [base.r, base.g, base.b, alpha]
        }
    }

    /// zombie.worldMap.symbols.WorldMapTextureSymbol.render
    fn render_texture(
        &self,
        ui: &UIWorldMap,
        drawer: &Drawer,
        cx: &SymbolContext,
        vbor: &mut VBORenderer,
        symbol: &WorldMapSymbol,
    ) {
        let mut symbol = symbol.clone();
        symbol.check_texture(cx.symbol_texture);
        let color = self.color(ui, drawer, &symbol);
        let WorldMapSymbol::Texture {
            base,
            texture: Some(texture),
            ..
        } = &symbol
        else {
            return;
        };
        let dx = f64::from(base.width * base.anchor_x);
        let dy = f64::from(base.height * base.anchor_y);
        let mut scale = display_scale(base, None, self.scale_args(drawer), cx.tm);
        if base.match_perspective {
            scale /= drawer.world_scale;
        }
        let mut por = [f64::from(base.x), f64::from(base.y)];
        if !base.match_perspective {
            let [x, y] = Self::world_to_ui(ui, drawer, base.x, base.y);
            por = [x.into(), y.into()];
        }
        let x0 = 0.0 - dx;
        let y0 = 0.0 - dy;
        let x1 = x0 + f64::from(base.width);
        let y1 = y0 + f64::from(base.height);
        let (cos_a, sin_a) = base.cos_sin();
        let s = f64::from(scale);
        let mut points = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
            .map(|p| get_absolute_position(p, por, cos_a, sin_a, s, s));
        if base.match_perspective {
            for p in &mut points {
                let [x, y] = Self::world_to_ui(ui, drawer, p[0] as f32, p[1] as f32);
                *p = [x.into(), y.into()];
            }
        }
        sdf_quad(
            vbor,
            &texture.borrow(),
            points,
            RunShader::Sdf {
                threshold: 0.1,
                shadow: 0.0,
                outline_thick: 0.5,
                outline_color: [0.0; 4],
            },
            color,
        );
    }

    /// zombie.worldMap.symbols.WorldMapTextSymbol.render and DrawTextRotated
    fn render_text(
        &self,
        ui: &UIWorldMap,
        drawer: &Drawer,
        cx: &SymbolContext,
        vbor: &mut VBORenderer,
        symbol: &WorldMapSymbol,
        layout: &SymbolLayout,
    ) {
        let base = symbol.base();
        let Some(layer) = layout.text_layout.text_layer.as_ref() else {
            return;
        };
        let radians = base.rotation * (std::f64::consts::PI / 180.0) as f32;
        let [mut r, mut g, mut b, mut a] = layer.eval_fill(drawer.zoom_f);
        if symbol.has_custom_color() {
            (r, g, b) = (base.r, base.g, base.b);
        }
        if base.user_defined && ui.renderer.get_boolean("DimUnsharedSymbols") {
            a = 0.25;
        }
        if a < 0.25 && (self.map_editor || (self.user_editing && base.user_defined)) {
            a = 0.25;
        }
        if a <= 0.0 {
            return;
        }
        let text_scale = display_scale(base, Some(layer), self.scale_args(drawer), cx.tm);
        let mut scale = text_scale;
        if base.match_perspective {
            scale /= drawer.world_scale;
        }
        let mut por = [base.x, base.y];
        if !base.match_perspective {
            por = Self::world_to_ui(ui, drawer, por[0], por[1]);
        }
        let por = [f64::from(por[0]), f64::from(por[1])];
        let (cos_a, sin_a) = (f64::from(radians).cos(), f64::from(radians).sin());
        let ui_font = font_of(layer);
        let Some(font) = cx.tm.get_font_from_enum(ui_font) else {
            return;
        };
        let font = font.borrow();
        let is_sdf = cx.tm.is_sdf(ui_font).unwrap_or(false);
        let thick = if is_sdf && r == 1.0 && g == 1.0 && b == 1.0 {
            0.1f32
        } else {
            0.0
        };
        let (symbol_cos, symbol_sin) = base.cos_sin();
        let shader = RunShader::Sdf {
            threshold: get_sdf_threshold(symbol_cos, symbol_sin, text_scale.into()) as f32,
            shadow: 0.0,
            outline_thick: (1.0 - thick) / 2.0,
            outline_color: [1.0 - r, 1.0 - g, 1.0 - b, if thick > 0.0 { a } else { 0.0 }],
        };
        // the copy's layout already holds the width the original reads from `this.width`
        let text_layout = &layout.text_layout;
        let dx = f64::from(base.width * base.anchor_x);
        let dy = f64::from(base.height * base.anchor_y);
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
                    let s = f64::from(scale);
                    let mut points = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
                        .map(|p| get_absolute_position(p, por, cos_a, sin_a, s, s));
                    if base.match_perspective {
                        for p in &mut points {
                            let [x, y] = Self::world_to_ui(ui, drawer, p[0] as f32, p[1] as f32);
                            *p = [x.into(), y.into()];
                        }
                    }
                    if let Some(tex) = &def.image {
                        sdf_quad(vbor, &tex.borrow(), points, shader, [r, g, b, a]);
                    }
                }
                last = Some(def);
                tx += f64::from(def.xadvance);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sdf_threshold_is_an_eighth_of_a_pixel_at_scale_one() {
        assert_eq!(get_sdf_threshold(1.0, 0.0, 1.0), 0.125);
        assert_eq!(get_sdf_threshold(0.0, 1.0, 2.0), 0.0625);
    }
}
