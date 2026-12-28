//! zombie.worldMap.symbols.SymbolsLayoutData: the layout of every symbol in a map view, redone when the symbols, the
//! zoom or the view change. Also WorldMapSymbols.isSymbolVisible and hitTest, which read it.
use std::collections::HashMap;

use super::symbol_layout::SymbolLayout;
use super::world_map_base_symbol::{
    is_visible, layout_symbol, outline_points, size_scaled, test_point_in_triangle,
    ui_display_scale, world_origin, ScaleArgs, SymbolContext,
};
use super::world_map_symbol_collisions::WorldMapSymbolCollisions;
use super::world_map_symbols::{WorldMapSymbol, WorldMapSymbols};
use crate::org::joml::matrix4f::Matrix4f;
use crate::zombie::world_map::ui_world_map::UIWorldMap;

/// zombie.worldMap.symbols.SymbolsLayoutData
#[derive(Debug)]
pub struct SymbolsLayoutData {
    modification_count: i64,
    pub collision: WorldMapSymbolCollisions,
    pub world_scale: f32,
    /// `layoutRotation`: the model view (a rotation only) the layout was made with
    layout_rotation: Matrix4f,
    pub isometric: bool,
    pub mini_map_symbols: bool,
    symbol_to_layout: HashMap<u64, SymbolLayout>,
}

impl Default for SymbolsLayoutData {
    fn default() -> Self {
        SymbolsLayoutData {
            modification_count: -1,
            collision: WorldMapSymbolCollisions::default(),
            world_scale: 0.0,
            layout_rotation: Matrix4f::default(),
            isometric: true,
            mini_map_symbols: false,
            symbol_to_layout: HashMap::new(),
        }
    }
}

impl SymbolsLayoutData {
    pub fn scale_args(&self) -> ScaleArgs {
        ScaleArgs {
            world_scale: self.world_scale,
            mini_map_symbols: self.mini_map_symbols,
        }
    }

    /// zombie.worldMap.symbols.SymbolsLayoutData.getLayout: made empty on first use
    pub fn get_layout(&mut self, id: u64) -> &mut SymbolLayout {
        self.symbol_to_layout.entry(id).or_default()
    }

    /// zombie.worldMap.symbols.SymbolsLayoutData.checkLayout
    pub fn check_layout(
        &mut self,
        ui: &UIWorldMap,
        symbols: &mut WorldMapSymbols,
        cx: &SymbolContext,
    ) {
        let q = ui.renderer.view.model_view;
        let world_scale = ui.api_get_world_scale();
        let isometric = ui.renderer.get_boolean("Isometric");
        let mini_map_symbols = ui.renderer.get_boolean("MiniMapSymbols");
        if self.modification_count == symbols.modification_count
            && self.world_scale == world_scale
            && self.isometric == isometric
            && self.mini_map_symbols == mini_map_symbols
            && self.layout_rotation == q
        {
            return;
        }
        self.modification_count = symbols.modification_count;
        self.world_scale = world_scale;
        self.isometric = isometric;
        self.mini_map_symbols = mini_map_symbols;
        self.layout_rotation = q;
        let origin = world_origin(ui);
        self.symbol_to_layout.clear();
        self.collision.clear();
        let args = self.scale_args();
        let mut collided = false;
        for symbol in &mut symbols.symbols {
            let layout = self.symbol_to_layout.entry(symbol.id()).or_default();
            layout_symbol(symbol, ui, &mut self.collision, origin, layout, args, cx);
            collided |= layout.collided;
        }
        if collided {
            for (i, symbol) in symbols.symbols.iter().enumerate() {
                let layout = self.symbol_to_layout.entry(symbol.id()).or_default();
                if !layout.collided && self.collision.is_collision(i) {
                    layout.collided = true;
                }
            }
        }
    }

    /// `symbol.widthScaled(ui)` and `heightScaled(ui)`
    pub fn size_scaled(&mut self, symbol: &mut WorldMapSymbol, cx: &SymbolContext) -> [f32; 2] {
        let args = self.scale_args();
        let layout = self.symbol_to_layout.entry(symbol.id()).or_default();
        size_scaled(symbol, layout, args, cx)
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.isSymbolVisible
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    pub fn is_symbol_visible(
        &mut self,
        ui: &UIWorldMap,
        symbol: &mut WorldMapSymbol,
        cx: &SymbolContext,
    ) -> bool {
        let [w, h] = self.size_scaled(symbol, cx);
        !(w < 10.0) && !(h < 10.0) && is_visible(symbol, ui, self.mini_map_symbols)
    }

    /// zombie.worldMap.symbols.WorldMapBaseSymbol.getOutlinePoints(UIWorldMap, ...)
    pub fn outline_points(
        &mut self,
        ui: &UIWorldMap,
        symbol: &WorldMapSymbol,
        cx: &SymbolContext,
    ) -> [[f64; 2]; 4] {
        let args = self.scale_args();
        let scale = ui_display_scale(symbol, args, cx);
        let origin = world_origin(ui);
        let layout = self.symbol_to_layout.entry(symbol.id()).or_default();
        outline_points(
            symbol.base(),
            layout,
            origin,
            scale,
            args.world_scale,
            |x, y| [ui.api_world_to_ui_x(x, y), ui.api_world_to_ui_y(x, y)],
        )
    }

    /// zombie.worldMap.symbols.WorldMapSymbols.hitTest: `layout_symbols` is `ui.symbols` (what checkSymbolsLayout lays
    /// out; `None` when it is `symbols` itself). -1 for none.
    pub fn hit_test(
        &mut self,
        ui: &UIWorldMap,
        symbols: &mut WorldMapSymbols,
        ui_x: f32,
        ui_y: f32,
        cx: &SymbolContext,
    ) -> i32 {
        let mut closest_dist = f32::MAX;
        let mut closest_index = -1i32;
        for (i, symbol) in symbols.symbols.iter_mut().enumerate() {
            if !self.is_symbol_visible(ui, symbol, cx)
                || !(symbol.base().user_defined || ui.map_editor)
            {
                continue;
            }
            let layout = self.get_layout(symbol.id());
            let (lx, ly, collided) = (layout.x, layout.y, layout.collided);
            if collided {
                let [w, h] = self.size_scaled(symbol, cx);
                let x1 = lx + (w / 2.0 - 1.5);
                let y1 = ly + (h / 2.0 - 1.5);
                let x2 = x1 + 6.0;
                let y2 = y1 + 6.0;
                let dx = f64::from(ui_x - (x1 + x2) / 2.0);
                let dy = f64::from(ui_y - (y1 + y2) / 2.0);
                let dist = (dx * dx + dy * dy) as f32;
                if dist < closest_dist {
                    closest_dist = dist;
                    closest_index = i as i32;
                }
            }
            let [lt, rt, rb, lb] = self
                .outline_points(ui, symbol, cx)
                .map(|[x, y]| [x as f32, y as f32]);
            let p = [ui_x, ui_y];
            if test_point_in_triangle(p, lt, rt, rb) || test_point_in_triangle(p, lt, rb, lb) {
                return i as i32;
            }
        }
        if closest_index != -1 && closest_dist < 100.0 {
            closest_index
        } else {
            -1
        }
    }
}
