//! A rolled container in the bytes `ItemContainer.save` writes, the form a loaded chunk's containers have
//! (`ItemContainer::raw`), so that map-made and saved containers reach the UI and the chunk file the same way.
//!
//! The roller keeps only what the rolls read of an item; the rest of the fields come from a live item of the same type made
//! by `runtime::World::create_item_for_load`. NOT PORTED, so different from the original's bytes: what an item's `OnCreate`
//! writes (names and mod data: the draws are made), an item's visual (tint, texture: drawn from the caller's world, not
//! from the fill's `OutfitRNG`), and the items the live runtime cannot make yet. Those are left out and named in `Skipped`.

use super::{LootContainer, LootItem};
use crate::java_nio::ByteBufferWriter;
use crate::zombie::inventory::runtime::item::{ContainerId, ItemId, Kind};
use crate::zombie::inventory::runtime::world::World;

/// The items left out of a container's bytes: full type and why.
pub type Skipped = Vec<(String, String)>;

/// The bytes of `ItemContainer.save` for a rolled container.
pub fn container_bytes(w: &mut World<'_>, c: &LootContainer) -> Result<(Vec<u8>, Skipped), String> {
    let mut skipped = Vec::new();
    let id = w.new_container(&c.type_name, c.capacity);
    fill(w, id, c, &mut skipped);
    let mut out = ByteBufferWriter::new();
    w.container_save(id, &mut out)?;
    Ok((out.bytes().to_vec(), skipped))
}

fn fill(w: &mut World<'_>, id: ContainerId, c: &LootContainer, skipped: &mut Skipped) {
    w.containers[id].explored = c.explored;
    for i in &c.items {
        match live_item(w, i, skipped) {
            Ok(item) => {
                w.items[item].container = Some(id);
                w.containers[id].items.push(item);
            }
            Err(why) => skipped.push((i.full_type.clone(), why)),
        }
    }
}

/// A live item with the state the rolls gave it, if its class can be saved.
fn live_item(w: &mut World<'_>, i: &LootItem, skipped: &mut Skipped) -> Result<ItemId, String> {
    let id = w
        .create_item_for_load(&i.full_type)?
        .ok_or("no such item script")?;
    let world_age_hours = w.game_time.get_world_age_hours() as f32;
    let it = &mut w.items[id];
    it.id = i.id;
    it.uses = i.uses;
    it.condition = i.condition;
    it.broken = i.condition <= 0;
    it.actual_weight = i.actual_weight;
    it.current_ammo_count = i.current_ammo;
    it.max_ammo = i.max_ammo;
    if i.sharpness.is_some() {
        it.sharpness = i.sharpness;
    }
    if let (Some(head), Some(condition)) = (&mut it.tool_head, i.head_condition) {
        head.condition = condition;
    }
    if let Some((name, print)) = &i.print {
        it.name = name.clone();
        let data = it.mod_data.get_or_insert_default();
        for (key, value) in print.mod_data() {
            data.rawset(key, value);
        }
    }
    if let Some(m) = i.media_index {
        it.recorded_media_index = m;
    }
    if let (Some(f), Some(state)) = (&mut it.firearm, &i.weapon) {
        f.contains_clip = state.contains_clip;
        f.round_chambered = state.round_chambered;
    }
    if i.weapon.as_ref().is_some_and(|s| !s.attachments.is_empty()) {
        return Err("a weapon with attachments".into());
    }
    if let Some((low, high)) = i.fluid_amount {
        let amount = it.fluid.as_ref().map(|f| f.amount());
        if !amount.is_some_and(|a| low <= a && a <= high) {
            return Err("a fluid amount".into());
        }
    }
    match &mut it.kind {
        Kind::Key { key_id, .. } => *key_id = i.key_id,
        Kind::AlarmClock(a) | Kind::AlarmClockClothing(_, a) => {
            if let Some(s) = &i.alarm {
                a.alarm_hour = s.hour;
                a.alarm_minutes = s.minute;
                a.alarm_set = s.set;
            }
        }
        Kind::Radio(_, device) => {
            if let Some(channel) = i.radio_channel {
                device.channel = channel;
            }
        }
        Kind::Food(f) => {
            let s = i.food.as_ref().ok_or("a food without its state")?;
            it.age = s.age;
            // Food.setAutoAge leaves both at the world's age
            it.last_aged = world_age_hours;
            f.last_frozen_update = world_age_hours;
            it.off_age = s.off_age;
            it.off_age_max = s.off_age_max;
            it.cooked = s.cooked;
            it.burnt = s.burnt;
            it.cooking_time = s.cooking_time;
            it.boredom_change = s.boredom_change;
            it.unhappy_change = s.unhappy_change;
            it.stress_change = s.stress_change;
            it.fatigue_change = s.fatigue_change;
            f.rotten = s.rotten;
            f.freezing_time = s.freezing_time;
            f.frozen = s.frozen;
            f.hung_change = s.hung_change;
            f.base_hunger = s.base_hunger;
            f.thirst_change = s.thirst_change;
            f.end_change = s.end_change;
            f.calories = s.calories;
            f.carbohydrates = s.carbohydrates;
            f.proteins = s.proteins;
            f.lipids = s.lipids;
            f.poison_power = s.poison_power;
        }
        _ => {}
    }
    let bag = match w.items[id].kind {
        Kind::Bag { container, .. } | Kind::KeyRing { container, .. } => container,
        _ => None,
    };
    match (&i.inner, bag) {
        (Some(inner), Some(bag)) => {
            w.containers[bag].items.clear();
            fill(w, bag, inner, skipped);
        }
        (Some(inner), None) if !inner.items.is_empty() => {
            return Err("a container item of a class without a live container".into());
        }
        _ => {}
    }
    // an item the writer refuses must not spoil the others' container
    w.save_item(id, &mut ByteBufferWriter::new())?;
    Ok(id)
}
