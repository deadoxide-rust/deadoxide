//! zombie.ui.RadialMenu as a Lua value (ISRadialMenu:instantiate's `RadialMenu.new`): its own methods, its update
//! and its render. The port has no game controller (no JoypadManager): `isJoypadConnected` is false for every index,
//! so the joypad is dropped on update and getSliceIndexFromJoypad finds no aiming axis (-1).
use std::rc::Rc;

use super::exposed_methods::{int_arg, npe, ret, ret_int, string_arg, type_error, want_args};
use super::exposer::{Fail, Imp, JavaStatics};
use crate::java_fdlibm::{cos, sin};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::ui::radial_menu::RadialMenuObject;
use crate::zombie::ui::ui_element as ue;
use crate::zombie::ui::ui_font::UIFont;

const CLASS: &str = "zombie.ui.RadialMenu";

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // RadialMenu(int x, int y, int innerRadius, int outerRadius)
        (CLASS, "new") => |_, _, cf, n| {
            super::exposed_client::static_args(n, 4)?;
            let (x, y) = (int_arg(cf, 0)?, int_arg(cf, 1)?);
            let (inner, outer) = (int_arg(cf, 2)?, int_arg(cf, 3)?);
            ret(
                cf,
                Object::Userdata(Rc::new(RadialMenuObject::new(x, y, inner, outer))),
            )
        },
        _ => return None,
    })
}

fn me(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) if u.as_any().is::<RadialMenuObject>() => Ok(u),
        o => Err(type_error("RadialMenu", &o)),
    }
}

fn menu(u: &Rc<dyn Userdata>) -> Result<&RadialMenuObject, Fail> {
    u.as_any()
        .downcast_ref::<RadialMenuObject>()
        .ok_or_else(npe)
}

/// A Texture parameter: null for nil.
fn texture_arg(cf: &FrameRef, i: i32) -> Result<Option<TextureRef>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => match u
            .as_any()
            .downcast_ref::<super::exposed_game::TextureObject>()
        {
            Some(t) => Ok(Some(t.0.clone())),
            None => Err(type_error("Texture", &Object::Userdata(u.clone()))),
        },
        o => Err(type_error("Texture", &o)),
    }
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != CLASS {
        return None;
    }
    Some(match name {
        "clear" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf)?;
            menu(&u)?.menu.borrow_mut().clear();
            Ok(0)
        },
        "addSlice" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let u = me(cf)?;
            let text = string_arg(cf, 1)?;
            let tex = texture_arg(cf, 2)?;
            menu(&u)?.menu.borrow_mut().add_slice(text, tex);
            Ok(0)
        },
        // setSliceText / setSliceTexture: a slice out of range is left alone
        "setSliceText" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let u = me(cf)?;
            let i = int_arg(cf, 1)?;
            let text = string_arg(cf, 2)?;
            let mut m = menu(&u)?.menu.borrow_mut();
            if let Some(slice) = usize::try_from(i).ok().and_then(|i| m.slices.get_mut(i)) {
                slice.text = text;
            }
            Ok(0)
        },
        "setSliceTexture" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let u = me(cf)?;
            let i = int_arg(cf, 1)?;
            let tex = texture_arg(cf, 2)?;
            let mut m = menu(&u)?.menu.borrow_mut();
            if let Some(slice) = usize::try_from(i).ok().and_then(|i| m.slices.get_mut(i)) {
                slice.texture = tex;
            }
            Ok(0)
        },
        "getSliceIndexFromMouse" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let u = me(cf)?;
            let (mx, my) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let o = menu(&u)?;
            let (w, h) = {
                let e = o.element.0.borrow();
                (e.width, e.height)
            };
            let v = o.menu.borrow().get_slice_index_from_mouse(mx, my, w, h);
            ret_int(cf, v)
        },
        // getSliceIndexFromJoypad: JoypadManager.isAimingAxisBeingApplied of a joypad that is not there is false
        "getSliceIndexFromJoypad" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            me(cf)?;
            int_arg(cf, 1)?;
            ret_int(cf, -1)
        },
        "setJoypad" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let u = me(cf)?;
            let j = int_arg(cf, 1)?;
            menu(&u)?.menu.borrow_mut().joypad = j;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.ui.RadialMenu.update: a joypad that is not connected is dropped (no UIElement.update: no children, no
/// table `update`).
pub fn update(u: &Rc<dyn Userdata>) -> Result<(), Fail> {
    let mut m = menu(u)?.menu.borrow_mut();
    if m.joypad != -1 {
        m.joypad = -1;
    }
    Ok(())
}

/// One untextured quad of the ring (SpriteRenderer.renderPoly with the corners as floats).
fn poly(s: &Rc<JavaStatics>, [x0, y0, x2, y2, x3, y3, x1, y1]: [f64; 8], c: f32, a: f32) {
    s.state.sprite_renderer.borrow_mut().render_poly(
        [
            x0 as f32, y0 as f32, x2 as f32, y2 as f32, x3 as f32, y3 as f32, x1 as f32, y1 as f32,
        ],
        c,
        c,
        c,
        a,
    );
}

/// zombie.ui.RadialMenu.render: the dark disc (48 sectors), each slice's sectors (the hovered one brighter, the
/// one just left fading), the slice icons, then the hovered slice's text in the middle (UIFont.Medium). It does
/// not run UIElement.render.
pub fn render(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<(), Fail> {
    let o = menu(u)?;
    let (visible, ex, ey, width, height) = {
        let e = o.element.0.borrow();
        (e.visible, e.x, e.y, e.width, e.height)
    };
    if !visible {
        return Ok(());
    }
    let clock = super::exposed_ui::ui_manager(s).borrow().transition_clock;
    let mut m = o.menu.borrow_mut();
    if m.joypad != -1 {
        m.joypad = -1;
    }
    m.transition.ignore_update_time = true;
    m.transition.set_fade_in(true);
    m.transition.update(clock);
    if m.slices.is_empty() {
        return Ok(());
    }
    let scale = m.transition.fraction();
    let inner_radius = m.inner_radius as f32 * 0.85 + m.inner_radius as f32 * scale * 0.15;
    let outer_radius = m.outer_radius as f32 * 0.85 + m.outer_radius as f32 * scale * 0.15;
    let cx = |w: f32| ex + f64::from(w / 2.0);
    let cy = |h: f32| ey + f64::from(h / 2.0);
    for i in 0..48 {
        let theta2 = f64::from(i as f32 * 7.5).to_radians();
        let theta3 = f64::from((i + 1) as f32 * 7.5).to_radians();
        let (x0, y0) = (cx(width), cy(height));
        let (x1, y1) = (cx(width), cy(height));
        let x2 = cx(width) + f64::from(outer_radius * cos(theta2) as f32);
        let y2 = cy(height) + f64::from(outer_radius * sin(theta2) as f32);
        let x3 = cx(width) + f64::from(outer_radius * cos(theta3) as f32);
        let mut y3 = cy(height) + f64::from(outer_radius * sin(theta3) as f32);
        if i == 47 {
            y3 = y1;
        }
        let a = 0.45f32 + 0.45 * scale;
        poly(s, [x0, y0, x2, y2, x3, y3, x1, y1], 0.1, a);
    }
    let n = m.slices.len();
    let degrees_per_slice = 360.0f32 / n.max(2) as f32;
    let pad = if n == 1 { 0.0f32 } else { 1.5 };
    let mut highlight = m.highlight;
    if highlight == -1 {
        // the joypad is -1 here (dropped above), so the mouse
        let (mxa, mya) = {
            let mouse = s.state.mouse.borrow();
            (mouse.x, mouse.y)
        };
        let ax = ue::get_absolute_x(&o.element) as i32;
        let ay = ue::get_absolute_y(&o.element) as i32;
        highlight = m.get_slice_index_from_mouse(mxa - ax, mya - ay, width, height);
    }
    let slice_text = m
        .get_slice(highlight)
        .map(|sl| (sl.is_empty(), sl.text.clone()));
    if slice_text.as_ref().is_some_and(|(empty, _)| *empty) {
        highlight = -1;
    }
    if highlight != m.select_index {
        m.select.elapsed = 0.0;
        m.select.ignore_update_time = true;
        if m.select_index != -1 {
            m.deselect_index = m.select_index;
            m.deselect.elapsed = 0.0;
            m.deselect.set_fade_in(false);
            m.deselect.init(66.666_664, true);
        }
        m.select_index = highlight;
    }
    m.select.update(clock);
    m.deselect.update(clock);
    let start_angle = m.get_start_angle() - 180.0;
    for i in 0..n {
        let sub_slice = 6.max(48 / n.max(2)) as i32;
        let base = start_angle + i as f32 * degrees_per_slice;
        for j in 0..sub_slice {
            // `j * degreesPerSlice / subSlice`: the product first
            let at = |k: i32| k as f32 * degrees_per_slice / sub_slice as f32;
            let theta0 = f64::from(base + at(j) + if j == 0 { pad } else { 0.0 }).to_radians();
            let theta1 = f64::from(base + at(j + 1) - if j == sub_slice - 1 { pad } else { 0.0 })
                .to_radians();
            let theta2 =
                f64::from(base + at(j) + if j == 0 { pad / 2.0 } else { 0.0 }).to_radians();
            // `- (j == subSlice - 1 ? pad / 1.5 : 0.0)`: a double subtraction
            let theta3 = (f64::from(base + at(j + 1))
                - if j == sub_slice - 1 {
                    f64::from(pad) / 1.5
                } else {
                    0.0
                })
            .to_radians();
            let x0 = cx(width) + f64::from(inner_radius * cos(theta0) as f32);
            let y0 = cy(height) + f64::from(inner_radius * sin(theta0) as f32);
            let x1 = cx(width) + f64::from(inner_radius * cos(theta1) as f32);
            let y1 = cy(height) + f64::from(inner_radius * sin(theta1) as f32);
            let x2 = cx(width) + f64::from(outer_radius * cos(theta2) as f32);
            let y2 = cy(height) + f64::from(outer_radius * sin(theta2) as f32);
            let x3 = cx(width) + f64::from(outer_radius * cos(theta3) as f32);
            let y3 = cy(height) + f64::from(outer_radius * sin(theta3) as f32);
            let mut a = 0.025f32;
            if i as i32 == highlight {
                a = 0.25 + 0.25 * m.select.fraction();
            } else if i as i32 == m.deselect_index {
                a = 0.025 + 0.475 * m.deselect.fraction();
            }
            poly(s, [x0, y0, x2, y2, x3, y3, x1, y1], 1.0, a);
        }
        if let Some(t) = m.slices[i].texture.clone() {
            let theta = f64::from(base + degrees_per_slice / 2.0).to_radians();
            let mid = inner_radius + (outer_radius - inner_radius) / 2.0;
            let tcx = 0.0f32 + width / 2.0 + mid * cos(theta) as f32;
            let tcy = 0.0f32 + height / 2.0 + mid * sin(theta) as f32;
            draw_icon(s, u, &t, tcx, tcy, scale)?;
        }
    }
    // `slice` is the one looked up before an empty one cleared `highlight` (an empty one has no text)
    if let Some((_, Some(text))) = slice_text {
        if !crate::zombie::util::string_utils::is_null_or_whitespace(Some(&text)) {
            let (ax, ay) = (
                ue::get_absolute_x(&o.element) as i32,
                ue::get_absolute_y(&o.element) as i32,
            );
            format_text_inside_circle(s, &text, (ax, ay), (width, height), scale)?;
        }
    }
    Ok(())
}

/// The slice icon of RadialMenu.render: wider than 64 drawn scaled into 64 by 64 (DrawTextureScaledAspect),
/// else at its size (DrawTexture), both with alpha `scale`.
fn draw_icon(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    t: &TextureRef,
    cx: f32,
    cy: f32,
    scale: f32,
) -> Result<(), Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let (w, h, ox, oy) = {
        let mut textures = client.textures.borrow_mut();
        let root = textures.root().to_path_buf();
        let mut tb = t.borrow_mut();
        let w = tb.get_width(&root, &mut textures.png_size);
        let h = tb.get_height(&root, &mut textures.png_size);
        (w, h, tb.offset_x as f32, tb.offset_y as f32)
    };
    if w > 64 {
        super::exposed_ui::draw_texture_scaled_aspect(
            s,
            u,
            Some(t.clone()),
            [
                f64::from(cx) - 32.0 - f64::from(ox),
                f64::from(cy) - 32.0 - f64::from(oy),
                64.0,
                64.0,
            ],
            [1.0, 1.0, 1.0, f64::from(scale)],
        )
    } else {
        // `cx - texture.getWidth() / 2 - texture.offsetX`: an int halving
        super::exposed_ui::draw_texture_col(
            s,
            u,
            Some(t.clone()),
            (
                f64::from(cx - (w / 2) as f32 - ox),
                f64::from(cy - (h / 2) as f32 - oy),
            ),
            [1.0, 1.0, 1.0, scale],
        )
    }
}

/// zombie.ui.RadialMenu.formatTextInsideCircle: the text in UIFont.Medium, one line per `\n`, centred on the
/// menu, each line over a dark strip.
fn format_text_inside_circle(
    s: &Rc<JavaStatics>,
    text: &str,
    (ax, ay): (i32, i32),
    (width, height): (f32, f32),
    scale: f32,
) -> Result<(), Fail> {
    let tm_obj =
        super::exposed_methods::singleton(s, super::exposer::class_named("zombie.ui.TextManager"));
    let Object::Userdata(tmu) = tm_obj else {
        return Err(npe());
    };
    let tm = tmu
        .as_any()
        .downcast_ref::<super::exposed_client::TextManagerObject>()
        .ok_or_else(npe)?;
    let font =
        tm.0.borrow()
            .get_font_from_enum(Some(UIFont::Medium))
            .ok_or_else(npe)?;
    let font = font.borrow();
    let units: Vec<u16> = text.encode_utf16().collect();
    let font_hgt = font.get_line_height();
    let n_lines = 1 + units.iter().filter(|&&c| c == u16::from(b'\n')).count() as i32;
    let mut sr = s.state.sprite_renderer.borrow_mut();
    let mut line = |x: i32, y: i32, start: usize, end: i32| -> Result<(), Fail> {
        // drawTextWithBackground(fontObj, text, x, y, 1, 1, 1, 1, start, end)
        let text_wid = font
            .get_width_range(&units, start as i32, end, false)
            .map_err(|m| Fail::Lua(crate::se::krka::kahlua::vm::object::Throwable::runtime(m)))?
            as f32;
        let a1 = 0.45f32 + 0.45 * scale;
        sr.renderi(
            None,
            (x as f32 - text_wid / 2.0) as i32 - 2,
            y,
            text_wid as i32 + 4,
            font_hgt,
            0.1,
            0.1,
            0.1,
            a1,
        );
        let a = 1.0f32 / 2.0 + 1.0 / 2.0 * scale;
        // AngelCodeFont.drawString(x, y, text, r, g, b, a, start, end): the kerning starts afresh at `start`,
        // so the range drawn on its own is the same quads
        let end_ex = usize::try_from(end + 1).unwrap_or(start).max(start);
        font.draw_string(
            &mut sr,
            x as f32 - text_wid / 2.0,
            y as f32,
            &units[start..end_ex.min(units.len())],
            1.0,
            1.0,
            1.0,
            a,
        );
        Ok(())
    };
    if n_lines > 1 {
        let text_hgt = n_lines * font_hgt;
        let x = ax + width as i32 / 2;
        let mut y = ay + height as i32 / 2 - text_hgt / 2;
        let mut offset = 0usize;
        for (ix, &c) in units.iter().enumerate() {
            if c == u16::from(b'\n') {
                line(x, y, offset, ix as i32 - 1)?;
                offset = ix + 1;
                y += font_hgt;
            }
        }
        if offset < units.len() {
            line(x, y, offset, units.len() as i32 - 1)?;
        }
    } else {
        let x = ax + width as i32 / 2;
        let y = ay + height as i32 / 2 - font_hgt / 2;
        line(x, y, 0, units.len() as i32 - 1)?;
    }
    Ok(())
}
