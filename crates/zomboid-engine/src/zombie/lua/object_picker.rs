//! zombie.iso.IsoObjectPicker as Lua uses it (`IsoObjectPicker.Instance:PickDoor(x, y, true)`), and UIManager.picked:
//! the picks of FBORenderObjectPicker from the list the world scene left (zombie.iso.iso_object_picker).
//! shortcut: a script's own x and y are taken as the cursor's, which every script of the game passes.
//! NOT PORTED: PickVehicle, PickCorpse and PickTarget (null: the list holds neither), Pick.
use std::rc::Rc;

use super::exposed_doors::{as_player, map_object, on, room_index};
use super::exposed_methods::{int_arg, npe, ret, want_args};
use super::exposed_player::{IsoPlayerObject, MapObjectObject};
use super::exposer::{Fail, Imp, JavaStatics};
use super::world_click::{current, is_adjacent_to_square, is_window};
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::iso_object_picker::{compare, ClickObject, Picked};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;
use crate::zombie::iso::vector2::Vector2;

const PICKER: &str = "zombie.iso.IsoObjectPicker";

/// IsoPlayer.players[0]
pub(super) fn with_player<R>(
    s: &JavaStatics,
    f: impl FnOnce(&IsoPlayerObject) -> R,
) -> Result<R, Fail> {
    match &s.state.iso_players.borrow()[0] {
        Some(Object::Userdata(u)) => Ok(f(as_player(u)?)),
        _ => Err(npe()),
    }
}

/// The object the list names, when the session has it.
fn object(s: &Rc<JavaStatics>, c: &ClickObject) -> Result<Option<Object>, Fail> {
    let there = super::exposed_player::with_tables(s, |g, _| {
        let q = g.get_grid_square(c.at.0, c.at.1, c.at.2);
        Ok(q.is_some_and(|q| c.index < q.objects.len()))
    })?;
    if !there {
        return Ok(None);
    }
    super::exposed_doors::object_at(s, c.at, Some(c.index)).map(Some)
}

/// IsoObject.isHoppable: the sprite's; of a door a closed gate's, of an IsoThumpable its own field too. shortcut: the
/// open or closed gate of a player-built door is not told apart, port it with those doors.
fn is_hoppable(o: &IsoObject, t: &crate::zombie::lua::world_init_host::ChunkTables) -> bool {
    match &o.kind {
        ObjectKind::IsoDoor(d) => super::exposed_doors::door_is_hoppable(d, t),
        ObjectKind::IsoThumpable(h) if h.is_hoppable => true,
        _ => o.has_property(&t.sprites, F::HoppableN) || o.has_property(&t.sprites, F::HoppableW),
    }
}

/// zombie.iso.IsoObjectPicker.ClickObject.calculateScore. NOT PORTED: an entity with a window of its own (+2), the
/// light of a player-built lamp (+3).
fn score(s: &JavaStatics, o: &MapObjectObject, target_alpha: f32) -> Result<i32, Fail> {
    let (x, y, z, dir, cur) = with_player(s, |p| {
        let player = p.player.borrow();
        let m = &player.character.moving;
        (m.x, m.y, m.z, m.dir, current(p))
    })?;
    let to = |v: i32| v as f32 + 0.5;
    let mut tempo = Vector2::new(to(o.at.0) - x, to(o.at.1) - y);
    tempo.normalize();
    let (dx, dy) = IsoDirections::from_index(dir).to_vector();
    let mut facing = Vector2::new(dx, dy);
    facing.normalize();
    let mut score = 1.0f32 + ((facing.x * tempo.x + facing.y * tempo.y) * 4.0).abs();
    let above = z > o.at.2 as f32;
    score += on(s, o, |q, o, g, t| {
        let own = cur.and_then(|c| g.get_grid_square(c.0, c.1, c.2));
        let is_door = match &o.kind {
            ObjectKind::IsoDoor(_) => true,
            ObjectKind::IsoThumpable(h) => h.is_door,
            _ => false,
        };
        let mut v = 0.0f32;
        if is_door {
            v += 6.0;
            if let Some(own) = own {
                if is_adjacent_to_square(q, o, own, g, t)? {
                    v += 1.0;
                }
            }
            if above {
                v -= 1000.0;
            }
            return Ok(v);
        }
        if matches!(o.kind, ObjectKind::IsoWindow(_)) {
            v += 4.0;
            if above {
                v -= 1000.0;
            }
            return Ok(v);
        }
        if own.is_some_and(|c| room_index(q) == room_index(c)) {
            v += 1.0;
        } else {
            v -= 100_000.0;
        }
        if above {
            v -= 1000.0;
        }
        let container =
            !o.containers.is_empty() || o.save.as_ref().is_some_and(|s| !s.containers.is_empty());
        if matches!(o.kind, ObjectKind::IsoThumpable(_))
            && target_alpha < 0.99
            && (target_alpha < 0.5 || !container)
        {
            v -= 100_000.0;
        }
        let has = |f| o.has_property(&t.sprites, f);
        let tile = o
            .sprite
            .map(|r| t.sprites.sprite(r).tile_type)
            .unwrap_or(T::MAX);
        v += if matches!(o.kind, ObjectKind::IsoCurtain(_)) {
            3.0
        } else if matches!(o.kind, ObjectKind::IsoLightSwitch) {
            20.0
        } else if has(F::bed) {
            2.0
        } else if container {
            10.0
        } else if matches!(o.kind, ObjectKind::IsoRadio | ObjectKind::IsoTelevision) {
            20.0
        } else if has(F::waterPiped) {
            3.0
        } else if has(F::solidfloor) || matches!(tile, T::WestRoofB | T::WestRoofM | T::WestRoofT) {
            -100.0
        } else if has(F::cutW) || has(F::cutN) {
            -2.0
        } else {
            0.0
        };
        Ok(v)
    })?;
    // IsoUtils.DistanceManhatten
    score -= ((to(o.at.0) - x).abs() + (to(o.at.1) - y).abs()) / 2.0;
    Ok(score as i32)
}

/// zombie.iso.fboRenderChunk.FBORenderObjectPicker.ContextPick at the cursor of the scene's last frame.
pub(super) fn context_pick(s: &Rc<JavaStatics>) -> Result<Option<Picked>, Fail> {
    let under = s.state.pick.borrow().under.clone();
    let mut choices = Vec::new();
    for c in under.objects.iter().rev() {
        if c.target_alpha == 0.0 || !c.context_contains(under.cursor) || !c.mask {
            continue;
        }
        let Some(Object::Userdata(u)) = object(s, c)? else {
            continue;
        };
        let o = map_object(&u)?;
        // shouldIgnoreWallLikeObject
        let ignored = c.target_alpha < 1.0
            && on(s, o, |_, o, _, t| {
                let wall =
                    o.has_property(&t.sprites, F::cutW) || o.has_property(&t.sprites, F::cutN);
                let leaf = match &o.kind {
                    ObjectKind::IsoWindow(_) | ObjectKind::IsoDoor(_) => true,
                    ObjectKind::IsoThumpable(h) => h.is_door,
                    _ => false,
                };
                Ok(wall && !leaf)
            })?;
        if ignored {
            continue;
        }
        choices.push((score(s, o, c.target_alpha)?, c));
    }
    choices.sort_by(|(sa, a), (sb, b)| compare((*sa, a.at, a.index), (*sb, b.at, b.index)));
    Ok(choices.last().map(|(_, c)| Picked {
        at: c.at,
        index: c.index,
        lx: under.cursor.0.floor() as i32 - c.x,
        ly: under.cursor.1.floor() as i32 - c.y,
    }))
}

/// UIManager.checkPicked: the picked object while it is still on its square.
pub(super) fn picked(s: &Rc<JavaStatics>) -> Result<Option<Object>, Fail> {
    let p = s.state.pick.borrow().picked;
    let Some(p) = p else {
        return Ok(None);
    };
    Ok(
        super::exposed_doors::object_at(s, p.at, Some(p.index)).map_or(None, |o| {
            if o.is_nil() {
                None
            } else {
                Some(o)
            }
        }),
    )
}

/// IsoObject.getContainerClickedOn: the cursor is on the upper half of the picked object's texture.
pub(super) fn upper_half(s: &JavaStatics, o: &MapObjectObject) -> bool {
    let pick = s.state.pick.borrow();
    let y = pick.under.cursor.1;
    pick.under
        .objects
        .iter()
        .find(|c| c.at == o.at && c.index == o.index.get())
        .is_some_and(|c| y - ((c.y + c.texture_y) as f32) < c.texture_height as f32 / 2.0)
}

/// FBORenderObjectPicker.getFirst with the class's test; None of the mask tests is met by an object not in the list.
fn first(
    s: &Rc<JavaStatics>,
    test: impl Fn(&ClickObject, &IsoObject, &crate::zombie::lua::world_init_host::ChunkTables) -> bool,
) -> Result<Object, Fail> {
    let under = s.state.pick.borrow().under.clone();
    let z = with_player(s, |p| p.player.borrow().character.moving.z)?.floor() as i32;
    for c in under.objects.iter().rev() {
        if c.target_alpha == 0.0 || !c.contains(under.cursor, z) {
            continue;
        }
        let Some(Object::Userdata(u)) = object(s, c)? else {
            continue;
        };
        if on(s, map_object(&u)?, |_, o, _, t| Ok(test(c, o, t)))? {
            return Ok(Object::Userdata(u));
        }
    }
    Ok(Object::Nil)
}

macro_rules! pick {
    ($f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 2)?;
            int_arg(cf, 1)?;
            int_arg(cf, 2)?;
            let v = first(s, $f)?;
            ret(cf, v)
        }
    };
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != PICKER {
        return None;
    }
    Some(match name {
        "PickDoor" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            int_arg(cf, 1)?;
            int_arg(cf, 2)?;
            let transparent = super::exposed_methods::bool_arg(cf, 3)?;
            let v = first(s, |c, o, _| {
                matches!(o.kind, ObjectKind::IsoDoor(_))
                    && transparent == (c.target_alpha < 1.0)
                    && c.mask
            })?;
            ret(cf, v)
        },
        "PickWindow" => pick!(|c, o, _| match &o.kind {
            ObjectKind::IsoWindow(_) => c.mask || c.column,
            ObjectKind::IsoCurtain(_) => c.mask,
            _ => false,
        }),
        "PickWindowFrame" => pick!(|c, o, _| {
            matches!(o.kind, ObjectKind::IsoWindowFrame { .. }) && (c.mask || c.column)
        }),
        "PickThumpable" => pick!(|c, o, t| {
            matches!(o.kind, ObjectKind::IsoThumpable(_))
                && (c.mask || (is_window(o, t) && c.column))
        }),
        "PickHoppable" => pick!(|c, o, t| is_hoppable(o, t) && c.mask),
        "PickTree" => pick!(|c, o, _| matches!(o.kind, ObjectKind::IsoTree(_)) && c.mask),
        "PickCorpse" | "PickVehicle" | "PickTarget" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            ret(cf, Object::Nil)
        },
        _ => return None,
    })
}
