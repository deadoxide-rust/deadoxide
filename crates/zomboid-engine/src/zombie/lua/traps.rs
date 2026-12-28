//! What the trapping Lua (media/lua/server/Traps, shared/Traps) asks of the squares around a trap and of its bait.
use std::rc::Rc;

use super::exposed_methods::{float_arg, npe, ret, ret_bool, string_arg_nn, want_args};
use super::exposed_player::{square_arg, square_xyz, with_tables, xyz, CellSquares};
use super::exposer::{Imp, JavaStatics};
use super::world_init_host::ChunkTables;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;

type At = (i32, i32, i32);

/// zombie.iso.IsoGridSquare.getHoppableOrWindowFrame(GridSquareEdgeFacingDirection) != null, with
/// IsoObject.isHoppableOrWindowFrame; `north`: NORTH_SOUTH.
fn has_hoppable_or_window_frame(g: &CellSquares, t: &ChunkTables, at: At, north: bool) -> bool {
    let Some(q) = g.get_grid_square(at.0, at.1, at.2) else {
        return false;
    };
    q.objects.iter().any(|o| {
        let has = |f| o.has_property(&t.sprites, f);
        if north {
            has(F::HoppableN) || has(F::WindowN)
        } else {
            // getWindowFrameDirection: WindowN before WindowW
            has(F::HoppableW) || !has(F::WindowN) && has(F::WindowW)
        }
    })
}

/// zombie.iso.IsoGridSquare.isHoppableTo(IsoGridSquare): of two squares on one line, the edge of the one further south
/// or east. Each side of the original's `||` asks the same edge when the squares touch; apart, both edges count.
pub(super) fn is_hoppable_to(g: &CellSquares, t: &ChunkTables, a: At, b: At) -> bool {
    if a.0 != b.0 && a.1 != b.1 || a == b {
        return false;
    }
    let edge = |at, north| has_hoppable_or_window_frame(g, t, at, north);
    // GridSquareEdge.WEST and NORTH of the square itself, EAST and SOUTH of the next one
    let (east, south) = (
        |q: At| edge((q.0 + 1, q.1, q.2), false),
        |q: At| edge((q.0, q.1 + 1, q.2), true),
    );
    a.0 > b.0 && (edge(a, false) || east(b))
        || a.0 < b.0 && (edge(b, false) || east(a))
        || a.1 > b.1 && (edge(a, true) || south(b))
        || a.1 < b.1 && (edge(b, true) || south(a))
}

/// zombie.iso.IsoGridSquare.isWindowOrWindowFrame(IsoObject, boolean)
fn is_window_or_window_frame(o: &IsoObject, t: &ChunkTables, north: bool) -> bool {
    if o.sprite.is_none() {
        return false;
    }
    if north && o.has_property(&t.sprites, F::windowN)
        || !north && o.has_property(&t.sprites, F::windowW)
    {
        return true;
    }
    match &o.kind {
        // IsoObject.isWindow
        ObjectKind::IsoThumpable(h)
            if o.has_property(&t.sprites, F::WindowN) || o.has_property(&t.sprites, F::WindowW) =>
        {
            north == h.north
        }
        ObjectKind::IsoWindowFrame { north: n } => *n == north,
        _ => false,
    }
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.iso.IsoGridSquare", "isHoppableTo") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let a = square_xyz(cf)?;
            if cf.get(1).is_nil() {
                return ret_bool(cf, false);
            }
            let b = xyz(&square_arg(cf, 1)?)?;
            let v = with_tables(s, |g, t| Ok(is_hoppable_to(g, t, a, b)))?;
            ret_bool(cf, v)
        },
        // IsoGridSquare.getCell: `IsoWorld.instance.currentCell`
        ("zombie.iso.IsoGridSquare", "getCell") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            square_arg(cf, 0)?;
            let cell = s.state.iso_cell.borrow().clone();
            ret(cf, cell.unwrap_or(Object::Nil))
        },
        // IsoGridSquare.transmitModdata: nothing to send in single player
        ("zombie.iso.IsoGridSquare", "transmitModdata") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            square_arg(cf, 0)?;
            Ok(0)
        },
        ("zombie.iso.IsoGridSquare", "hasWindowOrWindowFrame") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, z) = square_xyz(cf)?;
            let v = with_tables(s, |g, t| {
                let q = g.get_grid_square(x, y, z).ok_or_else(npe)?;
                Ok(q.objects.iter().any(|o| {
                    !matches!(o.kind, ObjectKind::IsoWorldInventoryObject)
                        && (is_window_or_window_frame(o, t, true)
                            || is_window_or_window_frame(o, t, false))
                }))
            })?;
            ret_bool(cf, v)
        },
        _ => return None,
    })
}

pub(super) fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // zombie.Lua.LuaManager.GlobalObject.isItemFresh
        "isItemFresh" => |s: &Rc<JavaStatics>, _, cf, n| {
            want_args(n, false, 2)?;
            let (ty, age) = (string_arg_nn(cf, 0)?, float_arg(cf, 1)?);
            let fresh = super::window_globals::days_fresh(s, &ty)?;
            ret_bool(cf, fresh.is_some_and(|d| age < d as f32))
        },
        _ => return None,
    })
}
