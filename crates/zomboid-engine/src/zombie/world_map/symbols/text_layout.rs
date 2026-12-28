//! zombie.worldMap.symbols.TextLayout: a symbol's text split into lines and measured in its layer's font. Text is in
//! Java chars (UTF-16 units).
use std::rc::Rc;

use crate::zombie::ui::text_manager::TextManager;
use crate::zombie::ui::ui_font::UIFont;
use crate::zombie::world_map::styles::StyleLayer;

/// zombie.worldMap.styles.WorldMapTextStyleLayer.getFont
pub fn font_of(layer: &StyleLayer) -> Option<UIFont> {
    layer.font.borrow().and_then(UIFont::from_string)
}

/// zombie.ui.TextManager.getFontHeight of the layer's font; 1 before the fonts are read (the original throws)
pub fn font_height(tm: &TextManager, layer: &StyleLayer) -> i32 {
    tm.get_font_height(font_of(layer)).unwrap_or(1)
}

/// zombie.worldMap.symbols.TextLayout
#[derive(Clone, Debug, Default)]
pub struct TextLayout {
    pub text: Option<String>,
    pub text_without_formatting: Vec<u16>,
    /// first and last char of each line (inclusive)
    pub line_start_end: Vec<(i16, i16)>,
    pub line_length: Vec<i16>,
    pub text_layer: Option<Rc<StyleLayer>>,
    pub max_line_length: i32,
}

impl TextLayout {
    /// zombie.worldMap.symbols.TextLayout.set(String, WorldMapTextStyleLayer)
    pub fn set(&mut self, text: &str, layer: &Rc<StyleLayer>, tm: &TextManager) {
        let same_layer = self
            .text_layer
            .as_ref()
            .is_some_and(|l| Rc::ptr_eq(l, layer));
        if same_layer && self.text.as_deref() == Some(text) {
            return;
        }
        self.split_lines(text);
        self.calculate_line_lengths(layer, tm);
    }

    /// zombie.worldMap.symbols.TextLayout.splitLines
    pub fn split_lines(&mut self, text: &str) {
        self.text = Some(text.to_string());
        self.text_without_formatting = text
            .replace("<br>", "\n")
            .replace("<BR>", "\n")
            .encode_utf16()
            .collect();
        self.line_start_end.clear();
        let mut line_start: i16 = 0;
        let mut line_end: i16 = 0;
        for (i, &ch) in self.text_without_formatting.iter().enumerate() {
            if ch == u16::from(b'\n') {
                self.line_start_end
                    .push((line_start, (i as i32 - 1) as i16));
                line_start = (i + 1) as i16;
                line_end = line_start;
            } else {
                line_end = i as i16;
            }
        }
        if (line_start as i32) < self.text_without_formatting.len() as i32 {
            self.line_start_end.push((line_start, line_end));
        }
    }

    /// zombie.worldMap.symbols.TextLayout.calculateLineLengths
    pub fn calculate_line_lengths(&mut self, layer: &Rc<StyleLayer>, tm: &TextManager) {
        self.text_layer = Some(layer.clone());
        self.max_line_length = 0;
        self.line_length.clear();
        for i in 0..self.line_start_end.len() {
            let w = tm
                .measure_string_x(font_of(layer), Some(self.line(i)))
                .unwrap_or(0) as i16;
            self.line_length.push(w);
            self.max_line_length = self.max_line_length.max(i32::from(w));
        }
    }

    pub fn num_lines(&self) -> i32 {
        self.line_start_end.len() as i32
    }

    /// `textWithoutFormatting.substring(first, last + 1)` of a line
    pub fn line(&self, i: usize) -> &[u16] {
        let (start, end) = self.line_start_end[i];
        let start = start.max(0) as usize;
        let end = (end as i32 + 1).max(start as i32) as usize;
        self.text_without_formatting.get(start..end).unwrap_or(&[])
    }

    /// zombie.worldMap.symbols.TextLayout.getLineOffsetX
    pub fn get_line_offset_x(&self, i: usize) -> f32 {
        (self.max_line_length - i32::from(self.line_length[i])) as f32 / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_break_at_br_and_newline_and_a_trailing_one_adds_none() {
        let mut t = TextLayout::default();
        t.split_lines("ab<br>\ncd<BR>");
        assert_eq!(t.line_start_end, [(0, 1), (3, 2), (4, 5)]);
        assert_eq!(t.line(1), [0u16; 0]);
        assert_eq!(t.line(2), [u16::from(b'c'), u16::from(b'd')]);
    }
}
