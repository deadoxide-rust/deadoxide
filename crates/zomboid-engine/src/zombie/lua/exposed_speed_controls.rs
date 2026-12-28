//! zombie.ui.SpeedControls and zombie.ui.HUDButton as the UI runs them: the Java overrides of render, update and the
//! mouse handlers, and SpeedControls' Lua methods (UIManager.getSpeedControls():getCurrentGameSpeed() and kin).
use std::rc::Rc;

use super::exposed_methods::{int_arg, npe, ret_bool, ret_int, string_arg, type_error, want_args};
use super::exposer::{Fail, Imp, JavaStatics};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::ui::new_health_panel::{HudButtonObject, NewHealthPanelObject};
use crate::zombie::ui::speed_controls::{
    SpeedControlsObject, FASTER_FORWARD, FAST_FORWARD, PAUSE, PLAY, STEP_FORWARD, WAIT,
};
use crate::zombie::ui::ui_element::ui_element;

const CLASS: &str = "zombie.ui.SpeedControls";

fn controls(u: &Rc<dyn Userdata>) -> Result<&SpeedControlsObject, Fail> {
    u.as_any()
        .downcast_ref::<SpeedControlsObject>()
        .ok_or_else(npe)
}

fn button_name(o: &SpeedControlsObject, i: usize) -> String {
    o.controls.borrow().buttons[i].button.borrow().name.clone()
}

/// zombie.ui.SpeedControls.SetCorrectIconStates: UIElement.ButtonClicked (the clicked value) of the button for the
/// current speed, then of the one for GameTime's true multiplier (5, 20, 40).
pub fn set_correct_icon_states(s: &Rc<JavaStatics>, o: &SpeedControlsObject) {
    let (speed, multiplier) = {
        let ui = super::exposed_ui::ui_manager(s).borrow();
        (ui.speed.current_speed, ui.speed.multiplier)
    };
    let set = |i: usize| {
        let name = button_name(o, i);
        o.element.0.borrow_mut().clicked_value = Some(name);
    };
    if speed == 0 {
        set(PAUSE);
    }
    if speed == 1 {
        set(PLAY);
    }
    // GameTime.getTrueMultiplier: `multiplier * perObjectMultiplier` (perObjectMultiplier is 1 outside an object's
    // update)
    if multiplier == 5.0 {
        set(FAST_FORWARD);
    }
    if multiplier == 20.0 {
        set(FASTER_FORWARD);
    }
    if multiplier == 40.0 {
        set(WAIT);
    }
}

/// zombie.ui.SpeedControls.SetCurrentGameSpeed: the speed (`SpeedControlsState`), then SetCorrectIconStates.
fn set_current_game_speed(s: &Rc<JavaStatics>, o: &SpeedControlsObject, new_speed: i32) {
    super::exposed_game_time::set_current_game_speed(s, new_speed);
    set_correct_icon_states(s, o);
}

/// `UIManager.getSpeedControls().SetCurrentGameSpeed(1)`, without the controls nothing
pub(super) fn normal_speed(s: &Rc<JavaStatics>) -> Result<(), Fail> {
    let c = super::exposed_ui::ui_manager(s)
        .borrow()
        .speed_controls
        .clone();
    if let Some(u) = c {
        set_current_game_speed(s, controls(&u)?, 1);
    }
    Ok(())
}

/// zombie.ui.SpeedControls.ButtonClicked: GameTime's multiplier to 1, then the speed (and multiplier) of the button.
fn button_clicked(s: &Rc<JavaStatics>, o: &SpeedControlsObject, name: &str) {
    let set_multiplier = |m: f32| super::exposed_game_time::set_multiplier(s, m);
    set_multiplier(1.0);
    let speed = super::exposed_ui::ui_manager(s)
        .borrow()
        .speed
        .current_speed;
    if name == button_name(o, STEP_FORWARD) {
        if speed > 0 {
            set_current_game_speed(s, o, 0);
        } else {
            set_current_game_speed(s, o, 1);
            o.controls.borrow_mut().do_frame_step = true;
        }
    }
    if name == button_name(o, PAUSE) {
        // the speed again: the branch above may have changed it
        let speed = super::exposed_ui::ui_manager(s)
            .borrow()
            .speed
            .current_speed;
        if speed > 0 {
            set_current_game_speed(s, o, 0);
        } else {
            set_current_game_speed(s, o, 5);
        }
    }
    if name == button_name(o, PLAY) {
        set_current_game_speed(s, o, 1);
        set_multiplier(1.0);
    }
    if name == button_name(o, FAST_FORWARD) {
        set_current_game_speed(s, o, 2);
        set_multiplier(5.0);
    }
    if name == button_name(o, FASTER_FORWARD) {
        set_current_game_speed(s, o, 3);
        set_multiplier(20.0);
    }
    if name == button_name(o, WAIT) {
        set_current_game_speed(s, o, 4);
        set_multiplier(40.0);
    }
}

/// zombie.ui.SpeedControls.stepForward (not a client): pause when running, else one frame at speed 1.
fn step_forward(s: &Rc<JavaStatics>, o: &SpeedControlsObject) {
    let speed = super::exposed_ui::ui_manager(s)
        .borrow()
        .speed
        .current_speed;
    if speed > 0 {
        set_current_game_speed(s, o, 0);
    } else {
        set_current_game_speed(s, o, 1);
        o.controls.borrow_mut().do_frame_step = true;
    }
}

/// zombie.ui.SpeedControls.render: UIElement.render, the buttons hidden in the tutorial, SetCorrectIconStates.
pub fn render(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    super::exposed_ui::render_element(s, thread, u)?;
    let o = controls(u)?;
    if s.state.game.borrow().game_mode == "Tutorial" {
        for b in &o.controls.borrow().buttons {
            b.element.0.borrow_mut().visible = false;
        }
    }
    set_correct_icon_states(s, o);
    Ok(())
}

/// zombie.ui.SpeedControls.update: UIElement.update, SetCorrectIconStates, then the frame step: the frame after a
/// step pauses again.
pub fn update(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    do_tick: bool,
) -> Result<(), Fail> {
    super::ui_input::update_element(s, thread, u, do_tick)?;
    let o = controls(u)?;
    set_correct_icon_states(s, o);
    if o.controls.borrow().frame_skipped {
        set_current_game_speed(s, o, 0);
        o.controls.borrow_mut().frame_skipped = false;
    }
    let mut c = o.controls.borrow_mut();
    if c.do_frame_step {
        c.frame_skipped = true;
        c.do_frame_step = false;
    }
    Ok(())
}

/// zombie.ui.SpeedControls.onMouseMove: nothing when hidden; else `mouseOver`, UIElement.onMouseMove,
/// SetCorrectIconStates, true.
pub fn on_mouse_move(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    dx: f64,
    dy: f64,
) -> Result<bool, Fail> {
    let o = controls(u)?;
    if !o.element.0.borrow().visible {
        return Ok(false);
    }
    o.controls.borrow_mut().mouse_over = true;
    super::ui_input::on_mouse_move_element(s, thread, u, dx, dy)?;
    set_correct_icon_states(s, o);
    Ok(true)
}

/// zombie.ui.SpeedControls.onMouseMoveOutside: UIElement.onMouseMoveOutside, `mouseOver` off,
/// SetCorrectIconStates.
pub fn on_mouse_move_outside(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    dx: f64,
    dy: f64,
) -> Result<(), Fail> {
    super::ui_input::on_mouse_move_outside_element(s, thread, u, dx, dy)?;
    let o = controls(u)?;
    o.controls.borrow_mut().mouse_over = false;
    set_correct_icon_states(s, o);
    Ok(())
}

fn hud_button(u: &Rc<dyn Userdata>) -> Result<&HudButtonObject, Fail> {
    u.as_any().downcast_ref::<HudButtonObject>().ok_or_else(npe)
}

/// zombie.ui.HUDButton.onMouseDown: `clicked`, true.
pub fn hud_button_on_mouse_down(u: &Rc<dyn Userdata>) -> Result<bool, Fail> {
    hud_button(u)?.button.borrow_mut().clicked = true;
    Ok(true)
}

/// zombie.ui.HUDButton.onMouseMove: `mouseOver`, true.
pub fn hud_button_on_mouse_move(u: &Rc<dyn Userdata>) -> Result<bool, Fail> {
    hud_button(u)?.button.borrow_mut().mouse_over = true;
    Ok(true)
}

/// zombie.ui.HUDButton.onMouseMoveOutside: `clicked` and `mouseOver` off.
pub fn hud_button_on_mouse_move_outside(u: &Rc<dyn Userdata>) -> Result<(), Fail> {
    let mut b = hud_button(u)?.button.borrow_mut();
    b.clicked = false;
    b.mouse_over = false;
    Ok(())
}

/// zombie.ui.HUDButton.onMouseUp: after a press, `display.ButtonClicked(name)` (the display is the parent: a
/// SpeedControls, or a NewWindow, whose ButtonClicked hides it for "close"); `clicked` off; true. The activate sound
/// plays first.
pub fn hud_button_on_mouse_up(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<bool, Fail> {
    let b = hud_button(u)?;
    let (clicked, name) = {
        let b = b.button.borrow();
        (b.clicked, b.name.clone())
    };
    if clicked {
        // activateSoundName: "UIActivateButton", which nothing changes
        super::sound_host::play_ui_sound(s, "UIActivateButton");
        if let Some(display) = b.element.0.borrow().parent() {
            if let Some(sc) = display.as_any().downcast_ref::<SpeedControlsObject>() {
                button_clicked(s, sc, &name);
            } else if let Some(d) = ui_element(&display) {
                // UIElement.ButtonClicked: the clicked value
                d.0.borrow_mut().clicked_value = Some(name.clone());
                // NewWindow.ButtonClicked: "close" hides the window
                if display.as_any().is::<NewHealthPanelObject>() && name == "close" {
                    d.0.borrow_mut().visible = false;
                }
            }
        }
    }
    b.button.borrow_mut().clicked = false;
    Ok(true)
}

/// zombie.ui.HUDButton.render (and SpeedControls.SCButton.render, which replaces it without `super.render()`).
pub fn hud_button_render(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let b = hud_button(u)?;
    let (clicked, mouse_over, name, texture, highlight, overicon, na, ca, sc) = {
        let b = b.button.borrow();
        (
            b.clicked,
            b.mouse_over,
            b.name.clone(),
            b.texture.clone(),
            b.highlight.clone(),
            b.overicon.clone(),
            b.notclicked_alpha,
            b.clickedalpha,
            b.sc_button,
        )
    };
    let display_clicked = b
        .element
        .0
        .borrow()
        .parent()
        .as_ref()
        .and_then(ui_element)
        .and_then(|d| d.0.borrow().clicked_value.clone());
    let lit = mouse_over || display_clicked.as_deref() == Some(name.as_str());
    let (w, h) = {
        let e = b.element.0.borrow();
        (f64::from(e.width), f64::from(e.height))
    };
    let draw = super::exposed_health_panel::draw_texture_scaled;
    if sc {
        let dy = if clicked { 4.0 } else { 3.0 };
        super::exposed_ui::draw_texture_scaled_col(
            s,
            u,
            None,
            [0.0, if clicked { 1.0 } else { 0.0 }, w, h],
            [0.0, 0.0, 0.0, 0.75],
        )?;
        let (t, a) = if lit {
            (&highlight, ca)
        } else {
            (&texture, na)
        };
        if let Some((t, tw, th)) = t {
            draw(
                s,
                &b.element,
                Some(t),
                [3.0, dy, f64::from(*tw), f64::from(*th)],
                f64::from(a),
            );
        }
        if let Some((t, tw, th)) = &overicon {
            draw(
                s,
                &b.element,
                Some(t),
                [3.0, dy, f64::from(*tw), f64::from(*th)],
                1.0,
            );
        }
        return Ok(());
    }
    let dy = if clicked { 1.0 } else { 0.0 };
    let (t, a) = if lit {
        (&highlight, ca)
    } else {
        (&texture, na)
    };
    draw(
        s,
        &b.element,
        t.as_ref().map(|t| &t.0),
        [0.0, dy, w, h],
        f64::from(a),
    );
    if let Some((t, tw, th)) = &overicon {
        draw(
            s,
            &b.element,
            Some(t),
            [0.0, dy, f64::from(*tw), f64::from(*th)],
            1.0,
        );
    }
    super::exposed_ui::render_element(s, thread, u)
}

fn me(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) if u.as_any().is::<SpeedControlsObject>() => Ok(u),
        o => Err(type_error("SpeedControls", &o)),
    }
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != CLASS {
        return None;
    }
    Some(match name {
        // getCurrentGameSpeed: `currentSpeed` (not a client or a server)
        "getCurrentGameSpeed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            me(cf)?;
            let v = super::exposed_ui::ui_manager(s)
                .borrow()
                .speed
                .current_speed;
            ret_int(cf, v)
        },
        "isPaused" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            me(cf)?;
            let v = super::exposed_ui::ui_manager(s)
                .borrow()
                .speed
                .current_speed
                == 0;
            ret_bool(cf, v)
        },
        "SetCurrentGameSpeed" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            let u = me(cf)?;
            set_current_game_speed(s, controls(&u)?, v);
            Ok(0)
        },
        "Pause" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf)?;
            set_current_game_speed(s, controls(&u)?, 0);
            Ok(0)
        },
        "SetCorrectIconStates" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf)?;
            set_correct_icon_states(s, controls(&u)?);
            Ok(0)
        },
        "stepForward" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = me(cf)?;
            step_forward(s, controls(&u)?);
            Ok(0)
        },
        // ButtonClicked(String): a null name is the NullPointerException of `name.equals`
        "ButtonClicked" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?.ok_or_else(npe)?;
            let u = me(cf)?;
            button_clicked(s, controls(&u)?, &name);
            Ok(0)
        },
        _ => return None,
    })
}
