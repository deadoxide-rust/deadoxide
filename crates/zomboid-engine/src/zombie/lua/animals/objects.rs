//! The animals' objects of the world as Lua values: zombie.iso.objects.IsoFeedingTrough and zombie.iso.IsoButcherHook
//! (a hutch is in `hutch`, a track in `tracks`), and what the other files ask of a square's objects.
//!
//! Known differences: a trough's container is settled when the Lua asks for its overlay (`checkOverlayFull`, which
//! MOFeedingTrough calls right after it puts the trough down), not by `addToWorld`; the global object of the trough
//! system is not told of a change (`updateLuaObject`). NOT PORTED: a hook's sounds, `handleBurning`.
use std::cell::RefCell;
use std::rc::Rc;

use super::super::building::{change, save};
use super::super::container_follow::set_overlay_sprite;
use super::super::exposed_doors::{as_player, map_object, player_arg};
use super::super::exposed_item_container::MapContainerObject;
use super::super::exposed_methods::{
    bool_arg, float_arg, npe, ret, ret_bool, ret_float, ret_int, string_arg_nn, table_arg, this,
    want_args, ArrayListObject,
};
use super::super::exposed_player::{square_object, MapObjectObject};
use super::super::exposed_sprites::with_sprites;
use super::super::exposer::{Fail, Imp, JavaEnum, JavaStatics};
use super::super::item_place::{not_ported, values_of};
use super::super::world_init_host::ChunkTables;
use super::super::{container_items, exposed_ui, fluid_container};
use super::ground::Items;
use super::{mod_data, object_or_nil, on_animal, thrown, with_live};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, Userdata};
use crate::zombie::characters::animals::live::ground::{Effect, Key, Square, ZoneObject};
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::objects::animal_objects::{FeedingTroughSave, HutchSave};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;

pub const TROUGH: &str = "zombie.iso.objects.IsoFeedingTrough";
pub const HOOK: &str = "zombie.iso.IsoButcherHook";
/// The GameEntity component id of a FluidContainer
const FLUID: i16 = 2;

/// What an object of a square is to an animal zone
pub enum ZoneKind {
    Item,
    Is(ZoneObject),
    Other,
}

/// The part of zombie.iso.areas.DesignationZoneAnimal.check that looks at one object
pub fn zone_object(o: &IsoObject, t: &ChunkTables) -> ZoneKind {
    let class = o.save.as_ref().map(|v| &v.class);
    match (&o.kind, class) {
        (ObjectKind::IsoWorldInventoryObject, _) => ZoneKind::Item,
        (ObjectKind::IsoFeedingTrough, Some(ClassSave::FeedingTrough(v))) if v.linked_y == 0 => {
            ZoneKind::Is(ZoneObject::Trough)
        }
        (ObjectKind::IsoHutch, Some(ClassSave::Hutch(h))) if h.master.is_some() => {
            ZoneKind::Is(ZoneObject::Hutch)
        }
        _ if o.has_property(&t.sprites, F::water) => ZoneKind::Is(ZoneObject::Water),
        _ => ZoneKind::Other,
    }
}

/// zombie.iso.areas.DesignationZoneAnimal.isItemFood, isItemDung and isItemFeather of an item on the ground
pub fn ground_item(
    s: &Rc<JavaStatics>,
    world: &Rc<dyn Userdata>,
    items: &Items,
) -> Result<Option<ZoneObject>, Fail> {
    let Some(u) = super::super::exposed_player::floor_item(s, map_object(world)?)? else {
        return Ok(None);
    };
    let class = u.class().name;
    let (dung, feather, feed) = container_items::with_script_and_all(s, &u, |_, script, _| {
        use crate::zombie::inventory::item_picker_roll::{has_tag, script_bool, script_str};
        let feed = script_str(script, "animalFeedType").is_some_and(|t| !t.is_empty());
        (
            script_bool(script, "isDung"),
            has_tag(script, "Feather"),
            feed,
        )
    })?;
    let live = fluid_container::live_of(s, &u)?;
    let water = live.is_some_and(|l| {
        let names = l.fluid_names();
        let pure = names.iter().all(|n| n == "Water" || n == "TaintedWater");
        !names.is_empty() && pure && l.rain_catcher() > 0.0
    });
    let food = class.ends_with(".Food") || feed && class.ends_with(".DrainableComboItem") || water;
    let item = items.key(&u)?;
    Ok(Some(ZoneObject::Item {
        item,
        food,
        dung,
        feather,
    }))
}

/// The first object of a square with this simple class name
pub fn object_of(
    s: &Rc<JavaStatics>,
    at: Square,
    class: &str,
) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    let loaded = super::super::exposed_player::with_tables(s, |g, _| {
        use crate::zombie::iso::iso_grid_square::GetSquare;
        let Some(q) = g.get_grid_square(at.0, at.1, at.2) else {
            return Ok(None);
        };
        Ok(q.objects.iter().position(|o| o.kind.class_name() == class))
    })?;
    let Some(index) = loaded else { return Ok(None) };
    match super::super::exposed_doors::object_at(s, at, Some(index))? {
        Object::Userdata(u) => Ok(Some(u)),
        _ => Ok(None),
    }
}

/// The grazed floor: `getFloor().addAttachedAnimSprite("blends_natural_01_87")` of IsoGridSquare.removeGrass
pub fn graze(s: &Rc<JavaStatics>, floor: &MapObjectObject) -> Result<(), Fail> {
    let sprite = with_sprites(s, |t| Ok(t.sprites.get_sprite("blends_natural_01_87")))?;
    change(s, floor, |o| {
        o.attach(sprite);
        Ok(())
    })
}

// ---- IsoFeedingTrough

/// The fields of the trough itself
pub fn trough_save(s: &JavaStatics, o: &MapObjectObject) -> Result<FeedingTroughSave, Fail> {
    o.with(s, |o, _| match o.save.as_ref().map(|v| &v.class) {
        Some(ClassSave::FeedingTrough(v)) => Ok(v.clone()),
        _ => Ok(FeedingTroughSave::default()),
    })
}

fn change_trough(
    s: &JavaStatics,
    o: &MapObjectObject,
    f: impl FnOnce(&mut FeedingTroughSave),
) -> Result<(), Fail> {
    let mut v = trough_save(s, o)?;
    f(&mut v);
    change(s, o, |o| {
        save(o).class = ClassSave::FeedingTrough(v);
        Ok(())
    })
}

/// zombie.iso.objects.IsoFeedingTrough.initWithDef: the entry of `FeedingTroughDef` with the sprite, null for a slave
fn trough_def(s: &Rc<JavaStatics>, o: &MapObjectObject) -> Result<Option<TableRef>, Fail> {
    if trough_save(s, o)?.is_slave() {
        return Ok(None);
    }
    trough_def_of(s, o)
}

fn trough_def_of(s: &Rc<JavaStatics>, o: &MapObjectObject) -> Result<Option<TableRef>, Fail> {
    let Some(name) = o.sprite_name(s)? else {
        return Ok(None);
    };
    let all = KahluaTableImpl::rawget_table(&s.env()?, "FeedingTroughDef").map_err(Fail::Lua)?;
    for (_, def) in all.iter().flat_map(KahluaTableImpl::iterate_snapshot) {
        let Object::Table(def) = def else { continue };
        for key in ["spriteW", "spriteN"] {
            let sprites = KahluaTableImpl::rawget_table(&def, key).map_err(Fail::Lua)?;
            let mut sprites = sprites.iter().flat_map(KahluaTableImpl::iterate_snapshot);
            if sprites.any(
                |(_, v)| matches!(v, Object::String(v) if String::from_utf16_lossy(&v) == name),
            ) {
                return Ok(Some(def));
            }
        }
    }
    Ok(None)
}

fn def_float(def: Option<&TableRef>, key: &str) -> Result<f32, Fail> {
    def.map_or(Ok(0.0), |d| KahluaTableImpl::rawget_float(d, key))
        .map_err(Fail::Lua)
}

/// `getMaxFeed()`
fn max_feed(s: &Rc<JavaStatics>, o: &MapObjectObject) -> Result<i32, Fail> {
    trough_def(s, o)?.map_or(Ok(0), |d| {
        KahluaTableImpl::rawget_int_of(&d, "maxFeed").map_err(Fail::Lua)
    })
}

/// `getContainer()`
fn container(s: &JavaStatics, o: &MapObjectObject) -> Result<Option<Rc<MapContainerObject>>, Fail> {
    Ok(o.containers(s)?.first().cloned())
}

/// `this.container = ...`
fn set_container(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    new: Option<ItemContainer>,
) -> Result<(), Fail> {
    let o = map_object(u)?;
    change(s, o, |o| {
        o.containers.clear();
        save(o).containers = new.into_iter().collect();
        Ok(())
    })?;
    // the next `containers` makes the Lua value
    *o.containers.borrow_mut() = None;
    Ok(())
}

/// zombie.iso.objects.IsoFeedingTrough.createFluidContainer (GameEntityFactory.AddComponent replaces the one there)
fn create_fluid_container(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<(), Fail> {
    let o = map_object(u)?;
    let max_water = def_float(trough_def(s, o)?.as_ref(), "maxWater")?;
    let bytes = fluid_container::empty_container(
        max_water,
        0.55,
        &["Water".to_string(), "TaintedWater".to_string()],
    )
    .map_err(thrown)?;
    change(s, o, |o| {
        let all = &mut save(o).components;
        all.retain(|(id, _)| *id != FLUID);
        all.push((FLUID, bytes));
        Ok(())
    })
}

/// zombie.iso.objects.IsoFeedingTrough.removeFluidContainer
fn remove_fluid_container(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<(), Fail> {
    change(s, map_object(u)?, |o| {
        save(o).components.retain(|(id, _)| *id != FLUID);
        Ok(())
    })
}

/// zombie.iso.objects.IsoFeedingTrough.checkContainer
pub fn check_container(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<(), Fail> {
    let o = map_object(u)?;
    if trough_save(s, o)?.is_slave() {
        // setContainer does nothing for a slave, whose container is null
        if container(s, o)?.is_some() {
            set_container(s, u, None)?;
        }
        return Ok(());
    }
    let live = fluid_container::live_of(s, u)?;
    if live.is_some_and(|l| !l.is_empty()) {
        if container(s, o)?.is_some() {
            set_container(s, u, None)?;
        }
    } else if container(s, o)?.is_none() {
        let new = ItemContainer {
            r#type: "trough".to_string(),
            // the field initialiser of ItemContainer
            capacity: 50,
            ..ItemContainer::default()
        };
        set_container(s, u, Some(new))?;
    }
    Ok(())
}

/// zombie.iso.objects.IsoFeedingTrough.getWater
fn water(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<f32, Fail> {
    Ok(fluid_container::live_of(s, u)?.map_or(0.0, |l| l.amount()))
}

/// zombie.iso.objects.IsoFeedingTrough.getMaxWater
fn max_water(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<f32, Fail> {
    Ok(fluid_container::live_of(s, u)?.map_or(0.0, |l| l.capacity()))
}

/// zombie.iso.objects.IsoFeedingTrough.removeWater, and onFluidContainerUpdate of the container it changed
pub fn trough_remove_water(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
    amount: f32,
) -> Result<(), Fail> {
    let Some(mut live) = fluid_container::live_of(s, u)? else {
        return Ok(());
    };
    live.remove(amount.max(0.0));
    fluid_container::store(s, &live, u)?;
    check_container(s, u)?;
    check_overlay(s, map_object(u)?)
}

/// zombie.iso.objects.IsoFeedingTrough.getCurrentFeedAmount
fn current_feed_amount(s: &Rc<JavaStatics>, o: &MapObjectObject) -> Result<f32, Fail> {
    let Some(c) = container(s, o)? else {
        return Ok(0.0);
    };
    let c: Rc<dyn Userdata> = c;
    let mut result = 0.0f32;
    for u in values_of(&c)? {
        let class = u.class().name;
        if class.ends_with(".Food") {
            let hunger = super::super::item_place::read_item(&u, |i| Ok(food_hunger(i)))?;
            result += hunger.abs();
        }
        if class.ends_with(".DrainableComboItem") {
            let feed = container_items::with_script_and_all(s, &u, |i, script, _| {
                use crate::zombie::inventory::item_picker_roll::script_str;
                let feed = script_str(script, "animalFeedType").is_some_and(|t| !t.is_empty());
                feed.then_some(i.uses)
            })?;
            if let Some(uses) = feed {
                result += uses as f32 * 0.1f32;
            }
        }
    }
    Ok(crate::java::math_round_f32(result * 100.0) as f32 / 100.0)
}

/// `Food.getHungerChange()` of a trough's food. shortcut: `hungChange`, without what cooking, burning or rot takes off;
/// upgrade by asking the item's own method when a trough holds cooked food.
fn food_hunger(i: &crate::zombie::inventory::inventory_item::InventoryItem) -> f32 {
    match &i.kind {
        crate::zombie::inventory::inventory_item::ItemKind::Food(f) => f.hung_change,
        _ => 0.0,
    }
}

/// zombie.iso.objects.IsoFeedingTrough.checkOverlay of one trough
fn overlay_one(
    s: &Rc<JavaStatics>,
    o: &MapObjectObject,
    def: &TableRef,
    (amount, max): (f32, f32),
    is_water: bool,
    delete_previous: bool,
) -> Result<(), Fail> {
    let mut name = if delete_previous {
        None
    } else {
        o.with(s, |o, t| {
            let overlay = o.save.as_ref().and_then(|v| v.overlay_sprite);
            Ok(overlay.and_then(|r| t.sprites.sprite(r).name.clone()))
        })?
    };
    let (little, keys) = if is_water {
        (10.0f32, ["spriteWaterOverlay1", "spriteWaterOverlay2"])
    } else {
        (1.0f32, ["spriteFoodOverlay1", "spriteFoodOverlay2"])
    };
    let key = if amount > little && amount < max / 2.0 {
        Some(keys[0])
    } else if amount >= max / 2.0 {
        Some(keys[1])
    } else {
        None
    };
    if let Some(key) = key {
        let table = KahluaTableImpl::rawget_table(def, key).map_err(Fail::Lua)?;
        if let Some(table) = table {
            let sprite = o.sprite_name(s)?.unwrap_or_default();
            name = KahluaTableImpl::rawget_str(&table, &sprite).map_err(Fail::Lua)?;
        }
    }
    set_overlay_sprite(s, o, name)
}

/// zombie.iso.objects.IsoFeedingTrough.checkOverlay with `checkOtherTile`: this trough and the others of its sprite grid
fn overlay(
    s: &Rc<JavaStatics>,
    o: &MapObjectObject,
    is_water: bool,
    delete_previous: bool,
) -> Result<(), Fail> {
    // `def` is null for a slave, and the method then returns at once
    let Some(def) = trough_def(s, o)? else {
        return Ok(());
    };
    let amounts = if is_water {
        let u: Rc<dyn Userdata> = o.weak().upgrade().ok_or_else(npe)?;
        (water(s, &u)?, max_water(s, &u)?)
    } else {
        (current_feed_amount(s, o)?, max_feed(s, o)? as f32)
    };
    overlay_one(s, o, &def, amounts, is_water, delete_previous)?;
    if o.loose.object.borrow().is_some() {
        return Ok(());
    }
    for (at, index) in super::super::world_object::sprite_grid_objects(s, o)? {
        if (at, index) == (o.at, o.index.get()) {
            continue;
        }
        let Object::Userdata(other) = super::super::exposed_doors::object_at(s, at, Some(index))?
        else {
            continue;
        };
        if other.class().name == TROUGH {
            overlay_one(
                s,
                map_object(&other)?,
                &def,
                amounts,
                is_water,
                delete_previous,
            )?;
        }
    }
    Ok(())
}

/// zombie.iso.objects.IsoFeedingTrough.checkOverlayAfterAnimalEat
pub fn check_overlay(s: &Rc<JavaStatics>, o: &MapObjectObject) -> Result<(), Fail> {
    let is_water = container(s, o)?.is_none();
    overlay(s, o, is_water, true)
}

/// zombie.iso.objects.IsoFeedingTrough.getMasterTrough
fn master_trough(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<Object, Fail> {
    let o = map_object(u)?;
    let v = trough_save(s, o)?;
    if !v.is_slave() {
        return Ok(Object::Userdata(u.clone()));
    }
    let at = (v.linked_x, v.linked_y, o.at.2);
    Ok(object_of(s, at, "IsoFeedingTrough")?.map_or(Object::Nil, Object::Userdata))
}

/// zombie.iso.objects.IsoFeedingTrough(square, spriteName, linkedSquare)
fn new_trough(
    s: &Rc<JavaStatics>,
    at: Square,
    sprite: &str,
    linked: Option<Square>,
) -> Result<Rc<MapObjectObject>, Fail> {
    use crate::zombie::core::properties::iso_property_type as P;
    let (object, slave) = with_sprites(s, |t| {
        let r = t.sprites.get_sprite(sprite);
        let p = &t.sprites.sprite(r).properties;
        let mut containers = Vec::new();
        if let Some(capacity) = p.get(&t.alias, P::CONTAINER_CAPACITY) {
            let kind = p.get(&t.alias, P::CONTAINER).ok_or_else(npe)?;
            containers.push(ItemContainer {
                r#type: kind.to_string(),
                capacity: crate::java::parse_int(capacity)
                    .ok_or_else(|| thrown(format!("For input string: \"{capacity}\"")))?,
                explored: true,
                ..ItemContainer::default()
            });
        }
        let facing = p.get(&t.alias, P::FACING);
        let mut v = FeedingTroughSave {
            north: matches!(facing, Some("N" | "S")),
            ..FeedingTroughSave::default()
        };
        if let Some((x, y, _)) = linked {
            (v.linked_x, v.linked_y) = (x, y);
        } else if let Some(g) = t.sprites.sprite(r).sprite_grid {
            let grid = t.sprites.grid(g);
            let master = grid.get_width() * grid.get_height() - 1;
            if grid.get_sprite_index(r) != usize::try_from(master).ok() {
                v.linked_x = at.0 + grid.get_width() - grid.get_sprite_grid_pos_x(r) - 1;
                v.linked_y = at.1 + grid.get_height() - grid.get_sprite_grid_pos_y(r) - 1;
            }
        }
        let slave = v.is_slave();
        let id = t.sprites.sprite(r).id;
        let mut o = IsoObject::new(ObjectKind::IsoFeedingTrough, Some(r));
        let all = save(&mut o);
        all.sprite_id = id;
        all.special_tooltip = true;
        all.containers = if slave { Vec::new() } else { containers };
        all.class = ClassSave::FeedingTrough(v);
        Ok((o, slave))
    })?;
    let o = MapObjectObject::loose(at, TROUGH);
    *o.loose.object.borrow_mut() = Some(Box::new(object));
    if !slave {
        let u: Rc<dyn Userdata> = o.clone();
        create_fluid_container(s, &u)?;
    }
    Ok(o)
}

/// zombie.iso.objects.IsoFeedingTrough.onFoodAdded
fn on_food_added(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    remove_fluid_container(s, u)?;
    let o = map_object(u)?;
    overlay(s, o, false, true)?;
    let at = o.at;
    with_live(s, t, |live, cx| {
        let Some(zone) = live.zone_at(at) else {
            return Ok(());
        };
        for zone in live.all_d_zones(Vec::new(), zone, None) {
            for animal in live.animals_connected(zone) {
                live.call_to_trough(animal, at, cx);
            }
        }
        Ok(())
    })
}

fn receiver(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    this::<MapObjectObject>(cf)
}

fn trough_method(name: &str) -> Option<Imp> {
    Some(match name {
        "checkContainer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            check_container(s, &receiver(cf)?)?;
            Ok(0)
        },
        "initWithDef" => |_, _, _, n| {
            // the definition is looked up by the sprite each time it is asked for
            want_args(n, true, 0)?;
            Ok(0)
        },
        // the fields setMaxWater, setMaxFeed and setDef write are read from the sprite's definition, the one the game's
        // scripts give them. PLACEHOLDER: other numbers of a mod
        "setMaxWater" | "setMaxFeed" | "setDef" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            receiver(cf)?;
            Ok(0)
        },
        "setNorth" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let north = bool_arg(cf, 1)?;
            change_trough(s, map_object(&receiver(cf)?)?, |v| v.north = north)?;
            Ok(0)
        },
        "getLinkedX" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, trough_save(s, map_object(&receiver(cf)?)?)?.linked_x)
        },
        "getLinkedY" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, trough_save(s, map_object(&receiver(cf)?)?)?.linked_y)
        },
        "setLinkedX" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let x = super::super::exposed_methods::int_arg(cf, 1)?;
            change_trough(s, map_object(&receiver(cf)?)?, |v| v.linked_x = x)?;
            Ok(0)
        },
        "setLinkedY" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let y = super::super::exposed_methods::int_arg(cf, 1)?;
            change_trough(s, map_object(&receiver(cf)?)?, |v| v.linked_y = y)?;
            Ok(0)
        },
        "getMasterTrough" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, master_trough(s, &receiver(cf)?)?)
        },
        "checkOverlayFull" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            bool_arg(cf, 1)?;
            let u = receiver(cf)?;
            // addToWorld's checkContainer
            check_container(s, &u)?;
            let o = map_object(&u)?;
            overlay(s, o, false, false)?;
            overlay(s, o, true, false)?;
            Ok(0)
        },
        "checkOverlayAfterAnimalEat" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            check_overlay(s, map_object(&receiver(cf)?)?)?;
            Ok(0)
        },
        "onFoodAdded" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            on_food_added(s, t, &receiver(cf)?)?;
            Ok(0)
        },
        "onRemoveFood" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            overlay(s, o, false, true)?;
            let c: Rc<dyn Userdata> = container(s, o)?.ok_or_else(npe)?;
            if values_of(&c)?.is_empty() {
                create_fluid_container(s, &u)?;
            }
            Ok(0)
        },
        "getWater" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, water(s, &receiver(cf)?)?)
        },
        "getMaxWater" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, max_water(s, &receiver(cf)?)?)
        },
        "removeWater" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            trough_remove_water(s, &receiver(cf)?, float_arg(cf, 1)?)?;
            Ok(0)
        },
        "addWater" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let u = receiver(cf)?;
            let fluid = match cf.get(1) {
                Object::Userdata(f) => {
                    let name = f.as_any().downcast_ref::<JavaEnum>().map(|e| e.name);
                    name.ok_or_else(npe)?
                }
                _ => return Err(npe()),
            };
            let amount = float_arg(cf, 2)?;
            fluid_container::add_fluid(s, &u, fluid, Some(amount))?;
            check_container(s, &u)?;
            check_overlay(s, map_object(&u)?)?;
            Ok(0)
        },
        "getMaxFeed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, max_feed(s, map_object(&receiver(cf)?)?)?)
        },
        "getCurrentFeedAmount" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, current_feed_amount(s, map_object(&receiver(cf)?)?)?)
        },
        "isEmptyFeed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = trough_save(s, map_object(&receiver(cf)?)?)?;
            ret_bool(cf, v.feeding_types.is_empty())
        },
        "getFeedAmount" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let kind = string_arg_nn(cf, 1)?;
            let v = trough_save(s, map_object(&receiver(cf)?)?)?;
            let of = v.feeding_types.iter().find(|(k, _)| *k == kind);
            ret_float(cf, of.map_or(0.0, |f| f.1))
        },
        "getAllFeedingTypes" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = trough_save(s, map_object(&receiver(cf)?)?)?;
            let all = v.feeding_types.iter().map(|(k, _)| Object::str(k));
            let all: Vec<_> = all.collect();
            ret(cf, list(all))
        },
        "createFluidContainer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            create_fluid_container(s, &receiver(cf)?)?;
            Ok(0)
        },
        "removeFluidContainer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            remove_fluid_container(s, &receiver(cf)?)?;
            Ok(0)
        },
        "getLinkedAnimals" => |s, _, cf, n| {
            // `linkedAnimals`: DesignationZoneAnimal.reAttachAnimal empties it, and nothing the session runs fills it
            want_args(n, true, 0)?;
            let _ = (s, receiver(cf)?);
            ret(cf, list(Vec::new()))
        },
        _ => return None,
    })
}

/// A `new ArrayList` of these
pub fn list(all: Vec<Object>) -> Object {
    Object::Userdata(Rc::new(ArrayListObject(RefCell::new(all))))
}

// ---- IsoButcherHook

/// The fields of zombie.iso.IsoButcherHook, none of which is saved
#[derive(Clone, Default)]
pub struct Hook {
    pub animal: Option<Key>,
    pub removing_blood: bool,
    pub tick: f32,
    pub progress: f32,
    pub blood_at_start: f32,
    pub current_blood: f32,
    pub lua_hook: Option<TableRef>,
    /// GameEntity.usingPlayer: the one player
    pub used: bool,
}

fn hook_of(cf: &FrameRef) -> Result<Square, Fail> {
    let u = receiver(cf)?;
    Ok(map_object(&u)?.at)
}

fn with_hook<R>(s: &JavaStatics, at: Square, f: impl FnOnce(&mut Hook) -> R) -> R {
    f(s.state
        .live_animals
        .hooks
        .borrow_mut()
        .entry(at)
        .or_default())
}

fn blood(s: &Rc<JavaStatics>, animal: Key) -> Result<f32, Fail> {
    KahluaTableImpl::rawget_float(&mod_data(s, animal)?, "BloodQty").map_err(Fail::Lua)
}

/// zombie.iso.IsoButcherHook.stopRemovingBlood
fn stop_removing_blood(s: &Rc<JavaStatics>, t: &mut KahluaThread, at: Square) -> Result<(), Fail> {
    let table = with_hook(s, at, |h| {
        h.removing_blood = false;
        h.tick = 0.0;
        h.progress = 0.0;
        h.lua_hook.clone()
    });
    let f = container_items::function_object(s, "ISButcherHookUI.onStopBleedingAnimal")?;
    if let (Some(f), Some(table)) = (f, table) {
        exposed_ui::call_void(t, &f, &[Object::Table(table)])?;
    }
    Ok(())
}

/// zombie.iso.IsoButcherHook.update of every hook the Lua gave something
pub fn update_hooks(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    multiplier: f32,
    world_age_hours: f64,
) -> Result<(), Fail> {
    let all: Vec<Square> = s
        .state
        .live_animals
        .hooks
        .borrow()
        .keys()
        .copied()
        .collect();
    for at in all {
        if object_of(s, at, "IsoButcherHook")?.is_none() {
            // removeFromWorld
            let gone = s.state.live_animals.hooks.borrow_mut().remove(&at);
            if let Some(animal) = gone.and_then(|h| h.animal) {
                on_animal(s, animal, |a| a.animal.attach_back_to_hook = at)?;
            }
            continue;
        }
        // zombie.entity.UsingPlayerUpdateSystem.update
        let p = s.state.iso_players.borrow().first().cloned().flatten();
        let p = match &p {
            Some(Object::Userdata(u)) => Some(as_player(u)?),
            _ => None,
        };
        let near = p.is_some_and(|p| {
            let p = p.player.borrow();
            let m = &p.character.moving;
            let (x, y) = (at.0 as f32, at.1 as f32);
            m.x >= x - 10.0
                && m.x <= x + 10.0
                && m.y >= y - 10.0
                && m.y <= y + 10.0
                && m.z == at.2 as f32
        });
        if !near {
            with_hook(s, at, |h| h.used = false);
        }
        if with_hook(s, at, |h| h.removing_blood) {
            update_removing_blood(s, t, at, multiplier)?;
        }
        // updateDeathAge
        if let Some(animal) = with_hook(s, at, |h| h.animal) {
            let table = mod_data(s, animal)?;
            let get = |k| KahluaTableImpl::rawget(&table, &Object::str(k)).map_err(Fail::Lua);
            let set = |k, v: f64| {
                KahluaTableImpl::rawset(&table, Object::str(k), Object::Number(v));
            };
            if get("deathTime")?.is_nil() {
                set("deathTime", world_age_hours);
            }
            if let Object::Number(death) = get("deathTime")? {
                // GameTime.checkHours: a time after now becomes now
                let death = if death > world_age_hours {
                    world_age_hours
                } else {
                    death
                };
                set("deathAge", world_age_hours - death);
            }
        }
    }
    Ok(())
}

/// zombie.iso.IsoButcherHook.updateRemovingBlood
fn update_removing_blood(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    at: Square,
    multiplier: f32,
) -> Result<(), Fail> {
    let Some(animal) = with_hook(s, at, |h| h.animal) else {
        with_hook(s, at, |h| {
            h.removing_blood = false;
            h.tick = 0.0;
            h.progress = 0.0;
        });
        return Ok(());
    };
    let current = blood(s, animal)?;
    let done = with_hook(s, at, |h| {
        h.tick += multiplier;
        h.current_blood = current;
        let current_progress = 1.0 - h.current_blood / h.blood_at_start;
        let next_progress = 1.0 - (h.current_blood - 0.5) / h.blood_at_start;
        let diff = next_progress - current_progress;
        let tick_diff = h.tick / 30.0;
        h.progress = 1.0 - h.current_blood / h.blood_at_start + diff * tick_diff;
        if h.tick < 30.0 {
            return None;
        }
        h.tick = 0.0;
        h.current_blood -= 0.5;
        if h.current_blood <= 0.0 {
            h.current_blood = 0.0;
        }
        Some(h.current_blood)
    });
    let Some(left) = done else { return Ok(()) };
    let table = mod_data(s, animal)?;
    KahluaTableImpl::rawset(
        &table,
        Object::str("BloodQty"),
        Object::Number(f64::from(left)),
    );
    let place = on_animal(s, animal, |a| (a.animal.x, a.animal.y))?;
    let splats = super::draw(s, |r| {
        let count = r.next_range(5, 10);
        let one = |_| Effect::Blood {
            x: place.0 + r.next_float(-0.2, 0.2),
            y: place.1 + r.next_float(-0.2, 0.2),
            z: at.2 as f32,
            kind: r.next(20),
        };
        (0..count).map(one).collect::<Vec<_>>()
    })?;
    super::on_all(s, |live| live.effects.extend(splats))?;
    if left <= 0.0 {
        stop_removing_blood(s, t, at)?;
    }
    Ok(())
}

/// zombie.iso.IsoButcherHook.reattachAnimal
pub fn reattach_animal(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    hook: &Rc<dyn Userdata>,
    animal: Key,
) -> Result<(), Fail> {
    let at = map_object(hook)?.at;
    with_hook(s, at, |h| h.animal = Some(animal));
    on_animal(s, animal, |a| {
        a.animal.hook_square = Some(at);
        a.animal.on_hook = true;
        a.set_bool("onhook", true);
    })?;
    if let Some(f) = container_items::function_object(s, "ButcheringUtil.onReattachAnimal")? {
        let args = [Object::Userdata(hook.clone()), super::object(s, animal)];
        exposed_ui::call_void(t, &f, &args)?;
    }
    Ok(())
}

fn hook_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getAnimal" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let animal = with_hook(s, hook_of(cf)?, |h| h.animal);
            ret(cf, object_or_nil(s, animal))
        },
        // zombie.entity.GameEntity.getUsingPlayer, setUsingPlayer and isUsingPlayer
        "getUsingPlayer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let used = with_hook(s, hook_of(cf)?, |h| h.used);
            ret(
                cf,
                super::animal::player_object(s, used.then_some(super::animal::PLAYER)),
            )
        },
        "setUsingPlayer" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let used = player_arg(cf, 1)?.is_some();
            with_hook(s, hook_of(cf)?, |h| h.used = used);
            Ok(0)
        },
        "isUsingPlayer" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let target = player_arg(cf, 1)?.is_some();
            ret_bool(cf, target && with_hook(s, hook_of(cf)?, |h| h.used))
        },
        "setAnimal" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let animal = super::animal::arg_or_nil(cf, 1)?;
            with_hook(s, hook_of(cf)?, |h| h.animal = animal);
            Ok(0)
        },
        "startRemovingBlood" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (at, table) = (hook_of(cf)?, table_arg(cf, 1)?);
            let animal = with_hook(s, at, |h| h.animal).ok_or_else(npe)?;
            let quantity = blood(s, animal)?;
            with_hook(s, at, |h| {
                h.removing_blood = true;
                h.blood_at_start = quantity;
                h.lua_hook = table;
            });
            Ok(0)
        },
        "stopRemovingBlood" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            stop_removing_blood(s, t, hook_of(cf)?)?;
            Ok(0)
        },
        "isRemovingBlood" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, with_hook(s, hook_of(cf)?, |h| h.removing_blood))
        },
        "getRemovingBloodProgress" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, with_hook(s, hook_of(cf)?, |h| h.progress))
        },
        "setPlayRemovingBloodSound" => |_, _, cf, n| {
            // NOT PORTED: the sound "ButcheringBleedCorpse"
            want_args(n, true, 1)?;
            bool_arg(cf, 1)?;
            Ok(0)
        },
        "setLuaHook" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let table = table_arg(cf, 1)?;
            with_hook(s, hook_of(cf)?, |h| h.lua_hook = table);
            Ok(0)
        },
        "reattachAnimal" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let animal = super::animal::arg(cf, 1)?;
            reattach_animal(s, t, &receiver(cf)?, animal)?;
            Ok(0)
        },
        "removeHook" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let at = map_object(&u)?.at;
            if let Some(animal) = with_hook(s, at, |h| h.animal.take()) {
                super::corpse::make(s, t, animal, false, true)?;
            }
            s.state.live_animals.hooks.borrow_mut().remove(&at);
            let q = square_object(&s.state, at.0, at.1, at.2);
            super::super::floor_items::transmit_remove_from(s, t, &q, &u)?;
            Ok(0)
        },
        "playPutDownCorpseSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let Some(animal) = super::animal::arg_or_nil(cf, 1)? else {
                return Ok(0);
            };
            let name = on_animal(s, animal, |a| {
                let sound = a.animal.data.breed.get_sound(Some("put_down_corpse"));
                sound.and_then(|s| s.sound_name.clone())
            })?;
            let name = name.unwrap_or_else(|| "BodyHitGround".to_string());
            super::on_all(s, |live| live.effects.push(Effect::Sound { animal, name }))?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.iso.IsoButcherHook(sq)
fn new_hook(s: &Rc<JavaStatics>, at: Square) -> Result<Rc<MapObjectObject>, Fail> {
    let object = with_sprites(s, |t| {
        let sprite = t.sprites.get_sprite("crafted_04_120");
        let mut o = IsoObject::new(ObjectKind::IsoButcherHook, Some(sprite));
        save(&mut o).sprite_id = t.sprites.sprite(sprite).id;
        Ok(o)
    })?;
    let o = MapObjectObject::loose(at, HOOK);
    *o.loose.object.borrow_mut() = Some(Box::new(object));
    Ok(o)
}

/// The constructors
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (TROUGH, "new") => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let at = square_at(cf, 0)?.ok_or_else(npe)?;
            let sprite = string_arg_nn(cf, 1)?;
            let linked = square_at(cf, 2)?;
            ret(cf, Object::Userdata(new_trough(s, at, &sprite, linked)?))
        },
        (HOOK, "new") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let at = square_at(cf, 0)?.ok_or_else(npe)?;
            ret(cf, Object::Userdata(new_hook(s, at)?))
        },
        _ => return None,
    })
}

/// A square argument's place
pub fn square_at(cf: &FrameRef, i: i32) -> Result<Option<Square>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => super::super::exposed_player::xyz(&u).map(Some),
        o => Err(super::super::exposed_methods::type_error(
            "IsoGridSquare",
            &o,
        )),
    }
}

/// A square as Lua has it, null when it is not loaded
pub fn square_value(s: &Rc<JavaStatics>, at: Option<Square>) -> Object {
    super::super::exposed_doors::square_or_nil(s, at)
}

/// What a method of these two classes answers, and IsoObject's for the rest of a hook's.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        TROUGH => trough_method(name),
        HOOK => hook_method(name)
            .or_else(|| super::super::exposed_doors::instance_method("zombie.iso.IsoObject", name)),
        _ => None,
    }
}

/// The hutch part of an object
pub fn hutch_save(s: &JavaStatics, o: &MapObjectObject) -> Result<HutchSave, Fail> {
    o.with(s, |o, _| match o.save.as_ref().map(|v| &v.class) {
        Some(ClassSave::Hutch(h)) => Ok(HutchSave::clone(h)),
        _ => Err(not_ported("an IsoHutch without its fields")),
    })
}
