//! zombie.inventory.types.AnimalInventoryItem: the animal a `Base.Animal` holds. The live animals own it while the
//! session has the item; its bytes go back into the item as it is saved.
//!
//! NOT PORTED: the rows of its tooltip.
use std::rc::Rc;

use super::super::crafting::item_ops::write;
use super::super::exposed_game::texture_object;
use super::super::exposed_inventory_item::item_arg;
use super::super::exposed_methods::{npe, ret, want_args};
use super::super::exposer::{Fail, Imp, JavaStatics};
use super::super::item_place::{container_of, id_of, item_of, read_item, remove};
use super::animal::get_text;
use super::{now_millis, object, on_all, on_animal, with_live};
use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::characters::animals::iso_animal::IsoAnimal;
use crate::zombie::characters::animals::live::ground::{Effect, Key, Square};
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::iso::chunk_save::WORLD_VERSION;

const ITEM: &str = "zombie.inventory.types.AnimalInventoryItem";

type Item = Rc<dyn Userdata>;

/// Texture.getSharedTexture as a Lua value
pub fn texture(s: &Rc<JavaStatics>, name: &str) -> Result<Object, Fail> {
    let Some(client) = s.state.client.borrow().clone() else {
        return Ok(Object::Nil);
    };
    let t = client
        .textures
        .borrow_mut()
        .get_shared_texture(&client.fs, Some(name));
    Ok(t.map_or(Object::Nil, |t| texture_object(s, &t)))
}

/// The item that holds the animal with that `animalId`
pub fn item_of_animal(s: &Rc<JavaStatics>, animal_id: i32) -> Option<Item> {
    let all = s.state.live_animals.in_items.borrow();
    // called from inside an animal's own update too, when the animals are lent out: the id is kept beside the key
    let found = all.values().find(|h| h.animal_id == animal_id);
    found.map(|h| h.item.clone())
}

/// What the session keeps of an AnimalInventoryItem
#[derive(Clone)]
pub struct Held {
    pub item: Item,
    pub key: Key,
    pub animal_id: i32,
}

/// zombie.inventory.types.AnimalInventoryItem.initAnimalData
fn init_animal_data(s: &Rc<JavaStatics>, u: &Item, key: Key) -> Result<(), Fail> {
    let (name, breed, kind, weight, icon) = on_animal(s, key, |a| {
        let a = &a.animal;
        (
            a.custom_name.clone().filter(|n| !n.is_empty()),
            a.data.breed.name.clone(),
            a.kind.clone(),
            a.adef.base_encumbrance * a.data.size,
            a.get_inventory_icon_texture_name().map(str::to_string),
        )
    })?;
    let name = match name {
        Some(name) => name,
        None => {
            let breed = breed.as_deref().unwrap_or("null");
            let kind = kind.as_deref().unwrap_or("null");
            let breed = get_text(s, &format!("IGUI_Breed_{breed}"))?;
            format!(
                "{breed} {}",
                get_text(s, &format!("IGUI_AnimalType_{kind}"))?
            )
        }
    };
    write(u, |i| {
        i.name = Some(name);
        // setWeight and setActualWeight: the item's own weight, which this port keeps as a custom one
        i.custom_weight = Some(if weight < 0.0 { 0.0 } else { weight });
        if let Some(icon) = icon.filter(|i| !i.is_empty()) {
            i.texture = Some(icon);
        }
    })?;
    on_all(s, |live| {
        let mother = live.get(key).and_then(|a| a.mother);
        let mother = mother.and_then(|m| live.get(m)).map(|m| m.animal.animal_id);
        if let (Some(id), Some(a)) = (mother, live.get_mut(key)) {
            a.animal.attach_back_to_mother = id;
        }
    })
}

/// zombie.inventory.types.AnimalInventoryItem.setAnimal
pub fn set_animal(s: &Rc<JavaStatics>, u: &Item, key: Key) -> Result<(), Fail> {
    if !read_item(u, |i| Ok(matches!(i.kind, ItemKind::Animal(_))))? {
        return Err(npe());
    }
    let id = id_of(u)?;
    let animal_id = on_animal(s, key, |a| {
        a.animal.item_id = id;
        a.animal.animal_id
    })?;
    init_animal_data(s, u, key)?;
    let held = Held {
        item: u.clone(),
        key,
        animal_id,
    };
    s.state.live_animals.in_items.borrow_mut().insert(id, held);
    store(s, u, key)
}

/// The end of AnimalInventoryItem.save: the animal's bytes in the item
fn store(s: &Rc<JavaStatics>, u: &Item, key: Key) -> Result<(), Fail> {
    let table = super::mod_data(s, key)?;
    let now = now_millis(s);
    let bytes = on_animal(s, key, |a| {
        a.animal.mod_data = super::super::exposed_global_objects::saved_table(&table, None);
        let mut w = ByteBufferWriter::new();
        a.animal.save(&mut w, false, now);
        w.bytes().to_vec()
    })?;
    write(u, |i| i.kind = ItemKind::Animal(bytes))
}

/// `getAnimal()`: the live animal of the item, read from its bytes the first time
pub fn animal_in(s: &Rc<JavaStatics>, t: &mut KahluaThread, u: &Item) -> Result<Option<Key>, Fail> {
    let id = id_of(u)?;
    let known = s.state.live_animals.in_items.borrow().get(&id).cloned();
    if let Some(h) = known {
        return Ok(Some(h.key));
    }
    let bytes = read_item(u, |i| match &i.kind {
        ItemKind::Animal(b) => Ok(b.clone()),
        _ => Err(npe()),
    })?;
    if bytes.is_empty() {
        return Ok(None);
    }
    // AnimalInventoryItem.load. The item does not say which version wrote it: the session's own
    let key = with_live(s, t, |live, cx| {
        let mut b = ByteBuffer::wrap(&bytes);
        let env = cx.tick.env;
        let a = IsoAnimal::load(&mut b, WORLD_VERSION, cx.defs, &env, cx.rand)?;
        Ok(live.insert(a))
    })?;
    let item_id = on_animal(s, key, |a| a.animal.item_id)?;
    set_animal(s, u, key)?;
    // `load` leaves the saved itemId
    on_animal(s, key, |a| a.animal.item_id = item_id)?;
    Ok(Some(key))
}

/// Forgets what an item held; the animal is not touched
pub fn release(s: &Rc<JavaStatics>, u: &Item) -> Result<(), Fail> {
    s.state
        .live_animals
        .in_items
        .borrow_mut()
        .remove(&id_of(u)?);
    Ok(())
}

/// The AnimalInventoryItem branch of zombie.iso.IsoGridSquare.AddWorldInventoryItem
pub fn put_down(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    u: &Item,
    at: Square,
) -> Result<Key, Fail> {
    let old = animal_in(s, t, u)?.ok_or_else(npe)?;
    let key = with_live(s, t, |live, cx| {
        let from = live.get(old).ok_or("the animal is gone")?.animal.clone();
        let kind = from.kind.clone().unwrap_or_default();
        let breed = from.data.breed.name.as_deref();
        let env = cx.tick.env;
        let mut a = IsoAnimal::new_of_breed(at, &kind, breed, cx.defs, &env, cx.rand)?;
        a.copy_from(&from);
        let key = live.insert(a);
        live.add_to_world(key);
        if let Some(a) = live.get_mut(key) {
            a.attach_back_to_mother_timer = 10000.0;
            a.current = Some(at);
        }
        live.effects.push(Effect::BreedSound {
            animal: key,
            id: "put_down".into(),
        });
        let mut waits = Vec::new();
        for id in ["idle", "stressed"] {
            let sound = live
                .get(key)
                .and_then(|a| a.animal.data.breed.get_sound(Some(id)));
            if let Some(sound) = sound {
                let wait = cx.rand.next_range(sound.interval_min, sound.interval_max);
                waits.push((sound.sound_name.clone().unwrap_or_default(), wait));
            }
        }
        live.effects.push(Effect::VoiceWaits { animal: key, waits });
        // the one of the item is known no more
        live.delete(old);
        Ok(key)
    })?;
    release(s, u)?;
    Ok(key)
}

/// zombie.inventory.types.AnimalInventoryItem.update of the held animals
pub fn tick(s: &Rc<JavaStatics>, t: &mut KahluaThread, store_all: bool) -> Result<(), Fail> {
    let all: Vec<(i32, Held)> = {
        let held = s.state.live_animals.in_items.borrow();
        held.iter().map(|(k, v)| (*k, v.clone())).collect()
    };
    for (id, Held { item, key, .. }) in all {
        let c = item_of(&item).and_then(container_of);
        // on the ground or gone with its container
        let Ok(Some(c)) = c else { continue };
        let gone = with_live(s, t, |live, cx| {
            let Some(a) = live.get_mut(key) else {
                return Ok(true);
            };
            a.in_container = true;
            a.current = None;
            live.update(key, cx)?;
            Ok(live.get(key).is_none_or(|a| a.deleted))
        })?;
        if gone {
            // a grown one: `getContainer().Remove(item)`
            remove(s, t, &c, &item)?;
            s.state.live_animals.in_items.borrow_mut().remove(&id);
        } else if store_all {
            store(s, &item, key)?;
        }
    }
    Ok(())
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != ITEM {
        return None;
    }
    Some(match name {
        "getAnimal" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let key = animal_in(s, t, &item_arg(cf, 0)?)?;
            ret(cf, super::object_or_nil(s, key))
        },
        "setAnimal" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let key = super::animal::arg(cf, 1)?;
            set_animal(s, &item_arg(cf, 0)?, key)?;
            Ok(0)
        },
        "initAnimalData" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let key = animal_in(s, t, &u)?.ok_or_else(npe)?;
            init_animal_data(s, &u, key)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.inventory.ItemContainer.getAnimalInventoryItem
pub fn find_item(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    c: &Item,
    animal_id: i32,
) -> Result<Option<Item>, Fail> {
    for u in super::super::item_place::values_of(c)? {
        if !read_item(&u, |i| Ok(matches!(i.kind, ItemKind::Animal(_))))? {
            continue;
        }
        if let Some(key) = animal_in(s, t, &u)? {
            if on_animal(s, key, |a| a.animal.animal_id)? == animal_id {
                return Ok(Some(u));
            }
        }
    }
    Ok(None)
}

/// The Lua value of the animal an item holds, for the host
pub fn value(s: &Rc<JavaStatics>, t: &mut KahluaThread, u: &Item) -> Result<Object, Fail> {
    Ok(animal_in(s, t, u)?.map_or(Object::Nil, |k| object(s, k)))
}
