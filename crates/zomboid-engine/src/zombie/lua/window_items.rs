//! What the menus ask of a character, a door and a container beyond the windows' own methods: turning to a place,
//! what is held or worn by name, the axe that fells a tree, and the side of a door a sheet hangs on.
use std::cell::RefCell;
use std::rc::Rc;

use super::container_search::{list_result, tag_arg};
use super::crafting::item_ops as ops;
use super::exposed_doors::{map_object, on, receiver, set_forward, sprite_edge, square_or_nil};
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{
    bool_arg, int_arg, npe, ret, ret_bool, ret_int, string_arg_nn, want_args, ArrayListObject,
};
use super::exposed_player::{mod_data, player_receiver, IsoPlayerObject};
use super::exposer::{Fail, Imp, JavaEnum, JavaStatics, Ret};
use super::fluid_container::FluidContainerObject;
use super::item_place::{hand, read_item};
use super::world_object::{BLOOD_PART, BLOOD_PARTS};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::inventory::item_picker_roll::{script_complex, script_int};
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::ObjectKind;

const BLOOD_TYPE: &str = "zombie.characterTextures.BloodClothingType";

/// HandWeapon.getTreeDamage: the script's, less for a blunt axe, but never under 1 for a weapon that can fell
pub(super) fn tree_damage(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<i32, Fail> {
    let damage = ops::script(s, u, |_, i| script_int(i, "treeDamage"))?;
    if damage < 1 {
        return Ok(0);
    }
    // InventoryItem.getSharpnessMultiplier reads the attribute itself, not getSharpness
    let multiplier = match ops::sharpness_attribute(u)? {
        Some(v) => (v + 1.0f32) / 2.0f32,
        None => 1.0,
    };
    Ok(((damage as f32 * multiplier) as i32).max(1))
}

/// getAddSheetSquare(character) of a door, a window (getSquareFacingCharacter) and a wall that takes a sheet: the
/// square on the character's side of the edge
fn add_sheet_square(s: &Rc<JavaStatics>, cf: &FrameRef) -> Ret {
    let u = receiver(cf)?;
    let m = map_object(&u)?;
    let Some(p) = super::crafting::manager::player_of(&cf.get(1))? else {
        return ret(cf, Object::Nil);
    };
    let (cx, cy) = {
        let m = &p.player.borrow().character.moving;
        (m.x.floor() as i32, m.y.floor() as i32)
    };
    let at = on(s, m, |q, o, g, t| {
        let edge = match &o.kind {
            ObjectKind::IsoDoor(d) => sprite_edge(o, d, t, false),
            _ if super::exposed_doors::north_of(o).ok_or_else(npe)? => D::N,
            _ => D::W,
        };
        let (x, y, z) = (q.x, q.y, q.z);
        let far = match edge {
            D::N if cy < y => (x, y - 1, z),
            D::S if cy > y => (x, y + 1, z),
            D::W if cx < x => (x - 1, y, z),
            D::E if cx > x => (x + 1, y, z),
            _ => return Ok(Some((x, y, z))),
        };
        Ok(g.get_grid_square(far.0, far.1, far.2).map(|_| far))
    })?;
    let v = square_or_nil(s, at);
    ret(cf, v)
}

/// The books a script added to getAlreadyReadBook's list, into the player that is saved
pub(super) fn follow_read_books(p: &IsoPlayerObject) {
    if let Some(list) = &*p.actions.read_books.borrow() {
        let list = list.0.borrow();
        let mut player = p.player.borrow_mut();
        if list.len() != player.already_read_book.len() {
            let text = |o: &Object| match o {
                Object::String(s) => Some(String::from_utf16_lossy(s)),
                _ => None,
            };
            player.already_read_book = list.iter().filter_map(text).collect();
        }
    }
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGameCharacter.facePosition(int, int): setForwardDirection of the way there
        "facePosition" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let p = player_receiver(cf)?;
            let (dx, dy) = {
                let m = &p.player.borrow().character.moving;
                (x as f32 - m.x, y as f32 - m.y)
            };
            set_forward(s, &p, dx, dy)?;
            Ok(0)
        },
        // IsoGameCharacter.hasEquipped: a type name in one of the hands, whatever the module before it
        "hasEquipped" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg_nn(cf, 1)?;
            let name = match name.split_once('.') {
                Some((_, t)) => t.split('.').next().unwrap_or(t).to_string(),
                None => name.to_string(),
            };
            let p = player_receiver(cf)?;
            for primary in [true, false] {
                if let Some(item) = hand(&p, primary)? {
                    let held = read_item(&item, |i| {
                        Ok(i.full_type.rsplit('.').next() == Some(name.as_str()))
                    })?;
                    if held {
                        return ret_bool(cf, true);
                    }
                }
            }
            ret_bool(cf, false)
        },
        // IsoPlayer.getAlreadyReadBook: the list itself, which ISReadABook adds to (see `follow_read_books`)
        "getAlreadyReadBook" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let mut list = p.actions.read_books.borrow_mut();
            let list = list.get_or_insert_with(|| {
                let v = p.player.borrow().already_read_book.clone();
                Rc::new(ArrayListObject(RefCell::new(
                    v.iter().map(|b| Object::str(b)).collect(),
                )))
            });
            ret(cf, Object::Userdata(list.clone()))
        },
        // IsoPlayer.isFavouriteRecipe(String | CraftRecipe)
        "isFavouriteRecipe" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let name = match cf.get(1) {
                Object::String(_) => cf.get(1),
                r => {
                    let class = "zombie.scripting.entity.components.crafting.CraftRecipe";
                    super::world_object::call(s, t, class, "getName", &[r])?
                }
            };
            let Object::String(name) = &name else {
                return Err(npe());
            };
            let key = super::crafting::favourite_mod_data_string(&String::from_utf16_lossy(name));
            let p = player_receiver(cf)?;
            let v =
                KahluaTableImpl::rawget(&mod_data(&p), &Object::str(&key)).map_err(Fail::Lua)?;
            ret_bool(cf, matches!(v, Object::Boolean(true)))
        },
        "isUnlimitedAmmo" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let v = p.player.borrow().character.cheats.is_set("UnlimitedAmmo");
            ret_bool(cf, v)
        },
        // IsoGameCharacter.hasWornTag
        "hasWornTag" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let tag = tag_arg(cf, 1)?;
            let me = cf.get(0);
            let class = "zombie.characters.IsoPlayer";
            let worn = super::world_object::call(s, t, class, "getWornItems", &[me])?;
            let class = "zombie.characters.WornItems.WornItems";
            let size = super::world_object::call(s, t, class, "size", std::slice::from_ref(&worn))?;
            let Object::Number(size) = size else {
                return Err(npe());
            };
            for i in 0..size as i32 {
                let args = [worn.clone(), Object::Number(f64::from(i))];
                let item = super::world_object::call(s, t, class, "getItemByIndex", &args)?;
                let Object::Userdata(item) = item else {
                    return Err(npe());
                };
                if ops::item_has_tag(s, &item, tag)? {
                    return ret_bool(cf, true);
                }
            }
            ret_bool(cf, false)
        },
        // IsoPlayer.removeAllAttachedAnimals: the port leads no animal (`attachedAnimals` is empty)
        "removeAllAttachedAnimals" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// BloodClothingType.getCoveredParts(list): each type's parts, one type after another
fn covered(s: &Rc<JavaStatics>, types: &Object) -> Result<Object, Fail> {
    use crate::zombie::inventory::runtime::clothing::{covered_parts, BloodClothingType};
    let Object::Userdata(u) = types else {
        return Ok(list_result(Vec::new()));
    };
    let list = u
        .as_any()
        .downcast_ref::<ArrayListObject>()
        .ok_or_else(npe)?;
    let types: Vec<_> = (list.0.borrow().iter())
        .map(|t| match t {
            Object::Userdata(t) => (t.as_any().downcast_ref::<JavaEnum>())
                .and_then(|t| BloodClothingType::from_str_name(t.name)),
            _ => None,
        })
        .collect();
    let parts = covered_parts(&types).map_err(|_| npe())?;
    let of = |p: &usize| s.field(BLOOD_PART, BLOOD_PARTS[*p]);
    Ok(list_result(parts.iter().map(of).collect()))
}

/// The class's static methods
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    // RecipeManager.getDismantleRecipeFor: looks among ScriptManager.getAllRecipes, the old `recipe` blocks, and no
    // script of 42.23 has one
    if (class, name) == ("zombie.inventory.RecipeManager", "getDismantleRecipeFor") {
        return Some(|_, _, cf, n| {
            super::exposed_client::static_args(n, 1)?;
            ret(cf, Object::Nil)
        });
    }
    if (class, name) != (BLOOD_TYPE, "getCoveredParts") {
        return None;
    }
    Some(|s, _, cf, n| {
        super::exposed_client::static_args(n, 1)?;
        let v = covered(s, &cf.get(0))?;
        ret(cf, v)
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if name == "getBloodClothingType" && class.starts_with("zombie.inventory.") {
        // the script's BloodLocation, a list without one too
        return Some(|s, _, cf, n| {
            want_args(n, true, 0)?;
            let names = ops::script(s, &item_arg(cf, 0)?, |_, i| {
                let v = script_complex(i, "bloodlocation").unwrap_or_default();
                let names = crate::java::split_char(v, ';')
                    .into_iter()
                    .map(crate::java::trim);
                names.map(str::to_string).collect::<Vec<_>>()
            })?;
            let types = names.iter().filter(|n| !n.is_empty());
            let types = types.map(|n| s.field(BLOOD_TYPE, n)).collect();
            ret(cf, list_result(types))
        });
    }
    Some(match (class, name) {
        ("zombie.characters.IsoPlayer", _) => return player_method(name),
        ("zombie.inventory.types.HandWeapon", "getTreeDamage") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = tree_damage(s, &item_arg(cf, 0)?)?;
            ret_int(cf, v)
        },
        // Literature.getCustomPages. shortcut: the pages as a list, not a map from 1; the scripts only ask its size
        ("zombie.inventory.types.Literature", "getCustomPages") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let pages = read_item(&item_arg(cf, 0)?, |i| match &i.kind {
                ItemKind::Literature(l) => Ok(l.custom_pages.clone()),
                _ => Err(npe()),
            })?;
            let pages = pages.unwrap_or_else(|| vec![String::new()]);
            ret(
                cf,
                list_result(pages.iter().map(|p| Object::str(p)).collect()),
            )
        },
        // ItemContainer.requestSync, requestServerItemsForContainer: packets of a network client
        ("zombie.inventory.ItemContainer", "requestSync" | "requestServerItemsForContainer") => {
            |_, _, _, n| {
                want_args(n, true, 0)?;
                Ok(0)
            }
        }
        (
            "zombie.iso.objects.IsoDoor"
            | "zombie.iso.objects.IsoWindow"
            | "zombie.iso.objects.IsoThumpable",
            "getAddSheetSquare",
        ) => |s, _, cf, n| {
            want_args(n, true, 1)?;
            add_sheet_square(s, cf)
        },
        // IsoDoor.setHaveKey: the field only answers haveKey(), which no script calls; its sync is a packet
        ("zombie.iso.objects.IsoDoor", "setHaveKey") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            receiver(cf)?;
            bool_arg(cf, 1)?;
            Ok(0)
        },
        // Component.getGameEntity: the item or the object the container belongs to
        ("zombie.entity.components.fluids.FluidContainer", "getGameEntity") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let f = u.as_any().downcast_ref::<FluidContainerObject>();
            let item = f.ok_or_else(npe)?.item.clone();
            if item.as_any().is::<super::fluid_container::LooseFluid>() {
                return ret(cf, Object::Nil);
            }
            ret(cf, Object::Userdata(item))
        },
        _ => return None,
    })
}
