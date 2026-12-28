//! Native Project Zomboid 42.21 / world version 249 chunk writer.
//!
//! Mirrors IsoChunk.Save, IsoGridSquare.save and IsoObject.save. Unsupported
//! dynamic state is rejected rather than silently discarded on disk.
use std::fs;
use std::io::Write as _;
use std::path::Path;

use super::chunk_save::{
    ChunkSave, ClassSave, MannequinSave, ObjectSave, SquareSave, WORLD_VERSION,
};
use super::iso_chunk::IsoChunk;
use super::iso_grid_square::IsoGridSquare;
use super::iso_object::{IsoObject, ObjectKind};
use super::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use crate::java;
use crate::java_nio::{
    pack_float_unit_to_byte, read_string, write_string, BitHeaderWrite, ByteBuffer,
    ByteBufferWriter, HeaderSize,
};
use crate::zombie::world::dictionary_data::DictionaryData;

fn byte(v: bool) -> i8 {
    i8::from(v)
}
fn flags<const N: usize>(v: [bool; N]) -> i8 {
    v.into_iter()
        .enumerate()
        .fold(0u8, |acc, (i, on)| acc | (u8::from(on) << i)) as i8
}
fn sprite_id(sprite: Option<SpriteRef>, sprites: &IsoSpriteManager) -> i32 {
    sprite.map(|s| sprites.sprite(s).id).unwrap_or(-1)
}
fn optional_sprite(
    w: &mut ByteBufferWriter,
    sprite: Option<SpriteRef>,
    sprites: &IsoSpriteManager,
) {
    w.put(byte(sprite.is_some()));
    if sprite.is_some() {
        w.put_int(sprite_id(sprite, sprites));
    }
}
fn as_short(value: usize, context: &str) -> Result<i16, String> {
    i16::try_from(value).map_err(|_| format!("{context}: {value} exceeds Java short"))
}

/// The DTO retains the native ItemContainer section, including unsupported item
/// subclasses. It is authoritative only for an unchanged container (or a section
/// explicitly replaced after strict decoding); never reconstruct from the partial
/// `items` projection. Validate all group boundaries and metadata before writing.
fn write_saved_container(
    w: &mut ByteBufferWriter,
    c: &crate::zombie::inventory::item_container::ItemContainer,
) -> Result<(), String> {
    let mut b = ByteBuffer::wrap(&c.raw);
    if read_string(&mut b)? != c.r#type || (b.get()? != 0) != c.explored {
        return Err("container metadata differs from native section".into());
    }
    let groups = b.get_short()?;
    if groups < 0 {
        return Err("negative native container group count".into());
    }
    for _ in 0..groups {
        let count = b.get_int()?;
        let size = b.get_int()?;
        if count <= 0 || size < 7 {
            return Err("invalid native container group".into());
        }
        b.get_bytes(size as usize)?;
        b.get_bytes(
            (count as usize - 1)
                .checked_mul(4)
                .ok_or("native container repeat overflow")?,
        )?;
    }
    if (b.get()? != 0) != c.has_been_looted || b.get_int()? != c.capacity || b.remaining() != 0 {
        return Err("container tail differs from native section".into());
    }
    w.put_bytes(&c.raw);
    Ok(())
}

/// `IsoObject.save(ByteBuffer)` of any object of a square outside every room.
pub fn native_object_record(
    obj: &IsoObject,
    sprites: &IsoSpriteManager,
    dictionary: Option<&DictionaryData>,
) -> Result<Vec<u8>, String> {
    let mut w = ByteBufferWriter::new();
    write_object(&mut w, obj, sprites, dictionary, -1)?;
    Ok(w.bytes().to_vec())
}

/// The canonical native door record, used for optimistic interaction identity.
/// Unlike sprite arena indices, the serialized fields are stable across worker
/// and presentation scenes, and include subclass health and opaque components.
pub fn native_door_record(
    obj: &IsoObject,
    sprites: &IsoSpriteManager,
    dictionary: Option<&DictionaryData>,
) -> Result<Vec<u8>, String> {
    if !matches!(&obj.kind, ObjectKind::IsoDoor(_))
        && !matches!(&obj.kind,ObjectKind::IsoThumpable(t) if t.is_door)
    {
        return Err("native interaction record requires a door".into());
    }
    let mut w = ByteBufferWriter::new();
    write_object(&mut w, obj, sprites, dictionary, -1)?;
    Ok(w.bytes().to_vec())
}

/// zombie.iso.objects.IsoWorldInventoryObject.save: an item on the ground.
pub fn native_world_item_record(
    obj: &IsoObject,
    sprites: &IsoSpriteManager,
) -> Result<Vec<u8>, String> {
    if !matches!(obj.kind, ObjectKind::IsoWorldInventoryObject) {
        return Err("native ground item record requires an IsoWorldInventoryObject".into());
    }
    let mut w = ByteBufferWriter::new();
    write_object(&mut w, obj, sprites, None, -1)?;
    Ok(w.bytes().to_vec())
}

/// zombie.entity.GameEntity.saveEntity: a count, then one ByteBlock (its length, the id, the bytes) per component
fn write_entity(w: &mut ByteBufferWriter, components: &[(i16, Vec<u8>)]) -> Result<(), String> {
    w.put(i8::try_from(components.len()).map_err(|_| "native component count exceeds byte")?);
    for (id, bytes) in components {
        let length = bytes.len().checked_add(2);
        let length = length.ok_or("component length overflow")?;
        w.put_int(i32::try_from(length).map_err(|_| "component length exceeds int")?);
        w.put_short(*id);
        w.put_bytes(bytes);
    }
    Ok(())
}

/// zombie.iso.objects.IsoWorldInventoryObject.save (its own format, without IsoObject.save).
fn write_world_item(w: &mut ByteBufferWriter, obj: &IsoObject) -> Result<(), String> {
    let saved = obj.save.as_deref();
    let Some(ClassSave::WorldInventory(i)) = saved.map(|s| &s.class) else {
        return Err("a ground object without its item".into());
    };
    if i.raw_item.is_empty() {
        return Err("a ground item without its saved bytes".into());
    }
    w.put(1);
    w.put(6);
    for v in [i.xoff, i.yoff, i.zoff, i.offset_x, i.offset_y] {
        w.put_float(v);
    }
    w.put_bytes(&i.raw_item);
    w.put_double(i.drop_time);
    let mut bits = BitHeaderWrite::alloc_write(HeaderSize::Byte, w);
    if i.ignore_remove_sandbox {
        bits.add_flags(1);
    }
    let components = saved.map_or(&[][..], |s| &s.components);
    if !components.is_empty() {
        bits.add_flags(2);
        write_entity(w, components)?;
    }
    if i.extended_placement {
        bits.add_flags(4);
    }
    bits.write(w)
}

fn write_object(
    w: &mut ByteBufferWriter,
    obj: &IsoObject,
    sprites: &IsoSpriteManager,
    dictionary: Option<&DictionaryData>,
    room_id: i64,
) -> Result<(), String> {
    if let ObjectKind::IsoBarricade(b) = &obj.kind {
        // Native class 27 has a deliberately independent serializer.
        if b.sprite_name().as_deref()
            != obj.sprite.and_then(|sp| sprites.sprite(sp).name.as_deref())
            || b.sprite_name().is_none()
        {
            return Err("barricade sprite/health mismatch".into());
        }
        w.put(1);
        w.put(27);
        w.put(b.direction.ordinal() as i8);
        w.put(4);
        for health in b
            .plank_health
            .into_iter()
            .chain([b.metal_health, b.metal_bar_health])
        {
            w.put_short(
                i16::try_from(health).map_err(|_| "barricade health exceeds native short")?,
            );
        }
        return Ok(());
    }
    if matches!(obj.kind, ObjectKind::IsoWorldInventoryObject) {
        return write_world_item(w, obj);
    }
    // IsoObject.factoryGetClassID; no `_` arm: a new kind without its class id must not compile.
    let id = match obj.kind {
        ObjectKind::IsoObject => 0,
        ObjectKind::IsoWorldInventoryObject => 6,
        ObjectKind::IsoJukebox => 7,
        ObjectKind::IsoCurtain(_) => 8,
        ObjectKind::IsoRadio => 9,
        ObjectKind::IsoTelevision => 10,
        ObjectKind::IsoBarbecue { .. } => 12,
        ObjectKind::IsoClothingDryer => 13,
        ObjectKind::IsoClothingWasher => 14,
        ObjectKind::IsoFireplace => 15,
        ObjectKind::IsoStove => 16,
        ObjectKind::IsoDoor(_) => 17,
        ObjectKind::IsoThumpable(_) => 18,
        ObjectKind::IsoBrokenGlass => 20,
        ObjectKind::IsoTrap => 19,
        ObjectKind::IsoCarBatteryCharger => 21,
        ObjectKind::IsoGenerator => 22,
        ObjectKind::IsoFire => 32,
        ObjectKind::IsoCompost => 23,
        ObjectKind::IsoMannequin => 24,
        ObjectKind::IsoWindow(_) => 26,
        ObjectKind::IsoBarricade(_) => 27,
        ObjectKind::IsoTree(_) => 28,
        ObjectKind::IsoLightSwitch => 29,
        ObjectKind::IsoCombinationWasherDryer => 34,
        ObjectKind::IsoFeedingTrough => 37,
        ObjectKind::IsoHutch => 38,
        ObjectKind::IsoAnimalTrack => 39,
        ObjectKind::IsoButcherHook => 40,
        ObjectKind::IsoWindowFrame { .. } => 41,
    };
    let saved = obj.save.as_deref();
    let empty = ObjectSave::default();
    let s = saved.unwrap_or(&empty);
    if !s.containers.is_empty() && dictionary.is_none() {
        return Err(format!(
            "cannot persist saved containers without original dictionary on {}",
            obj.kind.class_name()
        ));
    }
    w.put(1); // IsoObject.Serialize
    w.put(id);
    w.put_int(sprite_id(obj.sprite, sprites));
    let mut header = BitHeaderWrite::alloc_write(HeaderSize::Byte, w);
    if let Some(attached) = &obj.attached_anim_sprite {
        // Java writes an attachment header even for a non-null empty list.
        let len = attached.len().min(255);
        header.add_flags(1);
        if len == 1 {
            header.add_flags(2);
        } else {
            w.put(len as i8);
        }
        if !s.attached.is_empty() && s.attached.len() != attached.len() {
            return Err("attached sprite/save metadata count mismatch".into());
        }
        for (i, spr) in attached.iter().take(len).enumerate() {
            let a = s.attached.get(i);
            w.put_int(sprites.sprite(*spr).id);
            let mut f = 0;
            let data = a.and_then(|a| a.data);
            if data.is_some() {
                f |= 2;
            }
            if a.is_some_and(|a| a.flip) {
                f |= 4;
            }
            if a.is_none_or(|a| a.copy_target_alpha) {
                f |= 8;
            }
            if a.is_some_and(|a| a.multiply_object_alpha) {
                f |= 16;
            }
            w.put(f);
            if let Some(data) = data {
                for n in data.iter().take(3) {
                    w.put_float(*n);
                }
                for n in data.iter().skip(3) {
                    w.put(pack_float_unit_to_byte(*n));
                }
            }
            if f & 16 != 0 {
                w.put_float(a.and_then(|a| a.alpha).unwrap_or(1.0));
            }
        }
    }
    let object_name = s.name.as_deref().or(obj.name.as_deref());
    if object_name.is_some() || s.sprite_name.is_some() {
        header.add_flags(4);
        let mut f = 0u8;
        let mut name_id = None;
        let mut sprite_name_id = None;
        if let Some(name) = object_name {
            if name == "Grass" {
                f |= 2;
            } else if let Some(id) = dictionary.and_then(|d| d.object_ids.get(name)) {
                f |= 4;
                name_id = Some(*id);
            } else {
                f |= 8;
            }
        }
        if let Some(name) = s.sprite_name.as_deref() {
            if let Some(id) = dictionary.and_then(|d| d.sprite_ids.get(name)) {
                f |= 16;
                sprite_name_id = Some(*id);
            } else {
                f |= 32;
            }
        }
        w.put(f as i8);
        if let Some(name) = object_name.filter(|n| *n != "Grass") {
            if let Some(id) = name_id {
                w.put(id);
            } else {
                write_string(w, Some(name));
            }
        }
        if let Some(name) = s.sprite_name.as_deref() {
            if let Some(id) = sprite_name_id {
                w.put_int(id);
            } else {
                write_string(w, Some(name));
            }
        }
    }
    if let Some(col) = s.custom_color {
        header.add_flags(8);
        for c in col {
            w.put(pack_float_unit_to_byte(c));
        }
    }
    if s.do_not_sync {
        header.add_flags(16);
    }
    if obj.outline_on_mouseover {
        header.add_flags(32);
    }
    let mut extra = BitHeaderWrite::alloc_write(HeaderSize::Short, w);
    if !s.wall_blood_splats.is_empty() {
        extra.add_flags(1);
        let count = s.wall_blood_splats.len().min(32);
        w.put(count as i8);
        for blood in &s.wall_blood_splats[s.wall_blood_splats.len() - count..] {
            w.put_float(blood.world_age.ok_or("legacy wall blood age unknown")?);
            w.put_int(
                sprites
                    .sprite(blood.sprite.ok_or("wall blood sprite unavailable")?)
                    .id,
            );
        }
    }
    // IsoMannequin.save takes its container away during super.save and writes it in its own part
    if !s.containers.is_empty() && !matches!(obj.kind, ObjectKind::IsoMannequin) {
        extra.add_flags(2);
        w.put(i8::try_from(s.containers.len()).map_err(|_| "native container count exceeds byte")?);
        for c in &s.containers {
            write_saved_container(w, c)?;
        }
    }
    // IsoObject.save: nonempty base Kahlua table, independently of subclass data.
    if let (ObjectKind::IsoGenerator, ClassSave::Generator(v)) = (&obj.kind, &s.class) {
        // IsoGenerator.save: `getModData().rawset("totalPowerDraw", (double) totalPowerUsing)`
        let mut table = s.mod_data.clone().unwrap_or_default();
        crate::zombie::lua::generator::set_total_power_draw(
            &mut table.entries,
            v.total_power_using,
        );
        extra.add_flags(4);
        table.save(w);
    } else if let Some(table) = s.mod_data.as_ref().filter(|t| !t.entries.is_empty()) {
        extra.add_flags(4);
        table.save(w);
    }
    if s.special_tooltip {
        extra.add_flags(8);
    }
    let base_key_id = match &obj.kind {
        ObjectKind::IsoDoor(d) => d.key_id,
        ObjectKind::IsoThumpable(t) => t.key_id,
        _ => s.key_id,
    };
    if base_key_id != -1 {
        extra.add_flags(16);
        w.put_int(base_key_id);
    }
    if s.uses_external_water_source {
        extra.add_flags(32);
    }
    if let Some(h) = s.sheet_rope_health {
        extra.add_flags(64);
        w.put_float(h);
    }
    if obj.render_y_offset != 0.0 {
        extra.add_flags(128);
        w.put_float(obj.render_y_offset);
    }
    if let Some(overlay) = s.overlay_sprite {
        extra.add_flags(256);
        let name = sprites
            .sprite(overlay)
            .name
            .as_deref()
            .ok_or("overlay sprite has no name")?;
        if let Some(id) = dictionary.and_then(|d| d.sprite_ids.get(name)) {
            w.put_int(*id);
        } else {
            extra.add_flags(512);
            write_string(w, Some(name));
        }
        if let Some(color) = s.overlay_sprite_color {
            extra.add_flags(1024);
            for c in color {
                w.put(pack_float_unit_to_byte(c));
            }
        }
    }
    if s.moved_thumpable {
        extra.add_flags(2048);
    }
    // GameEntity.saveEntity: opaque component ID and original length-delimited bytes.
    if !s.components.is_empty() {
        extra.add_flags(4096);
        write_entity(w, &s.components)?;
    }
    if let Some(name) = &s.sprite_model_name {
        extra.add_flags(8192);
        write_string(w, Some(name));
    }
    if s.unplugged {
        extra.add_flags(16384);
    }
    if !extra.equals(0) {
        header.add_flags(64);
        extra.write(w)?;
    } else {
        w.set_position(extra.start_position())?;
    }
    header.write(w)?;

    // IsoObject subclasses append their own fields after the base BitHeader.
    match &obj.kind {
        ObjectKind::IsoObject
        | ObjectKind::IsoBrokenGlass
        | ObjectKind::IsoButcherHook
        | ObjectKind::IsoJukebox => {}
        // zombie.iso.objects.IsoFeedingTrough.save
        ObjectKind::IsoFeedingTrough => match &s.class {
            ClassSave::FeedingTrough(v) => v.save(w),
            _ => return Err("feeding trough saved class is incompatible".into()),
        },
        // zombie.iso.objects.IsoHutch.save
        ObjectKind::IsoHutch => match &s.class {
            ClassSave::Hutch(v) => v.save(w),
            _ => return Err("hutch saved class is incompatible".into()),
        },
        // zombie.iso.objects.IsoAnimalTrack.save
        ObjectKind::IsoAnimalTrack => match &s.class {
            ClassSave::AnimalTrack(v) => v.save(w),
            _ => return Err("animal track saved class is incompatible".into()),
        },
        // zombie.iso.objects.IsoMannequin.save
        ObjectKind::IsoMannequin => {
            let fresh = MannequinSave::default();
            let m = match &s.class {
                ClassSave::Mannequin(m) => m.as_ref(),
                ClassSave::None => &fresh,
                _ => return Err("mannequin's saved class is incompatible".into()),
            };
            w.put(m.dir as i8);
            for v in [m.init, m.female, m.zombie, m.skeleton] {
                w.put(byte(v));
            }
            write_string(w, Some(&m.mannequin_script_name));
            write_string(w, Some(&m.pose));
            m.human_visual.save(w)?;
            match s.containers.first() {
                Some(c) => {
                    w.put(1);
                    w.put_int(c.id);
                    if c.raw.is_empty() && c.items.is_empty() {
                        // the empty container `load` gives a mannequin saved without one
                        c.save_plain_items(w)?;
                    } else {
                        write_saved_container(w, c)?;
                    }
                    w.put(i8::try_from(m.worn_items.len()).map_err(|_| "too many worn items")?);
                    for (location, index) in &m.worn_items {
                        write_string(w, Some(location));
                        w.put_short(*index);
                    }
                }
                None => w.put(0),
            }
        }
        ObjectKind::IsoTree(t) => {
            w.put(t.log_yield as i8);
            w.put((t.damage / 10) as i8);
        }
        ObjectKind::IsoWindowFrame { north } => w.put(byte(*north)),
        ObjectKind::IsoDoor(d) => {
            let (health, max_health, curtain) = match &s.class {
                ClassSave::Door {
                    health,
                    max_health,
                    has_curtain,
                    curtain_open,
                    curtain_inside,
                    ..
                } => (
                    *health,
                    *max_health,
                    u8::from(*has_curtain)
                        | (u8::from(*curtain_open) << 1)
                        | (u8::from(*curtain_inside) << 2),
                ),
                ClassSave::None => (500, 500, 0),
                _ => return Err("door's saved class is incompatible".into()),
            };
            w.put(byte(d.open));
            w.put(byte(d.locked));
            w.put(byte(d.north));
            w.put_int(health);
            w.put_int(max_health);
            w.put_int(sprite_id(d.closed_sprite, sprites));
            w.put_int(sprite_id(d.open_sprite, sprites));
            w.put_int(d.key_id);
            w.put(byte(d.locked_by_key));
            w.put(curtain as i8);
        }
        // zombie.iso.objects.IsoThumpable.save
        ObjectKind::IsoThumpable(t) => {
            let mut bits = BitHeaderWrite::alloc_write(HeaderSize::Long, w);
            if t.open {
                bits.add_flags(1i64 << 0);
            }
            if t.locked {
                bits.add_flags(1i64 << 1);
            }
            if t.north {
                bits.add_flags(1i64 << 2);
            }
            if t.max_health != 500 {
                bits.add_flags(1i64 << 3);
                w.put_int(t.max_health);
            }
            if t.health != t.max_health {
                bits.add_flags(1i64 << 4);
                w.put_int(t.health);
            }
            if t.closed_sprite.is_some() {
                bits.add_flags(1i64 << 5);
                w.put_int(sprite_id(t.closed_sprite, sprites));
            }
            if t.open_sprite.is_some() {
                bits.add_flags(1i64 << 6);
                w.put_int(sprite_id(t.open_sprite, sprites));
            }
            if t.thump_dmg != 8 {
                bits.add_flags(1i64 << 7);
                w.put_int(t.thump_dmg);
            }
            if t.is_door {
                bits.add_flags(1i64 << 9);
            }
            if t.is_door_frame {
                bits.add_flags(1i64 << 10);
            }
            if t.is_corner {
                bits.add_flags(1i64 << 11);
            }
            if t.is_stairs {
                bits.add_flags(1i64 << 12);
            }
            if t.is_container {
                bits.add_flags(1i64 << 13);
            }
            if t.is_floor {
                bits.add_flags(1i64 << 14);
            }
            if t.can_barricade {
                bits.add_flags(1i64 << 15);
            }
            if t.can_pass_through {
                bits.add_flags(1i64 << 16);
            }
            if t.dismantable {
                bits.add_flags(1i64 << 17);
            }
            if t.can_be_plastered {
                bits.add_flags(1i64 << 18);
            }
            if t.paintable {
                bits.add_flags(1i64 << 19);
            }
            if t.cross_speed != 1.0 {
                bits.add_flags(1i64 << 20);
                w.put_float(t.cross_speed);
            }
            if t.table.as_ref().is_some_and(|v| !v.entries.is_empty()) {
                bits.add_flags(1i64 << 21);
                if let Some(v) = &t.table {
                    v.save(w);
                }
            }
            if t.mod_data.as_ref().is_some_and(|v| !v.entries.is_empty()) {
                bits.add_flags(1i64 << 22);
                if let Some(v) = &t.mod_data {
                    v.save(w);
                }
            }
            if t.block_all_the_square {
                bits.add_flags(1i64 << 23);
            }
            if t.is_thumpable {
                bits.add_flags(1i64 << 24);
            }
            if t.is_hoppable {
                bits.add_flags(1i64 << 25);
            }
            if t.light_source_life != -1 {
                bits.add_flags(1i64 << 26);
                w.put_int(t.light_source_life);
            }
            if t.light_source_radius != -1 {
                bits.add_flags(1i64 << 27);
                w.put_int(t.light_source_radius);
            }
            if t.light_source_x_offset != 0 {
                bits.add_flags(1i64 << 28);
                w.put_int(t.light_source_x_offset);
            }
            if t.light_source_y_offset != 0 {
                bits.add_flags(1i64 << 29);
                w.put_int(t.light_source_y_offset);
            }
            if t.light_source_fuel_id.is_some() {
                bits.add_flags(1i64 << 30);
                if let Some(v) = t.light_source_fuel_id {
                    w.put_short(v);
                }
            }
            if t.life_delta != 0.0 {
                bits.add_flags(1i64 << 31);
                w.put_float(t.life_delta);
            }
            if t.life_left != -1.0 {
                bits.add_flags(1i64 << 32);
                w.put_float(t.life_left);
            }
            if t.key_id != -1 {
                bits.add_flags(1i64 << 33);
                w.put_int(t.key_id);
            }
            if t.locked_by_key {
                bits.add_flags(1i64 << 34);
            }
            if t.locked_by_padlock {
                bits.add_flags(1i64 << 35);
            }
            if t.can_be_lock_by_padlock {
                bits.add_flags(1i64 << 36);
            }
            if t.locked_by_code != 0 {
                bits.add_flags(1i64 << 37);
                w.put_int(t.locked_by_code);
            }
            if t.thump_sound != "ZombieThumbGeneric" {
                bits.add_flags(1i64 << 38);
                write_string(w, Some(&t.thump_sound));
            }
            if t.last_update_hours != -1.0 {
                bits.add_flags(1i64 << 39);
                w.put_float(t.last_update_hours);
            }
            if t.have_fuel {
                bits.add_flags(1i64 << 40);
            }
            if t.light_source_on {
                bits.add_flags(1i64 << 41);
            }
            if t.build_materials
                .as_ref()
                .is_some_and(|v| !v.entries.is_empty())
            {
                bits.add_flags(1i64 << 42);
                if let Some(v) = &t.build_materials {
                    v.save(w);
                }
            }
            bits.write(w)?;
        }
        ObjectKind::IsoWindow(win) => {
            let (health, max_health) = match &s.class {
                ClassSave::Window { .. } => (win.health, win.max_health),
                ClassSave::None => (win.health, win.max_health),
                _ => return Err("window's saved class is incompatible".into()),
            };
            w.put(byte(win.open));
            w.put(byte(win.north));
            w.put_int(health);
            w.put(byte(win.locked));
            w.put(byte(win.perma_locked));
            w.put(byte(win.smashed));
            w.put(byte(win.glass_removed));
            optional_sprite(w, win.open_sprite, sprites);
            optional_sprite(w, win.closed_sprite, sprites);
            optional_sprite(w, win.smashed_sprite, sprites);
            optional_sprite(w, win.glass_removed_sprite, sprites);
            w.put_int(max_health);
        }
        ObjectKind::IsoCurtain(c) => {
            let (health, barricade) = match &s.class {
                ClassSave::Curtain {
                    health,
                    barricade_strength,
                } => (*health, *barricade_strength),
                ClassSave::None => (1000, 0),
                _ => return Err("curtain's saved class is incompatible".into()),
            };
            w.put(byte(c.open));
            w.put(byte(c.north));
            w.put_int(health);
            w.put_int(barricade);
            w.put_int(sprite_id(
                if c.open {
                    c.closed_sprite
                } else {
                    c.open_sprite
                },
                sprites,
            ));
        }
        ObjectKind::IsoLightSwitch => {
            let ls = match &s.class {
                ClassSave::LightSwitch(ls) => ls.clone(),
                ClassSave::None => super::chunk_save::LightSwitchSave {
                    room_id,
                    ..Default::default()
                },
                _ => return Err("light switch's saved class is incompatible".into()),
            };
            w.put(byte(ls.light_room));
            w.put_long(ls.room_id);
            w.put(byte(ls.activated));
            w.put(byte(ls.can_be_modified));
            if ls.can_be_modified {
                w.put(byte(ls.use_battery));
                w.put(byte(ls.has_battery));
                w.put(byte(ls.bulb_item.is_some()));
                if ls.bulb_item.is_some() {
                    write_string(w, ls.bulb_item.as_deref());
                }
                w.put_float(ls.power);
                w.put_float(ls.delta);
                for c in ls.primary {
                    w.put_float(c);
                }
            }
            w.put_long(ls.last_minute_stamp);
            w.put_int(ls.bulb_burn_minutes);
        }
        ObjectKind::IsoStove => {
            let (on, timer, temp, first, broken) = match &s.class {
                ClassSave::Stove {
                    activated,
                    seconds_timer,
                    max_temperature,
                    first_turn_on,
                    broken,
                } => (
                    *activated,
                    *seconds_timer,
                    *max_temperature,
                    *first_turn_on,
                    *broken,
                ),
                // IsoStove.addToWorld: setActivated(false) gave it its first maximum temperature
                ClassSave::None => {
                    let ty = match s.containers.first() {
                        Some(c) => Some(c.r#type.as_str()),
                        None => obj.containers.first().map(|c| c.type_name.as_str()),
                    };
                    match ty {
                        Some("microwave") => (false, -1, 100.0, false, false),
                        Some("stove" | "toaster" | "coffeemaker") => {
                            (false, -1, 200.0, false, false)
                        }
                        Some(_) => (false, -1, 0.0, false, false),
                        None => (false, -1, 0.0, true, false),
                    }
                }
                _ => return Err("stove saved class is incompatible".into()),
            };
            w.put(byte(on));
            w.put_int(timer);
            w.put_float(temp);
            w.put(byte(first));
            w.put(byte(broken));
        }
        // zombie.iso.objects.IsoFire.save
        ObjectKind::IsoFire => match &s.class {
            ClassSave::Fire(f) => f.save(w),
            _ => return Err("fire saved class is incompatible".into()),
        },
        // zombie.iso.objects.IsoGenerator.save
        ObjectKind::IsoGenerator => {
            let v = match &s.class {
                ClassSave::Generator(v) => *v,
                ClassSave::None => super::chunk_save::GeneratorSave::default(),
                _ => return Err("generator saved class is incompatible".into()),
            };
            w.put(byte(v.connected));
            w.put(byte(v.activated));
            w.put_float(v.fuel);
            w.put_int(v.condition);
            w.put_int(v.last_hour);
        }
        ObjectKind::IsoTrap => match &s.class {
            ClassSave::Trap(v) => v.save(w),
            _ => return Err("trap saved class is incompatible".into()),
        },
        ObjectKind::IsoCarBatteryCharger => match &s.class {
            ClassSave::Charger(v) => v.save(w),
            _ => return Err("charger saved class is incompatible".into()),
        },
        // zombie.iso.objects.IsoCompost.save
        ObjectKind::IsoCompost => {
            let (compost, last, health, max) = match &s.class {
                ClassSave::Compost {
                    compost,
                    last_updated,
                    health,
                    max_health,
                } => (*compost, *last_updated, *health, *max_health),
                ClassSave::None => (0.0, -1.0, 100, 100),
                _ => return Err("compost saved class is incompatible".into()),
            };
            w.put_float(compost);
            w.put_float(last);
            w.put_int(health);
            w.put_int(max);
        }
        ObjectKind::IsoFireplace => {
            let (fuel, lit, time, extinguished) = match &s.class {
                ClassSave::Fireplace {
                    fuel_amount_minutes,
                    lit,
                    last_update_time,
                    minutes_since_extinguished,
                } => (
                    *fuel_amount_minutes,
                    *lit,
                    *last_update_time,
                    *minutes_since_extinguished,
                ),
                ClassSave::None => (0, false, 0.0, 0),
                _ => return Err("fireplace saved class is incompatible".into()),
            };
            w.put_int(fuel);
            w.put(byte(lit));
            w.put_float(time);
            w.put_int(extinguished);
        }
        ObjectKind::IsoBarbecue {
            has_propane_tank,
            fuel_amount_minutes,
        } => {
            let (lit, time, ext, normal, no_tank) = match &s.class {
                ClassSave::Barbecue {
                    lit,
                    last_update_time,
                    minutes_since_extinguished,
                    normal,
                    no_tank,
                } => (
                    *lit,
                    *last_update_time,
                    *minutes_since_extinguished,
                    *normal,
                    *no_tank,
                ),
                ClassSave::None => (false, 0.0, 0, None, None),
                _ => return Err("barbecue saved class is incompatible".into()),
            };
            w.put(byte(*has_propane_tank));
            w.put_int(*fuel_amount_minutes);
            w.put(byte(lit));
            w.put_float(time);
            w.put_int(ext);
            optional_sprite(w, normal, sprites);
            optional_sprite(w, no_tank, sprites);
        }
        ObjectKind::IsoClothingWasher => {
            let (on, time) = match &s.class {
                ClassSave::Washer {
                    activated,
                    last_update,
                } => (*activated, *last_update),
                ClassSave::None => (false, 0.0),
                _ => return Err("washer saved class is incompatible".into()),
            };
            w.put(byte(on));
            w.put_float(time);
        }
        ObjectKind::IsoClothingDryer => {
            let on = match &s.class {
                ClassSave::Dryer { activated } => *activated,
                ClassSave::None => false,
                _ => return Err("dryer saved class is incompatible".into()),
            };
            w.put(byte(on));
        }
        ObjectKind::IsoCombinationWasherDryer => {
            let (dryer, wa, wt, da) = match &s.class {
                ClassSave::WasherDryer {
                    dryer,
                    washer_activated,
                    washer_last_update,
                    dryer_activated,
                } => (
                    *dryer,
                    *washer_activated,
                    *washer_last_update,
                    *dryer_activated,
                ),
                ClassSave::None => (false, false, 0.0, false),
                _ => return Err("combined washer/dryer saved class is incompatible".into()),
            };
            w.put(byte(dryer));
            w.put(byte(wa));
            w.put_float(wt);
            w.put(byte(da));
        }
        ObjectKind::IsoRadio | ObjectKind::IsoTelevision => {
            // zombie.iso.objects.IsoWaveSignal.save
            match &s.class {
                ClassSave::WaveSignal(Some(d)) => {
                    w.put(1);
                    d.save(w);
                }
                ClassSave::None | ClassSave::WaveSignal(None) => w.put(0),
                _ => return Err("radio saved class is incompatible".into()),
            }
        }
        // written above, in their own formats
        ObjectKind::IsoBarricade(_) | ObjectKind::IsoWorldInventoryObject => {}
    }
    Ok(())
}

fn write_square(
    w: &mut ByteBufferWriter,
    sq: &IsoGridSquare,
    sprites: &IsoSpriteManager,
    dictionary: Option<&DictionaryData>,
) -> Result<(), String> {
    let empty = SquareSave::default();
    let s = sq.save.as_deref().unwrap_or(&empty);
    if s.world_objects.iter().any(|&i| i >= sq.objects.len()) {
        return Err("stale saved world-object ordinal".into());
    }
    let mut erosion = Vec::new();
    if let Some(e) = &sq.erosion {
        e.save(&mut erosion);
    } else {
        s.erosion.save(&mut erosion);
    }
    w.put_bytes(&erosion);
    let mut head = BitHeaderWrite::alloc_write(HeaderSize::Byte, w);
    if !sq.objects.is_empty() {
        head.add_flags(1);
        match sq.objects.len() {
            2 => head.add_flags(2),
            3 => head.add_flags(4),
            n if n >= 4 => {
                head.add_flags(8);
                w.put_short(as_short(n, "square object count")?);
            }
            _ => {}
        }
        for (index, obj) in sq.objects.iter().enumerate() {
            let in_world = s.world_objects.contains(&index);
            w.put(((u8::from(obj.special) * 2) | (u8::from(in_world) * 4)) as i8);
            write_object(w, obj, sprites, dictionary, sq.room_id)?;
        }
    }
    if sq.is_overlay_done() {
        head.add_flags(16);
    }
    if sq.have_roof {
        head.add_flags(32);
    }
    // IsoGridSquare.save always reserves a nested byte BitHeader and rewinds if empty.
    let mut extra = BitHeaderWrite::alloc_write(HeaderSize::Byte, w);
    if !s.static_moving_objects.is_empty() {
        extra.add_flags(1);
        w.put_short(as_short(s.static_moving_objects.len(), "bodies")?);
        for body in &s.static_moving_objects {
            body.save(w)?;
        }
    }
    if let Some(table) = s.mod_data.as_ref().filter(|t| !t.entries.is_empty()) {
        extra.add_flags(2);
        table.save(w);
    }
    if s.burnt_out {
        extra.add_flags(4);
    }
    if let Some((x, y, z)) = s.trap_position.filter(|p| p.0 > 0) {
        extra.add_flags(8);
        w.put_int(x);
        w.put_int(y);
        w.put_int(z);
    }
    if s.have_sheet_rope {
        extra.add_flags(16);
    }
    if extra.equals(0) {
        w.set_position(extra.start_position())?;
    } else {
        head.add_flags(64);
        extra.write(w)?;
    }
    w.put(s.vis);
    head.write(w)?;
    Ok(())
}

impl IsoChunk {
    /// zombie.iso.IsoChunk.Save(ByteBuffer, CRC32, boolean): native v249 map chunk data.
    /// No in-memory state is mutated. Unsupported game data aborts the entire save.
    pub fn save_to_buffer(
        &self,
        sprites: &IsoSpriteManager,
        dictionary: Option<&DictionaryData>,
    ) -> Result<Vec<u8>, String> {
        let empty = ChunkSave::default();
        let s = self.save.as_deref().unwrap_or(&empty);
        let mut w = ByteBufferWriter::new();
        w.put(0);
        w.put_int(WORLD_VERSION);
        w.put_int(0);
        w.put_long(-1);
        w.put(byte(s.blending_done_full));
        w.put(flags(s.blending_modified));
        w.put(byte(s.blending_done_partial));
        if s.blending_modified != [false; 4] && s.blending_done_partial {
            for d in s.blending_depth {
                w.put(d);
            }
        }
        w.put(byte(s.attachments_done_full));
        w.put(flags(s.attachments_state));
        if let Some(partial) = &s.attachments_partial {
            w.put_short(as_short(partial.len(), "attachmentsPartial")?);
            for (x, y, z) in partial {
                w.put_int(*x);
                w.put_int(*y);
                w.put_int(*z);
            }
        } else {
            w.put_short(0);
        }
        // only the last 1000 splats
        let blood = &s.floor_blood_splats[s.floor_blood_splats.len().saturating_sub(1000)..];
        let levels = w.position();
        w.put_int(self.get_max_level());
        w.put_int(self.get_min_level());
        w.put_int(i32::try_from(blood.len()).map_err(|_| "floor blood count exceeds int")?);
        for blood in blood {
            // Original IsoFloorBloodSplat.save: floor(x / 8 * 255), clamped to byte.
            for value in [blood.x, blood.y, blood.z] {
                if !value.is_finite() {
                    return Err("nonfinite floor blood location".into());
                }
                w.put((value / 8.0 * 255.0).floor().clamp(0., 255.) as u8 as i8);
            }
            w.put(i8::try_from(blood.r#type).map_err(|_| "floor blood type exceeds byte")?);
            w.put_float(blood.world_age);
            w.put(i8::try_from(blood.index).map_err(|_| "floor blood index exceeds byte")?);
        }
        let mut min_written = i32::MAX;
        let mut max_written = i32::MIN;
        for x in 0..8 {
            for y in 0..8 {
                let at = w.position();
                w.put_long(0);
                let mut mask = 0u64;
                for z in self.get_min_level()..=self.get_max_level() {
                    if let Some(sq) = self.get_grid_square(x, y, z) {
                        if !sq.objects.is_empty() || z == 0 {
                            if !(-32..=31).contains(&z) {
                                return Err(format!("square z={z} out of save range"));
                            }
                            min_written = min_written.min(z);
                            max_written = max_written.max(z);
                            mask |= 1u64 << (z + 32);
                            write_square(&mut w, sq, sprites, dictionary)?;
                        }
                    }
                }
                let end = w.position();
                w.set_position(at)?;
                w.put_long(mask as i64);
                w.set_position(end)?;
            }
        }
        if min_written <= max_written {
            let end = w.position();
            w.set_position(levels)?;
            w.put_int(max_written);
            w.put_int(min_written);
            w.set_position(end)?;
        }
        let mut erosion = Vec::new();
        // Java always serializes IsoChunk.getErosionData(), not the stale
        // snapshot retained by the Rust save reader.
        self.erosion.save(&mut erosion);
        w.put_bytes(&erosion);
        if let Some(generators) = &s.generators_touching_this_chunk {
            w.put_short(as_short(generators.len(), "generatorsTouchingThisChunk")?);
            for (x, y, z) in generators {
                w.put_int(*x);
                w.put_int(*y);
                w.put(*z as i8);
            }
        } else {
            w.put_short(0);
        }
        w.put_short(0); // no saved vehicles in Rust model
        w.put_int(s.loot_respawn_hour);
        w.put_short(as_short(
            s.spawned_rooms.len().min(i16::MAX as usize),
            "spawnedRooms",
        )?);
        for id in s.spawned_rooms.iter().take(i16::MAX as usize) {
            w.put_long(*id);
        }
        let end = w.position();
        let crc = java::crc32(w.bytes_from(17));
        w.set_position(5)?;
        w.put_int(i32::try_from(end).map_err(|_| "chunk save exceeds Java i32 length")?);
        w.put_long(i64::from(crc));
        w.set_position(end)?;
        Ok(w.bytes().to_vec())
    }

    /// IsoChunk.SafeWrite: write a single native chunk under save/map/<wx>/<wy>.bin.
    /// A same-directory temporary file is flushed and atomically renamed after success.
    pub fn save_to_disk(
        &self,
        save_dir: &Path,
        sprites: &IsoSpriteManager,
        dictionary: Option<&DictionaryData>,
    ) -> Result<(), String> {
        let data = self.save_to_buffer(sprites, dictionary)?;
        Self::save_bytes_to_disk(save_dir, self.wx, self.wy, &data)
    }

    /// Serialize all chunks first; then atomically create each individual chunk file.
    /// The caller owns recovery/coordination across multiple chunk files.
    pub fn save_bytes_to_disk(
        save_dir: &Path,
        wx: i32,
        wy: i32,
        data: &[u8],
    ) -> Result<(), String> {
        let dir = save_dir.join("map").join(wx.to_string());
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(format!("{wy}.bin"));
        // Refuse overwriting an existing player's chunk. The importer only calls this
        // for freshly generated coordinates, but concurrent writers must be excluded too.
        if path.exists() {
            return Err(format!(
                "{} already exists; not overwriting",
                path.display()
            ));
        }
        let temp = dir.join(format!("{wy}.bin.deadoxide-tmp-{}", std::process::id()));
        let written = (|| -> Result<(), String> {
            Self::write_temp(&temp, data)?;
            // Do not clobber an existing file even if it appeared while serialization ran.
            fs::hard_link(&temp, &path)
                .map_err(|e| format!("{} -> {}: {e}", temp.display(), path.display()))?;
            fs::remove_file(&temp).map_err(|e| format!("{}: {e}", temp.display()))
        })();
        if written.is_err() {
            let _ = fs::remove_file(&temp);
        }
        written
    }

    /// The bytes the port writes over the file of a chunk it read, or why that could lose something: the file is of a
    /// version whose kept item bytes the present one reads differently (249 to 252 are read alike:
    /// `InventoryItem.load` 252 adds flag 2, which the versions before never set), it is damaged, the port did not
    /// read all of it, or it holds something the port does not write. The oracle case `chunkresave` checks that the
    /// original reads these bytes as it reads the file.
    pub fn writes_back(
        &self,
        sprites: &IsoSpriteManager,
        dictionary: Option<&DictionaryData>,
    ) -> Result<Vec<u8>, String> {
        let Some(s) = self.save.as_ref() else {
            return Err("not written back: it was not read from a save".into());
        };
        if s.world_version < 249 {
            return Err(format!(
                "not written back: it is of world version {}",
                s.world_version
            ));
        }
        if s.length_mismatch || s.crc_mismatch || s.unread != 0 {
            return Err("not written back: its file is damaged or not read to its end".into());
        }
        self.save_to_buffer(sprites, dictionary)
            .map_err(|e| format!("not written back: {e}"))
    }

    /// IsoChunk.SafeWrite of a chunk that was written before: replaces its file. Only for a chunk the running session
    /// made or `writes_back`; `save_bytes_to_disk` keeps refusing everything else.
    pub fn rewrite_chunk(save_dir: &Path, wx: i32, wy: i32, data: &[u8]) -> Result<(), String> {
        let dir = save_dir.join("map").join(wx.to_string());
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(format!("{wy}.bin"));
        let temp = dir.join(format!("{wy}.bin.deadoxide-tmp-{}", std::process::id()));
        let written = Self::write_temp(&temp, data).and_then(|()| {
            fs::rename(&temp, &path)
                .map_err(|e| format!("{} -> {}: {e}", temp.display(), path.display()))
        });
        if written.is_err() {
            let _ = fs::remove_file(&temp);
        }
        written
    }

    fn write_temp(temp: &Path, data: &[u8]) -> Result<(), String> {
        let mut file =
            fs::File::create_new(temp).map_err(|e| format!("{}: {e}", temp.display()))?;
        file.write_all(data)
            .and_then(|()| file.sync_all())
            .map_err(|e| format!("{}: {e}", temp.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::chunk_save::SaveLoadContext;
    use super::*;
    use crate::java_nio::ByteBuffer;
    use crate::zombie::core::random::rand_abstract::RandAbstract;
    use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
    use crate::zombie::inventory::inventory_item::{ItemFactory, ItemTemplate};
    use crate::zombie::iso::iso_grid_square::IsoGridSquare;
    use crate::zombie::iso::iso_meta_grid::IsoMetaGrid;
    use crate::zombie::iso::iso_object::{IsoDoor, IsoThumpable};
    use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};

    struct NoItems;
    impl ItemFactory for NoItems {
        fn create_item(&self, _: i16) -> Option<ItemTemplate> {
            None
        }
        fn is_obsolete(&self, _: &str) -> bool {
            false
        }
        fn media_data_from_index(&self, _: i16) -> Option<String> {
            None
        }
    }

    fn read_native_object(bytes: &[u8], sprites: &mut IsoSpriteManager) -> IsoObject {
        let dictionary = DictionaryData {
            version: WORLD_VERSION,
            next_info_id: 0,
            next_object_name_id: 0,
            next_sprite_name_id: 0,
            mod_ids: vec![],
            modules: vec![],
            items: Default::default(),
            item_types: Default::default(),
            entities: Default::default(),
            entity_types: Default::default(),
            object_names: Default::default(),
            object_ids: Default::default(),
            sprite_names: Default::default(),
            sprite_ids: Default::default(),
            string_registers: vec![],
            script_registers: vec![],
        };
        let mut grid = IsoMetaGrid::default();
        let mut rand = RandAbstract::new(java::Random::new(0));
        let alias = TilePropertyAliasMap::default();
        let mut ctx = SaveLoadContext {
            sprites,
            alias: &alias,
            dictionary: &dictionary,
            items: &NoItems,
            meta_grid: &mut grid,
            rand: &mut rand,
            has_lot_header: false,
        };
        let mut b = ByteBuffer::wrap(bytes);
        let kind = IsoObject::factory_from_file_input(&mut b)
            .expect("factory")
            .expect("object");
        let mut obj = IsoObject::new(kind, None);
        obj.load(&mut b, WORLD_VERSION, &mut ctx, None)
            .expect("native object load");
        assert_eq!(b.remaining(), 0);
        obj
    }

    #[test]
    fn native_keyed_door_roundtrip() {
        let mut sprites = IsoSpriteManager::new();
        let mut obj = IsoObject::new(
            ObjectKind::IsoDoor(IsoDoor {
                key_id: 123456,
                north: true,
                locked: true,
                locked_by_key: true,
                ..Default::default()
            }),
            None,
        );
        obj.outline_on_mouseover = true;
        let mut w = ByteBufferWriter::new();
        write_object(&mut w, &obj, &sprites, None, -1).expect("native door");
        // Java IsoObject.save then IsoDoor.save: base key and class key are both current.
        assert_eq!(
            w.bytes(),
            &[
                1, 17, 255, 255, 255, 255, 96, 0, 16, 0, 1, 226, 64, 0, 1, 1, 0, 0, 1, 244, 0, 0,
                1, 244, 255, 255, 255, 255, 255, 255, 255, 255, 0, 1, 226, 64, 1, 0
            ]
        );
        let loaded = read_native_object(w.bytes(), &mut sprites);
        assert_eq!(loaded.kind, obj.kind);
        let save = loaded.save.expect("metadata");
        assert_eq!(save.key_id, 123456);
        assert!(matches!(save.class, ClassSave::Door { key_id: 123456, .. }));
    }

    /// IsoTrap.save, load: class id 19, then the fields in the original's order.
    #[test]
    fn trap_roundtrip() {
        use crate::zombie::iso::chunk_save::TrapSave;
        let mut sprites = IsoSpriteManager::new();
        let trap = TrapSave {
            sensor_range: 1,
            fire_starting_chance: 2,
            fire_starting_energy: 3,
            fire_range: 4,
            explosion_power: 5,
            explosion_range: 6,
            explosion_duration: 7,
            explosion_start_time: 8.5,
            smoke_range: 9,
            noise_range: 10,
            noise_duration: 11,
            noise_start_time: 12.5,
            extra_damage: 13.5,
            remote_control_id: 14,
            timer_before_explosion: 15,
            count_down_sound: Some("Tick".into()),
            explosion_sound: Some("feedback".into()),
            ..TrapSave::default()
        };
        let mut obj = IsoObject::new(ObjectKind::IsoTrap, None);
        obj.save = Some(Box::new(ObjectSave {
            class: ClassSave::Trap(Box::new(trap.clone())),
            ..Default::default()
        }));
        let mut w = ByteBufferWriter::new();
        write_object(&mut w, &obj, &sprites, None, -1).expect("trap");
        assert_eq!(w.bytes()[..2], [1, 19]);
        let tail: Vec<u8> = (1..=7i32).flat_map(i32::to_be_bytes).collect();
        assert!(w.bytes().windows(tail.len()).any(|v| v == tail));
        let loaded = read_native_object(w.bytes(), &mut sprites);
        assert_eq!(loaded.kind, ObjectKind::IsoTrap);
        // the old name of the noise trap's sound is renamed by the load
        let renamed = TrapSave {
            explosion_sound: Some("NoiseTrapExplosion".into()),
            ..trap
        };
        let class = loaded.save.expect("saved part").class;
        assert_eq!(class, ClassSave::Trap(Box::new(renamed)));
    }

    #[test]
    fn native_custom_lock_roundtrip() {
        use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, LuaValue};
        let mut sprites = IsoSpriteManager::new();
        let mut obj = IsoObject::new(
            ObjectKind::IsoDoor(IsoDoor {
                key_id: 54321,
                locked: true,
                locked_by_key: true,
                ..Default::default()
            }),
            None,
        );
        let mut table = KahluaTable::default();
        table.rawset(
            LuaValue::String("CustomLock".into()),
            LuaValue::Boolean(true),
        );
        obj.save = Some(Box::new(ObjectSave {
            key_id: 54321,
            mod_data: Some(table.clone()),
            ..Default::default()
        }));
        let mut w = ByteBufferWriter::new();
        write_object(&mut w, &obj, &sprites, None, -1).expect("native custom lock");
        let loaded = read_native_object(w.bytes(), &mut sprites);
        assert_eq!(loaded.kind, obj.kind);
        assert_eq!(loaded.save.unwrap().mod_data, Some(table));
    }

    #[test]
    fn native_thumpable_roundtrip() {
        let mut sprites = IsoSpriteManager::new();
        let t = IsoThumpable {
            north: true,
            locked: true,
            is_door: true,
            max_health: 800,
            health: 650,
            key_id: 123456,
            locked_by_key: true,
            ..Default::default()
        };
        let mut obj = IsoObject::new(ObjectKind::IsoThumpable(Box::new(t)), None);
        obj.outline_on_mouseover = true;
        let mut w = ByteBufferWriter::new();
        write_object(&mut w, &obj, &sprites, None, -1).expect("native thumpable");
        // Java's omission check misspells the default sound, so the sound is serialized too.
        let mut expected_bytes = vec![
            1, 18, 255, 255, 255, 255, 96, 0, 16, 0, 1, 226, 64, 0, 0, 0, 70, 1, 0, 2, 30, 0, 0, 3,
            32, 0, 0, 2, 138, 0, 1, 226, 64, 0, 18,
        ];
        expected_bytes.extend_from_slice(b"ZombieThumpGeneric");
        assert_eq!(w.bytes(), expected_bytes.as_slice());
        let loaded = read_native_object(w.bytes(), &mut sprites);
        assert_eq!(loaded.kind, obj.kind);
        assert_eq!(loaded.save.expect("metadata").key_id, 123456);
    }

    #[test]
    fn native_barricade_roundtrip() {
        use crate::zombie::iso::{iso_directions::IsoDirections as D, iso_object::IsoBarricade};
        let mut sprites = IsoSpriteManager::new();
        for (direction, plank_health, metal_health, metal_bar_health, name, expected) in [
            (
                D::N,
                [1000, 750, 0, 0],
                0,
                0,
                "carpentry_01_11",
                [1u8, 27, 0, 4, 3, 232, 2, 238, 0, 0, 0, 0, 0, 0, 0, 0],
            ),
            (
                D::W,
                [0; 4],
                2500,
                0,
                "constructedobjects_01_26",
                [1, 27, 2, 4, 0, 0, 0, 0, 0, 0, 0, 0, 9, 196, 0, 0],
            ),
            (
                D::E,
                [0; 4],
                0,
                3000,
                "constructedobjects_01_52",
                [1, 27, 6, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 11, 184],
            ),
        ] {
            let sprite = sprites.add_sprite_with_id(name, 2000 + direction as i32);
            sprites.sprite_mut(sprite).name = Some(name.into());
            let obj = IsoObject::new(
                ObjectKind::IsoBarricade(IsoBarricade {
                    direction,
                    plank_health,
                    metal_health,
                    metal_bar_health,
                }),
                Some(sprite),
            );
            let mut w = ByteBufferWriter::new();
            write_object(&mut w, &obj, &sprites, None, -1).unwrap();
            assert_eq!(w.bytes(), &expected);
            let restored = read_native_object(w.bytes(), &mut sprites);
            assert_eq!(restored.kind, obj.kind);
            assert_eq!(restored.sprite, obj.sprite);
        }
    }

    /// A house with a mannequin or a jukebox used to close the game when its new chunk was saved.
    #[test]
    fn mannequin_and_jukebox_made_from_the_map_survive_a_save() {
        let mut sprites = IsoSpriteManager::new();
        for kind in [ObjectKind::IsoMannequin, ObjectKind::IsoJukebox] {
            let bytes = native_object_record(&IsoObject::new(kind.clone(), None), &sprites, None)
                .expect("writer");
            let restored = read_native_object(&bytes, &mut sprites);
            assert_eq!(restored.kind, kind);
            let class = restored.save.as_ref().map(|s| &s.class);
            assert_eq!(
                matches!(class, Some(ClassSave::Mannequin(m)) if !m.init),
                kind == ObjectKind::IsoMannequin
            );
        }
    }

    #[test]
    fn native_container_bytes_preserved_and_metadata_checked() {
        use crate::zombie::inventory::item_container::ItemContainer;
        let mut raw = ByteBufferWriter::new();
        crate::java_nio::write_string(&mut raw, Some("crate"));
        raw.put(1);
        raw.put_short(0);
        raw.put(0);
        raw.put_int(50);
        let mut c = ItemContainer {
            r#type: "crate".into(),
            explored: true,
            capacity: 50,
            raw: raw.bytes().to_vec(),
            ..Default::default()
        };
        let mut out = ByteBufferWriter::new();
        write_saved_container(&mut out, &c).unwrap();
        assert_eq!(out.bytes(), raw.bytes());
        c.capacity = 49;
        assert!(write_saved_container(&mut ByteBufferWriter::new(), &c).is_err());
        c.capacity = 50;
        c.raw.push(0);
        assert!(write_saved_container(&mut ByteBufferWriter::new(), &c).is_err());
    }

    #[test]
    fn native_world_version_and_crc() {
        let sprites = IsoSpriteManager::new();
        let mut chunk = IsoChunk::new(20, 30);
        let mut square = IsoGridSquare::new(160, 240, 0);
        square
            .objects
            .push(IsoObject::new(ObjectKind::IsoObject, None));
        chunk.set_square(0, 0, 0, Some(square));
        let bytes = chunk.save_to_buffer(&sprites, None).expect("native chunk");
        let mut b = ByteBuffer::wrap(&bytes);
        assert_eq!(b.get().expect("debug"), 0);
        assert_eq!(b.get_int().expect("world version"), WORLD_VERSION);
        assert_eq!(b.get_int().expect("length") as usize, bytes.len());
        assert_eq!(
            b.get_long().expect("CRC"),
            i64::from(java::crc32(&bytes[17..]))
        );
    }

    #[test]
    fn unsupported_object_does_not_write_partial_file() {
        let sprites = IsoSpriteManager::new();
        let mut chunk = IsoChunk::new(1, 1);
        let mut sq = IsoGridSquare::new(8, 8, 0);
        sq.objects
            .push(IsoObject::new(ObjectKind::IsoWorldInventoryObject, None));
        chunk.set_square(0, 0, 0, Some(sq));
        assert!(chunk.save_to_buffer(&sprites, None).is_err());
    }
}
