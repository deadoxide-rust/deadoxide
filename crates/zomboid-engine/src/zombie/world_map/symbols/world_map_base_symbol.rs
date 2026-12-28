//! zombie.worldMap.symbols.WorldMapBaseSymbol with WorldMapTextSymbol's and WorldMapTextureSymbol's overrides: the
//! parts that depend on a map view (scale, layout, size, visibility, outline). Drawing is in symbols_render_data.rs.
use std::rc::Rc;

use super::symbol_layout::SymbolLayout;
use super::text_layout::font_height;
use super::world_map_symbol_collisions::WorldMapSymbolCollisions;
use super::world_map_symbols::{SymbolTexture, WorldMapBaseSymbol, WorldMapSymbol};
use crate::zombie::ui::text_manager::TextManager;
use crate::zombie::world_map::styles::{StyleLayer, WorldMapStyle};
use crate::zombie::world_map::ui_world_map::UIWorldMap;

/// What the original reads from its singletons while it lays out and draws symbols.
pub struct SymbolContext<'a> {
    pub tm: &'a TextManager,
    /// `ui.getAPI().getStyle()`
    pub style: &'a WorldMapStyle,
    /// Translator.getText
    pub translate: &'a dyn Fn(&str) -> String,
    /// `LuaManager.GlobalObject.getPlayer()` has CharacterTrait.ILLITERATE
    pub illiterate: bool,
    /// MapSymbolDefinitions.getSymbolById and Texture.getSharedTexture, with their fallbacks
    pub symbol_texture: &'a dyn Fn(&str) -> SymbolTexture,
}

/// What `getDisplayScale` reads: of the layout data (`ui` form) or of the Drawer and its render data.
#[derive(Clone, Copy, Debug)]
pub struct ScaleArgs {
    pub world_scale: f32,
    pub mini_map_symbols: bool,
}

/// zombie.worldMap.symbols.DoublePoint
pub type DoublePoint = [f64; 2];

/// zombie.worldMap.symbols.WorldMapBaseSymbol.getAbsolutePosition
#[allow(clippy::too_many_arguments)]
pub fn get_absolute_position(
    local: [f64; 2],
    rotation_point: [f64; 2],
    cos_a: f64,
    sin_a: f64,
    scale_x: f64,
    scale_y: f64,
) -> DoublePoint {
    let x = local[0] * scale_x;
    let y = local[1] * scale_y;
    [
        rotation_point[0] + x * cos_a + y * sin_a,
        rotation_point[1] - x * sin_a + y * cos_a,
    ]
}

/// zombie.worldMap.UIWorldMapV1.worldOriginX and worldOriginY
pub fn world_origin(ui: &UIWorldMap) -> [f32; 2] {
    let r = &ui.renderer;
    let v = &r.view;
    let args = (v.display_zoom_f, v.center_world_x, v.center_world_y);
    [
        r.world_to_ui_x(0.0, 0.0, args.0, args.1, args.2, &v.model_view_projection),
        r.world_to_ui_y(0.0, 0.0, args.0, args.1, args.2, &v.model_view_projection),
    ]
}

/// zombie.worldMap.symbols.WorldMapTextSymbol.getTranslatedText
pub fn translated_text(symbol: &WorldMapSymbol, cx: &SymbolContext) -> String {
    let WorldMapSymbol::Text {
        text, translated, ..
    } = symbol
    else {
        return String::new();
    };
    let text = if *translated {
        text.clone()
    } else {
        (cx.translate)(text)
    };
    if cx.illiterate {
        question_marks(&text)
    } else {
        text
    }
}

/// zombie.worldMap.symbols.WorldMapTextSymbol.getUntranslatedText: null for a translated text
pub fn untranslated_text(symbol: &WorldMapSymbol, illiterate: bool) -> Option<String> {
    let WorldMapSymbol::Text {
        text, translated, ..
    } = symbol
    else {
        return None;
    };
    if *translated {
        None
    } else if illiterate {
        Some(question_marks(text))
    } else {
        Some(text.clone())
    }
}

/// `text.replaceAll("[^ ]", "?")`
fn question_marks(text: &str) -> String {
    text.chars()
        .map(|c| if c == ' ' { ' ' } else { '?' })
        .collect()
}

/// zombie.worldMap.symbols.WorldMapTextSymbol.getStyleLayer
pub fn style_layer(symbol: &WorldMapSymbol, style: &WorldMapStyle) -> Rc<StyleLayer> {
    style.get_text_style_layer_or_default(Some(symbol.layer_id()))
}

/// zombie.worldMap.symbols.WorldMapBaseSymbol.getDisplayScale and WorldMapTextSymbol's: `text_layer` is the layer the
/// caller's form uses (the style's for `ui`, the layout's for a Drawer).
pub fn display_scale(
    base: &WorldMapBaseSymbol,
    text_layer: Option<&StyleLayer>,
    args: ScaleArgs,
    tm: &TextManager,
) -> f32 {
    if let Some(layer) = text_layer {
        let mut scale = layer.calculate_scale(font_height(tm, layer));
        if base.scale > 0.0 {
            scale *= base.scale;
        }
        if base.apply_zoom {
            scale *= args.world_scale;
        }
        return scale;
    }
    let scale = if base.scale > 0.0 { base.scale } else { 1.0 };
    if base.apply_zoom {
        if args.mini_map_symbols {
            crate::zombie::core::math::pz_math::min(args.world_scale, 1.0)
        } else {
            args.world_scale * scale
        }
    } else {
        scale
    }
}

/// getDisplayScale(UIWorldMap)
pub fn ui_display_scale(symbol: &WorldMapSymbol, args: ScaleArgs, cx: &SymbolContext) -> f32 {
    let layer =
        matches!(symbol, WorldMapSymbol::Text { .. }).then(|| style_layer(symbol, cx.style));
    display_scale(symbol.base(), layer.as_deref(), args, cx.tm)
}

/// zombie.worldMap.symbols.WorldMapBaseSymbol.widthScaled and heightScaled (the text symbol's set `width` and `height`
/// from its layout first)
pub fn size_scaled(
    symbol: &mut WorldMapSymbol,
    layout: &mut SymbolLayout,
    args: ScaleArgs,
    cx: &SymbolContext,
) -> [f32; 2] {
    if matches!(symbol, WorldMapSymbol::Text { .. }) {
        let layer = style_layer(symbol, cx.style);
        let text = translated_text(symbol, cx);
        layout.text_layout.set(&text, &layer, cx.tm);
        let lines = layout.text_layout.num_lines();
        let height = lines.wrapping_mul(font_height(cx.tm, &layer));
        let base = symbol.base_mut();
        base.width = layout.text_layout.max_line_length as f32;
        base.height = height as f32;
    }
    let scale = ui_display_scale(symbol, args, cx);
    let base = symbol.base();
    [base.width * scale, base.height * scale]
}

/// zombie.worldMap.symbols.WorldMapBaseSymbol.layout with the text symbol's (its TextLayout) and the texture symbol's
/// (checkTexture) before it
#[allow(clippy::too_many_arguments)]
pub fn layout_symbol(
    symbol: &mut WorldMapSymbol,
    ui: &UIWorldMap,
    collisions: &mut WorldMapSymbolCollisions,
    origin: [f32; 2],
    layout: &mut SymbolLayout,
    args: ScaleArgs,
    cx: &SymbolContext,
) {
    symbol.check_texture(cx.symbol_texture);
    if matches!(symbol, WorldMapSymbol::Text { .. }) {
        let layer = style_layer(symbol, cx.style);
        let text = translated_text(symbol, cx);
        layout.text_layout.set(&text, &layer, cx.tm);
    }
    let (wx, wy) = (symbol.base().x, symbol.base().y);
    let x = ui.api_world_to_ui_x(wx, wy) - origin[0];
    let y = ui.api_world_to_ui_y(wx, wy) - origin[1];
    let [w, h] = size_scaled(symbol, layout, args, cx);
    let base = symbol.base();
    layout.x = x - w * base.anchor_x;
    layout.y = y - h * base.anchor_y;
    layout.collided = collisions.add_box(layout.x, layout.y, w, h, base.collide);
}

/// zombie.worldMap.symbols.WorldMapBaseSymbol.isVisible(UIWorldMap) (and the text symbol's): the shared-symbol
/// branches are unreachable
pub fn is_visible(symbol: &WorldMapSymbol, ui: &UIWorldMap, mini_map_symbols: bool) -> bool {
    if matches!(symbol, WorldMapSymbol::Text { .. }) && mini_map_symbols {
        return false;
    }
    let base = symbol.base();
    if !base.user_defined && !ui.renderer.get_boolean("PlaceNames") {
        false
    } else {
        base.visible
    }
}

/// zombie.worldMap.symbols.WorldMapBaseSymbol.getOutlinePoints: left top, right top, right bottom, left bottom.
/// `scale` is the form's getDisplayScale, `world_scale` its getLayoutWorldScale, `world_to_ui` its worldToUIX/Y.
#[allow(clippy::too_many_arguments)]
pub fn outline_points(
    base: &WorldMapBaseSymbol,
    layout: &SymbolLayout,
    origin: [f32; 2],
    scale: f32,
    world_scale: f32,
    world_to_ui: impl Fn(f32, f32) -> [f32; 2],
) -> [DoublePoint; 4] {
    let mut scale = scale;
    let mut por = [
        f64::from(origin[0] + layout.x + base.width * base.anchor_x * scale),
        f64::from(origin[1] + layout.y + base.height * base.anchor_y * scale),
    ];
    if base.match_perspective {
        scale /= world_scale;
        por = [f64::from(base.x), f64::from(base.y)];
    }
    let (cos_a, sin_a) = base.cos_sin();
    let left = 0.0 - base.width * base.anchor_x;
    let top = 0.0 - base.height * base.anchor_y;
    let right = base.width * (1.0 - base.anchor_x);
    let bottom = base.height * (1.0 - base.anchor_y);
    let s = f64::from(scale);
    let mut points = [[left, top], [right, top], [right, bottom], [left, bottom]]
        .map(|[x, y]| get_absolute_position([x.into(), y.into()], por, cos_a, sin_a, s, s));
    if base.match_perspective {
        for p in &mut points {
            let [x, y] = world_to_ui(p[0] as f32, p[1] as f32);
            *p = [x.into(), y.into()];
        }
    }
    points
}

/// zombie.characters.animals.pathfind.Mesh.testPointInTriangle with z = 0: the sign bits of its three floats
#[allow(clippy::eq_op)]
pub fn test_point_in_triangle(p: [f32; 2], v0: [f32; 2], v1: [f32; 2], v2: [f32; 2]) -> bool {
    let e10 = [v1[0] - v0[0], v1[1] - v0[1], 0.0f32 - 0.0];
    let e20 = [v2[0] - v0[0], v2[1] - v0[1], 0.0f32 - 0.0];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let a = dot(e10, e10);
    let b = dot(e10, e20);
    let c = dot(e20, e20);
    let ac_minus_bb = a * c - b * b;
    let vp = [p[0] - v0[0], p[1] - v0[1], 0.0f32 - 0.0];
    let d = dot(vp, e10);
    let e = dot(vp, e20);
    let x = d * c - e * b;
    let y = e * a - d * b;
    let z = x + y - ac_minus_bb;
    // Float.floatToIntBits: every NaN is the positive canonical one
    let negative = |v: f32| !v.is_nan() && v.is_sign_negative();
    negative(z) && !negative(x) && !negative(y)
}
