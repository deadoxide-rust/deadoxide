//! A chunk file read again into the session (`session_world::replace_chunk`): the squares' objects stay the Lua values
//! they were, with their containers. NOT the original's: there Lua and the world share the one IsoWorld, so a script's
//! object lives as long as its square's; here a timed action would go on with a container that no square has any more.
use std::rc::Rc;

use super::exposed_inventory_item::ItemsRoot;
use super::exposed_item_container::MapContainerObject;
use super::exposed_methods::State;
use super::exposed_player::{with_world, GridSquareObject, MapObjectObject};
use super::exposer::{Fail, JavaStatics};
use super::item_place::item_of;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTable;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};

/// What tells an object of a square from the others.
#[derive(PartialEq)]
struct Looks {
    class: &'static str,
    sprite: Option<String>,
    floor_item: Option<i32>,
}

/// An object Lua has had, as it was before its chunk was read again.
pub(super) struct Known {
    object: Rc<MapObjectObject>,
    index: usize,
    looks: Looks,
    mod_data: Option<KahluaTable>,
}

fn saved_mod_data(o: &IsoObject) -> Option<&KahluaTable> {
    match &o.kind {
        ObjectKind::IsoThumpable(t) => t.mod_data.as_ref(),
        _ => o.save.as_ref().and_then(|v| v.mod_data.as_ref()),
    }
}

fn known(s: &JavaStatics, object: Rc<MapObjectObject>) -> Option<Known> {
    if object.corpse.is_some() || object.loose.is_loose() {
        return None;
    }
    let sprite = object.sprite_name(s).ok()?;
    let read = object.with(s, |o, _| {
        let looks = Looks {
            class: o.kind.class_name(),
            sprite,
            floor_item: o.floor_item_id(),
        };
        Ok((looks, saved_mod_data(o).cloned()))
    });
    let (looks, mod_data) = read.ok()?;
    Some(Known {
        index: object.index.get(),
        object,
        looks,
        mod_data,
    })
}

fn listed(q: &GridSquareObject) -> Vec<Rc<MapObjectObject>> {
    let list = q.objects.borrow();
    let list = list.as_ref().map(|l| l.0.borrow());
    let all = list.iter().flat_map(|l| l.iter());
    all.filter_map(|o| match o {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<MapObjectObject>()?
            .weak()
            .upgrade(),
        _ => None,
    })
    .collect()
}

fn squares(state: &State, (wx, wy): (i32, i32)) -> Vec<Rc<GridSquareObject>> {
    let all = state.squares.borrow();
    let here = all.values().filter(|q| (q.x >> 3, q.y >> 3) == (wx, wy));
    here.cloned().collect()
}

fn square_mod_data(s: &JavaStatics, q: &GridSquareObject) -> Option<KahluaTable> {
    let read = with_world(s, |g, _| {
        let q = g.get_grid_square(q.x, q.y, q.z);
        Ok(q.and_then(|q| q.save.as_ref()?.mod_data.clone()))
    });
    read.ok().flatten()
}

/// The squares of a chunk that Lua knows, with the saved tables they had: before the chunk is replaced.
pub(super) fn before(
    s: &JavaStatics,
    chunk: (i32, i32),
) -> Vec<(Rc<GridSquareObject>, Option<KahluaTable>)> {
    let all = squares(&s.state, chunk).into_iter();
    all.map(|q| {
        let now = listed(&q).into_iter().filter_map(|o| known(s, o));
        // those the last file did not have yet, while something still holds them
        let mut before = q.before.borrow_mut();
        before.retain(|k| Rc::strong_count(&k.object) > 1);
        before.extend(now);
        drop(before);
        let table = square_mod_data(s, &q);
        (q, table)
    })
    .collect()
}

/// The same squares once the new chunk is in its place.
pub(super) fn after(
    s: &JavaStatics,
    squares: Vec<(Rc<GridSquareObject>, Option<KahluaTable>)>,
) -> Result<(), Fail> {
    for (q, table) in squares {
        if square_mod_data(s, &q) != table {
            *q.mod_data.borrow_mut() = None;
        }
        let mut before = q.before.take();
        if q.objects.take().is_none() && before.is_empty() {
            continue;
        }
        // the chunk may have lost the square
        let Ok(list) = q.objects(s) else {
            before.iter().for_each(|k| k.object.index.set(usize::MAX));
            *q.before.borrow_mut() = before;
            continue;
        };
        let mut now: Vec<_> = listed(&q)
            .into_iter()
            .map(|o| known(s, o).map(|k| (k, None)))
            .collect();
        let same = |k: &Known, n: &Known| k.looks == n.looks;
        #[allow(clippy::type_complexity)]
        let tests: [&dyn Fn(&Known, &Known) -> bool; 3] = [
            &|k, n| same(k, n) && k.index == n.index,
            &same,
            // its sprite changed (a door, a stove)
            &|k, n| {
                let (a, b) = (&k.looks, &n.looks);
                k.index == n.index && a.class == b.class && a.floor_item == b.floor_item
            },
        ];
        for test in tests {
            for (n, found) in now.iter_mut().flatten().filter(|n| n.1.is_none()) {
                let at = before.iter().position(|k| test(k, n));
                *found = at.map(|i| before.remove(i));
            }
        }
        for (i, n) in now.into_iter().enumerate() {
            let Some((new, Some(old))) = n else { continue };
            old.object.index.set(i);
            keep(s, &old, &new)?;
            list.0.borrow_mut()[i] = Object::Userdata(old.object);
        }
        before.iter().for_each(|k| k.object.index.set(usize::MAX));
        *q.before.borrow_mut() = before;
    }
    Ok(())
}

/// The old value takes what the file has that the session did not.
fn keep(s: &JavaStatics, old: &Known, new: &Known) -> Result<(), Fail> {
    let o = &old.object;
    if old.mod_data != new.mod_data {
        *o.mod_data.borrow_mut() = None;
    }
    if let Some(u) = &*o.floor_item.borrow() {
        let item = o.with(s, |o, _| {
            Ok(match o.save.as_ref().map(|v| &v.class) {
                Some(ClassSave::WorldInventory(w)) => w.item.clone(),
                _ => None,
            })
        })?;
        let place = item_of(u)?.place();
        if let (Some(item), ItemsRoot::Loose(l)) = (item, &place.owner) {
            let mut c = l.c.borrow_mut();
            if let ([0], [mine]) = (&place.path[..], &mut c.items[..]) {
                if same_items(std::slice::from_ref(mine), std::slice::from_ref(&item)) {
                    *mine = item;
                }
            }
        }
    }
    let Some(mine) = o.containers.take() else {
        return Ok(());
    };
    let mut now = o.containers(s)?;
    for (now, mine) in now.iter_mut().zip(mine) {
        if keep_container(&mine, now) {
            *now = mine;
        }
    }
    *o.containers.borrow_mut() = Some(now);
    Ok(())
}

/// Whether Lua's container stays: with what the session did to it that the file does not have yet, or with the file's
/// contents when they are the same items.
fn keep_container(mine: &MapContainerObject, file: &MapContainerObject) -> bool {
    let file = file.c.borrow();
    let mut c = mine.c.borrow_mut();
    if c.r#type != file.r#type {
        return false;
    }
    if c.raw == file.raw {
        mine.older.borrow_mut().clear();
        return true;
    }
    if mine.changed.get() || mine.older.borrow().contains(&file.raw) {
        return true;
    }
    let same = same_items(&c.items, &file.items);
    if same {
        c.clone_from(&file);
    }
    same
}

/// The same items at the same places, in the bags too: the Lua values of the items know them by their places.
fn same_items(a: &[InventoryItem], b: &[InventoryItem]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.id == b.id
                && match (&a.kind, &b.kind) {
                    (ItemKind::Container(a), ItemKind::Container(b)) => {
                        same_items(&a.container.items, &b.container.items)
                    }
                    (ItemKind::Container(_), _) | (_, ItemKind::Container(_)) => false,
                    _ => true,
                }
        })
}
