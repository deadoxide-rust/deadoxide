//! zombie.entity.components.spriteconfig.SpriteOverlayConfig: what a workbench's tiles show on top (the hides on a
//! rack), by style. The style is in the component's saved bytes.
//!
//! NOT PORTED: the style put on again as the object comes into the world, whose overlays are saved with their objects.
use crate::java_nio::ByteBuffer;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::entity::components::component_save::{
    load_overlay, save_overlay, SPRITE_OVERLAY_ID,
};
use crate::zombie::lua::container_follow::set_overlay_sprite;
use crate::zombie::lua::exposed_doors::map_object;
use crate::zombie::lua::exposed_methods::{ret, ret_bool, ret_str, string_arg, want_args};
use crate::zombie::lua::exposed_player::with_tables;
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::scripting::sprite_config::get_face_id_for_string;
use crate::zombie::scripting::sprite_overlay_config::SpriteOverlayConfigScript;

use super::entity::{all_multi_square, bad, me, saved, script_index, sprite_info};
use super::{as_list, scripts, Js, Value};

/// SpriteOverlayConfigKey.DEFAULT
pub(super) const DEFAULT: &str = "default";

fn with_script<R>(
    s: &Js,
    owner: &Value,
    f: impl FnOnce(&SpriteOverlayConfigScript, String) -> R,
) -> Result<Option<R>, Fail> {
    let Some(i) = script_index(s, map_object(owner)?)? else {
        return Ok(None);
    };
    let all = scripts(s)?;
    let e = &all.entities[i];
    let c = e.sprite_overlay_config.as_ref();
    Ok(c.map(|c| f(c, format!("{}.{}", e.module, e.name))))
}

/// SpriteOverlayConfig.getAvailableStyles
pub(super) fn available_styles(s: &Js, owner: &Value) -> Result<Vec<String>, Fail> {
    Ok(with_script(s, owner, |c, _| c.all_style_names.clone())?.unwrap_or_default())
}

fn applied(s: &Js, owner: &Value) -> Result<Option<String>, Fail> {
    let b = saved(s, map_object(owner)?, SPRITE_OVERLAY_ID)?;
    match b {
        Some(b) => load_overlay(&mut ByteBuffer::wrap(&b)).map_err(bad),
        None => Ok(None),
    }
}

/// SpriteOverlayConfig.setStyle, clearStyle (None)
pub(super) fn set_style(s: &Js, owner: &Value, style: Option<&str>) -> Result<(), Fail> {
    if saved(s, map_object(owner)?, SPRITE_OVERLAY_ID)?.is_none() {
        return Ok(());
    }
    if applied(s, owner)?.as_deref() == style {
        return Ok(());
    }
    let there = available_styles(s, owner)?;
    let style = style.filter(|v| there.iter().any(|a| a == v));
    let Some(name) = with_script(s, owner, |_, name| name)? else {
        return Ok(());
    };
    let bytes = with_tables(s, |_, t| Ok(save_overlay(&t.dictionary, &name, style)))?;
    map_object(owner)?.set_component_bytes(s, SPRITE_OVERLAY_ID, bytes)?;
    update_style(s, owner, style)
}

/// SpriteOverlayConfig.updateStyle
fn update_style(s: &Js, owner: &Value, style: Option<&str>) -> Result<(), Fail> {
    let Some(info) = sprite_info(s, map_object(owner)?)? else {
        return Ok(());
    };
    let face = get_face_id_for_string(&info.face.name);
    for o in all_multi_square(s, owner)?.1 {
        let Object::Userdata(u) = o else { continue };
        let o = map_object(&u)?;
        // minus the master offset, which is 0 for one tile alone
        let at = match sprite_info(s, o)? {
            Some(i) if i.face.is_multi_square() => i.tile.master_offset.map(|v| -v as usize),
            _ => [0; 3],
        };
        let name = with_script(s, owner, |c, _| {
            let f = c.all_styles.get(style?)?.faces.get(face?)?.as_ref()?;
            let tile = f.layers.get(at[2])?.get(at[1])?.get(at[0])?;
            tile.tile_name.clone()
        })?;
        set_overlay_sprite(s, o, name.flatten())?;
    }
    Ok(())
}

pub(super) fn method(name: &str) -> Option<Imp> {
    Some(match name {
        "getStyle" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = applied(s, &me(cf)?.owner)?;
            ret_str(cf, v.as_deref())
        },
        "setStyle" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            set_style(s, &me(cf)?.owner, v.as_deref())?;
            Ok(0)
        },
        "clearStyle" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            set_style(s, &me(cf)?.owner, None)?;
            Ok(0)
        },
        "hasStyle" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = applied(s, &me(cf)?.owner)?;
            ret_bool(cf, v.is_some())
        },
        "getAvailableStyles" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = available_styles(s, &me(cf)?.owner)?;
            ret(cf, as_list(v.iter().map(|v| Object::str(v)).collect()))
        },
        _ => return None,
    })
}
