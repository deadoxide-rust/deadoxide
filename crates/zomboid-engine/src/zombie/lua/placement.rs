//! Putting an item down by hand (ISPlace3DItemCursor, ISExtendedPlacementUI): the item under the cursor, the lines and
//! circles drawn over the world, and where a lying item stands on its square.
use std::rc::Rc;

use super::exposed_client::static_args;
use super::exposed_doors::{change_at, map_object, on, receiver, request, WorldRequest};
use super::exposed_inventory_item::with_item;
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, want_args,
};
use super::exposed_player::{player_receiver, square_xyz, with_tables, xyz, MapObjectObject};
use super::exposed_world::meta_grid_bounds;
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::inventory::inventory_item::InventoryItem;
use crate::zombie::iso::chunk_save::{ClassSave, WorldInventorySave};
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::ObjectKind;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;

/// The item ISPlace3DItemCursor draws this frame: the host draws it as an item on the ground.
#[derive(Clone, Debug)]
pub struct CursorItem {
    pub item: Box<InventoryItem>,
    pub at: [f32; 3],
}

/// LuaManager.GlobalObject.Render3DItem: WorldItemModelDrawer.renderMain with the cursor's rotation. The host draws
/// the model, or the picture while it loads.
fn render_3d_item(s: &Rc<JavaStatics>, cf: &FrameRef) -> Result<(), Fail> {
    if cf.get(0).is_nil() || cf.get(1).is_nil() {
        return Ok(());
    }
    let at = [float_arg(cf, 2)?, float_arg(cf, 3)?, float_arg(cf, 4)?];
    let rotation = float_arg(cf, 5)?;
    let mut item = with_item(cf, |i, _| Ok(Box::new(i.clone())))?;
    item.world_z_rotation = rotation;
    *s.state.cursor_item.borrow_mut() = Some(CursorItem { item, at });
    Ok(())
}

/// zombie.debug.LineDrawer.drawLine between two points of the world. The camera's jiggle fix is NOT PORTED.
fn iso_line(s: &JavaStatics, from: [f32; 3], to: [f32; 3], thickness: i32, [r, g, b, a]: [f32; 4]) {
    let camera = s.state.camera.borrow();
    let Some(c) = &*camera else { return };
    let at = |[x, y, z]: [f32; 3]| (c.iso_to_screen_x(x, y), c.iso_to_screen_y(x, y, z));
    let ((x0, y0), (x1, y1)) = (at(from), at(to));
    let mut renderer = s.state.sprite_renderer.borrow_mut();
    renderer.populating.get_active_state().renderline(
        None,
        [x0, y0, x1, y1],
        r,
        g,
        b,
        a,
        thickness as f32 / c.zoom,
    );
}

/// LuaManager.GlobalObject.renderIsoRect. Literal: an end of a line takes its x and its y of the screen from two
/// different points of the world.
fn iso_rect(
    s: &JavaStatics,
    [x, y, z, r]: [f32; 4],
    thickness: i32,
    [red, green, blue, a]: [f32; 4],
) {
    let camera = s.state.camera.borrow();
    let Some(c) = &*camera else { return };
    let (x, y) = (x - 1.0, y - 1.0);
    let at = |(x0, y0): (f32, f32), (x1, y1): (f32, f32)| {
        (c.iso_to_screen_x(x0, y0), c.iso_to_screen_y(x1, y1, z))
    };
    let low = (x, y + r);
    let (near, far) = (at((x, y), (x, y)), at((x + r, y + r), (x + r, y + r)));
    let (right, left) = (at((x + r, y), low), at((x - r, y), low));
    let mut renderer = s.state.sprite_renderer.borrow_mut();
    for ((x0, y0), (x1, y1)) in [(near, right), (near, left), (far, left), (far, right)] {
        renderer.populating.get_active_state().renderline(
            None,
            [x0, y0, x1, y1],
            red,
            green,
            blue,
            a,
            thickness as f32 / c.zoom,
        );
    }
}

fn floats<const N: usize>(cf: &FrameRef, first: i32) -> Result<[f32; N], Fail> {
    let mut v = [0.0; N];
    for (v, i) in v.iter_mut().zip(first..) {
        *v = float_arg(cf, i)?;
    }
    Ok(v)
}

fn bound(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, i: usize) -> Ret {
    static_args(n, 0)?;
    ret_int(cf, meta_grid_bounds(s)[i])
}

pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        "Render3DItem" => |s, _, cf, n| {
            static_args(n, 6)?;
            render_3d_item(s, cf)?;
            Ok(0)
        },
        // LuaManager.GlobalObject.getSquare: `IsoCell.getInstance().getGridSquare(x, y, z)`
        "getSquare" => |s, _, cf, n| {
            static_args(n, 3)?;
            super::exposed_methods::ret(cf, super::exposed_player::grid_square(s, cf, 0)?)
        },
        // (x, y, z, tx, ty, tz, thickness, r, g, b, a)
        "renderIsoLine" => |s, _, cf, n| {
            static_args(n, 11)?;
            iso_line(
                s,
                floats(cf, 0)?,
                floats(cf, 3)?,
                int_arg(cf, 6)?,
                floats(cf, 7)?,
            );
            Ok(0)
        },
        // (x, y, z, radius, r, g, b, a, thickness)
        "renderIsoRect" => |s, _, cf, n| {
            static_args(n, 9)?;
            iso_rect(s, floats(cf, 0)?, int_arg(cf, 8)?, floats(cf, 4)?);
            Ok(0)
        },
        // (x, y, z, radius, segments, thickness, r, g, b, a)
        "renderIsoCircle" => |s, _, cf, n| {
            static_args(n, 10)?;
            let [x, y, z, radius] = floats(cf, 0)?;
            let (segments, thickness) = (int_arg(cf, 4)?, int_arg(cf, 5)?);
            let color = floats(cf, 6)?;
            let mut last = [x + radius, y, z];
            for i in 1..=segments {
                // PZMath.degToRad, then JOML's cos and sin (Math.cos of the double)
                let angle =
                    (i as f32 * 360.0f32 / segments as f32) * (std::f32::consts::PI / 180.0);
                let angle = f64::from(angle);
                let next = [
                    x + radius * angle.cos() as f32,
                    y + radius * angle.sin() as f32,
                    z,
                ];
                iso_line(s, last, next, thickness, color);
                last = next;
            }
            Ok(0)
        },
        "getMaximumWorldLevel" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret(cf, Object::Number(31.0))
        },
        "getCellMinX" => |s, _, cf, n| bound(s, cf, n, 0),
        "getCellMinY" => |s, _, cf, n| bound(s, cf, n, 1),
        "getCellMaxX" => |s, _, cf, n| bound(s, cf, n, 2),
        "getCellMaxY" => |s, _, cf, n| bound(s, cf, n, 3),
        _ => return None,
    })
}

/// Runs `f` on what the lying item saves
fn floor<R>(
    s: &JavaStatics,
    cf: &FrameRef,
    f: impl FnOnce(&WorldInventorySave) -> R,
) -> Result<R, Fail> {
    let u = receiver(cf)?;
    on(s, map_object(&u)?, |_, o, _, _| {
        match o.save.as_ref().map(|v| &v.class) {
            Some(ClassSave::WorldInventory(w)) => Ok(f(w)),
            _ => Err(npe()),
        }
    })
}

/// Changes where the item lies; the scene takes it off and puts it back as it is now
fn move_floor(
    s: &JavaStatics,
    cf: &FrameRef,
    f: impl FnOnce(&mut WorldInventorySave),
) -> Result<(), Fail> {
    let u = receiver(cf)?;
    let m = map_object(&u)?;
    let save = change_at(s, m.at, m.index.get(), |o| {
        let save = o.save.as_mut()?;
        let ClassSave::WorldInventory(w) = &mut save.class else {
            return None;
        };
        f(w);
        let id = w.item.as_ref().map(|i| i.id);
        Some((id, save.clone()))
    })?;
    let (id, save) = save.ok_or_else(npe)?;
    let at = m.at;
    if let Some(id) = id {
        request(s, WorldRequest::RemoveFloorItem { at, id });
        request(s, WorldRequest::AddFloorItem { at, save });
    }
    Ok(())
}

fn floor_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($f:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let f: fn(&WorldInventorySave) -> f32 = $f;
                let v = floor(s, cf, f)?;
                ret_float(cf, v)
            }
        };
    }
    macro_rules! set {
        ($field:ident) => {
            |s, _, cf, n| {
                want_args(n, true, 1)?;
                let v = float_arg(cf, 1)?;
                move_floor(s, cf, |w| w.$field = v)?;
                Ok(0)
            }
        };
    }
    fn world(s: &JavaStatics, cf: &FrameRef, n: i32, axis: usize) -> Ret {
        want_args(n, true, 0)?;
        let at = map_object(&receiver(cf)?)?.at;
        let square = [at.0, at.1, at.2][axis] as f32;
        let v = floor(s, cf, |w| [w.xoff, w.yoff, w.zoff][axis])?;
        ret_float(cf, square + v)
    }
    Some(match name {
        "getOffX" => get!(|w| w.xoff),
        "getOffY" => get!(|w| w.yoff),
        "getOffZ" => get!(|w| w.zoff),
        "setOffX" => set!(xoff),
        "setOffY" => set!(yoff),
        "setOffZ" => set!(zoff),
        "getWorldPosX" => |s, _, cf, n| world(s, cf, n, 0),
        "getWorldPosY" => |s, _, cf, n| world(s, cf, n, 1),
        "getWorldPosZ" => |s, _, cf, n| world(s, cf, n, 2),
        "setExtendedPlacement" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            move_floor(s, cf, |w| w.extended_placement = v)?;
            Ok(0)
        },
        "setIgnoreRemoveSandbox" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            move_floor(s, cf, |w| w.ignore_remove_sandbox = v)?;
            Ok(0)
        },
        // a packet of a network game
        "syncExtendedPlacement" => |_, _, _, n| {
            want_args(n, true, 0)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// The first object of the receiver square that `f` takes, as its Lua value
fn find_object(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl Fn(&crate::zombie::iso::iso_object::IsoObject, &super::world_init_host::ChunkTables) -> bool,
) -> Ret {
    let Object::Userdata(u) = cf.get(0) else {
        return Err(npe());
    };
    let (x, y, z) = xyz(&u)?;
    let index = with_tables(s, |g, t| {
        let q = g.get_grid_square(x, y, z).ok_or_else(npe)?;
        Ok(q.objects.iter().position(|o| f(o, t)))
    })?;
    let Some(index) = index else {
        return ret(cf, Object::Nil);
    };
    let q = u
        .as_any()
        .downcast_ref::<super::exposed_player::GridSquareObject>();
    let list = q.ok_or_else(npe)?.objects(s)?;
    let v = list.0.borrow().get(index).cloned().unwrap_or(Object::Nil);
    ret(cf, v)
}

/// zombie.iso.IsoGridSquare.connectedWithFloor
fn connected_with_floor(s: &JavaStatics, (x, y, z): (i32, i32, i32)) -> Result<bool, Fail> {
    if z == 0 {
        return Ok(true);
    }
    with_tables(s, |g, t| {
        let floor = |dx: i32, dy: i32| {
            let q = g.get_grid_square(x + dx, y + dy, z);
            q.is_some_and(|q| q.has(F::solidfloor))
        };
        let slope = |dx: i32, dy: i32, d: D| {
            let q = g.get_grid_square(x + dx, y + dy, z - 1);
            q.is_some_and(|q: &IsoGridSquare| q.get_sloped_surface_height(&t.alias, d) == 1.0)
        };
        Ok(floor(-1, 0)
            || floor(1, 0)
            || floor(0, -1)
            || floor(0, 1)
            || slope(0, -1, D::S)
            || slope(0, 1, D::N)
            || slope(-1, 0, D::E)
            || slope(1, 0, D::W))
    })
}

fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getTree" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            find_object(s, cf, |o, _| matches!(o.kind, ObjectKind::IsoTree(_)))
        },
        // getWall(), getWall(boolean north)
        "getWall" => |s, _, cf, n| {
            let north = if n == 2 { Some(bool_arg(cf, 1)?) } else { None };
            if n != 2 {
                want_args(n, true, 0)?;
            }
            find_object(s, cf, |o, t| {
                let Some(sprite) = o.sprite.map(|r| t.sprites.sprite(r)) else {
                    return false;
                };
                match north {
                    None => sprite.cut_w || sprite.cut_n,
                    Some(north) => {
                        !o.is_wall_se(&t.sprites)
                            && (sprite.cut_n && north || sprite.cut_w && !north)
                    }
                }
            })
        },
        "connectedWithFloor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, connected_with_floor(s, square_xyz(cf)?)?)
        },
        "hasSlopedSurface" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, z) = square_xyz(cf)?;
            let v = with_tables(s, |g, t| {
                let q = g.get_grid_square(x, y, z).ok_or_else(npe)?;
                Ok(q.get_sloped_surface_direction(&t.alias).is_some())
            })?;
            ret_bool(cf, v)
        },
        // NOT PORTED: `erosionModData.doNothing` lives in the world scene, which is not told
        // IsoGridSquare.disableErosion: `getErosionData().doNothing = true`
        "disableErosion" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
            if let Some(sq) = grid.borrow_mut().square_mut(at) {
                sq.erosion.get_or_insert_with(Default::default).do_nothing = true;
            }
            request(s, WorldRequest::DisableErosion { at });
            Ok(0)
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        "zombie.iso.objects.IsoWorldInventoryObject" => {
            if let Some(f) = floor_method(name) {
                return Some(f);
            }
        }
        "zombie.iso.IsoGridSquare" => return square_method(name),
        "zombie.characters.IsoPlayer" if name == "setIgnoreMovement" => {
            // IsoGameCharacter.ignoreMovement: the simulated player's `blockMovement` stops the same keys
            return Some(|s, _, cf, n| {
                want_args(n, true, 1)?;
                player_receiver(cf)?;
                request(s, WorldRequest::BlockMovement(bool_arg(cf, 1)?));
                Ok(0)
            });
        }
        _ => {}
    }
    if name == "getSurfaceOffsetNoTable" && class.starts_with("zombie.iso.") {
        // zombie.iso.IsoObject.getSurfaceOffsetNoTable
        return Some(|s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let m: &MapObjectObject = map_object(&u)?;
            let v = on(s, m, |_, o, _, t| {
                let (surface, height) = o.sprite.map_or((0, 0), |r| {
                    let p = &t.sprites.sprite(r).properties;
                    (p.get_surface(&t.alias), p.get_item_height(&t.alias))
                });
                Ok(surface as f32 + o.render_y_offset + height as f32)
            })?;
            ret_float(cf, v)
        });
    }
    None
}
