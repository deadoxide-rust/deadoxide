//! zombie.ui.AtomUI, AtomUIText and AtomUITexture as Lua values: the constructors and methods the PZAPI.UI scripts
//! call, what UIManager does with one (the UIElementInterface part) and the drawing.
//! NOT PORTED: the mouse buttons past the second one on elements (as `lua::ui_input`).
use std::rc::Rc;

use super::exposed_client::static_args;
use super::exposed_methods::{
    bool_arg as boolean_arg, npe, ret, ret_bool, string_arg, type_error, want_args, ArrayListObject,
};
use super::exposed_ui::{call_void, double_arg, push_to_top, ui_manager, with_tm};
use super::exposer::{Fail, Imp, JavaEnum, JavaStatics, Ret};
use super::ui_input::pcall_boolean;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{lstr, Object, TableRef};
use crate::zombie::core::opengl::vbo_renderer::{RunShader, RunTexture, VBORenderer};
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::ui::atom_ui::{
    atom_ui, AtomKind, AtomTexture, AtomUi, AtomUiObject, ATOM, HANDLERS, TEXT, TEXTURE,
};
use crate::zombie::ui::ui_font::UIFont;

type Atom = Rc<AtomUiObject>;

fn num(v: f64) -> Object {
    Object::Number(v)
}

fn table_of(o: &AtomUiObject) -> Object {
    let table = o.atom.borrow().table.clone();
    table.map_or(Object::Nil, Object::Table)
}

/// zombie.ui.AtomUI.loadFromTable's reads: UIManager.tableget(this.table, key)
struct Reader<'a> {
    thread: &'a mut KahluaThread,
    table: Object,
}

impl Reader<'_> {
    fn get(&mut self, key: &str) -> Result<Object, Fail> {
        if self.table.is_nil() {
            return Ok(Object::Nil);
        }
        self.thread
            .tableget(&self.table, &Object::str(key))
            .map_err(Fail::Lua)
    }
    /// `tableget(...) instanceof Double d ? d : null`
    fn number(&mut self, key: &str) -> Result<Option<f64>, Fail> {
        Ok(match self.get(key)? {
            Object::Number(n) => Some(n),
            _ => None,
        })
    }
    fn double(&mut self, key: &str, default: f64) -> Result<f64, Fail> {
        Ok(self.number(key)?.unwrap_or(default))
    }
    fn boolean(&mut self, key: &str, default: bool) -> Result<bool, Fail> {
        Ok(match self.get(key)? {
            Object::Boolean(b) => b,
            _ => default,
        })
    }
    fn string(&mut self, key: &str) -> Result<crate::se::krka::kahlua::vm::object::LuaStr, Fail> {
        Ok(match self.get(key)? {
            Object::String(s) => s,
            _ => lstr(""),
        })
    }
    /// zombie.ui.AtomUITexture.tryGetTexture
    fn texture(&mut self, key: &str) -> Result<Option<TextureRef>, Fail> {
        let value = self.get(key)?;
        if !matches!(value, Object::Table(_)) {
            return Ok(as_texture(&value));
        }
        let get = self
            .thread
            .tableget(&value, &Object::str("getTexture"))
            .map_err(Fail::Lua)?;
        if !matches!(get, Object::Closure(_) | Object::Function(_)) {
            return Ok(None);
        }
        let got = self
            .thread
            .call_args(&get, &[value, Object::Nil, Object::Nil])
            .map_err(Fail::Lua)?;
        Ok(as_texture(&got))
    }
}

fn as_texture(o: &Object) -> Option<TextureRef> {
    let Object::Userdata(u) = o else {
        return None;
    };
    u.as_any()
        .downcast_ref::<super::exposed_game::TextureObject>()
        .map(|t| t.0.clone())
}

/// `value instanceof UIFont`
fn as_font(o: &Object) -> Option<UIFont> {
    let Object::Userdata(u) = o else {
        return None;
    };
    if u.class().name != "zombie.ui.UIFont" {
        return None;
    }
    let e = u.as_any().downcast_ref::<JavaEnum>()?;
    UIFont::values()
        .get(usize::try_from(e.ordinal).ok()?)
        .copied()
}

/// zombie.ui.AtomUI.loadFromTable and its overrides
fn load_from_table(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    o: &AtomUiObject,
) -> Result<(), Fail> {
    let table = table_of(o);
    let mut r = Reader { thread, table };
    let uiname = r.string("uiname")?;
    let x = r.double("x", 0.0)?;
    let y = r.double("y", 0.0)?;
    let width = f64::from(r.double("width", 256.0)? as f32);
    let height = f64::from(r.double("height", 256.0)? as f32);
    let pivot_x = r.double("pivotX", 0.0)?;
    let pivot_y = r.double("pivotY", 0.0)?;
    let angle = r.double("angle", 0.0)?;
    let scale_x = r.double("scaleX", 1.0)?;
    let scale_y = r.double("scaleY", 1.0)?;
    let mut color = [1.0f32; 4];
    for (c, key) in color.iter_mut().zip(["r", "g", "b", "a"]) {
        *c = r.double(key, 1.0)? as f32;
    }
    let visible = r.boolean("visible", true)?;
    let enabled = r.boolean("enabled", true)?;
    let stencil = r.boolean("isStencil", false)?;
    let anchor_left = r.number("anchorLeft")?;
    let anchor_right = r.number("anchorRight")?;
    let anchor_top = r.number("anchorTop")?;
    let anchor_down = r.number("anchorDown")?;
    let mut handlers: [Object; HANDLERS.len()] = Default::default();
    for (h, key) in handlers.iter_mut().zip(HANDLERS) {
        // tryGetClosure: a Java function is not a LuaClosure
        if let f @ Object::Closure(_) = r.get(key)? {
            *h = f;
        }
    }
    {
        let mut a = o.atom.borrow_mut();
        a.uiname = Some(uiname);
        (a.x, a.y, a.width, a.height) = (x, y, width, height);
        (a.pivot_x, a.pivot_y, a.angle) = (pivot_x, pivot_y, angle);
        (a.scale_x, a.scale_y, a.color) = (scale_x, scale_y, color);
        (a.visible, a.enabled, a.stencil) = (visible, enabled, stencil);
        (a.anchor_left, a.anchor_right) = (anchor_left, anchor_right);
        (a.anchor_top, a.anchor_down) = (anchor_top, anchor_down);
        a.handlers = handlers;
    }
    let is = |k: fn(&AtomKind) -> bool| k(&o.kind.borrow());
    if is(|k| matches!(k, AtomKind::Text(_))) {
        let font = as_font(&r.get("font")?).unwrap_or(UIFont::SdfRegular);
        let font = with_tm(s, |tm| tm.get_font_from_enum(Some(font)))?;
        let text = r.string("text")?;
        let tracking = r.double("textTracking", 0.0)?;
        let leading = r.double("textLeading", 0.0)?;
        let auto_width = r.double("autoWidth", -1.0)? as i32;
        let thick = r.double("outlineThick", 0.0)? as f32;
        let mut outline = [0.0f32; 4];
        let keys = [
            "outlineColorR",
            "outlineColorG",
            "outlineColorB",
            "outlineColorA",
        ];
        for (c, key) in outline.iter_mut().zip(keys) {
            *c = r.double(key, 0.0)? as f32;
        }
        let shadow = r.boolean("shadow", false)?;
        if let AtomKind::Text(t) = &mut *o.kind.borrow_mut() {
            t.font_to_use = font;
            t.text = Some(text);
            (t.text_tracking, t.text_leading) = (tracking, leading);
            t.auto_width = auto_width;
            (t.outline_thick, t.outline_color) = (thick, outline);
            t.shadow_value = if shadow { 1.0 } else { 0.0 };
        }
    } else if is(|k| matches!(k, AtomKind::Texture(_))) {
        let tex = r.texture("texture")?;
        let top = r.double("sliceTop", 0.0)?;
        let down = r.double("sliceDown", 0.0)?;
        let left = r.double("sliceLeft", 0.0)?;
        let right = r.double("sliceRight", 0.0)?;
        let delay = r.double("animDelay", 0.0)?;
        let frames = r.double("animFrameNum", 0.0)? as i32;
        let rows = r.double("animFrameRows", 0.0)? as i32;
        let columns = r.double("animFrameColumns", 0.0)? as i32;
        if let AtomKind::Texture(t) = &mut *o.kind.borrow_mut() {
            t.tex = tex;
            (t.slice_top, t.slice_down) = (top, down);
            (t.slice_left, t.slice_right) = (left, right);
            t.anim_delay = delay;
            t.anim_frame_num = frames;
            t.anim_frame_rows = rows;
            t.anim_frame_columns = columns;
        }
    }
    Ok(())
}

fn update_internal_values(o: &AtomUiObject) -> Result<(), Fail> {
    o.update_internal_values().ok_or_else(npe)
}

/// zombie.ui.AtomUI.setWidthSilent / setHeightSilent
fn set_size_silent(o: &AtomUiObject, wide: bool, value: f64) -> Result<(), Fail> {
    let table = {
        let mut a = o.atom.borrow_mut();
        if wide {
            a.width = value;
        } else {
            a.height = value;
        }
        a.table.clone().ok_or_else(npe)?
    };
    let key = if wide { "width" } else { "height" };
    KahluaTableImpl::rawset(&table, Object::str(key), num(value));
    update_internal_values(o)
}

/// zombie.ui.AtomUI.updateSize: the anchors to the parent's sides
fn update_size(o: &AtomUiObject) -> Result<(), Fail> {
    let Some(parent) = o.parent() else {
        return Ok(());
    };
    let (p_width, p_height, p_pivot_x, p_pivot_y) = {
        let p = parent.atom.borrow();
        (p.width, p.height, p.pivot_x, p.pivot_y)
    };
    let (left, right, top, down) = {
        let a = o.atom.borrow();
        (a.anchor_left, a.anchor_right, a.anchor_top, a.anchor_down)
    };
    if let (Some(l), Some(r)) = (left, right) {
        let scale = o.atom.borrow().scale_x;
        set_size_silent(o, true, (p_width - l + r) / scale)?;
    }
    {
        let a = &mut *o.atom.borrow_mut();
        if let Some(l) = left {
            a.x = -p_pivot_x * p_width + l + a.pivot_x * a.width * a.scale_x;
        } else if let Some(r) = right {
            a.x = (1.0 - p_pivot_x) * p_width + r - (1.0 - a.pivot_x) * a.width * a.scale_x;
        }
    }
    if let (Some(t), Some(d)) = (top, down) {
        let scale = o.atom.borrow().scale_y;
        set_size_silent(o, false, (p_height - t + d) / scale)?;
    }
    let a = &mut *o.atom.borrow_mut();
    if let Some(t) = top {
        a.y = -p_pivot_y * p_height + t + a.pivot_y * a.height * a.scale_y;
    } else if let Some(d) = down {
        a.y = (1.0 - p_pivot_y) * p_height + d - (1.0 - a.pivot_y) * a.height * a.scale_y;
    }
    Ok(())
}

/// zombie.ui.AtomUI.onResize
fn on_resize(thread: &mut KahluaThread, o: &AtomUiObject) -> Result<(), Fail> {
    update_size(o)?;
    let f = o.handler("onResize");
    if !f.is_nil() {
        let (w, h) = {
            let a = o.atom.borrow();
            (a.width, a.height)
        };
        call_void(thread, &f, &[table_of(o), num(w), num(h)])?;
    }
    let mut i = 0;
    while let Some(n) = o.node(i) {
        on_resize(thread, &n)?;
        i += 1;
    }
    Ok(())
}

/// zombie.ui.AtomUI.bringToTop: of the root
fn bring_to_top(s: &Rc<JavaStatics>, o: &AtomUiObject) -> Result<(), Fail> {
    match o.parent() {
        Some(p) => bring_to_top(s, &p),
        None => push_to_top(s, o.rc()),
    }
}

/// The nodes, last first, each with the point in its parent's coordinates less its position
fn nodes_from_last(o: &AtomUiObject) -> Vec<Atom> {
    o.atom.borrow().nodes.iter().rev().cloned().collect()
}

/// zombie.ui.AtomUI.onConsumeMouseButtonDown / onConsumeMouseButtonUp
pub(super) fn on_consume_mouse_button(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    o: &AtomUiObject,
    btn: i32,
    (x, y): (f64, f64),
    down: bool,
) -> Result<bool, Fail> {
    if !o.atom.borrow().enabled {
        return Ok(false);
    }
    let [lx, ly] = o.to_local_coordinates(x, y);
    if down {
        bring_to_top(s, o)?;
    }
    let mut consumed = false;
    for ui in nodes_from_last(o) {
        let (ux, uy) = ui.position();
        let at = (lx - ux, ly - uy);
        if consumed || !ui.is_over_element_local(at.0, at.1) {
            on_mouse_button_outside(thread, &ui, btn, at, down)?;
        } else if on_consume_mouse_button(s, thread, &ui, btn, at, down)? {
            consumed = true;
        }
    }
    let f = o.handler(if down {
        "onMouseButtonDown"
    } else {
        "onMouseButtonUp"
    });
    if !consumed && o.inside(lx, ly) && !f.is_nil() {
        let args = [table_of(o), num(f64::from(btn)), num(lx), num(ly)];
        return Ok(pcall_boolean(thread, &f, &args)? == Some(true));
    }
    Ok(consumed)
}

/// zombie.ui.AtomUI.onMouseButtonDownOutside / onMouseButtonUpOutside
pub(super) fn on_mouse_button_outside(
    thread: &mut KahluaThread,
    o: &AtomUiObject,
    btn: i32,
    (x, y): (f64, f64),
    down: bool,
) -> Result<(), Fail> {
    if !o.atom.borrow().enabled {
        return Ok(());
    }
    let [lx, ly] = o.to_local_coordinates(x, y);
    for ui in nodes_from_last(o) {
        let (ux, uy) = ui.position();
        on_mouse_button_outside(thread, &ui, btn, (lx - ux, ly - uy), down)?;
    }
    let f = o.handler(if down {
        "onMouseButtonDownOutside"
    } else {
        "onMouseButtonUpOutside"
    });
    if !f.is_nil() {
        let args = [table_of(o), num(f64::from(btn)), num(lx), num(ly)];
        call_void(thread, &f, &args)?;
    }
    Ok(())
}

/// zombie.ui.AtomUI.onConsumeMouseWheel
pub(super) fn on_consume_mouse_wheel(
    thread: &mut KahluaThread,
    o: &AtomUiObject,
    del: f64,
    (x, y): (f64, f64),
) -> Result<bool, Fail> {
    if !o.atom.borrow().enabled {
        return Ok(false);
    }
    let [lx, ly] = o.to_local_coordinates(x, y);
    for ui in nodes_from_last(o) {
        let (ux, uy) = ui.position();
        let at = (lx - ux, ly - uy);
        if ui.is_over_element_local(at.0, at.1) && on_consume_mouse_wheel(thread, &ui, del, at)? {
            return Ok(true);
        }
    }
    let f = o.handler("onMouseWheel");
    if !o.inside(lx, ly) || f.is_nil() {
        return Ok(false);
    }
    let args = [table_of(o), num(del), num(lx), num(ly)];
    Ok(pcall_boolean(thread, &f, &args)? == Some(true))
}

/// zombie.ui.AtomUI.onConsumeMouseMove
pub(super) fn on_consume_mouse_move(
    thread: &mut KahluaThread,
    o: &AtomUiObject,
    (dx, dy): (f64, f64),
    (x, y): (f64, f64),
) -> Result<bool, Fail> {
    if !o.atom.borrow().enabled {
        return Ok(false);
    }
    let [lx, ly] = o.to_local_coordinates(x, y);
    let mut consumed = false;
    for ui in nodes_from_last(o) {
        let (ux, uy) = ui.position();
        let at = (lx - ux, ly - uy);
        if consumed || !ui.is_over_element_local(at.0, at.1) {
            on_mouse_move_outside(thread, &ui, (dx, dy), at)?;
        } else if on_consume_mouse_move(thread, &ui, (dx, dy), at)? {
            consumed = true;
        }
    }
    let f = o.handler("onMouseMove");
    if !consumed && o.inside(lx, ly) && !f.is_nil() {
        let args = [table_of(o), num(dx), num(dy)];
        return Ok(pcall_boolean(thread, &f, &args)? == Some(true));
    }
    Ok(consumed)
}

/// zombie.ui.AtomUI.onExtendMouseMoveOutside
pub(super) fn on_mouse_move_outside(
    thread: &mut KahluaThread,
    o: &AtomUiObject,
    (dx, dy): (f64, f64),
    (x, y): (f64, f64),
) -> Result<(), Fail> {
    if !o.atom.borrow().enabled {
        return Ok(());
    }
    let [lx, ly] = o.to_local_coordinates(x, y);
    for ui in nodes_from_last(o) {
        let (ux, uy) = ui.position();
        on_mouse_move_outside(thread, &ui, (dx, dy), (lx - ux, ly - uy))?;
    }
    let f = o.handler("onMouseMoveOutside");
    if !f.is_nil() {
        call_void(thread, &f, &[table_of(o), num(dx), num(dy)])?;
    }
    Ok(())
}

/// zombie.ui.AtomUI.update
pub(super) fn update(
    thread: &mut KahluaThread,
    o: &AtomUiObject,
    do_tick: bool,
) -> Result<(), Fail> {
    if !o.atom.borrow().enabled || !do_tick {
        return Ok(());
    }
    let f = o.handler("update");
    if !f.is_nil() {
        call_void(thread, &f, &[table_of(o)])?;
    }
    let mut i = 0;
    while let Some(n) = o.node(i) {
        update(thread, &n, do_tick)?;
        i += 1;
    }
    Ok(())
}

/// zombie.ui.AtomUI.onConsumeKeyPress / onConsumeKeyRepeat / onConsumeKeyRelease, by the function's key
pub(super) fn on_consume_key(
    thread: &mut KahluaThread,
    o: &AtomUiObject,
    handler: &str,
    key: usize,
) -> Result<bool, Fail> {
    if !o.atom.borrow().enabled {
        return Ok(false);
    }
    for ui in nodes_from_last(o) {
        if on_consume_key(thread, &ui, handler, key)? {
            return Ok(true);
        }
    }
    let f = o.handler(handler);
    Ok(!f.is_nil() && pcall_boolean(thread, &f, &[table_of(o), num(key as f64)])? == Some(true))
}

/// zombie.ui.AtomUI.render and its overrides
pub(super) fn render(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    o: &AtomUiObject,
) -> Result<(), Fail> {
    if !o.atom.borrow().visible {
        return Ok(());
    }
    draw_text(s, o)?;
    draw_texture(s, o);
    if !o.check_stencil_collision() {
        return Ok(());
    }
    let f = o.handler("renderUpdate");
    if !f.is_nil() {
        call_void(thread, &f, &[table_of(o)])?;
    }
    let stencil = o.atom.borrow().stencil;
    if stencil {
        set_stencil_rect(s, o);
    }
    let mut i = 0;
    while let Some(n) = o.node(i) {
        let node = if stencil {
            Rc::downgrade(&o.rc())
        } else {
            o.atom.borrow().stencil_node.clone()
        };
        n.atom.borrow_mut().stencil_node = node;
        render(s, thread, &n)?;
        i += 1;
    }
    if stencil {
        clear_stencil_rect(s);
    }
    Ok(())
}

/// zombie.ui.AtomUIText.drawText (the magnification filter's debug option is not ported). A glyph without a picture
/// draws nothing.
fn draw_text(s: &Rc<JavaStatics>, o: &AtomUiObject) -> Result<(), Fail> {
    let kind = o.kind.borrow();
    let AtomKind::Text(t) = &*kind else {
        return Ok(());
    };
    let (pivot_x, pivot_y, rgba) = {
        let a = o.atom.borrow();
        (a.pivot_x, a.pivot_y, a.color)
    };
    // SDFShader.updateOutline: `(1 - thick) / 2`
    let shader = RunShader::Sdf {
        threshold: o.get_sdf_threshold(),
        shadow: t.shadow_value,
        outline_thick: (1.0 - t.outline_thick) / 2.0,
        outline_color: t.outline_color,
    };
    let dx = pivot_x * f64::from(t.layout.text_width);
    let dy = pivot_y * f64::from(t.layout.text_height);
    let font = t.font_to_use.as_ref().ok_or_else(npe)?.borrow();
    let mut vbor = VBORenderer::default();
    let mut page: Option<String> = None;
    for ch in &t.layout.chars {
        let Some(def) = &font.chars[ch.def] else {
            continue;
        };
        let Some(tex) = &def.image else {
            continue;
        };
        let tex = tex.borrow();
        if page.as_deref() != Some(&tex.data_path) {
            page = Some(tex.data_path.clone());
            vbor.start_run();
            vbor.set_mode(crate::zombie::core::opengl::vbo_renderer::Mode::Quads);
            vbor.set_texture_id(RunTexture::Path(tex.data_path.clone()));
            vbor.set_shader(shader);
        }
        let x0 = ch.x + f64::from(def.xoffset) - dx;
        let y0 = ch.y + f64::from(def.yoffset) - dy;
        let x1 = x0 + f64::from(def.width);
        let y1 = y0 + f64::from(def.height);
        let corners = o.corners([x0, x1, y0, y1]);
        vbor.add_quad(
            corners.map(|p| p.map(|v| v as f32)),
            [
                [tex.x_start, tex.y_start],
                [tex.x_end, tex.y_start],
                [tex.x_end, tex.y_end],
                [tex.x_start, tex.y_end],
            ],
            rgba,
        );
    }
    let runs = vbor.bake(|_, p| p);
    if !runs.is_empty() {
        let mut sprites = s.state.sprite_renderer.borrow_mut();
        sprites.populating.get_active_state().draw_generic(runs);
    }
    Ok(())
}

/// zombie.ui.AtomUITexture.render before AtomUI.render: drawTexture, drawTextureSlice9 or drawTextureAnim with its
/// clock
fn draw_texture(s: &Rc<JavaStatics>, o: &AtomUiObject) {
    let mut kind = o.kind.borrow_mut();
    let AtomKind::Texture(t) = &mut *kind else {
        return;
    };
    if !t.texture_is_ready {
        t.texture_is_ready = t.is_ready();
        if t.texture_is_ready {
            t.update_slices(&o.atom.borrow());
        }
    } else if t.is_slice9 {
        for slice in &t.slices {
            draw_quad(s, o, t, slice.side, Some(slice.uv));
        }
    } else if t.is_anim {
        // the original throws past the last slice; nothing is drawn here
        if let Some(slice) = t.slices.get(t.frame_index as usize) {
            draw_quad(s, o, t, o.sides(), Some(slice.uv));
        }
        if t.is_anim_play {
            let time = s.platform.current_time_millis.get();
            t.frame_timer += time - t.before_time;
            if t.frame_timer as f64 > t.anim_delay {
                t.frame_timer = (t.frame_timer as f64 - t.anim_delay) as i64;
                t.frame_index += 1;
                if t.frame_index >= t.anim_frame_num {
                    t.frame_index = 0;
                }
            }
            t.before_time = time;
        }
    } else {
        draw_quad(s, o, t, o.sides(), None);
    }
}

/// SpriteRenderer.render(tex, the absolute corners of `side`, [the UVs,] colour); `side` and `uv` are left, right,
/// top, down. A turned picture goes as a run: the sprite stream here draws upright pictures only.
fn draw_quad(
    s: &Rc<JavaStatics>,
    o: &AtomUiObject,
    t: &AtomTexture,
    side: [f64; 4],
    uv: Option<[f64; 4]>,
) {
    let p = o.corners(side).map(|p| p.map(|v| v as f32));
    let rgba = o.atom.borrow().color;
    let xy = [
        p[0][0], p[0][1], p[1][0], p[1][1], p[2][0], p[2][1], p[3][0], p[3][1],
    ];
    let mut sprites = s.state.sprite_renderer.borrow_mut();
    let sr = sprites.populating.get_active_state();
    let Some(tex) = &t.tex else {
        sr.render_poly(xy, rgba[0], rgba[1], rgba[2], rgba[3]);
        return;
    };
    let [u0, u1, v0, v1] = match uv {
        Some(uv) => uv.map(|v| v as f32),
        None => {
            let t = tex.borrow();
            [t.x_start, t.x_end, t.y_start, t.y_end]
        }
    };
    let upright = p[0][0] == p[3][0]
        && p[1][0] == p[2][0]
        && p[0][1] == p[1][1]
        && p[2][1] == p[3][1]
        && p[1][0] > p[0][0]
        && p[2][1] > p[0][1];
    if upright {
        sr.render_quad_uv(tex, xy, [u0, v0, u1, v0, u1, v1, u0, v1], rgba);
    } else {
        sr.draw_generic(super::exposed_map_windows::quad_run(
            &tex.borrow().data_path,
            p,
            [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
            rgba,
            (0, 0),
        ));
    }
}

/// The part setStencilRect and repaintStencilRect share: the element's rectangle written into the stencil at the
/// current level, which the next draws then test
fn write_stencil(s: &Rc<JavaStatics>, o: &AtomUiObject, level: i32) {
    let p = o.corners(o.sides()).map(|p| p.map(|v| v as f32));
    let mut sr = s.state.sprite_renderer.borrow_mut();
    sr.indie_gl_stencil_func(519, level, 255);
    sr.indie_gl_stencil_op(7680, 7680, 7681);
    sr.indie_gl_color_mask(false, false, false, false);
    sr.populating.get_active_state().render_poly(
        [
            p[0][0], p[0][1], p[1][0], p[1][1], p[2][0], p[2][1], p[3][0], p[3][1],
        ],
        1.0,
        0.0,
        0.0,
        1.0,
    );
    sr.indie_gl_color_mask(true, true, true, true);
    sr.indie_gl_stencil_op(7680, 7680, 7680);
    sr.indie_gl_stencil_func(514, level, 255);
}

/// zombie.ui.AtomUI.setStencilRect
fn set_stencil_rect(s: &Rc<JavaStatics>, o: &AtomUiObject) {
    {
        let mut sr = s.state.sprite_renderer.borrow_mut();
        sr.indie_gl_stencil_mask(255);
        sr.indie_stencil_test(true);
        sr.indie_alpha_test(true);
    }
    let level = {
        let mut um = ui_manager(s).borrow_mut();
        um.atom_stencil_level += 1;
        um.atom_stencil_level
    };
    write_stencil(s, o, level);
}

/// zombie.ui.AtomUI.clearStencilRect
fn clear_stencil_rect(s: &Rc<JavaStatics>) {
    let level = {
        let mut um = ui_manager(s).borrow_mut();
        if um.atom_stencil_level > 0 {
            um.atom_stencil_level -= 1;
        }
        um.atom_stencil_level
    };
    let mut sr = s.state.sprite_renderer.borrow_mut();
    if level > 0 {
        sr.indie_gl_stencil_func(514, level, 255);
    } else {
        sr.indie_gl_alpha_func(519, 0.0);
        sr.indie_stencil_test(false);
        sr.indie_alpha_test(false);
        sr.indie_gl_stencil_func(519, 255, 255);
        sr.indie_gl_stencil_op(7680, 7680, 7680);
        sr.indie_gl_clear(1280);
    }
}

/// zombie.ui.AtomUI.repaintStencilRect
fn repaint_stencil_rect(s: &Rc<JavaStatics>, o: &AtomUiObject) {
    let level = ui_manager(s).borrow().atom_stencil_level;
    if level > 0 {
        write_stencil(s, o, level);
    }
}

fn new_atom(cf: &FrameRef, n: i32, class: &'static str) -> Ret {
    static_args(n, 1)?;
    let table: Option<TableRef> = match cf.get(0) {
        Object::Nil => None,
        Object::Table(t) => Some(t),
        o => return Err(type_error("KahluaTable", &o)),
    };
    ret(cf, Object::Userdata(AtomUiObject::new(class, table)))
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (ATOM, "new") => |_, _, cf, n| new_atom(cf, n, ATOM),
        (TEXT, "new") => |_, _, cf, n| new_atom(cf, n, TEXT),
        (TEXTURE, "new") => |_, _, cf, n| new_atom(cf, n, TEXTURE),
        _ => return None,
    })
}

/// An AtomUI argument: null for nil
fn atom_arg(cf: &FrameRef, i: i32) -> Result<Option<Atom>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if atom_ui(&u).is_some() => Ok(atom_ui(&u).map(AtomUiObject::rc)),
        o => Err(type_error("AtomUI", &o)),
    }
}

/// The receiver, with the number of parameters checked
fn me(cf: &FrameRef, n: i32, params: i32) -> Result<Atom, Fail> {
    want_args(n, true, params)?;
    atom_arg(cf, 0)?.ok_or_else(npe)
}

fn ret_atom(cf: &FrameRef, o: Option<Atom>) -> Ret {
    ret(cf, o.map_or(Object::Nil, |o| Object::Userdata(o)))
}

/// `field = (double) argument`
fn set_double(cf: &FrameRef, n: i32, f: impl FnOnce(&mut AtomUi, f64)) -> Result<Atom, Fail> {
    let o = me(cf, n, 1)?;
    let v = double_arg(cf, 1)?;
    f(&mut o.atom.borrow_mut(), v);
    Ok(o)
}

fn set_boolean(cf: &FrameRef, n: i32, f: impl FnOnce(&mut AtomUi, bool)) -> Ret {
    let o = me(cf, n, 1)?;
    let v = boolean_arg(cf, 1)?;
    f(&mut o.atom.borrow_mut(), v);
    Ok(0)
}

fn get_double(cf: &FrameRef, n: i32, f: impl FnOnce(&AtomUi) -> f64) -> Ret {
    let o = me(cf, n, 0)?;
    let v = f(&o.atom.borrow());
    ret(cf, num(v))
}

fn get_boolean(cf: &FrameRef, n: i32, f: impl FnOnce(&AtomUi) -> bool) -> Ret {
    let o = me(cf, n, 0)?;
    let v = f(&o.atom.borrow());
    ret_bool(cf, v)
}

/// getLuaLocalPosition, getLuaAbsolutePosition, getLuaParentPosition: a table with x and y
fn ret_position(cf: &FrameRef, n: i32, f: impl FnOnce(&AtomUiObject, f64, f64) -> [f64; 2]) -> Ret {
    let o = me(cf, n, 2)?;
    let [x, y] = f(&o, double_arg(cf, 1)?, double_arg(cf, 2)?);
    let data = KahluaTableImpl::new_ref();
    KahluaTableImpl::rawset(&data, Object::str("x"), num(x));
    KahluaTableImpl::rawset(&data, Object::str("y"), num(y));
    ret(cf, Object::Table(data))
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        ATOM => atom_method(name),
        TEXT => text_method(name).or_else(|| atom_method(name)),
        TEXTURE => texture_method(name).or_else(|| atom_method(name)),
        _ => None,
    }
}

fn atom_method(name: &str) -> Option<Imp> {
    Some(match name {
        // AtomUI.init; AtomUIText and AtomUITexture then update the internal values again
        "init" => |s, thread, cf, n| {
            let o = me(cf, n, 0)?;
            load_from_table(s, thread, &o)?;
            update_internal_values(&o)?;
            update_size(&o)?;
            if !matches!(*o.kind.borrow(), AtomKind::Plain) {
                update_internal_values(&o)?;
            }
            Ok(0)
        },
        "render" => |s, thread, cf, n| {
            render(s, thread, &*me(cf, n, 0)?)?;
            Ok(0)
        },
        "setX" => |_, _, cf, n| set_double(cf, n, |a, v| a.x = v).map(|_| 0),
        "setY" => |_, _, cf, n| set_double(cf, n, |a, v| a.y = v).map(|_| 0),
        "setWidth" => |_, thread, cf, n| {
            let o = set_double(cf, n, |a, v| a.width = v)?;
            update_internal_values(&o)?;
            on_resize(thread, &o)?;
            Ok(0)
        },
        "setHeight" => |_, thread, cf, n| {
            let o = set_double(cf, n, |a, v| a.height = v)?;
            update_internal_values(&o)?;
            on_resize(thread, &o)?;
            Ok(0)
        },
        "setWidthSilent" => |_, _, cf, n| {
            let o = me(cf, n, 1)?;
            set_size_silent(&o, true, double_arg(cf, 1)?)?;
            Ok(0)
        },
        "setHeightSilent" => |_, _, cf, n| {
            let o = me(cf, n, 1)?;
            set_size_silent(&o, false, double_arg(cf, 1)?)?;
            Ok(0)
        },
        "setPivotX" => |_, _, cf, n| {
            update_internal_values(&*set_double(cf, n, |a, v| a.pivot_x = v)?)?;
            Ok(0)
        },
        "setPivotY" => |_, _, cf, n| {
            update_internal_values(&*set_double(cf, n, |a, v| a.pivot_y = v)?)?;
            Ok(0)
        },
        "setAngle" => |_, _, cf, n| {
            update_internal_values(&*set_double(cf, n, |a, v| a.angle = v)?)?;
            Ok(0)
        },
        "setScaleX" => |_, thread, cf, n| {
            on_resize(thread, &*set_double(cf, n, |a, v| a.scale_x = v)?)?;
            Ok(0)
        },
        "setScaleY" => |_, thread, cf, n| {
            on_resize(thread, &*set_double(cf, n, |a, v| a.scale_y = v)?)?;
            Ok(0)
        },
        "getX" => |_, _, cf, n| get_double(cf, n, |a| a.x),
        "getY" => |_, _, cf, n| get_double(cf, n, |a| a.y),
        "getWidth" => |_, _, cf, n| get_double(cf, n, |a| a.width),
        "getHeight" => |_, _, cf, n| get_double(cf, n, |a| a.height),
        "getPivotX" => |_, _, cf, n| get_double(cf, n, |a| a.pivot_x),
        "getPivotY" => |_, _, cf, n| get_double(cf, n, |a| a.pivot_y),
        "getAngle" => |_, _, cf, n| get_double(cf, n, |a| a.angle),
        "getScaleX" => |_, _, cf, n| get_double(cf, n, |a| a.scale_x),
        "getScaleY" => |_, _, cf, n| get_double(cf, n, |a| a.scale_y),
        "getMaxDrawHeight" | "getRenderThisPlayerOnly" => |_, _, cf, n| get_double(cf, n, |_| -1.0),
        "isVisible" => |_, _, cf, n| get_boolean(cf, n, |a| a.visible),
        "isEnabled" => |_, _, cf, n| get_boolean(cf, n, |a| a.enabled),
        "isAlwaysOnTop" => |_, _, cf, n| get_boolean(cf, n, |a| a.always_on_top),
        "isBackMost" => |_, _, cf, n| get_boolean(cf, n, |a| a.always_back),
        "isIgnoreLossControl"
        | "isFollowGameWorld"
        | "isCapture"
        | "isModalVisible"
        | "isForceCursorVisible" => |_, _, cf, n| get_boolean(cf, n, |_| false),
        "isDefaultDraw" | "isWantKeyEvents" => |_, _, cf, n| get_boolean(cf, n, |_| true),
        "setVisible" => |_, _, cf, n| set_boolean(cf, n, |a, v| a.visible = v),
        "setEnabled" => |_, _, cf, n| set_boolean(cf, n, |a, v| a.enabled = v),
        "setAlwaysOnTop" => |_, _, cf, n| set_boolean(cf, n, |a, v| a.always_on_top = v),
        "setBackMost" => |_, _, cf, n| set_boolean(cf, n, |a, v| a.always_back = v),
        "bringToTop" => |s, _, cf, n| {
            bring_to_top(s, &*me(cf, n, 0)?)?;
            Ok(0)
        },
        "isOverElement" | "isPointOver" => |_, _, cf, n| {
            let o = me(cf, n, 2)?;
            ret_bool(
                cf,
                o.is_over_element(double_arg(cf, 1)?, double_arg(cf, 2)?),
            )
        },
        "isMouseOver" => |s, _, cf, n| {
            let o = me(cf, n, 0)?;
            let (x, y) = {
                let m = s.state.mouse.borrow();
                (m.x, m.y)
            };
            ret_bool(cf, o.is_over_element(f64::from(x), f64::from(y)))
        },
        "getParent" | "getParentNode" => |_, _, cf, n| {
            let o = me(cf, n, 0)?;
            ret_atom(cf, o.parent())
        },
        "setParentNode" => |_, _, cf, n| {
            let o = me(cf, n, 1)?;
            let parent = atom_arg(cf, 1)?;
            o.atom.borrow_mut().parent_node =
                parent.map_or_else(Default::default, |p| Rc::downgrade(&p));
            Ok(0)
        },
        "addNode" => |_, _, cf, n| {
            let o = me(cf, n, 1)?;
            let el = atom_arg(cf, 1)?.ok_or_else(npe)?;
            o.atom.borrow_mut().nodes.push(el.clone());
            el.atom.borrow_mut().parent_node = Rc::downgrade(&o);
            Ok(0)
        },
        "removeNode" => |_, _, cf, n| {
            let o = me(cf, n, 1)?;
            let el = atom_arg(cf, 1)?.ok_or_else(npe)?;
            {
                let nodes = &mut o.atom.borrow_mut().nodes;
                if let Some(i) = nodes.iter().position(|x| Rc::ptr_eq(x, &el)) {
                    nodes.remove(i);
                }
            }
            el.atom.borrow_mut().parent_node = Default::default();
            Ok(0)
        },
        // the original's own list; a copy here (no script changes it)
        "getNodes" => |_, _, cf, n| {
            let o = me(cf, n, 0)?;
            let nodes = o.atom.borrow().nodes.clone();
            let nodes = nodes.into_iter().map(|n| Object::Userdata(n)).collect();
            ret(
                cf,
                Object::Userdata(Rc::new(ArrayListObject(std::cell::RefCell::new(nodes)))),
            )
        },
        "setColor" => |_, _, cf, n| {
            let o = me(cf, n, 4)?;
            let mut color = [0.0f32; 4];
            for (i, c) in color.iter_mut().enumerate() {
                *c = double_arg(cf, i as i32 + 1)? as f32;
            }
            o.atom.borrow_mut().color = color;
            Ok(0)
        },
        "getColor" => |_, _, cf, n| {
            let o = me(cf, n, 0)?;
            let color = o.atom.borrow().color;
            let data = KahluaTableImpl::new_ref();
            for (key, c) in ["r", "g", "b", "a"].into_iter().zip(color) {
                KahluaTableImpl::rawset(&data, Object::str(key), num(f64::from(c)));
            }
            ret(cf, Object::Table(data))
        },
        "getTable" => |_, _, cf, n| {
            let o = me(cf, n, 0)?;
            ret(cf, table_of(&o))
        },
        "getUIName" => |_, _, cf, n| {
            let o = me(cf, n, 0)?;
            ret(cf, o.get_ui_name())
        },
        "setUIName" => |_, _, cf, n| {
            let o = me(cf, n, 1)?;
            o.atom.borrow_mut().uiname = string_arg(cf, 1)?.map(|s| lstr(&s));
            Ok(0)
        },
        "getLuaLocalPosition" => {
            |_, _, cf, n| ret_position(cf, n, AtomUiObject::get_local_position)
        }
        "getLuaAbsolutePosition" => {
            |_, _, cf, n| ret_position(cf, n, AtomUiObject::get_absolute_position)
        }
        "getLuaParentPosition" => {
            |_, _, cf, n| ret_position(cf, n, AtomUiObject::get_parent_position)
        }
        "setStencilRect" => |s, _, cf, n| {
            set_stencil_rect(s, &*me(cf, n, 0)?);
            Ok(0)
        },
        "clearStencilRect" => |s, _, cf, n| {
            me(cf, n, 0)?;
            clear_stencil_rect(s);
            Ok(0)
        },
        "repaintStencilRect" => |s, _, cf, n| {
            repaint_stencil_rect(s, &*me(cf, n, 0)?);
            Ok(0)
        },
        _ => return None,
    })
}

/// Changes a text's own fields, then its layout
fn set_text(o: &AtomUiObject, f: impl FnOnce(&mut crate::zombie::ui::atom_ui::AtomText)) -> Ret {
    if let AtomKind::Text(t) = &mut *o.kind.borrow_mut() {
        f(t);
    }
    update_internal_values(o)?;
    Ok(0)
}

fn text_size(cf: &FrameRef, n: i32, wide: bool) -> Ret {
    let o = me(cf, n, 0)?;
    let v = match &*o.kind.borrow() {
        AtomKind::Text(t) if wide => t.layout.text_width,
        AtomKind::Text(t) => t.layout.real_text_height,
        _ => 0,
    };
    ret(cf, num(f64::from(v)))
}

fn text_method(name: &str) -> Option<Imp> {
    Some(match name {
        "setFont" => |s, _, cf, n| {
            let o = me(cf, n, 1)?;
            let font = super::exposed_game::font_arg(cf, 1)?;
            let font = with_tm(s, |tm| tm.get_font_from_enum(font))?;
            set_text(&o, |t| t.font_to_use = font)
        },
        "setText" => |_, _, cf, n| {
            let o = me(cf, n, 1)?;
            let text = match cf.get(1) {
                Object::Nil => None,
                Object::String(s) => Some(s),
                v => return Err(type_error("String", &v)),
            };
            set_text(&o, |t| t.text = text)
        },
        "setAutoWidth" => |_, _, cf, n| {
            let o = me(cf, n, 1)?;
            let width = double_arg(cf, 1)? as i32;
            set_text(&o, |t| t.auto_width = width)
        },
        "getTextHeight" => |_, _, cf, n| text_size(cf, n, false),
        "getTextWidth" => |_, _, cf, n| text_size(cf, n, true),
        _ => return None,
    })
}

/// Runs `f` on a picture's own fields
fn with_texture(
    cf: &FrameRef,
    n: i32,
    params: i32,
    f: impl FnOnce(&mut AtomTexture),
) -> Result<Atom, Fail> {
    let o = me(cf, n, params)?;
    if let AtomKind::Texture(t) = &mut *o.kind.borrow_mut() {
        f(t);
    }
    Ok(o)
}

fn texture_method(name: &str) -> Option<Imp> {
    Some(match name {
        "animPlay" => |s, _, cf, n| {
            let now = s.platform.current_time_millis.get();
            with_texture(cf, n, 0, |t| {
                if t.is_anim {
                    t.before_time = now;
                    t.is_anim_play = true;
                }
            })
            .map(|_| 0)
        },
        "animStop" => |_, _, cf, n| {
            with_texture(cf, n, 0, |t| {
                if t.is_anim {
                    t.is_anim_play = false;
                    t.frame_index = 0;
                    t.frame_timer = 0;
                }
            })
            .map(|_| 0)
        },
        "animPause" => |_, _, cf, n| {
            with_texture(cf, n, 0, |t| {
                if t.is_anim {
                    t.is_anim_play = false;
                }
            })
            .map(|_| 0)
        },
        "setTexture" => |_, _, cf, n| {
            let tex = match cf.get(1) {
                Object::Nil => None,
                o => Some(as_texture(&o).ok_or_else(|| type_error("Texture", &o))?),
            };
            update_internal_values(&*with_texture(cf, n, 1, |t| t.tex = tex)?)?;
            Ok(0)
        },
        // setSlice9(left, right, top, down)
        "setSlice9" => |_, _, cf, n| {
            want_args(n, true, 4)?;
            let v = [1, 2, 3, 4].map(|i| double_arg(cf, i));
            let [left, right, top, down] = v;
            let (left, right, top, down) = (left?, right?, top?, down?);
            update_internal_values(&*with_texture(cf, n, 4, |t| {
                (t.slice_left, t.slice_right) = (left, right);
                (t.slice_top, t.slice_down) = (top, down);
            })?)?;
            Ok(0)
        },
        "setAnimValues" => |_, _, cf, n| {
            want_args(n, true, 4)?;
            let v = [1, 2, 3, 4].map(|i| double_arg(cf, i));
            let [delay, frames, rows, columns] = v;
            let (delay, frames, rows, columns) = (delay?, frames?, rows?, columns?);
            update_internal_values(&*with_texture(cf, n, 4, |t| {
                t.anim_delay = delay;
                t.anim_frame_num = frames as i32;
                t.anim_frame_rows = rows as i32;
                t.anim_frame_columns = columns as i32;
            })?)?;
            Ok(0)
        },
        _ => return None,
    })
}
