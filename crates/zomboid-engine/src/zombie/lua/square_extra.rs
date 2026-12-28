//! What only a few scripts ask of a zombie.iso.IsoGridSquare: the dung and the grass taken from it, the entity a script
//! puts on it (a dispenser, a barrel), the graffiti, the stump, the flies of a sick plant.
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use super::building::{add_object, change, new_object, save, thumpable};
use super::exposed_doors::{as_player, beyond, map_object, north_of, object_at, on, At};
use super::exposed_methods::{
    bool_arg, npe, ret, ret_bool, string_arg, ud, want_args, ArrayListObject,
};
use super::exposed_player::square_arg;
use super::exposed_player::{square_xyz, with_tables, GridSquareObject, MapObjectObject};
use super::exposed_sprites::with_sprites;
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::object_state::method;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::iso::chunk_save::AttachedSave;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;

type Js = Rc<JavaStatics>;
type Held = Rc<dyn Userdata>;

const SQUARE: &str = "zombie.iso.IsoGridSquare";
const CUT_GRASS: &str = "blends_natural_01_87";

/// IsoGridSquare.hasFlies of the squares: not saved. PLACEHOLDER: FBORenderCell does not draw them yet.
#[derive(Default)]
pub struct Flies(RefCell<HashSet<At>>);

fn truth(o: &Object) -> bool {
    matches!(o, Object::Boolean(true))
}

/// The first object of the square that passes, as a Lua value
fn first(
    s: &Js,
    cf: &FrameRef,
    pick: impl Fn(
        &crate::zombie::iso::iso_object::IsoObject,
        &super::world_init_host::ChunkTables,
    ) -> bool,
) -> Ret {
    let at = square_xyz(cf)?;
    let i = with_tables(s, |g, t| {
        let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        Ok(q.objects.iter().position(|o| pick(o, t)))
    })?;
    ret(cf, object_at(s, at, i)?)
}

/// The index of IsoGridSquare.getFloor, when its grass can be cut: `grassFloor` in the sprite's properties and
/// IsoGridSquare.checkHaveGrass
fn grass_floor(s: &Js, at: At) -> Result<Option<usize>, Fail> {
    with_tables(s, |g, t| {
        let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        let floor = q.objects.iter().position(|o| {
            let sprite = o.sprite.map(|r| t.sprites.sprite(r));
            sprite.is_some_and(|i| i.properties.has(F::solidfloor))
        });
        Ok(floor.filter(|i| {
            let o = &q.objects[*i];
            let grass = o.sprite.is_some_and(|r| {
                let p = &t.sprites.sprite(r).properties;
                p.has_str(&t.alias, "grassFloor")
            });
            let cut = o.attached_anim_sprite.iter().flatten();
            let mut cut = cut.map(|r| t.sprites.sprite(*r).name.as_deref());
            grass && !cut.any(|n| n == Some(CUT_GRASS))
        }))
    })
}

/// IsoObject.addAttachedAnimSpriteByName
fn attach(s: &Js, o: &MapObjectObject, name: &str) -> Result<(), Fail> {
    let sprite = with_sprites(s, |t| Ok(t.sprites.get_sprite(name)))?;
    change(s, o, |o| {
        let before = o.attached_anim_sprite.as_ref().map_or(0, Vec::len);
        o.attach(sprite);
        let saved = &mut save(o).attached;
        // one entry for each sprite, or the writer refuses the object
        let plain = AttachedSave {
            flip: false,
            copy_target_alpha: true,
            multiply_object_alpha: false,
            data: None,
            alpha: None,
        };
        saved.resize(before + 1, plain);
        Ok(())
    })
}

/// zombie.iso.IsoGridSquare.removeGrass
fn remove_grass(s: &Js, t: &mut KahluaThread, cf: &FrameRef) -> Result<bool, Fail> {
    let u = square_arg(cf, 0)?;
    let at = square_xyz(cf)?;
    let Some(floor) = grass_floor(s, at)? else {
        return Ok(false);
    };
    if let Object::Userdata(floor) = object_at(s, at, Some(floor))? {
        attach(s, map_object(&floor)?, CUT_GRASS)?;
    }
    let gone = with_tables(s, |g, t| {
        let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        let mut gone = Vec::new();
        for (i, o) in q.objects.iter().enumerate() {
            let sprite = t.sprites.sprite(o.sprite.ok_or_else(npe)?);
            if sprite.properties.has(F::canBeRemoved) {
                gone.push(i);
            }
        }
        Ok(gone)
    })?;
    let q = u
        .as_any()
        .downcast_ref::<GridSquareObject>()
        .ok_or_else(npe)?;
    for i in gone.into_iter().rev() {
        if let Object::Userdata(o) = object_at(s, at, Some(i))? {
            super::floor_items::remove_from_square(s, q, &o)?;
        }
    }
    method(s, t, &u, "RecalcProperties", &[])?;
    method(
        s,
        t,
        &u,
        "RecalcAllWithNeighbours",
        &[Object::Boolean(true)],
    )?;
    if !truth(&method(s, t, &u, "isOutside", &[])?) {
        return Ok(false);
    }
    // getGrassRegrowthZone: the first of that type here, or a new one of 40 by 40 around
    let (x, y, z) = (f64::from(at.0), f64::from(at.1), f64::from(at.2));
    let num = Object::Number;
    let Object::Userdata(world) = super::exposed_world::the(s, "zombie.iso.IsoWorld") else {
        return Err(npe());
    };
    let Object::Userdata(grid) = method(s, t, &world, "getMetaGrid", &[])? else {
        return Err(npe());
    };
    let zones = method(s, t, &grid, "getZonesAt", &[num(x), num(y), num(z)])?;
    let zones = match &zones {
        Object::Userdata(l) => l.as_any().downcast_ref::<ArrayListObject>(),
        _ => None,
    };
    let zones = zones.ok_or_else(npe)?.0.borrow().clone();
    let mut zone = None;
    for z in zones {
        let Object::Userdata(z) = z else { continue };
        if method(s, t, &z, "getType", &[])?.java_to_string() == "GrassRegrowth" {
            zone = Some(z);
            break;
        }
    }
    let zone = match zone {
        Some(z) => z,
        None => {
            let args = [
                Object::str(""),
                Object::str("GrassRegrowth"),
                num(x - 20.0),
                num(y - 20.0),
                num(z),
                num(40.0),
                num(40.0),
            ];
            match method(s, t, &world, "registerZone", &args)? {
                Object::Userdata(z) => z,
                _ => return Err(npe()),
            }
        }
    };
    let seconds = (super::exercise::calendar_millis(s) / 1000) as i32;
    method(
        s,
        t,
        &zone,
        "setLastActionTimestamp",
        &[num(f64::from(seconds))],
    )?;
    Ok(true)
}

/// zombie.iso.IsoGridSquare.addWorkstationEntity(script or its name, sprite): null without the script
fn add_workstation_entity(s: &Js, cf: &FrameRef) -> Ret {
    let script = match cf.get(1) {
        Object::String(_) => {
            let name = string_arg(cf, 1)?.ok_or_else(npe)?;
            super::crafting::game_entity_script(s, &name)?
        }
        o => o,
    };
    if script.is_nil() {
        return ret(cf, Object::Nil);
    }
    let sprite = string_arg(cf, 2)?.ok_or_else(npe)?;
    let u = square_arg(cf, 0)?;
    let class = "zombie.iso.objects.IsoThumpable";
    let o = new_object(s, &u, class, &sprite, None, false, None)?;
    // CreateIsoObjectEntity(thumpable, script, true)
    let components = super::crafting::entity_components(s, &script, Some(&sprite))?;
    change(s, &o, |obj| {
        let t = thumpable(obj)?;
        t.health = t.max_health;
        save(obj).components = components;
        Ok(())
    })?;
    let o: Held = o;
    let q = u
        .as_any()
        .downcast_ref::<GridSquareObject>()
        .ok_or_else(npe)?;
    add_object(s, q, &o, -1, true)?;
    ret(cf, Object::Userdata(o))
}

/// zombie.iso.objects.interfaces.GridSquareEdgeElement.getSquareFacingCharacter
fn square_facing(s: &Js, o: &MapObjectObject, character: At) -> Result<Option<At>, Fail> {
    let Some(north) = on(s, o, |_, o, _, _| Ok(north_of(o)))? else {
        return Err(super::exposed_methods::type_error(
            "GridSquareEdgeElement",
            &Object::Nil,
        ));
    };
    let current = o.at;
    if current == character {
        return Ok(Some(current));
    }
    let far = beyond(current, north);
    let exists = with_tables(s, |g, _| {
        Ok(g.get_grid_square(far.0, far.1, far.2).is_some())
    })?;
    let opposite = exists.then_some(far);
    if opposite == Some(character) {
        return Ok(opposite);
    }
    let over = if north {
        character.1 < current.1
    } else {
        character.0 < current.0
    };
    Ok(if over { opposite } else { Some(current) })
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (SQUARE, "isWithinReachOfCharacter") => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let (Object::Userdata(p), Object::Userdata(o)) = (cf.get(0), cf.get(1)) else {
                return ret_bool(cf, false);
            };
            let Some(player) = super::world_click::current(as_player(&p)?) else {
                return ret_bool(cf, false);
            };
            let facing = square_facing(s, map_object(&o)?, player)?;
            ret_bool(
                cf,
                facing.is_some_and(|f| {
                    f.2 == player.2 && (f.0 - player.0).abs() <= 1 && (f.1 - player.1).abs() <= 1
                }),
            )
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != SQUARE {
        return None;
    }
    Some(match name {
        "HasStairsBelow" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, z) = square_xyz(cf)?;
            let v = with_tables(s, |g, _| {
                let below = g.get_grid_square(x, y, z - 1);
                Ok(below.is_some_and(|q| q.has_stairs()))
            })?;
            ret_bool(cf, v)
        },
        // the geometry of the water, which the port computes anew; setCachedIsFree, the path finder, the occlusion and
        // the regions, which follow the squares by themselves; IsoChunk.flagForHotSave: a changed chunk is saved
        "clearWater" | "setSquareChanged" | "flagForHotSave" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            square_xyz(cf)?;
            Ok(0)
        },
        "getContainerItem" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let type_ = string_arg(cf, 1)?;
            let u = square_arg(cf, 0)?;
            let q = u
                .as_any()
                .downcast_ref::<GridSquareObject>()
                .ok_or_else(npe)?;
            let all = q.objects(s)?.0.borrow().clone();
            for o in all {
                let Object::Userdata(o) = o else { continue };
                if let Object::Userdata(c) = method(s, t, &o, "getContainer", &[])? {
                    let is = method(s, t, &c, "getType", &[])?.java_to_string();
                    if *type_.as_ref().ok_or_else(npe)? == is {
                        return ret(cf, Object::Userdata(o));
                    }
                }
            }
            ret(cf, Object::Nil)
        },
        "getGraffitiObject" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            first(s, cf, |o, t| {
                let mut all = o.attached_anim_sprite.iter().flatten();
                all.any(|r| {
                    let name = t.sprites.sprite(*r).name.as_deref();
                    name.is_some_and(|n| {
                        n.contains("overlay_graffiti")
                            || n.contains("overlay_messages")
                            || n.contains("constructedobjects_signs_01_4")
                    })
                })
            })
        },
        // IsoObject.isStump
        "getStump" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            first(s, cf, |o, t| {
                let name = o.sprite.and_then(|r| {
                    let p = &t.sprites.sprite(r).properties;
                    p.get(&t.alias, "CustomName")
                });
                matches!(name, Some("Small Stump" | "Tree Stump" | "Stump"))
            })
        },
        "hasFarmingPlant" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, z) = square_xyz(cf)?;
            let plant = super::exposed_global_objects::farming_plant(s, x, y, z);
            ret_bool(cf, plant.is_some())
        },
        "hasFlies" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            let v = s.state.flies.0.borrow().contains(&at);
            ret_bool(cf, v)
        },
        "setHasFlies" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let at = square_xyz(cf)?;
            let has = bool_arg(cf, 1)?;
            let mut all = s.state.flies.0.borrow_mut();
            if has {
                all.insert(at);
            } else {
                all.remove(&at);
            }
            Ok(0)
        },
        // the first wall vine of the square's erosion. NOT PORTED: the same in the world scene's own erosion data, which
        // has no request for it, so a vine cut here can grow back at the next stage
        "removeErosionObject" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let vines = string_arg(cf, 1)?.as_deref() == Some("WallVines");
            let at = square_xyz(cf)?;
            let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
            let mut grid = grid.borrow_mut();
            let q = grid.square_mut(at).ok_or_else(npe)?;
            if let (true, Some(e)) = (vines, q.erosion.as_mut()) {
                let mut all = e.regions.iter();
                if let Some(i) = all.position(|d| d.region_id == 2 && d.category_id == 0) {
                    e.regions.remove(i);
                }
            }
            Ok(0)
        },
        "removeAllDung" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = square_arg(cf, 0)?;
            let all = method(s, t, &u, "getWorldObjects", &[])?;
            let all = match &all {
                Object::Userdata(l) => l.as_any().downcast_ref::<ArrayListObject>(),
                _ => None,
            };
            let all = all.ok_or_else(npe)?.0.borrow().clone();
            let mut result = Vec::new();
            for o in all {
                let Object::Userdata(o) = o else { continue };
                let Object::Userdata(item) = method(s, t, &o, "getItem", &[])? else {
                    return Err(npe());
                };
                let dung =
                    super::container_items::with_script_and_all(s, &item, |_, script, _| {
                        crate::zombie::inventory::item_picker_roll::script_bool(script, "isDung")
                    })?;
                if dung {
                    result.push(Object::Userdata(item));
                    method(s, t, &u, "removeWorldObject", &[Object::Userdata(o)])?;
                }
            }
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(result)))))
        },
        "removeGrass" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let v = remove_grass(s, t, cf)?;
            ret_bool(cf, v)
        },
        "addWorkstationEntity" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            add_workstation_entity(s, cf)
        },
        // NOT PORTED: AddStairs, getDeviceData: only the debug menu's scenarios and tools call them
        _ => return None,
    })
}
