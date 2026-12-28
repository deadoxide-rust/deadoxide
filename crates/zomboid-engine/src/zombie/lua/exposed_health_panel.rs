//! zombie.ui.NewHealthPanel as a Lua value (ISNewHealthPanel:instantiate's `NewHealthPanel.new`), its own methods,
//! and the drawing of NewHealthPanel.render / UI_BodyPart.render with UIElement's DrawTexture / DrawTextureScaled /
//! DrawTextureScaledColor. The fields and constructors are zombie::ui::new_health_panel.
use std::rc::Rc;

use super::exposed_methods::{int_arg, npe, ret, ret_str, type_error, want_args};
use super::exposed_player::IsoPlayerObject;
use super::exposer::{Fail, Imp, JavaStatics};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::body_damage::body_part::BodyPart;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::ui::new_health_panel::{NewHealthPanelObject, Tex, UIBodyPartObject};
use crate::zombie::ui::ui_element::{self as ue, UIElementObject};

const CLASS: &str = "zombie.ui.NewHealthPanel";

/// The character argument: an IsoPlayer (the only IsoGameCharacter the session makes Lua values of).
fn character_arg(cf: &FrameRef, i: i32) -> Result<Rc<IsoPlayerObject>, Fail> {
    match cf.get(i) {
        Object::Userdata(u) => match u.as_any().downcast_ref::<IsoPlayerObject>() {
            // the player's own Rc (its inventory's owner is the player itself)
            Some(p) => p.inventory.owner.upgrade().ok_or_else(npe),
            None => Err(type_error("IsoGameCharacter", &Object::Userdata(u))),
        },
        Object::Nil => Err(npe()),
        o => Err(type_error("IsoGameCharacter", &o)),
    }
}

/// IsoGameCharacter.isFemale (see exposed_player's `isFemale`).
fn is_female(p: &IsoPlayerObject) -> bool {
    p.player
        .borrow()
        .character
        .descriptor
        .as_ref()
        .is_none_or(|d| d.female)
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // NewHealthPanel(int x, int y, IsoGameCharacter parentCharacter), its only constructor
        (CLASS, "new") => |s, _, cf, n| {
            super::exposed_client::static_args(n, 3)?;
            let (x, y) = (int_arg(cf, 0)?, int_arg(cf, 1)?);
            let chr = character_arg(cf, 2)?;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let mut textures = client.textures.borrow_mut();
            let root = textures.root().to_path_buf();
            let mut load = |name: &str| -> Tex {
                let t = textures.get_shared_texture(&client.fs, Some(name))?;
                let (w, h) = {
                    let mut tb = t.borrow_mut();
                    (
                        tb.get_width(&root, &mut textures.png_size),
                        tb.get_height(&root, &mut textures.png_size),
                    )
                };
                Some((t, w, h))
            };
            let female = is_female(&chr);
            let o = NewHealthPanelObject::new(x, y, &chr, female, &mut load).ok_or_else(npe)?;
            ret(cf, Object::Userdata(o))
        },
        _ => return None,
    })
}

/// The receiver NewHealthPanel.
fn me(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) if u.as_any().is::<NewHealthPanelObject>() => Ok(u),
        o => Err(type_error("NewHealthPanel", &o)),
    }
}

fn panel(u: &Rc<dyn Userdata>) -> Result<&NewHealthPanelObject, Fail> {
    u.as_any()
        .downcast_ref::<NewHealthPanelObject>()
        .ok_or_else(npe)
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != CLASS {
        return None;
    }
    Some(match name {
        // NewHealthPanel.SetCharacter: `parentChar = chr`
        "SetCharacter" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let u = me(cf)?;
            let chr = character_arg(cf, 1)?;
            panel(&u)?.panel.borrow_mut().parent_char = Rc::downgrade(&chr);
            Ok(0)
        },
        // NewWindow.setMovable: `movable`
        "setMovable" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let u = me(cf)?;
            let v = super::exposed_methods::bool_arg(cf, 1)?;
            panel(&u)?.panel.borrow_mut().window.movable = v;
            Ok(0)
        },
        // NewHealthPanel.getDamageStatusString: the IGUI_health_ text of the band BodyDamage.getHealth falls in
        // (not a client, so the local body damage)
        "getDamageStatusString" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf)?;
            let chr = panel(&u)?
                .panel
                .borrow()
                .parent_char
                .upgrade()
                .ok_or_else(npe)?;
            let health = chr
                .player
                .borrow()
                .character
                .body_damage
                .overall_body_health;
            let key = damage_status_key(health);
            let text = super::exposed_methods::translator_get_text(s, key, &[])?;
            ret_str(cf, Some(&text))
        },
        _ => return None,
    })
}

/// NewHealthPanel.getDamageStatusString's translation key for a BodyDamage.getHealth value.
fn damage_status_key(health: f32) -> &'static str {
    if health == 100.0 {
        "IGUI_health_ok"
    } else if health > 90.0 {
        "IGUI_health_Slight_damage"
    } else if health > 80.0 {
        "IGUI_health_Very_Minor_damage"
    } else if health > 70.0 {
        "IGUI_health_Minor_damage"
    } else if health > 60.0 {
        "IGUI_health_Moderate_damage"
    } else if health > 50.0 {
        "IGUI_health_Severe_damage"
    } else if health > 40.0 {
        "IGUI_health_Very_Severe_damage"
    } else if health > 20.0 {
        "IGUI_health_Crital_damage"
    } else if health > 10.0 {
        "IGUI_health_Highly_Crital_damage"
    } else if health > 0.0 {
        "IGUI_health_Terminal_damage"
    } else {
        "IGUI_health_Deceased"
    }
}

/// The texture of a texture field (None: null).
fn t(tex: &Tex) -> Option<&TextureRef> {
    tex.as_ref().map(|t| &t.0)
}

/// zombie.ui.UIElement.DrawTexture(Texture, double x, double y, double alpha): a visible element draws the texture
/// at its offset and size (0 by 0 for null) when `!(top + height < 0) && top <= 4096`.
fn draw_texture(s: &Rc<JavaStatics>, e: &UIElementObject, tex: &Tex, x: f64, y: f64, alpha: f64) {
    if !e.0.borrow().visible {
        return;
    }
    let mut dx = x + ue::get_absolute_x(e);
    let mut dy = y + ue::get_absolute_y(e);
    let (mut width, mut height) = (0.0f64, 0.0f64);
    if let Some((tr, w, h)) = tex {
        let tb = tr.borrow();
        dx += f64::from(tb.offset_x);
        dy += f64::from(tb.offset_y);
        width = f64::from(*w);
        height = f64::from(*h);
    }
    let (xs, ys) = {
        let m = e.0.borrow();
        (m.x_scroll, m.y_scroll)
    };
    let top = (dy + ys) as i32;
    // `!(top + height < 0)`: both come from ints, never NaN
    if f64::from(top) + height >= 0.0 && top <= 4096 {
        s.state.sprite_renderer.borrow_mut().renderi(
            t(tex),
            (dx + xs) as i32,
            (dy + ys) as i32,
            width as i32,
            height as i32,
            1.0,
            1.0,
            1.0,
            alpha as f32,
        );
    }
}

/// zombie.ui.UIElement.DrawTextureScaled(Texture, double x, y, width, height, double alpha): a visible element
/// draws it at its absolute position plus the scroll, no on-screen test.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_texture_scaled(
    s: &Rc<JavaStatics>,
    e: &UIElementObject,
    tex: Option<&TextureRef>,
    [x, y, width, height]: [f64; 4],
    alpha: f64,
) {
    if !e.0.borrow().visible {
        return;
    }
    let dx = x + ue::get_absolute_x(e);
    let dy = y + ue::get_absolute_y(e);
    let (xs, ys) = {
        let m = e.0.borrow();
        (m.x_scroll, m.y_scroll)
    };
    s.state.sprite_renderer.borrow_mut().renderi(
        tex,
        (dx + xs) as i32,
        (dy + ys) as i32,
        width as i32,
        height as i32,
        1.0,
        1.0,
        1.0,
        alpha as f32,
    );
}

/// zombie.ui.NewHealthPanel.render (not a client: the local body damage; Core.debug false: no outline). Draws the
/// outline, each UI_BodyPart.render in the constructor's order, the bar's frame, the heart and the health bar. It
/// does not run UIElement.render (no table render, no children).
pub fn render(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<(), Fail> {
    let p = panel(u)?;
    let e = &p.element;
    let panel = p.panel.borrow();
    let (ow, oh) = panel.body_outline.as_ref().map_or((0, 0), |t| (t.1, t.2));
    if !e.0.borrow().visible {
        return Ok(());
    }
    let alpha = f64::from(panel.window.alpha);
    draw_texture(
        s,
        e,
        &panel.body_outline,
        f64::from(ow - 123 + 2),
        f64::from(oh - 302 + 2),
        alpha,
    );
    for part in &panel.parts {
        body_part_render(s, part)?;
    }
    let chr = panel.parent_char.upgrade().ok_or_else(npe)?;
    let health = chr
        .player
        .borrow()
        .character
        .body_damage
        .overall_body_health;
    // DrawTextureScaledColor(null, w + 10 + 0.0, 0.0, 25.0, 258.0, 0.15, 0.15, 0.15, 1.0)
    super::exposed_ui::draw_texture_scaled_col(
        s,
        u,
        None,
        [f64::from(ow + 10) + 0.0, 0.0, 25.0, 258.0],
        [0.15, 0.15, 0.15, 1.0],
    )?;
    let health_bar_length = (100.0f32 - health) * 2.56f32;
    let icon_h = panel.health_icon.as_ref().map_or(0, |t| t.2);
    draw_texture(
        s,
        e,
        &panel.health_icon,
        f64::from(ow + 10 - 1),
        f64::from(oh - icon_h - 2),
        alpha,
    );
    draw_texture_scaled(
        s,
        e,
        t(&panel.health_bar_back),
        [f64::from(ow + 10 + 1), 1.0, 23.0, 256.0],
        alpha,
    );
    draw_texture_scaled(
        s,
        e,
        t(&panel.health_bar),
        [
            f64::from(ow + 10 + 1),
            f64::from(1 + health_bar_length as i32),
            23.0,
            f64::from(256 - health_bar_length as i32),
        ],
        alpha,
    );
    Ok(())
}

/// zombie.ui.UI_BodyPart.render: the wound textures of the part's state (BodyDamage.IsBandaged / IsScratched /
/// IsCut / IsBitten / IsDeepWounded / IsStitched and the BodyPart getters), then UIElement.render, which draws
/// nothing for an element with no table and no children.
fn body_part_render(s: &Rc<JavaStatics>, o: &Rc<UIBodyPartObject>) -> Result<(), Fail> {
    let chr = o.chr.upgrade().ok_or_else(npe)?;
    let part = o.part.borrow();
    let bp: BodyPart = {
        let player = chr.player.borrow();
        player
            .character
            .body_damage
            .body_parts
            .get(part.body_part_type)
            .cloned()
            .ok_or_else(npe)?
    };
    let e = &o.element;
    if part.infection_tex.is_some() && !bp.bandaged && bp.wound_infection_level > 0.0 {
        draw_texture(
            s,
            e,
            &part.infection_tex,
            0.0,
            0.0,
            f64::from(bp.wound_infection_level / 10.0),
        );
    }
    if part.bandage_tex.is_some() && bp.bandaged && bp.bandage_life > 0.0 {
        draw_texture(s, e, &part.bandage_tex, 0.0, 0.0, 1.0);
    } else if part.dirty_bandage_tex.is_some() && bp.bandaged && bp.bandage_life <= 0.0 {
        draw_texture(s, e, &part.dirty_bandage_tex, 0.0, 0.0, 1.0);
    } else if part.scratch_tex.is_some() && bp.scratched {
        draw_texture(
            s,
            e,
            &part.scratch_tex,
            0.0,
            0.0,
            f64::from(bp.scratch_time / 20.0),
        );
    } else if part.scratch_tex.is_some() && bp.cut_time > 0.0 {
        draw_texture(
            s,
            e,
            &part.scratch_tex,
            0.0,
            0.0,
            f64::from(bp.cut_time / 20.0),
        );
    } else if part.bite_tex.is_some() && !bp.bandaged && bp.bitten && bp.bite_time >= 0.0 {
        draw_texture(s, e, &part.bite_tex, 0.0, 0.0, 1.0);
    } else if part.deep_wound_tex.is_some() && bp.deep_wounded {
        draw_texture(
            s,
            e,
            &part.deep_wound_tex,
            0.0,
            0.0,
            f64::from(bp.deep_wound_time / 15.0),
        );
    } else if part.stitch_tex.is_some() && bp.stitched {
        draw_texture(s, e, &part.stitch_tex, 0.0, 0.0, 1.0);
    }
    if part.bone_tex.is_some() && bp.fracture_time > 0.0 && bp.splint_factor == 0.0 {
        draw_texture(s, e, &part.bone_tex, 0.0, 0.0, 1.0);
    } else if part.splint_tex.is_some() && bp.splint_factor > 0.0 {
        draw_texture(s, e, &part.splint_tex, 0.0, 0.0, 1.0);
    }
    if part.glass_tex.is_some() && bp.have_glass && !bp.bandaged {
        draw_texture(s, e, &part.glass_tex, 0.0, 0.0, 1.0);
    }
    if part.bullet_tex.is_some() && bp.have_bullet && !bp.bandaged {
        draw_texture(s, e, &part.bullet_tex, 0.0, 0.0, 1.0);
    }
    if part.burn_tex.is_some() && bp.burn_time > 0.0 && !bp.bandaged {
        draw_texture(
            s,
            e,
            &part.burn_tex,
            0.0,
            0.0,
            f64::from(bp.burn_time / 100.0),
        );
    }
    Ok(())
}

/// zombie.ui.NewHealthPanel.update: only when visible, NewWindow.update: UIElement.update (`generic`), then the
/// close button at (3, 3), 15 by 15; `resizeToFitY` is false and nothing is nested, so nothing is resized.
pub fn update(
    u: &Rc<dyn Userdata>,
    generic: impl FnOnce() -> Result<(), Fail>,
) -> Result<(), Fail> {
    let p = panel(u)?;
    if !p.element.0.borrow().visible {
        return Ok(());
    }
    generic()?;
    let close = p.panel.borrow().window.close_button.clone();
    if let Some(c) = close {
        let mut m = c.element.0.borrow_mut();
        m.set_x(3.0);
        m.set_y(3.0);
        m.set_width(15.0);
        m.set_height(15.0);
    }
    Ok(())
}
