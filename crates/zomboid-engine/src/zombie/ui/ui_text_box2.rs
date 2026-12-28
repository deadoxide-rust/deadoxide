//! zombie.ui.UITextBox2: the text entry box ISTextEntryBox makes (`javaObject`). Ported: the constructor without a
//! frame, SetText, update, Paginate and the field setters the Lua calls. Not ported: the frame (`UINineGrid`, a
//! `hasFrame` box) and the highlight lines (nothing sets one). Its keyboard, mouse and clipboard are in
//! `zombie::lua::text_entry`.
use std::cell::RefCell;

use super::ui_element::{UIElement, UIElementObject};
use super::ui_font::UIFont;
use crate::se::krka::kahlua::vm::object::{JavaClass, Userdata};
use crate::zombie::lua::exposer::class_named;
use crate::zombie::ui::text_manager::TextManager;
use crate::zombie::ui::ui_transition::UITransition;

/// Java's String.length (UTF-16 units).
fn len16(s: &str) -> i32 {
    i32::try_from(s.encode_utf16().count()).unwrap_or(i32::MAX)
}

/// Java's String.substring(begin, end) over UTF-16 units (callers keep the bounds in range).
fn substring(u: &[u16], begin: usize, end: usize) -> Vec<u16> {
    u[begin.min(u.len())..end.min(u.len())].to_vec()
}

/// Java's String.indexOf(String, int) for one UTF-16 unit.
fn index_of(u: &[u16], c: u16, from: usize) -> Option<usize> {
    u.iter()
        .enumerate()
        .skip(from)
        .find(|(_, x)| **x == c)
        .map(|(i, _)| i)
}

const NPE: &str = "java.lang.NullPointerException";

/// The fields of zombie.ui.UITextBox2 besides its UIElement part (their initialisers in `Default`).
#[derive(Clone, Debug, PartialEq)]
pub struct UITextBox2 {
    pub lines: Vec<String>,
    pub text_offset_of_line_start: Vec<i32>,
    pub text: String,
    pub internal_text: String,
    pub font: Option<UIFont>,
    pub center_vertically: bool,
    pub doing_text_entry: bool,
    pub text_entry_cursor_pos: i32,
    pub text_entry_max_length: i32,
    pub is_editable: bool,
    pub is_selectable: bool,
    pub cursor_line: i32,
    pub multiple_line: bool,
    pub to_selection_index: i32,
    pub mask: bool,
    pub ignore_first: bool,
    pub selecting_range: bool,
    pub blink_frame: f32,
    pub blink_state: bool,
    pub has_frame: bool,
    pub num_visible_lines: i32,
    pub top_line_index: i32,
    /// `textColor` (r, g, b, a)
    pub text_color: [f32; 4],
    pub max_text_length: i32,
    pub force_upper_case: bool,
    pub x_offset: i32,
    pub max_lines: i32,
    pub only_numbers: bool,
    pub only_text: bool,
    /// `clearButtonTexture != null` (Texture.getSharedTexture of the close button)
    pub clear_button_texture: bool,
    pub clear_button_size: i32,
    pub clear_button: bool,
    /// `clearButtonTransition != null`
    pub clear_button_transition: bool,
    /// `clearButtonTransition`'s fade state (the bool above records whether it was allocated).
    pub clear_button_fade: UITransition,
    pub wrap_lines: bool,
    pub placeholder_text: Option<String>,
    pub placeholder_text_color: [f32; 4],
    pub always_paginate: bool,
    pub text_changed: bool,
    pub paginate_width: i32,
    pub paginate_font: Option<UIFont>,
}

impl Default for UITextBox2 {
    fn default() -> Self {
        UITextBox2 {
            lines: Vec::new(),
            text_offset_of_line_start: Vec::new(),
            text: String::new(),
            internal_text: String::new(),
            font: None,
            center_vertically: false,
            doing_text_entry: false,
            text_entry_cursor_pos: 0,
            text_entry_max_length: 2000,
            is_editable: false,
            is_selectable: false,
            cursor_line: 0,
            multiple_line: false,
            to_selection_index: 0,
            mask: false,
            ignore_first: false,
            selecting_range: false,
            blink_frame: 12.0,
            blink_state: true,
            has_frame: false,
            num_visible_lines: 0,
            top_line_index: 0,
            text_color: [1.0, 1.0, 1.0, 1.0],
            max_text_length: -1,
            force_upper_case: false,
            x_offset: 0,
            max_lines: 1,
            only_numbers: false,
            only_text: false,
            clear_button_texture: false,
            clear_button_size: 0,
            clear_button: false,
            clear_button_transition: false,
            clear_button_fade: UITransition::default(),
            wrap_lines: true,
            placeholder_text: None,
            placeholder_text_color: [0.5, 0.5, 0.5, 1.0],
            always_paginate: true,
            text_changed: false,
            paginate_width: -1,
            paginate_font: None,
        }
    }
}

impl UITextBox2 {
    /// zombie.ui.UITextBox2(UIFont, int, int, int, int, String, boolean) without a frame (`Err` for one: UINineGrid
    /// is not ported): `super()`, the font and position, `SetText(text)` (its update runs on a 0x0 element, so it
    /// grows the height to one line), then the size set as fields, `numVisibleLines = 10`, `topLineIndex = 0`,
    /// Paginate, the entry fields, the clear button's texture (`has_clear_texture`: what Texture.getSharedTexture of
    /// `media/ui/inventoryPanes/Button_Close.png` found) and size (`getFontHeight(font) - 4`). Returns the element,
    /// the box and whether `setYScroll` changed the scroll (the caller runs onScrollPosChanged).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tm: &TextManager,
        font: Option<UIFont>,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        text: Option<&str>,
        has_frame: bool,
        has_clear_texture: bool,
    ) -> Result<(UIElement, UITextBox2), String> {
        if has_frame {
            return Err("not ported: UITextBox2 with a frame (UINineGrid)".into());
        }
        let mut e = UIElement::new(None);
        let mut b = UITextBox2 {
            font,
            ..UITextBox2::default()
        };
        e.x = f64::from(x);
        e.y = f64::from(y);
        b.set_text(&mut e, tm, text)?;
        e.width = width as f32;
        e.height = height as f32;
        b.num_visible_lines = 10;
        b.top_line_index = 0;
        b.paginate(&e, tm)?;
        b.doing_text_entry = false;
        b.text_entry_max_length = 2000;
        b.text_entry_cursor_pos = 0;
        b.to_selection_index = 0;
        b.is_editable = false;
        b.clear_button_texture = has_clear_texture;
        b.clear_button_size = tm.get_font_height(b.font)?.wrapping_sub(4);
        Ok((e, b))
    }

    /// zombie.ui.UITextBox2.getInset: 5 with a frame, else 2.
    pub fn get_inset(&self) -> i32 {
        if self.has_frame {
            5
        } else {
            2
        }
    }

    /// zombie.ui.UITextBox2.SetText: the internal text (masked as '*'s), the cursor at its end for `update`, then at
    /// the end of the last line. A null text is the original's NullPointerException. Returns whether the scroll
    /// changed.
    pub fn set_text(
        &mut self,
        e: &mut UIElement,
        tm: &TextManager,
        text: Option<&str>,
    ) -> Result<bool, String> {
        let text = text.ok_or(NPE)?;
        self.internal_text = text.to_string();
        let text = if self.mask {
            "*".repeat(self.internal_text.encode_utf16().count())
        } else {
            text.to_string()
        };
        self.text = text.clone();
        self.text_entry_cursor_pos = len16(&text);
        self.to_selection_index = self.text_entry_cursor_pos;
        let changed = self.update(e, tm)?;
        self.text_entry_cursor_pos = 0;
        self.to_selection_index = 0;
        if let Some(last) = self.lines.last() {
            let n = self.lines.len() - 1;
            let v = self.text_offset_of_line_start[n].wrapping_add(len16(last));
            self.text_entry_cursor_pos = v;
            self.to_selection_index = v;
        }
        Ok(changed)
    }

    /// zombie.ui.UITextBox2.update without the blink timer (`update_blink`): the length limit, upper case, the shown text (masked),
    /// Paginate, the height grown to one line, `numVisibleLines`, the scroll height, `topLineIndex` (UIDebugConsole
    /// is null) and `setYScroll(-topLineIndex * lineHeight)`, whose change the caller reports (true).
    pub fn update(&mut self, e: &mut UIElement, tm: &TextManager) -> Result<bool, String> {
        let internal: Vec<u16> = self.internal_text.encode_utf16().collect();
        if self.max_text_length > -1 && internal.len() > self.max_text_length as usize {
            self.internal_text =
                String::from_utf16_lossy(&substring(&internal, 0, self.max_text_length as usize));
        }
        if self.force_upper_case {
            self.internal_text = crate::java::to_upper_case(&self.internal_text);
        }
        if self.mask {
            let n = self.internal_text.encode_utf16().count();
            if n != self.text.encode_utf16().count() {
                if self.doing_text_entry {
                    self.reset_blink();
                }
                self.text = "*".repeat(n);
            }
        } else {
            if self.doing_text_entry && self.text != self.internal_text {
                self.reset_blink();
            }
            self.text = self.internal_text.clone();
        }
        self.paginate(e, tm)?;
        let inset = self.get_inset();
        let line_height = tm
            .get_font_from_enum(self.font)
            .ok_or(NPE)?
            .borrow()
            .get_line_height();
        if f64::from(line_height + inset * 2) > f64::from(e.height) {
            e.set_height(f64::from(line_height + inset * 2));
        }
        if line_height == 0 {
            return Err("java.lang.ArithmeticException: / by zero".into());
        }
        self.num_visible_lines =
            ((f64::from(e.height) - f64::from(inset * 2)) as i32) / line_height;
        let lines = i32::try_from(self.lines.len()).unwrap_or(i32::MAX);
        if self.num_visible_lines * line_height + inset * 2 < e.height as i32 {
            if self.num_visible_lines < lines {
                e.scroll_height = ((lines + 1) * line_height) as f64 as i32;
            }
            self.num_visible_lines += 1;
        } else {
            e.scroll_height = (lines * line_height) as f64 as i32;
        }
        self.top_line_index = ((-e.y_scroll + f64::from(inset)) as i32) / line_height;
        let y = f64::from(-self.top_line_index * line_height);
        let changed = e.y_scroll != y;
        if changed {
            e.y_scroll = y;
        }
        Ok(changed)
    }

    /// zombie.ui.UITextBox2.Paginate: one line for a single-line box, else the text split at '\n' and wrapped at
    /// spaces where TextManager.MeasureStringX reaches the width less the insets and the scroll bar (17).
    pub fn paginate(&mut self, e: &UIElement, tm: &TextManager) -> Result<(), String> {
        if !self.always_paginate {
            let mut paginate = false;
            if self.paginate_font != self.font {
                self.paginate_font = self.font;
                paginate = true;
            }
            if self.paginate_width != e.width as f64 as i32 {
                self.paginate_width = e.width as f64 as i32;
                paginate = true;
            }
            if self.text_changed {
                self.text_changed = false;
                paginate = true;
            }
            if !paginate {
                return Ok(());
            }
        }
        self.lines.clear();
        self.text_offset_of_line_start.clear();
        if self.text.is_empty() {
            return Ok(());
        }
        if !self.multiple_line {
            self.lines.push(self.text.clone());
            self.text_offset_of_line_start.push(0);
            return Ok(());
        }
        let all: Vec<u16> = self.text.encode_utf16().collect();
        let mut text_offset = 0i32;
        let limit = f64::from(e.width) - f64::from(self.get_inset() * 2) - 17.0;
        for part in all.split(|c| *c == u16::from(b'\n')) {
            let mut text = part.to_vec();
            if text.is_empty() {
                self.lines.push(String::new());
                self.text_offset_of_line_start.push(text_offset);
                text_offset += 1;
                continue;
            }
            let mut n = 0usize;
            loop {
                let mut m = index_of(&text, u16::from(b' '), n + 1);
                let z = m.unwrap_or(text.len());
                let wid = tm.measure_string_x(self.font, Some(&substring(&text, 0, z)))?;
                if self.wrap_lines && f64::from(wid) >= limit && n > 0 {
                    let sub = substring(&text, 0, n);
                    text = substring(&text, n + 1, text.len());
                    self.lines.push(String::from_utf16_lossy(&sub));
                    self.text_offset_of_line_start.push(text_offset);
                    text_offset += sub.len() as i32 + 1;
                    m = Some(0);
                } else if m.is_none() {
                    self.lines.push(String::from_utf16_lossy(&text));
                    self.text_offset_of_line_start.push(text_offset);
                    text_offset += text.len() as i32 + 1;
                    break;
                }
                n = m.unwrap_or(0);
                if text.is_empty() {
                    break;
                }
            }
        }
        Ok(())
    }

    /// zombie.ui.UITextBox2.setMasked: a change shows the internal text as '*'s, or plain again.
    pub fn set_masked(&mut self, b: bool) {
        if self.mask != b {
            self.mask = b;
            self.text = if self.mask {
                "*".repeat(self.internal_text.encode_utf16().count())
            } else {
                self.internal_text.clone()
            };
        }
    }

    /// zombie.ui.UITextBox2.setClearButton: the transition is made the first time the button is on.
    pub fn set_clear_button(&mut self, b: bool) {
        self.clear_button = b;
        if self.clear_button && !self.clear_button_transition {
            self.clear_button_transition = true;
            self.clear_button_fade = UITransition::default();
        }
    }

    /// zombie.ui.UITextBox2.setCursorPos: clamped to the cursor line's length (multiple lines) or the internal
    /// text's; the selection collapses to it.
    pub fn set_cursor_pos(&mut self, char_index: i32) {
        if self.multiple_line {
            if self.cursor_line >= 0 && (self.cursor_line as usize) < self.lines.len() {
                let len = len16(&self.lines[self.cursor_line as usize]);
                self.text_entry_cursor_pos = char_index.clamp(0, len);
            }
        } else {
            self.text_entry_cursor_pos = char_index.clamp(0, len16(&self.internal_text));
        }
        self.to_selection_index = self.text_entry_cursor_pos;
    }

    /// The start of zombie.ui.UITextBox2.render: the shown text, '*'s for a masked box whose length differs, else
    /// the internal text.
    pub fn show_text(&mut self) {
        if self.mask {
            let n = len16(&self.internal_text);
            if n != len16(&self.text) {
                self.text = "*".repeat(n as usize);
            }
        } else {
            self.text = self.internal_text.clone();
        }
    }

    /// zombie.ui.UITextBox2.render: the cursor and the selection end kept within the shown text.
    pub fn clamp_cursor_to_text(&mut self) {
        let n = len16(&self.text);
        if self.text_entry_cursor_pos > n {
            self.text_entry_cursor_pos = n;
        }
        if self.to_selection_index > n {
            self.to_selection_index = n;
        }
    }

    /// zombie.ui.UITextBox2.toDisplayLine: the first line whose span holds the offset, else 0.
    pub fn to_display_line(&self, text_offset: i32) -> i32 {
        for (i, line) in self.lines.iter().enumerate() {
            let start = self.text_offset_of_line_start[i];
            if text_offset >= start && text_offset <= start + len16(line) {
                return i as i32;
            }
        }
        0
    }

    /// zombie.ui.UITextBox2.resetBlink
    pub fn reset_blink(&mut self) {
        self.blink_state = true;
        self.blink_frame = 12.0;
    }

    /// The blink timer of zombie.ui.UITextBox2.update; `seconds` is GameTime.getRealworldSecondsSinceLastUpdate
    pub fn update_blink(&mut self, seconds: f32) {
        if self.blink_frame > 0.0 {
            self.blink_frame -= seconds * 30.0;
        } else {
            self.blink_state = !self.blink_state;
            self.blink_frame = if self.blink_state { 12.0 } else { 8.0 };
        }
    }

    /// zombie.ui.UITextBox2.selectAll
    pub fn select_all(&mut self) {
        self.text_entry_cursor_pos = len16(&self.internal_text);
        self.to_selection_index = 0;
    }
}

/// A UITextBox2 as a Lua value: its UIElement part (which every UIElement method uses) and its own fields.
pub struct UITextBox2Object {
    pub element: UIElementObject,
    pub boxed: RefCell<UITextBox2>,
}

impl Userdata for UITextBox2Object {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.ui.UITextBox2")
    }
    /// Object.toString, as for UIElementObject.
    fn java_to_string(&self) -> String {
        format!(
            "zombie.ui.UITextBox2@{:x}",
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
