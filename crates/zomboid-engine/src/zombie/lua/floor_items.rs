//! Items put on the ground and taken from it by Lua: zombie.iso.IsoGridSquare.AddWorldInventoryItem, removeWorldObject
//! and transmitRemoveItemFromSquare, and what `ISTransferAction` asks on the way.
//!
//! The session's square changes at once; the world scene, which draws and saves the world, gets the same change as a
//! `WorldRequest`. NOT PORTED: corpses, generators, animals, radios and items with a FluidContainer on the ground, and
//! items whose changes this port cannot write yet (`InventoryItem::save_changed`): such an item goes back to the
//! player's inventory with an error, so that it is not lost.
use std::rc::Rc;

use super::exposed_doors::WorldRequest;
use super::exposed_inventory_item::write_item;
use super::exposed_methods::{
    bool_arg, float_arg, npe, object_to_string, ret, ret_bool, ret_float, ret_int, string_arg,
    this, want_args,
};
use super::exposed_player::{
    player_receiver, square_arg, square_xyz, with_tables, GridSquareObject, IsoPlayerObject,
    MapObjectObject,
};
use super::exposer::{Fail, Imp, JavaObject, JavaStatics};
use super::item_place::{add_item, do_remove_item, item_of, not_ported, read_item};
use super::world_init_host::ChunkTables;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::iso_zombie_thump::recalc_all_with_neighbours;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use crate::zombie::iso::chunk_save::{ClassSave, ObjectSave, WorldInventorySave};
use crate::zombie::iso::iso_grid_square::GetSquare;

/// `ComponentType.FluidContainer.GetID()`
const FLUID_CONTAINER: i16 = 2;
const WORLD_OBJECT: &str = "zombie.iso.objects.IsoWorldInventoryObject";

/// The bytes of the item as it lies on the ground, turned by the constructor of the world object. An item whose
/// writer is missing keeps the turn it was loaded with.
pub(super) fn saved_bytes(
    s: &Rc<JavaStatics>,
    before: &InventoryItem,
    now: &InventoryItem,
) -> Result<Vec<u8>, Fail> {
    with_factory(s, |factory| {
        now.save_changed(factory)
            .or_else(|_| before.save_changed(factory))
    })
}

/// Runs `f` with the factory the chunk loads read their items with.
pub(super) fn with_factory<R>(
    s: &JavaStatics,
    f: impl FnOnce(&InventoryItemFactory<'_>) -> Result<R, String>,
) -> Result<R, Fail> {
    let client = s.state.client.borrow().clone();
    let shared = client
        .as_ref()
        .and_then(|c| c.shared.get())
        .ok_or_else(npe)?;
    let tables = s.state.world_tables.borrow().clone().ok_or_else(npe)?;
    let mut tables = tables.borrow_mut();
    let Some(Ok(t)) = tables.as_mut() else {
        return Err(npe());
    };
    let ChunkTables {
        dictionary,
        sprites,
        alias,
        recorded_media,
        recorded_media_lua,
        item_factory,
        ..
    } = &mut **t;
    let factory = match item_factory.take() {
        Some(made) => InventoryItemFactory::from_tables(dictionary, made),
        None => {
            let mut f = InventoryItemFactory::new(
                dictionary,
                &shared.scripts,
                recorded_media.clone(),
                recorded_media_lua,
            );
            f.set_flatpack_sprites(sprites, alias);
            f
        }
    };
    let made = f(&factory);
    *item_factory = Some(factory.into_tables());
    made.map_err(|e| not_ported(&e))
}

/// zombie.iso.IsoGridSquare.AddWorldInventoryItem(InventoryItem, float, float, float, boolean)
pub(super) fn add_world_inventory_item(
    s: &Rc<JavaStatics>,
    q: &GridSquareObject,
    item: &Rc<dyn Userdata>,
    offset: (f32, f32, f32),
) -> Result<(), Fail> {
    add_to_ground(s, q, item, offset, false)
}

/// The same; `spawned` is what zombie.inventory.ItemSpawner.spawnItem then sets, `setIgnoreRemoveSandbox(true)`
pub(super) fn add_to_ground(
    s: &Rc<JavaStatics>,
    q: &GridSquareObject,
    item: &Rc<dyn Userdata>,
    (mut xoff, mut yoff, zoff): (f32, f32, f32),
    spawned: bool,
) -> Result<(), Fail> {
    let mut before = read_item(item, |i| Ok(i.clone()))?;
    let generator = before.full_type.contains(".Generator")
        || super::container_items::with_script_and_all(s, item, |_, i, _| {
            use crate::zombie::inventory::item_picker_roll::{has_tag, script_str};
            has_tag(i, "base:generator") && script_str(i, "worldObjectSprite").is_some()
        })?;
    if generator {
        super::generator::new_generator(s, item, q)?;
        let listed = item_of(item)?.listed.borrow().clone();
        if let Some(c) = listed.and_then(|c| c.upgrade()) {
            let c: Rc<dyn Userdata> = c;
            do_remove_item(&c, item)?;
        }
        return Ok(());
    }
    let what = if ["Base.CorpseMale", "Base.CorpseFemale", "Base.CorpseAnimal"]
        .iter()
        .any(|c| before.full_type.eq_ignore_ascii_case(c))
    {
        Some("a corpse")
    } else {
        None
    };
    if let Some(what) = what {
        return Err(not_ported(&format!(
            "IsoGridSquare.AddWorldInventoryItem of {what} ({})",
            before.full_type
        )));
    }
    // IsoWorldInventoryObject.<init>
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    // GameEntityFactory.TransferComponent(item, this, ComponentType.FluidContainer)
    let fluid = take_fluid(&mut before.components);
    let mut now = before.clone();
    {
        let mut rand = client.rand_standard.borrow_mut();
        now.world_x_rotation = 0.0;
        now.world_y_rotation = 0.0;
        if now.world_z_rotation < 0.0 {
            now.world_z_rotation = rand.next_range(0, 360) as f32;
        }
        if xoff == 0.0 {
            xoff = rand.next(1000) as f32 / 1000.0f32;
        }
        if yoff == 0.0 {
            yoff = rand.next(1000) as f32 / 1000.0f32;
        }
    }
    let raw_item = saved_bytes(s, &before, &now)?;
    let mut drop_time = 0.0;
    super::exposed_game_time::with_game_time(s, |g| drop_time = g.get_world_age_hours());
    let at = (q.x, q.y, q.z);
    let save = ObjectSave {
        key_id: now.key_id,
        components: fluid.into_iter().collect(),
        class: ClassSave::WorldInventory(Box::new(WorldInventorySave {
            xoff,
            yoff,
            zoff,
            offset_x: 0.0,
            offset_y: 0.0,
            item: Some(now.clone()),
            raw_item,
            drop_time,
            ignore_remove_sandbox: spawned,
            extended_placement: false,
        })),
        ..ObjectSave::default()
    };
    // `objects` first, so that the new one is appended to the same list
    let list = q.objects(s)?;
    let index = {
        let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
        let tables = s.state.world_tables.borrow().clone().ok_or_else(npe)?;
        let (mut grid, mut tables) = (grid.borrow_mut(), tables.borrow_mut());
        let Some(Ok(t)) = tables.as_mut() else {
            return Err(npe());
        };
        let sq = grid.square_mut(at).ok_or_else(npe)?;
        sq.add_floor_object(&mut t.sprites, now.name.clone(), save.clone());
        sq.objects.len() - 1
    };
    // item.setContainer(null). The floor list of the loot window drops it here, not at its next refresh
    let listed = item_of(item)?
        .listed
        .borrow()
        .as_ref()
        .and_then(std::rc::Weak::upgrade);
    if let Some(c) = listed {
        let c: Rc<dyn Userdata> = c;
        do_remove_item(&c, item)?;
    }
    item_of(item)?.no_container.set(false);
    write_item(&item_of(item)?.place(), |i| *i = now)?;
    let o = MapObjectObject::on_floor(at, index, WORLD_OBJECT, item)?;
    list.0.borrow_mut().push(Object::Userdata(o));
    s.state
        .world_requests
        .borrow_mut()
        .push(WorldRequest::AddFloorItem {
            at,
            save: Box::new(save),
        });
    super::appliances::process_drainables(s, item)
}

/// The FluidContainer component, taken off its entity (one left without components has none)
fn take_fluid(components: &mut Option<Vec<(i16, Vec<u8>)>>) -> Option<(i16, Vec<u8>)> {
    let list = components.as_mut()?;
    let at = list.iter().position(|(id, _)| *id == FLUID_CONTAINER)?;
    let fluid = list.remove(at);
    if list.is_empty() {
        *components = None;
    }
    Some(fluid)
}

/// The item goes to the player's inventory: what this port does with one it cannot put on the ground.
fn give_back(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    item: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let Some(Object::Userdata(p)) = s.state.iso_players.borrow().first().cloned().flatten() else {
        return Ok(());
    };
    let p = p
        .as_any()
        .downcast_ref::<IsoPlayerObject>()
        .ok_or_else(npe)?;
    let c: Rc<dyn Userdata> = p.inventory.clone();
    let o = item_of(item)?;
    let listed = o.listed.borrow().as_ref().and_then(std::rc::Weak::upgrade);
    if let Some(from) = listed {
        let from: Rc<dyn Userdata> = from;
        do_remove_item(&from, item)?;
    }
    o.no_container.set(false);
    add_item(s, thread, &c, item)?;
    Ok(())
}

/// `objects.remove(obj)`, and the end of zombie.iso.IsoGridSquare.RemoveTileObject for what is not a ground object:
/// RecalcAllWithNeighbours(true). -1 when the square does not hold it.
pub(super) fn remove_floor_object(
    s: &Rc<JavaStatics>,
    q: &GridSquareObject,
    obj: &Rc<dyn Userdata>,
) -> Result<i32, Fail> {
    let index = remove_from_square(s, q, obj)?;
    if index != -1 && obj.class().name != WORLD_OBJECT {
        super::exposed_sprites::with_sprites(s, |t| {
            let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
            let grid = &mut *grid.borrow_mut();
            recalc_all_with_neighbours(grid, (q.x, q.y, q.z), &t.sprites, &t.alias);
            Ok(())
        })?;
    }
    Ok(index)
}

/// zombie.iso.IsoObject.removeFromSquare: the square's properties stay as they are.
pub(super) fn remove_from_square(
    s: &Rc<JavaStatics>,
    q: &GridSquareObject,
    obj: &Rc<dyn Userdata>,
) -> Result<i32, Fail> {
    let list = q.objects(s)?;
    let found = list
        .0
        .borrow()
        .iter()
        .position(|o| matches!(o, Object::Userdata(u) if Rc::ptr_eq(u, obj)));
    let Some(index) = found else {
        return Ok(-1);
    };
    let ground = obj.class().name == WORLD_OBJECT;
    if !ground
        && !matches!(
            obj.class().name,
            "zombie.iso.IsoObject"
                | "zombie.iso.objects.IsoDoor"
                | "zombie.iso.objects.IsoThumpable"
                | "zombie.iso.objects.IsoTree"
                | "zombie.iso.objects.IsoTrap"
                | "zombie.iso.objects.IsoCarBatteryCharger"
                | "zombie.iso.objects.IsoFireplace"
                | "zombie.iso.objects.IsoBarbecue"
                | "zombie.iso.objects.IsoRadio"
                | "zombie.iso.objects.IsoTelevision"
                | "zombie.iso.objects.IsoBarricade"
                | "zombie.iso.objects.IsoWindow"
                | "zombie.iso.objects.IsoWindowFrame"
                | "zombie.iso.objects.IsoCurtain"
                | "zombie.iso.objects.IsoLightSwitch"
                | "zombie.iso.objects.IsoCompost"
                | "zombie.iso.objects.IsoMannequin"
        )
    {
        return Err(not_ported(&format!(
            "IsoGridSquare.RemoveTileObject of a {}",
            obj.class().name
        )));
    }
    let at = (q.x, q.y, q.z);
    let (id, fluid) = {
        let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
        let mut grid = grid.borrow_mut();
        let sq = grid.square_mut(at).ok_or_else(npe)?;
        sq.objects.get(index).ok_or_else(npe)?;
        let gone = sq.remove_object(index);
        let mut components = gone.save.as_ref().map(|v| v.components.clone());
        let what = (gone.floor_item_id(), take_fluid(&mut components));
        if let Some(m) = obj.as_any().downcast_ref::<MapObjectObject>() {
            if !ground {
                *m.loose.object.borrow_mut() = Some(Box::new(gone));
            }
        }
        what
    };
    if !ground {
        super::exposed_doors::request(s, WorldRequest::RemoveObject { at, index });
    }
    list.0.borrow_mut().remove(index);
    super::building::renumber(&list, index);
    if let Some(m) = obj.as_any().downcast_ref::<MapObjectObject>() {
        m.index.set(usize::MAX);
        if let Some(item) = m.floor_item.borrow().as_ref() {
            // removeFromSquare: TransferComponent(this, item, ComponentType.FluidContainer)
            if let Some(fluid) = fluid {
                write_item(&item_of(item)?.place(), |i| {
                    let components = i.components.get_or_insert_default();
                    components.retain(|(id, _)| *id != FLUID_CONTAINER);
                    components.push(fluid);
                })?;
            }
            *item_of(item)?.removed_world_item.borrow_mut() = m.weak().upgrade();
        }
    }
    if let Some(id) = id {
        s.state
            .world_requests
            .borrow_mut()
            .push(WorldRequest::RemoveFloorItem { at, id });
    }
    Ok(index as i32)
}

/// IsoGridSquare.transmitRemoveItemFromSquare
pub(super) fn transmit_remove_from(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    q: &GridSquareObject,
    obj: &Rc<dyn Userdata>,
) -> Result<i32, Fail> {
    let list = q.objects(s)?;
    let is = |o: &Object| matches!(o, Object::Userdata(u) if Rc::ptr_eq(u, obj));
    if !list.0.borrow().iter().any(is) {
        return Ok(-1);
    }
    let env = s.env()?;
    let args = [Object::Userdata(obj.clone())];
    s.events
        .trigger_event("OnObjectAboutToBeRemoved", &env, t, &args)?;
    remove_floor_object(s, q, obj)
}

/// zombie.iso.IsoGridSquare.RemoveTileObject(obj). NOT PORTED: an object of more than one square
/// (IsoObjectUtils.safelyRemoveTileObjectFromSquare) is refused, and what is on a removed table keeps its height
pub(super) fn remove_tile_object(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    q: &GridSquareObject,
    obj: &Rc<dyn Userdata>,
) -> Result<i32, Fail> {
    if super::building::is_multi_square(s, obj)? {
        return Err(not_ported(
            "IsoGridSquare.RemoveTileObject of an object on several squares",
        ));
    }
    let index = transmit_remove_from(s, t, q, obj)?;
    let env = s.env()?;
    let args = [Object::Userdata(obj.clone())];
    s.events.trigger_event("OnTileRemoved", &env, t, &args)?;
    Ok(index)
}

/// `worldObj.getSquare().transmitRemoveItemFromSquare(worldObj)`
pub(super) fn transmit_remove(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    w: &Rc<MapObjectObject>,
) -> Result<(), Fail> {
    let (x, y, z) = w.at;
    let q = super::exposed_player::square_object(&s.state, x, y, z);
    let obj: Rc<dyn Userdata> = w.clone();
    transmit_remove_from(s, t, &q, &obj).map(drop)
}

/// `worldObj.getSquare().AddWorldInventoryItem(newItem, 0, 0, 0, true)`
pub(super) fn add_beside(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    w: &MapObjectObject,
    item: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let (x, y, z) = w.at;
    let q = super::exposed_player::square_object(&s.state, x, y, z);
    if let Err(e) = add_world_inventory_item(s, &q, item, (0.0, 0.0, 0.0)) {
        give_back(s, t, item)?;
        return Err(e);
    }
    Ok(())
}

fn square(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    square_arg(cf, 0)
}

fn grid_square(u: &Rc<dyn Userdata>) -> Result<&GridSquareObject, Fail> {
    u.as_any().downcast_ref().ok_or_else(npe)
}

/// IsoGridSquare.AddWorldInventoryItem(String, float, float, float, boolean, boolean). Without a render square's
/// chunk to invalidate; `transmitCompleteItemToClients` and SynchSpawn send nothing in singleplayer.
fn add_type(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
    item_type: &str,
) -> super::exposer::Ret {
    let auto_age = match n {
        5 => true,
        6 => bool_arg(cf, 5)?,
        _ => {
            want_args(n, true, 6)?;
            bool_arg(cf, 6)?;
            bool_arg(cf, 5)?
        }
    };
    let offset = (float_arg(cf, 2)?, float_arg(cf, 3)?, float_arg(cf, 4)?);
    let u = square(cf)?;
    let Some(item) = super::new_game_player::create_item(s, t, item_type)? else {
        return ret(cf, Object::Nil);
    };
    let ages = auto_age && matches!(item.kind, ItemKind::Food(..));
    let item = super::item_place::loose_item(item)?;
    if ages {
        super::appliances::set_auto_age_on_ground(s, &item)?;
    }
    add_world_inventory_item(s, grid_square(&u)?, &item, offset)?;
    ret(cf, Object::Userdata(item))
}

/// The ground items asked for since `from` as they are now: a script goes on changing the item it put down (in the
/// original the world holds the same object).
pub(super) fn refresh_added(s: &Rc<JavaStatics>, from: usize) -> Result<(), Fail> {
    let mut requests = s.state.world_requests.borrow_mut();
    for r in requests.iter_mut().skip(from) {
        let WorldRequest::AddFloorItem { at, save } = r else {
            continue;
        };
        let (x, y, z) = *at;
        let ClassSave::WorldInventory(w) = &mut save.class else {
            continue;
        };
        let Some(id) = w.item.as_ref().map(|i| i.id) else {
            continue;
        };
        let list = super::exposed_player::square_object(&s.state, x, y, z).objects(s)?;
        for o in list.0.borrow().iter() {
            let Object::Userdata(u) = o else { continue };
            let Some(o) = u.as_any().downcast_ref::<MapObjectObject>() else {
                continue;
            };
            let Some(item) = o.floor_item.borrow().clone() else {
                continue;
            };
            let now = read_item(&item, |i| Ok(i.clone()))?;
            if now.id != id {
                continue;
            }
            w.raw_item = with_factory(s, |factory| now.save_changed(factory))?;
            w.item = Some(now);
            // the session's own square, which the next object read from it comes from
            let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
            let mut grid = grid.borrow_mut();
            let q = grid.square_mut((x, y, z)).ok_or_else(npe)?;
            let mine = q.objects.get_mut(o.index.get()).ok_or_else(npe)?;
            if let Some(v) = mine.save.as_mut() {
                if let ClassSave::WorldInventory(v) = &mut v.class {
                    v.item.clone_from(&w.item);
                    v.raw_item.clone_from(&w.raw_item);
                }
            }
            break;
        }
    }
    Ok(())
}

pub(super) fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGridSquare.AddWorldInventoryItem (InventoryItem, x, y, height[, transmit]): the item; (type or ItemKey, x,
        // y, height[, autoAge[, synchSpawn]]): a new item, or null
        "AddWorldInventoryItem" => |s, t, cf, n| {
            let item_type = match cf.get(1) {
                Object::String(_) => string_arg(cf, 1)?,
                Object::Userdata(u) => u
                    .as_any()
                    .downcast_ref::<JavaObject>()
                    .filter(|o| o.class.name == "zombie.scripting.objects.ItemKey")
                    .and_then(object_to_string),
                _ => None,
            };
            if let Some(item_type) = item_type {
                return add_type(s, t, cf, n, &item_type);
            }
            if n != 5 {
                want_args(n, true, 5)?;
                bool_arg(cf, 5)?;
            }
            let u = square(cf)?;
            let item = match cf.get(1) {
                Object::Userdata(u) => u,
                Object::Nil => return Err(npe()),
                _ => return Err(npe()),
            };
            let offset = (float_arg(cf, 2)?, float_arg(cf, 3)?, float_arg(cf, 4)?);
            if let Err(e) = add_world_inventory_item(s, grid_square(&u)?, &item, offset) {
                give_back(s, t, &item)?;
                return Err(e);
            }
            ret(cf, Object::Userdata(item))
        },
        // IsoGridSquare.transmitRemoveItemFromSquare (IsoObject): RemoveTileObject of a ground item
        "transmitRemoveItemFromSquare" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(obj) = cf.get(1) else {
                return ret_int(cf, -1);
            };
            let u = square(cf)?;
            let q = grid_square(&u)?;
            let index = transmit_remove_from(s, t, q, &obj)?;
            ret_int(cf, index)
        },
        "RemoveTileObject" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(obj) = cf.get(1) else {
                return Err(npe());
            };
            let u = square(cf)?;
            let index = remove_tile_object(s, t, grid_square(&u)?, &obj)?;
            ret_int(cf, index)
        },
        // IsoGridSquare.removeWorldObject: removeFromWorld, removeFromSquare
        "removeWorldObject" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if let Object::Userdata(obj) = cf.get(1) {
                let u = square(cf)?;
                remove_floor_object(s, grid_square(&u)?, &obj)?;
            }
            Ok(0)
        },
        "getApparentZ" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y, z) = square_xyz(cf)?;
            let (dx, dy) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            let v = with_tables(s, |g, t| {
                let q = g.get_grid_square(x, y, z).ok_or_else(npe)?;
                Ok(q.get_apparent_z(&t.alias, dx, dy, true))
            })?;
            ret_float(cf, v)
        },
        _ => return None,
    })
}

pub(super) fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGameCharacter.isSeatedInVehicle: `vehicle` is null, no vehicle is entered in the session
        "isSeatedInVehicle" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, false)
        },
        // IsoPlayer.isAttacking: `attackType` is not NONE. PLACEHOLDER: always false here, the swing lives in the
        // client's controller (`player_controller.rs`), which does not tell the session
        "isAttacking" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, false)
        },
        // IsoGameCharacter.playDropItemSound
        "playDropItemSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = super::timed_action::character_arg(cf, 0)?;
            let Object::Userdata(_) = cf.get(1) else {
                return ret_int(cf, 0);
            };
            let item = super::exposed_inventory_item::item_arg(cf, 1)?;
            let bag = read_item(&item, |i| Ok(matches!(i.kind, ItemKind::Container(_))))?;
            let sound = super::item_fields::drop_sound(s, &item)?;
            let id = match sound.or_else(|| bag.then(|| "DropBag".into())) {
                Some(v) => super::timed_action::play_sound(s, &p, v)?,
                None => 0,
            };
            ret(cf, Object::Number(id as f64))
        },
        _ => return None,
    })
}

pub(super) fn item_method(name: &str) -> Option<Imp> {
    Some(match name {
        // InventoryItem.setWorldItem: `worldItem`
        "setWorldItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let u = this::<super::exposed_inventory_item::LoadedItemObject>(cf)?;
            let w = match cf.get(1) {
                Object::Userdata(o) => Some(
                    o.as_any()
                        .downcast_ref::<MapObjectObject>()
                        .ok_or_else(npe)?
                        .weak(),
                ),
                _ => None,
            };
            *item_of(&u)?.world_item.borrow_mut() = w;
            *item_of(&u)?.removed_world_item.borrow_mut() = None;
            Ok(0)
        },
        _ => return None,
    })
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // DesignationZoneAnimal.removeItemFromGround: `getZone` is null, the session has no designation zones
        ("zombie.iso.areas.DesignationZoneAnimal", "removeItemFromGround") => |_, _, _, _| Ok(0),
        _ => return None,
    })
}
