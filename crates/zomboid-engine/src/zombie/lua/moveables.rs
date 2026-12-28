//! What picking up, placing, rotating and scrapping furniture calls (media/lua/shared/Moveables): the constructors of
//! the map objects, the members of IsoObject and IsoThumpable they set, the Moveable and Radio items and the
//! TextDrawObject of the info window. The devices of the radios and televisions are radio_devices.rs's.
//!
//! NOT PORTED: IsoBrokenGlass.new (its square is set later), the feeding trough constructor, the transfer of entity
//! components. The generator's constructor is generator.rs's.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::building::{change, save, thumpable};
use super::crafting::item_ops::{set_mod_data as item_set_mod_data, write};
use super::exposed_doors::{can_switch_light, map_object, on, receiver, room_index, At};
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg,
    this, type_error, ud, want_args,
};
use super::exposed_player::{
    square_arg, square_object, square_xyz, with_tables, xyz, GridSquareObject, MapObjectObject,
};
use super::exposed_sprites::{sprite_ref, with_sprites};
use super::exposed_world::TileOverlaysObject;
use super::exposer::{class_named, Fail, Imp, JavaEnum, JavaStatics, Ret};
use super::item_place::{not_ported, read_item};
use super::vehicles::Cx;
use super::world_init_host::ChunkTables;
use crate::java;
use crate::java_nio::ByteBuffer;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::properties::iso_property_type as pt;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::textures::color_info::ColorInfo;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::inventory::types::moveable::{MoveableLight, MoveableSave};
use crate::zombie::iso::chunk_save::{
    AttachedSave, ClassSave, LightSwitchSave, ObjectSave, SaveLoadContext,
};
use crate::zombie::iso::chunk_save_writer::native_object_record;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_meta_grid::IsoMetaGrid;
use crate::zombie::iso::iso_object::{
    IsoCurtain, IsoDoor, IsoObject, IsoTree, IsoWindow, ObjectKind,
};
use crate::zombie::iso::sprite::iso_sprite::get_sprite_offset;
use crate::zombie::iso::sprite::iso_sprite_manager::SpriteRef;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::ui::text_draw_object::{TextDrawHorizontal, TextDrawObject};

const SQUARE: &str = "zombie.iso.IsoGridSquare";
const ISO_OBJECT: &str = "zombie.iso.IsoObject";
const TEXT: &str = "zombie.ui.TextDrawObject";
const FACTORY: &str = "zombie.entity.GameEntityFactory";

thread_local! {
    /// IsoMannequin.setCustomSettingsToItem, by item id: the saved fields and containers of the mannequin it came from.
    /// shortcut: not read back from the item's bytes, which needs a chunk load's context (lost with the session).
    static MANNEQUINS: RefCell<HashMap<i32, ObjectSave>> = RefCell::new(HashMap::new());
}

// ---- constructors ----

fn err(e: String) -> Fail {
    not_ported(&e)
}

/// A sprite argument: an IsoSprite value or a tile name.
fn sprite_arg(s: &JavaStatics, o: &Object) -> Result<Option<SpriteRef>, Fail> {
    Ok(match o {
        Object::Nil => None,
        Object::String(name) => {
            let name = String::from_utf16_lossy(name);
            Some(with_sprites(s, |t| Ok(t.sprites.get_sprite(&name)))?)
        }
        o => Some(sprite_ref(o)?),
    })
}

/// The object's containers as a save holds them, where `add_object` and the writer look.
fn containers_to_save(o: &mut IsoObject) {
    let made = std::mem::take(&mut o.containers);
    save(o)
        .containers
        .extend(made.into_iter().map(|c| ItemContainer {
            r#type: c.type_name,
            capacity: c.capacity,
            container_position: c.container_position,
            ..ItemContainer::default()
        }));
}

fn property(
    s: &JavaStatics,
    sprite: Option<SpriteRef>,
    name: &str,
) -> Result<Option<String>, Fail> {
    with_sprites(s, |t| {
        Ok(sprite
            .and_then(|r| t.sprites.sprite(r).properties.get(&t.alias, name))
            .map(str::to_string))
    })
}

fn has_flag(s: &JavaStatics, sprite: Option<SpriteRef>, flag: F) -> Result<bool, Fail> {
    with_sprites(s, |t| {
        Ok(sprite.is_some_and(|r| t.sprites.sprite(r).properties.has(flag)))
    })
}

fn offset(s: &JavaStatics, sprite: SpriteRef, by: i32) -> Result<Option<SpriteRef>, Fail> {
    with_sprites(s, |t| {
        get_sprite_offset(&t.sprites, sprite, by).map_err(err)
    })
}

fn int_property(s: &JavaStatics, sprite: SpriteRef, name: &str) -> Result<Option<i32>, Fail> {
    property(s, Some(sprite), name)?
        .map(|v| java::parse_int(&v).ok_or_else(|| err(format!("For input string: \"{v}\""))))
        .transpose()
}

fn rand(s: &JavaStatics, max: i32) -> Result<i32, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let v = client.rand_standard.borrow_mut().next(max);
    Ok(v)
}

fn locked_houses(s: &Rc<JavaStatics>, t: &mut KahluaThread) -> Result<i32, Fail> {
    let options = super::exposed_methods::sandbox_options_instance(s, t)?;
    let v = options.0.borrow().get_int("LockedHouses").unwrap_or(4);
    Ok(v)
}

/// zombie.iso.objects.IsoDoor(IsoCell, IsoGridSquare, String, boolean)
fn new_door(s: &JavaStatics, gid: &str, north: bool) -> Result<IsoObject, Fail> {
    let (existing, first) = with_sprites(s, |t| {
        let first = t.sprites.get_sprite(gid);
        Ok((t.sprites.named_map.get(gid).copied(), first))
    })?;
    let open = existing.is_some() && has_flag(s, existing, F::open)?;
    let (mut closed_sprite, mut open_sprite) = if open {
        (offset(s, first, -2)?, Some(first))
    } else {
        (Some(first), offset(s, first, 2)?)
    };
    let valid = if open { open_sprite } else { closed_sprite };
    let valid = valid.ok_or_else(npe)?;
    if let Some(index) = int_property(s, valid, pt::GARAGE_DOOR)? {
        if index <= 3 {
            open_sprite = offset(s, first, 8)?;
        } else {
            closed_sprite = offset(s, first, -8)?;
        }
    }
    let sprite = if open { open_sprite } else { closed_sprite };
    // DoorType.WeakWooden
    let mut health = 500;
    let name = with_sprites(s, |t| {
        Ok(sprite.and_then(|r| t.sprites.sprite(r).name.clone()))
    })?;
    if name.is_some_and(|n| n.contains("fences")) {
        health = 100;
    }
    let mut o = IsoObject::new(
        ObjectKind::IsoDoor(IsoDoor {
            open,
            north,
            closed_sprite,
            open_sprite,
            ..IsoDoor::default()
        }),
        sprite,
    );
    o.outline_on_mouseover = true;
    save(&mut o).class = ClassSave::Door {
        health,
        max_health: health,
        key_id: -1,
        has_curtain: false,
        curtain_open: false,
        curtain_inside: false,
    };
    Ok(o)
}

/// zombie.iso.objects.IsoWindow(IsoCell, IsoGridSquare, IsoSprite, boolean)
fn new_window(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    gid: SpriteRef,
    north: bool,
) -> Result<IsoObject, Fail> {
    with_sprites(s, |t| {
        let p = &mut t.sprites.sprite_mut(gid).properties;
        p.unset(F::cutN);
        p.unset(F::cutW);
        Ok(())
    })?;
    let open_offset = int_property(s, gid, pt::OPEN_TILE_OFFSET)?.unwrap_or(0);
    let perma_locked = property(s, Some(gid), pt::WINDOW_LOCKED)?.is_some();
    let smashed_offset = int_property(s, gid, pt::SMASHED_TILE_OFFSET)?.unwrap_or(0);
    with_sprites(s, |t| {
        let p = &mut t.sprites.sprite_mut(gid).properties;
        if north {
            p.set(F::cutN);
            p.set(F::windowN);
        } else {
            p.set(F::cutW);
            p.set(F::windowW);
        }
        Ok(())
    })?;
    let open_sprite = offset(s, gid, open_offset)?;
    let smashed_sprite = offset(s, gid, smashed_offset)?;
    let glass_removed_sprite = match int_property(s, gid, pt::GLASS_REMOVED_OFFSET)? {
        Some(by) => offset(s, gid, by)?,
        None => smashed_sprite,
    };
    with_sprites(s, |t| {
        for other in [smashed_sprite, open_sprite, glass_removed_sprite]
            .into_iter()
            .flatten()
        {
            if other != gid {
                let closed = t.sprites.sprite(gid).clone();
                let o = t.sprites.sprite_mut(other);
                o.properties.add_properties(&closed.properties);
                o.tile_type = closed.tile_type;
            }
        }
        Ok(())
    })?;
    // LockedHouseFrequency
    let chance = match locked_houses(s, t)? {
        0 => 0,
        1 => 5,
        2 => 10,
        3 => 50,
        4 => 60,
        _ => 70,
    };
    let locked = chance > 0 && rand(s, 100)? < chance;
    Ok(IsoObject::new(
        ObjectKind::IsoWindow(IsoWindow {
            north,
            locked,
            perma_locked,
            closed_sprite: Some(gid),
            open_sprite,
            smashed_sprite,
            glass_removed_sprite,
            ..IsoWindow::default()
        }),
        Some(gid),
    ))
}

/// zombie.iso.objects.IsoLightSwitch(IsoCell, IsoGridSquare, IsoSprite, long)
fn new_light_switch(
    s: &Rc<JavaStatics>,
    sprite: Option<SpriteRef>,
    at: At,
    room_id: i64,
) -> Result<IsoObject, Fail> {
    let mut o = IsoObject::new(ObjectKind::IsoLightSwitch, sprite);
    let mut l = LightSwitchSave {
        room_id,
        ..LightSwitchSave::default()
    };
    if property(s, sprite, "lightR")?.is_some() {
        l.can_be_modified = property(s, sprite, "IsMoveAble")?.is_some();
        l.primary = light_color(s, sprite)?;
    } else {
        l.light_room = true;
    }
    l.street_light = property(s, sprite, "streetlight")?.is_some();
    let room = with_tables(s, |g, _| {
        Ok(g.get_grid_square(at.0, at.1, at.2).and_then(room_index))
    })?;
    // `room.def.lightsActive` is the world scene's: off here
    l.activated = !(room.is_some() && l.light_room);
    save(&mut o).class = ClassSave::LightSwitch(l);
    Ok(o)
}

fn light_color(s: &JavaStatics, sprite: Option<SpriteRef>) -> Result<[f32; 3], Fail> {
    let mut out = [0.0; 3];
    for (v, name) in out.iter_mut().zip(["lightR", "lightG", "lightB"]) {
        let text = property(s, sprite, name)?.ok_or_else(npe)?;
        *v = java::parse_float(&text).ok_or_else(npe)? / 255.0;
    }
    Ok(out)
}

/// `new IsoObject(..)` and the constructors of zombie.iso.objects, as media/lua calls them.
fn construct(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
    class: &'static str,
) -> Ret {
    // (square, tile[, name]) or (cell, square, sprite, ..)
    let by_square =
        matches!(&cf.get(0), Object::Userdata(u) if u.as_any().is::<GridSquareObject>());
    let first = i32::from(!by_square);
    if class == "IsoBrokenGlass" || n < first + 2 {
        return Err(not_ported(&format!("{class}.new with these arguments")));
    }
    let square = square_arg(cf, first)?;
    let at = xyz(&square)?;
    let arg = cf.get(first + 1);
    if by_square && class != "IsoTree" && (class != "IsoObject" || n != 3) {
        return Err(not_ported("IsoObject(IsoGridSquare, String)"));
    }
    let tile = match &arg {
        Object::String(v) => Some(String::from_utf16_lossy(v)),
        _ => None,
    };
    let north = if n > first + 2 && matches!(cf.get(3), Object::Boolean(_)) {
        bool_arg(cf, 3)?
    } else {
        false
    };
    let sprite = sprite_arg(s, &arg)?;
    let heater = |s: &JavaStatics, kind: ObjectKind, name: &str| -> Result<IsoObject, Fail> {
        let mut o = IsoObject::new(kind, sprite);
        with_sprites(s, |t| {
            o.create_heater_container(&t.sprites, &t.alias, at, name)
                .map_err(err)
        })?;
        containers_to_save(&mut o);
        Ok(o)
    };
    let simple = |kind| IsoObject::new(kind, sprite);
    let mut o = match class {
        "IsoObject" => {
            let mut o = simple(ObjectKind::IsoObject);
            o.tile.clone_from(&tile);
            if by_square {
                let name = string_arg(cf, 2)?;
                save(&mut o).sprite_name.clone_from(&tile);
                save(&mut o).name.clone_from(&name);
                o.name = name;
            }
            o
        }
        "IsoStove" => simple(ObjectKind::IsoStove),
        "IsoClothingDryer" => simple(ObjectKind::IsoClothingDryer),
        "IsoClothingWasher" => simple(ObjectKind::IsoClothingWasher),
        "IsoCombinationWasherDryer" => simple(ObjectKind::IsoCombinationWasherDryer),
        "IsoJukebox" => simple(ObjectKind::IsoJukebox),
        "IsoMannequin" => simple(ObjectKind::IsoMannequin),
        "IsoFireplace" => heater(s, ObjectKind::IsoFireplace, "fireplace")?,
        "IsoBarbecue" => {
            let kind = ObjectKind::IsoBarbecue {
                has_propane_tank: false,
                fuel_amount_minutes: 0,
            };
            let mut o = heater(s, kind, "barbecue")?;
            let tank = |r: Option<SpriteRef>| -> Result<bool, Fail> {
                Ok(property(s, r, pt::PROPANE_TANK)?.is_some())
            };
            let (mut normal, mut no_tank, mut fuel) = (None, None, None);
            if let Some(r) = sprite.filter(|_| tank(sprite).unwrap_or(false)) {
                let with = offset(s, r, 8)?;
                if tank(with)? {
                    fuel = Some(rand(s, 1201)?);
                    (normal, no_tank) = (sprite, with);
                } else {
                    let without = offset(s, r, -8)?;
                    if tank(without)? {
                        (normal, no_tank) = (without, sprite);
                    }
                }
            }
            if let Some(f) = fuel {
                o.kind = ObjectKind::IsoBarbecue {
                    has_propane_tank: true,
                    fuel_amount_minutes: f,
                };
            }
            save(&mut o).class = ClassSave::Barbecue {
                lit: false,
                last_update_time: 0.0,
                minutes_since_extinguished: 0,
                normal,
                no_tank,
            };
            o
        }
        "IsoCompost" => {
            let mut o = simple(ObjectKind::IsoCompost);
            let capacity = property(s, sprite, pt::CONTAINER_CAPACITY)?;
            save(&mut o).containers.push(ItemContainer {
                r#type: "composter".into(),
                capacity: capacity.and_then(|v| java::parse_int(&v)).unwrap_or(30),
                explored: true,
                ..ItemContainer::default()
            });
            o
        }
        "IsoRadio" | "IsoTelevision" => {
            let radio = class == "IsoRadio";
            let mut o = simple(if radio {
                ObjectKind::IsoRadio
            } else {
                ObjectKind::IsoTelevision
            });
            let custom = property(s, sprite, "CustomItem")?;
            let d = super::radio_devices::init_device(&mut Cx { s, t }, custom, radio)?;
            save(&mut o).class = ClassSave::WaveSignal(Some(d));
            o
        }
        "IsoWindowFrame" => simple(ObjectKind::IsoWindowFrame { north }),
        // zombie.iso.objects.IsoTree(IsoGridSquare, IsoSprite): initTree
        "IsoTree" => {
            let tree = with_sprites(s, |t| {
                let r = sprite.ok_or_else(npe)?;
                IsoTree::init_tree(t.sprites.sprite(r).properties.get(&t.alias, "tree"))
                    .map_err(err)
            })?;
            simple(ObjectKind::IsoTree(tree))
        }
        "IsoWindow" => new_window(s, t, sprite.ok_or_else(npe)?, north)?,
        "IsoDoor" => {
            let gid = tile.clone();
            let gid = gid.ok_or_else(|| not_ported("IsoDoor.new with an IsoSprite"))?;
            new_door(s, &gid, north)?
        }
        "IsoCurtain" => {
            if tile.is_none() {
                return Err(not_ported("IsoCurtain.new with an IsoSprite"));
            }
            let gid = sprite.ok_or_else(npe)?;
            let closed_sprite = offset(s, gid, -4)?;
            let mut o = IsoObject::new(
                ObjectKind::IsoCurtain(IsoCurtain {
                    north,
                    open: true,
                    closed_sprite,
                    open_sprite: Some(gid),
                }),
                Some(gid),
            );
            o.outline_on_mouseover = true;
            o
        }
        "IsoLightSwitch" => {
            let room_id = match cf.get(3) {
                Object::Number(v) => v as i64,
                _ => -1,
            };
            new_light_switch(s, sprite, at, room_id)?
        }
        _ => return Err(not_ported(&format!("{class}.new"))),
    };
    if let Some(r) = o.sprite {
        save(&mut o).sprite_id = with_sprites(s, |t| Ok(t.sprites.sprite(r).id))?;
    }
    let full = if class == "IsoObject" {
        ISO_OBJECT.to_string()
    } else {
        format!("zombie.iso.objects.{class}")
    };
    let v = MapObjectObject::loose(at, &full);
    *v.loose.object.borrow_mut() = Some(Box::new(o));
    ret(cf, Object::Userdata(v))
}

// ---- statics and globals ----

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    macro_rules! new {
        ($($class:literal)*) => {
            match class.strip_prefix("zombie.iso.objects.").unwrap_or(class) {
                $($class => Some(|s, t, cf, n| construct(s, t, cf, n, $class)),)*
                ISO_OBJECT => Some(|s, t, cf, n| construct(s, t, cf, n, "IsoObject")),
                _ => None,
            }
        };
    }
    if name == "new" {
        if class == TEXT {
            return Some(|_, _, cf, n| {
                want_args(n, false, 0)?;
                // TextDrawObject()
                let t = TextDrawObject::new(255, 255, 255, true, true, true, true, true, false);
                ret(cf, ud(Rc::new(TextObject(RefCell::new(t)))))
            });
        }
        return new!("IsoLightSwitch" "IsoStove" "IsoFireplace" "IsoBarbecue" "IsoClothingDryer"
            "IsoClothingWasher" "IsoCombinationWasherDryer" "IsoCompost" "IsoJukebox" "IsoRadio"
            "IsoTelevision" "IsoMannequin" "IsoDoor" "IsoWindow" "IsoWindowFrame" "IsoCurtain"
            "IsoBrokenGlass" "IsoTree");
    }
    Some(match (class, name) {
        // IsoGenerator.updateGenerator: the session has no generators
        ("zombie.iso.objects.IsoGenerator", "updateGenerator") => |_, _, _, n| {
            want_args(n, false, 1)?;
            Ok(0)
        },
        // GameEntityFactory.CreateIsoEntityFromCellLoading
        (FACTORY, "CreateIsoEntityFromCellLoading") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            super::crafting::create_iso_entity_from_cell_loading(s, map_object(&receiver(cf)?)?)?;
            Ok(0)
        },
        (FACTORY, "TransferComponents") => |s, _, cf, n| {
            want_args(n, false, 2)?;
            super::crafting::transfer_components(s, &cf.get(0), &cf.get(1))?;
            Ok(0)
        },
        ("zombie.iso.objects.IsoThumpable", "GetBreakFurnitureSound") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let sprite = match cf.get(0) {
                Object::String(name) => {
                    let name = String::from_utf16_lossy(&name);
                    with_sprites(s, |t| Ok(t.sprites.named_map.get(&name).copied()))?
                }
                o => sprite_arg(s, &o)?,
            };
            let sound = super::building::furniture_sound(s, sprite)?;
            ret(cf, Object::str(&sound))
        },
        _ => return None,
    })
}

/// zombie.Lua.LuaManager.GlobalObject.sendPlaySound: a server's; in single player nothing
pub(super) fn global_method(name: &str) -> Option<Imp> {
    (name == "sendPlaySound").then_some(|_, _, _, _| Ok(0))
}

// ---- map objects, squares, the player ----

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        SQUARE => square_method(name),
        TEXT => text_method(name),
        "zombie.characters.IsoPlayer" if name == "transmitHaloNote" => Some(|s, _, cf, n| {
            // (String), (String, float), (String, int, int, int, float)
            let str = string_arg(cf, 1)?;
            let (rgb, time) = match n {
                2 => ([0, 255, 0], None),
                3 => ([0, 255, 0], Some(float_arg(cf, 2)?)),
                6 => (
                    [int_arg(cf, 2)?, int_arg(cf, 3)?, int_arg(cf, 4)?],
                    Some(float_arg(cf, 5)?),
                ),
                _ => return Err(not_ported("transmitHaloNote with these arguments")),
            };
            super::overhead_text::set_halo_note(s, str.as_deref(), rgb, time);
            Ok(0)
        }),
        "zombie.iso.TileOverlays" if name == "fixTableTopOverlays" => Some(fix_table_top_overlays),
        _ if class == ISO_OBJECT || class.starts_with("zombie.iso.objects.Iso") => {
            object_method(class, name)
        }
        _ => None,
    }
}

/// An index of the square's `objects` as its Lua value
fn value_at(s: &Rc<JavaStatics>, at: At, i: Option<usize>) -> Result<Object, Fail> {
    super::exposed_doors::object_at(s, at, i)
}

fn direction_arg(cf: &FrameRef, i: i32) -> Result<&'static str, Fail> {
    match cf.get(i) {
        Object::Userdata(u) => {
            let e = u.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
            Ok(e.name)
        }
        o => Err(type_error("enum", &o)),
    }
}

fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getTileInDirection" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (x, y, z) = square_xyz(cf)?;
            let (dx, dy) = match direction_arg(cf, 1)? {
                "N" => (0, -1),
                "NE" => (1, -1),
                "NW" => (-1, -1),
                "E" => (1, 0),
                "W" => (-1, 0),
                "SE" => (1, 1),
                "SW" => (-1, 1),
                "S" => (0, 1),
                _ => return ret(cf, Object::Nil),
            };
            let (x, y) = (x + dx, y + dy);
            let there = with_tables(s, |g, _| Ok(g.get_grid_square(x, y, z).is_some()))?;
            let v = there.then(|| Object::Userdata(square_object(&s.state, x, y, z)));
            ret(cf, v.unwrap_or(Object::Nil))
        },
        "getCountertopObject" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            let i = with_tables(s, |g, t| {
                let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
                Ok(q.objects
                    .iter()
                    .rposition(|o| o.has_property_str(&t.sprites, &t.alias, "Countertop")))
            })?;
            let v = value_at(s, at, i)?;
            ret(cf, v)
        },
        "getRoomID" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, z) = square_xyz(cf)?;
            let id = with_tables(s, |g, _| {
                Ok(g.get_grid_square(x, y, z).ok_or_else(npe)?.room_id)
            })?;
            ret(cf, Object::Number(id as f64))
        },
        // getDoor(GridSquareEdgeFacingDirection): the first special door of that edge
        "getDoor" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let at = square_xyz(cf)?;
            let flag = match direction_arg(cf, 1)? {
                "NORTH_SOUTH" => F::doorN,
                "EAST_WEST" => F::doorW,
                _ => return Err(not_ported("IsoGridSquare.getDoor(GridSquareEdge)")),
            };
            let i = with_tables(s, |g, t| {
                let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
                Ok(q.objects.iter().position(|o| {
                    o.special
                        && o.has_property(&t.sprites, flag)
                        && match &o.kind {
                            ObjectKind::IsoDoor(_) => true,
                            ObjectKind::IsoThumpable(v) => v.is_door,
                            _ => false,
                        }
                }))
            })?;
            let v = value_at(s, at, i)?;
            ret(cf, v)
        },
        "addFloor" => add_floor,
        // a server's; in single player nothing
        "transmitRemoveItemFromSquareOnClients" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            square_arg(cf, 0)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.iso.IsoGridSquare.addFloor. NOT PORTED: the regions, DesignationZoneAnimal.addNewRoof, squares made below
/// where there are none. `clearWater` only drops render geometry the port does not keep.
fn add_floor(s: &Rc<JavaStatics>, t: &mut KahluaThread, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 1)?;
    let u = square_arg(cf, 0)?;
    let q = u.as_any().downcast_ref::<GridSquareObject>();
    let q = q.ok_or_else(npe)?;
    let at = xyz(&u)?;
    let name = string_arg(cf, 1)?.ok_or_else(npe)?;
    let sprite = with_sprites(s, |t| Ok(t.sprites.get_sprite(&name)))?;
    // the objects the new floor replaces, and whether a rug stays
    let (gone, rug) = with_tables(s, |g, t| {
        let sq = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        let (mut gone, mut rug) = (Vec::new(), false);
        for (i, o) in sq.objects.iter().enumerate() {
            let Some(p) = o.sprite.map(|r| t.sprites.sprite(r)) else {
                continue;
            };
            let has = |f| p.properties.has(f);
            let name = p.name.as_deref().unwrap_or("");
            let tree = o.get_type(&t.sprites)
                == crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType::tree;
            if has(F::solidfloor)
                || has(F::noStart)
                || has(F::vegitation) && !tree
                || has(F::taintedWater)
                || name.starts_with("blends_grassoverlays")
            {
                if name.starts_with("floors_rugs") {
                    rug = true;
                } else {
                    gone.push(i);
                }
            }
        }
        Ok((gone, rug))
    })?;
    let list = q.objects(s)?;
    for i in gone.into_iter().rev() {
        let o = list.0.borrow().get(i).cloned();
        if let Some(Object::Userdata(o)) = o {
            super::floor_items::remove_tile_object(s, t, q, &o)?;
        }
    }
    let mut floor = IsoObject::new(ObjectKind::IsoObject, Some(sprite));
    floor.tile = Some(name);
    let id = with_sprites(s, |t| {
        t.sprites.sprite_mut(sprite).properties.set(F::solidfloor);
        Ok(t.sprites.sprite(sprite).id)
    })?;
    save(&mut floor).sprite_id = id;
    let v = MapObjectObject::loose(at, ISO_OBJECT);
    *v.loose.object.borrow_mut() = Some(Box::new(floor));
    let v: Rc<dyn Userdata> = v;
    let index = if rug { 0 } else { list.0.borrow().len() as i32 };
    super::building::add_object(s, q, &v, index, false)?;
    roof_under(s, at)?;
    ret(cf, Object::Userdata(v))
}

/// The end of addFloor: zombie.iso.IsoCell.checkHaveRoof of the column, then `RecalcAllWithNeighbours` of the square
/// and of the ones below it down to level 1.
fn roof_under(s: &Rc<JavaStatics>, (x, y, z): (i32, i32, i32)) -> Result<(), Fail> {
    use crate::zombie::characters::iso_zombie_thump::{recalc_all_with_neighbours, SquaresMut};
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    with_sprites(s, |t| {
        let g = &mut *grid.borrow_mut();
        let mut have_roof = false;
        for level in (0..=31).rev() {
            let Some(sq) = g.get_grid_square_mut(x, y, level) else {
                continue;
            };
            if have_roof != sq.have_roof {
                sq.have_roof = have_roof;
                recalc_all_with_neighbours(g, (x, y, level), &t.sprites, &t.alias);
            }
            have_roof |= g
                .square((x, y, level))
                .is_some_and(|sq| sq.has_rain_blocking_tile());
        }
        recalc_all_with_neighbours(g, (x, y, z), &t.sprites, &t.alias);
        for level in (1..z).rev() {
            recalc_all_with_neighbours(g, (x, y, level), &t.sprites, &t.alias);
        }
        Ok(())
    })
}

/// zombie.iso.objects.IsoWindow.setGlassRemoved: only a smashed window changes.
fn set_glass_removed(o: &mut IsoObject, removed: bool) {
    let ObjectKind::IsoWindow(w) = &mut o.kind else {
        return;
    };
    if w.smashed {
        w.glass_removed = removed;
        o.sprite = if removed {
            w.glass_removed_sprite
        } else {
            w.smashed_sprite
        };
    }
}

/// zombie.iso.TileOverlays.fixTableTopOverlays: a surface under another surface or a table-top object loses its
/// table-top overlays.
fn fix_table_top_overlays(s: &Rc<JavaStatics>, _: &mut KahluaThread, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 1)?;
    let u = this::<TileOverlaysObject>(cf)?;
    let overlays = u.as_any().downcast_ref::<TileOverlaysObject>();
    let overlays = overlays.ok_or_else(npe)?.0.borrow();
    if matches!(cf.get(1), Object::Nil) {
        return Ok(0);
    }
    let at = xyz(&square_arg(cf, 1)?)?;
    let changes = with_tables(s, |g, t| {
        let sq = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut has_table = false;
        for (i, o) in sq.objects.iter().enumerate().rev() {
            let surface = o.is_table_surface(&t.sprites, &t.alias);
            if has_table && surface {
                let name = o.sprite.and_then(|r| t.sprites.sprite(r).name.as_ref());
                if let Some(overlay) = name.and_then(|n| overlays.overlay_map.get(n)) {
                    let gone: Vec<_> = (overlay.entries.iter())
                        .filter(|e| e.usage.table_top)
                        .flat_map(|e| &e.tiles)
                        .collect();
                    let kept = o.attached_anim_sprite.iter().flatten().enumerate();
                    let drop: Vec<_> = kept
                        .filter(|(_, r)| {
                            let name = t.sprites.sprite(**r).name.as_ref();
                            name.is_some_and(|n| gone.contains(&n))
                        })
                        .map(|(i, _)| i)
                        .collect();
                    if !drop.is_empty() {
                        out.push((i, drop));
                    }
                }
            }
            let top = o
                .sprite
                .is_some_and(|r| t.sprites.sprite(r).properties.is_table_top(&t.alias));
            has_table |= surface || top;
        }
        Ok(out)
    })?;
    for (index, drop) in changes {
        let Object::Userdata(o) = value_at(s, at, Some(index))? else {
            continue;
        };
        change(s, map_object(&o)?, |o| {
            for i in drop.into_iter().rev() {
                remove_attached(o, i);
            }
            Ok(())
        })?;
    }
    Ok(0)
}

/// zombie.iso.IsoObject.RemoveAttachedAnim
pub(super) fn remove_attached(o: &mut IsoObject, i: usize) {
    let Some(all) = o.attached_anim_sprite.as_mut().filter(|a| i < a.len()) else {
        return;
    };
    all.remove(i);
    if let Some(save) = o.save.as_mut().filter(|v| i < v.attached.len()) {
        save.attached.remove(i);
    }
}

/// zombie.iso.IsoObject.getBlockedEdgeDirection: the flags of the north edge, then of the west one.
const NORTH_FLAGS: [F; 15] = [
    F::collideN,
    F::windowN,
    F::doorN,
    F::transparentN,
    F::cutN,
    F::tableN,
    F::climbSheetN,
    F::climbSheetTopN,
    F::HoppableN,
    F::attachedN,
    F::WindowN,
    F::TallHoppableN,
    F::DoorWallN,
    F::WallN,
    F::FloorAttachmentN,
];
const WEST_FLAGS: [F; 15] = [
    F::collideW,
    F::windowW,
    F::doorW,
    F::transparentW,
    F::cutW,
    F::tableW,
    F::climbSheetW,
    F::climbSheetTopW,
    F::HoppableW,
    F::attachedW,
    F::WindowW,
    F::TallHoppableW,
    F::DoorWallW,
    F::WallW,
    F::FloorAttachmentW,
];

fn light(o: &IsoObject) -> Option<&LightSwitchSave> {
    match o.save.as_ref().map(|v| &v.class) {
        Some(ClassSave::LightSwitch(l)) => Some(l),
        _ => None,
    }
}

fn light_mut(o: &mut IsoObject) -> &mut LightSwitchSave {
    let class = &mut save(o).class;
    if !matches!(class, ClassSave::LightSwitch(_)) {
        *class = ClassSave::LightSwitch(LightSwitchSave::default());
    }
    match class {
        ClassSave::LightSwitch(l) => l,
        _ => unreachable!("set above"),
    }
}

fn moveable(i: &InventoryItem) -> Option<&MoveableSave> {
    match &i.kind {
        ItemKind::Moveable(m) | ItemKind::Radio(m, _) => Some(m),
        _ => None,
    }
}

fn moveable_mut(i: &mut InventoryItem) -> Option<&mut MoveableSave> {
    match &mut i.kind {
        ItemKind::Moveable(m) | ItemKind::Radio(m, _) => Some(m),
        _ => None,
    }
}

fn item_arg(cf: &FrameRef, i: i32) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    Ok(match cf.get(i) {
        Object::Nil => None,
        Object::Userdata(u) => Some(u),
        o => return Err(type_error("zombie.inventory.InventoryItem", &o)),
    })
}

/// zombie.iso.objects.IsoLightSwitch.addLightSourceFromSprite, with setActive(true, true)
fn add_light_from_sprite(s: &Rc<JavaStatics>, o: &MapObjectObject) -> Result<(), Fail> {
    let sprite = on(s, o, |_, o, _, _| Ok(o.sprite))?;
    if property(s, sprite, "lightR")?.is_none() {
        return Ok(());
    }
    let color = light_color(s, sprite)?;
    change(s, o, |o| {
        let l = light_mut(o);
        l.primary = color;
        l.activated = false;
        Ok(())
    })?;
    let (bulb, modified) = on(s, o, |_, o, _, _| {
        let l = light(o).ok_or_else(npe)?;
        Ok((l.bulb_item.is_some(), l.can_be_modified))
    })?;
    let room = with_tables(s, |g, _| {
        Ok(g.get_grid_square(o.at.0, o.at.1, o.at.2)
            .and_then(room_index))
    })?;
    if bulb && (room.is_some() || modified) && can_switch_light(s, o)? {
        change(s, o, |o| {
            light_mut(o).activated = true;
            Ok(())
        })?;
    }
    Ok(())
}

/// The methods of IsoObject, and of its subclasses, that furniture moving calls.
fn object_method(class: &str, name: &str) -> Option<Imp> {
    let class = class.rsplit('.').next().unwrap_or(class);
    /// A question to the object: `|object, sprites, alias|`.
    macro_rules! ask {
        ($ret:ident, |$o:ident, $t:ident| $body:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let u = receiver(cf)?;
                let v = on(s, map_object(&u)?, |_, $o, _, $t| Ok($body))?;
                $ret(cf, v)
            }
        };
    }
    /// A change of the object with one argument.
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
    /// A question to an IsoThumpable.
    macro_rules! thump {
        ($ret:ident, |$v:ident| $body:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let u = receiver(cf)?;
                let v = on(s, map_object(&u)?, |_, o, _, _| match &o.kind {
                    ObjectKind::IsoThumpable($v) => Ok($body),
                    _ => Err(npe()),
                })?;
                $ret(cf, v)
            }
        };
    }
    Some(match (class, name) {
        (_, "setMovedThumpable") => set!(bool_arg, |o, v| save(o).moved_thumpable = v),
        (_, "isMovedThumpable") => {
            ask!(ret_bool, |o, _t| o
                .save
                .as_ref()
                .is_some_and(|v| v.moved_thumpable))
        }
        (_, "isSatChair") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = s.state.sat_chairs.has(&receiver(cf)?);
            ret_bool(cf, v)
        },
        // the overrides: IsoFireplace's fire sprite and IsoStove's overlay are not kept; IsoThumpable moves its light
        (_, "afterRotated") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let sprite = o.sprite_name(s)?;
            let offsets = match sprite.as_deref() {
                Some("carpentry_02_62") => Some((5, 0)),
                Some("carpentry_02_61") => Some((-5, 0)),
                Some("carpentry_02_59") => Some((0, 5)),
                Some("carpentry_02_60") => Some((0, -5)),
                _ => None,
            };
            if let Some((x, y)) = offsets {
                change(s, o, |o| {
                    if let ObjectKind::IsoThumpable(t) = &mut o.kind {
                        t.light_source_x_offset = x;
                        t.light_source_y_offset = y;
                    }
                    Ok(())
                })?;
            }
            Ok(0)
        },
        (_, "RemoveAttachedAnims" | "clearAttachedAnimSprite") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            change(s, map_object(&u)?, |o| {
                if let Some(a) = o.attached_anim_sprite.as_mut() {
                    a.clear();
                }
                if let Some(v) = o.save.as_mut() {
                    v.attached.clear();
                }
                Ok(())
            })?;
            Ok(0)
        },
        (_, "RemoveAttachedAnim") => set!(int_arg, |o, v| {
            if let Ok(i) = usize::try_from(v) {
                remove_attached(o, i);
            }
        }),
        // (sprite, offsetX, offsetY, looping, finishHoldFrameIndex, deleteWhenFinished, zBias[, tintMod])
        (_, "AttachExistingAnim") => |s, _, cf, n| {
            if n != 8 && n != 9 {
                return Err(not_ported("AttachExistingAnim with these arguments"));
            }
            let sprite = sprite_arg(s, &cf.get(1))?.ok_or_else(npe)?;
            let (x, y) = (int_arg(cf, 2)?, int_arg(cf, 3)?);
            let u = receiver(cf)?;
            change(s, map_object(&u)?, |o| {
                let before = o.attached_anim_sprite.as_ref().map_or(0, Vec::len);
                o.attach(sprite);
                let saved = &mut save(o).attached;
                // one entry for each sprite, or the writer refuses the object
                let plain = AttachedSave {
                    flip: false,
                    copy_target_alpha: true,
                    multiply_object_alpha: false,
                    data: None,
                    alpha: None,
                };
                saved.resize(before, plain.clone());
                saved.push(AttachedSave {
                    data: (x != 0 || y != 0).then_some([-x as f32, -y as f32, 0.0, 1.0, 1.0, 1.0]),
                    ..plain
                });
                Ok(())
            })?;
            Ok(0)
        },
        ("IsoMannequin", "setDir") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = direction_arg(cf, 1)?;
            let dir = IsoDirections::from_string(name).ok_or_else(npe)?;
            let u = receiver(cf)?;
            change(s, map_object(&u)?, |o| {
                let class = &mut save(o).class;
                if !matches!(class, ClassSave::Mannequin(_)) {
                    *class = ClassSave::Mannequin(Box::default());
                }
                if let ClassSave::Mannequin(m) = class {
                    m.dir = dir.ordinal() as i32;
                }
                Ok(())
            })?;
            Ok(0)
        },
        // the square of a loose object is the one it was made for
        (_, "setSquare") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            if xyz(&square_arg(cf, 1)?)? != map_object(&u)?.at {
                return Err(not_ported("IsoObject.setSquare of another square"));
            }
            Ok(0)
        },
        (_, "createContainersFromSpriteProperties") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let at = o.at;
            let sprite = on(s, o, |_, o, _, _| Ok(o.clone()))?;
            let mut made = sprite;
            with_sprites(s, |t| {
                made.create_containers_from_sprite_properties(&t.sprites, &t.alias, at)
                    .map_err(err)
            })?;
            containers_to_save(&mut made);
            change(s, o, |o| {
                *o = made;
                Ok(())
            })?;
            *o.containers.borrow_mut() = None;
            Ok(0)
        },
        // the world scene saves the chunks its requests change
        (_, "flagForHotSave") => |_, _, cf, _| {
            receiver(cf)?;
            Ok(0)
        },
        (_, "getBlockedEdgeDirection") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let north = on(s, map_object(&u)?, |_, o, _, t| {
                let any = |flags: &[F]| flags.iter().any(|f| o.has_property(&t.sprites, *f));
                Ok(if any(&NORTH_FLAGS) {
                    Some("NORTH_SOUTH")
                } else {
                    any(&WEST_FLAGS).then_some("EAST_WEST")
                })
            })?;
            let v = north.map(|v| s.field("zombie.iso.objects.GridSquareEdgeFacingDirection", v));
            ret(cf, v.unwrap_or(Object::Nil))
        },
        // IsoBarbecue.hasPropaneTank: `isPropaneBBQ() && hasPropaneTank`
        (_, "hasPropaneTank") => ask!(ret_bool, |o, t| {
            matches!(
                o.kind,
                ObjectKind::IsoBarbecue {
                    has_propane_tank: true,
                    ..
                }
            ) && o.has_property_str(&t.sprites, &t.alias, pt::PROPANE_TANK)
        }),
        (_, "isLit") => ask!(ret_bool, |o, _t| matches!(
            o.save.as_ref().map(|v| &v.class),
            Some(ClassSave::Barbecue { lit: true, .. } | ClassSave::Fireplace { lit: true, .. })
        )),
        // PLACEHOLDER: smouldering is not kept (not saved by the original either)
        ("IsoBarbecue" | "IsoFireplace", "isSmouldering") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            receiver(cf)?;
            ret_bool(cf, false)
        },
        // a server's and a client's; in single player nothing
        (_, "transmitUpdatedSpriteToServer" | "transmitUpdatedSpriteToClients") => |_, _, cf, _| {
            receiver(cf)?;
            Ok(0)
        },
        (_, "transmitCompleteItemToClients" | "transmitCompleteItemToServer") => |_, _, cf, _| {
            receiver(cf)?;
            Ok(0)
        },
        (_, "hasComponents") => ask!(ret_bool, |o, _t| {
            o.save.as_ref().is_some_and(|v| !v.components.is_empty())
        }),
        (_, "getCustomColor") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let c = on(s, map_object(&u)?, |_, o, _, _| {
                Ok(o.save.as_ref().and_then(|v| v.custom_color))
            })?;
            let v = c.map(|[r, g, b]| ud(Rc::new(ColorInfo::new(r, g, b, 1.0))));
            ret(cf, v.unwrap_or(Object::Nil))
        },
        (_, "setCustomColor") => |s, _, cf, n| {
            let color = if n == 5 {
                Some([float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?])
            } else {
                want_args(n, true, 1)?;
                match cf.get(1) {
                    Object::Userdata(u) => {
                        let c = u.as_any().downcast_ref::<ColorInfo>().ok_or_else(npe)?;
                        Some([c.r.get(), c.g.get(), c.b.get()])
                    }
                    _ => None,
                }
            };
            let u = receiver(cf)?;
            change(s, map_object(&u)?, |o| {
                save(o).custom_color = color;
                Ok(())
            })?;
            Ok(0)
        },
        // the setters building has for IsoObject and IsoThumpable, for the other classes
        (
            _,
            "setName" | "setRenderYOffset" | "setSpecialTooltip" | "setSprite"
            | "setSpriteFromName" | "setExplored",
        ) => return super::building::instance_method(ISO_OBJECT, name),

        // ---- IsoThumpable ----
        ("IsoThumpable", "getLightSourceRadius") => thump!(ret_int, |t| t.light_source_radius),
        ("IsoThumpable", "getLightSourceXOffset") => thump!(ret_int, |t| t.light_source_x_offset),
        ("IsoThumpable", "getLightSourceYOffset") => thump!(ret_int, |t| t.light_source_y_offset),
        ("IsoThumpable", "getLifeLeft") => thump!(ret_float, |t| t.life_left),
        ("IsoThumpable", "getLightSourceFuel") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let fuel = fuel_type(s, map_object(&u)?)?;
            ret_str(cf, fuel.as_deref())
        },
        ("IsoThumpable", "setLifeLeft") => set!(float_arg, |o, v| thumpable(o)?.life_left = v),
        ("IsoThumpable", "setHaveFuel") => set!(bool_arg, |o, v| thumpable(o)?.have_fuel = v),
        ("IsoThumpable", "setLockedByPadlock") => {
            set!(bool_arg, |o, v| thumpable(o)?.locked_by_padlock = v)
        }
        ("IsoThumpable", "setLockedByCode") => {
            set!(int_arg, |o, v| thumpable(o)?.locked_by_code = v)
        }
        // PLACEHOLDER: the light itself is the world scene's
        ("IsoThumpable", "toggleLightSource") => {
            set!(bool_arg, |o, v| thumpable(o)?.light_source_on = v)
        }
        ("IsoThumpable", "removeCurrentFuel") => remove_current_fuel,
        ("IsoThumpable", "getThumpSound") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let v = on(s, map_object(&u)?, |_, o, _, t| {
                let own = o.sprite.and_then(|r| {
                    let p = &t.sprites.sprite(r).properties;
                    p.get(&t.alias, "ThumpSound")
                });
                Ok(match (own, &o.kind) {
                    (Some(v), _) if !java::trim(v).is_empty() => v.to_string(),
                    (_, ObjectKind::IsoThumpable(v)) => {
                        let closed = v.closed_sprite.filter(|_| v.is_door);
                        let prefix = closed.and_then(|r| {
                            let p = &t.sprites.sprite(r).properties;
                            p.get(&t.alias, "DoorSound")
                        });
                        super::object_state::door_thump_sound(prefix)
                            .map_or_else(|| v.thump_sound.clone(), str::to_string)
                    }
                    _ => "ZombieThumpGeneric".to_string(),
                })
            })?;
            ret_str(cf, Some(&v))
        },

        // ---- IsoStove, IsoWindow ----
        ("IsoStove", "setBroken") => set!(bool_arg, |o, v| {
            let class = &mut save(o).class;
            if !matches!(class, ClassSave::Stove { .. }) {
                // the field initialisers of IsoStove
                *class = ClassSave::Stove {
                    activated: false,
                    seconds_timer: -1,
                    max_temperature: 0.0,
                    first_turn_on: true,
                    broken: false,
                };
            }
            if let ClassSave::Stove { broken, .. } = class {
                *broken = v;
            }
        }),
        ("IsoWindow", "setIsLocked") => set!(bool_arg, |o, v| {
            if let ObjectKind::IsoWindow(w) = &mut o.kind {
                w.locked = v;
            }
        }),
        // IsoWindow.removeBrokenGlass, singleplayer: setGlassRemoved(true)
        ("IsoWindow", "removeBrokenGlass") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            change(s, map_object(&u)?, |o| {
                set_glass_removed(o, true);
                Ok(())
            })?;
            Ok(0)
        },
        ("IsoWindow", "setGlassRemoved") => set!(bool_arg, |o, v| set_glass_removed(o, v)),
        // IsoWindow.smashWindow(). PLACEHOLDER: no alarm or zombie noise, the blood and glass attachments stay
        ("IsoWindow", "smashWindow") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let mut broke = false;
            change(s, o, |o| {
                if let ObjectKind::IsoWindow(w) = &mut o.kind {
                    if !w.smashed {
                        w.smashed = true;
                        o.sprite = w.smashed_sprite;
                        broke = true;
                    }
                }
                Ok(())
            })?;
            // SoundManager.instance.PlayWorldSound("SmashWindow", square, 0.2F, 70.0F, 1.0F, true)
            if let Some(host) = s.state.audio.borrow().as_ref().filter(|_| broke) {
                host.system
                    .borrow_mut()
                    .play_world_sound("SmashWindow", o.at);
            }
            Ok(0)
        },

        // ---- IsoCompost, IsoMannequin ----
        ("IsoCompost", "getCompost") => ask!(ret_float, |o, _t| {
            match o.save.as_ref().map(|v| &v.class) {
                Some(ClassSave::Compost { compost, .. }) => *compost,
                _ => 0.0,
            }
        }),
        ("IsoMannequin", "getMannequinScriptName") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let v = on(s, map_object(&u)?, |_, o, _, _| {
                Ok(match o.save.as_ref().map(|v| &v.class) {
                    Some(ClassSave::Mannequin(m)) => Some(m.mannequin_script_name.clone()),
                    _ => None,
                })
            })?;
            ret_str(cf, v.as_deref())
        },
        ("IsoMannequin", "setCustomSettingsToItem") => mannequin_to_item,
        ("IsoMannequin", "getCustomSettingsFromItem") => mannequin_from_item,

        // ---- IsoLightSwitch ----
        ("IsoLightSwitch", "addLightSourceFromSprite") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            add_light_from_sprite(s, map_object(&u)?)?;
            Ok(0)
        },
        ("IsoLightSwitch", "setActivated") => set!(bool_arg, |o, v| light_mut(o).activated = v),
        ("IsoLightSwitch", "setCustomSettingsToItem") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let from = on(s, map_object(&u)?, |_, o, _, _| {
                Ok(light(o).cloned().unwrap_or_default())
            })?;
            let Some(item) = item_arg(cf, 1)? else {
                return Ok(0);
            };
            // saved with the item only where it `isLight`
            write(&item, |i| {
                if let Some(l) = moveable_mut(i).and_then(|m| m.light.as_mut()) {
                    *l = MoveableLight {
                        use_battery: from.use_battery,
                        has_battery: from.has_battery,
                        bulb_item: from.bulb_item,
                        power: from.power,
                        delta: from.delta,
                        r: from.primary[0],
                        g: from.primary[1],
                        b: from.primary[2],
                    };
                }
            })?;
            Ok(0)
        },
        ("IsoLightSwitch", "getCustomSettingsFromItem") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let Some(item) = item_arg(cf, 1)? else {
                return Ok(0);
            };
            let from = read_item(&item, |i| Ok(moveable(i).and_then(|m| m.light.clone())))?;
            if let Some(from) = from {
                change(s, map_object(&u)?, |o| {
                    let l = light_mut(o);
                    l.use_battery = from.use_battery;
                    l.has_battery = from.has_battery;
                    l.bulb_item = from.bulb_item;
                    l.power = from.power;
                    l.delta = from.delta;
                    l.primary = [from.r, from.g, from.b];
                    Ok(())
                })?;
            }
            Ok(0)
        },

        _ => return None,
    })
}

/// The item type of an IsoThumpable's light source fuel
fn fuel_type(s: &JavaStatics, o: &MapObjectObject) -> Result<Option<String>, Fail> {
    on(s, o, |_, o, _, t| {
        let ObjectKind::IsoThumpable(v) = &o.kind else {
            return Err(npe());
        };
        Ok(v.light_source_fuel_id.and_then(|id| {
            let types = t.dictionary.item_types.iter();
            types
                .into_iter()
                .find(|(_, i)| **i == id)
                .map(|(n, _)| n.clone())
        }))
    })
}

/// zombie.iso.objects.IsoThumpable.removeCurrentFuel
fn remove_current_fuel(s: &Rc<JavaStatics>, t: &mut KahluaThread, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 1)?;
    let u = receiver(cf)?;
    let o = map_object(&u)?;
    let (have, left) = on(s, o, |_, o, _, _| match &o.kind {
        ObjectKind::IsoThumpable(v) => Ok((v.have_fuel, v.life_left)),
        _ => Err(npe()),
    })?;
    if !have {
        return ret(cf, Object::Nil);
    }
    let fuel = fuel_type(s, o)?.ok_or_else(npe)?;
    let item = super::instance_item::instance_session_item(s, t, &fuel)?;
    if let Object::Userdata(item) = &item {
        let delta = super::item_uses::use_delta(s, item);
        if let Some(delta) = delta.as_ref().ok().filter(|d| **d > 0.0) {
            let uses = ((1.0 / delta) as i32 as f32 * left) as i32;
            write(item, |i| i.uses = uses)?;
        }
    }
    if let Object::Userdata(chr) = cf.get(1) {
        // chr.getInventory().AddItem(previousFuel)
        let get = |o: &Object, name: &str, t: &mut KahluaThread| {
            t.tableget(o, &Object::str(name)).map_err(Fail::Lua)
        };
        let chr = Object::Userdata(chr);
        let inventory = get(&chr, "getInventory", t)?;
        let inventory = super::building::call_object(t, &inventory, std::slice::from_ref(&chr))?;
        let add = get(&inventory, "AddItem", t)?;
        super::building::call_object(t, &add, &[inventory, item.clone()])?;
    }
    change(s, o, |o| {
        let v = thumpable(o)?;
        v.life_left = 0.0;
        v.life_delta = -1.0;
        v.light_source_on = false;
        v.have_fuel = false;
        Ok(())
    })?;
    ret(cf, item)
}

/// zombie.iso.objects.IsoMannequin.setCustomSettingsToItem: the world version and the object's save.
/// NOT PORTED: the weight of what it wears added to the item's.
fn mannequin_to_item(s: &Rc<JavaStatics>, _: &mut KahluaThread, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 1)?;
    let u = receiver(cf)?;
    let (bytes, saved) = on(s, map_object(&u)?, |_, o, _, t| {
        let mut bytes = crate::zombie::iso::chunk_save::WORLD_VERSION
            .to_be_bytes()
            .to_vec();
        bytes.extend(native_object_record(o, &t.sprites, Some(&t.dictionary)).map_err(err)?);
        Ok((bytes, o.save.as_deref().cloned().unwrap_or_default()))
    })?;
    if let Some(item) = item_arg(cf, 1)? {
        let id = write(&item, |i| {
            i.byte_data = Some(bytes);
            i.id
        })?;
        MANNEQUINS.with(|m| m.borrow_mut().insert(id, saved));
    }
    Ok(0)
}

fn mannequin_from_item(s: &Rc<JavaStatics>, _: &mut KahluaThread, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 1)?;
    let u = receiver(cf)?;
    let Some(item) = item_arg(cf, 1)? else {
        return Ok(0);
    };
    if !read_item(&item, |i| Ok(i.byte_data.is_some()))? {
        return Ok(0);
    }
    let saved = mannequin_in_item(s, &item)?;
    let o = map_object(&u)?;
    change(s, o, |o| {
        let v = save(o);
        v.class = saved.class;
        v.containers = saved.containers;
        v.mod_data = saved.mod_data;
        Ok(())
    })?;
    *o.containers.borrow_mut() = None;
    super::mannequin::forget(s, o);
    Ok(0)
}

/// The mannequin an item holds: the one it was made from, else the one its bytes give
pub(super) fn mannequin_in_item(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
) -> Result<ObjectSave, Fail> {
    let id = read_item(item, |i| Ok(i.id))?;
    match MANNEQUINS.with(|m| m.borrow().get(&id).cloned()) {
        Some(v) => Ok(v),
        None => mannequin_from_bytes(s, item),
    }
}

/// zombie.iso.objects.IsoMannequin.getCustomSettingsFromItem of an item saved and read back: `getByteData()` is the
/// world version, then the mannequin's `save`, which `load` reads.
fn mannequin_from_bytes(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<ObjectSave, Fail> {
    let bytes = read_item(item, |i| Ok(i.byte_data.clone()))?.ok_or_else(npe)?;
    let mut b = ByteBuffer::wrap(&bytes);
    let version = b.get_int().map_err(err)?;
    let kind = IsoObject::factory_from_file_input(&mut b).map_err(err)?;
    let mut object = IsoObject::new(kind.ok_or_else(npe)?, None);
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let tables = s.state.world_tables.borrow().clone().ok_or_else(npe)?;
    let mut tables = tables.borrow_mut();
    let Some(Ok(t)) = tables.as_mut() else {
        return Err(npe());
    };
    let ChunkTables {
        sprites,
        alias,
        dictionary,
        recorded_media,
        recorded_media_lua,
        item_factory,
        ..
    } = &mut **t;
    let items = match item_factory.take() {
        Some(made) => InventoryItemFactory::from_tables(dictionary, made),
        None => {
            let mut items = InventoryItemFactory::new(
                dictionary,
                &shared.scripts,
                recorded_media.clone(),
                recorded_media_lua,
            );
            items.set_flatpack_sprites(sprites, alias);
            items
        }
    };
    // a mannequin's load asks neither for rooms nor for `Rand`
    let loaded = object.load(
        &mut b,
        version,
        &mut SaveLoadContext {
            sprites: &mut *sprites,
            alias,
            dictionary,
            items: &items,
            meta_grid: &mut IsoMetaGrid::default(),
            rand: &mut RandAbstract::new(java::Random::new(0)),
            has_lot_header: false,
        },
        None,
    );
    *item_factory = Some(items.into_tables());
    loaded.map_err(err)?;
    Ok(object.save.map(|s| *s).unwrap_or_default())
}

// ---- Moveable and Radio items ----

/// zombie.inventory.types.Moveable.ReadFromWorldSprite and Radio's. The names and the texture it gives are derived from
/// the sprite where they are read.
pub(super) fn read_from_world_sprite(
    s: &Rc<JavaStatics>,
    item: &Rc<dyn Userdata>,
    sprite: &str,
) -> Result<bool, Fail> {
    let radio = read_item(item, |i| Ok(matches!(i.kind, ItemKind::Radio(..))))?;
    if java::trim(sprite).is_empty() && radio {
        return Ok(false);
    }
    let read = with_sprites(s, |t| {
        let Some(r) = t.sprites.named_map.get(sprite).copied() else {
            return Ok(None);
        };
        let spr = t.sprites.sprite(r);
        let p = &spr.properties;
        if !p.has_str(&t.alias, "IsMoveAble") {
            return Ok(None);
        }
        let weight = p.get(&t.alias, "PickUpWeight").and_then(java::parse_float);
        Ok(Some((
            weight.map_or(1.0, |w| w / 10.0),
            p.has_str(&t.alias, "CustomItem"),
            p.has_str(&t.alias, "lightR"),
            spr.sprite_grid.is_some(),
        )))
    })?;
    let Some((weight, custom, is_light, grid)) = read else {
        return Ok(false);
    };
    let fresh = !custom && grid;
    let known = read_item(item, |i| {
        Ok(moveable(i).is_some_and(|m| m.world_sprite.eq_ignore_ascii_case(sprite)))
    })?;
    write(item, |i| {
        if !radio {
            i.custom_weight = Some(weight);
        }
        if let Some(m) = moveable_mut(i) {
            m.world_sprite = sprite.to_string();
            if !radio && !custom && !known {
                m.light = is_light.then(|| MoveableLight {
                    use_battery: false,
                    has_battery: false,
                    bulb_item: Some("Base.LightBulb".into()),
                    power: 0.0,
                    delta: 2.5e-4,
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                });
            }
        }
    })?;
    if fresh && !radio && !known {
        // the flatpack's random colour, which nothing here keeps
        let client = s.state.client.borrow().clone().ok_or_else(npe)?;
        let mut r = client.rand_standard.borrow_mut();
        for _ in 0..3 {
            r.next_float(0.7, 1.0);
        }
        drop(r);
        write(item, |i| {
            let (key, value) = ("Flatpack".to_string(), "true".to_string());
            item_set_mod_data(i, LuaValue::String(key), LuaValue::String(value));
        })?;
    }
    Ok(true)
}

/// The methods of Moveable and Radio items.
pub(super) fn item_method(name: &str) -> Option<Imp> {
    Some(match name {
        "ReadFromWorldSprite" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = item_arg(cf, 0)?.ok_or_else(npe)?;
            let ok = match string_arg(cf, 1)? {
                Some(sprite) => read_from_world_sprite(s, &u, &sprite)?,
                None => false,
            };
            ret_bool(cf, ok)
        },
        // Moveable.customNameFull: `GroupName CustomName`, and for a part of a grid ` (n/count)`
        "getCustomNameFull" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?.ok_or_else(npe)?;
            let sprite = read_item(&u, |i| Ok(moveable(i).map(|m| m.world_sprite.clone())))?;
            let sprite = sprite.ok_or_else(npe)?;
            let name = with_sprites(s, |t| {
                let Some(r) = t.sprites.named_map.get(&sprite).copied() else {
                    return Ok("Moveable Object".to_string());
                };
                let spr = t.sprites.sprite(r);
                let p = &spr.properties;
                let mut name = match (p.get(&t.alias, "GroupName"), p.get(&t.alias, "CustomName")) {
                    (Some(g), Some(c)) => format!("{g} {c}"),
                    (None, Some(c)) => c.to_string(),
                    _ => "Moveable Object".to_string(),
                };
                if let Some(g) = spr.sprite_grid {
                    let g = t.sprites.grid(g);
                    if p.has_str(&t.alias, "ForceSingleItem") {
                        name.push_str(" (1/1)");
                    } else {
                        let id = g.get_sprite_index(r).map_or(0, |i| i + 1);
                        name.push_str(&format!(" ({id}/{})", g.get_sprite_count()));
                    }
                }
                Ok(name)
            })?;
            ret_str(cf, Some(&name))
        },
        "setWorldSprite" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let u = item_arg(cf, 0)?.ok_or_else(npe)?;
            let sprite = string_arg(cf, 1)?.unwrap_or_default();
            write(&u, |i| {
                if let Some(m) = moveable_mut(i) {
                    m.world_sprite = sprite;
                }
            })?;
            Ok(0)
        },
        "hasComponents" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?.ok_or_else(npe)?;
            let b = read_item(&u, |i| {
                Ok(i.components.as_ref().is_some_and(|c| !c.is_empty()))
            })?;
            ret_bool(cf, b)
        },
        _ => return None,
    })
}

// ---- TextDrawObject ----

/// A zombie.ui.TextDrawObject as a Lua value
struct TextObject(RefCell<TextDrawObject>);

impl Userdata for TextObject {
    fn class(&self) -> &'static JavaClass {
        class_named(TEXT)
    }
    fn java_to_string(&self) -> String {
        TEXT.into()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn text(u: &Rc<dyn Userdata>) -> Result<&TextObject, Fail> {
    u.as_any().downcast_ref::<TextObject>().ok_or_else(npe)
}

fn text_method(name: &str) -> Option<Imp> {
    Some(match name {
        // ReadString(UIFont, String, int)
        "ReadString" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let u = this::<TextObject>(cf)?;
            let font = super::exposed_game::font_arg(cf, 1)?.ok_or_else(npe)?;
            let str = string_arg(cf, 2)?;
            let width = int_arg(cf, 3)?;
            let read = super::overhead_text::with_overhead(s, |_, tm, texture| {
                if let Ok(t) = text(&u) {
                    t.0.borrow_mut()
                        .read_string_font(font, str.as_deref(), width, tm, texture);
                }
            });
            read.ok_or_else(|| not_ported("TextDrawObject without the fonts"))?;
            Ok(0)
        },
        "setHorizontalAlign" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let u = this::<TextObject>(cf)?;
            let align = match string_arg(cf, 1)?.ok_or_else(npe)?.as_str() {
                "left" => TextDrawHorizontal::Left,
                "center" => TextDrawHorizontal::Center,
                "right" => TextDrawHorizontal::Right,
                _ => return Ok(0),
            };
            text(&u)?.0.borrow_mut().set_horizontal_align(align);
            Ok(0)
        },
        "Clear" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<TextObject>(cf)?;
            text(&u)?.0.borrow_mut().clear();
            Ok(0)
        },
        "Draw" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let u = this::<TextObject>(cf)?;
            let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            let t = text(&u)?.0.borrow();
            let screen = super::exposed_methods::core_size(s);
            let backdrop = s.state.overhead.borrow().backdrop.clone();
            t.draw(
                &mut s.state.sprite_renderer.borrow_mut(),
                screen,
                backdrop.as_deref(),
                f64::from(x),
                f64::from(y),
                false,
                1.0,
            );
            Ok(0)
        },
        "getWidth" | "getHeight" => return text_size(name),
        _ => return None,
    })
}

fn text_size(name: &str) -> Option<Imp> {
    Some(match name {
        "getWidth" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<TextObject>(cf)?;
            let v = text(&u)?.0.borrow().get_width();
            ret_int(cf, v)
        },
        "getHeight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<TextObject>(cf)?;
            let v = text(&u)?.0.borrow().get_height();
            ret_int(cf, v)
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RemoveAttachedAnim keeps the saved entries beside the sprites, which the writer checks.
    #[test]
    fn attached_entries_stay_in_step() {
        let mut o = IsoObject::new(ObjectKind::IsoObject, None);
        let mut sm = crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager::default();
        let (a, b) = (sm.create_sprite(None), sm.create_sprite(None));
        o.attach(a);
        o.attach(b);
        let entry = |flip| AttachedSave {
            flip,
            copy_target_alpha: true,
            multiply_object_alpha: false,
            data: None,
            alpha: None,
        };
        save(&mut o).attached = vec![entry(false), entry(true)];
        remove_attached(&mut o, 0);
        remove_attached(&mut o, 7);
        assert_eq!(o.attached_anim_sprite, Some(vec![b]));
        assert_eq!(save(&mut o).attached, vec![entry(true)]);
    }
}
