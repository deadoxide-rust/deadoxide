//! What ISInventoryTransferAction and ISTransferAction call to move an item between the containers of the character:
//! the checks of the item, the containers and the squares around (`hasOpenFlame` of the smoking action looks at the
//! same squares). NOT PORTED: a container of the map's animation position. Its overlay sprite is in `container_follow`,
//! the floor in `floor_items`.
use std::rc::Rc;

use super::container_items::{inside_bag_at, on_ground_at};
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{
    float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_str, string_arg, type_error, want_args,
};
use super::exposed_player::{
    floor_weight, square_arg, square_xyz, with_tables, CellSquares, IsoPlayerObject,
    MapObjectObject,
};
use super::exposer::{Fail, Imp, JavaEnum, JavaStatics};
use super::item_place::{chain_contains_containing_item, not_ported, read_item, write_container};
use super::item_state::set;
use super::timed_action::character_arg;
use super::world_init_host::ChunkTables;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::body_damage::metabolics::Metabolics;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_directions::VALUES as DIRECTIONS;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

/// Runs `f` on the receiver square.
fn on_square<R>(
    s: &JavaStatics,
    cf: &FrameRef,
    f: impl FnOnce(&IsoGridSquare, &CellSquares, &ChunkTables) -> R,
) -> Result<R, Fail> {
    let (x, y, z) = square_xyz(cf)?;
    with_tables(s, |g, t| {
        Ok(f(g.get_grid_square(x, y, z).ok_or_else(npe)?, g, t))
    })
}

/// Runs `f` on the receiver square and the square of argument 1.
fn on_squares(
    s: &JavaStatics,
    cf: &FrameRef,
    f: impl FnOnce(&IsoGridSquare, &IsoGridSquare, &CellSquares) -> bool,
) -> Result<bool, Fail> {
    let other = square_arg(cf, 1)?;
    let (x, y, z) = super::exposed_player::xyz(&other)?;
    on_square(s, cf, |sq, g, _| {
        g.get_grid_square(x, y, z)
            .map(|o| f(sq, o, g))
            .ok_or_else(npe)
    })?
}

/// zombie.iso.IsoGridSquare.hasFireObject: a lit fireplace or barbecue among `objects`.
fn has_fire_object(sq: &IsoGridSquare) -> bool {
    sq.objects.iter().any(|o| {
        matches!(
            o.save.as_ref().map(|v| &v.class),
            Some(ClassSave::Fireplace { lit: true, .. } | ClassSave::Barbecue { lit: true, .. })
        )
    })
}

pub(super) fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGridSquare.HasStairs / isSolid / isSolidTrans / TreatAsSolidFloor / hasFireObject
        "HasStairs" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_square(s, cf, |sq, _, _| sq.has_stairs())?;
            ret_bool(cf, v)
        },
        "isSolid" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_square(s, cf, |sq, _, _| sq.has(IsoFlagType::solid))?;
            ret_bool(cf, v)
        },
        "isSolidTrans" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_square(s, cf, |sq, _, _| sq.has(IsoFlagType::solidtrans))?;
            ret_bool(cf, v)
        },
        "TreatAsSolidFloor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_square(s, cf, |sq, _, t| sq.treat_as_solid_floor(&t.alias))?;
            ret_bool(cf, v)
        },
        "hasFireObject" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_square(s, cf, |sq, _, _| has_fire_object(sq))?;
            ret_bool(cf, v)
        },
        // IsoGridSquare.hasAdjacentFireObject: `nav` in the order of IsoDirections, the squares nothing blocks
        "hasAdjacentFireObject" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_square(s, cf, |sq, g, _| {
                DIRECTIONS.iter().any(|d| {
                    g.get_grid_square(sq.x + d.dx(), sq.y + d.dy(), sq.z)
                        .is_some_and(|o| !sq.is_blocked_to(o, g) && has_fire_object(o))
                })
            })?;
            ret_bool(cf, v)
        },
        "isBlockedTo" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = on_squares(s, cf, |a, b, g| a.is_blocked_to(b, g))?;
            ret_bool(cf, v)
        },
        "isWindowTo" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = on_squares(s, cf, |a, b, g| a.is_window_to(b, g))?;
            ret_bool(cf, v)
        },
        "isSameStaircase" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let at = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            let v = on_square(s, cf, |sq, g, _| sq.is_same_staircase(g, at))?;
            ret_bool(cf, v)
        },
        "getTotalWeightOfItemsOnFloor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = floor_weight(s, square_xyz(cf)?)?;
            ret_float(cf, v)
        },
        _ => return None,
    })
}

/// InventoryItem.getBloodLevel: Clothing's and HandWeapon's `bloodLevel`, 0 for the others (NOT PORTED: a bag's, the
/// sum over the parts it covers)
pub(super) fn blood_level(i: &InventoryItem) -> Result<f32, Fail> {
    Ok(match &i.kind {
        ItemKind::Clothing(c, _) => c.blood_level.unwrap_or(0.0),
        ItemKind::Weapon(w) => w.blood_level,
        ItemKind::Container(_) => return Err(not_ported("InventoryContainer.getBloodLevel")),
        _ => 0.0,
    })
}

pub(super) fn item_method(name: &str) -> Option<Imp> {
    Some(match name {
        // InventoryItem.getIsCraftingConsumed: `isCraftingConsumed`, set only by the crafting (NOT PORTED), not saved
        "getIsCraftingConsumed" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            item_arg(cf, 0)?;
            ret_bool(cf, false)
        },
        "getBloodLevel" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, blood_level)?;
            ret_float(cf, v)
        },
        // InventoryItem.getBloodLevelAdjustedLow: a Clothing's in percent
        "getBloodLevelAdjustedLow" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = read_item(&item_arg(cf, 0)?, |i| {
                let v = blood_level(i)?;
                Ok(if matches!(i.kind, ItemKind::Clothing(..)) {
                    v / 100.0
                } else {
                    v
                })
            })?;
            ret_float(cf, v)
        },
        // Food.setChef and InventoryItem.setWorker
        "setChef" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            set(cf, |i| match &mut i.kind {
                ItemKind::Food(f) => {
                    f.chef = v;
                    Ok(())
                }
                _ => Err(npe()),
            })
        },
        "setWorker" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            set(cf, |i| {
                i.worker = v;
                Ok(())
            })
        },
        // InventoryItem.isOnGroundOrInsideBagOnSquare
        "isOnGroundOrInsideBagOnSquare" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let item = item_arg(cf, 0)?;
            let at = super::exposed_player::xyz(&square_arg(cf, 1)?)?;
            let v = on_ground_at(&item, at)? || inside_bag_at(&item, at)?;
            ret_bool(cf, v)
        },
        _ => return None,
    })
}

fn container_arg(cf: &FrameRef, i: i32) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(i) {
        Object::Userdata(u) => Ok(u),
        Object::Nil => Err(npe()),
        o => Err(type_error("ItemContainer", &o)),
    }
}

pub(super) fn container_method(name: &str) -> Option<Imp> {
    Some(match name {
        // ItemContainer.isExistYet: true, SystemDisabler.doWorldSyncEnable is false
        "isExistYet" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            container_arg(cf, 0)?;
            ret_bool(cf, true)
        },
        "setHasBeenLooted" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::bool_arg(cf, 1)?;
            write_container(&container_arg(cf, 0)?, |c| c.has_been_looted = v)?;
            Ok(0)
        },
        _ => return None,
    })
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.inventory.ItemContainer", "floatingPointCorrection") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let v = super::container_items::floating_point_correction(float_arg(cf, 0)?);
            ret_float(cf, v)
        },
        ("zombie.inventory.ItemContainer", "chainContainsContainingItem") => |_, _, cf, n| {
            want_args(n, false, 2)?;
            let id = int_arg(cf, 1)?;
            let v = match cf.get(0) {
                Object::Nil => false,
                _ => chain_contains_containing_item(&container_arg(cf, 0)?, id)?,
            };
            ret_bool(cf, v)
        },
        // ItemPickerJava.updateOverlaySprite: a character has no container and gets no overlay sprite
        ("zombie.inventory.ItemPickerJava", "updateOverlaySprite") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            match cf.get(0) {
                Object::Nil => Ok(0),
                Object::Userdata(u) if u.as_any().is::<IsoPlayerObject>() => Ok(0),
                Object::Userdata(u) if u.as_any().is::<MapObjectObject>() => {
                    super::container_follow::update_container_overlay_sprite(s, &u)?;
                    Ok(0)
                }
                _ => Err(not_ported("ItemPickerJava.updateOverlaySprite")),
            }
        },
        _ => return None,
    })
}

pub(super) fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGameCharacter.isWearingAwkwardGloves: the HANDS item has the tag AWKWARD_GLOVES
        "isWearingAwkwardGloves" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let hands = ResourceLocation::of("base:hands").map_err(|_| npe())?;
            let v = match super::item_wear::worn_at(&character_arg(cf, 0)?, Some(&hands))? {
                Some(item) => {
                    super::container_items::with_script_and_all(s, &item, |_, script, _| {
                        crate::zombie::inventory::item_picker_roll::has_tag(
                            script,
                            "base:awkwardgloves",
                        )
                    })?
                }
                None => false,
            };
            ret_bool(cf, v)
        },
        // IsoGameCharacter.getFullName
        "getFullName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = character_arg(cf, 0)?;
            let name = match &p.player.borrow().character.descriptor {
                Some(d) => format!("{} {}", d.forename, d.surname),
                None => "Bob Smith".to_string(),
            };
            ret_str(cf, Some(&name))
        },
        // IsoObject.getOverlaySprite: null, nothing gives a character one
        "getOverlaySprite" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            character_arg(cf, 0)?;
            ret(cf, Object::Nil)
        },
        // IsoGameCharacter.setMetabolicTarget(Metabolics | float)
        "setMetabolicTarget" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = character_arg(cf, 0)?;
            let target = match cf.get(1) {
                Object::Nil => return Ok(0),
                Object::Userdata(u) => {
                    let e = u.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
                    let m = usize::try_from(e.ordinal)
                        .ok()
                        .and_then(|i| Metabolics::VALUES.get(i))
                        .ok_or_else(npe)?;
                    m.get_met()
                }
                _ => float_arg(cf, 1)?,
            };
            let mut ip = p.player.borrow_mut();
            if let Some(t) = &mut ip.character.body_damage.thermoregulator {
                t.set_metabolic_target(target);
            }
            Ok(0)
        },
        _ => return None,
    })
}
