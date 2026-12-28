//! zombie.inventory.ItemSoundManager: the food that boils or fries, and the item that sounds while it is in use (the
//! propane lantern). An alarm clock rings in `appliances::update_alarm`.
use super::appliances::{food, temperature};
use super::container_items::{outermost_container, with_script_and_all, world_item};
use super::exposed_inventory_item::write_item;
use super::exposed_item_container::parent_object;
use super::exposed_player::IsoPlayerObject;
use super::exposer::{Fail, JavaStatics};
use super::item_fields::sound_by_id;
use super::item_place::{hand, item_of, read_item};
use super::item_wear::worn_values;
use crate::se::krka::kahlua::vm::object::Userdata;
use crate::zombie::audio::audio_system::{AudioSystem, EmitterId};
use crate::zombie::audio::fmod_parameter::SoundInstanceLimiter;
use crate::zombie::inventory::inventory_item::{ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{script_int, script_str};
use std::collections::BTreeMap;
use std::rc::Rc;

type Value = Rc<dyn Userdata>;

/// An item that sounds; `equipped`: `equippedAndActivatedSound` on the player's emitter
struct Sounding {
    item: Value,
    emitter: Option<EmitterId>,
    equipped: i64,
}

/// The emitter of a limiter group with its SoundLimiterParams: Food's `cookingSound` and `cookingParameter`
struct Group {
    emitter: EmitterId,
    sound: i64,
    parameter: i32,
}

#[derive(Default)]
pub struct ItemSounds {
    items: Vec<Sounding>,
    to_add: Vec<Value>,
    to_remove: Vec<Value>,
    to_stop: Vec<Sounding>,
    limiter: SoundInstanceLimiter<*const ()>,
    groups: BTreeMap<String, Group>,
}

fn key(item: &Value) -> *const () {
    Rc::as_ptr(item).cast()
}

/// zombie.inventory.ItemSoundManager.addItem
pub(super) fn add_item(s: &Rc<JavaStatics>, item: &Value) {
    let m = &mut *s.state.appliances.sounds.borrow_mut();
    if m.items.iter().any(|i| Rc::ptr_eq(&i.item, item)) {
        return;
    }
    m.to_remove.retain(|i| !Rc::ptr_eq(i, item));
    if let Some(i) = m.to_stop.iter().position(|i| Rc::ptr_eq(&i.item, item)) {
        m.items.push(m.to_stop.remove(i));
    } else if !m.to_add.iter().any(|i| Rc::ptr_eq(i, item)) {
        m.to_add.push(item.clone());
    }
}

/// zombie.inventory.ItemSoundManager.removeItem
fn remove_item(s: &Rc<JavaStatics>, item: &Value) {
    let m = &mut *s.state.appliances.sounds.borrow_mut();
    m.to_add.retain(|i| !Rc::ptr_eq(i, item));
    if m.items.iter().any(|i| Rc::ptr_eq(&i.item, item))
        && !m.to_remove.iter().any(|i| Rc::ptr_eq(i, item))
    {
        m.to_remove.push(item.clone());
    }
}

/// zombie.inventory.types.Food.shouldPlayCookingSound: the square of what it cooks in
pub(super) fn should_play_cooking_sound(
    s: &Rc<JavaStatics>,
    item: &Value,
) -> Result<Option<(i32, i32, i32)>, Fail> {
    if cooking_sound(s, item)?.is_none() {
        return Ok(None);
    }
    let Some(container) = outermost_container(item)? else {
        return Ok(None);
    };
    let Some(parent) = parent_object(&container) else {
        return Ok(None);
    };
    let hot = temperature(s, &container)? > 1.6;
    let cooks = hot && food(item, |f| f.is_cookable && !f.frozen && f.heat > 1.6)?;
    Ok(cooks.then_some(parent.at))
}

/// Food.getCookingSound, unless it is null or blank
fn cooking_sound(s: &Rc<JavaStatics>, item: &Value) -> Result<Option<String>, Fail> {
    with_script_and_all(s, item, |_, script, _| {
        let sound = script_str(script, "cookingSound");
        sound.filter(|v| !v.trim().is_empty()).map(str::to_string)
    })
}

/// `cookingTime > minutesToCook`
fn is_burning(s: &Rc<JavaStatics>, item: &Value) -> Result<bool, Fail> {
    let minutes = with_script_and_all(s, item, |_, i, _| script_int(i, "minutesToCook"))?;
    food(item, |f| f.cooking_time > minutes as f32)
}

/// Item.getSoundByID(SoundMapKey.EQUIPPED_AND_ACTIVATED)
fn equipped_sound(s: &Rc<JavaStatics>, item: &Value) -> Result<Option<String>, Fail> {
    with_script_and_all(s, item, |_, i, _| sound_by_id(i, "EquippedAndActivated"))
}

/// zombie.characters.IsoGameCharacter.updateEquippedItemSounds
fn update_equipped_items(s: &Rc<JavaStatics>, held: &[Value]) -> Result<(), Fail> {
    for item in held {
        // InventoryItem.updateEquippedAndActivatedSound()
        if equipped_sound(s, item)?.is_none() {
            continue;
        }
        let empty = read_item(item, |i| {
            Ok(i.item_type == ItemType::Drainable && i.uses <= 0)
        })?;
        let place = item_of(item)?.place();
        let on = write_item(&place, |i| {
            i.activated &= !empty;
            i.activated
        })?;
        if on {
            add_item(s, item);
        } else {
            remove_item(s, item);
        }
    }
    Ok(())
}

/// ItemSoundManager.getExistingContainer, or an item on the ground; false also for one whose chunk is gone
fn exists(item: &Value) -> bool {
    let inside = outermost_container(item).is_ok_and(|c| c.is_some());
    inside || world_item(item).is_ok_and(|o| o.is_some())
}

/// zombie.inventory.ItemSoundManager.update, after the player's updateEquippedItemSounds
pub(super) fn update(
    s: &Rc<JavaStatics>,
    player: Option<&Rc<IsoPlayerObject>>,
) -> Result<(), Fail> {
    let Some(audio) = s.state.audio.borrow().clone() else {
        return Ok(());
    };
    let mut held = Vec::new();
    if let Some(p) = player {
        held.extend(hand(p, true)?);
        held.extend(hand(p, false)?);
        held.extend(worn_values(p)?.into_iter().map(|w| w.1));
    }
    update_equipped_items(s, &held)?;

    let a = &mut *audio.system.borrow_mut();
    let character = audio.player.borrow();
    let stop_equipped = |a: &mut AudioSystem, sound: &mut i64| {
        if *sound != 0 {
            let sound = std::mem::take(sound);
            (character.emitter).each(a, |e, core| e.stop_or_trigger_sound(core, sound));
        }
    };
    {
        let m = &mut *s.state.appliances.sounds.borrow_mut();
        for i in m.to_stop.drain(..) {
            if let Some(id) = i.emitter {
                let (e, core) = a.emitter(id);
                e.stop_all(core);
                a.return_ownership_of_emitter(id);
            }
        }
        for item in m.to_add.drain(..) {
            let id = a.get_free_emitter();
            a.take_ownership_of_emitter(id);
            m.items.push(Sounding {
                item,
                emitter: Some(id),
                equipped: 0,
            });
        }
        for item in m.to_remove.drain(..) {
            if let Some(i) = m.items.iter().position(|i| Rc::ptr_eq(&i.item, &item)) {
                let mut i = m.items.remove(i);
                stop_equipped(a, &mut i.equipped);
                m.to_stop.push(i);
            }
        }
        m.limiter.start_frame();
    }
    let all: Vec<Value> = {
        let m = s.state.appliances.sounds.borrow();
        m.items.iter().map(|i| i.item.clone()).collect()
    };
    let mut cooking = Vec::new();
    for item in &all {
        if !exists(item) {
            remove_item(s, item);
            continue;
        }
        if read_item(item, |i| Ok(matches!(i.kind, ItemKind::Food(_))))? {
            // Food.registerWithSoundLimiter, getSoundLimiterGroupID
            let Some(sound) = cooking_sound(s, item)? else {
                continue;
            };
            let burning = is_burning(s, item)?;
            let group = format!("{sound}{}", if burning { "Burning" } else { "" });
            if let Some((x, y, z)) = should_play_cooking_sound(s, item)? {
                let at = [x as f32 + 0.5, y as f32 + 0.5, z as f32];
                let m = &mut *s.state.appliances.sounds.borrow_mut();
                m.limiter.register(key(item), &group, at);
                cooking.push((item, sound, burning, group, at));
            }
            continue;
        }
        // InventoryItem.updateEquippedAndActivatedSound(emitter)
        let on = held.iter().any(|h| Rc::ptr_eq(h, item)) && read_item(item, |i| Ok(i.activated))?;
        let name = equipped_sound(s, item)?;
        if !on {
            // its sound stops as it leaves the list
            remove_item(s, item);
            continue;
        }
        let m = &mut *s.state.appliances.sounds.borrow_mut();
        let i = m.items.iter_mut().find(|i| Rc::ptr_eq(&i.item, item));
        if let (Some(i), Some(name)) = (i, name) {
            if !character.emitter.is_playing(a, i.equipped) {
                stop_equipped(a, &mut i.equipped);
                i.equipped = character.emitter.play_sound(a, &name);
            }
        }
    }

    let m = &mut *s.state.appliances.sounds.borrow_mut();
    let active = m
        .limiter
        .active_groups(|at| a.closest_listener_distance_sq(at));
    for (item, sound, burning, group, [x, y, z]) in cooking {
        if !m.limiter.is_closest(&key(item), &group) {
            continue;
        }
        let g = m.groups.entry(group).or_insert_with(|| {
            let emitter = a.get_free_emitter();
            a.take_ownership_of_emitter(emitter);
            Group {
                emitter,
                sound: 0,
                parameter: -1,
            }
        });
        // Food.updateSound(emitter, params) of a food that should play: only those are in a group
        let (e, core) = a.emitter(g.emitter);
        e.set_pos(x, y, z);
        if !e.is_playing(g.sound) {
            g.sound = e.play_sound(core, &sound);
        }
        // Food.setCookingParameter
        let state = i32::from(burning);
        if state != g.parameter {
            g.parameter = state;
            e.set_parameter_value_by_name(core, g.sound, "CookingState", state as f32);
        }
        e.tick(core);
    }
    m.groups.retain(|name, g| {
        let keep = active.contains(name);
        if !keep {
            let (e, core) = a.emitter(g.emitter);
            e.stop_all(core);
            a.return_ownership_of_emitter(g.emitter);
        }
        keep
    });
    Ok(())
}

/// zombie.inventory.ItemSoundManager.Reset
pub(super) fn reset(s: &Rc<JavaStatics>) {
    let old = s.state.appliances.sounds.take();
    if let Some(audio) = s.state.audio.borrow().clone() {
        let a = &mut *audio.system.borrow_mut();
        let items = old.items.iter().chain(&old.to_stop);
        let all = items.filter_map(|i| i.emitter);
        for id in all.chain(old.groups.values().map(|g| g.emitter)) {
            let (e, core) = a.emitter(id);
            e.stop_all(core);
            a.return_ownership_of_emitter(id);
        }
    }
}
