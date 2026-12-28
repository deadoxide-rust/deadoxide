//! Global functions of LuaManager.GlobalObject the HUD and the inventory menus call: an item type's name, texture and
//! food (the evolved recipes' and the foraging menus' tooltips), the frame rate text, the mouse against the joypad.
use std::rc::Rc;

use super::exposed_client::static_args;
use super::exposed_inventory_item::try_get_texture;
use super::exposed_methods::{
    bool_arg, npe, ret, ret_bool, ret_str, string_arg, translator_get_text,
};
use super::exposer::{Fail, Imp, JavaStatics};
use super::instance_item::{normal_texture, texture_value};
use super::item_place::not_ported;
use crate::java;
use crate::java_formatter::FormatArg;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::inventory::inventory_item::ItemType;
use crate::zombie::inventory::item_picker_roll::{
    script_complex, script_int, script_item_type, script_str,
};
use crate::zombie::scripting::item::Item;

/// FPSTracking: the last five frames
#[derive(Default)]
pub struct FrameRate {
    last: [f64; 5],
    at: usize,
    average: f32,
}

impl FrameRate {
    /// zombie.FPSTracking.frameStep, with the frame's length in seconds
    pub fn frame_step(&mut self, seconds: f64) {
        if seconds <= 0.0 {
            return;
        }
        self.last[self.at] = 1.0 / seconds;
        self.at = (self.at + 1) % 5;
        // `averageFPS = (float)(averageFPS + lastFps[n])`, narrowed at each step
        let sum = self
            .last
            .iter()
            .fold(0.0f32, |sum, f| (f64::from(sum) + f) as f32);
        self.average = sum / 5.0;
    }
}

/// Runs `f` on the script `getItem(itemType)` finds; None without one
fn with_script<R>(
    s: &Rc<JavaStatics>,
    item_type: &str,
    f: impl FnOnce(&Item) -> Result<R, Fail>,
) -> Result<Option<R>, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    client
        .find_item(item_type)
        .and_then(|i| client.item(i))
        .map(f)
        .transpose()
}

/// Item.daysFresh of the script `getItem(itemType)` finds
pub(super) fn days_fresh(s: &Rc<JavaStatics>, item_type: &str) -> Result<Option<i32>, Fail> {
    with_script(s, item_type, |i| Ok(script_int(i, "daysFresh")))
}

/// Item.getDisplayName
fn display_name(i: &Item) -> String {
    script_str(i, "displayName")
        .filter(|v| !v.is_empty())
        .map_or_else(|| i.full_name(), str::to_string)
}

fn item_type(i: &Item) -> Result<ItemType, Fail> {
    script_item_type(i).map_err(|e| not_ported(&e))
}

/// LuaManager.GlobalObject.getItemTextureColor(item, null)
fn texture_color(s: &Rc<JavaStatics>, i: &Item) -> Result<String, Fail> {
    let Some(palettes) = script_complex(i, "palettes") else {
        return Ok(String::new());
    };
    let palettes = java::split_char(palettes, '/');
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let at = client
        .rand_standard
        .borrow_mut()
        .next(palettes.len() as i32);
    let start = script_str(i, "palettesStart").unwrap_or("");
    Ok(format!("_{}", palettes[at as usize].replace(start, "")))
}

pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // Translator.getItemNameFromFullType
        "getItemNameFromFullType" => |s, _, cf, n| {
            static_args(n, 1)?;
            let ty = string_arg(cf, 0)?.ok_or_else(npe)?;
            let display = with_script(s, &ty, |i| Ok(display_name(i)))?;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let v = client
                .translator
                .borrow_mut()
                .get_item_name_from_full_type(&ty, display)
                .map_err(|e| not_ported(&e))?;
            ret_str(cf, Some(&v))
        },
        "getItemName" => |s, _, cf, n| {
            static_args(n, 1)?;
            let ty = string_arg(cf, 0)?.ok_or_else(npe)?;
            let found = with_script(s, &ty, |i| {
                Ok((display_name(i), script_int(i, "vehicleType")))
            })?;
            let v = match found {
                None => ty,
                Some((name, vehicle)) if vehicle > 0 => {
                    let kind = translator_get_text(s, &format!("IGUI_VehicleType_{vehicle}"), &[])?;
                    let args = [FormatArg::Str(name), FormatArg::Str(kind)];
                    translator_get_text(s, "IGUI_ItemNameMechanicalType", &args)?
                }
                Some((name, _)) => name,
            };
            ret_str(cf, Some(&v))
        },
        "getItemFoodType" | "getItemEvolvedRecipeName" => {
            if name == "getItemFoodType" {
                |s, _, cf, n| {
                    static_args(n, 1)?;
                    let ty = string_arg(cf, 0)?.ok_or_else(npe)?;
                    let v =
                        with_script(
                            s,
                            &ty,
                            |i| Ok(script_str(i, "foodType").map(str::to_string)),
                        )?;
                    ret_str(cf, v.flatten().as_deref())
                }
            } else {
                |s, _, cf, n| {
                    static_args(n, 1)?;
                    let ty = string_arg(cf, 0)?.ok_or_else(npe)?;
                    let v = with_script(s, &ty, |i| {
                        Ok(script_str(i, "evolvedRecipeName").map(str::to_string))
                    })?;
                    ret_str(cf, v.flatten().as_deref())
                }
            }
        }
        "isItemFood" => |s, _, cf, n| {
            static_args(n, 1)?;
            let ty = string_arg(cf, 0)?.ok_or_else(npe)?;
            let v = with_script(s, &ty, |i| Ok(item_type(i)? == ItemType::Food))?;
            ret_bool(cf, v == Some(true))
        },
        "getItemTex" => |s, _, cf, n| {
            static_args(n, 1)?;
            let ty = string_arg(cf, 0)?.ok_or_else(npe)?;
            let texture = with_script(s, &ty, |i| {
                let icon = || script_complex(i, "icon").unwrap_or("None");
                match item_type(i)? {
                    ItemType::AlarmClockClothing | ItemType::Clothing => {
                        let color = texture_color(s, i)?;
                        let icon = icon().replace(".png", "");
                        try_get_texture(s, &format!("Item_{icon}{color}"))
                    }
                    ItemType::Container
                    | ItemType::Key
                    | ItemType::Radio
                    | ItemType::WeaponPart => try_get_texture(s, &format!("Item_{}", icon())),
                    _ => normal_texture(s, i),
                }
            })?;
            ret(cf, texture_value(s, texture.flatten().as_ref()))
        },
        "getAverageFPS" => |s, _, cf, n| {
            static_args(n, 0)?;
            let mut fps = s.state.frame_rate.borrow().average;
            let p = s.state.performance_settings.borrow();
            if !p.uncapped_fps {
                fps = fps.min(p.lock_fps as f32);
            }
            ret(cf, Object::Number(f64::from(fps.floor() as i32)))
        },
        // the times of the original's two threads (GameWindow.getUpdateTime, SpriteRenderer.getWaitTime,
        // RenderThread's): NOT PORTED, the port draws from one thread. Only the FPS text (K) shows them
        "getCPUTime" | "getGPUTime" | "getCPUWait" | "getGPUWait" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret(cf, Object::Number(0.0))
        },
        // AnimationPlayerRecorder, a debug recorder of the animations: NOT PORTED, never active
        "isAnimationRecorderActive" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_bool(cf, false)
        },
        "setAnimationRecorderActive" => |_, _, cf, n| {
            static_args(n, 1)?;
            bool_arg(cf, 0)?;
            Ok(0)
        },
        // WarManager.getWarNearest: the wars are the server's, there is none in single player
        "getWarNearest" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret(cf, Object::Nil)
        },
        // both bodies are empty in the original
        "screenZoomIn" | "screenZoomOut" => |_, _, _, n| {
            static_args(n, 0)?;
            Ok(0)
        },
        // IsoPlayer.players[id].setJoypadButtonsActive: read only with a joypad, and the port binds none
        "setPlayerButtonsActive" => |_, _, _, n| {
            static_args(n, 2)?;
            Ok(0)
        },
        // GameWindow.states.current == IngameState.instance
        "isIngameState" => |s, _, cf, n| {
            static_args(n, 0)?;
            ret_bool(cf, s.state.world_grid.borrow().is_some())
        },
        // no controller is plugged in, and canInviteFriends asks for a network client
        "isXBOXController" | "canInviteFriends" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_bool(cf, false)
        },
        // a network client's packet; the joypads' list is empty
        "scoreboardUpdate"
        | "activateJoypadOnSteamDeck"
        | "revertToKeyboardAndMouseFromMainMenu" => |_, _, _, n| {
            static_args(n, 0)?;
            Ok(0)
        },
        // sledgeDestroy: a network client's packet; activateSteamOverlayToWebPage: Steam's overlay is off
        "sledgeDestroy" | "activateSteamOverlayToWebPage" => |_, _, _, n| {
            static_args(n, 1)?;
            Ok(0)
        },
        // no joypad is bound (`getJoypadBind() == -1`) or activated in the port
        "wasMouseActiveMoreRecentlyThanJoypad" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_bool(cf, true)
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::FrameRate;

    #[test]
    fn five_frames_make_the_average() {
        let mut f = FrameRate::default();
        // the first frames count the empty places, as `lastFps` starts at zero
        f.frame_step(0.02);
        assert_eq!(f.average, 10.0);
        for _ in 0..5 {
            f.frame_step(0.02);
        }
        assert_eq!(f.average, 50.0);
        f.frame_step(0.0);
        assert_eq!(f.average, 50.0);
    }
}
