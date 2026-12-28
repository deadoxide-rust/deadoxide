//! zombie.iso.IsoChunk.doLoadGridsquare in the menu session, for what Lua hears of a chunk that came in: the functions
//! of MapObjects.OnLoadWithSprite on their objects, then the event LoadGridsquare of every square with objects.
//!
//! NOT PORTED here: the rest of doLoadGridsquare (the scene loads the chunk; `generator::new_grid_squares` has the
//! part of MapObjects.newGridSquare).
use std::rc::Rc;

use super::exposed_doors::object_at;
use super::exposed_player::{square_object, with_tables};
use super::exposer::{Fail, JavaStatics};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Throwable};
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::ObjectKind;

/// zombie.Lua.MapObjects.loadGridSquare of every square of the chunk, by level, x, y, each followed by its
/// `LoadGridsquare`.
pub(super) fn load_grid_squares(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    (wx, wy): (i32, i32),
) -> Result<(), Fail> {
    let env = s.env()?;
    let heard = s
        .events
        .check_event("LoadGridsquare", &env)
        .map_err(Fail::Lua)?
        .is_some();
    let registered = !s.state.map_objects.borrow().on_load.is_empty();
    if !heard && !registered {
        return Ok(());
    }
    // the squares with objects, each with its objects that have a registered sprite
    let squares = with_tables(s, |g, tables| {
        let map_objects = s.state.map_objects.borrow();
        let mut squares = Vec::new();
        for z in -32..32 {
            for (x, y) in (0..64).map(|i| (wx * 8 + i / 8, wy * 8 + i % 8)) {
                let Some(q) = g.get_grid_square(x, y, z) else {
                    continue;
                };
                if q.objects.is_empty() {
                    continue;
                }
                let mut found = Vec::new();
                for (i, o) in q.objects.iter().enumerate() {
                    if matches!(o.kind, ObjectKind::IsoWorldInventoryObject) {
                        continue;
                    }
                    let name = o
                        .sprite
                        .and_then(|r| tables.sprites.sprite(r).name.as_deref());
                    if let Some(c) = name.and_then(|n| map_objects.on_load.get(n)) {
                        found.push((i, c.functions.clone()));
                    }
                }
                squares.push(((x, y, z), found));
            }
        }
        Ok(squares)
    })?;
    let mut first = Ok(());
    for (at, found) in squares {
        // the objects as they were before the first function: one that is gone is passed over
        let mut objects = Vec::with_capacity(found.len());
        for (index, functions) in found {
            objects.push((object_at(s, at, Some(index))?, index, functions));
        }
        for (obj, index, functions) in objects {
            for f in functions {
                if !same(&object_at(s, at, Some(index))?, &obj) {
                    break;
                }
                let r = t
                    .pcall_args(&f, std::slice::from_ref(&obj))
                    .map_err(Fail::Lua)?;
                if !matches!(r.first(), Some(Object::Boolean(true))) {
                    let why = r.get(1).map(Object::java_to_string).unwrap_or_default();
                    first = first.and(Err(Fail::Lua(Throwable::runtime(why))));
                }
            }
        }
        if heard {
            let square = Object::Userdata(square_object(&s.state, at.0, at.1, at.2));
            s.events
                .trigger_event("LoadGridsquare", &env, t, &[square])
                .map_err(Fail::Lua)?;
        }
    }
    first
}

fn same(a: &Object, b: &Object) -> bool {
    matches!((a, b), (Object::Userdata(a), Object::Userdata(b)) if Rc::ptr_eq(a, b))
}

/// zombie.Lua.MapObjects.newGridSquare and then loadGridSquare of one square: the functions of the sprites of its objects
/// as they were. An object that is gone, or that has another sprite, gets no more of them.
pub(super) fn new_and_load_square(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    at: (i32, i32, i32),
) -> Result<(), Fail> {
    let mut first = Ok(());
    for new in [true, false] {
        let objects = square_object(&s.state, at.0, at.1, at.2).objects(s)?;
        let objects = objects.0.borrow().clone();
        for obj in objects {
            let Object::Userdata(u) = &obj else { continue };
            let Ok(o) = super::exposed_doors::map_object(u) else {
                continue;
            };
            let sprite = |list: &Rc<super::exposed_methods::ArrayListObject>| {
                let here = list.0.borrow().iter().any(|v| same(v, &obj));
                here.then(|| o.sprite_name(s).ok().flatten()).flatten()
            };
            let list = square_object(&s.state, at.0, at.1, at.2).objects(s)?;
            let Some(name) = sprite(&list) else { continue };
            let functions = {
                let m = s.state.map_objects.borrow();
                let all = if new { &m.on_new } else { &m.on_load };
                all.get(&name).map(|c| c.functions.clone())
            };
            for f in functions.into_iter().flatten() {
                let r = t
                    .pcall_args(&f, std::slice::from_ref(&obj))
                    .map_err(Fail::Lua)?;
                if !matches!(r.first(), Some(Object::Boolean(true))) {
                    let why = r.get(1).map(Object::java_to_string).unwrap_or_default();
                    first = first.and(Err(Fail::Lua(Throwable::runtime(why))));
                }
                if sprite(&list).as_ref() != Some(&name) {
                    break;
                }
            }
        }
    }
    first
}
