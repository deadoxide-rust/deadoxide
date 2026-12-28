//! zombie.input.GameKeyboard and Mouse as LuaManager.GlobalObject hands them to the Lua: the session's keyboard and
//! mouse states. The key reads answer false while a text box is typed in.
use std::rc::Rc;

use super::exposed_methods::{
    float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ud, want_args, ArrayListObject,
};
use super::exposer::{Fail, Imp, JavaStatics};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Throwable};

/// GameKeyboard.isKeyDown(int) (`was` false) and wasKeyDown(int): from 10000 up a mouse button.
fn key_down(s: &Rc<JavaStatics>, key: i32, was: bool) -> Result<bool, Fail> {
    if key >= 10000 {
        let mut m = s.state.mouse.borrow_mut();
        if was {
            // Mouse.wasButtonDown
            return Ok(usize::try_from(key - 10000)
                .ok()
                .and_then(|n| m.prev.get(n).copied())
                .unwrap_or(false));
        }
        return m
            .is_button_down_ui_check(key - 10000)
            .map_err(|e| Fail::Lua(Throwable::runtime(e)));
    }
    if super::text_entry::is_typing(s) {
        return Ok(false);
    }
    let k = s.state.keyboard.borrow();
    let Ok(key) = usize::try_from(key) else {
        return Ok(false);
    };
    Ok(if was {
        k.last_down.get(key).copied().unwrap_or(false)
    } else {
        k.is_key_down(key)
    })
}

/// GameKeyboard.isKeyDown / wasKeyDown of argument 0: a key code, or a binding's name or KeybindId (`keyValue` or
/// `altKey`, false when `Core.invalidBindingShiftCtrl`).
fn down_arg(s: &Rc<JavaStatics>, cf: &FrameRef, was: bool) -> Result<bool, Fail> {
    if let Object::Number(_) = cf.get(0) {
        return key_down(s, int_arg(cf, 0)?, was);
    }
    let name = super::exposed_core::key_name_arg(cf, 0)?;
    named_down(s, name.as_deref(), was)
}

/// GameKeyboard.isKeyDown(String) for the session itself
pub(super) fn binding_down(s: &Rc<JavaStatics>, name: &str) -> bool {
    named_down(s, Some(name), false).unwrap_or(false)
}

fn named_down(s: &Rc<JavaStatics>, name: Option<&str>, was: bool) -> Result<bool, Fail> {
    let (key, alt) = {
        let c = super::exposed_methods::core(s);
        let maps = c.key_maps.borrow();
        let b = maps.get_key_binding(name);
        if was {
            // wasKeyDown(String) reads both keys without the shift/ctrl check
            let (key, alt) = (b.key_value, b.alt_key);
            return Ok(key_down(s, key, true)? || key_down(s, alt, true)?);
        }
        let keyboard = s.state.keyboard.borrow();
        let raw = |k: i32| usize::try_from(k).is_ok_and(|k| keyboard.is_key_down(k));
        let mut mouse = s.state.mouse.borrow_mut();
        let invalid = maps
            .invalid_binding_shift_ctrl(&b, raw, |n| mouse.is_button_down_ui_check(n))
            .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
        if invalid {
            return Ok(false);
        }
        (b.key_value, b.alt_key)
    };
    Ok(key_down(s, key, false)? || key_down(s, alt, false)?)
}

fn any_down(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, keys: [i32; 2]) -> Result<i32, Fail> {
    want_args(n, false, 0)?;
    let b = key_down(s, keys[0], false)? || key_down(s, keys[1], false)?;
    ret_bool(cf, b)
}

/// The global functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // LuaManager.GlobalObject.isKeyDown(int | String | KeybindId): GameKeyboard.isKeyDown
        "isKeyDown" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = down_arg(s, cf, false)?;
            ret_bool(cf, b)
        },
        "wasKeyDown" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = down_arg(s, cf, true)?;
            ret_bool(cf, b)
        },
        // GameKeyboard.isKeyPressed: `isKeyDown(key) && !wasKeyDown(key)`
        "isKeyPressed" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = down_arg(s, cf, false)? && !down_arg(s, cf, true)?;
            ret_bool(cf, b)
        },
        "isShiftKeyDown" => |s, _, cf, n| any_down(s, cf, n, [42, 54]),
        "isCtrlKeyDown" => |s, _, cf, n| any_down(s, cf, n, [29, 157]),
        "isAltKeyDown" => |s, _, cf, n| any_down(s, cf, n, [56, 184]),
        "isMetaKeyDown" => |s, _, cf, n| any_down(s, cf, n, [219, 220]),
        // LuaManager.GlobalObject.isMouseButtonDown / isMouseButtonPressed: Mouse.isButtonDown / isButtonPressed (the
        // live desktop UI keeps its own buttons)
        "isMouseButtonDown" => |s, t, cf, n| {
            if s.state.ui_runtime.borrow().viewport.is_some() {
                if let Some(f) = super::ui_runtime::global_method("isMouseButtonDown") {
                    return f(s, t, cf, n);
                }
            }
            want_args(n, false, 1)?;
            let b = button_arg(cf)?;
            let v = s.state.mouse.borrow().is_button_down(b);
            ret_bool(cf, v)
        },
        "isMouseButtonPressed" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let b = button_arg(cf)?;
            let v = s.state.mouse.borrow().is_button_pressed(b);
            ret_bool(cf, v)
        },
        // LuaManager.GlobalObject.getGameSpeed: `UIManager.getSpeedControls().getCurrentGameSpeed()`, 0 without them
        "getGameSpeed" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let v = {
                let ui = super::exposed_ui::ui_manager(s).borrow();
                if ui.speed.exists {
                    ui.speed.current_speed
                } else {
                    0
                }
            };
            ret_int(cf, v)
        },
        // LuaManager.GlobalObject.getCheatTypes: CheatType.getList. PLACEHOLDER: an empty list (the enum is not made as
        // Lua values and no cheat is ever on)
        "getCheatTypes" => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, ud(Rc::new(ArrayListObject::default())))
        },
        "screenToIsoX" => |s, _, cf, n| {
            if let Some((c, x, y, z)) = camera_point(s, cf, n)? {
                let zoom = s.state.offscreen_buffer.borrow().zoom();
                return ret_float(cf, c.x_to_iso(x * zoom, y * zoom, z));
            }
            let (x, y) = screen_to_iso(s, cf, n)?;
            ret_float(cf, (x + 2.0f32 * y) / 128.0f32)
        },
        "screenToIsoY" => |s, _, cf, n| {
            if let Some((c, x, y, z)) = camera_point(s, cf, n)? {
                let zoom = s.state.offscreen_buffer.borrow().zoom();
                return ret_float(cf, c.y_to_iso(x * zoom, y * zoom, z));
            }
            let (x, y) = screen_to_iso(s, cf, n)?;
            ret_float(cf, (x - 2.0f32 * y) / -128.0f32)
        },
        // LuaManager.GlobalObject.isoToScreenX/Y; without a world scene there is no camera to answer with
        "isoToScreenX" => |s, _, cf, n| {
            let (c, x, y, _) = camera_point(s, cf, n)?.ok_or_else(npe)?;
            ret_float(cf, c.iso_to_screen_x(x, y))
        },
        "isoToScreenY" => |s, _, cf, n| {
            let (c, x, y, z) = camera_point(s, cf, n)?.ok_or_else(npe)?;
            ret_float(cf, c.iso_to_screen_y(x, y, z))
        },
        _ => return None,
    })
}

/// The camera of the scene's last frame and the arguments (player, x, y, z). One player: only camera 0 exists.
#[allow(clippy::type_complexity)]
fn camera_point(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    n: i32,
) -> Result<
    Option<(
        crate::zombie::iso::player_camera::PlayerCamera,
        f32,
        f32,
        f32,
    )>,
    Fail,
> {
    want_args(n, false, 4)?;
    let (x, y, z) = (float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
    let camera = s.state.camera.borrow().clone();
    Ok(camera
        .filter(|_| int_arg(cf, 0).is_ok_and(|p| p == 0))
        .map(|c| (c, x, y, z)))
}

/// LuaManager.GlobalObject.screenToIsoX/Y(player, x, y, z), the camera part: PlayerCamera.XToIso's `px`, `py` with the
/// 3 tiles a level folded in. PLACEHOLDER: the camera is centred on the player at zoom 1 (the world scene owns the
/// real one) until the scene has drawn a frame.
fn screen_to_iso(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32) -> Result<(f32, f32), Fail> {
    want_args(n, false, 4)?;
    let i = int_arg(cf, 0)?;
    let (x, y, z) = (float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
    let player = usize::try_from(i)
        .ok()
        .and_then(|i| s.state.iso_players.borrow().get(i).cloned().flatten());
    let Some(Object::Userdata(u)) = player else {
        return Err(npe());
    };
    let (px, py, pz) = {
        let p = u
            .as_any()
            .downcast_ref::<super::exposed_player::IsoPlayerObject>()
            .ok_or_else(npe)?;
        let p = p.player.borrow();
        let m = &p.character.moving;
        (m.x, m.y, m.z)
    };
    let (w, h) = super::exposed_methods::core_size(s);
    let dx = x - (w / 2) as f32 + (px - py) * 64.0f32;
    let dy = y - (h / 2) as f32 + (px + py) * 32.0f32;
    Ok((dx, dy + (z - pz) * 192.0f32))
}

/// A button index: outside `buttonDownStates` Java's ArrayIndexOutOfBoundsException.
fn button_arg(cf: &FrameRef) -> Result<usize, Fail> {
    let i = int_arg(cf, 0)?;
    usize::try_from(i).ok().filter(|i| *i < 8).ok_or_else(|| {
        Fail::Java(Throwable::Java {
            class: "java.lang.ArrayIndexOutOfBoundsException",
            message: Some(format!("Index {i} out of bounds for length 8")),
        })
    })
}
