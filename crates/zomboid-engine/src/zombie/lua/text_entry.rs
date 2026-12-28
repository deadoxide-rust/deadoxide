//! The keyboard and the mouse of zombie.ui.UITextBox2, with `Core.currentTextEntryBox`, Core.updateKeyboard and
//! zombie.core.Clipboard. NOT PORTED: the debug console's command line.
use std::rc::Rc;

use super::exposed_methods::npe;
use super::exposed_ui::{box_fail, call_void, tableget, text_box_update, ui_manager, with_tm};
use super::exposer::{Fail, JavaStatics};
use super::ui_input;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, Userdata};
use crate::zombie::ui::text_manager::TextManager;
use crate::zombie::ui::ui_element::{self as ue, ui_element};
use crate::zombie::ui::ui_text_box2::{UITextBox2, UITextBox2Object};

/// The system's clipboard, as the host reaches it
pub trait ClipboardHost {
    /// "" when it holds no text
    fn get(&self) -> String;
    fn set(&self, text: &str);
}

/// zombie.core.Clipboard; without a host it keeps the text to itself
#[derive(Default)]
pub struct Clipboard {
    previous_known_value: String,
    pub host: Option<Box<dyn ClipboardHost>>,
}

impl Clipboard {
    /// zombie.core.Clipboard.getClipboard
    pub fn get(&mut self) -> String {
        if let Some(h) = &self.host {
            self.previous_known_value = h.get();
        }
        self.previous_known_value.clone()
    }

    /// zombie.core.Clipboard.setClipboard
    pub fn set(&mut self, text: &str) {
        self.previous_known_value = text.to_string();
        if let Some(h) = &self.host {
            h.set(text);
        }
    }
}

type Element = Rc<dyn Userdata>;

pub fn text_box(u: &Element) -> Option<&UITextBox2Object> {
    u.as_any().downcast_ref::<UITextBox2Object>()
}

fn current(s: &Rc<JavaStatics>) -> Option<Element> {
    ui_manager(s).borrow().current_text_entry_box.clone()
}

/// `Core.currentTextEntryBox != null && Core.currentTextEntryBox.isDoingTextEntry()`
pub fn is_typing(s: &Rc<JavaStatics>) -> bool {
    let box_ = current(s);
    let b = box_.as_ref().and_then(text_box);
    b.is_some_and(|b| b.boxed.borrow().doing_text_entry)
}

/// zombie.core.Core.isDoingTextEntry
fn is_doing_text_entry(s: &Rc<JavaStatics>) -> bool {
    let box_ = current(s);
    box_.as_ref().and_then(text_box).is_some_and(|b| {
        let b = b.boxed.borrow();
        b.is_editable && b.doing_text_entry
    })
}

/// The table's callback `name(table, ...)` (`LuaManager.caller.pcall`, when the table has it).
fn callback(
    thread: &mut KahluaThread,
    u: &Element,
    name: &str,
    arg: Option<Object>,
) -> Result<(), Fail> {
    let table = ui_element(u).ok_or_else(npe)?.0.borrow().table.clone();
    let f = tableget(&table, name)?;
    let Some(table) = table.filter(|_| !f.is_nil()) else {
        return Ok(());
    };
    let mut args = vec![Object::Table(table)];
    args.extend(arg);
    call_void(thread, &f, &args)
}

/// zombie.ui.UITextBox2.setDoingTextEntry(false)
fn stop_text_entry(thread: &mut KahluaThread, u: &Element) -> Result<(), Fail> {
    if let Some(b) = text_box(u) {
        b.boxed.borrow_mut().doing_text_entry = false;
    }
    callback(thread, u, "onLostFocus", None)
}

/// zombie.core.Core.UnfocusActiveTextEntryBox
pub fn unfocus_active(s: &Rc<JavaStatics>, thread: &mut KahluaThread) -> Result<(), Fail> {
    let Some(u) = current(s) else {
        return Ok(());
    };
    // getUIName: the table's "name"
    let table = ui_element(&u).ok_or_else(npe)?.0.borrow().table.clone();
    let name = table.map(|t| KahluaTableImpl::rawget(&t, &Object::str("name")));
    let chat = matches!(name, Some(Ok(Object::String(n)))
        if String::from_utf16_lossy(&n).contains("chat text entry"));
    if !chat {
        stop_text_entry(thread, &u)?;
        ui_manager(s).borrow_mut().current_text_entry_box = None;
    }
    Ok(())
}

/// zombie.ui.UITextBox2.focus
pub fn focus(s: &Rc<JavaStatics>, u: &Element) -> Result<(), Fail> {
    let b = text_box(u).ok_or_else(npe)?;
    b.boxed.borrow_mut().doing_text_entry = true;
    ui_manager(s).borrow_mut().current_text_entry_box = Some(u.clone());
    Ok(())
}

/// zombie.ui.UITextBox2.unfocus
pub fn unfocus(s: &Rc<JavaStatics>, thread: &mut KahluaThread, u: &Element) -> Result<(), Fail> {
    text_box(u)
        .ok_or_else(npe)?
        .boxed
        .borrow_mut()
        .doing_text_entry = false;
    {
        let mut m = ui_manager(s).borrow_mut();
        let this = |c: &Element| Rc::ptr_eq(c, u);
        if m.current_text_entry_box.as_ref().is_some_and(this) {
            m.current_text_entry_box = None;
        }
    }
    callback(thread, u, "onLostFocus", None)
}

/// zombie.ui.UITextBox2.clearInput
pub fn clear_input(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Element,
) -> Result<(), Fail> {
    {
        let mut b = text_box(u).ok_or_else(npe)?.boxed.borrow_mut();
        b.text.clear();
        b.internal_text.clear();
        b.text_entry_cursor_pos = 0;
        b.to_selection_index = 0;
    }
    text_box_update(s, thread, u, None)?;
    callback(thread, u, "onTextChange", None)
}

fn len16(text: &str) -> i32 {
    i32::try_from(text.encode_utf16().count()).unwrap_or(i32::MAX)
}

/// `text.substring(0, from) + middle + text.substring(to)`
fn splice(text: &str, from: i32, to: i32, middle: &[u16]) -> String {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    let at = |i: i32| usize::try_from(i).unwrap_or(0).min(u.len());
    let (from, to) = (at(from), at(to));
    u.splice(from..to.max(from), middle.iter().copied());
    String::from_utf16_lossy(&u)
}

/// The key handlers of UITextEntryInterface that only touch the box; true when onTextChange follows
impl UITextBox2 {
    fn selection(&self) -> (i32, i32) {
        let (a, b) = (self.text_entry_cursor_pos, self.to_selection_index);
        (a.min(b), a.max(b))
    }

    /// `textOffsetOfLineStart` and the length of the cursor's line
    fn line(&self) -> Option<(i32, i32)> {
        let i = usize::try_from(self.cursor_line).ok()?;
        let start = *self.text_offset_of_line_start.get(i)?;
        Some((start, len16(self.lines.get(i)?)))
    }

    fn move_cursor(&mut self, to: i32, shift: bool) {
        self.text_entry_cursor_pos = to;
        if !shift {
            self.to_selection_index = to;
        }
    }

    /// zombie.ui.UITextBox2.onKeyHome
    fn on_key_home(&mut self, shift: bool) {
        let at = self.line().map_or(0, |(start, _)| start);
        self.move_cursor(at, shift);
        self.reset_blink();
    }

    /// zombie.ui.UITextBox2.onKeyEnd
    fn on_key_end(&mut self, shift: bool) {
        let end = self.line().map(|(start, len)| start + len);
        let at = end.unwrap_or_else(|| len16(&self.internal_text));
        self.move_cursor(at, shift);
        self.reset_blink();
    }

    /// The cursor to the same column of the line `by` further: onKeyUp and onKeyDown
    fn move_line(&mut self, by: i32, shift: bool) {
        let start = self.line().map_or(0, |(start, _)| start);
        let column = self.text_entry_cursor_pos - start;
        self.cursor_line += by;
        let (start, len) = self.line().unwrap_or((0, 0));
        self.move_cursor(start + column.min(len), shift);
    }

    /// zombie.ui.UITextBox2.onTextDelete, before its onTextChange
    fn on_text_delete(&mut self) {
        let (l, h) = self.selection();
        self.internal_text = splice(&self.internal_text, l, h, &[]);
        self.cursor_line = self.to_display_line(l);
        self.to_selection_index = l;
        self.text_entry_cursor_pos = l;
    }

    /// zombie.ui.UITextBox2.onKeyBack
    fn on_key_back(&mut self) -> bool {
        let at = self.text_entry_cursor_pos;
        if at != self.to_selection_index {
            self.on_text_delete();
            return true;
        }
        if self.internal_text.is_empty() || at <= 0 {
            return false;
        }
        let end = at.min(len16(&self.internal_text));
        self.internal_text = splice(&self.internal_text, end - 1, end, &[]);
        self.text_entry_cursor_pos -= 1;
        self.to_selection_index = self.text_entry_cursor_pos;
        true
    }

    /// zombie.ui.UITextBox2.onKeyDelete
    fn on_key_delete(&mut self) -> bool {
        let at = self.text_entry_cursor_pos;
        if at != self.to_selection_index {
            self.on_text_delete();
            return true;
        }
        if self.internal_text.is_empty() || at >= len16(&self.internal_text) {
            return false;
        }
        let at = at.max(0);
        self.internal_text = splice(&self.internal_text, at, at + 1, &[]);
        true
    }

    /// zombie.ui.UITextBox2.putCharacter and pasteFromClipboard, before their onTextChange
    fn insert(&mut self, text: &[u16]) {
        let n = i32::try_from(text.len()).unwrap_or(i32::MAX);
        let (l, h) = self.selection();
        self.internal_text = splice(&self.internal_text, l, h, text);
        self.text_entry_cursor_pos = l + n;
        self.to_selection_index = l + n;
    }

    /// zombie.ui.UITextBox2.updateText, then the selected part of the shown text
    fn selected_text(&mut self) -> String {
        self.text = if self.mask {
            "*".repeat(self.internal_text.encode_utf16().count())
        } else {
            self.internal_text.clone()
        };
        let (l, h) = self.selection();
        let u: Vec<u16> = self.text.encode_utf16().collect();
        let at = |i: i32| usize::try_from(i).unwrap_or(0).min(u.len());
        String::from_utf16_lossy(&u[at(l)..at(h)])
    }

    /// zombie.ui.UITextBox2.getCursorPosFromX
    fn get_cursor_pos_from_x(&self, tm: &TextManager, x: i32) -> Result<i32, String> {
        let Some((start, len)) = self.line() else {
            return Ok(0);
        };
        if len == 0 || x + self.x_offset < 0 {
            return Ok(start);
        }
        let text: Vec<u16> = self.lines[self.cursor_line as usize]
            .encode_utf16()
            .collect();
        for n in 0..=text.len() {
            if tm.measure_string_x(self.font, Some(&text[..n]))? > x + self.x_offset {
                return Ok(start + n as i32 - 1);
            }
        }
        Ok(start + len)
    }

    /// zombie.ui.UITextBox2.keepCursorVisible, for an element `width` wide
    pub fn keep_cursor_visible(&mut self, tm: &TextManager, width: i32) -> Result<(), String> {
        if self.lines.is_empty() || !self.doing_text_entry || self.multiple_line {
            self.x_offset = 0;
            return Ok(());
        }
        self.text_entry_cursor_pos = self.text_entry_cursor_pos.min(len16(&self.text));
        let text: Vec<u16> = self.lines[0].encode_utf16().collect();
        let measure = |n: i32| {
            let n = usize::try_from(n).unwrap_or(0).min(text.len());
            tm.measure_string_x(self.font, Some(&text[..n]))
        };
        let text_wid = measure(i32::MAX)?;
        let inset = self.get_inset();
        let mut display_wid = width - inset * 2;
        if self.clear_button && self.clear_button_texture {
            display_wid -= 2 + self.clear_button_size + 2;
        }
        if text_wid <= display_wid {
            self.x_offset = 0;
        } else if -self.x_offset + text_wid < display_wid {
            self.x_offset = text_wid - display_wid;
        }
        let before = measure(self.text_entry_cursor_pos)?;
        let mut cursor_x = -self.x_offset + inset + before - 1;
        if cursor_x < inset {
            self.x_offset = before;
        } else if cursor_x >= inset + display_wid {
            self.x_offset = 0;
            let cursor_pos = self.get_cursor_pos_from_x(tm, before - display_wid)?;
            self.x_offset = measure(cursor_pos)?;
            cursor_x = -self.x_offset + inset + before - 1;
            if cursor_x >= inset + display_wid {
                self.x_offset = measure(cursor_pos + 1)?;
            }
            if -self.x_offset + text_wid < display_wid {
                self.x_offset = text_wid - display_wid;
            }
        }
        Ok(())
    }
}

/// `textEntryCursorPos = getCursorPosFromX(x)`
fn cursor_to_x(s: &Rc<JavaStatics>, b: &UITextBox2Object, x: i32) -> Result<(), Fail> {
    let at = with_tm(s, |tm| b.boxed.borrow().get_cursor_pos_from_x(tm, x))?;
    b.boxed.borrow_mut().text_entry_cursor_pos = at.map_err(box_fail)?;
    Ok(())
}

/// The line `y` pixels below the element's top, at most the last one (-1 of an empty box)
fn line_at(s: &Rc<JavaStatics>, b: &UITextBox2Object, y: i32) -> Result<i32, Fail> {
    let (font, inset, lines) = {
        let b = b.boxed.borrow();
        (b.font, b.get_inset(), b.lines.len() as i32)
    };
    let height = with_tm(s, |tm| {
        tm.get_font_from_enum(font)
            .map(|f| f.borrow().get_line_height())
    })?
    .ok_or_else(npe)?;
    let y = y - inset - b.element.0.borrow().y_scroll as i32;
    let line = y
        .checked_div(height)
        .ok_or_else(|| box_fail("java.lang.ArithmeticException: / by zero".into()))?;
    Ok(line.min(lines - 1))
}

/// zombie.ui.UITextBox2.onMouseDown
pub fn on_mouse_down(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Element,
    x: f64,
    y: f64,
) -> Result<bool, Fail> {
    let b = text_box(u).ok_or_else(npe)?;
    let (visible, width, controls) = {
        let e = b.element.0.borrow();
        (e.visible, e.width as i32, e.controls.clone())
    };
    if !visible {
        return Ok(false);
    }
    for c in &controls {
        if ui_input::is_mouse_over(s, c) {
            let (cx, cy) = ui_input::scrolled(ui_element(c).ok_or_else(npe)?, &b.element);
            let (cx, cy) = (f64::from(cx as i32), f64::from(cy as i32));
            return ui_input::on_mouse_down(s, thread, c, x - cx, y - cy);
        }
    }
    let clear = {
        let b = b.boxed.borrow();
        let right = width - b.get_inset() - (2 + b.clear_button_size + 2);
        b.clear_button && b.clear_button_texture && !b.lines.is_empty() && x >= f64::from(right)
    };
    if clear {
        clear_input(s, thread, u)?;
        return Ok(true);
    }
    if b.boxed.borrow().multiple_line {
        let line = line_at(s, b, y as i32)?;
        b.boxed.borrow_mut().cursor_line = line;
    }
    {
        let mut b = b.boxed.borrow_mut();
        if !b.is_editable && !b.is_selectable {
            b.doing_text_entry = false;
            return Ok(false);
        }
    }
    let old = current(s);
    if !old.as_ref().is_some_and(|c| Rc::ptr_eq(c, u)) {
        if let Some(old) = &old {
            stop_text_entry(thread, old)?;
        }
        ui_manager(s).borrow_mut().current_text_entry_box = Some(u.clone());
        b.boxed.borrow_mut().selecting_range = true;
    }
    if !b.boxed.borrow().doing_text_entry {
        focus(s, u)?;
    }
    cursor_to_x(s, b, x as i32)?;
    let mut b = b.boxed.borrow_mut();
    b.to_selection_index = b.text_entry_cursor_pos;
    Ok(true)
}

/// zombie.ui.UITextBox2.onMouseMove and onMouseMoveOutside: a drag selects
fn select_to_mouse(s: &Rc<JavaStatics>, b: &UITextBox2Object, outside: bool) -> Result<bool, Fail> {
    {
        let b = b.boxed.borrow();
        if !(b.is_editable || b.is_selectable) || !b.selecting_range {
            return Ok(false);
        }
    }
    let (mx, my) = {
        let m = s.state.mouse.borrow();
        (m.x, m.y)
    };
    if b.boxed.borrow().multiple_line {
        let mut line = my - ue::get_absolute_y(&b.element) as i32;
        line = line_at(s, b, line)?;
        if outside && line < 0 {
            // before the limit to the last line, which an empty box leaves at -1
            line = 0.min(b.boxed.borrow().lines.len() as i32 - 1);
        }
        b.boxed.borrow_mut().cursor_line = line;
    }
    let x = (f64::from(mx) - ue::get_absolute_x(&b.element)) as i32;
    cursor_to_x(s, b, x)?;
    Ok(true)
}

pub fn on_mouse_move(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Element,
    dx: f64,
    dy: f64,
) -> Result<bool, Fail> {
    let b = text_box(u).ok_or_else(npe)?;
    let consume = {
        let mut e = b.element.0.borrow_mut();
        if !e.visible {
            return Ok(false);
        }
        std::mem::replace(&mut e.consume_mouse_events, false)
    };
    let handled = ui_input::on_mouse_move_element(s, thread, u, dx, dy);
    b.element.0.borrow_mut().consume_mouse_events = consume;
    Ok(handled? || select_to_mouse(s, b, false)?)
}

pub fn on_mouse_move_outside(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Element,
    dx: f64,
    dy: f64,
) -> Result<(), Fail> {
    let b = text_box(u).ok_or_else(npe)?;
    if !s.state.mouse.borrow().is_button_down(0) {
        b.boxed.borrow_mut().selecting_range = false;
    }
    if b.element.0.borrow().visible {
        ui_input::on_mouse_move_outside_element(s, thread, u, dx, dy)?;
        select_to_mouse(s, b, true)?;
    }
    Ok(())
}

fn is_function_key(key: i32) -> bool {
    (59..=68).contains(&key) || (87..=105).contains(&key) || key == 113
}

/// zombie.core.Core.updateKeyboardAux
fn update_keyboard_aux(
    s: &Rc<JavaStatics>,
    env: &TableRef,
    thread: &mut KahluaThread,
    u: &Element,
    key: i32,
    character: u16,
) -> Result<(), Fail> {
    let raw = |a: usize, b: usize| {
        let k = s.state.keyboard.borrow();
        k.is_key_down(a) || k.is_key_down(b)
    };
    let (ctrl, shift) = (raw(29, 157), raw(42, 54));
    let b = text_box(u).ok_or_else(npe)?;
    let mut changed = false;
    match key {
        28 | 156 => return on_key_enter(s, thread, u),
        1 => {
            callback(thread, u, "onOtherKey", Some(Object::Number(1.0)))?;
            // GameKeyboard.eatKeyPress
            if let Some(eat) = s.state.keyboard.borrow_mut().eat_key.get_mut(1) {
                *eat = true;
            }
        }
        15 => {
            callback(thread, u, "onOtherKey", Some(Object::Number(15.0)))?;
            s.events
                .trigger_event("SwitchChatStream", env, thread, &[])
                .map_err(Fail::Lua)?;
        }
        // the modifiers and Caps Lock
        58 | 29 | 157 | 42 | 54 | 56 | 184 => {}
        199 => b.boxed.borrow_mut().on_key_home(shift),
        207 => b.boxed.borrow_mut().on_key_end(shift),
        200 => {
            {
                let mut b = b.boxed.borrow_mut();
                if b.cursor_line > 0 {
                    b.move_line(-1, shift);
                }
            }
            callback(thread, u, "onPressUp", None)?;
        }
        208 => {
            {
                let mut b = b.boxed.borrow_mut();
                if b.lines.len() as i32 - 1 > b.cursor_line && b.cursor_line + 1 < b.max_lines {
                    b.move_line(1, shift);
                }
            }
            callback(thread, u, "onPressDown", None)?;
        }
        203 => {
            let mut b = b.boxed.borrow_mut();
            let to = (b.text_entry_cursor_pos - 1).max(0);
            b.move_cursor(to, shift);
            b.reset_blink();
        }
        205 => {
            let mut b = b.boxed.borrow_mut();
            let to = (b.text_entry_cursor_pos + 1).min(len16(&b.internal_text));
            b.move_cursor(to, shift);
            b.reset_blink();
        }
        _ if is_function_key(key) => {}
        211 => changed = b.boxed.borrow_mut().on_key_delete(),
        14 => changed = b.boxed.borrow_mut().on_key_back(),
        47 if ctrl => {
            let clip: Vec<u16> = s
                .state
                .clipboard
                .borrow_mut()
                .get()
                .encode_utf16()
                .collect();
            b.boxed.borrow_mut().insert(&clip);
            changed = true;
        }
        // copyToClipboard, cutToClipboard (which does not call onTextChange)
        46 | 45 if ctrl => {
            let mut b = b.boxed.borrow_mut();
            let (l, h) = b.selection();
            if l != h {
                let clip = b.selected_text();
                if !clip.is_empty() {
                    s.state.clipboard.borrow_mut().set(&clip);
                }
                if key == 45 {
                    b.internal_text = splice(&b.internal_text, l, h, &[]);
                    b.to_selection_index = l;
                    b.text_entry_cursor_pos = l;
                }
            }
        }
        30 if ctrl => b.boxed.borrow_mut().select_all(),
        _ => {
            let mut b = b.boxed.borrow_mut();
            // isTextLimit
            let full = len16(&b.internal_text) >= b.text_entry_max_length;
            let ascii = u8::try_from(character).unwrap_or(0);
            let number = ascii.is_ascii_digit() || matches!(ascii, b'.' | b'-');
            if !b.ignore_first
                && !full
                && character != 0
                && (!b.only_numbers || number)
                && (!b.only_text || ascii.is_ascii_alphabetic())
            {
                b.insert(&[character]);
                changed = true;
            }
        }
    }
    if changed {
        callback(thread, u, "onTextChange", None)?;
    }
    Ok(())
}

/// zombie.ui.UITextBox2.onKeyEnter
fn on_key_enter(s: &Rc<JavaStatics>, thread: &mut KahluaThread, u: &Element) -> Result<(), Fail> {
    let b = text_box(u).ok_or_else(npe)?;
    let (multiple, room, (l, h), internal) = {
        let b = b.boxed.borrow();
        let room = (b.lines.len() as i32) < b.max_lines;
        (
            b.multiple_line,
            room,
            b.selection(),
            b.internal_text.clone(),
        )
    };
    if !multiple {
        return callback(thread, u, "onCommandEntered", None);
    }
    if room {
        let text = splice(&internal, l, h, &[u16::from(b'\n')]);
        if l == h {
            text_box_update(s, thread, u, Some(Some(text)))?;
        } else {
            b.boxed.borrow_mut().internal_text = text;
        }
        let mut b = b.boxed.borrow_mut();
        b.text_entry_cursor_pos = l + 1;
        b.to_selection_index = l + 1;
        b.cursor_line = b.to_display_line(l + 1);
    }
    Ok(())
}

/// zombie.core.Core.updateKeyboard (Core.DoFrameReady, at a frame's end): the frame's key events to the box typed in
pub fn update_keyboard(
    s: &Rc<JavaStatics>,
    env: &TableRef,
    thread: &mut KahluaThread,
) -> Result<(), Fail> {
    let events = std::mem::take(&mut s.state.keyboard.borrow_mut().events);
    if !is_doing_text_entry(s) {
        return Ok(());
    }
    // EventQueue's ring of 32 keeps the last 30 unread
    let unread = events.len().saturating_sub(30);
    for e in events.into_iter().skip(unread) {
        if !e.down || !is_doing_text_entry(s) {
            continue;
        }
        if let Some(u) = current(s) {
            update_keyboard_aux(s, env, thread, &u, e.key, e.character)?;
        }
    }
    if let Some(b) = current(s).as_ref().and_then(text_box) {
        b.boxed.borrow_mut().ignore_first = false;
    }
    Ok(())
}
