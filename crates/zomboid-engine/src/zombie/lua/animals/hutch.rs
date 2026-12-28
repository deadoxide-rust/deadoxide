//! zombie.iso.objects.IsoHutch and its NestBox as Lua values. The Lua value of a hutch is the object on its square;
//! what is inside is the live animals' ([`LiveAnimals::hutches`]), by the square of the master object. A hutch that
//! came with its chunk is taken over the first time something asks for it (or by the host's tick, in a zone), and
//! [`store`] writes it back into the object, which is what the chunk saves.
use std::rc::Rc;

use super::super::building::{add_object, change, save};
use super::super::exposed_doors::{map_object, square_or_nil};
use super::super::exposed_inventory_item::item_arg;
use super::super::exposed_item_container::MapContainerObject;
use super::super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, table_arg, this,
    type_error, ud, want_args,
};
use super::super::exposed_player::{square_object, with_tables, MapObjectObject};
use super::super::exposed_sprites::with_sprites;
use super::super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::super::floor_items::{transmit_remove_from, with_factory};
use super::super::item_place::{loose_item, read_item};
use super::objects::{hutch_save, list, object_of, square_at};
use super::{animal, object, object_or_nil, on_all, on_animal, thrown, with_live};
use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Userdata};
use crate::zombie::characters::animals::iso_animal::IsoAnimal;
use crate::zombie::characters::animals::live::ground::{ItemKey, Key, Square};
use crate::zombie::characters::animals::live::hutch::{HutchDef, IsoHutch};
use crate::zombie::inventory::inventory_item::InventoryItem;
use crate::zombie::iso::chunk_save::{ClassSave, WORLD_VERSION};
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::objects::animal_objects::{HutchMasterSave, HutchSave, NestBoxSave};

pub const HUTCH: &str = "zombie.iso.objects.IsoHutch";
const NEST_BOX: &str = "zombie.iso.objects.IsoHutch$NestBox";
const HASH_MAP: &str = "java.util.HashMap";

/// One nest box of a hutch
pub struct NestBoxObject {
    hutch: Square,
    index: usize,
}

/// `animalInside`: the Lua asks its size and walks its values
pub struct InsideObject(Square);

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", $class, hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
userdata!(NestBoxObject, NEST_BOX);
userdata!(InsideObject, HASH_MAP);

fn str_of(t: &TableRef, key: &str) -> Result<Option<String>, Fail> {
    let v = KahluaTableImpl::rawget_str(t, key).map_err(Fail::Lua)?;
    Ok(v.filter(|v| !v.is_empty()))
}
fn int_of(t: &TableRef, key: &str) -> Result<i32, Fail> {
    KahluaTableImpl::rawget_int_of(t, key).map_err(Fail::Lua)
}
/// The tables of a list `def[key]`, none without it
fn rows(def: &TableRef, key: &str) -> Result<Vec<TableRef>, Fail> {
    let list = KahluaTableImpl::rawget_table(def, key).map_err(Fail::Lua)?;
    let all = list.iter().flat_map(KahluaTableImpl::iterate_snapshot);
    let row = |(_, v)| match v {
        Object::Table(t) => Some(t),
        _ => None,
    };
    Ok(all.filter_map(row).collect())
}

fn def_of_table(def: &TableRef) -> Result<HutchDef, Fail> {
    Ok(HutchDef {
        name: str_of(def, "name")?.unwrap_or_default(),
        max_animals: int_of(def, "maxAnimals")?,
        max_nest_box: int_of(def, "maxNestBox")?,
        enter_spot: (int_of(def, "enterSpotX")?, int_of(def, "enterSpotY")?),
    })
}

/// zombie.iso.objects.IsoHutch.getDefFromSprite
fn def_from_sprite(s: &Rc<JavaStatics>, sprite: &str) -> Result<Option<TableRef>, Fail> {
    if sprite.is_empty() {
        return Ok(None);
    }
    let all = KahluaTableImpl::rawget_table(&s.env()?, "HutchDefinitions").map_err(Fail::Lua)?;
    let Some(all) = all else { return Ok(None) };
    for def in rows(&all, "hutchs")? {
        if str_of(&def, "baseSprite")?.as_deref() == Some(sprite) {
            return Ok(Some(def));
        }
        for (list, names) in [
            ("extraSprites", ["sprite", "spriteOpen"]),
            ("eggHatchDoors", ["sprite", "closedSprite"]),
        ] {
            for row in rows(&def, list)? {
                for name in names {
                    if str_of(&row, name)?.as_deref() == Some(sprite) {
                        return Ok(Some(def));
                    }
                }
            }
        }
    }
    Ok(None)
}

/// The square of the master of a hutch object, taken over from its chunk when it is new here.
fn master(s: &Rc<JavaStatics>, t: &mut KahluaThread, u: &Rc<dyn Userdata>) -> Result<Square, Fail> {
    let o = map_object(u)?;
    let v = hutch_save(s, o)?;
    let at = if v.master.is_some() { o.at } else { v.linked };
    take_over(s, t, at)?;
    Ok(at)
}

/// The master of the hutch whose object is this argument
pub fn arg(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    i: i32,
) -> Result<Square, Fail> {
    match cf.get(i) {
        Object::Userdata(u) if u.class().name == HUTCH => master(s, t, &u),
        Object::Nil => Err(npe()),
        o => Err(type_error(HUTCH, &o)),
    }
}

/// The hutch object of a master square
pub fn object_at(s: &Rc<JavaStatics>, at: Option<Square>) -> Result<Object, Fail> {
    let Some(at) = at else {
        return Ok(Object::Nil);
    };
    // the master, not the slave that stands on the same square
    let all = square_hutches(s, at)?;
    for u in all {
        if hutch_save(s, map_object(&u)?)?.master.is_some() {
            return Ok(Object::Userdata(u));
        }
    }
    Ok(Object::Nil)
}

/// zombie.iso.objects.IsoHutch.getHutch(x, y, z)
pub fn first_hutch(s: &Rc<JavaStatics>, at: Square) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    Ok(square_hutches(s, at)?.into_iter().next())
}

/// The hutch objects of a square, in order
fn square_hutches(s: &Rc<JavaStatics>, at: Square) -> Result<Vec<Rc<dyn Userdata>>, Fail> {
    use crate::zombie::iso::iso_grid_square::GetSquare;
    let indices = with_tables(s, |g, _| {
        let q = g.get_grid_square(at.0, at.1, at.2);
        let all = q.iter().flat_map(|q| q.objects.iter().enumerate());
        Ok(all
            .filter(|(_, o)| matches!(o.kind, ObjectKind::IsoHutch))
            .map(|(i, _)| i)
            .collect::<Vec<_>>())
    })?;
    let mut all = Vec::new();
    for i in indices {
        if let Object::Userdata(u) = super::super::exposed_doors::object_at(s, at, Some(i))? {
            all.push(u);
        }
    }
    Ok(all)
}

/// The end of zombie.iso.objects.IsoHutch.load, the first time a hutch of a loaded chunk is asked for: its animals and
/// eggs come to life.
pub fn take_over(s: &Rc<JavaStatics>, t: &mut KahluaThread, at: Square) -> Result<(), Fail> {
    if on_all(s, |live| live.hutches.contains_key(&at))? {
        return Ok(());
    }
    let Object::Userdata(u) = object_at(s, Some(at))? else {
        return Err(npe());
    };
    let v = hutch_save(s, map_object(&u)?)?;
    let v = v.master.ok_or_else(npe)?;
    let def = def_from_sprite(s, &v.sprite_name)?;
    let def =
        def.ok_or_else(|| thrown("java.io.IOException: hutch definition not found".into()))?;
    let mut hutch = IsoHutch::new(at, def_of_table(&def)?);
    hutch.open = v.open;
    hutch.open_egg_hatch = v.open_egg_hatch;
    hutch.hutch_dirt = v.hutch_dirt;
    hutch.nest_box_dirt = v.nest_box_dirt;
    let mut eggs = Vec::new();
    for nest in &v.nest_boxes {
        let mut all: Vec<ItemKey> = Vec::new();
        for egg in &nest.eggs {
            let item = with_factory(s, |f| {
                InventoryItem::load_item(&mut ByteBuffer::wrap(egg), WORLD_VERSION, f)
            })?;
            if let Some(item) = item {
                let u = loose_item(item)?;
                if u.class().name.ends_with(".Food") {
                    all.push(s.state.live_animals.items.key(&u)?);
                }
            }
        }
        eggs.push(all);
    }
    with_live(s, t, |live, cx| {
        let env = cx.tick.env;
        let mut animals = Vec::new();
        let mut b = ByteBuffer::wrap(&v.animals.1);
        for _ in 0..v.animals.0 {
            IsoAnimal::read_header(&mut b)?;
            animals.push(IsoAnimal::load(
                &mut b,
                WORLD_VERSION,
                cx.defs,
                &env,
                cx.rand,
            )?);
        }
        let mut nests = Vec::new();
        for (nest, eggs) in v.nest_boxes.iter().zip(eggs) {
            let animal = nest.animal.as_ref().map(|bytes| {
                let mut b = ByteBuffer::wrap(bytes);
                IsoAnimal::load(&mut b, WORLD_VERSION, cx.defs, &env, cx.rand)
            });
            nests.push((eggs, animal.transpose()?));
        }
        live.load_hutch(hutch, animals, nests, cx)
    })
}

/// zombie.iso.objects.IsoHutch.save: what the live hutch holds goes back into its object
pub fn store(s: &Rc<JavaStatics>, at: Square) -> Result<(), Fail> {
    let Object::Userdata(u) = object_at(s, Some(at))? else {
        return Ok(());
    };
    let o = map_object(&u)?;
    let sprite_name = o.sprite_name(s)?.unwrap_or_default();
    let now = super::now_millis(s);
    let items = &s.state.live_animals.items;
    let v = on_all(s, |live| {
        let h = live.hutches.get(&at)?;
        let bytes = |key: &Key, serialize: bool| {
            let mut w = ByteBufferWriter::new();
            if let Some(a) = live.get(*key) {
                a.animal.save(&mut w, serialize, now);
            }
            w.bytes().to_vec()
        };
        let mut animals = Vec::new();
        for key in h.animal_inside.values() {
            animals.extend(bytes(key, true));
        }
        let nest = |n: &crate::zombie::characters::animals::live::hutch::NestBox| {
            let egg = |key: &ItemKey| {
                let u = items.get(*key)?;
                let mut w = ByteBufferWriter::new();
                let done = read_item(&u, |i| i.save_item_with_size(&mut w).map_err(thrown));
                super::failed(s, done).map(|()| w.bytes().to_vec())
            };
            NestBoxSave {
                eggs: n.eggs.iter().filter_map(egg).collect(),
                animal: n.animal.as_ref().map(|k| bytes(k, false)),
            }
        };
        Some(HutchMasterSave {
            sprite_name,
            open: h.open,
            open_egg_hatch: h.open_egg_hatch,
            saved: h.square,
            animals: (h.animal_inside.len() as i8, animals),
            hutch_dirt: h.hutch_dirt,
            nest_box_dirt: h.nest_box_dirt,
            nest_boxes: h.nest_boxes.iter().map(nest).collect(),
        })
    })?;
    let Some(v) = v else { return Ok(()) };
    change(s, o, |o| {
        save(o).class = ClassSave::Hutch(HutchSave {
            linked: (0, 0, 0),
            master: Some(Box::new(v)),
        });
        Ok(())
    })
}

/// A new hutch object, on its square at once
fn put_object(
    s: &Rc<JavaStatics>,
    at: Square,
    sprite: &str,
    class: HutchSave,
) -> Result<Rc<MapObjectObject>, Fail> {
    let object = with_sprites(s, |t| {
        let r = t.sprites.get_sprite(sprite);
        let mut o = IsoObject::new(ObjectKind::IsoHutch, Some(r));
        let all = save(&mut o);
        all.sprite_id = t.sprites.sprite(r).id;
        all.class = ClassSave::Hutch(class);
        Ok(o)
    })?;
    let o = MapObjectObject::loose(at, HUTCH);
    *o.loose.object.borrow_mut() = Some(Box::new(object));
    let u: Rc<dyn Userdata> = o.clone();
    let q = square_object(&s.state, at.0, at.1, at.2);
    add_object(s, &q, &u, -1, true)?;
    // AddSpecialObject does not make the containers a sprite has, and no hutch sprite has one
    let _: Vec<Rc<MapContainerObject>> = o.containers(s)?;
    Ok(o)
}

/// zombie.iso.objects.IsoHutch(sq, north, mainSprite, def, linkedSq)
fn new_hutch(
    s: &Rc<JavaStatics>,
    at: Square,
    sprite: &str,
    def: Option<TableRef>,
    linked: Option<Square>,
) -> Result<Rc<MapObjectObject>, Fail> {
    if let Some(linked) = linked {
        let class = HutchSave {
            linked,
            master: None,
        };
        return put_object(s, at, sprite, class);
    }
    let class = HutchSave {
        linked: (0, 0, 0),
        master: Some(Box::new(HutchMasterSave {
            sprite_name: sprite.to_string(),
            saved: at,
            ..HutchMasterSave::default()
        })),
    };
    let o = put_object(s, at, sprite, class)?;
    let Some(def) = def else { return Ok(o) };
    let extra = rows(&def, "extraSprites")?;
    if extra.is_empty() {
        return Ok(o);
    }
    let hutch = IsoHutch::new(at, def_of_table(&def)?);
    on_all(s, |live| {
        live.hutches.insert(at, hutch);
        let zone = live.zone_at(at);
        if let Some(zone) = zone.and_then(|z| live.zone_mut(z)) {
            if !zone.hutchs.contains(&at) {
                zone.hutchs.push(at);
            }
        }
    })?;
    for row in extra {
        let to = (
            at.0 + int_of(&row, "xoffset")?,
            at.1 + int_of(&row, "yoffset")?,
            at.2,
        );
        if super::is_loaded(s, to)? {
            let sprite = str_of(&row, "sprite")?.unwrap_or_default();
            new_hutch(s, to, &sprite, None, Some(at))?;
        }
    }
    Ok(o)
}

/// The sprites of zombie.iso.objects.IsoHutch.toggleDoor and toggleEggHatchDoor
pub fn show_doors(
    s: &Rc<JavaStatics>,
    at: Square,
    open: bool,
    egg_hatch: bool,
) -> Result<(), Fail> {
    let Object::Userdata(u) = object_at(s, Some(at))? else {
        return Ok(());
    };
    let v = hutch_save(s, map_object(&u)?)?;
    let base = v.master.map(|m| m.sprite_name).unwrap_or_default();
    let Some(def) = def_from_sprite(s, &base)? else {
        return Err(npe());
    };
    let (list, closed_key, open_key) = if egg_hatch {
        ("eggHatchDoors", "closedSprite", "sprite")
    } else {
        ("extraSprites", "sprite", "spriteOpen")
    };
    for row in rows(&def, list)? {
        let (closed, opened) = (str_of(&row, closed_key)?, str_of(&row, open_key)?);
        let (Some(closed), Some(opened)) = (closed, opened) else {
            continue;
        };
        let (from, to) = if open {
            (closed, opened)
        } else {
            (opened, closed)
        };
        let dz = if egg_hatch {
            int_of(&row, "zoffset")?
        } else {
            0
        };
        let sq = (
            at.0 + int_of(&row, "xoffset")?,
            at.1 + int_of(&row, "yoffset")?,
            at.2 + dz,
        );
        if !super::is_loaded(s, sq)? {
            continue;
        }
        let sprite = with_sprites(s, |t| {
            let r = t.sprites.get_sprite(&to);
            Ok((r, t.sprites.sprite(r).id))
        })?;
        for u in square_hutches(s, sq)? {
            let o = map_object(&u)?;
            if o.sprite_name(s)?.as_deref() != Some(from.as_str()) {
                continue;
            }
            change(s, o, |o| {
                o.sprite = Some(sprite.0);
                let all = save(o);
                all.sprite_id = sprite.1;
                if let (true, ClassSave::Hutch(h)) = (egg_hatch, &mut all.class) {
                    if let Some(m) = h.master.as_deref_mut() {
                        m.sprite_name.clone_from(&to);
                    }
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}

/// zombie.iso.objects.IsoHutch.removeHutch: every hutch object within two squares
fn remove_hutch(s: &Rc<JavaStatics>, t: &mut KahluaThread, at: Square) -> Result<(), Fail> {
    with_live(s, t, |live, cx| live.remove_hutch(at, cx))?;
    for x in at.0 - 2..at.0 + 3 {
        for y in at.1 - 2..at.1 + 3 {
            let sq = (x, y, at.2);
            if !super::is_loaded(s, sq)? {
                continue;
            }
            for u in square_hutches(s, sq)? {
                let v = hutch_save(s, map_object(&u)?)?;
                // getHutchTiles(this): those of this hutch
                if (v.master.is_some() && sq == at) || v.linked == at {
                    let q = square_object(&s.state, sq.0, sq.1, sq.2);
                    transmit_remove_from(s, t, &q, &u)?;
                }
            }
        }
    }
    Ok(())
}

fn receiver(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
) -> Result<(Rc<dyn Userdata>, Square), Fail> {
    let u = this::<MapObjectObject>(cf)?;
    let at = master(s, t, &u)?;
    Ok((u, at))
}

fn read<R>(s: &Rc<JavaStatics>, at: Square, f: impl FnOnce(&mut IsoHutch) -> R) -> Result<R, Fail> {
    on_all(s, |live| live.hutches.get_mut(&at).map(f))?.ok_or_else(npe)
}

macro_rules! get {
    ($ret:ident, $f:expr) => {
        |s, t, cf, n| {
            want_args(n, true, 0)?;
            let (_, at) = receiver(s, t, cf)?;
            let v = read(s, at, $f)?;
            $ret(cf, v)
        }
    };
}

/// A dead animal of a hutch as its IsoDeadBody
fn body_in(s: &Rc<JavaStatics>, t: &mut KahluaThread, key: Key) -> Result<Object, Fail> {
    let had = s
        .state
        .live_animals
        .hutch_bodies
        .borrow()
        .get(&key)
        .cloned();
    let body = match had {
        Some(body) => body,
        None => {
            let body = super::corpse::body_of(s, t, key)?;
            let mut all = s.state.live_animals.hutch_bodies.borrow_mut();
            all.insert(key, body.clone());
            body
        }
    };
    Ok(Object::Userdata(body))
}

fn hutch_method(name: &str) -> Option<Imp> {
    Some(match name {
        "sync" | "transmitCompleteItemToClients" | "reforceUpdate" => |_, _, cf, n| {
            // to the clients of a server; HutchManager's list follows the loaded hutches here
            want_args(n, true, 0)?;
            this::<MapObjectObject>(cf)?;
            Ok(0)
        },
        "getHutch" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<MapObjectObject>(cf)?;
            let v = hutch_save(s, map_object(&u)?)?;
            if v.master.is_some() {
                return ret(cf, Object::Userdata(u));
            }
            // the first hutch of the linked square, as the original
            let first = object_of(s, v.linked, "IsoHutch")?;
            ret(cf, first.map_or(Object::Nil, Object::Userdata))
        },
        "isSlave" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<MapObjectObject>(cf)?;
            ret_bool(cf, hutch_save(s, map_object(&u)?)?.master.is_none())
        },
        "getEntrySq" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let (_, at) = receiver(s, t, cf)?;
            let entry = read(s, at, |h| h.entry())?;
            let entry = super::is_loaded(s, entry)?.then_some(entry);
            ret(cf, square_or_nil(s, entry))
        },
        "isOpen" => get!(ret_bool, |h| h.open),
        "isDoorClosed" => get!(ret_bool, |h| !h.open),
        "isEggHatchDoorOpen" => get!(ret_bool, |h| h.open_egg_hatch),
        "isEggHatchDoorClosed" => get!(ret_bool, |h| !h.open_egg_hatch),
        "isAllDoorClosed" => get!(ret_bool, |h| !h.open && !h.open_egg_hatch),
        "getMaxAnimals" => get!(ret_int, |h| h.def.max_animals),
        "getMaxNestBox" => get!(ret_int, |h| h.def.max_nest_box),
        "getEnterSpotX" => get!(ret_int, |h| h.def.enter_spot.0),
        "getEnterSpotY" => get!(ret_int, |h| h.def.enter_spot.1),
        "getHutchDirt" => get!(ret_float, |h| h.hutch_dirt),
        "getNestBoxDirt" => get!(ret_float, |h| h.nest_box_dirt),
        "haveRoomForNewEggs" => get!(ret_bool, |h| h.have_room_for_new_eggs()),
        "haveEggHatchDoor" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let (_, at) = receiver(s, t, cf)?;
            let Object::Userdata(u) = object_at(s, Some(at))? else {
                return Err(npe());
            };
            let sprite = map_object(&u)?.sprite_name(s)?.unwrap_or_default();
            let def = def_from_sprite(s, &sprite)?.ok_or_else(npe)?;
            ret_bool(cf, !rows(&def, "eggHatchDoors")?.is_empty())
        },
        "setHutchDirt" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let ((_, at), v) = (receiver(s, t, cf)?, float_arg(cf, 1)?);
            read(s, at, |h| h.hutch_dirt = v)?;
            Ok(0)
        },
        "setNestBoxDirt" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let ((_, at), v) = (receiver(s, t, cf)?, float_arg(cf, 1)?);
            read(s, at, |h| h.nest_box_dirt = v)?;
            Ok(0)
        },
        "toggleDoor" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let (_, at) = receiver(s, t, cf)?;
            with_live(s, t, |live, cx| {
                live.toggle_hutch_door(at);
                live.call_animals_to_hutch(at, cx);
                Ok(())
            })?;
            Ok(0)
        },
        "toggleEggHatchDoor" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let (_, at) = receiver(s, t, cf)?;
            with_live(s, t, |live, _| {
                live.toggle_egg_hatch_door(at);
                Ok(())
            })?;
            Ok(0)
        },
        "getAnimalInside" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let (_, at) = receiver(s, t, cf)?;
            ret(cf, ud(Rc::new(InsideObject(at))))
        },
        "getAnimal" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let ((_, at), i) = (receiver(s, t, cf)?, int_arg(cf, 1)?);
            let k = read(s, at, |h| h.animal_inside.get(&i).copied())?;
            ret(cf, object_or_nil(s, k))
        },
        "getDeadBody" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let ((_, at), i) = (receiver(s, t, cf)?, int_arg(cf, 1)?);
            let k = read(s, at, |h| h.dead_bodies_inside.get(&i).copied())?;
            let body = k.map(|k| body_in(s, t, k)).transpose()?;
            ret(cf, body.unwrap_or(Object::Nil))
        },
        "getAnimalInNestBox" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let ((_, at), i) = (receiver(s, t, cf)?, int_arg(cf, 1)?);
            let i = usize::try_from(i).map_err(|_| npe())?;
            let k = read(s, at, |h| h.nest_boxes.get(i).map(|n| n.animal))?;
            ret(cf, object_or_nil(s, k.ok_or_else(npe)?))
        },
        "getNestBox" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let ((_, hutch), i) = (receiver(s, t, cf)?, int_arg(cf, 1)?);
            let count = read(s, hutch, |h| h.nest_boxes.len())?;
            match usize::try_from(i).ok().filter(|i| *i < count) {
                Some(index) => ret(cf, ud(Rc::new(NestBoxObject { hutch, index }))),
                None => ret(cf, Object::Nil),
            }
        },
        "addAnimalInside" => |s, t, cf, n| {
            // (animal) and (animal, sync)
            if n != 3 {
                want_args(n, true, 1)?;
            }
            let ((_, at), id) = (receiver(s, t, cf)?, animal::arg(cf, 1)?);
            let done = with_live(s, t, |live, cx| live.add_animal_inside(at, id, cx))?;
            ret_bool(cf, done)
        },
        "addAnimalInNestBox" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let ((_, at), id) = (receiver(s, t, cf)?, animal::arg(cf, 1)?);
            let done = with_live(s, t, |live, cx| Ok(live.add_animal_in_nest_box(at, id, cx)))?;
            ret_bool(cf, done)
        },
        "removeAnimal" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let ((_, at), id) = (receiver(s, t, cf)?, animal::arg(cf, 1)?);
            on_animal(s, id, |_| ())?;
            on_all(s, |live| live.hutch_remove_animal(at, id))?;
            s.state.live_animals.hutch_bodies.borrow_mut().remove(&id);
            Ok(0)
        },
        "tryFindAndRemoveAnimalFromNestBox" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let ((_, at), id) = (receiver(s, t, cf)?, animal::arg(cf, 1)?);
            with_live(s, t, |live, cx| {
                live.try_find_and_remove_animal_from_nest_box(at, id, cx);
                Ok(())
            })?;
            Ok(0)
        },
        "killAnimal" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let ((_, at), id) = (receiver(s, t, cf)?, animal::arg(cf, 1)?);
            on_animal(s, id, |_| ())?;
            on_all(s, |live| live.kill_animal_in_hutch(at, id))?;
            Ok(0)
        },
        "releaseAllAnimals" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let (_, at) = receiver(s, t, cf)?;
            with_live(s, t, |live, cx| {
                let all = live.hutches.get(&at).map(|h| h.animal_inside.clone());
                for id in all.unwrap_or_default().into_values() {
                    live.release_animal(at, id, cx);
                }
                Ok(())
            })?;
            Ok(0)
        },
        "removeHutch" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let (_, at) = receiver(s, t, cf)?;
            remove_hutch(s, t, at)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn nest_box<R>(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&mut Vec<ItemKey>, usize) -> R,
) -> Result<R, Fail> {
    let u = this::<NestBoxObject>(cf)?;
    let o = u.as_any().downcast_ref::<NestBoxObject>().ok_or_else(npe)?;
    let r = read(s, o.hutch, |h| {
        h.nest_boxes
            .get_mut(o.index)
            .map(|n| f(&mut n.eggs, o.index))
    })?;
    r.ok_or_else(npe)
}

fn nest_box_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getIndex" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, nest_box(s, cf, |_, i| i as i32)?)
        },
        "getEggsNb" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, nest_box(s, cf, |eggs, _| eggs.len() as i32)?)
        },
        "getEgg" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let egg = nest_box(s, cf, |eggs, _| eggs.get(i as usize).copied())?;
            let egg = egg.ok_or_else(|| out_of_bounds(i))?;
            let u = s.state.live_animals.items.get(egg);
            ret(cf, u.map_or(Object::Nil, Object::Userdata))
        },
        "addEgg" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let egg = s.state.live_animals.items.key(&item_arg(cf, 1)?)?;
            nest_box(s, cf, |eggs, _| eggs.push(egg))?;
            Ok(0)
        },
        "removeEgg" => |s, _, cf, n| {
            // removeEgg(int) gives the egg, removeEgg(Food) whether it was there
            want_args(n, true, 1)?;
            if let Object::Number(i) = cf.get(1) {
                let i = i as i32;
                let egg = nest_box(s, cf, |eggs, _| {
                    let i = usize::try_from(i).ok().filter(|i| *i < eggs.len());
                    i.map(|i| eggs.remove(i))
                })?;
                let egg = egg.ok_or_else(|| out_of_bounds(i))?;
                let u = s.state.live_animals.items.get(egg);
                return ret(cf, u.map_or(Object::Nil, Object::Userdata));
            }
            let egg = s.state.live_animals.items.key(&item_arg(cf, 1)?)?;
            let had = nest_box(s, cf, |eggs, _| {
                let i = eggs.iter().position(|e| *e == egg);
                i.map(|i| eggs.remove(i)).is_some()
            })?;
            ret_bool(cf, had)
        },
        _ => return None,
    })
}

fn out_of_bounds(i: i32) -> Fail {
    thrown(format!(
        "java.lang.IndexOutOfBoundsException: Index {i} out of bounds"
    ))
}

fn inside_method(name: &str) -> Option<Imp> {
    fn keys(s: &Rc<JavaStatics>, cf: &FrameRef) -> Result<Vec<(i32, Key)>, Fail> {
        let u = this::<InsideObject>(cf)?;
        let o = u.as_any().downcast_ref::<InsideObject>().ok_or_else(npe)?;
        read(s, o.0, |h| {
            h.animal_inside.iter().map(|(i, k)| (*i, *k)).collect()
        })
    }
    Some(match name {
        "size" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, keys(s, cf)?.len() as i32)
        },
        "isEmpty" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, keys(s, cf)?.is_empty())
        },
        "get" => |s, t, cf, n| {
            // BaseVehicle.choosenParts is a HashMap too
            if this::<InsideObject>(cf).is_err() {
                let get = super::super::vehicles::exposed::choosen_method("get").ok_or_else(npe)?;
                return get(s, t, cf, n);
            }
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let k = keys(s, cf)?.into_iter().find(|(p, _)| *p == i);
            ret(cf, object_or_nil(s, k.map(|k| k.1)))
        },
        // a Collection there; the Lua makes an ArrayList of it
        "values" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let all = keys(s, cf)?;
            ret(
                cf,
                list(all.into_iter().map(|(_, k)| object(s, k)).collect()),
            )
        },
        _ => return None,
    })
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != HUTCH {
        return None;
    }
    Some(match name {
        "new" => |s, _, cf, n| {
            want_args(n, false, 5)?;
            let at = square_at(cf, 0)?.ok_or_else(npe)?;
            bool_arg(cf, 1)?;
            let sprite = super::super::exposed_methods::string_arg_nn(cf, 2)?;
            let (def, linked) = (table_arg(cf, 3)?, square_at(cf, 4)?);
            ret(
                cf,
                Object::Userdata(new_hutch(s, at, &sprite, def, linked)?),
            )
        },
        "getHutch" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let at = (int_arg(cf, 0)?, int_arg(cf, 1)?, int_arg(cf, 2)?);
            let first = object_of(s, at, "IsoHutch")?;
            ret(cf, first.map_or(Object::Nil, Object::Userdata))
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        HUTCH => hutch_method(name),
        NEST_BOX => nest_box_method(name),
        // the receiver is checked when the method runs: the other maps of this class are not this one
        HASH_MAP => inside_method(name),
        _ => None,
    }
}
