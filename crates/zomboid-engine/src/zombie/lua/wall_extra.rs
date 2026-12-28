//! What the scripts hang on walls, doors and windows: the sheet that makes a curtain (ISAddSheetAction,
//! ISRemoveSheetAction), a painted sign (ISPaintSignAction), the blood a new coat of paint covers.
use std::rc::{Rc, Weak};

use super::building::{add_object, change, save};
use super::exposed_doors::{
    as_player, map_object, north_of, on, receiver, request, sprite_edge, At, WorldRequest,
};
use super::exposed_doors::{change_at, player_arg};
use super::exposed_methods::{
    bool_arg, float_arg, npe, ret, ret_bool, ret_int, string_arg, want_args,
};
use super::exposed_player::{
    square_object, square_of, with_tables, IsoPlayerObject, MapObjectObject,
};
use super::exposed_sprites::with_sprites;
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::object_state::{class_mut, method, new_door, new_door_health};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::core::properties::iso_property_type as pt;
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::{IsoCurtain, IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;

type Held = Rc<dyn Userdata>;
type Js = Rc<JavaStatics>;

/// The objects whose IsoObject.satChair is set (it is not saved)
#[derive(Default)]
pub struct SatChairs(std::cell::RefCell<Vec<Weak<dyn Userdata>>>);

impl SatChairs {
    pub(super) fn set(&self, u: &Held, sat: bool) {
        let mut all = self.0.borrow_mut();
        all.retain(|w| w.upgrade().is_some_and(|o| !Rc::ptr_eq(&o, u)));
        if sat {
            all.push(Rc::downgrade(u));
        }
    }
    pub(super) fn has(&self, u: &Held) -> bool {
        let all = self.0.borrow();
        all.iter()
            .any(|w| w.upgrade().is_some_and(|o| Rc::ptr_eq(&o, u)))
    }
}

/// The character's inventory gives a sheet (`FindAndReturn("Sheet")`, `Remove`)
fn take_sheet(s: &Js, t: &mut KahluaThread, chr: &Held) -> Result<(), Fail> {
    let Object::Userdata(bag) = method(s, t, chr, "getInventory", &[])? else {
        return Err(npe());
    };
    let item = method(s, t, &bag, "FindAndReturn", &[Object::str("Sheet")])?;
    if !item.is_nil() {
        method(s, t, &bag, "Remove", &[item])?;
    }
    Ok(())
}

fn give_item(s: &Js, t: &mut KahluaThread, chr: &Held, kind: Object) -> Result<(), Fail> {
    let Object::Userdata(bag) = method(s, t, chr, "getInventory", &[])? else {
        return Err(npe());
    };
    method(s, t, &bag, "AddItem", &[kind]).map(drop)
}

/// zombie.iso.objects.IsoWindow.addSheet, IsoThumpable.addSheet, IsoWindowFrame.addSheet: a curtain on the side of
/// the character. A window and a thumpable look at the character's position, a frame at its square. NOT PORTED: without
/// a character (no script asks for it).
fn add_curtain(s: &Js, t: &mut KahluaThread, u: &Held, chr: &Held) -> Result<(), Fail> {
    let o = map_object(u)?;
    let north = on(s, o, |_, o, _, _| north_of(o).ok_or_else(npe))?;
    let p = as_player(chr)?;
    let frame = u.class().name.ends_with("IsoWindowFrame");
    let before = if frame {
        // getAddSheetSquare: null without the character's square
        if p.current.borrow().is_none() {
            return Ok(());
        }
        let (x, y, _) = square_of(p);
        if north {
            y < o.at.1
        } else {
            x < o.at.0
        }
    } else {
        let p = p.player.borrow();
        let m = &p.character.moving;
        if north {
            m.y < o.at.1 as f32
        } else {
            m.x < o.at.0 as f32
        }
    };
    let (kind, more, at) = match (north, before) {
        (true, true) => (T::curtainS, 3, (o.at.0, o.at.1 - 1, o.at.2)),
        (true, false) => (T::curtainN, 2, o.at),
        (false, true) => (T::curtainE, 1, (o.at.0 - 1, o.at.1, o.at.2)),
        (false, false) => (T::curtainW, 0, o.at),
    };
    let there = with_tables(s, |g, t| {
        Ok(g.get_grid_square(at.0, at.1, at.2).map(|q| {
            q.objects.iter().any(|o| {
                o.special
                    && matches!(o.kind, ObjectKind::IsoCurtain(_))
                    && o.get_type(&t.sprites) == kind
            })
        }))
    })?;
    match there {
        // IsoWindow asks the missing square for its curtain
        None if u.class().name.ends_with("IsoWindow") => return Err(npe()),
        None | Some(true) => return Ok(()),
        Some(false) => {}
    }
    hang_curtain(s, at, 16 + more + 4, north)?;
    take_sheet(s, t, chr)
}

/// `new IsoCurtain(cell, square, "fixtures_windows_curtains_01_" + gid, north)`, added as a special object
fn hang_curtain(s: &Js, at: At, gid: i32, north: bool) -> Result<(), Fail> {
    let o = with_sprites(s, |t| {
        let mut of = |n: i32| {
            t.sprites
                .get_sprite(&format!("fixtures_windows_curtains_01_{n}"))
        };
        let (closed, open) = (of(gid - 4), of(gid));
        let kind = ObjectKind::IsoCurtain(IsoCurtain {
            north,
            open: true,
            closed_sprite: Some(closed),
            open_sprite: Some(open),
        });
        let mut o = IsoObject::new(kind, Some(open));
        o.outline_on_mouseover = true;
        save(&mut o).sprite_id = t.sprites.sprite(open).id;
        Ok(o)
    })?;
    let u = MapObjectObject::loose(at, "zombie.iso.objects.IsoCurtain");
    *u.loose.object.borrow_mut() = Some(Box::new(o));
    let u: Held = u;
    let q = square_object(&s.state, at.0, at.1, at.2);
    add_object(s, &q, &u, -1, true)
}

/// Changes `hasCurtain`, `curtainOpen` and `curtainInside` of a door
fn door_curtain(
    s: &Js,
    o: &MapObjectObject,
    f: impl FnOnce(&mut bool, &mut bool, &mut bool),
) -> Result<(), Fail> {
    let health = new_door_health(s, o)?;
    change(s, o, |o| match class_mut(o, || new_door(health)) {
        ClassSave::Door {
            has_curtain,
            curtain_open,
            curtain_inside,
            ..
        } => {
            f(has_curtain, curtain_open, curtain_inside);
            Ok(())
        }
        _ => Err(npe()),
    })
}

fn door_has_curtain(s: &Js, o: &MapObjectObject) -> Result<bool, Fail> {
    on(s, o, |_, o, _, _| {
        let class = o.save.as_ref().map(|v| &v.class);
        Ok(matches!(
            class,
            Some(ClassSave::Door {
                has_curtain: true,
                ..
            })
        ))
    })
}

/// zombie.iso.objects.IsoDoor.addSheet(boolean, IsoGameCharacter)
fn sheet_on_door(
    s: &Js,
    t: &mut KahluaThread,
    u: &Held,
    inside: bool,
    chr: &Held,
) -> Result<(), Fail> {
    let o = map_object(u)?;
    if door_has_curtain(s, o)? {
        return Ok(());
    }
    door_curtain(s, o, |has, open, is_inside| {
        *has = true;
        *is_inside = inside;
        *open = true;
    })?;
    take_sheet(s, t, chr)
}

/// zombie.iso.objects.IsoDoor.addSheet(IsoGameCharacter)
fn sheet_by(s: &Js, t: &mut KahluaThread, u: &Held, chr: &Held) -> Result<(), Fail> {
    let o = map_object(u)?;
    let p: &IsoPlayerObject = as_player(chr)?;
    if door_has_curtain(s, o)? || p.current.borrow().is_none() {
        return Ok(());
    }
    let (x, y, _) = square_of(p);
    let (edge, north) = on(s, o, |_, o, _, t| match &o.kind {
        ObjectKind::IsoDoor(d) => Ok((sprite_edge(o, d, t, false), d.north)),
        _ => Err(npe()),
    })?;
    let inside = match edge {
        D::N => north == (y >= o.at.1),
        D::S => y > o.at.1,
        D::W => north == (x < o.at.0),
        D::E => x > o.at.0,
        _ => return Err(npe()),
    };
    sheet_on_door(s, t, u, inside, chr)
}

fn chr_arg(cf: &FrameRef, i: i32) -> Result<Held, Fail> {
    player_arg(cf, i)?.ok_or_else(npe)
}

/// zombie.iso.objects.IsoWindow.removeSheet: the first curtain of the side that is in a room, and an item of the
/// curtain's name
fn remove_window_sheet(s: &Js, t: &mut KahluaThread, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 1)?;
    let u = receiver(cf)?;
    let o = map_object(&u)?;
    let chr = player_arg(cf, 1)?;
    let north = on(s, o, |_, o, _, _| north_of(o).ok_or_else(npe))?;
    let (x, y, z) = o.at;
    let room = with_tables(s, |g, _| {
        Ok(g.get_grid_square(x, y, z).is_some_and(|q| q.room.is_some()))
    })?;
    let at = match (room, north) {
        (true, _) => o.at,
        (false, true) => (x, y - 1, z),
        (false, false) => (x - 1, y, z),
    };
    let found = with_tables(s, |g, _| {
        let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        let curtain = |o: &IsoObject| o.special && matches!(o.kind, ObjectKind::IsoCurtain(_));
        Ok(q.objects.iter().position(curtain))
    })?;
    let Some(i) = found else { return Ok(0) };
    let Object::Userdata(c) = super::exposed_doors::object_at(s, at, Some(i))? else {
        return Err(npe());
    };
    let name = method(s, t, &c, "getName", &[])?;
    let q = square_object(&s.state, at.0, at.1, at.2);
    super::floor_items::transmit_remove_from(s, t, &q, &c)?;
    if let Some(chr) = chr {
        give_item(s, t, &chr, name)?;
    }
    Ok(0)
}

fn sheet_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("IsoWindow" | "IsoThumpable" | "IsoWindowFrame", "addSheet") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            add_curtain(s, t, &receiver(cf)?, &chr_arg(cf, 1)?)?;
            Ok(0)
        },
        // (chr) or (inside, chr)
        ("IsoDoor", "addSheet") => |s, t, cf, n| {
            let u = receiver(cf)?;
            if n == 3 {
                sheet_on_door(s, t, &u, bool_arg(cf, 1)?, &chr_arg(cf, 2)?)?;
                return Ok(0);
            }
            want_args(n, true, 1)?;
            // nothing without a character
            if let Some(chr) = player_arg(cf, 1)? {
                sheet_by(s, t, &u, &chr)?;
            }
            Ok(0)
        },
        ("IsoWindow", "removeSheet") => remove_window_sheet,
        // IsoDoor.removeSheet
        ("IsoDoor", "removeSheet") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            if door_has_curtain(s, o)? {
                door_curtain(s, o, |has, _, _| *has = false)?;
                give_item(s, t, &chr_arg(cf, 1)?, Object::str("Base.Sheet"))?;
            }
            Ok(0)
        },
        // IsoCurtain.removeSheet
        ("IsoCurtain", "removeSheet") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let at = map_object(&u)?.at;
            let q = square_object(&s.state, at.0, at.1, at.2);
            super::floor_items::transmit_remove_from(s, t, &q, &u)?;
            give_item(s, t, &chr_arg(cf, 1)?, Object::str("Base.Sheet"))?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.iso.IsoObject.setOverlaySprite(String, r, g, b, a, boolean); whether something changed. NOT PORTED: the
/// colour in the world scene's own object (`WorldRequest::Overlay` has only the name; the save has the colour)
fn set_overlay(
    s: &Js,
    o: &MapObjectObject,
    name: Option<String>,
    color: [f32; 4],
) -> Result<bool, Fail> {
    let name = name.filter(|n| !crate::java::trim(n).is_empty());
    let color = (color[0] > -1.0).then_some(color);
    let same = on(s, o, |_, o, _, t| {
        let kept = o.save.as_ref();
        let now = kept.and_then(|v| v.overlay_sprite);
        let same_color = kept.and_then(|v| v.overlay_sprite_color) == color;
        Ok(match (&name, now) {
            (None, now) => now.is_none(),
            (Some(n), Some(r)) => same_color && t.sprites.sprite(r).name.as_ref() == Some(n),
            _ => false,
        })
    })?;
    if same {
        return Ok(false);
    }
    let sprite = match &name {
        Some(n) => Some(with_sprites(s, |t| Ok(t.sprites.get_sprite(n)))?),
        None => None,
    };
    let set = |o: &mut IsoObject| {
        let kept = save(o);
        kept.overlay_sprite = sprite;
        kept.overlay_sprite_color = color;
    };
    if let Some(loose) = o.loose.object.borrow_mut().as_deref_mut() {
        set(loose);
        return Ok(true);
    }
    let (at, index) = (o.at, o.index.get());
    change_at(s, at, index, set)?;
    request(s, WorldRequest::Overlay { at, index, name });
    Ok(true)
}

fn any_method(name: &str) -> Option<Imp> {
    Some(match name {
        // (name[, transmit]) or (name, r, g, b, a[, transmit])
        "setOverlaySprite" => |s, _, cf, n| {
            let mut color = [-1.0; 4];
            match n {
                2 => {}
                3 => drop(bool_arg(cf, 2)?),
                _ => {
                    if n != 7 {
                        want_args(n, true, 5)?;
                    }
                    for (i, v) in (2..).zip(&mut color) {
                        *v = float_arg(cf, i)?;
                    }
                }
            }
            let name = string_arg(cf, 1)?;
            let v = set_overlay(s, map_object(&receiver(cf)?)?, name, color)?;
            if n == 7 {
                return ret_bool(cf, v);
            }
            Ok(0)
        },
        // `square.removeBlood(false, true)`
        "cleanWallBlood" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let at = map_object(&u)?.at;
            let list = square_object(&s.state, at.0, at.1, at.2).objects(s)?;
            let all: Vec<Object> = list.0.borrow().iter().cloned().collect();
            for u in &all {
                let Object::Userdata(u) = u else { continue };
                let o = map_object(u)?;
                let index = o.index.get();
                let bloody = with_tables(s, |g, _| {
                    let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
                    let kept = q.objects.get(index).and_then(|o| o.save.as_ref());
                    Ok(kept.is_some_and(|v| !v.wall_blood_splats.is_empty()))
                })?;
                if bloody {
                    change(s, o, |o| {
                        save(o).wall_blood_splats.clear();
                        Ok(())
                    })?;
                }
            }
            Ok(0)
        },
        // IsoSprite.getFacing
        "getFacing" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let facing = on(s, map_object(&u)?, |_, o, _, t| {
                Ok(o.sprite.and_then(|r| {
                    let p = &t.sprites.sprite(r).properties;
                    p.get(&t.alias, pt::FACING).map(str::to_string)
                }))
            })?;
            let v = match facing.as_deref() {
                Some(f @ ("N" | "S" | "W" | "E")) => s.field("zombie.iso.IsoDirections", f),
                _ => Object::Nil,
            };
            ret(cf, v)
        },
        "isTallHoppable" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let v = on(s, map_object(&u)?, |_, o, _, t| {
                Ok(o.sprite.is_some_and(|r| {
                    let p = &t.sprites.sprite(r).properties;
                    p.has(F::TallHoppableN) || p.has(F::TallHoppableW)
                }))
            })?;
            ret_bool(cf, v)
        },
        // -1 for what is no item on the ground
        "getWorldObjectIndex" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            receiver(cf)?;
            ret_int(cf, -1)
        },
        "setSatChair" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            s.state.sat_chairs.set(&receiver(cf)?, bool_arg(cf, 1)?);
            Ok(0)
        },
        // nothing to send in single player
        "transmitCustomColorToClients" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            receiver(cf)?;
            Ok(0)
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == "zombie.iso.IsoObject" {
        return any_method(name);
    }
    let class = class.strip_prefix("zombie.iso.objects.")?;
    match class {
        // the item's place among the square's items on the ground
        "IsoWorldInventoryObject" if name == "getWorldObjectIndex" => Some(|s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let Object::Userdata(q) = method(s, t, &u, "getSquare", &[])? else {
                return ret_int(cf, -1);
            };
            let Object::Userdata(all) = method(s, t, &q, "getWorldObjects", &[])? else {
                return Err(npe());
            };
            let i = method(s, t, &all, "indexOf", &[Object::Userdata(u)])?;
            ret(cf, i)
        }),
        "IsoZombie" | "IsoDeadBody" | "IsoWorldInventoryObject" => None,
        _ => sheet_method(class, name).or_else(|| any_method(name)),
    }
}
