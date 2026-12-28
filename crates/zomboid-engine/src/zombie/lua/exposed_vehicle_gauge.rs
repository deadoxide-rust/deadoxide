//! zombie.ui.VehicleGauge as a Lua value (ISVehicleGauge:instantiate's `VehicleGauge.new`), its methods and the
//! part of its render after UIElement.render.
use std::rc::Rc;

use super::exposed_methods::{float_arg, int_arg, npe, ret, type_error, want_args};
use super::exposer::{Fail, Imp, JavaStatics};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::ui::ui_element as ue;
use crate::zombie::ui::vehicle_gauge::VehicleGaugeObject;

const CLASS: &str = "zombie.ui.VehicleGauge";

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

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // VehicleGauge(Texture texture, int needleX, int needleY, float minAngle, float maxAngle)
        (CLASS, "new") => |s, _, cf, n| {
            super::exposed_client::static_args(n, 5)?;
            let tex = texture_arg(cf, 0)?.ok_or_else(npe)?;
            let (nx, ny) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let (min, max) = (float_arg(cf, 3)?, float_arg(cf, 4)?);
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let size = {
                let mut textures = client.textures.borrow_mut();
                let root = textures.root().to_path_buf();
                let mut t = tex.borrow_mut();
                (
                    t.get_width(&root, &mut textures.png_size),
                    t.get_height(&root, &mut textures.png_size),
                )
            };
            let o = VehicleGaugeObject::new(tex, size, (nx, ny), min, max);
            ret(cf, Object::Userdata(Rc::new(o)))
        },
        _ => return None,
    })
}

fn gauge(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) if u.as_any().is::<VehicleGaugeObject>() => Ok(u),
        o => Err(type_error("VehicleGauge", &o)),
    }
}

fn with_gauge<T>(
    cf: &FrameRef,
    f: impl FnOnce(&mut crate::zombie::ui::vehicle_gauge::VehicleGauge) -> T,
) -> Result<T, Fail> {
    let u = gauge(cf)?;
    let o = u
        .as_any()
        .downcast_ref::<VehicleGaugeObject>()
        .ok_or_else(npe)?;
    let mut g = o.gauge.borrow_mut();
    Ok(f(&mut g))
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != CLASS {
        return None;
    }
    Some(match name {
        "setNeedleWidth" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            with_gauge(cf, |g| g.needle_width = v)?;
            Ok(0)
        },
        // setValue: `Math.min(value, 1.0F)`
        "setValue" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            // Math.min(float, float): a NaN argument gives NaN
            let v = if v.is_nan() { v } else { v.min(1.0) };
            with_gauge(cf, |g| g.value = v)?;
            Ok(0)
        },
        "setTexture" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let t = texture_arg(cf, 1)?;
            with_gauge(cf, |g| g.texture = t)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.ui.VehicleGauge.render after `super.render()`: the dial (DrawTexture at 0, 0, alpha 1), then the needle
/// from (needleX, needleY), `needleWidth` long at the angle `value` gives between minAngle and maxAngle, a red
/// one-pixel line (SpriteRenderer.renderline).
pub fn render_own(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<(), Fail> {
    let o = u
        .as_any()
        .downcast_ref::<VehicleGaugeObject>()
        .ok_or_else(npe)?;
    if !o.element.0.borrow().visible {
        return Ok(());
    }
    let (tex, needle_x, needle_y, min, max, value, needle_width) = {
        let g = o.gauge.borrow();
        (
            g.texture.clone(),
            g.needle_x,
            g.needle_y,
            g.min_angle,
            g.max_angle,
            g.value,
            g.needle_width,
        )
    };
    super::exposed_ui::draw_texture_col(s, u, tex, (0.0, 0.0), [1.0, 1.0, 1.0, 1.0])?;
    let radians = if min < max {
        f64::from(min + (max - min) * value).to_radians()
    } else {
        f64::from(max + (max - min) * (1.0 - value)).to_radians()
    };
    let base_x = f64::from(needle_x);
    let base_y = f64::from(needle_y);
    let tip_x = f64::from(needle_x) + f64::from(needle_width) * crate::java_fdlibm::cos(radians);
    let tip_y =
        (f64::from(needle_y) + f64::from(needle_width) * crate::java_fdlibm::sin(radians)).ceil();
    let dx = ue::get_absolute_x(&o.element) as i32;
    let dy = ue::get_absolute_y(&o.element) as i32;
    // SpriteRenderer.renderline(null, int x1, y1, x2, y2, 1, 0, 0, 1): thickness 1
    s.state
        .sprite_renderer
        .borrow_mut()
        .populating
        .get_active_state()
        .renderline(
            None,
            [
                (dx + base_x as i32) as f32,
                (dy + base_y as i32) as f32,
                (dx + tip_x as i32) as f32,
                (dy + tip_y as i32) as f32,
            ],
            1.0,
            0.0,
            0.0,
            1.0,
            1.0,
        );
    Ok(())
}
