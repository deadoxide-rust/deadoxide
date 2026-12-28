//! zombie.core.Core's instance methods over its options (`CoreOptions`): the plain `getValue` / `setValue` wrappers
//! (generated, `exposed_core_accessors`) and the ones with their own body (colours, array options, derived values).
//! Same conventions as `exposed_methods`.
use std::rc::Rc;

use super::exposed_core_accessors::accessor;
use super::exposed_methods::{
    bool_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg, type_error, ud,
    want_args, with_this, ArrayListObject, CoreObject,
};
use super::exposer::{Fail, Imp, JavaObject, JavaStatics, Ret};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Throwable};
use crate::zombie::core::core_options::{Arg, Opt, SaveContext};
use crate::zombie::core::textures::color_info::ColorInfo;

/// `Core.getInstance().<field>.getValue()` of a boolean option
pub(super) fn bool_option(s: &Rc<JavaStatics>, field: &'static str) -> bool {
    let core = super::exposed_methods::core(s);
    let options = core.options.borrow();
    matches!(options.get(field), Opt::Bool(x) if x.value)
}

/// The generated getter of option field `field` (Java return type `ty`).
pub(super) fn get(
    _s: &Rc<JavaStatics>,
    cf: &FrameRef,
    n: i32,
    field: &'static str,
    ty: char,
) -> Ret {
    want_args(n, true, 0)?;
    with_this!(cf, CoreObject, c, {
        let options = c.options.borrow();
        match (ty, options.get(field)) {
            ('i', Opt::Int(x)) => ret_int(cf, x.value),
            ('z', Opt::Bool(x)) => ret_bool(cf, x.value),
            ('d', Opt::Double(x)) => ret(cf, Object::Number(x.value)),
            ('d', Opt::Int(x)) => ret(cf, Object::Number(f64::from(x.value))),
            ('f', Opt::Double(x)) => ret_float(cf, x.value as f32),
            ('f', Opt::Int(x)) => ret_float(cf, x.value as f32),
            ('s', Opt::Str(x)) => ret_str(cf, Some(&x.value)),
            _ => unreachable!("Core option {field} read as {ty}"),
        }
    })
}

/// The value of a boolean option field, for the port's own methods.
pub(super) fn option_bool(s: &Rc<JavaStatics>, field: &'static str) -> bool {
    let core =
        super::exposed_methods::singleton(s, super::exposer::class_named("zombie.core.Core"));
    let Object::Userdata(u) = &core else {
        return false;
    };
    let c = u.as_any().downcast_ref::<CoreObject>();
    c.is_some_and(|c| matches!(c.options.borrow().get(field), Opt::Bool(b) if b.value))
}

/// The generated setter of option field `field` (Java parameter type `ty`).
pub(super) fn set(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    n: i32,
    field: &'static str,
    ty: char,
) -> Ret {
    want_args(n, true, 1)?;
    with_this!(cf, CoreObject, c, {
        let mut log = Vec::new();
        {
            let mut options = c.options.borrow_mut();
            match (ty, options.get_mut(field)) {
                ('i', Opt::Int(x)) => {
                    let v = int_arg(cf, 1)?;
                    x.set_value(v, &mut log);
                }
                ('z', Opt::Bool(x)) => match cf.get(1) {
                    Object::Boolean(b) => x.value = b,
                    o => return Err(type_error("boolean", &o)),
                },
                ('d', Opt::Double(x)) => match cf.get(1) {
                    Object::Number(d) => x.set_value(d, &mut log),
                    o => return Err(type_error("double", &o)),
                },
                // a float parameter widened to the DoubleConfigOption's double
                ('f', Opt::Double(x)) => {
                    let v = super::exposed_methods::float_arg(cf, 1)?;
                    x.set_value(f64::from(v), &mut log);
                }
                ('s', Opt::Str(x)) => {
                    let v = string_arg(cf, 1)?;
                    x.set_value(v.as_deref(), &mut log);
                }
                _ => unreachable!("Core option {field} written as {ty}"),
            }
        }
        s.loader.borrow_mut().log.extend(log);
        Ok(0)
    })
}

/// The ColorInfo a Core colour setter takes.
fn color_arg(cf: &FrameRef, i: i32) -> Result<(f32, f32, f32, f32), Fail> {
    match cf.get(i) {
        Object::Nil => Err(npe()),
        Object::Userdata(u) => match u.as_any().downcast_ref::<ColorInfo>() {
            Some(c) => Ok((c.r.get(), c.g.get(), c.b.get(), c.a.get())),
            None => Err(type_error("ColorInfo", &Object::Userdata(u))),
        },
        o => Err(type_error("ColorInfo", &o)),
    }
}

/// Core.setOptionSoundVolume and the like: the option, then SoundManager's volume (`v / 10.0F`)
fn set_volume(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, field: &'static str) -> Ret {
    let r = set(s, cf, n, field, 'i')?;
    let volume = int_arg(cf, 1)? as f32 / 10.0;
    if let Some(h) = s.state.audio.borrow().as_ref() {
        let mut a = h.system.borrow_mut();
        match field {
            "optionSoundVolume" => a.set_sound_volume(volume),
            "optionMusicVolume" => a.set_music_volume(volume),
            _ => a.set_vehicle_engine_volume(volume),
        }
    }
    Ok(r)
}

/// `Core.getXxxColor`: `option.getValueAsColorInfo(this.xxxColor)`, the Core's own ColorInfo returned.
fn get_color(
    cf: &FrameRef,
    n: i32,
    field: &'static str,
    pick: fn(&CoreObject) -> &Rc<ColorInfo>,
) -> Ret {
    want_args(n, true, 0)?;
    with_this!(cf, CoreObject, c, {
        c.options
            .borrow()
            .get(field)
            .array_value()
            .value_as_color_info(pick(c));
        ret(cf, ud(pick(c).clone()))
    })
}

/// `Core.setXxxColor(ColorInfo)`: `option.setValueVarArgs((double)r, (double)g, (double)b)`, then
/// `this.xxxColor.set(colorInfo)`.
fn set_color(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    n: i32,
    field: &'static str,
    pick: fn(&CoreObject) -> &Rc<ColorInfo>,
) -> Ret {
    want_args(n, true, 1)?;
    with_this!(cf, CoreObject, c, {
        let (r, g, b, a) = color_arg(cf, 1)?;
        let mut log = Vec::new();
        c.options
            .borrow_mut()
            .get_mut(field)
            .array_mut()
            .set_value_var_args(
                &[
                    Arg::Double(f64::from(r)),
                    Arg::Double(f64::from(g)),
                    Arg::Double(f64::from(b)),
                ],
                &mut log,
            );
        s.loader.borrow_mut().log.extend(log);
        pick(c).set(r, g, b, a);
        Ok(0)
    })
}

/// The Lua-exposed instance methods of Core over its options.
/// Core.getMpTextColor: a random colour from Rand (the startup's RandStandard, r, g, b drawn in that order) the first
/// time, kept in mpTextColor and the option; then getValueAsColorInfo(mpTextColor).
pub(super) fn mp_text_color(s: &Rc<JavaStatics>) -> Result<Rc<ColorInfo>, Fail> {
    let c = super::exposed_methods::core(s);
    if c.mp_text_color.borrow().is_none() {
        let Some(client) = s.state.client.borrow().clone() else {
            return Err(Fail::Lua(Throwable::runtime(
                "not ported: zombie.core.Core.getMpTextColor without a client startup",
            )));
        };
        let mut rand = client.rand_standard.borrow_mut();
        let r = (rand.next(135) + 120) as f32 / 255.0;
        let g = (rand.next(135) + 120) as f32 / 255.0;
        let b = (rand.next(135) + 120) as f32 / 255.0;
        let color = Rc::new(ColorInfo::new(r, g, b, 1.0));
        let mut log = Vec::new();
        c.options
            .borrow_mut()
            .get_mut("optionMpTextColor")
            .array_mut()
            .set_value_var_args(
                &[
                    Arg::Double(f64::from(color.r.get())),
                    Arg::Double(f64::from(color.g.get())),
                    Arg::Double(f64::from(color.b.get())),
                ],
                &mut log,
            );
        s.loader.borrow_mut().log.extend(log);
        *c.mp_text_color.borrow_mut() = Some(color);
    }
    let Some(color) = c.mp_text_color.borrow().clone() else {
        return Err(npe());
    };
    c.options
        .borrow()
        .get("optionMpTextColor")
        .array_value()
        .value_as_color_info(&color);
    Ok(color)
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != "zombie.core.Core" {
        return None;
    }
    if let Some(f) = accessor(name) {
        return Some(f);
    }
    Some(match name {
        "getMpTextColor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let color = mp_text_color(s)?;
            ret(cf, ud(color))
        },
        "getObjectHighlitedColor" => |_, _, cf, n| {
            get_color(cf, n, "optionObjectHighlightColor", |c| {
                &c.object_highlited_color
            })
        },
        "setObjectHighlitedColor" => |s, _, cf, n| {
            set_color(s, cf, n, "optionObjectHighlightColor", |c| {
                &c.object_highlited_color
            })
        },
        "getWorldItemHighlightColor" => |_, _, cf, n| {
            get_color(cf, n, "optionWorldItemHighlightColor", |c| {
                &c.world_item_highlight_color
            })
        },
        "setWorldItemHighlightColor" => |s, _, cf, n| {
            set_color(s, cf, n, "optionWorldItemHighlightColor", |c| {
                &c.world_item_highlight_color
            })
        },
        "getGoodHighlitedColor" => |_, _, cf, n| {
            get_color(cf, n, "optionGoodHighlightColor", |c| {
                &c.good_highlited_color
            })
        },
        "setGoodHighlitedColor" => |s, _, cf, n| {
            set_color(s, cf, n, "optionGoodHighlightColor", |c| {
                &c.good_highlited_color
            })
        },
        "getBadHighlitedColor" => {
            |_, _, cf, n| get_color(cf, n, "optionBadHighlightColor", |c| &c.bad_highlited_color)
        }
        "setBadHighlitedColor" => |s, _, cf, n| {
            set_color(s, cf, n, "optionBadHighlightColor", |c| {
                &c.bad_highlited_color
            })
        },
        "getTargetColor" => {
            |_, _, cf, n| get_color(cf, n, "optionTargetColor", |c| &c.target_color)
        }
        "setTargetColor" => {
            |s, _, cf, n| set_color(s, cf, n, "optionTargetColor", |c| &c.target_color)
        }
        "getNoTargetColor" => {
            |_, _, cf, n| get_color(cf, n, "optionNoTargetColor", |c| &c.no_target_color)
        }
        "setNoTargetColor" => {
            |s, _, cf, n| set_color(s, cf, n, "optionNoTargetColor", |c| &c.no_target_color)
        }
        // Core.allowOptionTextureCompression: `RenderThread.invokeQueryOnRenderContext(..)` with no render thread (it
        // spins until `isInitialized`, which never becomes true headless) returns false; so does the option getter
        // (`allow && value`).
        "allowOptionTextureCompression" | "getOptionTextureCompression" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, false)
        },
        // Core.getOptionUsePhysicsHitReaction: `!GameClient.client && !GameServer.server ? option : false`; neither
        // is set in the client
        "getOptionUsePhysicsHitReaction" => {
            |s, _, cf, n| get(s, cf, n, "optionUsePhysicsHitReaction", 'z')
        }
        // Core.getDebug (an instance method): the static `debug`
        "getDebug" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, s.debug)
        },
        // Core.isSelectingAll / setIsSelectingAll: `isSelectingAll`
        "isSelectingAll" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, CoreObject, c, ret_bool(cf, c.is_selecting_all.get()))
        },
        "setIsSelectingAll" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            with_this!(cf, CoreObject, c, {
                c.is_selecting_all.set(bool_arg(cf, 1)?);
                Ok(0)
            })
        },
        "isAzerty" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, CoreObject, c, ret_bool(cf, c.is_azerty.get()))
        },
        "setAzerty" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            with_this!(cf, CoreObject, c, {
                c.is_azerty.set(bool_arg(cf, 1)?);
                Ok(0)
            })
        },
        "getPerfSkyboxOnLoad" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, CoreObject, c, ret_int(cf, c.i_perf_skybox.get()))
        },
        "getPerfReflectionsOnLoad" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, CoreObject, c, ret_bool(cf, c.perf_reflections.get()))
        },
        "getPerfPuddlesOnLoad" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, CoreObject, c, ret_int(cf, c.i_perf_puddles.get()))
        },
        // Core.getOptionVoiceRecordDevice: `Core.soundDisabled` (this headless client is the `-nosound` one) gives 0
        "getOptionVoiceRecordDevice" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, 0)
        },
        // Core.getDefaultZoomLevels: `offscreenBuffer.getDefaultZoomLevels()`, Math.round(level * 100.0F) of
        // zoomLevelsDefault
        "getDefaultZoomLevels" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let levels = [2.5f32, 2.25, 2.0, 1.75, 1.5, 1.25, 1.0, 0.75, 0.5, 0.25];
            let items = levels
                .iter()
                .map(|l| Object::Number(f64::from(crate::java::math_round_f32(l * 100.0))))
                .collect();
            ret(
                cf,
                ud(Rc::new(ArrayListObject(std::cell::RefCell::new(items)))),
            )
        },
        // Core.getOptionSingleContextMenu / getAutoZoom: `((BooleanConfigOption)option.getElement(playerIndex)).getValue()`
        "getOptionSingleContextMenu" => {
            |_, _, cf, n| array_element_get(cf, n, "optionSingleContextMenu")
        }
        "getAutoZoom" => |_, _, cf, n| array_element_get(cf, n, "autoZoom"),
        "setOptionSingleContextMenu" => {
            |_, _, cf, n| array_element_set(cf, n, "optionSingleContextMenu")
        }
        // Core.reinitKeyMaps
        "reinitKeyMaps" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, CoreObject, c, {
                c.key_maps.borrow_mut().reinit();
                Ok(0)
            })
        },
        // Core.getKey(String | KeybindId): `getKeyBinding(keyName).keyValue()`
        "getKey" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            with_this!(cf, CoreObject, c, {
                let name = key_name_arg(cf, 1)?;
                let binding = c.key_maps.borrow().get_key_binding(name.as_deref());
                ret_int(cf, binding.key_value)
            })
        },
        // Core.isKey(String | KeybindId, Integer key): see KeyMaps::is_key. GameKeyboard.isKeyDownRaw reads `down`
        // (false before the first GameKeyboard.update); a binding to a mouse button reads Mouse.isButtonDownUICheck.
        // A nil key unboxes to Java's NullPointerException when the binding is valid.
        "isKey" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            with_this!(cf, CoreObject, c, {
                let name = key_name_arg(cf, 1)?;
                let key = match cf.get(2) {
                    Object::Nil => None,
                    _ => Some(int_arg(cf, 2)?),
                };
                let keyboard = s.state.keyboard.borrow();
                let raw = |k: i32| {
                    keyboard
                        .down
                        .as_ref()
                        .and_then(|d| d.get(usize::try_from(k).ok()?).copied())
                        .unwrap_or(false)
                };
                let maps = c.key_maps.borrow();
                let mut mouse = s.state.mouse.borrow_mut();
                let key_b = maps.get_key_binding(name.as_deref());
                let invalid = maps
                    .invalid_binding_shift_ctrl(&key_b, raw, |b| mouse.is_button_down_ui_check(b))
                    .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
                if invalid {
                    return ret_bool(cf, false);
                }
                let key = key.ok_or_else(npe)?;
                ret_bool(cf, key_b.key_value == key || key_b.alt_key == key)
            })
        },
        // Core.setOptionSoundVolume / setOptionMusicVolume / setOptionVehicleEngineVolume(int): the option's setValue,
        // then `SoundManager.instance.setXVolume(v / 10.0F)` when there is one (without sound the DummySoundManager,
        // whose setters do nothing)
        "setOptionSoundVolume" => |s, _, cf, n| set_volume(s, cf, n, "optionSoundVolume"),
        "setOptionMusicVolume" => |s, _, cf, n| set_volume(s, cf, n, "optionMusicVolume"),
        "setOptionVehicleEngineVolume" => {
            |s, _, cf, n| set_volume(s, cf, n, "optionVehicleEngineVolume")
        }
        // Core.setFramerate(index): `PerformanceSettings.instance.setFramerateUncapped(index == 1)`, then the lock for
        // the index (1 and 10: 60; other indices keep it)
        "setFramerate" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let index = int_arg(cf, 1)?;
            let mut p = s.state.performance_settings.borrow_mut();
            p.uncapped_fps = index == 1;
            let lock = match index {
                1 => 60,
                2 => 244,
                3 => 240,
                4 => 165,
                5 => 144,
                6 => 120,
                7 => 95,
                8 => 90,
                9 => 75,
                10 => 60,
                11 => 55,
                12 => 45,
                13 => 30,
                14 => 24,
                _ => p.lock_fps,
            };
            p.lock_fps = lock;
            Ok(0)
        },
        // Core.getMicVolumeIndicator: VoiceManager.instance.getMicVolumeIndicator, `fmodReceiveBuffer == null ? 0 :
        // loudness`; only VoiceInitClient / ResetRecSound / InitRecDeviceForTest allocate the buffer, and nothing on
        // the menu path calls them: 0
        // Core.getGameMode: `gameMode`
        "getGameMode" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.game.borrow().game_mode.clone();
            super::exposed_methods::ret(cf, super::exposed_spawn_select::game_mode_object(s, &v))
        },
        // Core.isChallenge / getChallengeID: the field `isChallenge` and the static `challengeId`
        "isChallenge" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.game.borrow().challenge;
            super::exposed_methods::ret_bool(cf, v)
        },
        "getChallengeID" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.game.borrow().challenge_id.clone();
            super::exposed_methods::ret_str(cf, v.as_deref())
        },
        "getMicVolumeIndicator" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, 0)
        },
        // Core.getMicVolumeError: VoiceManager.instance.getMicVolumeError, `fmodReceiveBuffer == null ? true : ...`;
        // the buffer is null on the menu path (see getMicVolumeIndicator)
        "getMicVolumeError" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, true)
        },
        // Core.getServerVOIPEnable: VoiceManager's static `serverVOIPEnable = true`, set again only by a server's
        // voice config (VoiceConnectAccept, InitVMServer)
        "getServerVOIPEnable" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, true)
        },
        // Core.setTestingMicrophone(bool): VoiceManager.instance.setTestingMicrophone, the flag (and a notify of the
        // voice thread's monitor, which no thread waits on here)
        "setTestingMicrophone" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let testing = match cf.get(1) {
                Object::Boolean(b) => b,
                o => return Err(type_error("boolean", &o)),
            };
            s.state.voice_testing_microphone.set(testing);
            Ok(0)
        },
        // Core.setOptionPrecipitationSpeedMultiplier(float): `optionPrecipitationSpeedMultiplier.setValue(f)`
        "setOptionPrecipitationSpeedMultiplier" => {
            |s, _, cf, n| set(s, cf, n, "optionPrecipitationSpeedMultiplier", 'f')
        }
        // Core.isModsPopupDone / setModsPopupDone: the field `modsPopupDone`
        "isModsPopupDone" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, CoreObject, c, ret_bool(cf, c.mods_popup_done.get()))
        },
        "setModsPopupDone" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            with_this!(cf, CoreObject, c, {
                c.mods_popup_done.set(bool_arg(cf, 1)?);
                Ok(0)
            })
        },
        // Core.getOptionModsEnabled / setOptionModsEnabled: the static `optionModsEnabled`
        "getOptionModsEnabled" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, CoreObject, c, ret_bool(cf, c.option_mods_enabled.get()))
        },
        "setOptionModsEnabled" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            with_this!(cf, CoreObject, c, {
                c.option_mods_enabled.set(bool_arg(cf, 1)?);
                Ok(0)
            })
        },
        // Core.getAltKey(String | KeybindId): `getKeyBinding(keyName).altKey()`
        "getAltKey" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            with_this!(cf, CoreObject, c, {
                let name = key_name_arg(cf, 1)?;
                let binding = c.key_maps.borrow().get_key_binding(name.as_deref());
                ret_int(cf, binding.alt_key)
            })
        },
        // Core.addKeyBinding(String | KeybindId, int key, int altKey, boolean shift, boolean ctrl, boolean alt)
        "addKeyBinding" => |_, _, cf, n| {
            want_args(n, true, 6)?;
            with_this!(cf, CoreObject, c, {
                let name = key_name_arg(cf, 1)?;
                let key = int_arg(cf, 2)?;
                let alt_key = int_arg(cf, 3)?;
                let shift = bool_arg(cf, 4)?;
                let ctrl = bool_arg(cf, 5)?;
                let alt = bool_arg(cf, 6)?;
                c.key_maps.borrow_mut().add_key_binding(
                    name.as_deref(),
                    key,
                    alt_key,
                    shift,
                    ctrl,
                    alt,
                );
                Ok(0)
            })
        },
        // Core.getOptionOnStartup(name): `optionsOnStartup.get(name)` (null when absent)
        "getOptionOnStartup" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            with_this!(cf, CoreObject, c, {
                let name = string_arg(cf, 1)?;
                let v = c.options_on_startup.borrow().get(&name).cloned();
                ret(cf, v.unwrap_or(Object::Nil))
            })
        },
        // Core.setOptionOnStartup(name, value): `optionsOnStartup.put(name, value)`
        "setOptionOnStartup" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            with_this!(cf, CoreObject, c, {
                let name = string_arg(cf, 1)?;
                c.options_on_startup.borrow_mut().insert(name, cf.get(2));
                Ok(0)
            })
        },
        // Core.setOptionGamepadBindingPreset / setOptionControllerButtonStyle: the option's setValue. NOT PORTED: the
        // options' change listeners (onOptionGamepadBindingPresetChanged / onOptionControllerButtonStyleChanged, a Lua
        // event when the value changes)
        "setOptionGamepadBindingPreset" => {
            |s, _, cf, n| set(s, cf, n, "optionGamepadBindingPreset", 's')
        }
        "setOptionControllerButtonStyle" => {
            |s, _, cf, n| set(s, cf, n, "optionControllerButtonStyle", 'i')
        }
        // Core.setOptionChatFadeTime / setOptionMaxChatOpaque / setOptionMinChatOpaque: the float widened to the
        // DoubleConfigOption
        "setOptionChatFadeTime" => |s, _, cf, n| set(s, cf, n, "optionChatFadeTime", 'f'),
        "setOptionMaxChatOpaque" => |s, _, cf, n| set(s, cf, n, "optionMaxChatOpaque", 'f'),
        "setOptionMinChatOpaque" => |s, _, cf, n| set(s, cf, n, "optionMinChatOpaque", 'f'),
        // Core.setOptionCodeFontSize: the option; `TextManager.currentCodeFont` NOT PORTED (no code font drawn in the
        // menu)
        "setOptionCodeFontSize" => |s, _, cf, n| set(s, cf, n, "optionCodeFontSize", 's'),
        // Core.setOptionActiveController(index, active): nothing unless `0 <= index < GameInput.getControllerCount()`;
        // the port sees no controllers (GLFW joysticks NOT PORTED), so nothing
        "setOptionActiveController" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let _ = (int_arg(cf, 1)?, bool_arg(cf, 2)?);
            with_this!(cf, CoreObject, _c, Ok(0))
        },
        // Core.getOptionActiveController(guid): JoypadManager.instance.activeControllerGuids.contains(guid) (empty: no
        // controllers, see setOptionActiveController)
        "getOptionActiveController" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let _ = string_arg(cf, 1)?;
            with_this!(cf, CoreObject, _c, ret_bool(cf, false))
        },
        // Core.setDisplayCursor / isDisplayCursor: `displayCursor` (true)
        "setDisplayCursor" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            with_this!(cf, CoreObject, c, {
                c.display_cursor.set(b);
                Ok(0)
            })
        },
        "isDisplayCursor" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, CoreObject, c, ret_bool(cf, c.display_cursor.get()))
        },
        // Core.setOptionVSync: the option, then `Display.setVSyncEnabled(sync)` on the render thread (NOT PORTED: the
        // window client presents with FIFO either way)
        "setOptionVSync" => |s, _, cf, n| set(s, cf, n, "optionVsync", 'z'),
        // Core.setOptionTieredZombieUpdates: the option, then MovingObjectUpdateScheduler.instance.setEnabled (NOT
        // PORTED: no scheduler in the menu)
        "setOptionTieredZombieUpdates" => {
            |s, _, cf, n| set(s, cf, n, "optionTieredZombieUpdates", 'z')
        }
        // Core.setOptionUIFBO: the option; `UIManager.useUiFbo` only changes in the IngameState
        "setOptionUIFBO" => |s, _, cf, n| set(s, cf, n, "optionUiFbo", 'z'),
        // Core.setOptionTooltipFont: the option, then ObjectTooltip.checkFont
        "setOptionTooltipFont" => |s, _, cf, n| {
            let r = set(s, cf, n, "optionTooltipFont", 's')?;
            super::object_tooltip::check_font(s)?;
            Ok(r)
        },
        // Core.setOptionScreenFilter: `optionScreenFilter.parse(value == null ? "" : value)`; `screenFilter` (GL_LINEAR
        // for "linear", else GL_NEAREST) is NOT PORTED (getScreenFilter is not exposed by the port yet)
        "setOptionScreenFilter" => |s, _, cf, n| zoom_levels_set(s, cf, n, "optionScreenFilter"),
        // Core.setOptionVoiceEnable(option): setOptionVoiceEnable(option, true): the option when it changes, then
        // VoiceManager.VoiceRestartClient (NOT PORTED: no voice chat)
        "setOptionVoiceEnable" => |s, _, cf, n| set(s, cf, n, "optionVoiceEnable", 'z'),
        // Core.setOptionVoiceMode / VADMode / AGCMode / VolumeMic / VolumePlayers: the option, then the
        // VoiceManager.instance setter (NOT PORTED: no voice chat)
        "setOptionVoiceMode" => |s, _, cf, n| set(s, cf, n, "optionVoiceMode", 'i'),
        "setOptionVoiceVADMode" => |s, _, cf, n| set(s, cf, n, "optionVoiceVadMode", 'i'),
        "setOptionVoiceAGCMode" => |s, _, cf, n| set(s, cf, n, "optionVoiceAgcMode", 'i'),
        "setOptionVoiceVolumeMic" => |s, _, cf, n| set(s, cf, n, "optionVoiceVolumeMic", 'i'),
        "setOptionVoiceVolumePlayers" => {
            |s, _, cf, n| set(s, cf, n, "optionVoiceVolumePlayers", 'i')
        }
        // Core.setOptionVoiceRecordDevice: nothing while VoiceManager.voipDisabled (no voice chat in the port: the
        // FMOD record driver lookup is NOT PORTED)
        "setOptionVoiceRecordDevice" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let _ = int_arg(cf, 1)?;
            with_this!(cf, CoreObject, _c, Ok(0))
        },
        // Core.setAutoZoom(playerIndex, auto): the `autoZoom` element; `offscreenBuffer.autoZoom[playerIndex]` NOT
        // PORTED (no offscreen buffer in the menu)
        "setAutoZoom" => |_, _, cf, n| array_element_set(cf, n, "autoZoom"),
        // Core.setMpTextColor: `mpTextColor` (a copy of the ColorInfo: the port keeps no shared reference to Lua's
        // object) and `optionMpTextColor.setValueVarArgs(r, g, b)`
        "setMpTextColor" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            with_this!(cf, CoreObject, c, {
                let (r, g, b, a) = color_arg(cf, 1)?;
                *c.mp_text_color.borrow_mut() = Some(Rc::new(ColorInfo::new(r, g, b, a)));
                let mut log = Vec::new();
                c.options
                    .borrow_mut()
                    .get_mut("optionMpTextColor")
                    .array_mut()
                    .set_value_var_args(
                        &[
                            Arg::Double(f64::from(r)),
                            Arg::Double(f64::from(g)),
                            Arg::Double(f64::from(b)),
                        ],
                        &mut log,
                    );
                s.loader.borrow_mut().log.extend(log);
                Ok(0)
            })
        },
        // Core.DelayResetLua(activeMods, reason): kept for Core.CheckDelayResetLua, which the client's frame does by
        // booting the session again. Core.ResetLua(activeMods, reason) does it at once in the original, the script that
        // called it running on in the old Lua state; here the reset waits for the end of the frame, and what the old
        // script still asked for (a change to the loading screen) is dropped with it: OnResetLua's handler asks again in
        // the new state (MainScreen.onResetLua, "continueSave")
        "DelayResetLua" | "ResetLua" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            with_this!(cf, CoreObject, c, {
                let mods = string_arg(cf, 1)?;
                let reason = string_arg(cf, 2)?;
                *c.delay_reset_lua.borrow_mut() = Some((mods, reason));
                Ok(0)
            })
        },
        // Core.getZoom(playerIndex) .. isZoomEnabled: offscreenBuffer (`Core.width > Core.initialWidth`, a window made
        // larger than it started, is NOT PORTED in getDisplayZoom)
        "getZoom" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            int_arg(cf, 1)?;
            ret_float(cf, s.state.offscreen_buffer.borrow().zoom() * 1.0)
        },
        "getNextZoom" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            int_arg(cf, 1)?;
            let del = int_arg(cf, 2)?;
            ret_float(cf, s.state.offscreen_buffer.borrow().next_zoom(del))
        },
        "getMinZoom" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, s.state.offscreen_buffer.borrow().min_zoom() * 1.0)
        },
        "getMaxZoom" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, s.state.offscreen_buffer.borrow().max_zoom() * 1.0)
        },
        "isZoomEnabled" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, s.state.offscreen_buffer.borrow().zoom_enabled)
        },
        "doZoomScroll" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            int_arg(cf, 1)?;
            let del = int_arg(cf, 2)?;
            do_zoom_scroll(s, del);
            Ok(0)
        },
        // Core.zoomLevelsChanged, zoomOptionChanged(inGame): the camera's zoom takes the option's value. The world
        // scene owns it (MultiTextureFBO2) and reads the options every frame.
        "zoomLevelsChanged" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, CoreObject, _c, Ok(0))
        },
        "zoomOptionChanged" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            bool_arg(cf, 1)?;
            with_this!(cf, CoreObject, _c, Ok(0))
        },
        // Core.setResolutionAndFullScreen: isUseGameViewport() is false (Core.debug is off), so
        // `setDisplayMode(w, h, fullScreen)` then `setScreenSize(Display.getWidth(), Display.getHeight())`
        "setResolutionAndFullScreen" => |s, thread, cf, n| {
            want_args(n, true, 3)?;
            let (w, h, full) = (int_arg(cf, 1)?, int_arg(cf, 2)?, bool_arg(cf, 3)?);
            with_this!(cf, CoreObject, c, {
                let mut log = Vec::new();
                super::exposed_methods::set_display_mode(c, w, h, full, &mut log);
                let shown = c.display.current.get();
                log.extend(super::exposed_methods::set_screen_size(
                    s,
                    thread,
                    shown.width,
                    shown.height,
                ));
                c.display.log.borrow_mut().extend(log);
                Ok(0)
            })
        },
        // Core.setScreenSize
        "setScreenSize" => |s, thread, cf, n| {
            want_args(n, true, 2)?;
            let (w, h) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            with_this!(cf, CoreObject, c, {
                let log = super::exposed_methods::set_screen_size(s, thread, w, h);
                c.display.log.borrow_mut().extend(log);
                Ok(0)
            })
        },
        // Core.saveOptions: `<cache>/options.ini` (ConfigFile.write)
        "saveOptions" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, CoreObject, c, {
                let path = std::path::Path::new(&s.cache_dir()?).join("options.ini");
                let ctx = SaveContext {
                    file_version: 8,
                    screen_width: c.width.get(),
                    screen_height: c.height.get(),
                    performance: &s.state.performance_settings.borrow(),
                    // the measurement host is macOS (os.name "Mac OS X")
                    os_x: cfg!(target_os = "macos"),
                    active_controller_guids: &[],
                };
                let mut log = Vec::new();
                c.options.borrow_mut().save_options(&ctx, &path, &mut log);
                s.loader.borrow_mut().log.extend(log);
                Ok(0)
            })
        },
        "getOptionZoomLevels2x" => |_, _, cf, n| zoom_levels_get(cf, n, "optionZoomLevels2x"),
        "setOptionZoomLevels2x" => |s, _, cf, n| zoom_levels_set(s, cf, n, "optionZoomLevels2x"),
        _ => return None,
    })
}

fn zoom_levels_get(cf: &FrameRef, n: i32, field: &'static str) -> Ret {
    want_args(n, true, 0)?;
    with_this!(cf, CoreObject, c, {
        let v = c.options.borrow().get(field).value_as_string();
        ret_str(cf, Some(&v))
    })
}

fn zoom_levels_set(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, field: &'static str) -> Ret {
    want_args(n, true, 1)?;
    with_this!(cf, CoreObject, c, {
        let levels = string_arg(cf, 1)?.unwrap_or_default();
        let mut log = Vec::new();
        c.options
            .borrow_mut()
            .get_mut(field)
            .parse(&levels, &mut log);
        s.loader.borrow_mut().log.extend(log);
        Ok(0)
    })
}

/// The key name a `String` / `KeybindId` overload takes: the string, or the KeybindId's id (`getId()`); None for nil.
pub(super) fn key_name_arg(cf: &FrameRef, i: i32) -> Result<Option<String>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::String(_) => string_arg(cf, i),
        Object::Userdata(u) => match u.as_any().downcast_ref::<JavaObject>() {
            Some(o) if o.class.name == "zombie.input.KeybindId" => Ok(Some(o.id.to_string())),
            _ => Err(type_error("String", &Object::Userdata(u))),
        },
        o => Err(type_error("String", &o)),
    }
}

/// `((BooleanConfigOption)option.getElement(playerIndex)).getValue()` of an array option.
fn array_element_get(cf: &FrameRef, n: i32, field: &'static str) -> Ret {
    want_args(n, true, 1)?;
    with_this!(cf, CoreObject, c, {
        let index = int_arg(cf, 1)?;
        let options = c.options.borrow();
        let a = options.get(field).array_value();
        match usize::try_from(index).ok().and_then(|i| a.value.get(i)) {
            Some(o) => ret_bool(cf, o.bool_value()),
            None => Err(index_out_of_bounds(index, a.value.len())),
        }
    })
}

/// `((BooleanConfigOption)option.getElement(playerIndex)).setValue(b)` of an array option.
fn array_element_set(cf: &FrameRef, n: i32, field: &'static str) -> Ret {
    want_args(n, true, 2)?;
    with_this!(cf, CoreObject, c, {
        let index = int_arg(cf, 1)?;
        let b = bool_arg(cf, 2)?;
        let mut options = c.options.borrow_mut();
        let a = options.get_mut(field).array_mut();
        let size = a.value.len();
        match usize::try_from(index).ok().and_then(|i| a.value.get_mut(i)) {
            Some(Opt::Bool(o)) => {
                o.value = b;
                Ok(0)
            }
            _ => Err(index_out_of_bounds(index, size)),
        }
    })
}

/// An `IndexOutOfBoundsException` of `ArrayList.get`.
pub(super) fn index_out_of_bounds(index: i32, size: usize) -> Fail {
    Fail::Java(Throwable::Java {
        class: "java.lang.IndexOutOfBoundsException",
        message: Some(format!("Index {index} out of bounds for length {size}")),
    })
}

/// zombie.core.Core.doZoomScroll (player 0): here, and in the scene that draws.
pub(super) fn do_zoom_scroll(s: &JavaStatics, del: i32) {
    s.state.offscreen_buffer.borrow_mut().do_zoom_scroll(del);
    let r = super::exposed_doors::WorldRequest::Zoom(del);
    s.state.world_requests.borrow_mut().push(r);
}
