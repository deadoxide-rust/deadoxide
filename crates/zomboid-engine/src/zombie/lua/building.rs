//! Putting constructions in the world, as media/lua/server/BuildingObjects drives it: the squares a script makes
//! (zombie.iso.IsoCell, IsoGridSquare), the IsoThumpable it fills and adds to one, IsoCell.DoBuilding, and the see-through
//! tile under the cursor (IsoSprite.RenderGhostTile).
//!
//! The session's square changes at once; the world scene, which draws and saves the world, gets the object as a
//! `WorldRequest`, by the names of its sprites (each side numbers its sprites itself).
//! NOT PORTED: the props (`isProp`), the previous stage's removal when it is a multi-tile object, sheet ropes, regions.
//! PLACEHOLDER: the ghost tile is drawn over the world, never behind a wall, and a sprite with a 3D model as its picture.
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::exposed_doors::{change_at, map_object, on, receiver, request, At, WorldRequest};
use super::exposed_global_objects::saved_table;
use super::exposed_item_container::MapContainerObject;
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, string_arg, type_error,
    want_args, ArrayListObject, Vector2Object,
};
use super::exposed_player::{
    square_arg, square_object, square_xyz, with_tables, xyz, GridSquareObject, IsoPlayerObject,
    MapObjectObject,
};
use super::exposed_sprites::{key_arg, sprite_object, sprite_ref, with_sprites, Key, SPRITE};
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::instance_item::shared_texture;
use super::item_place::{not_ported, read_item};
use crate::java;
use crate::java_nio::ByteBufferWriter;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{rstr, Object, TableRef, Throwable, Userdata};
use crate::zombie::characters::iso_zombie_thump::recalc_all_with_neighbours;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::properties::iso_property_type as pt;
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::iso::chunk_save::{window_sprites, ClassSave, ObjectSave};
use crate::zombie::iso::fbo_render_chunk::fbo_render_levels::{x_to_screen, y_to_screen};
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::{IsoObject, IsoThumpable, ObjectKind};
use crate::zombie::iso::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;

const THUMPABLE: &str = "zombie.iso.objects.IsoThumpable";
const SQUARE: &str = "zombie.iso.IsoGridSquare";
const CELL: &str = "zombie.iso.IsoCell";

/// An object Lua made, until it is added to a square.
#[derive(Default)]
pub struct LooseObject {
    pub(super) object: RefCell<Option<Box<IsoObject>>>,
    /// IsoThumpable.table: the Lua object that built it
    table: RefCell<Option<TableRef>>,
}

impl LooseObject {
    pub(super) fn is_loose(&self) -> bool {
        self.object.borrow().is_some()
    }
}

/// UIManager.PickedTile, and TimedInputHandler of the build button: down in the frame before and in this one.
#[derive(Default)]
pub struct BuildState {
    pub(super) picked_tile: Cell<Option<(f32, f32)>>,
    button: Cell<(bool, bool)>,
}

/// An object of a square with the names of its sprites.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedObject {
    pub object: IsoObject,
    pub sprite: Option<String>,
    /// The names of `other_sprites`, in its order
    pub others: Vec<Option<String>>,
}

/// Every sprite an object refers to besides its own.
fn other_sprites(o: &mut IsoObject) -> Vec<&mut SpriteRef> {
    let slots = match &mut o.kind {
        ObjectKind::IsoDoor(d) => vec![&mut d.closed_sprite, &mut d.open_sprite],
        ObjectKind::IsoThumpable(t) => vec![&mut t.closed_sprite, &mut t.open_sprite],
        ObjectKind::IsoCurtain(c) => vec![&mut c.closed_sprite, &mut c.open_sprite],
        ObjectKind::IsoWindow(w) => vec![
            &mut w.closed_sprite,
            &mut w.open_sprite,
            &mut w.smashed_sprite,
            &mut w.glass_removed_sprite,
        ],
        _ => Vec::new(),
    };
    let mut all: Vec<_> = slots.into_iter().flatten().collect();
    if let Some(a) = o.attached_anim_sprite.as_mut() {
        all.extend(a.iter_mut());
    }
    if let Some(ClassSave::Barbecue {
        normal, no_tank, ..
    }) = o.save.as_mut().map(|v| &mut v.class)
    {
        all.extend(normal.iter_mut().chain(no_tank.iter_mut()));
    }
    all
}

impl PlacedObject {
    pub(super) fn new(object: &IsoObject, sprites: &IsoSpriteManager) -> PlacedObject {
        let name = |r: Option<SpriteRef>| {
            let s = sprites.sprite(r?);
            s.name.clone().or_else(|| s.texture_name.clone())
        };
        let others = other_sprites(&mut object.clone())
            .into_iter()
            .map(|r| name(Some(*r)))
            .collect();
        PlacedObject {
            object: object.clone(),
            sprite: name(object.sprite),
            others,
        }
    }
    /// The object with the sprites `sprites` has under those names.
    pub fn resolve(&self, sprites: &mut IsoSpriteManager) -> IsoObject {
        let mut o = self.object.clone();
        o.sprite = self.sprite.as_deref().map(|n| sprites.get_sprite(n));
        let mut find = |n: &Option<String>| n.as_deref().map(|n| sprites.get_sprite(n));
        for (slot, n) in other_sprites(&mut o).into_iter().zip(&self.others) {
            if let Some(r) = find(n) {
                *slot = r;
            }
        }
        // IsoWindow gives its sprites the window flags of its side
        if let ObjectKind::IsoWindow(w) = &o.kind {
            let others = [w.open_sprite, w.smashed_sprite, w.glass_removed_sprite];
            window_sprites(sprites, w.north, w.closed_sprite, others);
        }
        if let Some(save) = &mut o.save {
            if let Some(r) = o.sprite {
                save.sprite_id = sprites.sprite(r).id;
            }
            // the chunk writer copies a container's saved bytes; what is in it follows (`container_follow`)
            for c in &mut save.containers {
                c.items.clear();
                let mut w = ByteBufferWriter::new();
                if c.save_empty(&mut w).is_ok() {
                    c.raw = w.bytes().to_vec();
                }
            }
        }
        o
    }
    /// Puts what a script sets on an object in `now`, the scene's own; its containers and what is drawn on it stay.
    pub fn apply(&self, sprites: &mut IsoSpriteManager, now: &mut IsoObject) -> Result<(), String> {
        let new = self.resolve(sprites);
        if std::mem::discriminant(&new.kind) != std::mem::discriminant(&now.kind) {
            return Err("object replaced".into());
        }
        if let (Some(to), Some(from)) = (&mut now.save, &new.save) {
            to.sprite_id = from.sprite_id;
            to.name.clone_from(&from.name);
            to.key_id = from.key_id;
            to.special_tooltip = from.special_tooltip;
            to.components.clone_from(&from.components);
            to.moved_thumpable = from.moved_thumpable;
            to.custom_color = from.custom_color;
            to.attached.clone_from(&from.attached);
            to.mod_data.clone_from(&from.mod_data);
            if from.class != ClassSave::None {
                to.class.clone_from(&from.class);
            }
        } else {
            now.save.clone_from(&new.save);
        }
        now.attached_anim_sprite = new.attached_anim_sprite;
        now.kind = new.kind;
        now.sprite = new.sprite;
        now.name = new.name;
        now.render_y_offset = new.render_y_offset;
        Ok(())
    }
}

/// A square for the chunk's file: in the loaded chunk that holds it, when it has none there. Whether it is there now.
/// IsoCell.createNewGridSquare, ConnectNewSquare: NOT PORTED the links between squares (each side finds its neighbours
/// by their place).
fn make_square(s: &JavaStatics, (x, y, z): At) -> Result<bool, Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    let mut grid = grid.borrow_mut();
    if grid.square_mut((x, y, z)).is_some() {
        return Ok(true);
    }
    if !valid(s, (x, y, z)) {
        return Ok(false);
    }
    let Some(chunk) = grid.chunk_mut(x, y) else {
        return Ok(false);
    };
    let mut q = IsoGridSquare::new(x, y, z);
    // the constructor's `chunk.isLoaded`
    q.chunk_loaded = true;
    chunk.set_square(x.rem_euclid(8), y.rem_euclid(8), z, Some(q));
    Ok(true)
}

/// zombie.iso.IsoGridSquare.EnsureSurroundNotNull
fn ensure_surround(s: &JavaStatics, (x, y, z): At) -> Result<(), Fail> {
    for (dx, dy) in around() {
        make_square(s, (x + dx, y + dy, z))?;
    }
    Ok(())
}

/// The eight neighbours of a square
pub fn around() -> impl Iterator<Item = (i32, i32)> {
    (-1..=1)
        .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
        .filter(|d| *d != (0, 0))
}

/// zombie.iso.IsoWorld.isValidSquare
fn valid(s: &JavaStatics, (x, y, z): At) -> bool {
    let Some([min_x, min_y, max_x, max_y]) = s.state.meta_grid_bounds.get() else {
        return false;
    };
    (-32..=31).contains(&z)
        && x >= min_x * 256
        && x < (max_x + 1) * 256
        && y >= min_y * 256
        && y < (max_y + 1) * 256
}

/// Changes the object, loose or on its square, and tells the world scene.
pub(super) fn change<R>(
    s: &JavaStatics,
    o: &MapObjectObject,
    f: impl FnOnce(&mut IsoObject) -> Result<R, Fail>,
) -> Result<R, Fail> {
    if let Some(loose) = o.loose.object.borrow_mut().as_deref_mut() {
        return f(loose);
    }
    let r = change_at(s, o.at, o.index.get(), f)??;
    tell(s, o)?;
    Ok(r)
}

/// The object as it is now, for the world scene: in the request that waits for the same object, if that is the last.
fn tell(s: &JavaStatics, o: &MapObjectObject) -> Result<(), Fail> {
    let now = on(s, o, |_, obj, _, t| Ok(PlacedObject::new(obj, &t.sprites)))?;
    let here = (o.at, o.index.get());
    if let Some(
        WorldRequest::AddObject { at, index, object }
        | WorldRequest::SetObject { at, index, object },
    ) = s.state.world_requests.borrow_mut().last_mut()
    {
        if (*at, *index) == here {
            **object = now;
            return Ok(());
        }
    }
    let (at, index) = here;
    let object = Box::new(now);
    request(s, WorldRequest::SetObject { at, index, object });
    Ok(())
}

/// `new IsoClothingWasher(cell, square, sprite)` and the dryer's and the combination's
fn machine_new(class: &str) -> Imp {
    fn make(s: &Rc<JavaStatics>, cf: &FrameRef, class: &'static str) -> Ret {
        let q = square_arg(cf, 1)?;
        let r = super::exposed_sprites::sprite_ref(&cf.get(2))?;
        let name = with_sprites(s, |t| Ok(t.sprites.sprite(r).name.clone()))?.ok_or_else(npe)?;
        let o = new_object(s, &q, class, &name, None, false, None)?;
        ret(cf, Object::Userdata(o))
    }
    macro_rules! of {
        ($class:literal) => {
            |s, _, cf, n| {
                want_args(n, false, 3)?;
                make(s, cf, $class)
            }
        };
    }
    match class {
        "zombie.iso.objects.IsoClothingWasher" => of!("zombie.iso.objects.IsoClothingWasher"),
        "zombie.iso.objects.IsoClothingDryer" => of!("zombie.iso.objects.IsoClothingDryer"),
        _ => of!("zombie.iso.objects.IsoCombinationWasherDryer"),
    }
}

pub(super) fn thumpable(o: &mut IsoObject) -> Result<&mut IsoThumpable, Fail> {
    match &mut o.kind {
        ObjectKind::IsoThumpable(t) => Ok(t),
        _ => Err(not_ported(
            "this change of an object that is no IsoThumpable",
        )),
    }
}

pub(super) fn save(o: &mut IsoObject) -> &mut ObjectSave {
    o.save.get_or_insert_with(Box::default)
}

/// `new IsoThumpable(cell, square, closedSprite[, openSprite], north[, table])` and `new IsoObject(square, sprite)`
pub(super) fn new_object(
    s: &JavaStatics,
    square: &Rc<dyn Userdata>,
    class: &'static str,
    closed: &str,
    open: Option<&str>,
    north: bool,
    table: Option<TableRef>,
) -> Result<Rc<MapObjectObject>, Fail> {
    let object = with_sprites(s, |t| {
        let sprite = t.sprites.get_sprite(closed);
        let kind = if class == THUMPABLE {
            ObjectKind::IsoThumpable(Box::new(IsoThumpable {
                closed_sprite: Some(sprite),
                open_sprite: open.map(|n| t.sprites.get_sprite(n)),
                north,
                ..IsoThumpable::default()
            }))
        } else if class.ends_with("IsoClothingWasher") {
            ObjectKind::IsoClothingWasher
        } else if class.ends_with("IsoClothingDryer") {
            ObjectKind::IsoClothingDryer
        } else if class.ends_with("IsoCombinationWasherDryer") {
            ObjectKind::IsoCombinationWasherDryer
        } else {
            ObjectKind::IsoObject
        };
        let mut o = IsoObject::new(kind, Some(sprite));
        o.outline_on_mouseover = class == THUMPABLE;
        save(&mut o).sprite_id = t.sprites.sprite(sprite).id;
        Ok(o)
    })?;
    let o = MapObjectObject::loose(xyz(square)?, class);
    *o.loose.object.borrow_mut() = Some(Box::new(object));
    *o.loose.table.borrow_mut() = table;
    Ok(o)
}

/// zombie.iso.IsoGridSquare.AddSpecialObject / AddTileObject
pub(super) fn add_object(
    s: &Rc<JavaStatics>,
    q: &GridSquareObject,
    u: &Rc<dyn Userdata>,
    index: i32,
    special: bool,
) -> Result<(), Fail> {
    let o = map_object(u)?;
    let at = (q.x, q.y, q.z);
    let Some(mut object) = o.loose.object.borrow_mut().take() else {
        return Err(not_ported("adding an object that is on a square already"));
    };
    if o.at != at {
        return Err(not_ported(
            "adding an object to another square than its own",
        ));
    }
    super::wall_corner::take_attached(s, o, &mut object)?;
    // what Lua holds of it: `table`, `modData` and the containers
    if let ObjectKind::IsoThumpable(t) = &mut object.kind {
        let table = o.loose.table.borrow();
        t.table = table.as_ref().map(|t| saved_table(t, None));
        if let Some(m) = o.mod_data.borrow().as_ref() {
            t.mod_data = Some(saved_table(m, None));
        }
    }
    if !matches!(object.kind, ObjectKind::IsoThumpable(_)) {
        if let Some(m) = o.mod_data.borrow().as_ref() {
            save(&mut object).mod_data = Some(saved_table(m, None));
        }
    }
    if let Some(all) = o.containers.borrow().as_ref() {
        let all = all.iter().map(|c| c.c.borrow().clone());
        save(&mut object).containers = all.collect();
    }
    object.special = special;
    // `objects` first, so that the new one goes in the same list
    let list = q.objects(s)?;
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    if matches!(
        object.kind,
        ObjectKind::IsoRadio | ObjectKind::IsoTelevision
    ) {
        super::radio_devices::placed(&s.state, u);
    }
    if matches!(object.kind, ObjectKind::IsoFire) {
        super::fire::permanent_added(s, at);
    }
    let index = with_sprites(s, |t| {
        let mut grid = grid.borrow_mut();
        let sq = grid.square_mut(at).ok_or_else(npe)?;
        let index = sq.place_wall_and_door_check(&t.sprites, &object, index);
        let index = usize::try_from(index).unwrap_or(usize::MAX);
        let index = index.min(sq.objects.len());
        // IsoObject.addToWorld: createContainersFromSpriteProperties
        object
            .create_containers_from_sprite_properties(&t.sprites, &t.alias, at)
            .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
        let made = std::mem::take(&mut object.containers);
        save(&mut object)
            .containers
            .extend(made.into_iter().map(|c| ItemContainer {
                r#type: c.type_name,
                capacity: c.capacity,
                container_position: c.container_position,
                ..ItemContainer::default()
            }));
        sq.insert_object(index, *object);
        recalc_all_with_neighbours(&mut *grid, at, &t.sprites, &t.alias);
        Ok(index)
    })?;
    if o.containers.borrow().as_ref().is_some_and(Vec::is_empty) {
        *o.containers.borrow_mut() = None;
    }
    list.0
        .borrow_mut()
        .insert(index, Object::Userdata(u.clone()));
    renumber(&list, index);
    let object = on(s, o, |_, obj, _, t| Ok(PlacedObject::new(obj, &t.sprites)))?;
    let object = Box::new(object);
    request(s, WorldRequest::AddObject { at, index, object });
    Ok(())
}

/// The Lua values of a square's `objects` know their places.
pub(super) fn renumber(list: &ArrayListObject, from: usize) {
    for (i, o) in list.0.borrow().iter().enumerate().skip(from) {
        if let Object::Userdata(u) = o {
            if let Some(m) = u.as_any().downcast_ref::<MapObjectObject>() {
                m.index.set(i);
                // it may come with a change made while it was on no square
                super::container_follow::touch(m.at);
            }
        }
    }
}

/// zombie.iso.IsoObject.transmitModData: only a client and a server send it; flagForHotSave. What Lua wrote in the
/// table goes to the object here, and from it to the chunk's file (`WorldRequest::SetObject` marks the chunk).
/// A table changed without this call goes there with `changed_mod_data`.
fn transmit_mod_data(s: &JavaStatics, o: &MapObjectObject) -> Result<(), Fail> {
    if o.corpse.is_some() || o.loose.object.borrow().is_some() {
        return Ok(());
    }
    let Some(saved) = o.mod_data.borrow().as_ref().map(|t| saved_table(t, None)) else {
        return Ok(());
    };
    change(s, o, |obj| {
        match &mut obj.kind {
            ObjectKind::IsoThumpable(t) => t.mod_data = Some(saved),
            _ => save(obj).mod_data = Some(saved),
        }
        Ok(())
    })
}

/// The tables of squares and objects that Lua asked for since the last call and left different from the saved ones: in
/// the original they are the squares' and objects' own, saved with them.
/// `squares`: those where one was asked for (`container_follow::touch`).
/// shortcut: a table Lua keeps and changes in a later frame is seen the next time it asks for it.
#[allow(clippy::type_complexity)]
pub(super) fn changed_mod_data(
    s: &JavaStatics,
    squares: &[((i32, i32, i32), Rc<GridSquareObject>)],
) -> Result<(), Fail> {
    for (_, q) in squares {
        for o in q.objects_with_mod_data() {
            if o.corpse.is_some() || o.loose.object.borrow().is_some() {
                continue;
            }
            let now = o.mod_data.borrow().as_ref().map(|t| saved_table(t, None));
            let now = now.unwrap_or_default();
            let same = on(s, &o, |_, obj, _, _| {
                let saved = match &obj.kind {
                    ObjectKind::IsoThumpable(t) => t.mod_data.as_ref(),
                    _ => obj.save.as_ref().and_then(|v| v.mod_data.as_ref()),
                };
                Ok(saved.map_or(now.entries.is_empty(), |t| *t == now))
            });
            // an error: it left its square since
            if matches!(same, Ok(false)) {
                transmit_mod_data(s, &o)?;
            }
        }
        if !q.mod_data_read.take() {
            continue;
        }
        let Some(data) = q.mod_data.borrow().as_ref().map(|t| saved_table(t, None)) else {
            continue;
        };
        let at = (q.x, q.y, q.z);
        let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
        let mut grid = grid.borrow_mut();
        let saved = grid.square_mut(at).ok_or_else(npe)?;
        let old = saved.save.as_ref().and_then(|v| v.mod_data.as_ref());
        if old.map_or(data.entries.is_empty(), |t| *t == data) {
            continue;
        }
        saved.save.get_or_insert_default().mod_data = Some(data.clone());
        request(s, WorldRequest::SquareModData { at, data });
    }
    Ok(())
}

/// zombie.iso.objects.IsoThumpable.setModData: the `need:` keys are the build materials.
fn set_mod_data(s: &JavaStatics, o: &MapObjectObject, table: TableRef) -> Result<(), Fail> {
    let materials = KahluaTableImpl::new_ref();
    for (k, v) in KahluaTableImpl::iterate_snapshot(&table) {
        let Object::String(key) = &k else { continue };
        if let Some(need) = rstr(key).strip_prefix("need:") {
            KahluaTableImpl::rawset(&materials, Object::str(need), v);
            KahluaTableImpl::rawset(&table, k.clone(), Object::Nil);
        }
    }
    let materials = saved_table(&materials, None);
    let saved = saved_table(&table, None);
    change(s, o, |obj| {
        let t = thumpable(obj)?;
        if !materials.entries.is_empty() {
            let all = t.build_materials.get_or_insert_with(Default::default);
            for (k, v) in materials.entries {
                all.entries.retain(|e| e.0 != k);
                all.entries.push((k, v));
            }
        }
        t.mod_data = Some(saved);
        Ok(())
    })?;
    *o.mod_data.borrow_mut() = Some(table);
    Ok(())
}

/// zombie.iso.objects.IsoThumpable.createLightSource
fn create_light_source(
    s: &Rc<JavaStatics>,
    o: &MapObjectObject,
    [radius, x, y]: [i32; 3],
    fuel: Option<&str>,
    item: Option<&Rc<dyn Userdata>>,
) -> Result<(), Fail> {
    let fuel_id = match fuel {
        Some(f) => with_sprites(s, |t| Ok(t.dictionary.item_types.get(f).copied()))?,
        None => None,
    };
    // lifeLeft, lifeDelta, haveFuel
    let life = match item {
        Some(u) => read_item(u, |i| {
            Ok((
                i.item_type == crate::zombie::inventory::inventory_item::ItemType::Drainable,
                super::item_uses::current_uses(i),
                i.full_type.clone(),
            ))
        })
        .and_then(|(drainable, uses, full_type)| {
            if !drainable {
                return Ok(Some((1.0, None, true)));
            }
            // getCurrentUsesFloat: uses * useDelta
            let delta = super::item_uses::use_delta(s, u)?;
            let fuel = full_type != "Base.HandTorch" || uses > 0;
            Ok(Some((uses as f32 * delta, Some(delta), fuel)))
        })?,
        None => None,
    };
    change(s, o, |obj| {
        let t = thumpable(obj)?;
        t.light_source_x_offset = x;
        t.light_source_y_offset = y;
        t.light_source_radius = radius;
        t.light_source_fuel_id = fuel_id;
        if let Some((left, delta, fuel)) = life {
            t.life_left = left;
            t.life_delta = delta.unwrap_or(t.life_delta);
            t.have_fuel = fuel;
        }
        Ok(())
    })
}

/// zombie.iso.IsoCell.DoBuilding(0, bRender) with the keyboard and mouse.
pub(super) fn do_building(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    render: bool,
) -> Result<(), Fail> {
    let drag = s.state.iso_cell_drag.borrow()[0].clone();
    let (Some((x, y)), Some(drag)) = (s.state.build.picked_tile.get(), drag) else {
        return Ok(());
    };
    let Some(z) = player_z(s) else {
        return Ok(());
    };
    let at = (pz_math::fastfloor(x), pz_math::fastfloor(y), z);
    if !valid(s, at) {
        return Ok(());
    }
    let mut there = with_tables(s, |g, _| Ok(g.get_grid_square(at.0, at.1, at.2).is_some()))?;
    if !render {
        there = make_square(s, at)?;
        if !there {
            return Ok(());
        }
        ensure_surround(s, at)?;
    }
    let square = if there {
        Object::Userdata(square_object(&s.state, at.0, at.1, at.2))
    } else {
        Object::Nil
    };
    let env = s.env()?;
    let args = [
        Object::Table(drag),
        Object::Boolean(render),
        Object::Number(f64::from(at.0)),
        Object::Number(f64::from(at.1)),
        Object::Number(f64::from(at.2)),
        square,
    ];
    let called = s
        .events
        .trigger_event("OnDoTileBuilding_Keyboard", &env, thread, &args)?;
    for (_, r) in &called {
        super::exposed_ui::report_failure(r);
    }
    Ok(())
}

/// zombie.iso.fboRenderChunk.FBORenderCell.renderOpaqueObjectsEvent with the keyboard and mouse: the Lua event under
/// which the 3D placement cursor draws its item.
pub(super) fn opaque_objects_event(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
) -> Result<(), Fail> {
    let (Some((x, y)), Some(z)) = (s.state.build.picked_tile.get(), player_z(s)) else {
        return Ok(());
    };
    let at = (pz_math::fastfloor(x), pz_math::fastfloor(y), z);
    if !valid(s, at) {
        return Ok(());
    }
    let there = with_tables(s, |g, _| Ok(g.get_grid_square(at.0, at.1, at.2).is_some()))?;
    let square = if there {
        Object::Userdata(square_object(&s.state, at.0, at.1, at.2))
    } else {
        Object::Nil
    };
    let env = s.env()?;
    let args = [
        Object::Number(0.0),
        Object::Number(f64::from(at.0)),
        Object::Number(f64::from(at.1)),
        Object::Number(f64::from(at.2)),
        square,
    ];
    let called = s
        .events
        .trigger_event("RenderOpaqueObjectsInWorld", &env, thread, &args)?;
    for (_, r) in &called {
        super::exposed_ui::report_failure(r);
    }
    Ok(())
}

/// PZMath.fastfloor(IsoCamera.getCameraCharacterZ())
fn player_z(s: &JavaStatics) -> Option<i32> {
    let players = s.state.iso_players.borrow();
    let Some(Object::Userdata(u)) = players.first()? else {
        return None;
    };
    let p = u.as_any().downcast_ref::<IsoPlayerObject>()?;
    let z = p.player.borrow().character.moving.z;
    Some(pz_math::fastfloor(z))
}

/// UIManager.updateMouseMove: `PickedTile = getTileFromMouse(mx, my, fastfloor(player z))`; mx and my are the cursor
/// on the world, zoomed.
pub(super) fn pick_tile(s: &JavaStatics, mx: f32, my: f32) {
    let Some(z) = player_z(s) else { return };
    if let Some(c) = &*s.state.camera.borrow() {
        let at = (c.x_to_iso(mx, my, z as f32), c.y_to_iso(mx, my, z as f32));
        s.state.build.picked_tile.set(Some(at));
    }
}

/// CharacterInputComponent.update of its `build` handler, once a frame.
pub(super) fn update_button(s: &Rc<JavaStatics>) {
    let down = button_down(s);
    let b = &s.state.build.button;
    b.set((b.get().1, down));
}

/// CharacterInputKeyBinding.Attack.isKeyDownInWorld. shortcut: the left button, read the binding when it can be another
/// key
fn button_down(s: &Rc<JavaStatics>) -> bool {
    let pointer = s.state.ui_runtime.borrow().pointer;
    s.state.mouse.borrow().is_button_down(0)
        && !super::ui_runtime::is_mouse_over_inventory(s, pointer)
}

/// zombie.iso.sprite.IsoSprite.RenderGhostTileColor
fn ghost_tile(
    s: &Rc<JavaStatics>,
    sprite: SpriteRef,
    at: At,
    [offset_x, offset_y]: [f32; 2],
    [r, g, b, a]: [f32; 4],
) -> Result<(), Fail> {
    let name = with_sprites(s, |t| Ok(t.sprites.sprite(sprite).texture_name.clone()))?;
    let Some(name) = name else { return Ok(()) };
    let Some(tex) = shared_texture(s, &name)? else {
        return Ok(());
    };
    let camera = s.state.camera.borrow();
    let Some(c) = &*camera else { return Ok(()) };
    let (ox, oy) = if name.contains("JUMBO") {
        (192.0, 448.0)
    } else {
        (64.0, 192.0)
    };
    let (x, y, z) = (at.0 as f32, at.1 as f32, at.2 as f32);
    let sx = x_to_screen(x, y, 2) - c.get_off_x() - (ox + offset_x);
    let sy = y_to_screen(x, y, z, 0, 2) - c.get_off_y() - (oy + offset_y);
    let (tx, ty, w, h) = {
        let t = tex.borrow();
        (
            t.offset_x as f32,
            t.offset_y as f32,
            t.width as f32,
            t.height as f32,
        )
    };
    let zoom = c.zoom;
    let mut renderer = s.state.sprite_renderer.borrow_mut();
    let mut draw = |(src, dst), [r, g, b, a]: [f32; 4]| {
        renderer.indie_gl_blend_func(src, dst);
        renderer.populating.get_active_state().render(
            Some(&tex),
            (sx + tx) / zoom,
            (sy + ty) / zoom,
            w / zoom,
            h / zoom,
            r,
            g,
            b,
            a,
        );
    };
    // IndieGL.glDefaultBlendFunc (GL_ONE, GL_ONE_MINUS_SRC_ALPHA): `a` dims what is behind, not the tile's own colour.
    if name.starts_with("media/") {
        draw((1, 771), [r, g, b, a]);
    } else {
        // The original uploads the tile packs premultiplied, we do not: the same sum in two draws.
        draw((770, 771), [0.0, 0.0, 0.0, a]);
        draw((770, 1), [r, g, b, 1.0]);
    }
    // what the rest of our UI stream expects
    renderer.indie_gl_blend_func(770, 771);
    Ok(())
}

/// zombie.Lua.LuaManager.caller.protectedCall: what the function gives, nil when it failed
pub(super) fn call_object(
    thread: &mut KahluaThread,
    f: &Object,
    args: &[Object],
) -> Result<Object, Fail> {
    let r = thread.pcall_args(f, args).map_err(Fail::Lua)?;
    super::exposed_ui::report_failure(&r);
    Ok(match (r.first(), r.get(1)) {
        (Some(Object::Boolean(true)), Some(v)) => v.clone(),
        _ => Object::Nil,
    })
}

fn opt_table(o: Object) -> Result<Option<TableRef>, Fail> {
    match o {
        Object::Table(t) => Ok(Some(t)),
        Object::Nil => Ok(None),
        o => Err(type_error("KahluaTable", &o)),
    }
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (THUMPABLE, "new") => |s, _, cf, n| {
            let q = square_arg(cf, 1)?;
            let closed = string_arg(cf, 2)?.ok_or_else(npe)?;
            let o = match n {
                6 => {
                    let open = string_arg(cf, 3)?.ok_or_else(npe)?;
                    let (north, table) = (bool_arg(cf, 4)?, opt_table(cf.get(5))?);
                    new_object(s, &q, THUMPABLE, &closed, Some(&open), north, table)?
                }
                4 | 5 => {
                    let table = if n == 5 { opt_table(cf.get(4))? } else { None };
                    new_object(s, &q, THUMPABLE, &closed, None, bool_arg(cf, 3)?, table)?
                }
                _ => return Err(not_ported("IsoThumpable.new without a sprite")),
            };
            ret(cf, Object::Userdata(o))
        },
        (
            class @ ("zombie.iso.objects.IsoClothingWasher"
            | "zombie.iso.objects.IsoClothingDryer"
            | "zombie.iso.objects.IsoCombinationWasherDryer"),
            "new",
        ) => return Some(machine_new(class)),
        (SQUARE, "new") => |s, _, cf, n| {
            want_args(n, false, 5)?;
            let (x, y, z) = (int_arg(cf, 2)?, int_arg(cf, 3)?, int_arg(cf, 4)?);
            ret(cf, Object::Userdata(square_object(&s.state, x, y, z)))
        },
        (SPRITE, "new") => |s, _, cf, _| {
            let r = with_sprites(s, |t| Ok(t.sprites.create_sprite(None)))?;
            ret(cf, sprite_object(s, r, SPRITE))
        },
        ("zombie.ui.UIManager", "getPickedTile") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let at = s.state.build.picked_tile.get();
            ret(
                cf,
                at.map_or(Object::Nil, |(x, y)| {
                    super::exposed_methods::ud(Rc::new(Vector2Object(RefCell::new(
                        crate::zombie::iso::vector2::Vector2 { x, y },
                    ))))
                }),
            )
        },
        ("zombie.entity.GameEntityFactory", "CreateIsoObjectEntity") => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let sprite = o.sprite_name(s)?;
            let components = super::crafting::entity_components(s, &cf.get(1), sprite.as_deref())?;
            change(s, o, |obj| {
                let save = save(obj);
                // GameEntityException: an entity that already has components keeps them
                if save.components.is_empty() {
                    save.components = components;
                }
                Ok(())
            })?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.Lua.LuaManager.GlobalObject: what a server has to do; in single player nothing.
pub(super) fn global_method(name: &str) -> Option<Imp> {
    Some(match name {
        "createBuildAction" => |_, _, cf, _| ret_int(cf, 0),
        // IsoSpriteManager.instance.getSprite
        "getSprite" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?.ok_or_else(npe)?;
            let r = with_sprites(s, |t| Ok(t.sprites.get_sprite(&name)))?;
            ret(cf, sprite_object(s, r, SPRITE))
        },
        "removeAction" => |_, _, _, _| Ok(0),
        _ => return None,
    })
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        SQUARE => square_method(name),
        CELL | "zombie.iso.IsoWorld" => world_method(name),
        SPRITE => sprite_method(name),
        "zombie.characters.IsoPlayer" => player_method(name),
        "zombie.iso.IsoChunk" if name == "getMinLevel" => Some(|s, _, cf, n| {
            want_args(n, true, 0)?;
            let (wx, wy) = super::exposed_player::chunk_arg(cf)?;
            let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
            let mut grid = grid.borrow_mut();
            let chunk = grid.chunk_mut(wx * 8, wy * 8).ok_or_else(npe)?;
            ret_int(cf, chunk.get_min_level())
        }),
        "zombie.inventory.ItemContainer" if name == "setType" => Some(|_, _, cf, n| {
            want_args(n, true, 1)?;
            let kind = string_arg(cf, 1)?.ok_or_else(npe)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let c = u.as_any().downcast_ref::<MapContainerObject>();
            let c = c.ok_or_else(|| not_ported("ItemContainer.setType of an item's container"))?;
            c.c.borrow_mut().r#type = kind;
            c.flag_changed();
            Ok(0)
        }),
        _ if class == "zombie.iso.IsoObject" || class == THUMPABLE => object_method(name),
        _ => None,
    }
}

fn world_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoWorld.getCell: `currentCell`
        "getCell" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let cell = s.state.iso_cell.borrow().clone();
            ret(cf, cell.unwrap_or(Object::Nil))
        },
        "getWeather" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.weather.borrow().clone();
            ret(cf, v.unwrap_or_else(|| Object::str("sunny")))
        },
        "setWeather" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            *s.state.weather.borrow_mut() = Some(v.map_or(Object::Nil, |v| Object::str(&v)));
            Ok(0)
        },
        "isValidSquare" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let at = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            ret_bool(cf, valid(s, at))
        },
        "createNewGridSquare" => |s, _, cf, n| {
            want_args(n, true, 4)?;
            let at = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            let there = make_square(s, at)?;
            let q = Object::Userdata(square_object(&s.state, at.0, at.1, at.2));
            ret(cf, if there { q } else { Object::Nil })
        },
        "ConnectNewSquare" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            make_square(s, xyz(&square_arg(cf, 1)?)?)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn sprite_method(name: &str) -> Option<Imp> {
    Some(match name {
        "LoadSingleTexture" => |s, _, cf, _| {
            let (r, tex) = (sprite_ref(&cf.get(0))?, string_arg(cf, 1)?);
            with_sprites(s, |t| {
                t.sprites.sprite_mut(r).texture_name = tex;
                Ok(())
            })?;
            Ok(0)
        },
        // (x, y, z, r, g, b, a) and (x, y, z, offsetX, offsetY, r, g, b, a)
        "RenderGhostTileColor" => |s, _, cf, n| {
            if n != 10 {
                want_args(n, true, 7)?;
            }
            let r = sprite_ref(&cf.get(0))?;
            let at = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            let (offset, first) = if n == 10 {
                ([float_arg(cf, 4)?, float_arg(cf, 5)?], 6)
            } else {
                ([0.0; 2], 4)
            };
            let mut color = [0.0; 4];
            for (c, i) in color.iter_mut().zip(first..) {
                *c = float_arg(cf, i)?;
            }
            ghost_tile(s, r, at, offset, color)?;
            Ok(0)
        },
        "RenderGhostTile" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let at = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            ghost_tile(
                s,
                sprite_ref(&cf.get(0))?,
                at,
                [0.0; 2],
                [1.0, 1.0, 1.0, 0.6],
            )?;
            Ok(0)
        },
        "RenderGhostTileRed" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let at = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            ghost_tile(
                s,
                sprite_ref(&cf.get(0))?,
                at,
                [0.0; 2],
                [0.65, 0.2, 0.2, 0.6],
            )?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.iso.IsoObjectUtils.isObjectMultiSquare; the entity's own `isValidMultiSquare` is its sprite grid here
pub(super) fn is_multi_square(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<bool, Fail> {
    on(s, map_object(u)?, |_, o, _, t| {
        let Some(sprite) = o.sprite.map(|r| t.sprites.sprite(r)) else {
            return Ok(false);
        };
        let has = |p| sprite.properties.has_str(&t.alias, p);
        Ok(sprite.sprite_grid.is_some() || has(pt::DOUBLE_DOOR) || has(pt::GARAGE_DOOR))
    })
}

/// zombie.iso.objects.IsoThumpable.GetBreakFurnitureSound of the object's sprite
fn break_furniture_sound(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<String, Fail> {
    let sprite = on(s, map_object(u)?, |_, o, _, _| Ok(o.sprite))?;
    furniture_sound(s, sprite)
}

/// zombie.iso.objects.IsoThumpable.GetBreakFurnitureSound
pub(super) fn furniture_sound(s: &JavaStatics, sprite: Option<SpriteRef>) -> Result<String, Fail> {
    const METAL: &str = "BreakFurnitureMetal";
    const CERAMIC: &str = "BreakFurnitureCeramic";
    let sound = with_tables(s, |_, t| {
        let Some(sprite) = sprite.map(|r| t.sprites.sprite(r)) else {
            return Ok("BreakFurniture");
        };
        let get = |p| sprite.properties.get(&t.alias, p);
        if get(pt::MOVE_TYPE) == Some("Vegitation") {
            return Ok("BreakPlant");
        }
        if let Some(sink) = get(pt::SINK_TYPE) {
            return Ok(match sink {
                "Ceramic" => CERAMIC,
                "Metal" => METAL,
                _ => "BreakFurniture",
            });
        }
        if let Some(low) = get(pt::FENCE_TYPE_LOW) {
            return Ok(match low {
                "Barbwire" | "Metal" | "MetalGate" => METAL,
                _ => "BreakFurniture",
            });
        }
        if let Some(high) = get(pt::FENCE_TYPE_HIGH) {
            return Ok(match high {
                "Metal" | "MetalGate" => METAL,
                _ => "BreakFurniture",
            });
        }
        Ok(match get(pt::MATERIAL_TYPE) {
            Some("Ceramic") => CERAMIC,
            Some("Metal" | "Metal_Large" | "Metal_Light" | "Metal_Solid") => METAL,
            _ => "BreakFurniture",
        })
    })?;
    Ok(sound.to_owned())
}

/// `this` player's hands, the primary first
fn hands(
    cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
) -> Result<[Option<Rc<dyn Userdata>>; 2], Fail> {
    let u = super::exposed_methods::this::<IsoPlayerObject>(cf)?;
    let p = u.as_any().downcast_ref::<IsoPlayerObject>();
    let owner = p.ok_or_else(npe)?.inventory.owner.upgrade();
    let owner = owner.ok_or_else(npe)?;
    let hand = |primary| super::item_place::hand(&owner, primary);
    Ok([hand(true)?, hand(false)?])
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGameCharacter.getPrimaryHandType: the item's `type`
        "getPrimaryHandType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let [primary, _] = hands(cf)?;
            let kind = match primary {
                Some(u) => read_item(&u, |i| {
                    Ok(i.full_type.rsplit('.').next().map(str::to_owned))
                })?,
                None => None,
            };
            ret(cf, kind.map_or(Object::Nil, |k| Object::str(&k)))
        },
        // IsoGameCharacter.hasEquippedTag
        "hasEquippedTag" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let tag = "zombie.scripting.objects.ItemTag";
            let id = super::exposed_inventory_item::registry_arg(cf, 1, tag)?;
            for u in hands(cf)?.into_iter().flatten() {
                if read_item(&u, |i| {
                    super::exposed_inventory_item::item_has_tag(s, i, id)
                })? {
                    return ret_bool(cf, true);
                }
            }
            ret_bool(cf, false)
        },
        // IsoGameCharacter.isPrimaryEquipped: by the type or the full type
        "isPrimaryEquipped" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let want = string_arg(cf, 1)?;
            let p = super::exposed_methods::this::<IsoPlayerObject>(cf)?;
            let p = p.as_any().downcast_ref::<IsoPlayerObject>();
            let owner = p.ok_or_else(npe)?.inventory.owner.upgrade();
            let hand = super::item_place::hand(&owner.ok_or_else(npe)?, true)?;
            let v = match hand {
                Some(u) => read_item(&u, |i| {
                    let short = i.full_type.rsplit('.').next();
                    Ok(want.is_some()
                        && (want.as_deref() == Some(&*i.full_type) || want.as_deref() == short))
                })?,
                None => false,
            };
            ret_bool(cf, v)
        },
        "isBuildButtonDown" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, button_down(s))
        },
        // TimedInputHandler.isKeyReleased
        "isBuildButtonReleased" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (before, now) = s.state.build.button.get();
            ret_bool(cf, before && !now)
        },
        // IsoGameCharacter.getHammerSoundMod
        "getHammerSoundMod" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = super::exposed_methods::this::<IsoPlayerObject>(cf)?;
            let p = u.as_any().downcast_ref::<IsoPlayerObject>();
            let level = super::new_game_player::perk_level(p.ok_or_else(npe)?, "Woodwork");
            ret_float(
                cf,
                match level {
                    2 => 0.8,
                    3 => 0.6,
                    4.. => 0.4,
                    _ => 1.0,
                },
            )
        },
        _ => return None,
    })
}

fn square_method(name: &str) -> Option<Imp> {
    /// A question to the loaded square: `|square, sprites|`.
    macro_rules! ask {
        (|$q:ident, $sm:ident| $body:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let (x, y, z) = square_xyz(cf)?;
                let v = with_tables(s, |g, t| {
                    let ($q, $sm) = (g.get_grid_square(x, y, z).ok_or_else(npe)?, &t.sprites);
                    Ok($body)
                })?;
                ret_bool(cf, v)
            }
        };
    }
    fn add(
        s: &Rc<JavaStatics>,
        cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
        n: i32,
        special: bool,
    ) -> Ret {
        // (obj), (obj, index); transmitAddObjectToSquare(obj, index)
        let index = if n == 3 { int_arg(cf, 2)? } else { -1 };
        let u = square_arg(cf, 0)?;
        let q = u.as_any().downcast_ref::<GridSquareObject>();
        // a null object is not added
        if let Object::Userdata(o) = cf.get(1) {
            add_object(s, q.ok_or_else(npe)?, &o, index, special)?;
        }
        Ok(0)
    }
    Some(match name {
        "getModData" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = square_arg(cf, 0)?;
            let q = u.as_any().downcast_ref::<GridSquareObject>();
            let t = q.ok_or_else(npe)?.mod_data(s)?;
            ret(cf, Object::Table(t))
        },
        "hasModData" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = square_arg(cf, 0)?;
            let q = u.as_any().downcast_ref::<GridSquareObject>();
            let t = q.ok_or_else(npe)?.mod_data(s)?;
            let any = !KahluaTableImpl::iterate_snapshot(&t).is_empty();
            ret_bool(cf, any)
        },
        "EnsureSurroundNotNull" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ensure_surround(s, square_xyz(cf)?)?;
            Ok(0)
        },
        // IsoGridSquare.isAdjacentTo: the square itself or one of its eight neighbours on the level
        "isAdjacentTo" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (x, y, z) = square_xyz(cf)?;
            let Object::Userdata(_) = cf.get(1) else {
                return ret_bool(cf, false);
            };
            let u = square_arg(cf, 1)?;
            let q = u.as_any().downcast_ref::<GridSquareObject>();
            let q = q.ok_or_else(npe)?;
            ret_bool(cf, q.z == z && (q.x - x).abs() <= 1 && (q.y - y).abs() <= 1)
        },
        "getChunk" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, _) = square_xyz(cf)?;
            ret(cf, super::exposed_player::chunk_object(x, y))
        },
        // PLACEHOLDER: `movingObjects` counts as empty, as in isFree
        "isFreeOrMidair" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (x, y, z) = square_xyz(cf)?;
            let v = with_tables(s, |g, _| {
                let q = g.get_grid_square(x, y, z).ok_or_else(npe)?;
                let taken = q.has(F::solid) || q.has(F::solidtrans) || q.has_type(T::tree);
                Ok(!taken || q.has_stairs())
            })?;
            ret_bool(cf, v)
        },
        // hasFloor(): the square's own; hasFloor(north): or that of the square beyond the edge
        "hasFloor" => |s, _, cf, n| {
            let (x, y, z) = square_xyz(cf)?;
            let beyond = if n == 2 {
                Some(super::exposed_doors::beyond((x, y, z), bool_arg(cf, 1)?))
            } else {
                want_args(n, true, 0)?;
                None
            };
            let v = with_tables(s, |g, _| {
                let floor = |(x, y, z): At| {
                    let q = g.get_grid_square(x, y, z);
                    q.is_some_and(|q| q.has(F::solidfloor))
                };
                Ok(floor((x, y, z)) || beyond.is_some_and(floor))
            })?;
            ret_bool(cf, v)
        },
        "HasStairsNorth" => ask!(|q, _sm| [T::stairsTN, T::stairsMN, T::stairsBN]
            .iter()
            .any(|t| q.has_type(*t))),
        "HasStairsWest" => ask!(|q, _sm| [T::stairsTW, T::stairsMW, T::stairsBW]
            .iter()
            .any(|t| q.has_type(*t))),
        "getWallFull" => ask!(|q, sm| q.objects.iter().any(|o| {
            o.sprite.is_some_and(|r| {
                let i = sm.sprite(r);
                let p = &i.properties;
                i.cut_n || i.cut_w || p.has(F::WallN) || p.has(F::WallW)
            })
        })),
        // IsoGridSquare.has(IsoPropertyType...): any of them
        "has" => |s, t, cf, n| {
            if n < 3 {
                let one = super::exposed_doors::instance_method(SQUARE, "has");
                return one.ok_or_else(npe)?(s, t, cf, n);
            }
            let (x, y, z) = square_xyz(cf)?;
            let mut keys = Vec::new();
            for i in 1..n {
                keys.push(key_arg(cf, i)?);
            }
            let v = with_tables(s, |g, t| {
                let q = g.get_grid_square(x, y, z).ok_or_else(npe)?;
                Ok(keys.iter().any(|k| match k {
                    Key::Flag(f) => q.has(*f),
                    Key::Name(name) => q.properties.has_str(&t.alias, name),
                }))
            })?;
            ret_bool(cf, v)
        },
        // shortcut: a new list per call where Java returns the square's own list, once a caller keeps it
        "getSpecialObjects" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = square_arg(cf, 0)?;
            let q = u.as_any().downcast_ref::<GridSquareObject>();
            let list = q.ok_or_else(npe)?.objects(s)?;
            let (x, y, z) = xyz(&u)?;
            let special = with_tables(s, |g, _| {
                let q = g.get_grid_square(x, y, z).ok_or_else(npe)?;
                Ok(q.objects.iter().map(|o| o.special).collect::<Vec<_>>())
            })?;
            let all = list.0.borrow().clone().into_iter().zip(special);
            let v = all.filter(|(_, special)| *special).map(|(o, _)| o);
            let v = ArrayListObject(RefCell::new(v.collect()));
            ret(cf, super::exposed_methods::ud(Rc::new(v)))
        },
        // the session's own square is computed again; the matrices are the world scene's
        "RecalcAllWithNeighbours" | "RecalcProperties" => |s, _, cf, _| {
            let at = square_xyz(cf)?;
            let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
            with_sprites(s, |t| {
                let mut grid = grid.borrow_mut();
                let q = grid.square_mut(at).ok_or_else(npe)?;
                q.recalc_properties(&t.sprites);
                Ok(())
            })?;
            Ok(0)
        },
        "AddSpecialObject" => |s, _, cf, n| add(s, cf, n, true),
        "AddTileObject" => |s, _, cf, n| add(s, cf, n, false),
        "transmitAddObjectToSquare" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            if let Object::Userdata(o) = cf.get(1) {
                if map_object(&o)?.loose.object.borrow().is_none() {
                    return Ok(0);
                }
            }
            add(s, cf, n, false)
        },
        _ => return None,
    })
}

fn object_method(name: &str) -> Option<Imp> {
    /// A setter with one argument: `|object, value|`.
    macro_rules! set {
        ($arg:ident, |$o:ident, $v:ident| $body:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 1)?;
                let $v = $arg(cf, 1)?;
                let u = receiver(cf)?;
                change(s, map_object(&u)?, |$o| {
                    $body;
                    Ok(())
                })?;
                Ok(0)
            }
        };
    }
    /// A setter of an IsoThumpable's field.
    macro_rules! field {
        ($arg:ident, $field:ident) => {
            set!($arg, |o, v| thumpable(o)?.$field = v)
        };
    }
    /// A question to an IsoThumpable: `|thumpable|`; `$other` for any other object.
    macro_rules! ask {
        ($ret:ident, |$t:ident| $body:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let u = receiver(cf)?;
                let v = on(s, map_object(&u)?, |_, o, _, _| match &o.kind {
                    ObjectKind::IsoThumpable($t) => Ok($body),
                    _ => Err(not_ported(
                        "this question to an object that is no IsoThumpable",
                    )),
                })?;
                $ret(cf, v)
            }
        };
    }
    Some(match name {
        "setCorner" => field!(bool_arg, is_corner),
        "setCanBarricade" => field!(bool_arg, can_barricade),
        "setCanPassThrough" => field!(bool_arg, can_pass_through),
        "setThumpDmg" => field!(int_arg, thump_dmg),
        "setIsDoor" => field!(bool_arg, is_door),
        "setIsDoorFrame" => field!(bool_arg, is_door_frame),
        "setCrossSpeed" => field!(float_arg, cross_speed),
        "setBlockAllTheSquare" => field!(bool_arg, block_all_the_square),
        "setIsDismantable" => field!(bool_arg, dismantable),
        "setCanBePlastered" => field!(bool_arg, can_be_plastered),
        "setPaintable" => field!(bool_arg, paintable),
        "setIsHoppable" | "setHoppable" => field!(bool_arg, is_hoppable),
        "setIsStairs" => field!(bool_arg, is_stairs),
        "setIsThumpable" => field!(bool_arg, is_thumpable),
        "setIsFloor" => field!(bool_arg, is_floor),
        "setCanBeLockByPadlock" => field!(bool_arg, can_be_lock_by_padlock),
        "setMaxHealth" => field!(int_arg, max_health),
        "setHealth" => field!(int_arg, health),
        "setThumpSound" => set!(string_arg, |o, v| {
            thumpable(o)?.thump_sound = v.unwrap_or_default();
        }),
        "isBlockAllTheSquare" => ask!(ret_bool, |t| t.block_all_the_square),
        // IsoThumpable.destroy, in single player: OnDestroyIsoThumpable first, whose handlers may take the object away.
        // NOT PORTED: what is in its container falls (IsoObjectUtils.dumpContentsInSquare), refused here
        "destroy" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            // `destroyed` goes with being out of the square: this is the only place that sets it
            if o.loose.object.borrow().is_some() {
                return Ok(0);
            }
            if !o.containers(s)?.is_empty() {
                return Err(not_ported("IsoThumpable.destroy with a container"));
            }
            let args = [Object::Userdata(u.clone()), Object::Nil];
            s.events
                .trigger_event("OnDestroyIsoThumpable", &s.env()?, t, &args)?;
            change(s, o, |o| {
                thumpable(o)?.health = 0;
                Ok(())
            })?;
            if o.loose.object.borrow().is_none() {
                let q = square_object(&s.state, o.at.0, o.at.1, o.at.2);
                super::floor_items::transmit_remove_from(s, t, &q, &u)?;
            }
            Ok(0)
        },
        "getMaxHealth" => ask!(ret_int, |t| t.max_health),
        "getHealth" => ask!(ret_int, |t| t.health),
        "isCanPassThrough" => ask!(ret_bool, |t| t.can_pass_through),
        "isCorner" => ask!(ret_bool, |t| t.is_corner),
        // `isBarricaded() ? true : isThumpable`: the barricades are the world scene's
        "isThumpable" => ask!(ret_bool, |t| t.is_thumpable),
        // IsoThumpable.isFloor; an IsoObject's: its sprite's solidfloor
        "isFloor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let v = on(s, map_object(&u)?, |_, o, _, t| {
                Ok(match &o.kind {
                    ObjectKind::IsoThumpable(t) => t.is_floor,
                    _ => o.has_property(&t.sprites, F::solidfloor),
                })
            })?;
            ret_bool(cf, v)
        },
        "isCanPath" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let v = on(s, map_object(&u)?, |_, o, _, t| {
                let has = |f| o.has_property(&t.sprites, f);
                Ok(has(F::canPathW) || has(F::canPathN))
            })?;
            ret_bool(cf, v)
        },
        "isStairsObject" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let v = on(s, map_object(&u)?, |_, o, _, t| {
                let kind = o.sprite.map(|r| t.sprites.sprite(r).tile_type);
                Ok(kind.is_some_and(|k| {
                    [
                        T::stairsTN,
                        T::stairsMN,
                        T::stairsBN,
                        T::stairsTW,
                        T::stairsMW,
                        T::stairsBW,
                    ]
                    .contains(&k)
                }))
            })?;
            ret_bool(cf, v)
        },
        "setName" => set!(string_arg, |o, v| {
            save(o).name.clone_from(&v);
            o.name = v;
        }),
        "setOutlineOnMouseover" => set!(bool_arg, |o, v| o.outline_on_mouseover = v),
        "setKeyId" => set!(int_arg, |o, v| {
            save(o).key_id = v;
            thumpable(o)?.key_id = v;
        }),
        "setRenderYOffset" => set!(float_arg, |o, v| o.render_y_offset = v),
        "setSpecialTooltip" => set!(bool_arg, |o, v| save(o).special_tooltip = v),
        // IsoThumpable.getBreakSound. shortcut: a `setBreakSound` is forgotten, keep it when a script gives its own
        "getBreakSound" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let sound = break_furniture_sound(s, &receiver(cf)?)?;
            ret(cf, Object::str(&sound))
        },
        "hasBuildMaterials" => ask!(ret_bool, |t| {
            (t.build_materials.as_ref()).is_some_and(|m| !m.entries.is_empty())
        }),
        // IsoThumpable.getBuildMaterials: a copy, which no script writes to
        "getBuildMaterials" => ask!(ret, |t| {
            Object::Table(t.build_materials.clone().unwrap_or_default().to_live())
        }),
        // `breakSound`: not saved, and heard only when the object breaks (the world scene's)
        "setBreakSound" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            receiver(cf)?;
            Ok(0)
        },
        "setIsContainer" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let is = bool_arg(cf, 1)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let capacity = o.property(s, pt::CONTAINER_CAPACITY)?;
            let capacity = capacity.as_deref().and_then(java::parse_int);
            change(s, o, |obj| {
                thumpable(obj)?.is_container = is;
                if is {
                    let all = &mut save(obj).containers;
                    let c = ItemContainer {
                        r#type: "crate".into(),
                        capacity: capacity.unwrap_or(50),
                        explored: true,
                        ..ItemContainer::default()
                    };
                    match all.first_mut() {
                        Some(first) => *first = c,
                        None => all.push(c),
                    }
                }
                Ok(())
            })?;
            *o.containers.borrow_mut() = None;
            Ok(0)
        },
        // IsoObject.setExplored: of all its containers
        "setExplored" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let explored = bool_arg(cf, 1)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            for c in o.containers(s)? {
                c.c.borrow_mut().explored = explored;
            }
            change(s, o, |obj| {
                let all = &mut save(obj).containers;
                all.iter_mut().for_each(|c| c.explored = explored);
                Ok(())
            })?;
            Ok(0)
        },
        "setModData" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let table = opt_table(cf.get(1))?.ok_or_else(npe)?;
            set_mod_data(s, map_object(&u)?, table)?;
            Ok(0)
        },
        "transmitModData" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            transmit_mod_data(s, map_object(&u)?)?;
            Ok(0)
        },
        // IsoThumpable.setSprite(String) and setSpriteFromName: the closed sprite too
        "setSpriteFromName" | "setSprite" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let r = match cf.get(1) {
                Object::String(name) => {
                    with_sprites(s, |t| Ok(t.sprites.get_sprite(&rstr(&name))))?
                }
                o => sprite_ref(&o)?,
            };
            let u = receiver(cf)?;
            change(s, map_object(&u)?, |o| {
                o.sprite = Some(r);
                if let ObjectKind::IsoThumpable(t) = &mut o.kind {
                    t.closed_sprite = Some(r);
                }
                Ok(())
            })?;
            Ok(0)
        },
        // (radius, offsetX, offsetY, offsetZ, life, lightSourceFuel, baseItem, chr)
        "createLightSource" => |s, _, cf, n| {
            want_args(n, true, 8)?;
            let place = [int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?];
            let fuel = string_arg(cf, 6)?;
            let item = match cf.get(7) {
                Object::Userdata(u) => Some(u),
                _ => None,
            };
            let u = receiver(cf)?;
            create_light_source(s, map_object(&u)?, place, fuel.as_deref(), item.as_ref())?;
            Ok(0)
        },
        // a server's; in single player nothing
        "transmitCompleteItemToClients"
        | "transmitCompleteItemToServer"
        | "transmitUpdatedSpriteToClients" => |_, _, cf, _| {
            receiver(cf)?;
            Ok(0)
        },
        _ => return None,
    })
}
