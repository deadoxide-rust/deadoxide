//! What the clock does to the session's stoves, microwaves, fridges and freezers and to the food in them:
//! zombie.iso.objects.IsoStove, the temperature of zombie.inventory.ItemContainer, and zombie.inventory.types.Food's
//! `update` and `updateAge`. The original ages a food when it is looked at (`updateAge`) and warms, cools and cooks the
//! ones in IsoCell.processItems each frame; so does this. The changes reach the world scene and the save through the
//! containers' own requests (`container_follow`) and `WorldRequest::Class`.
//!
//! Where it differs: a food no script has reached is not in `items` (nothing of it can be seen until a script looks at
//! it), and IsoCell's question whether a food can leave (`finishupdate`) is asked when its temperature is, every
//! 10 ticks of `temperatureTimeAccum`, not each frame.
//!
//! NOT PORTED: the cooking sounds
//! (ItemSoundManager), the light of a stove that is on, `isTainted` (no save holds it), eggs that hatch, IsoCompost,
//! `customTemperature`, the item heat of fluids (InventoryItem.update).
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::container_items::{
    function_object, outermost_container, with_script_and_all, world_item,
};
use super::crafting::item_ops::{copy_condition_states_from, item_has_tag, write};
use super::exposed_doors::{change_at, map_object, object_at, on, receiver, request, WorldRequest};
use super::exposed_game_time::with_game_time;
use super::exposed_inventory_item::{item_arg, write_item, ItemsRoot};
use super::exposed_item_container::parent_object;
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret_bool, ret_float, ret_int, want_args,
};
use super::exposed_player::{IsoPlayerObject, MapObjectObject};
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::{
    add_item, character_of, container_of, hand, item_of, read_item, remove, values_of,
    write_container,
};
use super::item_state::play_activation_sound;
use super::item_uses::use_item;
use super::object_power::{check_object_powered, have_electricity};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::audio::audio_system::EmitterOwner;
use crate::zombie::entity::components::component_save::DRYING_ID;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{
    script_bool, script_complex, script_float, script_int, script_str,
};
use crate::zombie::inventory::runtime::food::check_hours;
use crate::zombie::inventory::types::food::FoodSave;
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_object::ObjectKind;

type Js = Rc<JavaStatics>;
type Value = Rc<dyn Userdata>;
type At = (i32, i32, i32);

/// The names of the cooked dishes that restart their ageing (`Food.update`).
const RESTART_AGE_ON_COOKED: [&str; 10] = [
    "RicePot",
    "PastaPot",
    "RicePan",
    "PastaPan",
    "WaterPotRice",
    "WaterPotPasta",
    "WaterSaucepanRice",
    "WaterSaucepanPasta",
    "RiceBowl",
    "PastaBowl",
];

/// The appliances and foods the frames update.
#[derive(Default)]
pub struct Appliances {
    /// IsoCell.processIsoObject, its stoves
    stoves: RefCell<Vec<Rc<Stove>>>,
    /// IsoCell.processItems, its foods
    items: RefCell<Vec<Rc<Processed>>>,
    /// the chunks loaded since the last frame
    new_chunks: RefCell<Vec<(i32, i32)>>,
    /// the player's own items are in `items` (IngameState.enter)
    entered: Cell<bool>,
    /// zombie.inventory.ItemSoundManager
    pub(super) sounds: RefCell<super::item_sounds::ItemSounds>,
    /// what is not ported, told once
    told: RefCell<std::collections::BTreeSet<&'static str>>,
}

/// The fields of an IsoStove that a save does not hold.
struct Stove {
    object: Rc<MapObjectObject>,
    current_temperature: Cell<f32>,
    start_time: Cell<f64>,
    stop_time: Cell<f64>,
    has_metal: Cell<bool>,
    /// `emitter` and `soundInstance`
    emitter: EmitterOwner,
    sound: Cell<i64>,
}

/// The fields of an item in `processItems` that a save does not hold.
struct Processed {
    item: Value,
    drain: Option<Drain>,
    temperature_time_accum: Cell<f32>,
    /// an alarm clock's ringing
    emitter: EmitterOwner,
    sound: Cell<i64>,
}

/// A DrainableComboItem that uses itself up: its script's fields and its own
struct Drain {
    while_equipped: bool,
    while_unequipped: bool,
    ticks_per_use: i32,
    can_be_activated: bool,
    ticks: Cell<f32>,
    last_update_minutes: Cell<i32>,
}

/// The saved fields of an IsoStove.
#[derive(Clone, Copy, Debug, PartialEq)]
struct StoveState {
    activated: bool,
    seconds_timer: i32,
    max_temperature: f32,
    first_turn_on: bool,
    broken: bool,
}

pub(super) fn told(s: &Js, what: &'static str) {
    if s.state.appliances.told.borrow_mut().insert(what) {
        eprintln!("not ported: {what}");
    }
}

pub(super) fn sandbox_int(s: &Js, name: &str) -> Result<i32, Fail> {
    let o = s.state.sandbox_options.borrow().clone().ok_or_else(npe)?;
    let v = o.0.borrow().get_int(name);
    v.ok_or_else(npe)
}

pub(super) fn world_age_hours(s: &Js) -> f64 {
    let mut hours = 0.0;
    with_game_time(s, |g| hours = g.get_world_age_hours());
    hours
}

/// zombie.GameTime.getWorldAgeDaysSinceBegin
fn world_age_days_since_begin(s: &Js) -> Result<f64, Fail> {
    let apo = sandbox_int(s, "TimeSinceApo")?;
    Ok(world_age_hours(s) / 24.0 + f64::from((apo - 1) * 30))
}

/// zombie.SandboxOptions.doesPowerGridExist
pub(super) fn does_power_grid_exist(s: &Js) -> Result<bool, Fail> {
    let days = world_age_days_since_begin(s)? as f32;
    Ok(days <= sandbox_int(s, "ElecShutModifier")? as f32)
}

/// RandInterface.AdjustForFramerate off a server: `(int)(chance * (getLockFPS() / 30.0F))`
pub(super) fn adjust_for_framerate(s: &Js, chance: i32) -> i32 {
    let fps = s.state.performance_settings.borrow().lock_fps;
    (chance as f32 * (fps as f32 / 30.0f32)) as i32
}

/// `Rand.Next(int)`
pub(super) fn rand_next(s: &Js, n: i32) -> Result<i32, Fail> {
    let client = super::new_game_player::client(s)?;
    let v = client.rand_standard.borrow_mut().next(n);
    Ok(v)
}

// ---- zombie.iso.objects.IsoStove ----

/// `getContainer().getType()` of an object
fn container_type(s: &Js, o: &MapObjectObject) -> Result<Option<String>, Fail> {
    on(s, o, |_, o, _, _| {
        let saved = o.save.as_ref().and_then(|v| v.containers.first());
        Ok(match saved {
            Some(c) => Some(c.r#type.clone()),
            None => o.containers.first().map(|c| c.type_name.clone()),
        })
    })
}

/// zombie.inventory.ItemContainer.isStove
fn is_stove_type(ty: &str) -> bool {
    matches!(ty, "stove" | "toaster" | "coffeemaker")
}

/// zombie.iso.objects.IsoStove.isMicrowave
fn is_microwave(s: &Js, o: &MapObjectObject) -> Result<bool, Fail> {
    Ok(container_type(s, o)?.as_deref() == Some("microwave"))
}

/// zombie.iso.objects.IsoStove.isStove
fn is_stove(s: &Js, o: &MapObjectObject) -> Result<bool, Fail> {
    Ok(container_type(s, o)?.is_some_and(|t| is_stove_type(&t)))
}

/// The saved fields. A stove of the map that was never saved is as the constructor leaves it and addToWorld then
/// changes it: `setActivated(false)`, which gives the first maximum temperature.
fn stove_state(s: &Js, o: &MapObjectObject) -> Result<StoveState, Fail> {
    let (is_a_stove, saved) = on(s, o, |_, o, _, _| {
        Ok((
            matches!(o.kind, ObjectKind::IsoStove),
            match o.save.as_ref().map(|v| &v.class) {
                Some(ClassSave::Stove {
                    activated,
                    seconds_timer,
                    max_temperature,
                    first_turn_on,
                    broken,
                }) => Some(StoveState {
                    activated: *activated,
                    seconds_timer: *seconds_timer,
                    max_temperature: *max_temperature,
                    first_turn_on: *first_turn_on,
                    broken: *broken,
                }),
                _ => None,
            },
        ))
    })?;
    if !is_a_stove {
        return Err(npe());
    }
    if let Some(v) = saved {
        return Ok(v);
    }
    let ty = container_type(s, o)?;
    Ok(StoveState {
        activated: false,
        seconds_timer: -1,
        max_temperature: match ty.as_deref() {
            Some("microwave") => 100.0,
            Some(t) if is_stove_type(t) => 200.0,
            _ => 0.0,
        },
        first_turn_on: ty.is_none(),
        broken: false,
    })
}

fn set_stove_state(s: &Js, o: &MapObjectObject, v: StoveState) -> Result<(), Fail> {
    if stove_state(s, o)? == v {
        return Ok(());
    }
    let class = ClassSave::Stove {
        activated: v.activated,
        seconds_timer: v.seconds_timer,
        max_temperature: v.max_temperature,
        first_turn_on: v.first_turn_on,
        broken: v.broken,
    };
    let (at, index) = (o.at, o.index.get());
    change_at(s, at, index, |o| {
        o.save.get_or_insert_default().class = class.clone();
    })?;
    request(
        s,
        WorldRequest::Class {
            at,
            index,
            class: Box::new(class),
        },
    );
    Ok(())
}

/// The running fields of a stove, which is in `processIsoObject` from its first use on.
fn stove_of(s: &Js, o: &MapObjectObject) -> Result<Rc<Stove>, Fail> {
    let me = o.weak().upgrade().ok_or_else(npe)?;
    let mut all = s.state.appliances.stoves.borrow_mut();
    if let Some(v) = all.iter().find(|v| Rc::ptr_eq(&v.object, &me)) {
        return Ok(v.clone());
    }
    let v = Rc::new(Stove {
        object: me,
        current_temperature: Cell::new(0.0),
        start_time: Cell::new(0.0),
        stop_time: Cell::new(0.0),
        has_metal: Cell::new(false),
        emitter: Default::default(),
        sound: Cell::new(-1),
    });
    all.push(v.clone());
    Ok(v)
}

/// zombie.iso.objects.IsoStove.isSpriteGridOriginObject
fn is_sprite_grid_origin_object(s: &Js, o: &MapObjectObject) -> Result<bool, Fail> {
    on(s, o, |_, o, _, t| {
        let Some(r) = o.sprite else {
            return Ok(false);
        };
        let Some(g) = t.sprites.sprite(r).sprite_grid else {
            return Ok(true);
        };
        let grid = t.sprites.grid(g);
        Ok(grid.get_sprite_grid_pos_x(r) == 0 && grid.get_sprite_grid_pos_y(r) == 0)
    })
}

/// zombie.iso.objects.IsoStove.hasMetal
fn has_metal(s: &Js, v: &Stove) -> Result<bool, Fail> {
    v.has_metal.set(false);
    if !is_microwave(s, &v.object)? {
        return Ok(false);
    }
    if let Some(c) = v.object.containers(s)?.first() {
        let c: Value = c.clone();
        for item in values_of(&c)? {
            let metal =
                with_script_and_all(s, &item, |_, i, _| script_float(i, "metalValue") > 0.0)?;
            if metal || item_has_tag(s, &item, "base:hasmetal")? {
                v.has_metal.set(true);
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// zombie.iso.objects.IsoStove.doSound
fn do_sound(s: &Js, v: &Stove) -> Result<(), Fail> {
    let o = &v.object;
    if !is_sprite_grid_origin_object(s, o)? {
        return Ok(());
    }
    let microwave = is_microwave(s, o)?;
    if !microwave && !is_stove(s, o)? {
        return Ok(());
    }
    let activated = stove_state(s, o)?.activated;
    let metal = microwave && activated && has_metal(s, v)?;
    let Some(audio) = s.state.audio.borrow().clone() else {
        return Ok(());
    };
    // asked before the sounds are borrowed: the question may run no Lua, but reads the squares
    let powered = check_object_powered(s, o)?;
    let mut a = audio.system.borrow_mut();
    let (x, y, z) = (o.at.0 as f32 + 0.5, o.at.1 as f32 + 0.5, o.at.2 as f32);
    if microwave && activated {
        if let Some(id) = v.emitter.get() {
            let (e, core) = a.emitter(id);
            if v.sound.get() != -1 {
                e.stop_sound(core, v.sound.get());
            }
            e.stop_sound_by_name(core, "StoveTimer");
        }
        let id = a.get_free_emitter_at(x, y, z);
        v.emitter.set(Some(id));
        a.set_emitter_owner(id, &v.emitter);
        let (e, core) = a.emitter(id);
        v.sound.set(e.play_sound(
            core,
            if metal {
                "MicrowaveCookingMetal"
            } else {
                "MicrowaveRunning"
            },
        ));
    } else if activated {
        let id = match v.emitter.get() {
            Some(id) => id,
            None => {
                let id = a.get_free_emitter_at(x, y, z);
                v.emitter.set(Some(id));
                a.set_emitter_owner(id, &v.emitter);
                id
            }
        };
        let (e, core) = a.emitter(id);
        if !e.is_playing_name("StoveRunning") {
            v.sound.set(e.play_sound(core, "StoveRunning"));
        }
    } else if v.sound.get() != -1 {
        if let Some(id) = v.emitter.take() {
            let (e, core) = a.emitter(id);
            e.stop_sound(core, v.sound.get());
            e.stop_sound_by_name(core, "StoveTimer");
        }
        v.sound.set(-1);
        if microwave && powered {
            let id = a.get_free_emitter_at(x, y, z);
            let (e, core) = a.emitter(id);
            e.play_sound(core, "MicrowaveTimerExpired");
        }
    }
    Ok(())
}

/// The other stoves of the stove's sprite grid
fn grid_stoves(s: &Js, o: &MapObjectObject) -> Result<Vec<Rc<Stove>>, Fail> {
    let mut found = Vec::new();
    for (at, index) in super::world_object::sprite_grid_objects(s, o)? {
        let Object::Userdata(u) = object_at(s, at, Some(index))? else {
            continue;
        };
        let other = map_object(&u)?;
        if std::ptr::eq(other, o) || !u.class().name.ends_with(".IsoStove") {
            continue;
        }
        found.push(stove_of(s, other)?);
    }
    Ok(found)
}

/// zombie.iso.objects.IsoStove.syncSpriteGridObjects(toggle, false)
fn sync_sprite_grid_objects(s: &Js, v: &Stove, toggle: bool) -> Result<(), Fail> {
    let from = stove_state(s, &v.object)?;
    for other in grid_stoves(s, &v.object)?.into_iter().rev() {
        let mut to = stove_state(s, &other.object)?;
        to.activated = from.activated;
        to.max_temperature = from.max_temperature;
        to.first_turn_on = from.first_turn_on;
        to.seconds_timer = from.seconds_timer;
        set_stove_state(s, &other.object, to)?;
        other.start_time.set(v.start_time.get());
        other.stop_time.set(v.stop_time.get());
        other.has_metal.set(v.has_metal.get());
        do_sound(s, &other)?;
        if toggle {
            add_items_to_process_items(s, &other.object)?;
            super::generator::update_generator(s, other.object.at)?;
        }
    }
    Ok(())
}

/// zombie.iso.objects.IsoStove.setActivated
fn set_activated(s: &Js, v: &Stove, b: bool) -> Result<(), Fail> {
    let o = &v.object;
    let mut now = stove_state(s, o)?;
    if now.broken {
        return Ok(());
    }
    let (microwave, stove) = (is_microwave(s, o)?, is_stove(s, o)?);
    now.activated = b;
    if now.first_turn_on && now.max_temperature == 0.0 {
        if microwave && now.seconds_timer < 0 {
            now.max_temperature = 100.0;
        }
        if stove && now.seconds_timer < 0 {
            now.max_temperature = 200.0;
        }
    }
    if now.first_turn_on {
        now.first_turn_on = false;
    }
    if now.activated {
        if microwave && now.seconds_timer <= 0 {
            now.seconds_timer = 60;
        }
        if now.seconds_timer > 0 {
            start_timer(s, v, now.seconds_timer);
        }
    } else {
        v.stop_time.set(0.0);
        v.start_time.set(0.0);
        v.has_metal.set(false);
    }
    set_stove_state(s, o, now)?;
    do_sound(s, v)?;
    sync_sprite_grid_objects(s, v, true)
}

fn start_timer(s: &Js, v: &Stove, seconds: i32) {
    v.start_time.set(world_age_hours(s));
    v.stop_time
        .set(v.start_time.get() + f64::from(seconds as f32 / 3600.0f32));
}

/// zombie.iso.objects.IsoStove.setTimer
fn set_timer(s: &Js, v: &Stove, seconds: i32) -> Result<(), Fail> {
    let mut now = stove_state(s, &v.object)?;
    now.seconds_timer = seconds;
    set_stove_state(s, &v.object, now)?;
    if now.activated && seconds > 0 {
        start_timer(s, v, seconds);
    }
    Ok(())
}

/// zombie.iso.objects.IsoStove.Toggle
fn toggle(s: &Js, v: &Stove) -> Result<(), Fail> {
    let on = stove_state(s, &v.object)?.activated;
    set_activated(s, v, !on)?;
    add_items_to_process_items(s, &v.object)?;
    super::generator::update_generator(s, v.object.at)
}

/// zombie.iso.objects.IsoStove.getCurrentTemperature
fn current_temperature(v: &Stove) -> f32 {
    (v.current_temperature.get() + 100.0f32) / 100.0f32
}

/// zombie.iso.objects.IsoStove.update
fn update_stove(s: &Js, t: &mut KahluaThread, v: &Stove, multiplier: f32) -> Result<(), Fail> {
    let o = &v.object;
    let state = || stove_state(s, o);
    // an object taken off its square is not updated
    let before = state()?;
    let microwave = is_microwave(s, o)?;
    let stopped = || v.stop_time.get() > 0.0 && v.stop_time.get() < world_age_hours(s);
    if before.activated && (container_type(s, o)?.is_none() || !check_object_powered(s, o)?) {
        toggle(s, v)?;
    }
    if state()?.activated && microwave && stopped() {
        toggle(s, v)?;
    }
    if state()?.activated
        && v.has_metal.get()
        && rand_next(s, adjust_for_framerate(s, 200))? == adjust_for_framerate(s, 100)
    {
        let mut now = state()?;
        now.seconds_timer = -1;
        set_stove_state(s, o, now)?;
        toggle(s, v)?;
        let mut now = state()?;
        now.broken = true;
        set_stove_state(s, o, now)?;
        super::fire::start_fire(s, t, o.at, true, 10_000, 0)?;
    }
    let now = state()?;
    let max = now.max_temperature;
    let mut current = v.current_temperature.get();
    if now.activated {
        if microwave && now.seconds_timer == 0 {
            toggle(s, v)?;
        }
        if stopped() {
            if is_stove(s, o)? && is_sprite_grid_origin_object(s, o)? {
                if let Some(a) = s.state.audio.borrow().clone() {
                    a.play_square("StoveTimerExpired", o.at);
                }
            }
            v.stop_time.set(0.0);
            v.start_time.set(0.0);
            let mut now = state()?;
            now.seconds_timer = -1;
            set_stove_state(s, o, now)?;
        }
        if max > 0.0 && current < max {
            let mut increase = (max - current) / 700.0f32;
            if increase < 0.05f32 {
                increase = 0.05f32;
            }
            current += increase * multiplier;
            if current > max {
                current = max;
            }
        } else if current > max {
            current -= (current - max) / 1000.0f32 * multiplier;
            if current < 0.0 {
                current = 0.0;
            }
        }
    } else if current > 0.0 {
        current -= 0.1f32 * multiplier;
        current = current.max(0.0);
    }
    if microwave {
        current = if state()?.activated { max } else { 0.0 };
    }
    v.current_temperature.set(current);
    // the ticking of the timer
    if let (Some(id), Some(a)) = (v.emitter.get(), s.state.audio.borrow().clone()) {
        if is_sprite_grid_origin_object(s, o)? {
            let now = state()?;
            let mut a = a.system.borrow_mut();
            let (e, core) = a.emitter(id);
            let ticking = e.is_playing_name("StoveTimer");
            if now.activated && now.seconds_timer > 0 {
                if !ticking {
                    e.play_sound(core, "StoveTimer");
                }
            } else if ticking {
                e.stop_sound_by_name(core, "StoveTimer");
            }
        }
    }
    Ok(())
}

// ---- zombie.inventory.ItemContainer ----

/// `isFridge`, `isFreezer`
fn cold_kind(s: &Js, c: &Value) -> Result<(bool, bool), Fail> {
    let ty = write_container_type(c)?;
    if ty == "none" {
        return Ok((false, false));
    }
    if matches!(ty.as_str(), "base:freezer" | "freezer") {
        return Ok((false, true));
    }
    if matches!(ty.as_str(), "base:fridge" | "fridge") {
        return Ok((true, false));
    }
    let of_parent = match parent_object(c) {
        Some(p) => p.property(s, "IsFridge")?.is_some(),
        None => false,
    };
    Ok((of_parent, false))
}

/// `type`, read without marking the container as changed
fn write_container_type(c: &Value) -> Result<String, Fail> {
    if let Some(m) = c
        .as_any()
        .downcast_ref::<super::exposed_item_container::MapContainerObject>()
    {
        return Ok(m.c.borrow().r#type.clone());
    }
    write_container(c, |c| c.r#type.clone())
}

/// zombie.inventory.ItemContainer.isPowered
fn is_powered(s: &Js, c: &Value) -> Result<bool, Fail> {
    match parent_object(c) {
        Some(p) => check_object_powered(s, &p),
        None => Ok(false),
    }
}

/// zombie.inventory.ItemContainer.isFridgeOrFreezerWarming
fn is_warming(s: &Js, c: &Value) -> Result<bool, Fail> {
    if cold_kind(s, c)? == (false, false) {
        return Ok(false);
    }
    let days = world_age_days_since_begin(s)? as i32;
    let mut time = 0.0;
    with_game_time(s, |g| time = g.time_of_day);
    Ok(days == sandbox_int(s, "ElecShutModifier")? && time < 13.0)
}

/// Whether a barbecue or a fireplace is lit; None for any other object
fn lit(s: &Js, o: &MapObjectObject) -> Result<Option<bool>, Fail> {
    on(s, o, |_, o, _, _| {
        let class = o.save.as_ref().map(|v| &v.class);
        Ok(match (&o.kind, class) {
            (
                ObjectKind::IsoBarbecue { .. } | ObjectKind::IsoFireplace,
                Some(ClassSave::Barbecue { lit, .. } | ClassSave::Fireplace { lit, .. }),
            ) => Some(*lit),
            (ObjectKind::IsoBarbecue { .. } | ObjectKind::IsoFireplace, _) => Some(false),
            _ => None,
        })
    })
}

/// zombie.inventory.ItemContainer.getTemperature
pub(super) fn temperature(s: &Js, c: &Value) -> Result<f32, Fail> {
    let custom = super::exposed_item_container::custom_temperature(c).map_or(0.0, Cell::get);
    if custom != 0.0 {
        return Ok(custom);
    }
    let Some(parent) = parent_object(c) else {
        // no parent: not powered, and no stove, barbecue or fireplace
        return Ok(if is_warming(s, c)? {
            warming_temperature(s)
        } else {
            1.0
        });
    };
    let cold = cold_kind(s, c)? != (false, false);
    let ty = write_container_type(c)?;
    let stove = matches!(ty.as_str(), "microwave") || is_stove_type(&ty);
    if (cold || stove) && check_object_powered(s, &parent)? {
        if cold {
            return Ok(0.2);
        }
        if parent.class().name.ends_with(".IsoStove") {
            let all = s.state.appliances.stoves.borrow();
            let v = all.iter().find(|v| Rc::ptr_eq(&v.object, &parent));
            return Ok(v.map_or(1.0, |v| current_temperature(v)));
        }
    }
    if let Some(lit) = lit(s, &parent)? {
        return Ok(if lit { 1.8 } else { 1.0 });
    }
    Ok(if is_warming(s, c)? {
        warming_temperature(s)
    } else {
        1.0
    })
}

fn warming_temperature(s: &Js) -> f32 {
    let mut time = 0.0;
    with_game_time(s, |g| time = g.time_of_day);
    lerp(0.2, 1.0, (time - 7.0f32) / 6.0f32)
}

/// zombie.GameTime.Lerp(start, end, delta)
fn lerp(start: f32, end: f32, delta: f32) -> f32 {
    crate::zombie::inventory::runtime::container::lerp(start, end, delta)
}

/// zombie.inventory.ItemContainer.isTemperatureChanging
fn is_temperature_changing(s: &Js, c: &Value) -> Result<bool, Fail> {
    if let Some(parent) = parent_object(c) {
        if let Some(lit) = lit(s, &parent)? {
            // the getTemperature of an unlit one is 1.0, never the 0.0 it is compared with
            return Ok(!lit);
        }
        if parent.class().name.ends_with(".IsoStove") {
            let now = stove_state(s, &parent)?;
            let all = s.state.appliances.stoves.borrow();
            let v = all.iter().find(|v| Rc::ptr_eq(&v.object, &parent));
            let current = v.map_or(0.0, |v| v.current_temperature.get());
            return Ok(current
                != if now.activated {
                    now.max_temperature
                } else {
                    0.0
                });
        }
    }
    is_warming(s, c)
}

/// zombie.inventory.ItemContainer.addItemsToProcessItems of an object's container
fn add_items_to_process_items(s: &Js, o: &MapObjectObject) -> Result<(), Fail> {
    if let Some(c) = o.containers(s)?.first() {
        let c: Value = c.clone();
        for item in values_of(&c)? {
            add_to_process_items(s, &item)?;
        }
    }
    Ok(())
}

// ---- zombie.inventory.types.Food ----

/// InventoryItem.addToProcessItems and InventoryContainer's: the foods of it.
pub(super) fn add_to_process_items(s: &Js, item: &Value) -> Result<(), Fail> {
    let (food, bag) = read_item(item, |i| {
        Ok((
            match &i.kind {
                ItemKind::Food(_) => true,
                // AlarmClock.shouldUpdateInWorld
                ItemKind::AlarmClock(a) | ItemKind::Clothing(_, Some(a)) => a.alarm_set,
                _ => false,
            },
            matches!(i.kind, ItemKind::Container(_)),
        ))
    })?;
    if bag {
        let c: Value = item_of(item)?.bag_container(item);
        for inner in values_of(&c)? {
            add_to_process_items(s, &inner)?;
        }
    } else {
        process_drainables(s, item)?;
    }
    if food && !is_processed(s, item) {
        s.state
            .appliances
            .items
            .borrow_mut()
            .push(Rc::new(Processed {
                item: item.clone(),
                drain: None,
                temperature_time_accum: Cell::new(0.0),
                emitter: Default::default(),
                sound: Cell::new(-1),
            }));
    }
    Ok(())
}

/// `addToProcessItems` of a DrainableComboItem, or of those in a bag. Only one that uses itself up joins: the update of
/// the others does nothing a player sees. NOT PORTED: the heat of one that cooks (no item of the game does) and a towel
/// in the rain (`updateTowelWetness`).
pub(super) fn process_drainables(s: &Js, item: &Value) -> Result<(), Fail> {
    let (drainable, bag) = read_item(item, |i| {
        let bag = matches!(i.kind, ItemKind::Container(_));
        Ok((i.item_type == ItemType::Drainable, bag))
    })?;
    if bag {
        let c: Value = item_of(item)?.bag_container(item);
        for inner in values_of(&c)? {
            process_drainables(s, &inner)?;
        }
    }
    if !drainable || is_processed(s, item) {
        return Ok(());
    }
    let drain = with_script_and_all(s, item, |_, script, _| Drain {
        while_equipped: script_bool(script, "useWhileEquipped"),
        while_unequipped: script_bool(script, "useWhileUnequipped"),
        ticks_per_use: script_int(script, "ticksPerEquipUse"),
        can_be_activated: script_bool(script, "activatedItem"),
        ticks: Cell::new(0.0),
        last_update_minutes: Cell::new(-1),
    })?;
    if drain.while_equipped || drain.while_unequipped {
        let new = Rc::new(Processed {
            item: item.clone(),
            drain: Some(drain),
            temperature_time_accum: Cell::new(0.0),
            emitter: Default::default(),
            sound: Cell::new(-1),
        });
        s.state.appliances.items.borrow_mut().push(new);
    }
    Ok(())
}

/// zombie.inventory.types.DrainableComboItem.update, what it uses up. False: the item is gone.
fn update_drainable(
    s: &Js,
    t: &mut KahluaThread,
    (item, d): (&Value, &Drain),
    multiplier: f32,
) -> Result<bool, Fail> {
    let state = || read_item(item, |i| Ok((i.uses, i.activated)));
    let container = container_of(item_of(item)?)?;
    if container.is_none() && world_item(item)?.is_none() {
        return Ok(false);
    }
    let (uses, activated) = state()?;
    if d.while_equipped && uses > 0 {
        let owner = container.as_ref().map(character_of).transpose()?.flatten();
        let held = match &owner {
            Some(p) => {
                let attached = p.actions.attached.borrow();
                attached.iter().any(|(_, x)| Rc::ptr_eq(x, item))
                    || hand(p, true)?.is_some_and(|h| Rc::ptr_eq(&h, item))
                    || hand(p, false)?.is_some_and(|h| Rc::ptr_eq(&h, item))
            }
            None => false,
        };
        if held && (activated || !d.can_be_activated) {
            let mut minutes = 0;
            with_game_time(s, |g| minutes = g.get_minutes() / 10 * 10);
            let last = d.last_update_minutes.get();
            if minutes != last {
                if last > -1 {
                    use_item(s, t, item)?;
                }
                d.last_update_minutes.set(minutes);
            }
        } else if !held && d.can_be_activated && activated {
            write_item(&item_of(item)?.place(), |i| i.activated = false)?;
            play_activation_sound(s, item, "Deactivate")?;
        }
    }
    if d.while_unequipped && uses > 0 && (activated || !d.can_be_activated) {
        d.ticks.set(d.ticks.get() + multiplier);
        while d.ticks.get() >= d.ticks_per_use as f32 {
            d.ticks.set(d.ticks.get() - d.ticks_per_use as f32);
            if container_of(item_of(item)?)?.is_none() && world_item(item)?.is_none() {
                return Ok(false);
            }
            if state()?.0 > 0 {
                use_item(s, t, item)?;
            }
        }
    }
    Ok(true)
}

fn is_processed(s: &Js, item: &Value) -> bool {
    let all = s.state.appliances.items.borrow();
    all.iter().any(|p| Rc::ptr_eq(&p.item, item))
}

fn remove_from_process_items(s: &Js, item: &Value) {
    let mut all = s.state.appliances.items.borrow_mut();
    all.retain(|p| !Rc::ptr_eq(&p.item, item));
}

/// `f` of the Food part
pub(super) fn food<R>(u: &Value, f: impl FnOnce(&FoodSave) -> R) -> Result<R, Fail> {
    read_item(u, |i| match &i.kind {
        ItemKind::Food(v) => Ok(f(v)),
        _ => Err(npe()),
    })
}

fn food_mut<R>(u: &Value, f: impl FnOnce(&mut FoodSave) -> R) -> Result<R, Fail> {
    write(u, |i| of_food(i, f))?
}

fn of_food<R>(i: &mut InventoryItem, f: impl FnOnce(&mut FoodSave) -> R) -> Result<R, Fail> {
    match &mut i.kind {
        ItemKind::Food(v) => Ok(f(v)),
        _ => Err(npe()),
    }
}

/// ItemContainer.AddItem(String): `food.setHeat(getTemperature())` of the food it just made. NOT PORTED: the
/// `itemHeat` of a cookable item with a fluid container
pub(super) fn warm_new_food(s: &Js, container: &Value, item: &Value) -> Result<(), Fail> {
    if food(item, |_| ()).is_err() {
        return Ok(());
    }
    set_heat(item, temperature(s, container)?)
}

/// `heat = v`. In a container of the map this alone does not send the container to the world scene: the next minute of
/// cooking or of age does.
fn set_heat(u: &Value, v: f32) -> Result<(), Fail> {
    let at = item_of(u)?.place();
    let unchanged = match &at.owner {
        ItemsRoot::Map(m) => m.upgrade().filter(|m| !m.changed.get()),
        _ => None,
    };
    write_item(&at, |i| of_food(i, |f| f.heat = v))??;
    if let Some(m) = unchanged {
        m.changed.set(false);
    }
    Ok(())
}

/// zombie.inventory.types.Food.getFridgeFactor
fn fridge_factor(s: &Js) -> Result<f32, Fail> {
    Ok(match sandbox_int(s, "FridgeFactor")? {
        1 => 0.4,
        2 => 0.3,
        4 => 0.1,
        5 => 0.03,
        6 => 0.0,
        _ => 0.2,
    })
}

/// zombie.inventory.types.Food.getFoodRotSpeed
fn food_rot_speed(s: &Js) -> Result<f32, Fail> {
    Ok(match sandbox_int(s, "FoodRotSpeed")? {
        1 => 1.7,
        2 => 1.4,
        4 => 0.7,
        5 => 0.4,
        _ => 1.0,
    })
}

/// zombie.inventory.types.Food.setAutoAge of a food in no container: aged since the world began.
pub(super) fn set_auto_age_on_ground(s: &Js, item: &Value) -> Result<(), Fail> {
    let age = world_age_days_since_begin(s)? as f32 * food_rot_speed(s)?;
    let hours = world_age_hours(s) as f32;
    food_mut(item, |f| {
        f.age = age;
        f.last_aged = hours;
        f.last_frozen_update = hours;
    })
}

/// zombie.inventory.types.Food.setFreezingTime
pub(super) fn set_freezing_time(f: &mut FoodSave, mut freezing_time: f32) {
    if freezing_time >= 100.0 {
        f.frozen = true;
        freezing_time = 100.0;
    } else if freezing_time <= 0.0 {
        freezing_time = 0.0;
        f.frozen = false;
    }
    f.freezing_time = freezing_time;
}

/// Where a food lies: its outermost container and what that is
struct Place {
    container: Option<Value>,
    fridge: bool,
    freezer: bool,
    powered: bool,
    temperature: f32,
}

fn place_of(s: &Js, item: &Value) -> Result<Place, Fail> {
    let container = outermost_container(item)?;
    let Some(c) = &container else {
        return Ok(Place {
            container: None,
            fridge: false,
            freezer: false,
            powered: false,
            temperature: 1.0,
        });
    };
    let (fridge, freezer) = cold_kind(s, c)?;
    Ok(Place {
        fridge,
        freezer,
        powered: (fridge || freezer) && is_powered(s, c)?,
        temperature: temperature(s, c)?,
        container,
    })
}

fn can_be_frozen(s: &Js, item: &Value) -> Result<bool, Fail> {
    with_script_and_all(s, item, |_, i, _| !script_bool(i, "cantBeFrozen"))
}

/// zombie.inventory.types.Food.isFreezing
fn is_freezing(s: &Js, item: &Value, at: &Place) -> Result<bool, Fail> {
    let full = food(item, |f| f.freezing_time >= 100.0)?;
    Ok(can_be_frozen(s, item)? && !full && at.freezer && at.powered)
}

/// zombie.inventory.types.Food.isThawing
fn is_thawing(s: &Js, item: &Value, at: &Place) -> Result<bool, Fail> {
    if !can_be_frozen(s, item)? || food(item, |f| f.freezing_time <= 0.0)? {
        return Ok(false);
    }
    Ok(!at.freezer || !at.powered)
}

/// zombie.inventory.types.Food.updateFreezing
fn update_freezing(s: &Js, item: &Value, at: &Place, hours: f32) -> Result<(), Fail> {
    let last = food(item, |f| check_hours(f.last_frozen_update, hours))?;
    if hours <= last {
        return food_mut(item, |f| f.last_frozen_update = last);
    }
    let elapsed = hours - last;
    if is_freezing(s, item, at)? {
        food_mut(item, |f| {
            let t = f.freezing_time + elapsed / 4.0f32 * 100.0f32;
            set_freezing_time(f, t);
        })?;
    }
    if is_thawing(s, item, at)? {
        let mut hours_to_thaw = 1.5f32;
        if at.fridge && at.powered {
            hours_to_thaw *= 2.0;
        }
        if at.container.is_some() && at.temperature > 1.0 {
            hours_to_thaw /= 6.0;
        }
        food_mut(item, |f| {
            let t = f.freezing_time - elapsed / hours_to_thaw * 100.0f32;
            set_freezing_time(f, t);
        })?;
    }
    food_mut(item, |f| f.last_frozen_update = hours)
}

/// (fresh, rotten), as `Food.updateAge` compares them
fn freshness(f: &FoodSave) -> (bool, bool) {
    (
        !f.burnt && f.off_age < 1_000_000_000 && f.age < f.off_age as f32,
        !f.burnt && f.off_age_max < 1_000_000_000 && f.age >= f.off_age_max as f32,
    )
}

/// `Food.updateAge` alone: nothing for another item, a bag included (`IsoGenerator.updateFridgeFreezerItems`)
pub(super) fn update_food_age(s: &Js, t: &mut KahluaThread, item: &Value) -> Result<(), Fail> {
    if read_item(item, |i| Ok(matches!(i.kind, ItemKind::Food(_))))? {
        update_age(s, t, item)?;
    }
    Ok(())
}

/// zombie.inventory.types.Food.updateAge, and InventoryContainer.updateAge of the foods in a bag; nothing for any other
/// item.
pub(super) fn update_age(s: &Js, t: &mut KahluaThread, item: &Value) -> Result<(), Fail> {
    let (is_food, bag) = read_item(item, |i| {
        Ok((
            matches!(i.kind, ItemKind::Food(_)),
            matches!(i.kind, ItemKind::Container(_)),
        ))
    })?;
    if bag {
        let c: Value = item_of(item)?.bag_container(item);
        for inner in values_of(&c)? {
            update_age(s, t, &inner)?;
        }
    }
    if !is_food {
        return Ok(());
    }
    let hours = world_age_hours(s) as f32;
    // a food looked at each frame while the clock stands still: nothing to do, and no container to send
    if food(item, |f| {
        f.last_aged == hours && f.last_frozen_update == hours
    })? {
        return Ok(());
    }
    let at = place_of(s, item)?;
    update_freezing(s, item, &at, hours)?;
    let last = food(item, |f| check_hours(f.last_aged, hours))?;
    if hours <= last {
        return food_mut(item, |f| f.last_aged = last);
    }
    let mut age_increase = f64::from(hours - last);
    let heat = food(item, |f| f.heat)?;
    if at.container.is_some() && heat != at.temperature {
        if age_increase < f64::from(0.333_333_34_f32) {
            if !is_processed(s, item) {
                let delta = age_increase as f32 / 0.333_333_34_f32;
                set_heat(item, lerp(heat, at.temperature, delta))?;
                add_to_process_items(s, item)?;
            }
        } else {
            set_heat(item, at.temperature)?;
        }
    }
    let parent = at.container.as_ref().and_then(parent_object);
    if food(item, |f| f.frozen)? {
        age_increase *= 0.0;
    } else if let (true, Some(parent)) = (at.fridge || at.freezer, &parent) {
        let unplugged = on(s, parent, |_, o, _, _| {
            Ok(o.save.as_ref().is_some_and(|v| v.unplugged))
        })?;
        if !unplugged {
            let shut = sandbox_int(s, "ElecShutModifier")?;
            if have_electricity(s, parent.at)? {
                age_increase *= f64::from(fridge_factor(s)?);
            } else if shut > -1 && last < (shut * 24) as f32 {
                let hours_with_electricity = ((shut * 24) as f32).min(hours);
                age_increase = f64::from((hours_with_electricity - last) * fridge_factor(s)?);
                if hours > (shut * 24) as f32 {
                    age_increase += f64::from(hours - (shut * 24) as f32);
                }
            }
        }
    }
    let before = food(item, freshness)?;
    let rot = food_rot_speed(s)?;
    let after = food_mut(item, |f| {
        f.age = (f64::from(f.age) + age_increase * f64::from(rot) / 24.0) as f32;
        f.last_aged = hours;
        freshness(f)
    })?;
    if before != after {
        container_update(s, t, &[Object::Userdata(item.clone())])?;
    }
    Ok(())
}

/// `LuaEventManager.triggerEvent("OnContainerUpdate", ...)`
fn container_update(s: &Js, t: &mut KahluaThread, args: &[Object]) -> Result<(), Fail> {
    let env = s.env()?;
    s.events
        .trigger_event("OnContainerUpdate", &env, t, args)
        .map_err(Fail::Lua)?;
    Ok(())
}

/// zombie.inventory.types.Food.updateTemperature; true when the ten ticks were full
fn update_temperature(s: &Js, p: &Processed, multiplier: f32) -> Result<bool, Fail> {
    let accum = p.temperature_time_accum.get() + multiplier / 1.6f32;
    p.temperature_time_accum.set(accum);
    if accum < 10.0 {
        return Ok(false);
    }
    let temp = match outermost_container(&p.item)? {
        Some(c) => temperature(s, &c)?,
        None => 1.0,
    };
    let before = food(&p.item, |f| f.heat)?;
    let mut heat = before;
    if heat > temp {
        heat -= 0.001f32 * accum;
        if heat < 0.2f32.max(temp) {
            heat = 0.2f32.max(temp);
        }
    }
    if heat < temp {
        heat += temp / 1000.0f32 * accum;
        if heat > 3.0f32.min(temp) {
            heat = 3.0f32.min(temp);
        }
    }
    if heat != before {
        set_heat(&p.item, heat)?;
    }
    p.temperature_time_accum.set(0.0);
    Ok(true)
}

/// zombie.inventory.InventoryItem.setCooked
fn set_cooked(f: &mut FoodSave, cooked: bool, minutes_to_cook: f32) {
    f.cooked = cooked;
    if cooked && f.cooking_time < minutes_to_cook {
        f.cooking_time = minutes_to_cook;
    }
}

fn split_names(v: &str) -> Vec<String> {
    crate::java::split_char(crate::java::trim(v), ';')
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// What `Food.update` reads of the script
struct FoodScript {
    minutes_to_cook: f32,
    minutes_to_burn: f32,
    replace_on_cooked: Option<Vec<String>>,
    replace_on_rotten: Option<String>,
    on_cooked: Option<String>,
    remove_unhappiness: bool,
    remove_negative_effect: bool,
    bad_in_microwave: bool,
    module: String,
    name: String,
}

fn food_script(s: &Js, item: &Value) -> Result<FoodScript, Fail> {
    with_script_and_all(s, item, |_, i, _| FoodScript {
        minutes_to_cook: script_int(i, "minutesToCook") as f32,
        minutes_to_burn: script_int(i, "minutesToBurn") as f32,
        replace_on_cooked: script_complex(i, "replaceoncooked").map(split_names),
        replace_on_rotten: script_str(i, "replaceOnRotten")
            .filter(|v| !v.is_empty())
            .map(str::to_string),
        on_cooked: script_str(i, "onCooked")
            .filter(|v| !v.is_empty())
            .map(str::to_string),
        remove_unhappiness: script_bool(i, "removeUnhappinessWhenCooked"),
        remove_negative_effect: script_bool(i, "removeNegativeEffectOnCooked"),
        bad_in_microwave: script_bool(i, "badInMicrowave"),
        module: i.module.clone(),
        name: i.name.clone(),
    })
}

/// zombie.inventory.types.Food.isRotten
fn is_rotten(f: &FoodSave) -> bool {
    f.age >= f.off_age_max as f32
}

/// `Food.update` from the check of the cooking minute on. False: the food became others and is gone.
fn cook(
    s: &Js,
    t: &mut KahluaThread,
    item: &Value,
    outermost: &Value,
    player: Option<&Rc<IsoPlayerObject>>,
) -> Result<bool, Fail> {
    let mut minute = 0;
    with_game_time(s, |g| minute = g.get_minutes());
    if food(item, |f| f.last_cook_minute == minute)? {
        return Ok(true);
    }
    let script = food_script(s, item)?;
    let cold = temperature(s, outermost)? <= 1.6;
    let (cooks, rotten) = food_mut(item, |f| {
        f.last_cook_minute = minute;
        let mut dt = f.heat / 1.5f32;
        if cold {
            dt *= 0.05;
        }
        f.cooking_time += dt;
        let done =
            f.cooking_time > script.minutes_to_cook || f.cooking_time > script.minutes_to_burn;
        (!f.cooked && !f.burnt && done, is_rotten(f))
    })?;
    if super::item_sounds::should_play_cooking_sound(s, item)?.is_some() {
        super::item_sounds::add_item(s, item);
    }
    let container = container_of(item_of(item)?)?;
    let microwave = match &container {
        Some(c) => write_container_type(c)? == "microwave",
        None => false,
    };
    if cooks {
        if let (Some(names), false) = (&script.replace_on_cooked, rotten) {
            let container = container.ok_or_else(npe)?;
            for name in names {
                let made = super::new_game_player::add_item_type(s, t, &container, name)?;
                let Object::Userdata(made) = made else {
                    continue;
                };
                let is_food = food(&made, |_| ()).is_ok();
                copy_condition_states_from(s, t, &made, item)?;
                if is_food && microwave && food_script(s, &made)?.bad_in_microwave {
                    food_mut(&made, bad_microwave)?;
                }
            }
            remove(s, t, &container, item)?;
            remove_from_process_items(s, item);
            return Ok(false);
        }
        food_mut(item, |f| {
            set_cooked(f, true, script.minutes_to_cook);
            if script.remove_unhappiness {
                f.unhappy_change = 0.0;
            }
            if RESTART_AGE_ON_COOKED.contains(&script.name.as_str()) {
                f.age = 0.0;
                f.off_age = 1;
                f.off_age_max = 2;
            }
            if script.remove_negative_effect {
                if f.thirst_change > 0.0 {
                    f.thirst_change = 0.0;
                }
                if f.unhappy_change > 0.0 {
                    f.unhappy_change = 0.0;
                }
                if f.boredom_change > 0.0 {
                    f.boredom_change = 0.0;
                }
            }
        })?;
        if let Some(name) = &script.on_cooked {
            if let Some(f) = function_object(s, name)? {
                super::exposed_ui::call_void(t, &f, &[Object::Userdata(item.clone())])?;
            }
        }
        if script.bad_in_microwave && microwave {
            food_mut(item, bad_microwave)?;
        }
        let chef = food(item, |f| {
            f.chef.clone().filter(|c| !c.is_empty() && !is_rotten(f))
        })?;
        if let (Some(chef), Some(p)) = (chef, player) {
            if !item_has_tag(s, item, "base:nocookingxp")? && !super::ingame_time::is_dead(p) {
                let name = {
                    let p = p.player.borrow();
                    let d = p.character.descriptor.as_ref();
                    d.map(|d| format!("{} {}", d.forename, d.surname))
                };
                if name.as_ref() == Some(&chef) {
                    super::exposed_xp::add_xp(s, t, p, "Cooking", 10.0, true, false)?;
                }
            }
        }
    }
    let (burnt, time) = food_mut(item, |f| {
        if f.cooking_time > script.minutes_to_burn {
            f.burnt = true;
            set_cooked(f, false, script.minutes_to_cook);
        }
        (f.burnt, f.cooking_time)
    })?;
    if let Some(parent) = container.as_ref().and_then(parent_object) {
        if burnt
            && time >= 50.0
            && time >= script.minutes_to_cook * 2.0f32 + script.minutes_to_burn / 2.0f32
            && super::world_object::grid_power(s, parent.at)?
            && rand_next(s, adjust_for_framerate(s, 200))? == 0
        {
            let campfire = lit(s, &parent)?.is_some_and(|_| parent.class().name.ends_with("place"))
                || on(s, &parent, |_, o, _, _| {
                    let saved = o.save.as_ref().and_then(|v| v.name.as_deref());
                    Ok(saved.or(o.name.as_deref()) == Some("Campfire"))
                })?;
            if !campfire {
                super::fire::start_fire(s, t, parent.at, true, 500_000, 0)?;
                food_mut(item, |f| f.is_cookable = false)?;
            }
        }
    }
    Ok(true)
}

fn bad_microwave(f: &mut FoodSave) {
    f.unhappy_change = 5.0;
    f.boredom_change = 5.0;
    f.cooked_in_microwave = true;
}

/// zombie.inventory.types.Food.updateRotting. False: the food is gone.
fn update_rotting(s: &Js, t: &mut KahluaThread, item: &Value) -> Result<bool, Fail> {
    if food(item, |f| f.off_age_max == 1_000_000_000)? {
        return Ok(true);
    }
    let script = food_script(s, item)?;
    if let Some(name) = &script.replace_on_rotten {
        update_age(s, t, item)?;
        if food(item, is_rotten)? {
            if world_item(item)?.is_some() {
                told(s, "Food.updateRotting of a food on the ground");
                return Ok(true);
            }
            let made = super::instance_item::instance_session_item(
                s,
                t,
                &format!("{}.{name}", script.module),
            )?;
            // InventoryItemFactory.CreateItem(String, Food): null for one that is no Food
            if let Object::Userdata(made) = &made {
                let from = food(item, FoodSave::clone)?;
                let is_food = write(made, |i| {
                    of_food(i, |f| {
                        f.base_hunger = from.base_hunger;
                        f.hung_change = from.hung_change;
                        f.boredom_change = from.boredom_change;
                        f.unhappy_change = from.unhappy_change;
                        f.carbohydrates = from.carbohydrates;
                        f.lipids = from.lipids;
                        f.proteins = from.proteins;
                        f.calories = from.calories;
                        f.age = from.age;
                    })
                })?
                .is_ok();
                if is_food {
                    copy_condition_states_from(s, t, made, item)?;
                    if let Some(c) = container_of(item_of(item)?)? {
                        add_item(s, t, &c, made)?;
                    }
                }
            }
            return destroy_this_item(s, t, item);
        }
    }
    let days = sandbox_int(s, "DaysForRottenFoodRemoval")?;
    if days >= 0 {
        // IsoCompost's own container keeps them
        let compost = outermost_container(item)?
            .as_ref()
            .and_then(parent_object)
            .is_some_and(|p| p.class().name.ends_with(".IsoCompost"));
        if compost {
            return Ok(true);
        }
        update_age(s, t, item)?;
        if food(item, |f| {
            is_rotten(f) && f.age > (f.off_age_max + days) as f32
        })? {
            return destroy_this_item(s, t, item);
        }
    }
    Ok(true)
}

/// zombie.inventory.types.Food.destroyThisItem of a food in a container
fn destroy_this_item(s: &Js, t: &mut KahluaThread, item: &Value) -> Result<bool, Fail> {
    let Some(c) = container_of(item_of(item)?)? else {
        told(s, "Food.destroyThisItem of a food on the ground");
        return Ok(true);
    };
    remove(s, t, &c, item)?;
    remove_from_process_items(s, item);
    container_update(s, t, &[])?;
    Ok(false)
}

/// zombie.inventory.types.Food.update, then finishupdate. False: it leaves `processItems`.
fn update_food(
    s: &Js,
    t: &mut KahluaThread,
    p: &Processed,
    multiplier: f32,
    player: Option<&Rc<IsoPlayerObject>>,
) -> Result<bool, Fail> {
    let item = &p.item;
    let asked = update_temperature(s, p, multiplier)?;
    if asked && item_has_tag(s, item, "base:alreadycooked")? && food(item, |f| !f.cooked)? {
        let minutes = food_script(s, item)?.minutes_to_cook;
        food_mut(item, |f| set_cooked(f, true, minutes))?;
    }
    if food(item, |f| f.is_cookable && !f.frozen && f.heat > 1.6)? {
        if let Some(c) = outermost_container(item)? {
            if !cook(s, t, item, &c, player)? {
                return Ok(false);
            }
        }
    }
    if !asked {
        return Ok(true);
    }
    if !update_rotting(s, t, item)? {
        return Ok(false);
    }
    Ok(!finish_update(s, item)?)
}

/// zombie.inventory.types.Food.finishupdate
fn finish_update(s: &Js, item: &Value) -> Result<bool, Fail> {
    let container = container_of(item_of(item)?)?;
    if container.is_none() && world_item(item)?.is_none() {
        return Ok(true);
    }
    if food(item, |f| f.is_cookable)? {
        return Ok(false);
    }
    if let Some(c) = &container {
        if food(item, |f| f.heat)? != temperature(s, c)? || is_temperature_changing(s, c)? {
            return Ok(false);
        }
    }
    Ok(!(food(item, |f| f.off_age_max != 1_000_000_000)?
        && (food_script(s, item)?.replace_on_rotten.is_some()
            || sandbox_int(s, "DaysForRottenFoodRemoval")? != -1)))
}

// ---- the frame ----

/// A chunk came in (or was replaced): its stoves run from what it was saved with.
pub(super) fn chunk_loaded(state: &super::exposed_methods::State, (wx, wy): (i32, i32)) {
    let a = &state.appliances;
    a.stoves.borrow_mut().retain(|v| {
        let gone = (v.object.at.0.div_euclid(8), v.object.at.1.div_euclid(8)) == (wx, wy);
        if let (true, Some(id), Some(audio)) =
            (gone, v.emitter.take(), state.audio.borrow().clone())
        {
            let mut sounds = audio.system.borrow_mut();
            let (e, core) = sounds.emitter(id);
            e.stop_all(core);
        }
        !gone
    });
    super::generator::chunk_gone(state, (wx, wy));
    super::iso_trap::chunk_gone(state, (wx, wy));
    super::battery_charger::chunk_gone(state, (wx, wy));
    super::laundry::chunk_gone(state, (wx, wy));
    super::fire::chunk_gone(state, (wx, wy));
    super::crafting::drying::chunk_gone(state, (wx, wy));
    super::radio_devices::chunk_replaced(state, (wx, wy));
    a.new_chunks.borrow_mut().push((wx, wy));
}

/// zombie.iso.objects.IsoStove.addToWorld of the chunk's stoves that are on. The others start with the first use: their
/// addToWorld only makes the first maximum temperature (`stove_state`).
fn add_to_world(s: &Js, t: &mut KahluaThread, (wx, wy): (i32, i32)) -> Result<(), Fail> {
    let (found, generators, machines, fires, heaters, traps, driers, waves, chargers) =
        super::exposed_player::with_tables(s, |g, _| {
            use crate::zombie::iso::iso_grid_square::GetSquare;
            let mut found: Vec<(At, usize)> = Vec::new();
            let mut generators: Vec<(At, usize)> = Vec::new();
            let mut machines: Vec<(At, usize)> = Vec::new();
            let mut fires: Vec<At> = Vec::new();
            let mut heaters: Vec<At> = Vec::new();
            let mut traps: Vec<(At, usize)> = Vec::new();
            let mut chargers: Vec<(At, usize)> = Vec::new();
            let mut driers: Vec<(At, usize)> = Vec::new();
            let mut waves: Vec<(At, usize)> = Vec::new();
            for z in -32..32 {
                for (x, y) in (0..64).map(|i| (wx * 8 + i % 8, wy * 8 + i / 8)) {
                    let Some(q) = g.get_grid_square(x, y, z) else {
                        continue;
                    };
                    for (i, o) in q.objects.iter().enumerate() {
                        let class = o.save.as_ref().map(|v| &v.class);
                        if matches!(
                            class,
                            Some(ClassSave::Stove {
                                activated: true,
                                ..
                            })
                        ) {
                            found.push(((x, y, z), i));
                        }
                        if matches!(
                            o.kind,
                            ObjectKind::IsoFireplace | ObjectKind::IsoBarbecue { .. }
                        ) {
                            heaters.push((x, y, z));
                        }
                        let components = o.save.iter().flat_map(|v| &v.components);
                        if components.into_iter().any(|(id, _)| *id == DRYING_ID) {
                            driers.push(((x, y, z), i));
                        }
                        if matches!(o.kind, ObjectKind::IsoTrap) {
                            traps.push(((x, y, z), i));
                        }
                        if matches!(o.kind, ObjectKind::IsoCarBatteryCharger) {
                            chargers.push(((x, y, z), i));
                        }
                        if matches!(o.kind, ObjectKind::IsoRadio | ObjectKind::IsoTelevision) {
                            waves.push(((x, y, z), i));
                        }
                        if matches!(o.kind, ObjectKind::IsoFire) {
                            fires.push((x, y, z));
                        }
                        if matches!(o.kind, ObjectKind::IsoGenerator) {
                            generators.push(((x, y, z), i));
                        }
                        if matches!(
                            o.kind,
                            ObjectKind::IsoClothingWasher
                                | ObjectKind::IsoClothingDryer
                                | ObjectKind::IsoCombinationWasherDryer
                        ) {
                            machines.push(((x, y, z), i));
                        }
                    }
                }
            }
            Ok((
                found, generators, machines, fires, heaters, traps, driers, waves, chargers,
            ))
        })?;
    for (at, index) in found {
        let Object::Userdata(u) = object_at(s, at, Some(index))? else {
            continue;
        };
        let o = map_object(&u)?;
        if container_type(s, o)?.is_some() {
            let v = stove_of(s, o)?;
            add_items_to_process_items(s, o)?;
            set_activated(s, &v, true)?;
        }
    }
    super::fire::chunk_loaded(s, &fires, &heaters)?;
    super::iso_trap::chunk_loaded(s, &traps)?;
    super::battery_charger::chunk_loaded(s, &chargers)?;
    super::crafting::drying::chunk_loaded(s, &driers)?;
    super::laundry::add_to_world(s, &machines)?;
    super::generator::chunk_loaded(s, (wx, wy), &generators)?;
    super::radio_devices::chunk_loaded(&mut super::vehicles::Cx { s, t }, (wx, wy), &waves)
}

impl MenuSession {
    /// The power grid, and zombie.iso.IsoCell's ProcessItems and ProcessIsoObject as far as they are appliances and
    /// food.
    pub(super) fn update_appliances(&mut self) {
        let s = self.lm.statics.clone();
        let multiplier = self.game_multiplier();
        let player = self.world_load.player0.clone();
        let t = &mut self.lm.thread;
        let mut errors = Vec::new();
        let mut note = |what: &str, r: Result<(), Fail>| {
            if let Err(e) = r {
                errors.push(format!("{what}: {e:?}"));
            }
        };
        // SandboxOptions.doesPowerGridExist, asked again as the days pass
        match does_power_grid_exist(&s) {
            Ok(on) => {
                if let Some(g) = s.state.world_grid.borrow().clone() {
                    g.borrow_mut().power_grid_exists = on;
                }
            }
            Err(e) => note("doesPowerGridExist", Err(e)),
        }
        note(
            "getModData",
            super::exposed_inventory_item::flush_mod_data(&s),
        );
        let a = &s.state.appliances;
        if !a.entered.replace(true) {
            if let Some(p) = &player {
                // IngameState.enter: the player's inventory
                let c: Value = p.inventory.clone();
                let r = values_of(&c)
                    .and_then(|all| all.iter().try_for_each(|i| add_to_process_items(&s, i)));
                note("addItemsToProcessItems", r);
            }
            if let Some(g) = s.state.world_grid.borrow().clone() {
                let g = g.borrow();
                let loaded = g.chunks.chunks.iter().filter(|c| c.loaded);
                a.new_chunks
                    .borrow_mut()
                    .extend(loaded.map(|c| (c.wx, c.wy)));
            }
        }
        for c in std::mem::take(&mut *a.new_chunks.borrow_mut()) {
            note(
                "MapObjects.newGridSquare",
                super::generator::new_grid_squares(&s, t, c),
            );
            note(
                "MapObjects.loadGridSquare",
                super::map_load::load_grid_squares(&s, t, c),
            );
            note("IsoStove.addToWorld", add_to_world(&s, t, c));
        }
        let items = a.items.borrow().clone();
        for p in items {
            let alarm = read_item(&p.item, |i| {
                Ok(matches!(
                    i.kind,
                    ItemKind::AlarmClock(_) | ItemKind::Clothing(_, Some(_))
                ))
            });
            let updated = if let Some(d) = &p.drain {
                update_drainable(&s, t, (&p.item, d), multiplier)
            } else if matches!(alarm, Ok(true)) {
                update_alarm(&s, &p, player.as_ref())
            } else {
                update_food(&s, t, &p, multiplier, player.as_ref())
            };
            match updated {
                Ok(true) => {}
                Ok(false) => remove_from_process_items(&s, &p.item),
                Err(e) => {
                    // its container went with its chunk
                    remove_from_process_items(&s, &p.item);
                    if read_item(&p.item, |_| Ok(())).is_ok() {
                        note("InventoryItem.update", Err(e));
                    }
                }
            }
        }
        let stoves = a.stoves.borrow().clone();
        for v in stoves {
            if update_stove(&s, t, &v, multiplier).is_err() {
                // off its square, or the square is gone
                a.stoves.borrow_mut().retain(|o| !Rc::ptr_eq(o, &v));
            }
        }
        note("FishSchoolManager.update", super::fishing::update(&s, t));
        let racks = super::crafting::drying::update_all(&s, t);
        note("CraftLogicSystem.update", racks);
        note("IsoTrap.update", super::iso_trap::update_all(&s, t));
        note(
            "IsoCarBatteryCharger.update",
            super::battery_charger::update_all(&s, t),
        );
        note(
            "IsoWaveSignal.update",
            super::radio_devices::update_all(&mut super::vehicles::Cx { s: &s, t }),
        );
        note("IsoGenerator.update", super::generator::update_all(&s, t));
        note("IsoFireManager.Update", super::fire::update_all(&s, t));
        note("IsoFireplace.update", super::fire::update_heaters(&s));
        if let Some(p) = &player {
            note(
                "IsoGameCharacter.FireCheck",
                super::fire::update_player(&s, t, p),
            );
        }
        note(
            "ClothingWasherLogic.update",
            super::laundry::update_all(&s, t),
        );
        self.ingame_errors.extend(errors);
    }
}

// ---- zombie.inventory.types.AlarmClock ----

/// AlarmClock.update and updateSound (AlarmClockClothing's are the same), with wakeUpPlayers. false when it leaves
/// the processed items (`finishupdate`: the alarm is not set). NOT PORTED: a clock's own
/// alarm sound, a clock on the ground or in the map's containers that no script set
fn update_alarm(s: &Js, p: &Processed, player: Option<&Rc<IsoPlayerObject>>) -> Result<bool, Fail> {
    let at = item_of(&p.item)?.place();
    let (minutes, hour) = {
        let mut v = (0, 0);
        with_game_time(s, |g| v = (g.get_minutes(), g.get_hour()));
        v
    };
    let now = world_age_hours(s);
    let square = match outermost_container(&p.item)?
        .as_ref()
        .and_then(parent_object)
    {
        Some(o) => Some(o.at),
        None => match world_item(&p.item)? {
            Some(o) => Some(o.at),
            None => player.map(|p| {
                let ip = p.player.borrow();
                let m = &ip.character.moving;
                (m.x.floor() as i32, m.y.floor() as i32, m.z.floor() as i32)
            }),
        },
    };
    let (set, ringing) = write_item(&at, |i| match &mut i.kind {
        ItemKind::AlarmClock(a) | ItemKind::Clothing(_, Some(a)) => {
            if a.alarm_set {
                if a.ring_since < 0.0
                    && a.force_dont_ring != minutes
                    && a.alarm_hour == hour
                    && a.alarm_minutes == minutes
                {
                    a.ring_since = now as f32;
                }
                if a.ring_since >= 0.0 {
                    a.ring_since = f64::from(a.ring_since).min(now) as f32;
                    if square.is_none() || f64::from(a.ring_since) + 0.5 < now {
                        a.ring_since = -1.0;
                        a.force_dont_ring = minutes / 10 * 10;
                    }
                }
                if a.force_dont_ring != minutes {
                    a.force_dont_ring = -1;
                }
            }
            (a.alarm_set, a.ring_since >= 0.0)
        }
        _ => (false, false),
    })?;
    let audio = s.state.audio.borrow().clone();
    if let Some(audio) = audio {
        let mut a = audio.system.borrow_mut();
        if ringing && p.sound.get() == -1 {
            if let Some((x, y, z)) = square {
                let id = a.get_free_emitter_at(x as f32 + 0.5, y as f32 + 0.5, z as f32);
                p.emitter.set(Some(id));
                a.set_emitter_owner(id, &p.emitter);
                let (e, core) = a.emitter(id);
                p.sound.set(e.play_sound(core, "AlarmClockLoop"));
            }
        } else if !ringing && p.sound.get() != -1 {
            if let Some(id) = p.emitter.take() {
                let (e, core) = a.emitter(id);
                e.stop_sound(core, p.sound.get());
                e.play_sound(core, "AlarmClockRingingStop");
            }
            p.sound.set(-1);
        }
    }
    if ringing {
        if let Some((x, y, z)) = square {
            // getSoundRadius: 40
            s.state.vehicles.add_world_sound([x, y, z], 40, 3);
            if let Some(player) = player {
                wake_by_alarm(s, player, (x, y, z))?;
            }
        }
    }
    Ok(set)
}

/// AlarmClock.wakeUpPlayers: SleepingEvent.wakeUp, through the wake of the next step
fn wake_by_alarm(s: &Js, p: &Rc<IsoPlayerObject>, (x, y, z): At) -> Result<(), Fail> {
    // IsoGameCharacter.updateWornItemsHearingModifier
    let worn: Vec<usize> = p
        .player
        .borrow()
        .worn_items
        .iter()
        .map(|(_, i)| *i)
        .collect();
    let mut modifier = 1.0f32;
    for saved in worn {
        let Object::Userdata(item) = super::exposed_inventory_item::saved_item_object(p, saved)?
        else {
            continue;
        };
        let v = with_script_and_all(s, &item, |_, i, _| script_float(i, "hearingModifier"))?;
        if v != 1.0 && v > 0.0 {
            modifier /= v;
        }
    }
    let (deaf, hard) = (
        super::sleep::has_trait(p, "base:deaf"),
        super::sleep::has_trait(p, "base:hardofhearing"),
    );
    let near = {
        let ip = p.player.borrow();
        let c = &ip.character;
        let (px, py, pz) = (
            c.moving.x.floor() as i32,
            c.moving.y.floor() as i32,
            c.moving.z.floor() as i32,
        );
        let mut dist = ((x - px) * (x - px) + (y - py) * (y - py)) as f32;
        // getHearDistanceModifier, squared
        if hard {
            modifier *= 4.5;
        }
        dist *= modifier * modifier;
        c.asleep && !deaf && pz >= (z - 3).max(-32) && pz < (z + 3).min(31) && dist <= 1600.0
    };
    if near {
        p.sleep.state.borrow_mut().force_wake_up = true;
    }
    Ok(())
}

// ---- what Lua calls ----

/// Methods of an IsoStove.
pub(super) fn stove_method(name: &str) -> Option<Imp> {
    macro_rules! state {
        ($ret:ident, $f:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let u = receiver(cf)?;
                let f: fn(StoveState) -> _ = $f;
                let v = f(stove_state(s, map_object(&u)?)?);
                $ret(cf, v)
            }
        };
    }
    Some(match name {
        "Activated" => state!(ret_bool, |v| v.activated),
        "isBroken" => state!(ret_bool, |v| v.broken),
        "getTimer" => state!(ret_int, |v| v.seconds_timer),
        "getMaxTemperature" => state!(ret_float, |v| v.max_temperature),
        "isMicrowave" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = is_microwave(s, map_object(&receiver(cf)?)?)?;
            ret_bool(cf, b)
        },
        "Toggle" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = stove_of(s, map_object(&receiver(cf)?)?)?;
            toggle(s, &v)?;
            Ok(0)
        },
        "setActivated" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            let v = stove_of(s, map_object(&receiver(cf)?)?)?;
            set_activated(s, &v, b)?;
            Ok(0)
        },
        "setBroken" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            let u = receiver(cf)?;
            let mut v = stove_state(s, map_object(&u)?)?;
            v.broken = b;
            set_stove_state(s, map_object(&u)?, v)?;
            Ok(0)
        },
        "setTimer" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let seconds = int_arg(cf, 1)?;
            let v = stove_of(s, map_object(&receiver(cf)?)?)?;
            set_timer(s, &v, seconds)?;
            Ok(0)
        },
        "setMaxTemperature" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let max = float_arg(cf, 1)?;
            let u = receiver(cf)?;
            let mut v = stove_state(s, map_object(&u)?)?;
            v.max_temperature = max;
            set_stove_state(s, map_object(&u)?, v)?;
            Ok(0)
        },
        // IsoStove.isRunningFor: seconds of the world since it started
        "isRunningFor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = stove_of(s, map_object(&receiver(cf)?)?)?;
            let start = v.start_time.get();
            let seconds = if start == 0.0 {
                0
            } else {
                ((world_age_hours(s) - start) * 3600.0) as i32
            };
            ret_int(cf, seconds)
        },
        "getCurrentTemperature" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = stove_of(s, map_object(&receiver(cf)?)?)?;
            ret_float(cf, current_temperature(&v))
        },
        "syncSpriteGridObjects" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let toggle = bool_arg(cf, 1)?;
            let v = stove_of(s, map_object(&receiver(cf)?)?)?;
            sync_sprite_grid_objects(s, &v, toggle)?;
            Ok(0)
        },
        // sync(): only a client or a server sends it
        "sync" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            receiver(cf)?;
            Ok(0)
        },
        "PlayToggleSound" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let sound = if is_microwave(s, o)? {
                "ToggleMicrowave"
            } else {
                "ToggleStove"
            };
            if let Some(a) = s.state.audio.borrow().clone() {
                a.system.borrow_mut().play_world_sound(sound, o.at);
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.iso.IsoObject.isFridgeOrFreezer
fn is_fridge_or_freezer(s: &Js, o: &MapObjectObject) -> Result<bool, Fail> {
    on(s, o, |_, o, _, _| {
        let cold = |t: &str| matches!(t, "fridge" | "freezer");
        Ok(match &o.save {
            Some(v) if !v.containers.is_empty() => v.containers.iter().any(|c| cold(&c.r#type)),
            _ => o.containers.iter().any(|c| cold(&c.type_name)),
        })
    })
}

/// zombie.iso.IsoObject.setIsUnplugged, with the other objects of its sprite grid
fn set_is_unplugged(s: &Js, o: &MapObjectObject, unplugged: bool) -> Result<(), Fail> {
    let mut all = super::world_object::sprite_grid_objects(s, o)?;
    if !all.contains(&(o.at, o.index.get())) {
        all.push((o.at, o.index.get()));
    }
    for (at, index) in all {
        change_at(s, at, index, |o| {
            o.save.get_or_insert_default().unplugged = unplugged;
        })?;
        request(
            s,
            WorldRequest::Unplugged {
                at,
                index,
                unplugged,
            },
        );
        super::generator::update_generator(s, at)?;
    }
    Ok(())
}

/// Methods of every IsoObject that are about its electricity.
pub(super) fn object_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isFridgeOrFreezer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = is_fridge_or_freezer(s, map_object(&receiver(cf)?)?)?;
            ret_bool(cf, b)
        },
        "setIsUnplugged" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            set_is_unplugged(s, map_object(&receiver(cf)?)?, b)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// Methods of an ItemContainer.
pub(super) fn container_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getTemperature" | "getTemprature" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = temperature(s, &container_receiver(cf)?)?;
            ret_float(cf, v)
        },
        "getCustomTemperature" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let c = container_receiver(cf)?;
            let v = super::exposed_item_container::custom_temperature(&c);
            ret_float(cf, v.map_or(0.0, Cell::get))
        },
        "setCustomTemperature" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            super::exposed_item_container::custom_temperature(&container_receiver(cf)?)
                .ok_or_else(|| {
                    super::item_place::not_ported(
                        "setCustomTemperature of a worn or carried container",
                    )
                })?
                .set(v);
            Ok(0)
        },
        "isTemperatureChanging" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = is_temperature_changing(s, &container_receiver(cf)?)?;
            ret_bool(cf, v)
        },
        "isFridgeOrFreezerWarming" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = is_warming(s, &container_receiver(cf)?)?;
            ret_bool(cf, v)
        },
        "addItemsToProcessItems" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            for item in values_of(&container_receiver(cf)?)? {
                add_to_process_items(s, &item)?;
            }
            Ok(0)
        },
        _ => return None,
    })
}

fn container_receiver(
    cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
) -> Result<Value, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => Ok(u),
        _ => Err(npe()),
    }
}

/// Methods of a Food and of the bags' `updateAge`.
pub(super) fn food_method(class: &str, name: &str) -> Option<Imp> {
    if name == "updateAge" {
        return Some(|s, t, cf, n| {
            want_args(n, true, 0)?;
            update_age(s, t, &item_arg(cf, 0)?)?;
            Ok(0)
        });
    }
    if class != "zombie.inventory.types.Food" {
        return None;
    }
    Some(match name {
        // Food.update, and not `finishupdate`. Its `temperatureTimeAccum` lives in the process list, so it joins the list
        // here, which the original does not do.
        "update" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let item = item_arg(cf, 0)?;
            add_to_process_items(s, &item)?;
            let all = s.state.appliances.items.borrow().clone();
            let p = all.iter().find(|p| Rc::ptr_eq(&p.item, &item)).cloned();
            let p = p.ok_or_else(npe)?;
            let mut multiplier = 0.0;
            with_game_time(s, |g| multiplier = g.get_multiplier());
            update_food(s, t, &p, multiplier, None)?;
            Ok(0)
        },
        "setHeat" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            food_mut(&item_arg(cf, 0)?, |f| f.heat = v)?;
            Ok(0)
        },
        "setFreezingTime" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            food_mut(&item_arg(cf, 0)?, |f| set_freezing_time(f, v))?;
            Ok(0)
        },
        "freeze" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            food_mut(&item_arg(cf, 0)?, |f| set_freezing_time(f, 100.0))?;
            Ok(0)
        },
        "setFrozen" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            food_mut(&item_arg(cf, 0)?, |f| f.frozen = v)?;
            Ok(0)
        },
        "setCooked" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            let item = item_arg(cf, 0)?;
            let minutes = food_script(s, &item)?.minutes_to_cook;
            food_mut(&item, |f| set_cooked(f, v, minutes))?;
            Ok(0)
        },
        // InventoryItem.setBurnt
        "setBurnt" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            let item = item_arg(cf, 0)?;
            let minutes = food_script(s, &item)?.minutes_to_burn;
            food_mut(&item, |f| {
                f.burnt = v;
                if v && f.cooking_time < minutes {
                    f.cooking_time = minutes;
                }
            })?;
            Ok(0)
        },
        "canBeFrozen" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = can_be_frozen(s, &item_arg(cf, 0)?)?;
            ret_bool(cf, v)
        },
        "isFreezing" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let item = item_arg(cf, 0)?;
            let v = is_freezing(s, &item, &place_of(s, &item)?)?;
            ret_bool(cf, v)
        },
        "isThawing" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let item = item_arg(cf, 0)?;
            let v = is_thawing(s, &item, &place_of(s, &item)?)?;
            ret_bool(cf, v)
        },
        _ => return None,
    })
}
