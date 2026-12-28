//! The symbol state of one UIWorldMap: `UIWorldMap.symbols` and `symbolsLayoutData`, and the Drawer's
//! `symbolsRenderData` and its layout copy.
use std::rc::Rc;

use super::symbols_layout_data::SymbolsLayoutData;
use super::symbols_render_data::SymbolsRenderData;
use super::world_map_base_symbol::SymbolContext;
use super::world_map_symbols::SymbolsRef;
use crate::se::krka::kahlua::vm::object::Userdata;
use crate::zombie::core::opengl::vbo_renderer::VBORenderer;
use crate::zombie::world_map::ui_world_map::UIWorldMap;
use crate::zombie::world_map::world_map_renderer::Drawer;

#[derive(Default)]
pub struct SymbolsState {
    /// zombie.worldMap.UIWorldMap.symbols: the current MapItem's
    pub symbols: Option<SymbolsRef>,
    pub layout: SymbolsLayoutData,
    pub render_data: SymbolsRenderData,
    /// Each UIWorldMapV1/V2/V3's `symbolsV1` and `symbolsV2`, by (version of the map API, V1 symbols API)
    pub apis: Vec<((u8, bool), Rc<dyn Userdata>)>,
}

impl SymbolsState {
    /// zombie.worldMap.UIWorldMap.checkSymbolsLayout
    pub fn check_layout(&mut self, ui: &UIWorldMap, cx: &SymbolContext) {
        if let Some(symbols) = &self.symbols {
            self.layout.check_layout(ui, &mut symbols.borrow_mut(), cx);
        }
    }

    /// What WorldMapRenderer.Drawer.init does for the symbols (SymbolsRenderData.renderMain)
    pub fn init(&mut self, ui: &UIWorldMap, cx: &SymbolContext) {
        let mut symbols = self.symbols.as_ref().map(|s| s.borrow_mut());
        self.render_data
            .render_main(ui, symbols.as_deref_mut(), &mut self.layout, cx);
    }

    /// One of the Drawer's two symbol passes (`renderer.getBoolean("Symbols")`): the game's annotations first
    /// (`user_defined` false, under the visited cells), then the user's (true, after them).
    pub fn render(
        &self,
        ui: &UIWorldMap,
        drawer: &Drawer,
        cx: &SymbolContext,
        vbor: &mut VBORenderer,
        user_defined: bool,
    ) {
        if ui.renderer.get_boolean("Symbols") {
            self.render_data.render(ui, drawer, cx, vbor, user_defined);
        }
    }
}
