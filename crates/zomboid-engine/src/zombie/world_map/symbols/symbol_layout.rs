//! zombie.worldMap.symbols.SymbolLayout: where one symbol lies in one map view.
use super::text_layout::TextLayout;

/// zombie.worldMap.symbols.SymbolLayout (`isAuthorHidden` is only ever true for a shared symbol: not kept)
#[derive(Clone, Debug, Default)]
pub struct SymbolLayout {
    pub x: f32,
    pub y: f32,
    pub collided: bool,
    pub text_layout: TextLayout,
}
