//! Live single-player UI frame boundary for the original Kahlua ISUI scripts.
//! Java UIElement owns geometry and hierarchy; Lua owns widget behaviour.
//! The client consumes ordered pixel-space draw commands (no inventory layout here).
use std::{rc::Rc, time::Instant};

use super::exposed_client::TextManagerObject;
use super::exposed_game::{font_arg, TextureObject};
use super::exposed_methods::{npe, ret_bool, ret_int, singleton, this, type_error, want_args};
use super::exposed_ui::on_resize;
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use super::lua_manager::LuaManager;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::{
    coroutine::FrameRef,
    kahlua_thread::KahluaThread,
    object::{Object, Throwable, Userdata},
};
use crate::zombie::ui::{
    text_manager::FontRef,
    ui_element::{self as ue, ui_element, UIElementObject},
};

pub(super) mod services;
mod tooltip;
pub use tooltip::{do_item_tooltip, do_item_tooltip_with_read_pages, install_tooltip};

/// x, y, width, height, in screen pixels.
pub type Rect = [f32; 4];

#[derive(Clone, Debug)]
pub struct TextureSource {
    /// Absolute/relative PNG filename, or @pack@/<pack>/<page>.
    pub path: String,
    /// The source rectangle within that image, None for a standalone PNG.
    pub region: Option<Rect>,
}

#[derive(Clone)]
pub enum DrawCommand {
    Rect {
        rect: Rect,
        color: [f32; 4],
        clip: Rect,
    },
    Texture {
        rect: Rect,
        color: [f32; 4],
        clip: Rect,
        source: TextureSource,
    },
    Text {
        position: [f32; 2],
        text: Vec<u16>,
        font: FontRef,
        color: [f32; 4],
        scale: f32,
        clip: Rect,
    },
}

#[derive(Default)]
pub struct RuntimeState {
    pub viewport: Option<[u32; 2]>,
    pub pointer: [f64; 2],
    pub buttons: [bool; 3],
    commands: Vec<DrawCommand>,
    clips: Vec<Rect>,
    suspended: bool,
    rendering: bool,
    last_render: Option<Instant>,
    render_interval_ms: f64,
    last_update: Option<Instant>,
    update_interval_ms: f64,
    player_inventory: [Option<Rc<dyn Userdata>>; 2],
    player_inventory_tooltip: [Option<Rc<dyn Userdata>>; 2],
    unsupported_tooltip_reports: std::collections::HashSet<String>,
    dummy_sound_manager: Option<Object>,
}

fn intersection(a: Rect, b: Rect) -> Rect {
    let x = a[0].max(b[0]);
    let y = a[1].max(b[1]);
    [
        x,
        y,
        ((a[0] + a[2]).min(b[0] + b[2]) - x).max(0.0),
        ((a[1] + a[3]).min(b[1] + b[3]) - y).max(0.0),
    ]
}

impl RuntimeState {
    fn viewport_rect(&self) -> Rect {
        let [w, h] = self.viewport.unwrap_or([0, 0]);
        [0.0, 0.0, w as f32, h as f32]
    }
    fn clip(&self) -> Rect {
        if self.suspended {
            self.viewport_rect()
        } else {
            self.clips
                .last()
                .copied()
                .unwrap_or_else(|| self.viewport_rect())
        }
    }
    fn begin(&mut self) {
        self.commands.clear();
        self.clips.clear();
        self.suspended = false;
        self.rendering = true;
    }
    fn end(&mut self) {
        self.rendering = false;
        self.clips.clear();
        self.suspended = false;
    }
}

pub fn set_viewport(manager: &LuaManager, width: u32, height: u32) {
    manager.statics.state.ui_runtime.borrow_mut().viewport = Some([width, height]);
}

fn fail(msg: impl Into<String>) -> Fail {
    Fail::Lua(Throwable::runtime(msg))
}
fn active(s: &Rc<JavaStatics>) -> Result<(), Fail> {
    if s.state.ui_runtime.borrow().viewport.is_none() {
        return Err(fail("not ported: UI input/render without live viewport"));
    }
    Ok(())
}

// Invoker's former unimplemented path is observable in boot probes. Check
// before argument validation, with the exact original class and method name.
macro_rules! live_methods {
    ($name:expr, $class:literal; $($($method:literal)|+ => $body:expr,)* ) => {
        match $name {
            $($($method => |s, t, cf, n| {
                if s.state.ui_runtime.borrow().viewport.is_none() {
                    return Err(fail(concat!("not ported: ", $class, ".", $method)));
                }
                let imp: Imp = $body;
                imp(s, t, cf, n)
            },)+)*
            _ => return None,
        }
    };
}
fn receiver(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    this::<UIElementObject>(cf)
}
fn optional_element(cf: &FrameRef, i: i32) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if ui_element(&u).is_some() => Ok(Some(u)),
        o => Err(type_error("UIElementInterface", &o)),
    }
}
fn number(cf: &FrameRef, i: i32) -> Result<f64, Fail> {
    match cf.get(i) {
        Object::Number(n) if n.is_finite() => Ok(n),
        x => Err(type_error("finite number", &x)),
    }
}
fn rect_arg(cf: &FrameRef, i: i32) -> Result<[f64; 4], Fail> {
    Ok([
        number(cf, i)?,
        number(cf, i + 1)?,
        number(cf, i + 2)?,
        number(cf, i + 3)?,
    ])
}
fn color_arg(cf: &FrameRef, i: i32) -> Result<[f32; 4], Fail> {
    Ok(rect_arg(cf, i)?.map(|x| x.clamp(0.0, 1.0) as f32))
}
fn position(u: &Rc<dyn Userdata>, scroll: bool) -> Result<[f64; 2], Fail> {
    let e = ui_element(u).ok_or_else(npe)?;
    let (xs, ys) = if scroll {
        let e = e.0.borrow();
        (e.x_scroll, e.y_scroll)
    } else {
        (0.0, 0.0)
    };
    Ok([ue::get_absolute_x(e) + xs, ue::get_absolute_y(e) + ys])
}
fn screen_rect(u: &Rc<dyn Userdata>, mut rect: [f64; 4], scroll: bool) -> Result<Rect, Fail> {
    let [x, y] = position(u, scroll)?;
    rect[0] += x;
    rect[1] += y;
    Ok(rect.map(|v| (v as i32) as f32))
}

/// A texture's source with three [x, y] pairs, as `texture_info` reads them.
type TextureInfo = (TextureSource, [f64; 2], [f64; 2], [f64; 2]);

fn texture_info(s: &Rc<JavaStatics>, obj: &Object) -> Result<Option<TextureInfo>, Fail> {
    if obj.is_nil() {
        return Ok(None);
    }
    let Object::Userdata(u) = obj else {
        return Err(type_error("Texture", obj));
    };
    let t = u
        .as_any()
        .downcast_ref::<TextureObject>()
        .ok_or_else(|| type_error("Texture", obj))?;
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let mut textures = client.textures.borrow_mut();
    let root = textures.root().to_path_buf();
    let mut t = t.0.borrow_mut();
    let size = [
        t.get_width(&root, &mut textures.png_size) as f64,
        t.get_height(&root, &mut textures.png_size) as f64,
    ];
    let orig = [
        t.get_width_orig(&root, &mut textures.png_size) as f64,
        t.get_height_orig(&root, &mut textures.png_size) as f64,
    ];
    if size.iter().any(|&v| v <= 0.0) {
        return Err(fail(format!("invalid UI texture dimensions: {}", t.name)));
    }
    let source = TextureSource {
        path: t.data_path.clone(),
        region: (t.split_x >= 0).then_some([
            t.split_x as f32,
            t.split_y as f32,
            t.split_w as f32,
            t.split_h as f32,
        ]),
    };
    Ok(Some((
        source,
        size,
        orig,
        [t.offset_x as f64, t.offset_y as f64],
    )))
}

/// UIElement.DrawTextureScaledColor / DrawTextureScaled: nil texture is a solid quad.
/// Also available to live item-icon bindings with a genuine Texture object.
pub fn draw_texture(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    texture: Object,
    rect: [f64; 4],
    color: [f32; 4],
) -> Ret {
    active(s)?;
    let u = receiver(cf)?;
    if !ui_element(&u).ok_or_else(npe)?.0.borrow().visible {
        return Ok(0);
    }
    let info = texture_info(s, &texture)?;
    let rect = screen_rect(&u, rect, true)?;
    if rect[2] <= 0.0 || rect[3] <= 0.0 {
        return Ok(0);
    }
    let mut state = s.state.ui_runtime.borrow_mut();
    if !state.rendering {
        return Err(fail("UI draw outside render frame"));
    }
    let clip = state.clip();
    let command = match info {
        None => DrawCommand::Rect { rect, color, clip },
        Some((source, _, _, _)) => DrawCommand::Texture {
            rect,
            color,
            clip,
            source,
        },
    };
    state.commands.push(command);
    Ok(0)
}

fn native_texture(s: &Rc<JavaStatics>, cf: &FrameRef, color: [f32; 4]) -> Ret {
    let tex = cf.get(1);
    let Some((_, size, _, offset)) = texture_info(s, &tex)? else {
        return Ok(0);
    };
    draw_texture(
        s,
        cf,
        tex,
        [
            number(cf, 2)? + offset[0],
            number(cf, 3)? + offset[1],
            size[0],
            size[1],
        ],
        color,
    )
}

fn aspect_texture(s: &Rc<JavaStatics>, cf: &FrameRef, mode: u8) -> Ret {
    aspect_texture_rect(s, cf, cf.get(1), rect_arg(cf, 2)?, color_arg(cf, 6)?, mode)
}

fn aspect_texture_rect(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    tex: Object,
    rect: [f64; 4],
    color: [f32; 4],
    mode: u8,
) -> Ret {
    let Some((_, size, orig, _)) = texture_info(s, &tex)? else {
        return Ok(0);
    };
    let [x, y, w, h] = rect;
    let base = if mode == 2 { size } else { orig };
    if base[0] <= 0.0 || base[1] <= 0.0 || w <= 0.0 || h <= 0.0 {
        return Ok(0);
    }
    let ratio = if mode == 3 {
        (w / base[0]).max(h / base[1])
    } else {
        (w / base[0]).min(h / base[1])
    };
    let (sw, sh) = (size[0] * ratio, size[1] * ratio);
    draw_texture(
        s,
        cf,
        tex,
        [x + (w - sw) / 2.0, y + (h - sh) / 2.0, sw, sh],
        color,
    )
}

fn draw_text(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, alignment: f64) -> Ret {
    active(s)?;
    // The original Lua wrappers always supply UIFont; zoom is the only extra argument.
    if n != 9 && n != 10 {
        return Err(fail("unsupported DrawText overload"));
    }
    let font_id = font_arg(cf, 1)?;
    let text = match cf.get(2) {
        Object::Nil => return Ok(0),
        Object::String(t) => t.to_vec(),
        o => return Err(type_error("String", &o)),
    };
    let obj = singleton(s, class_named("zombie.ui.TextManager"));
    let Object::Userdata(u) = obj else {
        return Err(npe());
    };
    let manager = u
        .as_any()
        .downcast_ref::<TextManagerObject>()
        .ok_or_else(npe)?;
    let font = manager
        .0
        .borrow()
        .get_font_from_enum(font_id)
        .ok_or_else(|| fail("UI font not initialized"))?;
    let scale = if n == 10 { number(cf, 5)? as f32 } else { 1.0 };
    let color = color_arg(cf, if n == 10 { 6 } else { 5 })?;
    let [x, y] = position(&receiver(cf)?, true)?;
    let width = font.borrow().get_width(&text) as f64 * scale as f64;
    let position = [
        (x + number(cf, 3)? - alignment * width) as f32,
        (y + number(cf, 4)?) as f32,
    ];
    let mut state = s.state.ui_runtime.borrow_mut();
    if !state.rendering {
        return Err(fail("UI text outside render frame"));
    }
    let clip = state.clip();
    state.commands.push(DrawCommand::Text {
        position,
        text,
        font,
        color,
        scale,
        clip,
    });
    Ok(0)
}

fn point_in(u: &Rc<dyn Userdata>, x: f64, y: f64) -> bool {
    let Some(e) = ui_element(u) else {
        return false;
    };
    let (visible, w, h, max) = {
        let e = e.0.borrow();
        (
            e.visible,
            e.width as f64,
            e.height as f64,
            e.max_draw_height,
        )
    };
    if !visible {
        return false;
    }
    let h = if max >= 0 { h.min(max as f64) } else { h };
    let x = x - ue::get_absolute_x(e);
    let y = y - ue::get_absolute_y(e);
    x >= 0.0 && x < w && y >= 0.0 && y < h
}

fn point_over(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>, x: f64, y: f64) -> bool {
    if !point_in(u, x, y) {
        return false;
    }
    let Some(e) = ui_element(u) else {
        return false;
    };
    let parent = e.0.borrow().parent();
    let siblings = match parent.as_ref().and_then(ui_element) {
        Some(p) => p.0.borrow().controls.clone(),
        None => s.state.ui_manager.borrow().ui.clone(),
    };
    for other in siblings.iter().rev() {
        if ue::same(other, u) {
            break;
        }
        if point_in(other, x, y)
            && (parent.is_none()
                || ui_element(other).is_some_and(|e| e.0.borrow().consume_mouse_events))
        {
            return false;
        }
    }
    parent.as_ref().is_none_or(|p| point_over(s, p, x, y))
}

/// Exposed UIElement methods not handled by the field-only port.
pub(super) fn instance_method(name: &str) -> Option<Imp> {
    Some(live_methods!(name, "zombie.ui.UIElement";
        "DrawTextureScaledColor" | "DrawTextureScaledCol" => |s, _, cf, n| {
            want_args(n, true, 9)?;
            draw_texture(s, cf, cf.get(1), rect_arg(cf, 2)?, color_arg(cf, 6)?)
        },
        "DrawTextureScaled" => |s, _, cf, n| {
            want_args(n, true, 6)?;
            draw_texture(
                s,
                cf,
                cf.get(1),
                rect_arg(cf, 2)?,
                [1.0, 1.0, 1.0, number(cf, 6)? as f32],
            )
        },
        "DrawTexture" => |s, _, cf, n| {
            want_args(n, true, 4)?;
            native_texture(s, cf, [1.0, 1.0, 1.0, number(cf, 4)? as f32])
        },
        "DrawTextureColor" => |s, _, cf, n| {
            want_args(n, true, 7)?;
            native_texture(s, cf, color_arg(cf, 4)?)
        },
        "DrawTextureScaledAspect" => |s, _, cf, n| {
            want_args(n, true, 9)?;
            aspect_texture(s, cf, 1)
        },
        "DrawTextureScaledAspect2" => |s, _, cf, n| {
            want_args(n, true, 9)?;
            aspect_texture(s, cf, 2)
        },
        "DrawTextureScaledAspect3" => |s, _, cf, n| {
            want_args(n, true, 9)?;
            aspect_texture(s, cf, 3)
        },
        "DrawTextureScaledUniform" => |s, _, cf, n| {
            want_args(n, true, 8)?;
            let tex = cf.get(1);
            let Some((_, size, _, offset)) = texture_info(s, &tex)? else {
                return Ok(0);
            };
            let scale = number(cf, 4)?;
            draw_texture(
                s,
                cf,
                tex,
                [
                    number(cf, 2)? + offset[0] * scale,
                    number(cf, 3)? + offset[1] * scale,
                    size[0] * scale,
                    size[1] * scale,
                ],
                color_arg(cf, 5)?,
            )
        },
        // UIElement.DrawItemIcon: ordinary uncoloured items without fluid or
        // colour masks. InventorySnapshot currently represents only this slice.
        "DrawItemIcon" => |s, _, cf, n| {
            want_args(n, true, 6)?;
            active(s)?;
            let item = cf.get(1);
            if item.is_nil() {
                return Ok(0);
            }
            let icon = super::inventory_ui::item_icon(&item)
                .ok_or_else(|| fail("not ported: item icon unavailable for this item"))?;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let texture = client
                .textures
                .borrow_mut()
                .get_shared_texture(&client.fs, Some(&icon))
                .ok_or_else(|| fail(format!("missing original item icon {icon}")))?;
            aspect_texture_rect(
                s,
                cf,
                Object::Userdata(Rc::new(TextureObject(texture))),
                [
                    number(cf, 2)?,
                    number(cf, 3)?,
                    number(cf, 5)?,
                    number(cf, 6)?,
                ],
                [1.0, 1.0, 1.0, number(cf, 4)? as f32],
                1,
            )
        },
        "DrawText" | "DrawTextUntrimmed" => |s, _, cf, n| draw_text(s, cf, n, 0.0),
        "DrawTextCentre" => |s, _, cf, n| draw_text(s, cf, n, 0.5),
        "DrawTextRight" => |s, _, cf, n| draw_text(s, cf, n, 1.0),
        "setStencilRect" => |s, _, cf, n| {
            want_args(n, true, 4)?;
            active(s)?;
            let r = screen_rect(&receiver(cf)?, rect_arg(cf, 1)?, false)?;
            let mut state = s.state.ui_runtime.borrow_mut();
            let prior = state
                .clips
                .last()
                .copied()
                .unwrap_or_else(|| state.viewport_rect());
            state.clips.push(intersection(prior, r));
            state.suspended = false;
            Ok(0)
        },
        "clearStencilRect" => |s, _, _, n| {
            want_args(n, true, 0)?;
            active(s)?;
            let mut state = s.state.ui_runtime.borrow_mut();
            state.clips.pop();
            state.suspended = false;
            Ok(0)
        },
        "suspendStencil" => |s, _, _, n| {
            want_args(n, true, 0)?;
            active(s)?;
            s.state.ui_runtime.borrow_mut().suspended = true;
            Ok(0)
        },
        "resumeStencil" => |s, _, _, n| {
            want_args(n, true, 0)?;
            active(s)?;
            s.state.ui_runtime.borrow_mut().suspended = false;
            Ok(0)
        },
        // Repainting the current rectangular mask does not affect its visible intersection.
        "repaintStencilRect" => |s, _, cf, n| {
            want_args(n, true, 4)?;
            active(s)?;
            let _ = rect_arg(cf, 1)?;
            Ok(0)
        },
        "isPointOver" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            active(s)?;
            ret_bool(
                cf,
                point_over(s, &receiver(cf)?, number(cf, 1)?, number(cf, 2)?),
            )
        },
        "isMouseOver" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            active(s)?;
            let [x, y] = s.state.ui_runtime.borrow().pointer;
            ret_bool(cf, point_over(s, &receiver(cf)?, x, y))
        },
    ))
}

/// zombie.input.Mouse.getX, getY: the pointer on the zoomed picture of the world
fn pointer_on_picture(s: &JavaStatics, axis: usize) -> i32 {
    let at = s.state.ui_runtime.borrow().pointer[axis] as i32;
    (at as f32 * s.state.offscreen_buffer.borrow().zoom()) as i32
}

pub(super) fn global_method(name: &str) -> Option<Imp> {
    Some(live_methods!(name, "zombie.Lua.LuaManager$GlobalObject";
        // LuaManager.GlobalObject.getTimestamp{,Ms} use System.currentTimeMillis,
        // independent of the simulation/timed-action clock. Context-menu
        // transitions must continue even if the world clock is stopped.
        "getTimestampMs" => |_, _, cf, n| {
            super::exposed_client::static_args(n, 0)?;
            super::exposed_methods::ret(cf, Object::Number(wall_clock_ms() as f64))
        },
        "getTimestamp" => |_, _, cf, n| {
            super::exposed_client::static_args(n, 0)?;
            super::exposed_methods::ret(cf, Object::Number((wall_clock_ms() / 1000) as f64))
        },
        "timSort" => services::tim_sort,
        "getSoundManager" => services::get_sound_manager,
        "getMouseXScaled" => |s, _, cf, _| {
            active(s)?;
            ret_int(cf, pointer_on_picture(s, 0))
        },
        "getMouseYScaled" => |s, _, cf, _| {
            active(s)?;
            ret_int(cf, pointer_on_picture(s, 1))
        },
        "getMouseX" => |s, _, cf, _| {
            active(s)?;
            ret_int(cf, s.state.ui_runtime.borrow().pointer[0] as i32)
        },
        "getMouseY" => |s, _, cf, _| {
            active(s)?;
            ret_int(cf, s.state.ui_runtime.borrow().pointer[1] as i32)
        },
        "isMouseButtonDown" => |s, _, cf, _| {
            active(s)?;
            let n = number(cf, 0)? as usize;
            ret_bool(
                cf,
                s.state
                    .ui_runtime
                    .borrow()
                    .buttons
                    .get(n)
                    .copied()
                    .unwrap_or(false),
            )
        },
    ))
}

pub(super) fn wall_clock_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_millis().min(i64::MAX as u128) as i64,
        Err(before) => -(before.duration().as_millis().min(i64::MAX as u128) as i64),
    }
}

/// Read-only UIManager access used by the original inventory drag and blink code.
pub(super) fn static_method(name: &str) -> Option<Imp> {
    use super::exposed_methods::{ret, ArrayListObject};
    use std::cell::RefCell;
    Some(live_methods!(name, "zombie.ui.UIManager";
        "setShowPausedMessage" => |s, _, cf, n| {
            super::exposed_client::static_args(n, 1)?;
            let Object::Boolean(value)=cf.get(0) else {return Err(fail("expected boolean"));};
            s.state.ui_manager.borrow_mut().show_paused_message=value;
            Ok(0)
        },
        "isShowPausedMessage" => |s, _, cf, n| {
            super::exposed_client::static_args(n, 0)?;
            ret_bool(cf,s.state.ui_manager.borrow().show_paused_message)
        },
        "getUI" => |s, _, cf, n| {
            super::exposed_client::static_args(n, 0)?;
            // The inventory scripts only enumerate this list. Mutating the
            // returned snapshot is not a supported live manager operation.
            let values = s.state.ui_manager.borrow().ui.iter().cloned().map(Object::Userdata).collect();
            ret(cf, Object::Userdata(Rc::new(ArrayListObject(RefCell::new(values)))))
        },
        "getMillisSinceLastRender" => |s, _, cf, n| {
            super::exposed_client::static_args(n, 0)?;
            ret(cf, Object::Number(s.state.ui_runtime.borrow().render_interval_ms))
        },
        "getSecondsSinceLastRender" => |s, _, cf, n| {
            super::exposed_client::static_args(n, 0)?;
            ret(cf, Object::Number(s.state.ui_runtime.borrow().render_interval_ms / 1000.0))
        },
        "getMillisSinceLastUpdate" => |s, _, cf, n| {
            super::exposed_client::static_args(n, 0)?;
            ret(cf, Object::Number(s.state.ui_runtime.borrow().update_interval_ms))
        },
        "getSecondsSinceLastUpdate" => |s, _, cf, n| {
            super::exposed_client::static_args(n, 0)?;
            ret(cf, Object::Number(s.state.ui_runtime.borrow().update_interval_ms / 1000.0))
        },
        "setPlayerInventory" => |s, _, cf, n| {
            super::exposed_client::static_args(n, 3)?;
            let elements = [optional_element(cf, 1)?, optional_element(cf, 2)?];
            if number(cf, 0)? as i32 == 0 {
                s.state.ui_runtime.borrow_mut().player_inventory = elements;
            }
            Ok(0)
        },
        "setPlayerInventoryTooltip" => |s, _, cf, n| {
            super::exposed_client::static_args(n, 3)?;
            let elements = [optional_element(cf, 1)?, optional_element(cf, 2)?];
            if number(cf, 0)? as i32 == 0 {
                s.state.ui_runtime.borrow_mut().player_inventory_tooltip = elements;
            }
            Ok(0)
        },
        "isMouseOverInventory" => |s, _, cf, n| {
            super::exposed_client::static_args(n, 0)?;
            let pointer = s.state.ui_runtime.borrow().pointer;
            ret_bool(cf, is_mouse_over_inventory(s, pointer))
        },
    ))
}

/// UIManager.isMouseOverInventory: shared by Lua and the desktop aim key.
pub fn is_mouse_over_inventory(s: &Rc<JavaStatics>, pointer: [f64; 2]) -> bool {
    let (tooltips, inventory) = {
        let state = s.state.ui_runtime.borrow();
        (
            state.player_inventory_tooltip.clone(),
            state.player_inventory.clone(),
        )
    };
    let over = |u: &Rc<dyn Userdata>| point_over(s, u, pointer[0], pointer[1]);
    let over_open = |u: &Rc<dyn Userdata>| {
        ui_element(u).is_some_and(|e| e.0.borrow().max_draw_height == -1) && over(u)
    };
    tooltips.iter().flatten().any(over)
        || (inventory.iter().all(Option::is_some) && inventory.iter().flatten().any(over_open))
}

fn callback(
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    name: &str,
    args: &[Object],
) -> Result<Option<Object>, String> {
    let Some(table) = ui_element(u).and_then(|e| e.0.borrow().table.clone()) else {
        return Ok(None);
    };
    // UIManager.tableget uses the Kahlua table's rawget (which follows the
    // Kahlua metatable chain), not the generic VM __index dispatch.
    let f = KahluaTableImpl::rawget(&table, &Object::str(name))
        .map_err(|e| format!("{name}: {e:?}"))?;
    if f.is_nil() {
        return Ok(None);
    }
    let kind = KahluaTableImpl::rawget(&table, &Object::str("Type"))
        .ok()
        .filter(|v| !v.is_nil())
        .map(|v| v.java_to_string())
        .unwrap_or_else(|| "UIElement".into());
    let mut argv = vec![Object::Table(table)];
    argv.extend_from_slice(args);
    let result = thread
        .pcall_args(&f, &argv)
        .map_err(|e| format!("{name}: {e:?}"))?;
    if !matches!(result.first(), Some(Object::Boolean(true))) {
        return Err(format!(
            "UI {kind}.{name}: {}",
            result
                .iter()
                .skip(1)
                .map(Object::java_to_string)
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    Ok(Some(result.get(1).cloned().unwrap_or(Object::Nil)))
}

fn flush_pending(manager: &LuaManager) -> Vec<Rc<dyn Userdata>> {
    let mut m = manager.statics.state.ui_manager.borrow_mut();
    for e in std::mem::take(&mut m.to_remove) {
        ue::list_remove(&mut m.ui, &e);
    }
    for e in std::mem::take(&mut m.to_add) {
        ue::list_remove(&mut m.ui, &e);
        m.ui.push(e);
    }
    m.ui.clone()
}

fn flush(manager: &LuaManager) -> Vec<Rc<dyn Userdata>> {
    flush_pending(manager);
    let mut m = manager.statics.state.ui_manager.borrow_mut();
    // UIManager.update: always-on-top and requested-to-top roots are
    // collected in their existing UI-list order, NOT in bringToTop call
    // order. This keeps an original context menu ahead of its submenus.
    let world: Vec<_> =
        m.ui.iter()
            .rev()
            .filter(|e| ui_element(e).is_some_and(|e| e.0.borrow().follow_game_world))
            .cloned()
            .collect();
    let requests = std::mem::take(&mut m.to_top);
    let mut top = Vec::new();
    m.ui.retain(|u| {
        let move_top = ui_element(u).is_some_and(|e| e.0.borrow().always_on_top)
            || requests.iter().any(|e| ue::same(e, u));
        if move_top {
            top.push(u.clone());
        }
        !move_top
    });
    m.ui.extend(top);
    for i in 0..m.ui.len() {
        if ui_element(&m.ui[i]).is_some_and(|e| e.0.borrow().always_back) {
            let u = m.ui.remove(i);
            m.ui.insert(0, u);
        }
    }
    for u in world {
        if ue::list_remove(&mut m.ui, &u) {
            m.ui.insert(0, u);
        }
    }
    m.ui.clone()
}

fn update_node(
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    depth: usize,
    do_tick: bool,
) -> Result<(), String> {
    if depth > 128 {
        return Err("UI hierarchy cycle or depth limit".into());
    }
    let Some(e) = ui_element(u) else {
        return Ok(());
    };
    if !e.0.borrow().enabled {
        return Ok(());
    }
    {
        let mut e = e.0.borrow_mut();
        let top = std::mem::take(&mut e.to_top);
        for child in top {
            if ue::list_remove(&mut e.controls, &child) {
                e.controls.push(child);
            }
        }
    }
    if do_tick {
        callback(thread, u, "update", &[])?;
    }
    if e.0.borrow().resize_dirty {
        on_resize(thread, u).map_err(|e| format!("UI onResize: {e:?}"))?;
    }
    let children = e.0.borrow().controls.clone();
    for child in &children {
        update_node(thread, child, depth + 1, do_tick)?;
    }
    Ok(())
}

fn render_node(
    statics: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    depth: usize,
) -> Result<(), String> {
    if depth > 128 {
        return Err("UI hierarchy cycle or depth limit".into());
    }
    let Some(e) = ui_element(u) else {
        return Ok(());
    };
    {
        let e = e.0.borrow();
        if !e.enabled || !e.visible || e.render_this_player_only > 0 {
            return Ok(());
        }
    }
    let parent = e.0.borrow().parent();
    if let Some(parent) = parent.as_ref().and_then(ui_element) {
        let p = parent.0.borrow();
        let child = e.0.borrow();
        if p.max_draw_height >= 0 && p.max_draw_height as f64 <= child.y {
            return Ok(());
        }
        let (clip, h, ph) = (
            !p.render_clipped_children,
            child.height as f64,
            p.height as f64,
        );
        drop(p);
        drop(child);
        if clip {
            let y = ue::get_absolute_y(e);
            let py = ue::get_absolute_y(parent);
            if y + h <= py || y >= py + ph {
                return Ok(());
            }
        }
    }
    callback(thread, u, "prerender", &[])?;
    let children = e.0.borrow().controls.clone();
    for child in &children {
        render_node(statics, thread, child, depth + 1)?;
    }
    // The installed Lua tooltip calls DoTooltip in measure mode before any
    // background or border. Quarantine only an explicitly unsupported item
    // branch, not an arbitrary callback error or a failed Java binding.
    let before = statics.state.ui_runtime.borrow().commands.len();
    if let Err(error) = callback(thread, u, "render", &[]) {
        if error.starts_with("UI ISToolTipInv.render: ")
            && error.contains("unsupported item tooltip: ")
        {
            let mut state = statics.state.ui_runtime.borrow_mut();
            state.commands.truncate(before);
            let reason = error.lines().next().unwrap_or(&error).to_owned();
            if state.unsupported_tooltip_reports.insert(reason.clone()) {
                eprintln!("{reason}");
                statics.loader.borrow_mut().log.push(reason);
            }
        } else {
            return Err(error);
        }
    }
    Ok(())
}

/// Run one UI update/render tick. Java UIManager lists and Lua callback errors
/// remain explicit; no simulated inventory layout or silently skipped methods.
pub fn render(
    manager: &mut LuaManager,
    width: u32,
    height: u32,
) -> Result<Vec<DrawCommand>, String> {
    set_viewport(manager, width, height);
    // UIManager.update only calls Lua update on its 100 ms tick; Java
    // hierarchy/resize updates still run every frame. First interval is
    // capped at 1000 ms just as a zero-initialized Java timestamp is.
    let now = Instant::now();
    let do_tick = {
        let mut state = manager.statics.state.ui_runtime.borrow_mut();
        let elapsed = state
            .last_update
            .map_or(1000, |last| now.duration_since(last).as_millis());
        if elapsed >= 100 {
            state.last_update = Some(now);
            state.update_interval_ms = elapsed.min(1000) as f64;
            true
        } else {
            false
        }
    };
    let roots = flush(manager);
    for root in &roots {
        update_node(&mut manager.thread, root, 0, do_tick)?;
    }
    // UIManager.render flushes newly added/removed UI but does not apply
    // the update's bring-to-top partition a second time.
    let roots = flush_pending(manager);
    {
        let now = Instant::now();
        let mut state = manager.statics.state.ui_runtime.borrow_mut();
        state.render_interval_ms = state
            .last_render
            .map_or(1000, |last| now.duration_since(last).as_millis().min(1000))
            as f64;
        state.last_render = Some(now);
        state.begin();
    }
    let result = roots
        .iter()
        .try_for_each(|root| render_node(&manager.statics, &mut manager.thread, root, 0));
    let mut state = manager.statics.state.ui_runtime.borrow_mut();
    state.end();
    result?;
    Ok(std::mem::take(&mut state.commands))
}

#[derive(Clone, Copy, Debug)]
pub enum MouseEvent {
    Move { x: f64, y: f64 },
    Down { x: f64, y: f64, button: u8 },
    Up { x: f64, y: f64, button: u8 },
    Wheel { x: f64, y: f64, delta: f64 },
}

fn dispatch(
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    event: MouseEvent,
    delta: [f64; 2],
    outside: bool,
    depth: usize,
) -> Result<bool, String> {
    if depth > 128 {
        return Err("UI hierarchy cycle or depth limit".into());
    }
    let Some(e) = ui_element(u) else {
        return Ok(false);
    };
    let (x, y) = match event {
        MouseEvent::Move { x, y }
        | MouseEvent::Down { x, y, .. }
        | MouseEvent::Up { x, y, .. }
        | MouseEvent::Wheel { x, y, .. } => (x, y),
    };
    let (visible, capture, consume, children) = {
        let e = e.0.borrow();
        (
            e.visible && e.enabled,
            e.capture,
            e.consume_mouse_events,
            e.controls.clone(),
        )
    };
    if !visible {
        return Ok(false);
    }
    // A forced outside notification is not an opportunity for a captured
    // descendant to take the event back. UIManager/UIElement explicitly
    // distinguish outside dispatch from the consuming callback.
    let outside = outside || (!point_in(u, x, y) && !capture);
    let [px, py] = position(u, true).map_err(|e| format!("UI position: {e:?}"))?;
    let xy = [Object::Number(x - px), Object::Number(y - py)];
    let motion = [Object::Number(delta[0]), Object::Number(delta[1])];
    // UIElement.onMouse*Outside notifies this node before its descendants.
    // In particular, an outside click must not execute a submenu option.
    if outside {
        let (name, args): (&str, &[Object]) = match event {
            MouseEvent::Move { .. } => ("onMouseMoveOutside", &motion),
            MouseEvent::Down { button: 0, .. } => ("onMouseDownOutside", &xy),
            MouseEvent::Up { button: 0, .. } => ("onMouseUpOutside", &xy),
            MouseEvent::Down { button: 1, .. } => ("onRightMouseDownOutside", &xy),
            MouseEvent::Up { button: 1, .. } => ("onRightMouseUpOutside", &xy),
            MouseEvent::Wheel { .. } => return Ok(false),
            _ => return Err("unsupported UI mouse button".into()),
        };
        callback(thread, u, name, args)?;
        for child in children.iter().rev() {
            dispatch(thread, child, event, delta, true, depth + 1)?;
        }
        return Ok(false);
    }
    if matches!(event, MouseEvent::Move { .. }) {
        callback(thread, u, "onMouseMove", &motion)?;
        let mut consumed = false;
        for child in children.iter().rev() {
            let captured = ui_element(child).is_some_and(|c| c.0.borrow().capture);
            let over = point_in(child, x, y) || captured;
            if !over {
                dispatch(thread, child, event, delta, true, depth + 1)?;
            } else if !consumed || captured {
                consumed |= dispatch(thread, child, event, delta, false, depth + 1)?;
            }
        }
        return Ok(consumed || consume);
    }
    if let MouseEvent::Wheel { delta: wheel, .. } = event {
        // UIElement.onMouseWheel: first consuming child wins; otherwise
        // invoke this element's wheel callback. No wheel-outside event.
        for child in children.iter().rev() {
            if dispatch(thread, child, event, delta, false, depth + 1)? {
                return Ok(consume);
            }
        }
        let r = callback(thread, u, "onMouseWheel", &[Object::Number(wheel)])?;
        return Ok(matches!(r, Some(Object::Boolean(true))));
    }
    if matches!(event, MouseEvent::Down { button: 0, .. }) {
        callback(thread, u, "onFocus", &xy)?;
    }
    let mut consumed = false;
    for child in children.iter().rev() {
        let captured = ui_element(child).is_some_and(|c| c.0.borrow().capture);
        if !consumed && (point_in(child, x, y) || captured) {
            consumed |= dispatch(thread, child, event, delta, false, depth + 1)?;
        } else if let MouseEvent::Down { button, .. } = event {
            // Java onMouseDown/onRightMouseDown call only the direct child's
            // Lua outside callback, with the *parent's* local coordinates.
            callback(
                thread,
                child,
                if button == 0 {
                    "onMouseDownOutside"
                } else {
                    "onRightMouseDownOutside"
                },
                &xy,
            )?;
        } else {
            dispatch(thread, child, event, delta, true, depth + 1)?;
        }
    }
    let outside = consumed;
    let (name, args): (&str, &[Object]) = match event {
        MouseEvent::Move { .. } | MouseEvent::Wheel { .. } => unreachable!(),
        MouseEvent::Down { button: 0, .. } => (
            if outside {
                "onMouseDownOutside"
            } else {
                "onMouseDown"
            },
            &xy,
        ),
        MouseEvent::Up { button: 0, .. } => (
            if outside {
                "onMouseUpOutside"
            } else {
                "onMouseUp"
            },
            &xy,
        ),
        MouseEvent::Down { button: 1, .. } => (
            if outside {
                "onRightMouseDownOutside"
            } else {
                "onRightMouseDown"
            },
            &xy,
        ),
        MouseEvent::Up { button: 1, .. } => (
            if outside {
                "onRightMouseUpOutside"
            } else {
                "onRightMouseUp"
            },
            &xy,
        ),
        _ => return Err("unsupported UI mouse button".into()),
    };
    let result = callback(thread, u, name, args)?;
    // Java protectedCallBoolean returns null for a non-boolean result.
    // Left inside callbacks consult consumeMouseEvents; right inside and
    // child-consumed outside callbacks treat null as true.
    let handled = match result {
        Some(Object::Boolean(value)) => value,
        Some(_) => {
            outside
                || consume
                || matches!(
                    event,
                    MouseEvent::Down { button: 1, .. } | MouseEvent::Up { button: 1, .. }
                )
        }
        None => false,
    };
    Ok(consumed || (!outside && handled))
}

/// Dispatch desktop mouse coordinates to topmost visible original widgets.
/// Buttons 0/1 are left/right; true means the event was consumed by UI.
pub fn mouse(manager: &mut LuaManager, event: MouseEvent) -> Result<bool, String> {
    let (x, y) = match event {
        MouseEvent::Move { x, y }
        | MouseEvent::Down { x, y, .. }
        | MouseEvent::Up { x, y, .. }
        | MouseEvent::Wheel { x, y, .. } => (x, y),
    };
    if !x.is_finite() || !y.is_finite() {
        return Err("non-finite UI mouse position".into());
    }
    let delta = {
        let mut state = manager.statics.state.ui_runtime.borrow_mut();
        let d = [x - state.pointer[0], y - state.pointer[1]];
        state.pointer = [x, y];
        match event {
            MouseEvent::Down { button, .. } | MouseEvent::Up { button, .. } => {
                if button > 1 {
                    return Err("unsupported UI mouse button".into());
                }
                state.buttons[button as usize] = matches!(event, MouseEvent::Down { .. });
            }
            _ => {}
        }
        d
    };
    let roots = flush(manager);
    let mut consumed = false;
    for root in roots.iter().rev() {
        let captured = ui_element(root).is_some_and(|e| e.0.borrow().capture);
        let over = point_in(root, x, y) || captured;
        match event {
            MouseEvent::Move { .. } => {
                // UIManager.updateMouseMove sends outside only to roots the
                // pointer really left, not to every lower overlapping root.
                if !over {
                    dispatch(&mut manager.thread, root, event, delta, true, 0)?;
                } else if !consumed {
                    consumed |= dispatch(&mut manager.thread, root, event, delta, false, 0)?;
                }
            }
            MouseEvent::Wheel { .. } => {
                if (captured || point_over(&manager.statics, root, x, y))
                    && dispatch(&mut manager.thread, root, event, delta, false, 0)?
                {
                    return Ok(true);
                }
            }
            MouseEvent::Down { .. } | MouseEvent::Up { .. } => {
                // UIManager.updateMouseButtons stops immediately on a
                // consuming root. Continuing with outside notifications
                // used to close ancestor menus and affect underlying panes.
                if dispatch(&mut manager.thread, root, event, delta, !over, 0)? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(consumed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
    use crate::se::krka::kahlua::luaj::compiler::lua_compiler::{loadstring, CompileFiles};
    use std::path::{Path, PathBuf};

    #[test]
    fn rectangular_stencil_intersection() {
        let mut state = RuntimeState {
            viewport: Some([200, 100]),
            ..Default::default()
        };
        state.begin();
        let initial = state.clip();
        state
            .clips
            .push(intersection(initial, [10.0, 20.0, 50.0, 40.0]));
        let outer = state.clip();
        state
            .clips
            .push(intersection(outer, [30.0, 15.0, 100.0, 10.0]));
        assert_eq!(state.clip(), [30.0, 20.0, 30.0, 5.0]);
        state.suspended = true;
        assert_eq!(state.clip(), [0.0, 0.0, 200.0, 100.0]);
        state.suspended = false;
        state.clips.pop();
        assert_eq!(state.clip(), [10.0, 20.0, 50.0, 40.0]);
        state.end();
        assert_eq!(state.clip(), initial);
    }

    /// The real Kahlua bridge, with small Lua widgets instead of an inventory
    /// layout: tests callbacks, Java hierarchy, clipping, scroll, input and
    /// draw ordering. Uses the installed stdlib.lua; run with PZ_ROOT.
    #[test]
    fn lua_widget_frame_and_mouse() {
        let root = std::env::var_os("PZ_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        if !root.join("stdlib.lua").is_file() {
            assert!(
                std::env::var_os("PZ_ROOT").is_none(),
                "invalid PZ_ROOT: {}",
                root.display()
            );
            return;
        }
        let mut lua = LuaManager::init(&root).expect("initialize original Kahlua bridge");
        // Live bindings must not silently turn former boot errors into values.
        // Include an alias and a missing-argument call: the old Invoker reports
        // not-ported before validating the method's parameters.
        let inactive = r#"
local element = UIElement.new({})
local cases = {
    -- DrawTextureScaledColor is ported (exposed_ui, the menudraw oracle) and validates its arguments first; this
    -- one only the live runtime answers
    { function() element:DrawTextureScaled() end, 'zombie.ui.UIElement.DrawTextureScaled' },
    { function() getSoundManager() end, 'zombie.Lua.LuaManager$GlobalObject.getSoundManager' },
}
for _, case in ipairs(cases) do
    local ok, err = pcall(case[1])
    assert(not ok)
    assert(string.find(tostring(err), 'not ported: ' .. case[2], 1, true), tostring(err))
end
"#;
        let closure = loadstring(
            &inactive.encode_utf16().collect::<Vec<_>>(),
            Some("ui_inactive_fixture"),
            lua.env.clone(),
            &CompileFiles::default(),
        )
        .expect("compile inactive fixture");
        let result = lua
            .thread
            .pcall_args(&Object::Closure(closure), &[])
            .expect("inactive fixture");
        assert!(
            matches!(result.first(), Some(Object::Boolean(true))),
            "{result:?}"
        );
        set_viewport(&lua, 200, 100);
        let code = r#"
local sound = getSoundManager()
assert(math.abs(getTimestampMs()/1000 - getTimestamp()) < 2)
assert(sound == getSoundManager())
assert(sound:playUISound('UIActivateButton') == 0)
assert(sound:playUISound(nil) == 0)
assert(not sound:isPlayingUISound('UIActivateButton'))
local values = {{n=3,id=1},{n=1,id=2},{n=3,id=3},{n=1,id=4}}
timSort(values,function(a,b) return a.n < b.n end)
assert(values[1].id == 2 and values[2].id == 4 and values[3].id == 1 and values[4].id == 3)
local same = {1,1}
timSort(same,function() error('equal values must not call comparator') end)
local unchanged = {2,1}
timSort(unchanged,nil)
assert(unchanged[1] == 2 and unchanged[2] == 1)
parent = { updates = 0 }
child = {}
parent.javaObject = UIElement.new(parent)
child.javaObject = UIElement.new(child)
local p,c = parent.javaObject,child.javaObject
p:setX(10); p:setY(20); p:setWidth(80); p:setHeight(60)
c:setX(5); c:setY(6); c:setWidth(20); c:setHeight(20)
p:AddChild(c)
p:setScrollChildren(true); p:setXScroll(-2); p:setYScroll(-3)
function parent:update() self.updates=self.updates+1 end
function parent:prerender()
    self.javaObject:setStencilRect(1,2,50,40)
    self.javaObject:DrawTextureScaledColor(nil,0,0,80,60,0,0,0,1)
end
function child:render()
    self.javaObject:DrawTextureScaledColor(nil,1,2,3,4,1,0,0,1)
end
function parent:render()
    self.javaObject:clearStencilRect()
    self.javaObject:DrawTextureScaledColor(nil,0,0,2,2,0,1,0,1)
end
function child:onMouseDown(x,y)
    self.clickedX=x; self.clickedY=y; return true
end
function parent:onMouseDownOutside(x,y) self.outside=true end
UIManager.AddUI(p)
"#;
        let closure = loadstring(
            &code.encode_utf16().collect::<Vec<_>>(),
            Some("ui_widget_fixture"),
            lua.env.clone(),
            &CompileFiles::default(),
        )
        .expect("compile fixture");
        let result = lua
            .thread
            .pcall_args(&Object::Closure(closure), &[])
            .expect("run fixture");
        assert!(
            matches!(result.first(), Some(Object::Boolean(true))),
            "{result:?}"
        );
        let commands = render(&mut lua, 200, 100).expect("render fixture");
        assert_eq!(commands.len(), 3);
        let rects = commands
            .iter()
            .map(|cmd| match cmd {
                DrawCommand::Rect { rect, color, clip } => (*rect, *color, *clip),
                _ => panic!("expected rect"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            rects[0],
            (
                [8.0, 17.0, 80.0, 60.0],
                [0.0, 0.0, 0.0, 1.0],
                [11.0, 22.0, 50.0, 40.0]
            )
        );
        assert_eq!(
            rects[1],
            (
                [14.0, 25.0, 3.0, 4.0],
                [1.0, 0.0, 0.0, 1.0],
                [11.0, 22.0, 50.0, 40.0]
            )
        );
        assert_eq!(
            rects[2],
            (
                [8.0, 17.0, 2.0, 2.0],
                [0.0, 1.0, 0.0, 1.0],
                [0.0, 0.0, 200.0, 100.0]
            )
        );
        assert!(mouse(
            &mut lua,
            MouseEvent::Down {
                x: 18.0,
                y: 29.0,
                button: 0
            }
        )
        .expect("dispatch mouse"));
        let Object::Table(child) =
            KahluaTableImpl::rawget(&lua.env, &Object::str("child")).expect("child table")
        else {
            panic!("missing child")
        };
        let Object::Table(parent) =
            KahluaTableImpl::rawget(&lua.env, &Object::str("parent")).expect("parent table")
        else {
            panic!("missing parent")
        };
        assert!(matches!(
            KahluaTableImpl::rawget(&child, &Object::str("clickedX")).unwrap(),
            Object::Number(5.0)
        ));
        assert!(matches!(
            KahluaTableImpl::rawget(&child, &Object::str("clickedY")).unwrap(),
            Object::Number(6.0)
        ));
        assert!(matches!(
            KahluaTableImpl::rawget(&parent, &Object::str("outside")).unwrap(),
            Object::Boolean(true)
        ));
        assert!(matches!(
            KahluaTableImpl::rawget(&parent, &Object::str("updates")).unwrap(),
            Object::Number(1.0)
        ));

        // Two overlapping roots model an inventory page and context menu.
        // Original UIManager stops at the consuming root, rather than
        // notifying a lower menu/pane as though the pointer were outside.
        let roots = r#"
lower = {inside=0, outside=0, move=0, moveOutside=0, wheel=0}
upper = {inside=0, outside=0, move=0, moveOutside=0, wheel=0}
for _,v in ipairs({lower,upper}) do
    local u=UIElement.new(v); v.javaObject=u
    u:setX(105); u:setY(10); u:setWidth(70); u:setHeight(65)
    function v:onMouseDown(x,y) self.inside=self.inside+1 end
    function v:onMouseDownOutside(x,y) self.outside=self.outside+1 end
    function v:onMouseMove(x,y) self.move=self.move+1 end
    function v:onMouseMoveOutside(x,y) self.moveOutside=self.moveOutside+1 end
    function v:onMouseWheel(d) self.wheel=self.wheel+1; return true end
    UIManager.AddUI(u)
end
-- Request top in reverse order; existing UI-list order must be retained.
upper.javaObject:bringToTop(); lower.javaObject:bringToTop()
"#;
        let run_lua = |lua: &mut LuaManager, source: &str| {
            let closure = loadstring(
                &source.encode_utf16().collect::<Vec<_>>(),
                Some("ui_root_fixture"),
                lua.env.clone(),
                &CompileFiles::default(),
            )
            .expect("compile root fixture");
            let result = lua
                .thread
                .pcall_args(&Object::Closure(closure), &[])
                .expect("run root fixture");
            assert!(
                matches!(result.first(), Some(Object::Boolean(true))),
                "{result:?}"
            );
        };
        run_lua(&mut lua, roots);
        assert!(mouse(&mut lua, MouseEvent::Move { x: 130.0, y: 30.0 }).unwrap());
        assert!(mouse(
            &mut lua,
            MouseEvent::Down {
                x: 130.0,
                y: 30.0,
                button: 0
            }
        )
        .unwrap());
        assert!(mouse(
            &mut lua,
            MouseEvent::Wheel {
                x: 130.0,
                y: 30.0,
                delta: 1.0
            }
        )
        .unwrap());
        run_lua(
            &mut lua,
            "assert(upper.inside == 1 and upper.move == 1 and upper.wheel == 1); assert(lower.inside == 0 and lower.outside == 0 and lower.move == 0 and lower.moveOutside == 0 and lower.wheel == 0)",
        );
        mouse(
            &mut lua,
            MouseEvent::Down {
                x: 199.0,
                y: 99.0,
                button: 0,
            },
        )
        .unwrap();
        run_lua(
            &mut lua,
            "assert(upper.outside == 1 and lower.outside == 1)",
        );
    }
}
