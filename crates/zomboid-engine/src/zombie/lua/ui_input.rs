//! zombie.ui.UIManager.update and the mouse side of zombie.ui.UIElement (both buttons, movement, update): what a
//! frame does with the Mouse statics before UIManager.render. The element methods call the element's Lua table as
//! the original does (protectedCallVoid / protectedCallBoolean).
//!
//! Not ported: the other buttons on elements (onMouseButtonDown: their presses only fire the OnKey* events here),
//! IsoObject.onMouseLeftClick / onMouseRightClick of a picked jukebox or character, UIManager.pickedTile, Gizmos, the
//! tutorial stack, the player fades, the tooltip, the zoom keys, the modal check of isOverElement (UIManager.modal
//! stays null in the menu).
use std::rc::Rc;

use super::exposed_atom_ui as atom;
use super::exposed_ui::{call_void, on_resize, tableget, ui_manager};
use super::exposer::{Fail, JavaStatics};
use super::text_entry;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, Userdata};
use crate::zombie::ui::atom_ui::atom_ui;
use crate::zombie::ui::ui_element::{self as ue, ui_element, UIElementObject};

fn el(u: &Rc<dyn Userdata>) -> Result<&UIElementObject, Fail> {
    ui_element(u).ok_or_else(super::exposed_methods::npe)
}

fn table_obj(t: &Option<TableRef>) -> Object {
    t.clone().map_or(Object::Nil, Object::Table)
}

/// LuaCaller.protectedCallBoolean: the first result when the call succeeded and it is a boolean, else null.
pub(super) fn pcall_boolean(
    thread: &mut KahluaThread,
    f: &Object,
    args: &[Object],
) -> Result<Option<bool>, Fail> {
    let r = thread.pcall_args(f, args).map_err(Fail::Lua)?;
    super::exposed_ui::report_failure(&r);
    Ok(match (r.first(), r.get(1)) {
        (Some(Object::Boolean(true)), Some(Object::Boolean(b))) => Some(*b),
        _ => None,
    })
}

/// UIElement.getXScrolled / getYScrolled(parent): the position plus the parent's scroll when it scrolls children.
pub(super) fn scrolled(child: &UIElementObject, parent: &UIElementObject) -> (f64, f64) {
    let c = child.0.borrow();
    let p = parent.0.borrow();
    if p.scroll_children && c.scroll_with_parent {
        (c.x + p.x_scroll, c.y + p.y_scroll)
    } else {
        (c.x, c.y)
    }
}

/// zombie.ui.UIElement.isPointOver(screenX, screenY): inside this element (visible, maxDrawHeight-clipped) and not
/// under a later sibling (a later top-level element, or a later visible sibling that consumes mouse events), up to
/// the root.
pub fn is_point_over(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>, sx: f64, sy: f64) -> bool {
    if let Some(a) = atom_ui(u) {
        return a.is_over_element(sx, sy);
    }
    let Some(e) = ui_element(u) else {
        return false;
    };
    let (visible, h, mdh, w, parent) = {
        let m = e.0.borrow();
        (m.visible, m.height, m.max_draw_height, m.width, m.parent())
    };
    if !visible {
        return false;
    }
    let inside = |e: &UIElementObject, h: f32, mdh: i32, w: f32| {
        let mut height = h as i32;
        if mdh != -1 {
            height = height.min(mdh);
        }
        let lx = sx - ue::get_absolute_x(e);
        let ly = sy - ue::get_absolute_y(e);
        !(lx < 0.0 || lx >= f64::from(w) || ly < 0.0 || ly >= f64::from(height))
    };
    if !inside(e, h, mdh, w) {
        return false;
    }
    match parent {
        None => {
            let uis = ui_manager(s).borrow().ui.clone();
            for other in uis.iter().rev() {
                if Rc::ptr_eq(other, u) {
                    break;
                }
                if is_point_over(s, other, sx, sy) {
                    return false;
                }
            }
            true
        }
        Some(p) => {
            let Some(pe) = ui_element(&p) else {
                return false;
            };
            let siblings = pe.0.borrow().controls.clone();
            for other in siblings.iter().rev() {
                if Rc::ptr_eq(other, u) {
                    break;
                }
                let Some(oe) = ui_element(other) else {
                    continue;
                };
                let (ov, oc, oh, omdh, ow) = {
                    let m = oe.0.borrow();
                    (
                        m.visible,
                        m.consume_mouse_events,
                        m.height,
                        m.max_draw_height,
                        m.width,
                    )
                };
                if ov && oc && inside(oe, oh, omdh, ow) {
                    return false;
                }
            }
            is_point_over(s, &p, sx, sy)
        }
    }
}

/// zombie.ui.UIElement.isMouseOver: isPointOver(Mouse.getXA(), Mouse.getYA()).
pub fn is_mouse_over(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> bool {
    let (x, y) = {
        let m = s.state.mouse.borrow();
        (m.x, m.y)
    };
    is_point_over(s, u, f64::from(x), f64::from(y))
}

/// zombie.ui.UIElement.onMouseDown (and onMouseDoubleClick for a second press within UIManager.isDoubleClick: 5
/// pixels, 500 ms of the host's clock).
pub fn on_mouse_down(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    x: f64,
    y: f64,
) -> Result<bool, Fail> {
    // HUDButton.onMouseDown replaces UIElement's
    if u.as_any()
        .is::<crate::zombie::ui::new_health_panel::HudButtonObject>()
    {
        return super::exposed_speed_controls::hud_button_on_mouse_down(u);
    }
    if text_entry::text_box(u).is_some() {
        return text_entry::on_mouse_down(s, thread, u, x, y);
    }
    let e = el(u)?;
    let now = s.state.mouse.borrow().now_ms;
    let table = e.0.borrow().table.clone();
    let t = table_obj(&table);
    let double = {
        let m = e.0.borrow();
        m.clicked
            && (f64::from(x as i32) - f64::from(m.click_x as i32)).abs() <= 5.0
            && (f64::from(y as i32) - f64::from(m.click_y as i32)).abs() <= 5.0
            && (now - m.left_down_time) as f64 <= 500.0
    };
    if double && !tableget(&table, "onMouseDoubleClick")?.is_nil() {
        e.0.borrow_mut().clicked = false;
        return on_mouse_double_click(thread, e, x, y);
    }
    {
        let mut m = e.0.borrow_mut();
        m.clicked = true;
        m.click_x = x;
        m.click_y = y;
        m.left_down_time = now;
    }
    let (parent, mdh, visible, xs, ys, consume) = {
        let m = e.0.borrow();
        (
            m.parent(),
            m.max_draw_height,
            m.visible,
            m.x_scroll,
            m.y_scroll,
            m.consume_mouse_events,
        )
    };
    if let Some(pe) = parent.as_ref().and_then(ui_element) {
        let pm = pe.0.borrow().max_draw_height;
        if pm != -1 && f64::from(pm) <= y {
            return Ok(false);
        }
    }
    if mdh != -1 && f64::from(mdh) <= y {
        return Ok(false);
    }
    if !visible {
        return Ok(false);
    }
    let f = tableget(&table, "onFocus")?;
    if !f.is_nil() {
        call_void(
            thread,
            &f,
            &[t.clone(), Object::Number(x - xs), Object::Number(y - ys)],
        )?;
    }
    let mut force_outside = false;
    let mut i = e.0.borrow().controls.len();
    while i > 0 {
        i -= 1;
        let Some(c) = e.0.borrow().controls.get(i).cloned() else {
            continue;
        };
        let ce = el(&c)?;
        let (cx, cy) = scrolled(ce, e);
        let (cw, ch, cap, ctable) = {
            let m = ce.0.borrow();
            (
                f64::from(m.width),
                f64::from(m.height),
                m.capture,
                m.table.clone(),
            )
        };
        if !force_outside && (x > cx && y > cy && x < cx + cw && y < cy + ch || cap) {
            if on_mouse_down(
                s,
                thread,
                &c,
                x - f64::from(cx as i32),
                y - f64::from(cy as i32),
            )? {
                force_outside = true;
            }
        } else {
            let f = tableget(&ctable, "onMouseDownOutside")?;
            if !f.is_nil() {
                call_void(
                    thread,
                    &f,
                    &[
                        table_obj(&ctable),
                        Object::Number(x - xs),
                        Object::Number(y - ys),
                    ],
                )?;
            }
        }
    }
    if table.is_some() {
        if force_outside {
            let f = tableget(&table, "onMouseDownOutside")?;
            if !f.is_nil() {
                match pcall_boolean(
                    thread,
                    &f,
                    &[t, Object::Number(x - xs), Object::Number(y - ys)],
                )? {
                    None | Some(true) => return Ok(true),
                    Some(false) => {}
                }
            }
        } else {
            let f = tableget(&table, "onMouseDown")?;
            if !f.is_nil() {
                match pcall_boolean(
                    thread,
                    &f,
                    &[t, Object::Number(x - xs), Object::Number(y - ys)],
                )? {
                    None => return Ok(consume),
                    Some(true) => return Ok(true),
                    Some(false) => {}
                }
            }
        }
    }
    Ok(force_outside)
}

/// zombie.ui.UIElement.onMouseDoubleClick
fn on_mouse_double_click(
    thread: &mut KahluaThread,
    e: &UIElementObject,
    x: f64,
    y: f64,
) -> Result<bool, Fail> {
    let (parent, mdh, visible, ey, xs, ys, table) = {
        let m = e.0.borrow();
        (
            m.parent(),
            m.max_draw_height,
            m.visible,
            m.y,
            m.x_scroll,
            m.y_scroll,
            m.table.clone(),
        )
    };
    if let Some(pe) = parent.as_ref().and_then(ui_element) {
        let pm = pe.0.borrow().max_draw_height;
        if pm != -1 && f64::from(pm) <= ey {
            return Ok(false);
        }
    }
    if mdh != -1 && f64::from(mdh) <= ey {
        return Ok(false);
    }
    if !visible {
        return Ok(false);
    }
    let f = tableget(&table, "onMouseDoubleClick")?;
    if !f.is_nil() {
        let r = pcall_boolean(
            thread,
            &f,
            &[
                table_obj(&table),
                Object::Number(x - xs),
                Object::Number(y - ys),
            ],
        )?;
        if r != Some(false) {
            return Ok(true);
        }
    }
    Ok(true)
}

/// zombie.ui.UIElement.onMouseUp
pub fn on_mouse_up(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    x: f64,
    y: f64,
) -> Result<bool, Fail> {
    // HUDButton.onMouseUp replaces UIElement's
    if u.as_any()
        .is::<crate::zombie::ui::new_health_panel::HudButtonObject>()
    {
        return super::exposed_speed_controls::hud_button_on_mouse_up(s, u);
    }
    // UITextBox2.onMouseUp
    if let Some(b) = text_entry::text_box(u) {
        if !b.element.0.borrow().visible {
            return Ok(false);
        }
        on_mouse_up_element(s, thread, u, x, y)?;
        b.boxed.borrow_mut().selecting_range = false;
        return Ok(true);
    }
    on_mouse_up_element(s, thread, u, x, y)
}

/// zombie.ui.UIElement.onMouseUp's own body (see `on_mouse_up`).
fn on_mouse_up_element(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    x: f64,
    y: f64,
) -> Result<bool, Fail> {
    let e = el(u)?;
    let (parent, mdh, visible, xs, ys, consume, table) = {
        let m = e.0.borrow();
        (
            m.parent(),
            m.max_draw_height,
            m.visible,
            m.x_scroll,
            m.y_scroll,
            m.consume_mouse_events,
            m.table.clone(),
        )
    };
    if let Some(pe) = parent.as_ref().and_then(ui_element) {
        let pm = pe.0.borrow().max_draw_height;
        if pm != -1 && f64::from(pm) <= y {
            return Ok(false);
        }
    }
    if mdh != -1 && f64::from(mdh) <= y {
        return Ok(false);
    }
    if !visible {
        return Ok(false);
    }
    let mut force_outside = false;
    let mut i = e.0.borrow().controls.len() as i64 - 1;
    while i >= 0 {
        let Some(c) = e.0.borrow().controls.get(i as usize).cloned() else {
            i -= 1;
            continue;
        };
        let ce = el(&c)?;
        let (cx, cy) = scrolled(ce, e);
        let (cw, ch, cap) = {
            let m = ce.0.borrow();
            (f64::from(m.width), f64::from(m.height), m.capture)
        };
        let (lx, ly) = (x - f64::from(cx as i32), y - f64::from(cy as i32));
        if !force_outside && (x >= cx && y >= cy && x < cx + cw && y < cy + ch || cap) {
            if on_mouse_up(s, thread, &c, lx, ly)? {
                force_outside = true;
            }
        } else {
            on_mouse_up_outside(thread, &c, lx, ly)?;
        }
        // `i = PZMath.min(i, controls.size())`: a handler may have removed children
        i = i.min(e.0.borrow().controls.len() as i64);
        i -= 1;
    }
    let t = table_obj(&table);
    if table.is_some() {
        if force_outside {
            let f = tableget(&table, "onMouseUpOutside")?;
            if !f.is_nil() {
                match pcall_boolean(
                    thread,
                    &f,
                    &[t, Object::Number(x - xs), Object::Number(y - ys)],
                )? {
                    None | Some(true) => return Ok(true),
                    Some(false) => {}
                }
            }
        } else {
            let f = tableget(&table, "onMouseUp")?;
            if !f.is_nil() {
                match pcall_boolean(
                    thread,
                    &f,
                    &[t, Object::Number(x - xs), Object::Number(y - ys)],
                )? {
                    None => return Ok(consume),
                    Some(true) => return Ok(true),
                    Some(false) => {}
                }
            }
        }
    }
    Ok(force_outside)
}

/// zombie.ui.UIElement.onMouseUpOutside: the table's handler, then every child (last first) at its scrolled position.
pub fn on_mouse_up_outside(
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    x: f64,
    y: f64,
) -> Result<(), Fail> {
    let e = el(u)?;
    // UITextBox2.onMouseUpOutside
    if let Some(b) = text_entry::text_box(u) {
        if !e.0.borrow().visible {
            return Ok(());
        }
        b.boxed.borrow_mut().selecting_range = false;
    }
    let (table, xs, ys) = {
        let m = e.0.borrow();
        (m.table.clone(), m.x_scroll, m.y_scroll)
    };
    let f = tableget(&table, "onMouseUpOutside")?;
    if !f.is_nil() {
        call_void(
            thread,
            &f,
            &[
                table_obj(&table),
                Object::Number(x - xs),
                Object::Number(y - ys),
            ],
        )?;
    }
    let mut i = e.0.borrow().controls.len();
    while i > 0 {
        i -= 1;
        let Some(c) = e.0.borrow().controls.get(i).cloned() else {
            continue;
        };
        let (cx, cy) = scrolled(el(&c)?, e);
        on_mouse_up_outside(
            thread,
            &c,
            x - f64::from(cx as i32),
            y - f64::from(cy as i32),
        )?;
    }
    Ok(())
}

/// zombie.ui.UIElement.onRightMouseDown and onRightMouseUp (`down` false): the children under the cursor or capturing,
/// last first until one takes it, the others told it was outside them, then the element's own table.
fn on_right_mouse(
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    x: f64,
    y: f64,
    down: bool,
) -> Result<bool, Fail> {
    let (own, outside) = if down {
        ("onRightMouseDown", "onRightMouseDownOutside")
    } else {
        ("onRightMouseUp", "onRightMouseUpOutside")
    };
    let e = el(u)?;
    let (parent, mdh, visible, xs, ys, table) = {
        let m = e.0.borrow();
        (
            m.parent(),
            m.max_draw_height,
            m.visible,
            m.x_scroll,
            m.y_scroll,
            m.table.clone(),
        )
    };
    if !visible {
        return Ok(false);
    }
    if let Some(pe) = parent.as_ref().and_then(ui_element) {
        let pm = pe.0.borrow().max_draw_height;
        if pm != -1 && f64::from(pm) <= y {
            return Ok(false);
        }
    }
    if mdh != -1 && f64::from(mdh) <= y {
        return Ok(false);
    }
    let mut force_outside = false;
    let mut i = e.0.borrow().controls.len();
    while i > 0 {
        i -= 1;
        let Some(c) = e.0.borrow().controls.get(i).cloned() else {
            continue;
        };
        let ce = el(&c)?;
        let (cx, cy) = scrolled(ce, e);
        let (cw, ch, cap, ctable) = {
            let m = ce.0.borrow();
            (
                f64::from(m.width),
                f64::from(m.height),
                m.capture,
                m.table.clone(),
            )
        };
        let (lx, ly) = (x - f64::from(cx as i32), y - f64::from(cy as i32));
        if !force_outside && (x >= cx && y >= cy && x < cx + cw && y < cy + ch || cap) {
            if on_right_mouse(thread, &c, lx, ly, down)? {
                force_outside = true;
            }
        } else if down {
            // only the child's own handler, at this element's position
            let f = tableget(&ctable, outside)?;
            if !f.is_nil() {
                let at = [Object::Number(x - xs), Object::Number(y - ys)];
                let [ax, ay] = at;
                call_void(thread, &f, &[table_obj(&ctable), ax, ay])?;
            }
        } else {
            on_right_mouse_outside(thread, &c, lx, ly, outside)?;
        }
    }
    let f = tableget(&table, if force_outside { outside } else { own })?;
    if !f.is_nil() {
        let args = [
            table_obj(&table),
            Object::Number(x - xs),
            Object::Number(y - ys),
        ];
        if pcall_boolean(thread, &f, &args)? != Some(false) {
            return Ok(true);
        }
    }
    Ok(force_outside)
}

/// zombie.ui.UIElement.onRightMouseDownOutside and onRightMouseUpOutside, by the `handler`'s name: the table's, then
/// every child (last first) at its scrolled position.
fn on_right_mouse_outside(
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    x: f64,
    y: f64,
    handler: &str,
) -> Result<(), Fail> {
    let e = el(u)?;
    let (table, xs, ys) = {
        let m = e.0.borrow();
        (m.table.clone(), m.x_scroll, m.y_scroll)
    };
    let f = tableget(&table, handler)?;
    if !f.is_nil() {
        let args = [
            table_obj(&table),
            Object::Number(x - xs),
            Object::Number(y - ys),
        ];
        call_void(thread, &f, &args)?;
    }
    let mut i = e.0.borrow().controls.len();
    while i > 0 {
        i -= 1;
        let Some(c) = e.0.borrow().controls.get(i).cloned() else {
            continue;
        };
        let (cx, cy) = scrolled(el(&c)?, e);
        let (lx, ly) = (x - f64::from(cx as i32), y - f64::from(cy as i32));
        on_right_mouse_outside(thread, &c, lx, ly, handler)?;
    }
    Ok(())
}

/// zombie.ui.UIElement.onMouseDownOutside: the table's handler, then every child (last first) at its position.
pub fn on_mouse_down_outside(
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    x: f64,
    y: f64,
) -> Result<(), Fail> {
    let e = el(u)?;
    let (table, xs, ys) = {
        let m = e.0.borrow();
        (m.table.clone(), m.x_scroll, m.y_scroll)
    };
    let f = tableget(&table, "onMouseDownOutside")?;
    if !f.is_nil() {
        call_void(
            thread,
            &f,
            &[
                table_obj(&table),
                Object::Number(x - xs),
                Object::Number(y - ys),
            ],
        )?;
    }
    let mut i = e.0.borrow().controls.len();
    while i > 0 {
        i -= 1;
        let Some(c) = e.0.borrow().controls.get(i).cloned() else {
            continue;
        };
        let (cx, cy) = {
            let m = el(&c)?.0.borrow();
            (m.x, m.y)
        };
        on_mouse_down_outside(
            thread,
            &c,
            x - f64::from(cx as i32),
            y - f64::from(cy as i32),
        )?;
    }
    Ok(())
}

/// zombie.ui.UIElement.onMouseMove: the table's handler, then each visible child (last first): outside the cursor
/// (and not capturing) gets onMouseMoveOutside, else onMouseMove until one consumes it.
pub fn on_mouse_move(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    dx: f64,
    dy: f64,
) -> Result<bool, Fail> {
    // the Java overrides: HUDButton's replaces UIElement's; SpeedControls' wraps it
    if u.as_any()
        .is::<crate::zombie::ui::new_health_panel::HudButtonObject>()
    {
        return super::exposed_speed_controls::hud_button_on_mouse_move(u);
    }
    if u.as_any()
        .is::<crate::zombie::ui::speed_controls::SpeedControlsObject>()
    {
        return super::exposed_speed_controls::on_mouse_move(s, thread, u, dx, dy);
    }
    if u.as_any()
        .is::<crate::zombie::ui::moodles_ui::MoodlesUiObject>()
    {
        return super::exposed_moodles_ui::on_mouse_move(s, thread, u, dx, dy);
    }
    if text_entry::text_box(u).is_some() {
        return text_entry::on_mouse_move(s, thread, u, dx, dy);
    }
    on_mouse_move_element(s, thread, u, dx, dy)
}

/// zombie.ui.UIElement.onMouseMove's own body (see `on_mouse_move`).
pub(super) fn on_mouse_move_element(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    dx: f64,
    dy: f64,
) -> Result<bool, Fail> {
    let (mx, my) = {
        let m = s.state.mouse.borrow();
        (f64::from(m.x), f64::from(m.y))
    };
    let e = el(u)?;
    let (parent, mdh, visible, ey, consume, table) = {
        let m = e.0.borrow();
        (
            m.parent(),
            m.max_draw_height,
            m.visible,
            m.y,
            m.consume_mouse_events,
            m.table.clone(),
        )
    };
    if let Some(pe) = parent.as_ref().and_then(ui_element) {
        let pm = pe.0.borrow().max_draw_height;
        if pm != -1 && f64::from(pm) <= ey {
            return Ok(false);
        }
    }
    if mdh != -1 && f64::from(mdh) <= my - ue::get_absolute_y(e) {
        return Ok(false);
    }
    if !visible {
        return Ok(false);
    }
    let f = tableget(&table, "onMouseMove")?;
    if !f.is_nil() {
        call_void(
            thread,
            &f,
            &[table_obj(&table), Object::Number(dx), Object::Number(dy)],
        )?;
    }
    let mut consumed = false;
    let mut i = e.0.borrow().controls.len();
    while i > 0 {
        i -= 1;
        let Some(c) = e.0.borrow().controls.get(i).cloned() else {
            continue;
        };
        let ce = el(&c)?;
        let (cv, cw, ch, cap) = {
            let m = ce.0.borrow();
            (
                m.visible,
                f64::from(m.width),
                f64::from(m.height),
                m.capture,
            )
        };
        if !cv {
            continue;
        }
        let (ax, ay) = (ue::get_absolute_x(ce), ue::get_absolute_y(ce));
        let over = mx >= ax && my >= ay && mx < ax + cw && my < ay + ch;
        if !over && !cap {
            on_mouse_move_outside(s, thread, &c, dx, dy)?;
        } else if (!consumed || cap) && on_mouse_move(s, thread, &c, dx, dy)? {
            consumed = true;
        }
    }
    Ok(consumed || consume)
}

/// zombie.ui.UIElement.onMouseMoveOutside: the table's handler, then every visible child (last first).
pub fn on_mouse_move_outside(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    dx: f64,
    dy: f64,
) -> Result<(), Fail> {
    if u.as_any()
        .is::<crate::zombie::ui::new_health_panel::HudButtonObject>()
    {
        return super::exposed_speed_controls::hud_button_on_mouse_move_outside(u);
    }
    if u.as_any()
        .is::<crate::zombie::ui::speed_controls::SpeedControlsObject>()
    {
        return super::exposed_speed_controls::on_mouse_move_outside(s, thread, u, dx, dy);
    }
    if u.as_any()
        .is::<crate::zombie::ui::moodles_ui::MoodlesUiObject>()
    {
        return super::exposed_moodles_ui::on_mouse_move_outside(s, thread, u, dx, dy);
    }
    if text_entry::text_box(u).is_some() {
        return text_entry::on_mouse_move_outside(s, thread, u, dx, dy);
    }
    on_mouse_move_outside_element(s, thread, u, dx, dy)
}

/// zombie.ui.UIElement.onMouseMoveOutside's own body (see `on_mouse_move_outside`).
pub(super) fn on_mouse_move_outside_element(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    dx: f64,
    dy: f64,
) -> Result<(), Fail> {
    let e = el(u)?;
    let table = e.0.borrow().table.clone();
    let f = tableget(&table, "onMouseMoveOutside")?;
    if !f.is_nil() {
        call_void(
            thread,
            &f,
            &[table_obj(&table), Object::Number(dx), Object::Number(dy)],
        )?;
    }
    let mut i = e.0.borrow().controls.len();
    while i > 0 {
        i -= 1;
        let Some(c) = e.0.borrow().controls.get(i).cloned() else {
            continue;
        };
        if el(&c)?.0.borrow().visible {
            on_mouse_move_outside(s, thread, &c, dx, dy)?;
        }
    }
    Ok(())
}

/// zombie.ui.UIElement.update: children asked to the top move last, the table's `update` on a UI tick, a pending
/// resize, then every child. A UITextBox2 overrides it with its own update (no children, no Lua `update`).
pub fn update(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    do_tick: bool,
) -> Result<(), Fail> {
    if let Some(a) = atom_ui(u) {
        return atom::update(thread, a, do_tick);
    }
    if u.as_any()
        .is::<crate::zombie::ui::ui_text_box2::UITextBox2Object>()
    {
        return super::exposed_ui::text_box_update(s, thread, u, None);
    }
    if u.as_any()
        .is::<crate::zombie::ui::new_health_panel::NewHealthPanelObject>()
    {
        return super::exposed_health_panel::update(u, || update_element(s, thread, u, do_tick));
    }
    if u.as_any()
        .is::<crate::zombie::ui::radial_menu::RadialMenuObject>()
    {
        return super::exposed_radial_menu::update(u);
    }
    if u.as_any()
        .is::<crate::zombie::ui::speed_controls::SpeedControlsObject>()
    {
        return super::exposed_speed_controls::update(s, thread, u, do_tick);
    }
    if u.as_any()
        .is::<crate::zombie::ui::moodles_ui::MoodlesUiObject>()
    {
        return super::exposed_moodles_ui::update(s, thread, u, do_tick);
    }
    update_element(s, thread, u, do_tick)
}

/// zombie.ui.UIElement.update's own body (see `update`).
pub(super) fn update_element(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    do_tick: bool,
) -> Result<(), Fail> {
    let e = el(u)?;
    if !e.0.borrow().enabled {
        return Ok(());
    }
    {
        let mut m = e.0.borrow_mut();
        let to_top = std::mem::take(&mut m.to_top);
        let mut moved = Vec::new();
        m.controls.retain(|c| {
            if to_top.iter().any(|t| Rc::ptr_eq(t, c)) {
                moved.push(c.clone());
                false
            } else {
                true
            }
        });
        m.controls.extend(moved);
    }
    let table = e.0.borrow().table.clone();
    if do_tick {
        let f = tableget(&table, "update")?;
        if !f.is_nil() {
            call_void(thread, &f, &[table_obj(&table)])?;
        }
    }
    if e.0.borrow().resize_dirty {
        on_resize(thread, u)?;
    }
    let mut i = 0;
    loop {
        let Some(c) = e.0.borrow().controls.get(i).cloned() else {
            break;
        };
        update(s, thread, &c, do_tick)?;
        i += 1;
    }
    Ok(())
}

/// zombie.ui.UIElement.onMouseWheel: the children under the cursor or capturing, last first, then the table's handler.
fn on_mouse_wheel(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    del: f64,
) -> Result<bool, Fail> {
    let e = el(u)?;
    let (mx, my) = {
        let m = s.state.mouse.borrow();
        (f64::from(m.x), f64::from(m.y))
    };
    let mut i = e.0.borrow().controls.len();
    while i > 0 {
        i -= 1;
        let Some(c) = e.0.borrow().controls.get(i).cloned() else {
            continue;
        };
        let ui = el(&c)?;
        let (visible, capture, w, h) = {
            let m = ui.0.borrow();
            (
                m.visible,
                m.capture,
                f64::from(m.width),
                f64::from(m.height),
            )
        };
        let (x, y) = (ue::get_absolute_x(ui), ue::get_absolute_y(ui));
        if visible
            && (mx >= x && my >= y && mx < x + w && my < y + h || capture)
            && on_mouse_wheel(s, thread, &c, del)?
        {
            return Ok(e.0.borrow().consume_mouse_events);
        }
    }
    let table = e.0.borrow().table.clone();
    let f = tableget(&table, "onMouseWheel")?;
    Ok(!f.is_nil()
        && pcall_boolean(thread, &f, &[table_obj(&table), Object::Number(del)])? == Some(true))
}

/// The position of a top-level element (getX, getY)
fn origin(u: &Rc<dyn Userdata>) -> Result<(f64, f64), Fail> {
    if let Some(a) = atom_ui(u) {
        return Ok(a.position());
    }
    let m = el(u)?.0.borrow();
    Ok((m.x, m.y))
}

/// UIManager.updateMouseButtons for a top-level AtomUI: whether it consumed the click; `None` for another element
fn atom_button(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    btn: i32,
    (mx, my): (i32, i32),
    down: bool,
) -> Result<Option<bool>, Fail> {
    let Some(a) = atom_ui(u) else {
        return Ok(None);
    };
    let (ux, uy) = a.position();
    let at = (f64::from(mx) - ux, f64::from(my) - uy);
    Ok(Some(match is_over_element(u, mx, my) {
        0 => {
            atom::on_mouse_button_outside(thread, a, btn, at, down)?;
            false
        }
        1 => atom::on_consume_mouse_button(s, thread, a, btn, at, down)?,
        _ => false,
    }))
}

/// UIManager.isOverElement: -1 not visible, 1 capturing or under the cursor (maxDrawHeight-clipped), 0 outside.
fn is_over_element(u: &Rc<dyn Userdata>, mx: i32, my: i32) -> i32 {
    if let Some(a) = atom_ui(u) {
        if !a.atom.borrow().visible {
            return -1;
        }
        return i32::from(a.is_over_element(f64::from(mx), f64::from(my)));
    }
    let Some(e) = ui_element(u) else {
        return -1;
    };
    let m = e.0.borrow();
    if !m.visible {
        return -1;
    }
    if m.capture {
        return 1;
    }
    let (mx, my) = (f64::from(mx), f64::from(my));
    let (w, h) = (f64::from(m.width), f64::from(m.height));
    let over = if m.max_draw_height != -1 {
        mx >= m.x && my >= m.y && mx < m.x + w && my < m.y + h.min(f64::from(m.max_draw_height))
    } else {
        mx >= m.x && my >= m.y && mx < m.x + w && my < m.y + h
    };
    i32::from(over)
}

/// zombie.ui.UIManager.update, the parts a menu frame reaches (see the module doc): the pending lists, always-on-top
/// and toTop elements last, back-most ones first, the left button on the elements (last first) and the OnMouse*/
/// OnKey* events, the mouse move, `lastMouseX/Y`, then every element's update. `do_tick` is UIManager.doTick (the
/// host's 100 ms UI tick).
pub fn ui_manager_update(
    s: &Rc<JavaStatics>,
    env: &TableRef,
    thread: &mut KahluaThread,
    do_tick: bool,
) -> Result<(), Fail> {
    if ui_manager(s).borrow().suspend {
        return Ok(());
    }
    {
        let mut m = ui_manager(s).borrow_mut();
        let to_remove = std::mem::take(&mut m.to_remove);
        m.ui.retain(|u| !to_remove.iter().any(|r| Rc::ptr_eq(r, u)));
        let to_add = std::mem::take(&mut m.to_add);
        m.ui.extend(to_add);
        // IsoPlayer.numPlayers
        m.fades.update(1);
    }
    let lock_fps = s.state.performance_settings.borrow().lock_fps;
    let mut seconds = 0.0;
    super::exposed_game_time::with_game_time(s, |g| {
        seconds = 0.016_666_668 * g.fps_multiplier;
    });
    s.state.ui_blink.update(lock_fps, seconds);
    if do_tick {
        let now = s.platform.current_time_millis.get();
        let mut m = ui_manager(s).borrow_mut();
        m.ui_update_interval_ms = (now - m.ui_update_time_ms).min(1000);
        m.ui_update_time_ms = now;
    }
    let mouse = s.state.mouse.borrow().clone();
    let (mx, my) = (mouse.x, mouse.y);
    // UIManager.toTop: the public static ArrayList bringToTop fills
    let to_top: Vec<Object> = match s.field("zombie.ui.UIManager", "toTop") {
        Object::Userdata(l) => l
            .as_any()
            .downcast_ref::<super::exposed_methods::ArrayListObject>()
            .map(|l| std::mem::take(&mut *l.0.borrow_mut()))
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    {
        let mut m = ui_manager(s).borrow_mut();
        let mut last = Vec::new();
        m.ui.retain(|u| {
            let top = ui_element(u).is_some_and(|e| e.0.borrow().always_on_top)
                || atom_ui(u).is_some_and(|a| a.atom.borrow().always_on_top)
                || to_top
                    .iter()
                    .any(|t| matches!(t, Object::Userdata(t) if Rc::ptr_eq(t, u)));
            if top {
                last.push(u.clone());
            }
            !top
        });
        m.ui.extend(last);
        let mut i = 0;
        while i < m.ui.len() {
            if ui_element(&m.ui[i]).is_some_and(|e| e.0.borrow().always_back)
                || atom_ui(&m.ui[i]).is_some_and(|a| a.atom.borrow().always_back)
            {
                let el = m.ui.remove(i);
                m.ui.insert(0, el);
            }
            i += 1;
        }
    }
    let fire = |thread: &mut KahluaThread, name: &str, args: &[Object]| -> Result<(), Fail> {
        s.events
            .trigger_event(name, env, thread, args)
            .map_err(Fail::Lua)?;
        Ok(())
    };
    // updateMouseButtons: the left button on the elements, then the right one (the others are not ported on elements)
    let mut consumed_click = false;
    if mouse.is_button_pressed(0) || mouse.is_button_released(0) {
        let pressed = mouse.is_button_pressed(0);
        if pressed {
            text_entry::unfocus_active(s, thread)?;
        }
        let ui = ui_manager(s).borrow().ui.clone();
        let mut consumed = false;
        for u in ui.iter().rev() {
            if consumed {
                break;
            }
            if let Some(c) = atom_button(s, thread, u, 0, (mx, my), pressed)? {
                consumed = c;
                continue;
            }
            let (ux, uy) = origin(u)?;
            let (lx, ly) = (f64::from(mx) - ux, f64::from(my) - uy);
            match (is_over_element(u, mx, my), pressed) {
                (0, true) => on_mouse_down_outside(thread, u, lx, ly)?,
                (0, false) => on_mouse_up_outside(thread, u, lx, ly)?,
                (1, true) => consumed = on_mouse_down(s, thread, u, lx, ly)?,
                (1, false) => consumed = on_mouse_up(s, thread, u, lx, ly)?,
                _ => {}
            }
        }
        consumed_click = consumed;
    }
    let mut consumed_right = false;
    if mouse.is_button_pressed(1) || mouse.is_button_released(1) {
        let down = mouse.is_button_pressed(1);
        let outside = if down {
            "onRightMouseDownOutside"
        } else {
            "onRightMouseUpOutside"
        };
        let ui = ui_manager(s).borrow().ui.clone();
        for u in ui.iter().rev() {
            if consumed_right {
                break;
            }
            if let Some(c) = atom_button(s, thread, u, 1, (mx, my), down)? {
                consumed_right = c;
                continue;
            }
            let (ux, uy) = origin(u)?;
            let (lx, ly) = (f64::from(mx) - ux, f64::from(my) - uy);
            match is_over_element(u, mx, my) {
                0 => on_right_mouse_outside(thread, u, lx, ly, outside)?,
                1 => consumed_right = on_right_mouse(thread, u, lx, ly, down)?,
                _ => {}
            }
        }
    }
    for btn in 2..mouse.get_button_count() {
        let code = Object::Number(f64::from(10000 + btn as i32));
        if mouse.is_button_pressed(btn) {
            fire(thread, "OnKeyStartPressed", std::slice::from_ref(&code))?;
            fire(thread, "OnKeyPressed", &[code])?;
        } else if !mouse.is_button_released(btn) && mouse.is_button_down(btn) {
            fire(thread, "OnKeyKeepPressed", &[code])?;
        }
    }
    let (fx, fy) = (Object::Number(f64::from(mx)), Object::Number(f64::from(my)));
    if mouse.is_button_pressed(0) {
        if !consumed_click {
            fire(thread, "OnMouseDown", &[fx.clone(), fy.clone()])?;
            fire(thread, "OnKeyStartPressed", &[Object::Number(10000.0)])?;
            fire(thread, "OnKeyPressed", &[Object::Number(10000.0)])?;
        }
    } else if mouse.is_button_released(0) {
        if !consumed_click {
            fire(thread, "OnMouseUp", &[fx.clone(), fy.clone()])?;
        }
    } else if mouse.is_button_down(0) && !consumed_click {
        fire(thread, "OnKeyKeepPressed", &[Object::Number(10000.0)])?;
    }
    // UIManager.checkPicked: the object the last frame's pick left
    let fire_picked = |thread: &mut KahluaThread, name: &str| -> Result<(), Fail> {
        match super::object_picker::picked(s)? {
            Some(tile) => fire(thread, name, &[tile, fx.clone(), fy.clone()]),
            None => Ok(()),
        }
    };
    if mouse.is_button_pressed(1) {
        if !consumed_right {
            fire(thread, "OnRightMouseDown", &[fx.clone(), fy.clone()])?;
            fire_picked(thread, "OnObjectRightMouseButtonDown")?;
        }
        // then `onMouseRightClick` of the picked object, which only a moving object has (NOT PORTED: setDragObject)
        let free = match &s.state.iso_players.borrow()[0] {
            Some(Object::Userdata(u)) => (u
                .as_any()
                .downcast_ref::<super::exposed_player::IsoPlayerObject>())
            .is_some_and(|p| !p.is_aiming.get() && !p.player.borrow().character.asleep),
            _ => false,
        };
        let paused = ui_manager(s).borrow().speed.is_game_paused();
        if free && !paused && super::object_picker::picked(s)?.is_some() {
            super::exposed_speed_controls::normal_speed(s)?;
        }
    } else if mouse.is_button_released(1) {
        if !consumed_right {
            fire(thread, "OnRightMouseUp", &[fx.clone(), fy.clone()])?;
            fire_picked(thread, "OnObjectRightMouseButtonUp")?;
        }
    } else if mouse.is_button_down(1) {
        let ui = ui_manager(s).borrow().ui.clone();
        if !ui.iter().any(|u| is_over_element(u, mx, my) == 1) {
            fire(thread, "OnKeyKeepPressed", &[Object::Number(10001.0)])?;
        }
    }
    // UIManager.update: the "Attack/Click" key. shortcut: the left button, read the binding when it can be another key
    if !consumed_click {
        if mouse.is_button_pressed(0) {
            fire_picked(thread, "OnObjectLeftMouseButtonDown")?;
            if super::object_picker::picked(s)?.is_some() {
                super::building::do_building(s, thread, false)?;
            }
        } else if mouse.is_button_released(0) {
            fire_picked(thread, "OnObjectLeftMouseButtonUp")?;
        }
    }
    if mouse.wheel_delta != 0 {
        let del = if mouse.wheel_delta < 0 { 1 } else { -1 };
        let mut consumed = false;
        let ui = ui_manager(s).borrow().ui.clone();
        for u in ui.iter().rev() {
            if let Some(a) = atom_ui(u) {
                let (ux, uy) = a.position();
                let at = (f64::from(mx) - ux, f64::from(my) - uy);
                if a.is_over_element(f64::from(mx), f64::from(my))
                    && atom::on_consume_mouse_wheel(thread, a, f64::from(del), at)?
                {
                    consumed = true;
                    break;
                }
                continue;
            }
            // onConsumeMouseWheel: false when not visible (the tutorial's stealControl is not ported)
            let (visible, capture) = {
                let m = el(u)?.0.borrow();
                (m.visible, m.capture)
            };
            if (is_point_over(s, u, f64::from(mx), f64::from(my)) || capture)
                && visible
                && on_mouse_wheel(s, thread, u, f64::from(del))?
            {
                consumed = true;
                break;
            }
        }
        let wheel = Object::Number(f64::from(mouse.wheel_delta));
        fire(thread, "OnMouseWheel", &[wheel])?;
        if !consumed {
            super::exposed_core::do_zoom_scroll(s, del);
        }
    }
    // updateMouseMove
    let (lmx, lmy) = {
        let m = ui_manager(s).borrow();
        (m.last_mouse_x, m.last_mouse_y)
    };
    let mut consumed_move = false;
    if lmx != mx || lmy != my {
        let ui = ui_manager(s).borrow().ui.clone();
        for u in ui.iter().rev() {
            if let Some(a) = atom_ui(u) {
                if !a.atom.borrow().visible {
                    continue;
                }
                let (ux, uy) = a.position();
                let d = (f64::from(mx - lmx), f64::from(my - lmy));
                let at = (f64::from(mx) - ux, f64::from(my) - uy);
                if !a.is_over_element(f64::from(mx), f64::from(my)) {
                    atom::on_mouse_move_outside(thread, a, d, at)?;
                } else if !consumed_move && atom::on_consume_mouse_move(thread, a, d, at)? {
                    consumed_move = true;
                }
                continue;
            }
            let e = el(u)?;
            let (visible, ux, uy, cap) = {
                let m = e.0.borrow();
                (m.visible, m.x, m.y, m.capture)
            };
            if !visible {
                continue;
            }
            let (dx, dy) = (f64::from(mx - lmx), f64::from(my - lmy));
            let over = {
                let m = e.0.borrow();
                let (fx, fy) = (f64::from(mx), f64::from(my));
                fx >= m.x
                    && fy >= m.y
                    && fx < m.x + f64::from(m.width)
                    && fy < m.y + f64::from(m.height)
            };
            let _ = (ux, uy);
            if !over && !cap {
                on_mouse_move_outside(s, thread, u, dx, dy)?;
            } else if !consumed_move && on_mouse_move(s, thread, u, dx, dy)? {
                consumed_move = true;
            }
        }
    }
    let playing = s.state.iso_players.borrow()[0].is_some();
    let camera = s.state.camera.borrow().clone();
    if playing && !consumed_move && camera.is_some() {
        let picked = super::object_picker::context_pick(s)?;
        s.state.pick.borrow_mut().picked = picked;
        // mxw, myw: Mouse.getX / getY, `(int) (x * getZoom(0))`
        let zoom = s.state.offscreen_buffer.borrow().zoom();
        super::building::pick_tile(s, mx as f32 * zoom, my as f32 * zoom);
        let [wx, wy] = [mx, my].map(|v| Object::Number(f64::from((v as f32 * zoom) as i32)));
        fire(thread, "OnMouseMove", &[fx.clone(), fy.clone(), wx, wy])?;
    }
    {
        let mut m = ui_manager(s).borrow_mut();
        m.last_mouse_x = mx;
        m.last_mouse_y = my;
    }
    // updateUIElements
    let mut i = 0;
    loop {
        let Some(u) = ui_manager(s).borrow().ui.get(i).cloned() else {
            break;
        };
        update(s, thread, &u, do_tick)?;
        i += 1;
    }
    Ok(())
}

/// zombie.ui.UIElement.onConsumeKeyPress / onConsumeKeyRepeat / onConsumeKeyRelease: the table's `handler` (key) by
/// protectedCallVoid, then `isKeyConsumed` (key) by protectedCallBoolean (no function or no boolean: false).
fn on_consume_key(
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    handler: &str,
    key: usize,
) -> Result<bool, Fail> {
    let table = el(u)?.0.borrow().table.clone();
    let k = Object::Number(key as f64);
    let f = tableget(&table, handler)?;
    if !f.is_nil() {
        call_void(thread, &f, &[table_obj(&table), k.clone()])?;
    }
    let c = tableget(&table, "isKeyConsumed")?;
    if c.is_nil() {
        return Ok(false);
    }
    Ok(pcall_boolean(thread, &c, &[table_obj(&table), k])?.unwrap_or(false))
}

/// zombie.ui.UIManager.onKeyPress / onKeyRepeat / onKeyRelease: the top-level elements, last first; the first visible
/// one that wants key events and consumes the key ends it (true).
fn ui_manager_on_key(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    handler: &str,
    key: usize,
) -> Result<bool, Fail> {
    let ui = ui_manager(s).borrow().ui.clone();
    for u in ui.iter().rev() {
        if let Some(a) = atom_ui(u) {
            if a.atom.borrow().visible && atom::on_consume_key(thread, a, handler, key)? {
                return Ok(true);
            }
            continue;
        }
        let wants = {
            let m = el(u)?.0.borrow();
            m.visible && m.want_key_events
        };
        if wants && on_consume_key(thread, u, handler, key)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// zombie.input.GameKeyboard.update: with a created keyboard, each key 1..255 against the last update: a release
/// (unless eaten, loading, typing in a text box or a UI element consumes onKeyRelease) fires OnKeyPressed,
/// OnCustomUIKey and OnCustomUIKeyReleased; a key held (unless consumed by onKeyRepeat) fires OnKeyKeepPressed; a
/// press (unless consumed by onKeyPress) fires OnKeyStartPressed and OnCustomUIKeyPressed. LuaManager.thread is
/// UIManager.defaultthread in the menu.
pub fn game_keyboard_update(
    s: &Rc<JavaStatics>,
    env: &TableRef,
    thread: &mut KahluaThread,
) -> Result<(), Fail> {
    let (created, state) = {
        let k = s.state.keyboard.borrow();
        (k.state_created, k.state)
    };
    if !created {
        return Ok(());
    }
    {
        let mut k = s.state.keyboard.borrow_mut();
        if k.down.is_none() {
            k.down = Some(vec![false; state.len()]);
            k.last_down = vec![false; state.len()];
            k.eat_key = vec![false; state.len()];
        }
    }
    let fire = |thread: &mut KahluaThread, name: &str, n: usize| -> Result<(), Fail> {
        s.events
            .trigger_event(name, env, thread, &[Object::Number(n as f64)])
            .map_err(Fail::Lua)?;
        Ok(())
    };
    let doing_text_entry = text_entry::is_typing(s);
    for n in 1..state.len() {
        let (down, last, no_events, do_lua) = {
            let mut k = s.state.keyboard.borrow_mut();
            let last = k.down.as_ref().is_some_and(|d| d[n]);
            k.last_down[n] = last;
            if let Some(d) = k.down.as_mut() {
                d[n] = state[n];
            }
            (
                state[n],
                last,
                k.no_events_while_loading,
                k.do_lua_key_pressed,
            )
        };
        let eaten = |s: &Rc<JavaStatics>| s.state.keyboard.borrow().eat_key[n];
        if !down && last {
            if eaten(s) {
                s.state.keyboard.borrow_mut().eat_key[n] = false;
                continue;
            }
            if no_events || doing_text_entry || ui_manager_on_key(s, thread, "onKeyRelease", n)? {
                continue;
            }
            if do_lua {
                fire(thread, "OnKeyPressed", n)?;
            }
            fire(thread, "OnCustomUIKey", n)?;
            fire(thread, "OnCustomUIKeyReleased", n)?;
        }
        if down && last {
            if no_events || doing_text_entry || ui_manager_on_key(s, thread, "onKeyRepeat", n)? {
                continue;
            }
            if do_lua {
                fire(thread, "OnKeyKeepPressed", n)?;
            }
        }
        if down
            && !last
            && !no_events
            && !doing_text_entry
            && !eaten(s)
            && !ui_manager_on_key(s, thread, "onKeyPress", n)?
            && !eaten(s)
        {
            if do_lua {
                fire(thread, "OnKeyStartPressed", n)?;
            }
            fire(thread, "OnCustomUIKeyPressed", n)?;
        }
    }
    Ok(())
}
