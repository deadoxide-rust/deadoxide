//! What the crafting window asks of the character (IsoGameCharacter, IsoPlayer) and of ScriptManager.
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::lua::exposed_methods::{
    bool_arg, npe, ret, ret_bool, string_arg_nn, type_error, want_args,
};
use crate::zombie::lua::exposed_player::{
    can_use_as_generic_crafting_surface, has_trait, MapObjectObject,
};
use crate::zombie::lua::exposer::Imp;
use crate::zombie::lua::timed_action::character_arg;
use std::rc::Rc;

use super::script_objects::{recipe_arg, recipe_info, recipe_object};
use super::{as_list, manager, scripts};

/// The methods of a player that only the crafting reads.
pub fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGameCharacter.isRecipeKnown (CraftRecipe | String [, ignoreSandbox]). ScriptManager.getRecipe finds
        // nothing: the game has no `recipe` script
        "isRecipeKnown" => |s, _, cf, n| {
            if n != 2 {
                want_args(n, true, 2)?;
            }
            let ignore_sandbox = n == 3 && bool_arg(cf, 2)?;
            let p = character_arg(cf, 0)?;
            if let Object::String(_) = cf.get(1) {
                let name = string_arg_nn(cf, 1)?;
                let sandbox = crate::zombie::lua::new_game_player::see_not_learnt_recipe(s);
                let player = p.player.borrow();
                let c = &player.character;
                let known = !ignore_sandbox && sandbox
                    || c.cheats.is_set("KnowAllRecipes")
                    || c.known_recipes.contains(&name);
                return ret_bool(cf, known);
            }
            let r = recipe_info(s, recipe_arg(cf, 1)?.ok_or_else(npe)?)?;
            ret_bool(cf, manager::is_recipe_known(s, &p, &r, ignore_sandbox)?)
        },
        "isKnowAllRecipes" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = character_arg(cf, 0)?;
            let v = p.player.borrow().character.cheats.is_set("KnowAllRecipes");
            ret_bool(cf, v)
        },
        "isBuildCheat" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = character_arg(cf, 0)?;
            let v = p.player.borrow().character.cheats.is_set("Build");
            ret_bool(cf, v)
        },
        // IsoGameCharacter.hasAwkwardHands: the gloves on the hands, or All Thumbs
        "hasAwkwardHands" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let p = character_arg(cf, 0)?;
            let gloves = match crate::zombie::lua::item_wear::worn_on(&p, "Hands")? {
                Some(g) => super::item_ops::item_has_tag(s, &g, "base:awkwardgloves")?,
                None => false,
            };
            ret_bool(cf, gloves || has_trait(&p, &["AllThumbs"]))
        },
        "tooDarkToRead" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, manager::too_dark_to_read(&*character_arg(cf, 0)?))
        },
        "canUseAsGenericCraftingSurface" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = character_arg(cf, 0)?;
            match cf.get(1) {
                Object::Nil => Err(npe()),
                Object::Userdata(u) => match u.as_any().downcast_ref::<MapObjectObject>() {
                    Some(o) => ret_bool(cf, can_use_as_generic_crafting_surface(s, &p, o)?),
                    // a moving object: its sprite has no surface
                    None => ret_bool(cf, false),
                },
                o => Err(type_error("IsoObject", &o)),
            }
        },
        _ => return None,
    })
}

/// ScriptManager.getCraftRecipe (then the recipe of the entity of that name) and getAllCraftRecipes
pub(super) fn script_manager_method(name: &str) -> Option<Imp> {
    Some(match name {
        // NOT PORTED: GameSoundScript's methods; the game's scripts only ask whether there is one
        "getGameSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg_nn(cf, 1)?;
            let scripts = scripts(s)?;
            let some = scripts.get_script(&scripts.sound_index(), &name).is_some();
            let v = Object::Userdata(Rc::new(super::super::exposer::JavaObject {
                class: &crate::se::krka::kahlua::vm::object::classes::OBJECT,
                id: "GameSoundScript",
            }));
            ret(cf, if some { v } else { Object::Nil })
        },
        "getCraftRecipe" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let scripts = scripts(s)?;
            let name = string_arg_nn(cf, 1)?;
            let found = scripts.get_script(&scripts.craft_recipe_index(), &name);
            let at = found.and_then(|full| {
                let mut all = scripts.craft_recipes.iter();
                all.position(|r| r.get_script_object_full_type() == full)
            });
            let of_entity = || {
                let plain = name.split_once('.').map_or(name.as_str(), |p| p.1);
                let e = scripts.entities.iter().find(|e| e.name == plain)?;
                e.craft_recipe
            };
            ret(cf, recipe_object(s, at.or_else(of_entity)))
        },
        "getAllCraftRecipes" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let count = scripts(s)?.craft_recipes.len();
            let all = (0..count).map(|i| recipe_object(s, Some(i)));
            ret(cf, as_list(all.collect()))
        },
        _ => return None,
    })
}
